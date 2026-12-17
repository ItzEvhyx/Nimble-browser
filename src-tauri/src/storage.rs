#[cfg(target_os = "linux")]
use std::cell::{Cell, RefCell};
use std::fs;
use std::path::{Path, PathBuf};
#[cfg(target_os = "linux")]
use std::time::Duration;
use std::time::{SystemTime, UNIX_EPOCH};

use serde::{Deserialize, Serialize};

const SESSION_COOKIES_VERSION: u32 = 1;
const MAX_SESSION_COOKIES: usize = 2000;
const SESSION_COOKIES_FILENAME: &str = "session_cookies.json";
const LEGACY_WRY_COOKIES_FILENAME: &str = "cookies";
const LEGACY_MIGRATION_MARKER: &str = ".cookies-migrated";

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PersistedSessionCookie {
    pub name: String,
    pub value: String,
    pub domain: String,
    pub path: String,
    pub secure: bool,
    pub http_only: bool,
    pub same_site: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
struct SessionCookieFile {
    version: u32,
    cookies: Vec<PersistedSessionCookie>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LegacyNetscapeCookie {
    pub name: String,
    pub value: String,
    pub domain: String,
    pub path: String,
    pub secure: bool,
    pub http_only: bool,
    pub expires_unix: i64,
}

pub fn session_cookies_path(profile_dir: &Path) -> PathBuf {
    profile_dir.join(SESSION_COOKIES_FILENAME)
}

pub fn load_session_cookies(profile_dir: &Path) -> Vec<PersistedSessionCookie> {
    let path = session_cookies_path(profile_dir);
    let Ok(raw) = fs::read_to_string(&path) else {
        return Vec::new();
    };
    let Ok(parsed) = serde_json::from_str::<SessionCookieFile>(&raw) else {
        return Vec::new();
    };
    parsed
        .cookies
        .into_iter()
        .filter(|c| !c.name.is_empty() && !c.domain.is_empty())
        .take(MAX_SESSION_COOKIES)
        .collect()
}

pub fn save_session_cookies(
    profile_dir: &Path,
    cookies: &[PersistedSessionCookie],
) -> Result<(), String> {
    fs::create_dir_all(profile_dir)
        .map_err(|err| format!("failed to create profile dir for session cookies: {err}"))?;
    let path = session_cookies_path(profile_dir);
    if cookies.is_empty() {
        let _ = fs::remove_file(&path);
        return Ok(());
    }
    let payload = SessionCookieFile {
        version: SESSION_COOKIES_VERSION,
        cookies: cookies.iter().take(MAX_SESSION_COOKIES).cloned().collect(),
    };
    let bytes = serde_json::to_vec(&payload)
        .map_err(|err| format!("failed to serialize session cookies: {err}"))?;
    let tmp = path.with_extension("json.tmp");
    fs::write(&tmp, &bytes)
        .map_err(|err| format!("failed to write temp session cookies: {err}"))?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let _ = fs::set_permissions(&tmp, fs::Permissions::from_mode(0o600));
    }
    fs::rename(&tmp, &path)
        .map_err(|err| format!("failed to commit session cookies file: {err}"))?;
    Ok(())
}

pub fn clear_session_cookies_file(profile_dir: &Path) {
    let _ = fs::remove_file(session_cookies_path(profile_dir));
}

pub fn remove_session_cookies_for_host(profile_dir: &Path, host: &str) {
    let existing = load_session_cookies(profile_dir);
    if existing.is_empty() {
        return;
    }
    let retained: Vec<PersistedSessionCookie> = existing
        .into_iter()
        .filter(|cookie| !crate::site_permissions::host_matches_site_domain(&cookie.domain, host))
        .collect();
    let _ = save_session_cookies(profile_dir, &retained);
}

/// Parses non-expired persistent cookies from a legacy Netscape/Mozilla `cookies` text file
/// created by wry's default `CookiePersistentStorage::Text`.
pub fn parse_legacy_netscape_cookies(raw: &str, now_unix: i64) -> Vec<LegacyNetscapeCookie> {
    let mut out = Vec::new();
    for line in raw.lines() {
        let trimmed = line.trim();
        if trimmed.is_empty() {
            continue;
        }
        let (http_only, body) = if let Some(rest) = trimmed.strip_prefix("#HttpOnly_") {
            (true, rest)
        } else if trimmed.starts_with('#') {
            continue;
        } else {
            (false, trimmed)
        };
        let parts: Vec<&str> = body.split('\t').collect();
        if parts.len() < 7 {
            continue;
        }
        let domain = parts[0].trim();
        let path = parts[2].trim();
        let secure = parts[3].eq_ignore_ascii_case("TRUE");
        let Ok(expires_unix) = parts[4].trim().parse::<i64>() else {
            continue;
        };
        let name = parts[5].trim();
        let value = parts[6];
        if domain.is_empty() || name.is_empty() || expires_unix <= now_unix {
            continue;
        }
        out.push(LegacyNetscapeCookie {
            name: name.to_string(),
            value: value.to_string(),
            domain: domain.to_string(),
            path: if path.is_empty() {
                "/".to_string()
            } else {
                path.to_string()
            },
            secure,
            http_only,
            expires_unix,
        });
    }
    out
}

fn now_unix_secs() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs() as i64)
        .unwrap_or(0)
}

#[cfg(target_os = "linux")]
pub mod linux {
    use super::*;
    use std::sync::{Arc, Mutex};
    use tauri::AppHandle;
    use webkit2gtk::{
        CacheModel, CookieAcceptPolicy, CookieManagerExt, CookiePersistentStorage, WebContext,
        WebContextExt, WebsiteData, WebsiteDataManager, WebsiteDataManagerExt,
        WebsiteDataManagerExtManual, WebsiteDataTypes,
    };

    struct RegularContextSlot {
        profile_dir: PathBuf,
        context: WebContext,
        persist_session_cookies: bool,
        save_scheduled: Rc<Cell<bool>>,
        dirty: Rc<Cell<bool>>,
        in_flight: Rc<Cell<bool>>,
    }

    use std::ffi::{CStr, CString, c_char, c_int, c_void};
    use std::ptr;
    use std::rc::Rc;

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

    struct SameSiteNoneCookieRow {
        name: String,
        value: String,
        host: String,
        path: String,
        expiry: i64,
        http_only: bool,
    }

    /// Reads the newest non-expired `SameSite=None; Secure` cookies directly from `cookies.sqlite`.
    ///
    /// Works around an upstream `libsoup3` `SoupCookieJarDB` bug where persisted `sameSite = 0`
    /// (`SOUP_SAME_SITE_POLICY_NONE`) rows are silently reloaded as `SameSite=Lax` on restart,
    /// which breaks cross-site session verification on sites like Pinterest (`_pinterest_sess`,
    /// `__Secure-s_a`, `tst`).
    fn read_samesite_none_cookies_from_sqlite(
        sqlite_path: &Path,
        now_unix: i64,
    ) -> Vec<SameSiteNoneCookieRow> {
        const SQLITE_OK: c_int = 0;
        const SQLITE_ROW: c_int = 100;
        const SQLITE_OPEN_READONLY: c_int = 0x0000_0001;

        if !sqlite_path.is_file() {
            return Vec::new();
        }
        let Ok(c_path) = CString::new(sqlite_path.to_string_lossy().as_bytes()) else {
            return Vec::new();
        };
        let mut db: *mut c_void = ptr::null_mut();
        let rc =
            unsafe { sqlite3_open_v2(c_path.as_ptr(), &mut db, SQLITE_OPEN_READONLY, ptr::null()) };
        if rc != SQLITE_OK || db.is_null() {
            if !db.is_null() {
                unsafe {
                    sqlite3_close(db);
                }
            }
            return Vec::new();
        }

        let sql = CString::new(
            "SELECT name, value, host, path, expiry, isHttpOnly \
             FROM moz_cookies \
             WHERE id IN ( \
               SELECT MAX(id) FROM moz_cookies \
               WHERE sameSite = 0 AND isSecure = 1 AND expiry > ?1 \
               GROUP BY host, name, path \
             )",
        )
        .expect("static SQL has no NUL");

        let mut stmt: *mut c_void = ptr::null_mut();
        let mut out = Vec::new();
        unsafe {
            if sqlite3_prepare_v2(db, sql.as_ptr(), -1, &mut stmt, ptr::null_mut()) == SQLITE_OK
                && !stmt.is_null()
            {
                let _ = sqlite3_bind_int64(stmt, 1, now_unix);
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
                while sqlite3_step(stmt) == SQLITE_ROW {
                    let (Some(name), Some(value), Some(host), Some(path)) = (
                        col_str(stmt, 0),
                        col_str(stmt, 1),
                        col_str(stmt, 2),
                        col_str(stmt, 3),
                    ) else {
                        continue;
                    };
                    let expiry = sqlite3_column_int64(stmt, 4);
                    let http_only = sqlite3_column_int64(stmt, 5) != 0;
                    if !name.is_empty() && !host.is_empty() && expiry > now_unix {
                        out.push(SameSiteNoneCookieRow {
                            name,
                            value,
                            host,
                            path: if path.is_empty() {
                                "/".to_string()
                            } else {
                                path
                            },
                            expiry,
                            http_only,
                        });
                    }
                }
                sqlite3_finalize(stmt);
            }
            sqlite3_close(db);
        }
        out
    }

    fn repair_samesite_none_cookies(cookie_mgr: &webkit2gtk::CookieManager, sqlite_path: &Path) {
        let rows = read_samesite_none_cookies_from_sqlite(sqlite_path, now_unix_secs());
        if rows.is_empty() {
            return;
        }
        let mgr = cookie_mgr.clone();
        let _ = block_on_with_timeout(
            async move {
                for row in rows {
                    let Ok(dt) = glib::DateTime::from_unix_utc(row.expiry) else {
                        continue;
                    };
                    let mut cookie =
                        soup::Cookie::new(&row.name, &row.value, &row.host, &row.path, -1);
                    cookie.set_expires(&dt);
                    cookie.set_secure(true);
                    cookie.set_http_only(row.http_only);
                    cookie.set_same_site_policy(soup::SameSitePolicy::None);
                    let _ = mgr.add_cookie_future(&mut cookie).await;
                }
            },
            Duration::from_secs(2),
        );
    }

    thread_local! {
        static REGULAR_CONTEXT: RefCell<Option<RegularContextSlot>> = const { RefCell::new(None) };
    }

    fn same_site_to_str(policy: soup::SameSitePolicy) -> &'static str {
        match policy {
            soup::SameSitePolicy::Strict => "strict",
            soup::SameSitePolicy::Lax => "lax",
            _ => "none",
        }
    }

    fn same_site_from_str(s: &str) -> soup::SameSitePolicy {
        match s {
            "strict" => soup::SameSitePolicy::Strict,
            "lax" => soup::SameSitePolicy::Lax,
            _ => soup::SameSitePolicy::None,
        }
    }

    fn soup_cookie_to_session(cookie: &mut soup::Cookie) -> Option<PersistedSessionCookie> {
        // Persistent cookies (expires.is_some()) are already persisted by SoupCookieJarDB
        // in cookies.sqlite; we only snapshot session cookies (expires.is_none()).
        if cookie.expires().is_some() {
            return None;
        }
        let name = cookie.name()?.to_string();
        let domain = cookie.domain()?.to_string();
        if name.is_empty() || domain.is_empty() {
            return None;
        }
        let value = cookie.value().map(|v| v.to_string()).unwrap_or_default();
        let path = cookie
            .path()
            .map(|p| p.to_string())
            .filter(|p| !p.is_empty())
            .unwrap_or_else(|| "/".to_string());
        Some(PersistedSessionCookie {
            name,
            value,
            domain,
            path,
            secure: cookie.is_secure(),
            http_only: cookie.is_http_only(),
            same_site: same_site_to_str(cookie.same_site_policy()).to_string(),
        })
    }

    fn session_cookie_to_soup(saved: &PersistedSessionCookie) -> soup::Cookie {
        // max_age = -1 creates a session cookie (no explicit expiration date).
        let mut cookie =
            soup::Cookie::new(&saved.name, &saved.value, &saved.domain, &saved.path, -1);
        cookie.set_secure(saved.secure);
        cookie.set_http_only(saved.http_only);
        cookie.set_same_site_policy(same_site_from_str(&saved.same_site));
        cookie
    }

    fn legacy_cookie_to_soup(legacy: &LegacyNetscapeCookie) -> Option<soup::Cookie> {
        let dt = glib::DateTime::from_unix_utc(legacy.expires_unix).ok()?;
        let mut cookie = soup::Cookie::new(
            &legacy.name,
            &legacy.value,
            &legacy.domain,
            &legacy.path,
            -1,
        );
        cookie.set_expires(&dt);
        cookie.set_secure(legacy.secure);
        cookie.set_http_only(legacy.http_only);
        Some(cookie)
    }

    /// Runs a GLib future on the GTK main context with a hard timeout so a stalled
    /// `WebKitNetworkProcess` can never freeze startup or prevent the browser window from closing.
    fn block_on_with_timeout<F>(future: F, timeout: Duration) -> Option<F::Output>
    where
        F: std::future::Future + 'static,
    {
        let main = glib::MainContext::default();
        let result: Rc<RefCell<Option<F::Output>>> = Rc::new(RefCell::new(None));
        let timed_out = Rc::new(Cell::new(false));
        let done_flag = Rc::new(Cell::new(false));

        let result_inner = Rc::clone(&result);
        let done_inner = Rc::clone(&done_flag);
        main.spawn_local(async move {
            let value = future.await;
            *result_inner.borrow_mut() = Some(value);
            done_inner.set(true);
            glib::MainContext::default().wakeup();
        });

        let timed_out_inner = Rc::clone(&timed_out);
        let timeout_id = glib::timeout_add_local_once(timeout, move || {
            timed_out_inner.set(true);
            glib::MainContext::default().wakeup();
        });

        while !done_flag.get() && !timed_out.get() {
            main.iteration(true);
        }

        if !timed_out.get() {
            timeout_id.remove();
        }
        result.borrow_mut().take()
    }

    #[allow(deprecated)]
    async fn fetch_all_cookies_async(cookie_mgr: webkit2gtk::CookieManager) -> Vec<soup::Cookie> {
        let domains = cookie_mgr
            .domains_with_cookies_future()
            .await
            .unwrap_or_default();
        let mut all = Vec::new();
        let mut seen = std::collections::HashSet::new();
        for domain in domains {
            let host = domain.trim_start_matches('.');
            if host.is_empty() {
                continue;
            }
            let uri = format!("https://{host}/");
            if let Ok(cookies) = cookie_mgr.cookies_future(&uri).await {
                for mut c in cookies {
                    let key = (
                        c.domain().map(|s| s.to_string()).unwrap_or_default(),
                        c.name().map(|s| s.to_string()).unwrap_or_default(),
                        c.path().map(|s| s.to_string()).unwrap_or_default(),
                    );
                    if seen.insert(key) {
                        all.push(c);
                    }
                }
            }
        }
        all
    }

    fn fetch_all_cookies_bounded(
        cookie_mgr: &webkit2gtk::CookieManager,
        timeout: Duration,
    ) -> Option<Vec<soup::Cookie>> {
        let mgr = cookie_mgr.clone();
        block_on_with_timeout(fetch_all_cookies_async(mgr), timeout)
    }

    fn save_session_cookies_from_soup(mut cookies: Vec<soup::Cookie>, profile_dir: PathBuf) {
        let session: Vec<PersistedSessionCookie> = cookies
            .iter_mut()
            .filter_map(soup_cookie_to_session)
            .collect();
        let _ = std::thread::Builder::new()
            .name("nimble-cookie-save".to_string())
            .spawn(move || {
                let _ = save_session_cookies(&profile_dir, &session);
            });
    }

    fn snapshot_session_cookies_async(
        cookie_mgr: webkit2gtk::CookieManager,
        profile_dir: PathBuf,
        dirty: Rc<Cell<bool>>,
        in_flight: Rc<Cell<bool>>,
    ) {
        if in_flight.replace(true) {
            return;
        }
        dirty.set(false);
        glib::MainContext::default().spawn_local(async move {
            let cookies = fetch_all_cookies_async(cookie_mgr).await;
            let persist = REGULAR_CONTEXT.with(|s| {
                s.borrow()
                    .as_ref()
                    .is_some_and(|c| c.persist_session_cookies)
            });
            if persist {
                save_session_cookies_from_soup(cookies, profile_dir);
            }
            in_flight.set(false);
        });
    }

    /// Creates a unified, fully pre-configured persistent WebKitGTK `WebContext` for a profile
    /// directory BEFORE any WebView or network request runs.
    ///
    /// Guarantees:
    /// - `base_data_directory` and `base_cache_directory` both point to `profile_dir`
    ///   (localStorage, IndexedDB, ServiceWorkers, CacheStorage, HSTS, MediaKeys).
    /// - `cookies.sqlite` (`CookiePersistentStorage::Sqlite`) is attached before the first request,
    ///   eliminating the wry `cookies` (Text) race that logged users out of sites like Pinterest.
    /// - ITP is disabled so WebKit does not purge 7-day-old auth cookies / localStorage / IndexedDB.
    /// - `MemoryPressureSettings` are attached so heavy sites purge decoded buffers cleanly.
    /// - Legacy wry `cookies` text file (if any) is migrated once into `cookies.sqlite`.
    /// - Saved session cookies are restored before the first navigation when `restore_session_cookies` is true.
    pub fn build_persistent_context(
        profile_dir: &Path,
        restore_session_cookies: bool,
        block_third_party_cookies: bool,
    ) -> WebContext {
        let _ = fs::create_dir_all(profile_dir);
        let favicons_dir = profile_dir.join("favicons");
        let _ = fs::create_dir_all(&favicons_dir);

        let mps = crate::build_memory_pressure_settings();
        static NETWORK_PRESSURE_INIT: std::sync::Once = std::sync::Once::new();
        NETWORK_PRESSURE_INIT.call_once(|| {
            let mut net_mps = crate::build_network_memory_pressure_settings();
            WebsiteDataManager::set_memory_pressure_settings(&mut net_mps);
        });

        let data_manager = WebsiteDataManager::builder()
            .base_data_directory(profile_dir.to_string_lossy())
            .base_cache_directory(profile_dir.to_string_lossy())
            .build();
        data_manager.set_itp_enabled(false);

        if let Some(cookie_mgr) = data_manager.cookie_manager() {
            let sqlite_path = profile_dir.join("cookies.sqlite");
            cookie_mgr.set_persistent_storage(
                &sqlite_path.to_string_lossy(),
                CookiePersistentStorage::Sqlite,
            );
            cookie_mgr.set_accept_policy(if block_third_party_cookies {
                CookieAcceptPolicy::NoThirdParty
            } else {
                CookieAcceptPolicy::Always
            });
        }

        let context = WebContext::builder()
            .website_data_manager(&data_manager)
            .memory_pressure_settings(&mps)
            .build();
        crate::attach_procname_web_extension(&context);
        context.set_cache_model(CacheModel::DocumentBrowser);
        context.set_favicon_database_directory(Some(&favicons_dir.to_string_lossy()));

        if let Some(cookie_mgr) = data_manager.cookie_manager() {
            let sqlite_path = profile_dir.join("cookies.sqlite");

            // One-time migration from wry's legacy `cookies` text file if present.
            let legacy_path = profile_dir.join(LEGACY_WRY_COOKIES_FILENAME);
            let marker_path = profile_dir.join(LEGACY_MIGRATION_MARKER);
            if legacy_path.is_file() && !marker_path.exists() {
                if let Ok(raw) = fs::read_to_string(&legacy_path) {
                    let legacy_cookies = parse_legacy_netscape_cookies(&raw, now_unix_secs());
                    if !legacy_cookies.is_empty() {
                        // Only import cookies whose (domain, name, path) are not already in cookies.sqlite.
                        let existing: std::collections::HashSet<(String, String, String)> =
                            fetch_all_cookies_bounded(&cookie_mgr, Duration::from_secs(2))
                                .unwrap_or_default()
                                .into_iter()
                                .filter_map(|mut c| {
                                    Some((
                                        c.domain()?.to_string(),
                                        c.name()?.to_string(),
                                        c.path()?.to_string(),
                                    ))
                                })
                                .collect();
                        let to_add: Vec<soup::Cookie> = legacy_cookies
                            .into_iter()
                            .filter(|legacy| {
                                let key = (
                                    legacy.domain.clone(),
                                    legacy.name.clone(),
                                    legacy.path.clone(),
                                );
                                !existing.contains(&key)
                            })
                            .filter_map(|legacy| legacy_cookie_to_soup(&legacy))
                            .collect();
                        if !to_add.is_empty() {
                            let mgr_add = cookie_mgr.clone();
                            let _ = block_on_with_timeout(
                                async move {
                                    for mut soup_cookie in to_add {
                                        let _ = mgr_add.add_cookie_future(&mut soup_cookie).await;
                                    }
                                },
                                Duration::from_secs(2),
                            );
                        }
                    }
                }
                let _ = fs::write(&marker_path, b"migrated\n");
            }

            // Repair `SameSite=None; Secure` cookies that libsoup3 SoupCookieJarDB degrades
            // to `SameSite=Lax` when loading `cookies.sqlite` on startup (root cause of
            // Pinterest `_pinterest_sess` / `__Secure-s_a` / `tst` session logouts).
            repair_samesite_none_cookies(&cookie_mgr, &sqlite_path);

            if restore_session_cookies {
                let saved = load_session_cookies(profile_dir);
                if !saved.is_empty() {
                    let mgr_restore = cookie_mgr.clone();
                    let _ = block_on_with_timeout(
                        async move {
                            for entry in saved {
                                let mut soup_cookie = session_cookie_to_soup(&entry);
                                let _ = mgr_restore.add_cookie_future(&mut soup_cookie).await;
                            }
                        },
                        Duration::from_secs(2),
                    );
                }
            } else {
                clear_session_cookies_file(profile_dir);
            }
        }

        context
    }

    pub fn regular_context(
        app: &AppHandle,
        profile_dir: &Path,
        restore_session_cookies: bool,
        block_third_party_cookies: bool,
    ) -> WebContext {
        // Check for an existing context and release the RefCell borrow BEFORE building a new
        // context (whose startup cookie restore pumps the GLib main loop).
        let cached = REGULAR_CONTEXT.with(|slot| {
            let borrow = slot.borrow();
            borrow
                .as_ref()
                .filter(|existing| existing.profile_dir == profile_dir)
                .map(|existing| existing.context.clone())
        });
        if let Some(existing) = cached {
            return existing;
        }

        let context = build_persistent_context(
            profile_dir,
            restore_session_cookies,
            block_third_party_cookies,
        );
        crate::attach_webkit_downloads(app, &context, None);

        let save_scheduled = Rc::new(Cell::new(false));
        let dirty = Rc::new(Cell::new(false));
        let in_flight = Rc::new(Cell::new(false));
        if let Some(cookie_mgr) = context
            .website_data_manager()
            .and_then(|dm| dm.cookie_manager())
        {
            let scheduled = Rc::clone(&save_scheduled);
            let dirty_cb = Rc::clone(&dirty);
            let in_flight_cb = Rc::clone(&in_flight);
            let dir = profile_dir.to_path_buf();
            let mgr_weak = glib::prelude::ObjectExt::downgrade(&cookie_mgr);
            cookie_mgr.connect_changed(move |_| {
                dirty_cb.set(true);
                if scheduled.replace(true) {
                    return;
                }
                let scheduled_inner = Rc::clone(&scheduled);
                let dirty_inner = Rc::clone(&dirty_cb);
                let in_flight_inner = Rc::clone(&in_flight_cb);
                let dir_inner = dir.clone();
                let mgr_weak_inner = mgr_weak.clone();
                glib::timeout_add_local_once(Duration::from_secs(2), move || {
                    scheduled_inner.set(false);
                    let persist = REGULAR_CONTEXT.with(|s| {
                        s.borrow()
                            .as_ref()
                            .is_some_and(|c| c.persist_session_cookies)
                    });
                    if !persist {
                        return;
                    }
                    if let Some(mgr) = mgr_weak_inner.upgrade() {
                        snapshot_session_cookies_async(
                            mgr,
                            dir_inner,
                            dirty_inner,
                            in_flight_inner,
                        );
                    }
                });
            });
        }

        REGULAR_CONTEXT.with(|slot| {
            *slot.borrow_mut() = Some(RegularContextSlot {
                profile_dir: profile_dir.to_path_buf(),
                context: context.clone(),
                persist_session_cookies: restore_session_cookies,
                save_scheduled,
                dirty,
                in_flight,
            });
        });
        context
    }

    pub fn set_cookie_accept_policy(app: &AppHandle, block_third_party_cookies: bool) {
        let _ = app.run_on_main_thread(move || {
            REGULAR_CONTEXT.with(|slot| {
                if let Some(existing) = slot.borrow().as_ref()
                    && let Some(cookie_mgr) = existing
                        .context
                        .website_data_manager()
                        .and_then(|dm| dm.cookie_manager())
                {
                    cookie_mgr.set_accept_policy(if block_third_party_cookies {
                        CookieAcceptPolicy::NoThirdParty
                    } else {
                        CookieAcceptPolicy::Always
                    });
                }
            });
        });
    }

    pub fn set_persist_session_cookies(app: &AppHandle, persist: bool) {
        let _ = app.run_on_main_thread(move || {
            REGULAR_CONTEXT.with(|slot| {
                if let Some(existing) = slot.borrow_mut().as_mut() {
                    existing.persist_session_cookies = persist;
                    if !persist {
                        clear_session_cookies_file(&existing.profile_dir);
                    }
                }
            });
        });
    }

    /// Best-effort bounded session-cookie flush on browser shutdown so QR/OAuth session tokens
    /// survive restarts without ever hanging shutdown or holding `REGULAR_CONTEXT` across
    /// GLib main-loop iterations.
    pub fn flush_session_cookies_sync(app: &AppHandle) {
        let _ = crate::run_on_gtk_main_sync(app, || {
            let flush_target = REGULAR_CONTEXT.with(|slot| {
                let borrow = slot.borrow();
                let existing = borrow.as_ref()?;
                existing.save_scheduled.set(false);
                if !existing.persist_session_cookies {
                    return Some((existing.profile_dir.clone(), false, None, false));
                }
                let is_dirty = existing.dirty.replace(false);
                let mgr = existing
                    .context
                    .website_data_manager()
                    .and_then(|dm| dm.cookie_manager());
                Some((existing.profile_dir.clone(), true, mgr, is_dirty))
            });

            let Some((profile_dir, persist, cookie_mgr, is_dirty)) = flush_target else {
                return Ok(());
            };
            if !persist {
                clear_session_cookies_file(&profile_dir);
                return Ok(());
            }
            if !is_dirty {
                return Ok(());
            }
            if let Some(mgr) = cookie_mgr
                && let Some(mut cookies) =
                    fetch_all_cookies_bounded(&mgr, Duration::from_millis(350))
            {
                let session: Vec<PersistedSessionCookie> = cookies
                    .iter_mut()
                    .filter_map(soup_cookie_to_session)
                    .collect();
                let _ = save_session_cookies(&profile_dir, &session);
            }
            Ok(())
        });
    }

    fn describe_website_data_types(types: WebsiteDataTypes) -> Vec<String> {
        let mut labels = Vec::new();
        if types.contains(WebsiteDataTypes::COOKIES) {
            labels.push("Cookies".to_string());
        }
        if types.contains(WebsiteDataTypes::LOCAL_STORAGE) {
            labels.push("Local storage".to_string());
        }
        if types.contains(WebsiteDataTypes::SESSION_STORAGE) {
            labels.push("Session storage".to_string());
        }
        if types.contains(WebsiteDataTypes::INDEXEDDB_DATABASES) {
            labels.push("IndexedDB".to_string());
        }
        if types.contains(WebsiteDataTypes::SERVICE_WORKER_REGISTRATIONS) {
            labels.push("Service workers".to_string());
        }
        if types.intersects(
            WebsiteDataTypes::DISK_CACHE
                | WebsiteDataTypes::MEMORY_CACHE
                | WebsiteDataTypes::DOM_CACHE
                | WebsiteDataTypes::OFFLINE_APPLICATION_CACHE,
        ) {
            labels.push("Cache".to_string());
        }
        if types.contains(WebsiteDataTypes::WEBSQL_DATABASES) {
            labels.push("WebSQL".to_string());
        }
        labels
    }

    fn wait_for_data_manager_op<F>(start: F) -> Result<(), String>
    where
        F: FnOnce(Box<dyn FnOnce(Result<(), glib::Error>) + Send + 'static>),
    {
        let done: Arc<Mutex<Option<Result<(), String>>>> = Arc::new(Mutex::new(None));
        let done_cb = Arc::clone(&done);
        start(Box::new(move |res| {
            let mapped = res.map_err(|err| err.to_string());
            if let Ok(mut guard) = done_cb.lock() {
                *guard = Some(mapped);
            }
            // Wake the GLib main loop immediately in case completion happened on a worker thread.
            glib::MainContext::default().wakeup();
        }));
        let main = glib::MainContext::default();
        loop {
            if let Ok(mut guard) = done.lock()
                && let Some(res) = guard.take()
            {
                return res;
            }
            main.iteration(true);
        }
    }

    pub fn clear_website_data_sync(
        context: &WebContext,
        types: WebsiteDataTypes,
        timespan_secs: Option<u64>,
    ) -> Result<(), String> {
        let Some(dm) = context.website_data_manager() else {
            return Ok(());
        };
        let span = match timespan_secs {
            None => glib::TimeSpan::from_seconds(0),
            Some(secs) => {
                glib::TimeSpan::from_seconds(secs.min(i64::MAX as u64 / 1_000_000) as i64)
            }
        };
        wait_for_data_manager_op(|cb| {
            dm.clear(types, span, None::<&gio::Cancellable>, cb);
        })
    }

    pub fn resnapshot_regular_session_cookies(profile_dir: &Path, context: &WebContext) {
        let flags = REGULAR_CONTEXT.with(|s| {
            s.borrow()
                .as_ref()
                .filter(|c| c.persist_session_cookies && c.profile_dir == profile_dir)
                .map(|c| (Rc::clone(&c.dirty), Rc::clone(&c.in_flight)))
        });
        let Some((dirty, in_flight)) = flags else {
            return;
        };
        if let Some(cookie_mgr) = context
            .website_data_manager()
            .and_then(|dm| dm.cookie_manager())
        {
            snapshot_session_cookies_async(cookie_mgr, profile_dir.to_path_buf(), dirty, in_flight);
        }
    }

    pub fn inspect_site_storage_and_cookies(
        context: &WebContext,
        url: &str,
        host: &str,
    ) -> (
        Vec<crate::site_permissions::SiteCookieInfo>,
        u64,
        Vec<String>,
    ) {
        use crate::site_permissions::{SiteCookieInfo, host_matches_site_domain};

        let Some(dm) = context.website_data_manager() else {
            return (Vec::new(), 0, Vec::new());
        };
        let main = glib::MainContext::default();

        let mut cookies_out = Vec::new();
        if let Some(cookie_mgr) = dm.cookie_manager() {
            let mut seen = std::collections::HashSet::new();
            let mut query_uris = Vec::new();
            if !url.is_empty() {
                query_uris.push(url.to_string());
            }
            let https_root = format!("https://{host}/");
            if !query_uris.contains(&https_root) {
                query_uris.push(https_root);
            }
            for query_uri in query_uris {
                if let Ok(list) = main.block_on(cookie_mgr.cookies_future(&query_uri)) {
                    for mut c in list {
                        let name = c.name().map(|s| s.to_string()).unwrap_or_default();
                        let domain = c.domain().map(|s| s.to_string()).unwrap_or_default();
                        let path = c
                            .path()
                            .map(|s| s.to_string())
                            .filter(|s| !s.is_empty())
                            .unwrap_or_else(|| "/".to_string());
                        if name.is_empty() || domain.is_empty() {
                            continue;
                        }
                        if !seen.insert((domain.clone(), name.clone(), path.clone())) {
                            continue;
                        }
                        let expires_at_ms = c.expires().map(|dt| dt.to_unix().saturating_mul(1000));
                        cookies_out.push(SiteCookieInfo {
                            name,
                            domain,
                            path,
                            secure: c.is_secure(),
                            http_only: c.is_http_only(),
                            same_site: same_site_to_str(c.same_site_policy()).to_string(),
                            is_session: expires_at_ms.is_none(),
                            expires_at_ms,
                        });
                    }
                }
            }
            cookies_out.sort_by(|a, b| a.name.cmp(&b.name).then_with(|| a.domain.cmp(&b.domain)));
        }

        let mut total_bytes: u64 = 0;
        let mut combined_types = WebsiteDataTypes::empty();
        if let Ok(entries) = main.block_on(dm.fetch_future(WebsiteDataTypes::ALL)) {
            for entry in entries {
                let Some(entry_name) = entry.name().map(|n| n.to_string()) else {
                    continue;
                };
                if host_matches_site_domain(&entry_name, host) {
                    let entry_types = entry.types();
                    combined_types |= entry_types;
                    total_bytes = total_bytes.saturating_add(entry.size(entry_types));
                }
            }
        }

        let type_labels = describe_website_data_types(combined_types);
        (cookies_out, total_bytes, type_labels)
    }

    pub fn delete_site_cookie_sync(
        context: &WebContext,
        profile_dir: Option<&Path>,
        url: &str,
        target_name: &str,
        target_domain: &str,
        target_path: &str,
    ) -> Result<bool, String> {
        let Some(cookie_mgr) = context
            .website_data_manager()
            .and_then(|dm| dm.cookie_manager())
        else {
            return Ok(false);
        };
        let main = glib::MainContext::default();
        let mut deleted = false;
        let mut query_uris = vec![url.to_string()];
        let clean_dom = target_domain.trim_start_matches('.');
        if !clean_dom.is_empty() {
            let root = format!("https://{clean_dom}/");
            if !query_uris.contains(&root) {
                query_uris.push(root);
            }
        }
        for query_uri in query_uris {
            if let Ok(list) = main.block_on(cookie_mgr.cookies_future(&query_uri)) {
                for mut cookie in list {
                    let name = cookie.name().map(|s| s.to_string()).unwrap_or_default();
                    let domain = cookie.domain().map(|s| s.to_string()).unwrap_or_default();
                    let path = cookie
                        .path()
                        .map(|s| s.to_string())
                        .filter(|s| !s.is_empty())
                        .unwrap_or_else(|| "/".to_string());
                    if name == target_name && domain == target_domain && path == target_path {
                        let _ = main.block_on(cookie_mgr.delete_cookie_future(&mut cookie));
                        deleted = true;
                    }
                }
            }
        }
        if deleted && let Some(dir) = profile_dir {
            resnapshot_regular_session_cookies(dir, context);
        }
        Ok(deleted)
    }

    pub fn clear_site_data_sync(
        context: &WebContext,
        profile_dir: Option<&Path>,
        url: &str,
        host: &str,
    ) -> Result<(), String> {
        use crate::site_permissions::host_matches_site_domain;

        let Some(dm) = context.website_data_manager() else {
            return Ok(());
        };
        let main = glib::MainContext::default();

        if let Some(cookie_mgr) = dm.cookie_manager() {
            // Delete matching cookies via CookieManager (handles both exact and parent domain cookies).
            let mut query_uris = Vec::new();
            if !url.is_empty() {
                query_uris.push(url.to_string());
            }
            let https_root = format!("https://{host}/");
            if !query_uris.contains(&https_root) {
                query_uris.push(https_root);
            }
            for query_uri in query_uris {
                if let Ok(list) = main.block_on(cookie_mgr.cookies_future(&query_uri)) {
                    for mut cookie in list {
                        let _ = main.block_on(cookie_mgr.delete_cookie_future(&mut cookie));
                    }
                }
            }
            #[allow(deprecated)]
            {
                cookie_mgr.delete_cookies_for_domain(host);
            }
        }

        if let Ok(entries) = main.block_on(dm.fetch_future(WebsiteDataTypes::ALL)) {
            let matching: Vec<WebsiteData> = entries
                .into_iter()
                .filter(|entry| {
                    entry
                        .name()
                        .map(|n| host_matches_site_domain(n.as_str(), host))
                        .unwrap_or(false)
                })
                .collect();
            if !matching.is_empty() {
                let refs: Vec<&WebsiteData> = matching.iter().collect();
                let _ = wait_for_data_manager_op(|cb| {
                    dm.remove(WebsiteDataTypes::ALL, &refs, None::<&gio::Cancellable>, cb);
                });
            }
        }

        if let Some(dir) = profile_dir {
            remove_session_cookies_for_host(dir, host);
            resnapshot_regular_session_cookies(dir, context);
        }
        Ok(())
    }

    pub fn measure_browsing_data_sync(context: &WebContext) -> (usize, u64) {
        let Some(dm) = context.website_data_manager() else {
            return (0, 0);
        };
        let main = glib::MainContext::default();
        let site_data_types = WebsiteDataTypes::COOKIES
            | WebsiteDataTypes::LOCAL_STORAGE
            | WebsiteDataTypes::SESSION_STORAGE
            | WebsiteDataTypes::INDEXEDDB_DATABASES
            | WebsiteDataTypes::WEBSQL_DATABASES
            | WebsiteDataTypes::SERVICE_WORKER_REGISTRATIONS;
        let cache_types = WebsiteDataTypes::DISK_CACHE
            | WebsiteDataTypes::MEMORY_CACHE
            | WebsiteDataTypes::OFFLINE_APPLICATION_CACHE
            | WebsiteDataTypes::DOM_CACHE;

        let mut cookie_sites = 0usize;
        let mut cache_bytes = 0u64;
        if let Ok(entries) = main.block_on(dm.fetch_future(WebsiteDataTypes::ALL)) {
            for entry in entries {
                let t = entry.types();
                if t.intersects(site_data_types) {
                    cookie_sites = cookie_sites.saturating_add(1);
                }
                if t.intersects(cache_types) {
                    cache_bytes = cache_bytes.saturating_add(entry.size(cache_types));
                }
            }
        }
        (cookie_sites, cache_bytes)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicU64, Ordering};

    static TEST_COUNTER: AtomicU64 = AtomicU64::new(0);

    fn temp_profile_dir(tag: &str) -> PathBuf {
        let id = TEST_COUNTER.fetch_add(1, Ordering::Relaxed);
        let dir = std::env::temp_dir().join(format!(
            "nimble-storage-test-{tag}-{}-{id}",
            std::process::id()
        ));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).expect("create temp profile dir");
        dir
    }

    #[test]
    fn roundtrips_session_cookies_and_clears_when_empty() {
        let dir = temp_profile_dir("roundtrip");
        let cookies = vec![PersistedSessionCookie {
            name: "_pinterest_sess".to_string(),
            value: "tok123".to_string(),
            domain: ".pinterest.com".to_string(),
            path: "/".to_string(),
            secure: true,
            http_only: true,
            same_site: "lax".to_string(),
        }];
        save_session_cookies(&dir, &cookies).expect("save session cookies");
        assert_eq!(load_session_cookies(&dir), cookies);

        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let mode = fs::metadata(session_cookies_path(&dir))
                .expect("metadata")
                .permissions()
                .mode()
                & 0o777;
            assert_eq!(mode, 0o600);
        }

        save_session_cookies(&dir, &[]).expect("clear on empty");
        assert!(!session_cookies_path(&dir).exists());
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn parses_legacy_netscape_cookies_skipping_expired_and_comments() {
        let raw = "\
# Netscape HTTP Cookie File
.pinterest.com\tTRUE\t/\tTRUE\t2000000000\t_auth\t1
#HttpOnly_.pinterest.com\tTRUE\t/\tTRUE\t2000000000\t_pinterest_sess\tsecret_tok
.expired.com\tTRUE\t/\tFALSE\t1000\told\tval
";
        let parsed = parse_legacy_netscape_cookies(raw, 1_700_000_000);
        assert_eq!(parsed.len(), 2);
        assert_eq!(parsed[0].name, "_auth");
        assert!(!parsed[0].http_only);
        assert!(parsed[0].secure);
        assert_eq!(parsed[1].name, "_pinterest_sess");
        assert!(parsed[1].http_only);
        assert_eq!(parsed[1].value, "secret_tok");
    }
}
