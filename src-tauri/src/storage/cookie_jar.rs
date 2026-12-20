use std::collections::HashSet;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::sync::atomic::{AtomicU64, Ordering};

use serde::{Deserialize, Serialize};

use super::cookie_crypto::{
    CookieKeyStore, CookieStoreError, OsKeyringStore, StoreKind, ZeroizingKey, decrypt_envelope,
    encrypt_envelope, write_private_file_atomic,
};
use super::{LegacyNetscapeCookie, PersistedSessionCookie, parse_legacy_netscape_cookies};

pub const MAX_SESSION_COOKIES: usize = 2000;
pub const MAX_PERSISTENT_COOKIES: usize = 10_000;

const COOKIE_PAYLOAD_VERSION: u32 = 2;
const LEGACY_SESSION_JSON_VERSION: u32 = 1;

pub const SESSION_COOKIES_ENC_FILENAME: &str = "session_cookies.enc";
pub const LEGACY_SESSION_COOKIES_JSON_FILENAME: &str = "session_cookies.json";
pub const PERSISTENT_COOKIES_ENC_FILENAME: &str = "persistent_cookies.enc";
pub const LEGACY_SQLITE_COOKIES_FILENAME: &str = "cookies.sqlite";
pub const LEGACY_WRY_COOKIES_FILENAME: &str = "cookies";
pub const LEGACY_MIGRATION_MARKER: &str = ".cookies-migrated";

static COOKIE_IO_LOCK: Mutex<()> = Mutex::new(());
static COOKIE_SNAPSHOT_GENERATION: AtomicU64 = AtomicU64::new(1);

pub fn current_snapshot_generation() -> u64 {
    COOKIE_SNAPSHOT_GENERATION.load(Ordering::Acquire)
}

pub fn bump_snapshot_generation() -> u64 {
    COOKIE_SNAPSHOT_GENERATION
        .fetch_add(1, Ordering::AcqRel)
        .wrapping_add(1)
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PersistedCookie {
    pub name: String,
    pub value: String,
    pub domain: String,
    pub path: String,
    pub secure: bool,
    pub http_only: bool,
    pub same_site: String,
    /// Expiration time in Unix UTC seconds.
    pub expires_unix: i64,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
struct SessionCookiePayload {
    version: u32,
    cookies: Vec<PersistedSessionCookie>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
struct PersistentCookiePayload {
    version: u32,
    cookies: Vec<PersistedCookie>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
struct LegacySessionCookieFile {
    version: u32,
    cookies: Vec<PersistedSessionCookie>,
}

pub fn session_cookies_enc_path(profile_dir: &Path) -> PathBuf {
    profile_dir.join(SESSION_COOKIES_ENC_FILENAME)
}

pub fn legacy_session_cookies_json_path(profile_dir: &Path) -> PathBuf {
    profile_dir.join(LEGACY_SESSION_COOKIES_JSON_FILENAME)
}

pub fn persistent_cookies_enc_path(profile_dir: &Path) -> PathBuf {
    profile_dir.join(PERSISTENT_COOKIES_ENC_FILENAME)
}

pub fn legacy_sqlite_cookies_path(profile_dir: &Path) -> PathBuf {
    profile_dir.join(LEGACY_SQLITE_COOKIES_FILENAME)
}

pub fn legacy_netscape_cookies_path(profile_dir: &Path) -> PathBuf {
    profile_dir.join(LEGACY_WRY_COOKIES_FILENAME)
}

pub fn legacy_migration_marker_path(profile_dir: &Path) -> PathBuf {
    profile_dir.join(LEGACY_MIGRATION_MARKER)
}

fn lock_cookie_io() -> std::sync::MutexGuard<'static, ()> {
    COOKIE_IO_LOCK
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner())
}

fn any_encrypted_store_exists(profile_dir: &Path) -> bool {
    session_cookies_enc_path(profile_dir).is_file()
        || persistent_cookies_enc_path(profile_dir).is_file()
}

fn normalize_same_site(s: &str) -> String {
    match s.trim().to_ascii_lowercase().as_str() {
        "strict" => "strict".to_string(),
        "lax" => "lax".to_string(),
        "none" => "none".to_string(),
        _ => "lax".to_string(),
    }
}

fn normalize_path(path: &str) -> String {
    if path.is_empty() {
        "/".to_string()
    } else {
        path.to_string()
    }
}

fn sanitize_session_cookies(
    cookies: impl IntoIterator<Item = PersistedSessionCookie>,
) -> Vec<PersistedSessionCookie> {
    let mut seen = HashSet::new();
    let mut out = Vec::new();
    for mut cookie in cookies {
        if cookie.name.is_empty() || cookie.domain.is_empty() {
            continue;
        }
        cookie.path = normalize_path(&cookie.path);
        cookie.same_site = normalize_same_site(&cookie.same_site);
        let key = (
            cookie.domain.clone(),
            cookie.name.clone(),
            cookie.path.clone(),
        );
        if seen.insert(key) {
            out.push(cookie);
            if out.len() >= MAX_SESSION_COOKIES {
                break;
            }
        }
    }
    out
}

fn sanitize_persistent_cookies(
    cookies: impl IntoIterator<Item = PersistedCookie>,
    now_unix: i64,
) -> Vec<PersistedCookie> {
    let mut seen = HashSet::new();
    let mut out = Vec::new();
    for mut cookie in cookies {
        if cookie.name.is_empty() || cookie.domain.is_empty() || cookie.expires_unix <= now_unix {
            continue;
        }
        cookie.path = normalize_path(&cookie.path);
        cookie.same_site = normalize_same_site(&cookie.same_site);
        let key = (
            cookie.domain.clone(),
            cookie.name.clone(),
            cookie.path.clone(),
        );
        if seen.insert(key) {
            out.push(cookie);
            if out.len() >= MAX_PERSISTENT_COOKIES {
                break;
            }
        }
    }
    out
}

fn resolve_or_create_key_for_profile(
    profile_dir: &Path,
    key_store: &dyn CookieKeyStore,
) -> Result<ZeroizingKey, CookieStoreError> {
    if let Some(existing) = key_store.get_key()? {
        return Ok(existing);
    }
    // Never generate a fresh key if an encrypted store already exists on disk — doing so
    // would orphan or overwrite the user's existing encrypted cookies.
    if any_encrypted_store_exists(profile_dir) {
        return Err(CookieStoreError::KeyMissing);
    }
    let fresh = ZeroizingKey::generate()?;
    key_store.set_key(&fresh)?;
    // Verify the keyring persisted the exact key before writing encrypted cookie stores or
    // deleting any legacy plaintext cookie sources.
    match key_store.get_key()? {
        Some(readback) if readback.as_bytes() == fresh.as_bytes() => Ok(fresh),
        Some(_) => Err(CookieStoreError::KeyringUnavailable(
            "OS keyring readback returned a different cookie encryption key".into(),
        )),
        None => Err(CookieStoreError::KeyringUnavailable(
            "OS keyring did not persist the cookie encryption key on readback".into(),
        )),
    }
}

fn read_encrypted_session_file(
    path: &Path,
    key: &ZeroizingKey,
) -> Result<Vec<PersistedSessionCookie>, CookieStoreError> {
    let raw = fs::read(path).map_err(|err| CookieStoreError::Io(err.to_string()))?;
    let plain = decrypt_envelope(StoreKind::Session, &raw, key)?;
    let parsed: SessionCookiePayload = serde_json::from_slice(&plain).map_err(|_| {
        CookieStoreError::CorruptedOrWrongKey("invalid session payload JSON".into())
    })?;
    if parsed.version != COOKIE_PAYLOAD_VERSION {
        return Err(CookieStoreError::CorruptedOrWrongKey(
            "unsupported session payload version".into(),
        ));
    }
    Ok(sanitize_session_cookies(parsed.cookies))
}

fn read_encrypted_persistent_file(
    path: &Path,
    key: &ZeroizingKey,
    now_unix: i64,
) -> Result<Vec<PersistedCookie>, CookieStoreError> {
    let raw = fs::read(path).map_err(|err| CookieStoreError::Io(err.to_string()))?;
    let plain = decrypt_envelope(StoreKind::Persistent, &raw, key)?;
    let parsed: PersistentCookiePayload = serde_json::from_slice(&plain).map_err(|_| {
        CookieStoreError::CorruptedOrWrongKey("invalid persistent payload JSON".into())
    })?;
    if parsed.version != COOKIE_PAYLOAD_VERSION {
        return Err(CookieStoreError::CorruptedOrWrongKey(
            "unsupported persistent payload version".into(),
        ));
    }
    Ok(sanitize_persistent_cookies(parsed.cookies, now_unix))
}

fn write_encrypted_session_file(
    path: &Path,
    cookies: &[PersistedSessionCookie],
    key: &ZeroizingKey,
) -> Result<(), CookieStoreError> {
    let payload = SessionCookiePayload {
        version: COOKIE_PAYLOAD_VERSION,
        cookies: sanitize_session_cookies(cookies.iter().cloned()),
    };
    let plain = serde_json::to_vec(&payload)
        .map_err(|err| CookieStoreError::Serialization(err.to_string()))?;
    let encrypted = encrypt_envelope(StoreKind::Session, &plain, key)?;
    write_private_file_atomic(path, &encrypted)
}

fn write_encrypted_persistent_file(
    path: &Path,
    cookies: &[PersistedCookie],
    now_unix: i64,
    key: &ZeroizingKey,
) -> Result<(), CookieStoreError> {
    let payload = PersistentCookiePayload {
        version: COOKIE_PAYLOAD_VERSION,
        cookies: sanitize_persistent_cookies(cookies.iter().cloned(), now_unix),
    };
    let plain = serde_json::to_vec(&payload)
        .map_err(|err| CookieStoreError::Serialization(err.to_string()))?;
    let encrypted = encrypt_envelope(StoreKind::Persistent, &plain, key)?;
    write_private_file_atomic(path, &encrypted)
}

fn read_legacy_session_json(path: &Path) -> Result<Vec<PersistedSessionCookie>, CookieStoreError> {
    let raw = fs::read_to_string(path)
        .map_err(|err| CookieStoreError::CorruptedLegacySource(err.to_string()))?;
    let parsed: LegacySessionCookieFile = serde_json::from_str(&raw).map_err(|_| {
        CookieStoreError::CorruptedLegacySource("malformed legacy session_cookies.json".into())
    })?;
    if parsed.version != LEGACY_SESSION_JSON_VERSION {
        return Err(CookieStoreError::CorruptedLegacySource(
            "unexpected legacy session_cookies.json version".into(),
        ));
    }
    Ok(sanitize_session_cookies(parsed.cookies))
}

fn remove_sqlite_and_sidecars(sqlite_path: &Path) {
    let _ = fs::remove_file(sqlite_path);
    for suffix in ["-wal", "-shm", "-journal"] {
        let mut os = sqlite_path.as_os_str().to_os_string();
        os.push(suffix);
        let _ = fs::remove_file(PathBuf::from(os));
    }
}

fn legacy_netscape_to_persisted(c: LegacyNetscapeCookie) -> PersistedCookie {
    PersistedCookie {
        name: c.name,
        value: c.value,
        domain: c.domain,
        path: normalize_path(&c.path),
        secure: c.secure,
        http_only: c.http_only,
        // Match libsoup3 default SameSite policy for Netscape text jar imports.
        same_site: "lax".to_string(),
        expires_unix: c.expires_unix,
    }
}

/// Reads all non-expired persistent cookies from a legacy libsoup3 `cookies.sqlite` file.
///
/// Returns `Err(CorruptedLegacySource)` if the SQLite database cannot be opened, queried,
/// or iterated to completion (`SQLITE_DONE`), so callers never delete corrupt or locked DBs.
#[cfg(target_os = "linux")]
pub fn read_all_cookies_from_sqlite(
    sqlite_path: &Path,
    now_unix: i64,
) -> Result<Vec<PersistedCookie>, CookieStoreError> {
    use std::ffi::{CStr, CString, c_char, c_int, c_void};
    use std::ptr;

    #[link(name = "sqlite3")]
    unsafe extern "C" {
        fn sqlite3_open_v2(
            filename: *const c_char,
            pp_db: *mut *mut c_void,
            flags: c_int,
            z_vfs: *const c_char,
        ) -> c_int;
        fn sqlite3_close(db: *mut c_void) -> c_int;
        fn sqlite3_prepare_v2(
            db: *mut c_void,
            z_sql: *const c_char,
            n_byte: c_int,
            pp_stmt: *mut *mut c_void,
            pz_tail: *mut *const c_char,
        ) -> c_int;
        fn sqlite3_bind_int64(stmt: *mut c_void, idx: c_int, val: i64) -> c_int;
        fn sqlite3_step(stmt: *mut c_void) -> c_int;
        fn sqlite3_column_text(stmt: *mut c_void, col: c_int) -> *const u8;
        fn sqlite3_column_int64(stmt: *mut c_void, col: c_int) -> i64;
        fn sqlite3_finalize(stmt: *mut c_void) -> c_int;
    }

    const SQLITE_OK: c_int = 0;
    const SQLITE_ROW: c_int = 100;
    const SQLITE_DONE: c_int = 101;
    const SQLITE_OPEN_READONLY: c_int = 0x0000_0001;

    if !sqlite_path.is_file() {
        return Ok(Vec::new());
    }

    let c_path = CString::new(sqlite_path.to_string_lossy().as_bytes())
        .map_err(|_| CookieStoreError::CorruptedLegacySource("invalid sqlite path".into()))?;
    let mut db: *mut c_void = ptr::null_mut();
    let open_rc =
        unsafe { sqlite3_open_v2(c_path.as_ptr(), &mut db, SQLITE_OPEN_READONLY, ptr::null()) };
    if open_rc != SQLITE_OK || db.is_null() {
        if !db.is_null() {
            unsafe {
                sqlite3_close(db);
            }
        }
        return Err(CookieStoreError::CorruptedLegacySource(format!(
            "sqlite3_open_v2 failed (rc={open_rc})"
        )));
    }

    let sql_with_samesite = CString::new(
        "SELECT name, value, host, path, expiry, isSecure, isHttpOnly, sameSite \
         FROM moz_cookies \
         WHERE id IN ( \
           SELECT MAX(id) FROM moz_cookies \
           WHERE expiry > ?1 \
           GROUP BY host, name, path \
         )",
    )
    .expect("static SQL has no NUL");

    let sql_legacy_no_samesite = CString::new(
        "SELECT name, value, host, path, expiry, isSecure, isHttpOnly \
         FROM moz_cookies \
         WHERE id IN ( \
           SELECT MAX(id) FROM moz_cookies \
           WHERE expiry > ?1 \
           GROUP BY host, name, path \
         )",
    )
    .expect("static SQL has no NUL");

    let mut stmt: *mut c_void = ptr::null_mut();
    let mut has_samesite_col = true;
    let mut prep_rc = unsafe {
        sqlite3_prepare_v2(
            db,
            sql_with_samesite.as_ptr(),
            -1,
            &mut stmt,
            ptr::null_mut(),
        )
    };
    if prep_rc != SQLITE_OK || stmt.is_null() {
        if !stmt.is_null() {
            unsafe {
                sqlite3_finalize(stmt);
            }
            stmt = ptr::null_mut();
        }
        has_samesite_col = false;
        prep_rc = unsafe {
            sqlite3_prepare_v2(
                db,
                sql_legacy_no_samesite.as_ptr(),
                -1,
                &mut stmt,
                ptr::null_mut(),
            )
        };
    }

    if prep_rc != SQLITE_OK || stmt.is_null() {
        if !stmt.is_null() {
            unsafe {
                sqlite3_finalize(stmt);
            }
        }
        unsafe {
            sqlite3_close(db);
        }
        return Err(CookieStoreError::CorruptedLegacySource(format!(
            "sqlite3_prepare_v2 failed (rc={prep_rc})"
        )));
    }

    let mut out = Vec::new();
    let result = unsafe {
        let bind_rc = sqlite3_bind_int64(stmt, 1, now_unix);
        if bind_rc != SQLITE_OK {
            Err(CookieStoreError::CorruptedLegacySource(format!(
                "sqlite3_bind_int64 failed (rc={bind_rc})"
            )))
        } else {
            let col_str = |s: *mut c_void, idx: c_int| -> Option<String> {
                let p = sqlite3_column_text(s, idx);
                if p.is_null() {
                    return None;
                }
                Some(
                    CStr::from_ptr(p as *const c_char)
                        .to_string_lossy()
                        .into_owned(),
                )
            };
            loop {
                let step_rc = sqlite3_step(stmt);
                if step_rc == SQLITE_ROW {
                    let (Some(name), Some(value), Some(host), Some(path)) = (
                        col_str(stmt, 0),
                        col_str(stmt, 1),
                        col_str(stmt, 2),
                        col_str(stmt, 3),
                    ) else {
                        continue;
                    };
                    let expiry = sqlite3_column_int64(stmt, 4);
                    let secure = sqlite3_column_int64(stmt, 5) != 0;
                    let http_only = sqlite3_column_int64(stmt, 6) != 0;
                    let same_site = if has_samesite_col {
                        match sqlite3_column_int64(stmt, 7) {
                            2 => "strict",
                            1 => "lax",
                            _ => "none",
                        }
                    } else {
                        "none"
                    };
                    if !name.is_empty() && !host.is_empty() && expiry > now_unix {
                        out.push(PersistedCookie {
                            name,
                            value,
                            domain: host,
                            path: normalize_path(&path),
                            secure,
                            http_only,
                            same_site: same_site.to_string(),
                            expires_unix: expiry,
                        });
                    }
                } else if step_rc == SQLITE_DONE {
                    break Ok(sanitize_persistent_cookies(out, now_unix));
                } else {
                    break Err(CookieStoreError::CorruptedLegacySource(format!(
                        "sqlite3_step failed (rc={step_rc})"
                    )));
                }
            }
        }
    };

    unsafe {
        sqlite3_finalize(stmt);
        sqlite3_close(db);
    }
    result
}

#[cfg(not(target_os = "linux"))]
pub fn read_all_cookies_from_sqlite(
    sqlite_path: &Path,
    _now_unix: i64,
) -> Result<Vec<PersistedCookie>, CookieStoreError> {
    if !sqlite_path.is_file() {
        return Ok(Vec::new());
    }
    Err(CookieStoreError::CorruptedLegacySource(
        "SQLite cookie migration is only supported on Linux".into(),
    ))
}

/// Loads session cookies from `session_cookies.enc`, transparently and recoverably migrating
/// legacy plaintext `session_cookies.json` when present.
///
/// Safety guarantees:
/// - Performs zero OS keyring calls when neither `session_cookies.enc` nor `session_cookies.json` exists.
/// - Never deletes or overwrites `session_cookies.enc` or `session_cookies.json` when the keyring is
///   locked/unavailable, key is missing, or either file is corrupt.
/// - Recovers cleanly if a previous migration was interrupted after writing `session_cookies.enc`
///   but before deleting `session_cookies.json`.
pub fn load_or_migrate_session_cookies(
    profile_dir: &Path,
    key_store: &dyn CookieKeyStore,
) -> Result<Vec<PersistedSessionCookie>, CookieStoreError> {
    let _guard = lock_cookie_io();
    let enc_path = session_cookies_enc_path(profile_dir);
    let legacy_path = legacy_session_cookies_json_path(profile_dir);

    let has_enc = enc_path.is_file();
    let has_legacy = legacy_path.is_file();
    if !has_enc && !has_legacy {
        return Ok(Vec::new());
    }

    if has_enc {
        let key = key_store.get_key()?.ok_or(CookieStoreError::KeyMissing)?;
        let mut cookies = read_encrypted_session_file(&enc_path, &key)?;

        if has_legacy {
            // Previous migration was interrupted before removing the legacy plaintext JSON.
            // Merge any missing entries without clobbering newer encrypted values, commit,
            // verify readback, and only then remove the plaintext legacy file.
            if let Ok(legacy_cookies) = read_legacy_session_json(&legacy_path) {
                let mut seen: HashSet<(String, String, String)> = cookies
                    .iter()
                    .map(|c| (c.domain.clone(), c.name.clone(), c.path.clone()))
                    .collect();
                let mut changed = false;
                for legacy in legacy_cookies {
                    let k = (
                        legacy.domain.clone(),
                        legacy.name.clone(),
                        legacy.path.clone(),
                    );
                    if seen.insert(k) && cookies.len() < MAX_SESSION_COOKIES {
                        cookies.push(legacy);
                        changed = true;
                    }
                }
                if changed {
                    write_encrypted_session_file(&enc_path, &cookies, &key)?;
                    let _ = read_encrypted_session_file(&enc_path, &key)?;
                }
                let _ = fs::remove_file(&legacy_path);
            }
        }
        return Ok(cookies);
    }

    // Only legacy plaintext JSON exists -> migrate recoverably.
    let legacy_cookies = read_legacy_session_json(&legacy_path)?;
    if legacy_cookies.is_empty() {
        let _ = fs::remove_file(&legacy_path);
        return Ok(Vec::new());
    }

    let key = resolve_or_create_key_for_profile(profile_dir, key_store)?;
    write_encrypted_session_file(&enc_path, &legacy_cookies, &key)?;
    // Verify the encrypted file decrypts cleanly before removing the legacy plaintext source.
    let verified = read_encrypted_session_file(&enc_path, &key)?;
    let _ = fs::remove_file(&legacy_path);
    Ok(verified)
}

/// Saves session cookies encrypted under the OS keyring cookie key.
///
/// Refuses to overwrite or delete an existing `session_cookies.enc` if the OS keyring is locked,
/// unavailable, missing the key, or if the existing file fails authentication.
pub fn save_session_cookies_with_store(
    profile_dir: &Path,
    cookies: &[PersistedSessionCookie],
    key_store: &dyn CookieKeyStore,
) -> Result<(), CookieStoreError> {
    let _guard = lock_cookie_io();
    save_session_cookies_locked(profile_dir, cookies, key_store)
}

/// Saves session cookies only if no clear/delete operation bumped the cookie snapshot generation
/// since `expected_generation` was captured. Returns `Ok(true)` if written, `Ok(false)` if skipped
/// as stale.
pub fn save_session_cookies_if_generation_with_store(
    profile_dir: &Path,
    cookies: &[PersistedSessionCookie],
    expected_generation: u64,
    key_store: &dyn CookieKeyStore,
) -> Result<bool, CookieStoreError> {
    let _guard = lock_cookie_io();
    if current_snapshot_generation() != expected_generation {
        return Ok(false);
    }
    save_session_cookies_locked(profile_dir, cookies, key_store)?;
    Ok(true)
}

fn save_session_cookies_locked(
    profile_dir: &Path,
    cookies: &[PersistedSessionCookie],
    key_store: &dyn CookieKeyStore,
) -> Result<(), CookieStoreError> {
    let enc_path = session_cookies_enc_path(profile_dir);
    let legacy_path = legacy_session_cookies_json_path(profile_dir);
    let sanitized = sanitize_session_cookies(cookies.iter().cloned());

    if enc_path.is_file() {
        let key = key_store.get_key()?.ok_or(CookieStoreError::KeyMissing)?;
        // Verify existing ciphertext is healthy under this key before overwriting or deleting.
        let _ = read_encrypted_session_file(&enc_path, &key)?;
        if sanitized.is_empty() {
            fs::remove_file(&enc_path).map_err(|err| CookieStoreError::Io(err.to_string()))?;
            return Ok(());
        }
        return write_encrypted_session_file(&enc_path, &sanitized, &key);
    }

    if sanitized.is_empty() {
        // Nothing encrypted on disk. If unmigrated legacy JSON exists, do NOT delete it here
        // (explicit opt-out / clear uses `clear_session_cookies_file`).
        if legacy_path.is_file() {
            let _ = key_store.get_key()?;
        }
        return Ok(());
    }

    let key = resolve_or_create_key_for_profile(profile_dir, key_store)?;
    write_encrypted_session_file(&enc_path, &sanitized, &key)
}

/// Loads persistent cookies from `persistent_cookies.enc`, transparently and recoverably migrating
/// existing plaintext `cookies.sqlite` and/or legacy Netscape `cookies` text files when present.
///
/// Safety guarantees:
/// - Performs zero OS keyring calls when no encrypted or legacy persistent cookie source exists.
/// - Never deletes or overwrites `persistent_cookies.enc`, `cookies.sqlite`, or `cookies` when the
///   keyring is locked/unavailable, key is missing, or any source file is corrupt/locked.
/// - Recovers cleanly if a previous migration was interrupted after writing `persistent_cookies.enc`
///   but before deleting `cookies.sqlite` or `cookies`.
pub fn load_or_migrate_persistent_cookies(
    profile_dir: &Path,
    now_unix: i64,
    key_store: &dyn CookieKeyStore,
) -> Result<Vec<PersistedCookie>, CookieStoreError> {
    let _guard = lock_cookie_io();
    let enc_path = persistent_cookies_enc_path(profile_dir);
    let sqlite_path = legacy_sqlite_cookies_path(profile_dir);
    let legacy_txt_path = legacy_netscape_cookies_path(profile_dir);
    let marker_path = legacy_migration_marker_path(profile_dir);

    let has_enc = enc_path.is_file();
    let has_sqlite = sqlite_path.is_file();
    let has_txt = legacy_txt_path.is_file();
    let has_marker = marker_path.is_file();
    let needs_txt_import = has_txt && !has_marker;

    if !has_enc && !has_sqlite && !needs_txt_import {
        return Ok(Vec::new());
    }

    // Step 1: Decrypt existing encrypted store first (fail closed before touching legacy files).
    let (existing_key, existing_enc) = if has_enc {
        let key = key_store.get_key()?.ok_or(CookieStoreError::KeyMissing)?;
        let cookies = read_encrypted_persistent_file(&enc_path, &key, now_unix)?;
        (Some(key), cookies)
    } else {
        (None, Vec::new())
    };

    if !has_sqlite && !needs_txt_import {
        return Ok(existing_enc);
    }

    // Step 2: Read legacy persistent sources without deleting anything yet.
    let sqlite_cookies = if has_sqlite {
        read_all_cookies_from_sqlite(&sqlite_path, now_unix)?
    } else {
        Vec::new()
    };

    let txt_cookies = if needs_txt_import {
        let raw = fs::read_to_string(&legacy_txt_path)
            .map_err(|err| CookieStoreError::CorruptedLegacySource(err.to_string()))?;
        parse_legacy_netscape_cookies(&raw, now_unix)
            .into_iter()
            .map(legacy_netscape_to_persisted)
            .collect()
    } else {
        Vec::new()
    };

    // Step 3: Merge in precedence order: existing `.enc` > `cookies.sqlite` > legacy `cookies`.
    let mut merged = Vec::new();
    let mut seen = HashSet::new();
    let mut changed = !has_enc;
    for (idx, source) in [existing_enc, sqlite_cookies, txt_cookies]
        .into_iter()
        .enumerate()
    {
        for cookie in sanitize_persistent_cookies(source, now_unix) {
            let k = (
                cookie.domain.clone(),
                cookie.name.clone(),
                cookie.path.clone(),
            );
            if seen.insert(k) && merged.len() < MAX_PERSISTENT_COOKIES {
                if idx > 0 {
                    changed = true;
                }
                merged.push(cookie);
            }
        }
    }

    // Step 4: Durably commit encrypted store and verify readback BEFORE removing legacy sources.
    if !merged.is_empty() && changed {
        let key = match existing_key {
            Some(k) => k,
            None => resolve_or_create_key_for_profile(profile_dir, key_store)?,
        };
        write_encrypted_persistent_file(&enc_path, &merged, now_unix, &key)?;
        let verified = read_encrypted_persistent_file(&enc_path, &key, now_unix)?;
        merged = verified;
    }

    // Step 5: Remove migrated plaintext legacy files only after durable encrypted commit.
    if has_sqlite {
        remove_sqlite_and_sidecars(&sqlite_path);
    }
    if has_txt && (needs_txt_import || has_sqlite || has_enc) {
        let _ = fs::remove_file(&legacy_txt_path);
    }
    if has_marker && !legacy_txt_path.is_file() {
        let _ = fs::remove_file(&marker_path);
    }

    Ok(merged)
}

/// Saves persistent cookies (preserving expiration timestamps and all attributes) encrypted under
/// the OS keyring cookie key.
///
/// Refuses to overwrite or delete an existing `persistent_cookies.enc` if the OS keyring is locked,
/// unavailable, missing the key, or if the existing file fails authentication.
pub fn save_persistent_cookies_with_store(
    profile_dir: &Path,
    cookies: &[PersistedCookie],
    now_unix: i64,
    key_store: &dyn CookieKeyStore,
) -> Result<(), CookieStoreError> {
    let _guard = lock_cookie_io();
    save_persistent_cookies_locked(profile_dir, cookies, now_unix, key_store)
}

/// Saves persistent cookies only if no clear/delete operation bumped the cookie snapshot
/// generation since `expected_generation` was captured. Returns `Ok(true)` if written,
/// `Ok(false)` if skipped as stale.
pub fn save_persistent_cookies_if_generation_with_store(
    profile_dir: &Path,
    cookies: &[PersistedCookie],
    now_unix: i64,
    expected_generation: u64,
    key_store: &dyn CookieKeyStore,
) -> Result<bool, CookieStoreError> {
    let _guard = lock_cookie_io();
    if current_snapshot_generation() != expected_generation {
        return Ok(false);
    }
    save_persistent_cookies_locked(profile_dir, cookies, now_unix, key_store)?;
    Ok(true)
}

fn save_persistent_cookies_locked(
    profile_dir: &Path,
    cookies: &[PersistedCookie],
    now_unix: i64,
    key_store: &dyn CookieKeyStore,
) -> Result<(), CookieStoreError> {
    let enc_path = persistent_cookies_enc_path(profile_dir);
    let sqlite_path = legacy_sqlite_cookies_path(profile_dir);
    let sanitized = sanitize_persistent_cookies(cookies.iter().cloned(), now_unix);

    if enc_path.is_file() {
        let key = key_store.get_key()?.ok_or(CookieStoreError::KeyMissing)?;
        let _ = read_encrypted_persistent_file(&enc_path, &key, now_unix)?;
        if sanitized.is_empty() {
            fs::remove_file(&enc_path).map_err(|err| CookieStoreError::Io(err.to_string()))?;
            return Ok(());
        }
        return write_encrypted_persistent_file(&enc_path, &sanitized, now_unix, &key);
    }

    if sanitized.is_empty() {
        if sqlite_path.is_file() {
            let _ = key_store.get_key()?;
        }
        return Ok(());
    }

    let key = resolve_or_create_key_for_profile(profile_dir, key_store)?;
    write_encrypted_persistent_file(&enc_path, &sanitized, now_unix, &key)
}

pub fn remove_session_cookies_for_host_with_store(
    profile_dir: &Path,
    host: &str,
    key_store: &dyn CookieKeyStore,
) -> Result<(), CookieStoreError> {
    bump_snapshot_generation();
    let existing = load_or_migrate_session_cookies(profile_dir, key_store)?;
    if existing.is_empty() {
        return Ok(());
    }
    let retained: Vec<PersistedSessionCookie> = existing
        .into_iter()
        .filter(|cookie| !crate::site_permissions::host_matches_site_domain(&cookie.domain, host))
        .collect();
    save_session_cookies_with_store(profile_dir, &retained, key_store)
}

pub fn remove_persistent_cookies_for_host_with_store(
    profile_dir: &Path,
    host: &str,
    now_unix: i64,
    key_store: &dyn CookieKeyStore,
) -> Result<(), CookieStoreError> {
    bump_snapshot_generation();
    let existing = load_or_migrate_persistent_cookies(profile_dir, now_unix, key_store)?;
    if existing.is_empty() {
        return Ok(());
    }
    let retained: Vec<PersistedCookie> = existing
        .into_iter()
        .filter(|cookie| !crate::site_permissions::host_matches_site_domain(&cookie.domain, host))
        .collect();
    save_persistent_cookies_with_store(profile_dir, &retained, now_unix, key_store)
}

pub fn remove_single_cookie_with_store(
    profile_dir: &Path,
    target_name: &str,
    target_domain: &str,
    target_path: &str,
    now_unix: i64,
    key_store: &dyn CookieKeyStore,
) -> Result<(), CookieStoreError> {
    bump_snapshot_generation();
    let target_path = normalize_path(target_path);

    if session_cookies_enc_path(profile_dir).is_file()
        || legacy_session_cookies_json_path(profile_dir).is_file()
    {
        let existing = load_or_migrate_session_cookies(profile_dir, key_store)?;
        let retained: Vec<PersistedSessionCookie> = existing
            .into_iter()
            .filter(|c| {
                !(c.name == target_name && c.domain == target_domain && c.path == target_path)
            })
            .collect();
        save_session_cookies_with_store(profile_dir, &retained, key_store)?;
    }

    if persistent_cookies_enc_path(profile_dir).is_file()
        || legacy_sqlite_cookies_path(profile_dir).is_file()
        || (legacy_netscape_cookies_path(profile_dir).is_file()
            && !legacy_migration_marker_path(profile_dir).is_file())
    {
        let existing = load_or_migrate_persistent_cookies(profile_dir, now_unix, key_store)?;
        let retained: Vec<PersistedCookie> = existing
            .into_iter()
            .filter(|c| {
                !(c.name == target_name && c.domain == target_domain && c.path == target_path)
            })
            .collect();
        save_persistent_cookies_with_store(profile_dir, &retained, now_unix, key_store)?;
    }

    Ok(())
}

/// Explicitly clears ONLY session cookie files (`session_cookies.enc` and legacy
/// `session_cookies.json`), preserving persistent cookies.
pub fn clear_session_cookie_files_explicit(profile_dir: &Path) {
    let _guard = lock_cookie_io();
    bump_snapshot_generation();
    let _ = fs::remove_file(session_cookies_enc_path(profile_dir));
    let _ = fs::remove_file(legacy_session_cookies_json_path(profile_dir));
}

/// Explicitly clears all app-managed cookie stores (encrypted session & persistent stores plus
/// any legacy plaintext cookie files) when the user requests Delete Browsing Data -> All time.
pub fn clear_all_cookie_stores_explicit(profile_dir: &Path) {
    let _guard = lock_cookie_io();
    bump_snapshot_generation();
    let _ = fs::remove_file(session_cookies_enc_path(profile_dir));
    let _ = fs::remove_file(legacy_session_cookies_json_path(profile_dir));
    let _ = fs::remove_file(persistent_cookies_enc_path(profile_dir));
    remove_sqlite_and_sidecars(&legacy_sqlite_cookies_path(profile_dir));
    let _ = fs::remove_file(legacy_netscape_cookies_path(profile_dir));
    let _ = fs::remove_file(legacy_migration_marker_path(profile_dir));
}

// Default OS-keyring-backed wrappers.

pub fn load_session_cookies_checked(
    profile_dir: &Path,
) -> Result<Vec<PersistedSessionCookie>, CookieStoreError> {
    load_or_migrate_session_cookies(profile_dir, &OsKeyringStore)
}

pub fn save_session_cookies_checked(
    profile_dir: &Path,
    cookies: &[PersistedSessionCookie],
) -> Result<(), CookieStoreError> {
    save_session_cookies_with_store(profile_dir, cookies, &OsKeyringStore)
}

pub fn save_session_cookies_if_generation_checked(
    profile_dir: &Path,
    cookies: &[PersistedSessionCookie],
    expected_generation: u64,
) -> Result<bool, CookieStoreError> {
    save_session_cookies_if_generation_with_store(
        profile_dir,
        cookies,
        expected_generation,
        &OsKeyringStore,
    )
}

pub fn load_persistent_cookies_checked(
    profile_dir: &Path,
    now_unix: i64,
) -> Result<Vec<PersistedCookie>, CookieStoreError> {
    load_or_migrate_persistent_cookies(profile_dir, now_unix, &OsKeyringStore)
}

pub fn save_persistent_cookies_checked(
    profile_dir: &Path,
    cookies: &[PersistedCookie],
    now_unix: i64,
) -> Result<(), CookieStoreError> {
    save_persistent_cookies_with_store(profile_dir, cookies, now_unix, &OsKeyringStore)
}

pub fn save_persistent_cookies_if_generation_checked(
    profile_dir: &Path,
    cookies: &[PersistedCookie],
    now_unix: i64,
    expected_generation: u64,
) -> Result<bool, CookieStoreError> {
    save_persistent_cookies_if_generation_with_store(
        profile_dir,
        cookies,
        now_unix,
        expected_generation,
        &OsKeyringStore,
    )
}

pub fn remove_persistent_cookies_for_host_checked(
    profile_dir: &Path,
    host: &str,
    now_unix: i64,
) -> Result<(), CookieStoreError> {
    remove_persistent_cookies_for_host_with_store(profile_dir, host, now_unix, &OsKeyringStore)
}

pub fn remove_session_cookies_for_host_checked(
    profile_dir: &Path,
    host: &str,
) -> Result<(), CookieStoreError> {
    remove_session_cookies_for_host_with_store(profile_dir, host, &OsKeyringStore)
}

pub fn remove_single_cookie_checked(
    profile_dir: &Path,
    target_name: &str,
    target_domain: &str,
    target_path: &str,
    now_unix: i64,
) -> Result<(), CookieStoreError> {
    remove_single_cookie_with_store(
        profile_dir,
        target_name,
        target_domain,
        target_path,
        now_unix,
        &OsKeyringStore,
    )
}
