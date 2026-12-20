#![cfg(target_os = "linux")]

//! Isolated live Phase 7 cookie protection integration suite on Linux WebKitGTK.
//!
//! Uses a disposable temporary directory for `HOME`/`XDG_*`/profiles and an in-memory
//! `keyring::credential::CredentialBuilderApi` registered via
//! `keyring::set_default_credential_builder` so production `OsKeyringStore` runs with zero
//! product bypasses and zero access to the user's real OS secret store or browser profile.

use std::collections::HashMap;
use std::ffi::{CString, c_char, c_int, c_void};
use std::fs;
use std::io::{Read, Write};
use std::net::TcpListener;
use std::os::unix::fs::PermissionsExt;
use std::path::Path;
use std::ptr;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use keyring::credential::{
    Credential, CredentialApi, CredentialBuilder, CredentialBuilderApi, CredentialPersistence,
};
use nimble_lib::build_private_ephemeral_context;
use nimble_lib::storage::cookie_jar::{
    legacy_netscape_cookies_path, legacy_session_cookies_json_path, legacy_sqlite_cookies_path,
};
use nimble_lib::storage::linux::{
    build_persistent_context, clear_site_data_sync, clear_website_data_sync,
    delete_site_cookie_sync, snapshot_context_cookies_sync,
};
use nimble_lib::storage::{
    COOKIE_KEYRING_ACCOUNT, COOKIE_KEYRING_SERVICE, CookieStoreError,
    clear_all_cookie_stores_explicit, persistent_cookies_path, session_cookies_path,
};
use webkit2gtk::{
    CookieManagerExt, LoadEvent, WebContextExt, WebView, WebViewExt, WebsiteDataManagerExt,
    WebsiteDataTypes,
};

#[derive(Default)]
struct MockKeyringState {
    entries: Mutex<HashMap<(String, String), Vec<u8>>>,
    locked: AtomicBool,
}

impl MockKeyringState {
    fn set_locked(&self, locked: bool) {
        self.locked.store(locked, Ordering::SeqCst);
    }

    fn take_cookie_key(&self) -> Option<Vec<u8>> {
        self.entries.lock().unwrap().remove(&(
            COOKIE_KEYRING_SERVICE.to_string(),
            COOKIE_KEYRING_ACCOUNT.to_string(),
        ))
    }

    fn set_cookie_key(&self, raw: Vec<u8>) {
        self.entries.lock().unwrap().insert(
            (
                COOKIE_KEYRING_SERVICE.to_string(),
                COOKIE_KEYRING_ACCOUNT.to_string(),
            ),
            raw,
        );
    }

    fn has_cookie_key(&self) -> bool {
        self.entries.lock().unwrap().contains_key(&(
            COOKIE_KEYRING_SERVICE.to_string(),
            COOKIE_KEYRING_ACCOUNT.to_string(),
        ))
    }

    fn has_vault_key(&self) -> bool {
        self.entries
            .lock()
            .unwrap()
            .contains_key(&("nimble-browser".to_string(), "vault-master-key".to_string()))
    }
}

struct MockCredential {
    state: Arc<MockKeyringState>,
    key: (String, String),
}

impl CredentialApi for MockCredential {
    fn set_password(&self, password: &str) -> keyring::Result<()> {
        self.set_secret(password.as_bytes())
    }

    fn set_secret(&self, secret: &[u8]) -> keyring::Result<()> {
        if self.state.locked.load(Ordering::SeqCst) {
            return Err(keyring::Error::NoStorageAccess(Box::new(
                std::io::Error::new(std::io::ErrorKind::PermissionDenied, "mock keyring locked"),
            )));
        }
        self.state
            .entries
            .lock()
            .unwrap()
            .insert(self.key.clone(), secret.to_vec());
        Ok(())
    }

    fn get_password(&self) -> keyring::Result<String> {
        let bytes = self.get_secret()?;
        String::from_utf8(bytes).map_err(|e| keyring::Error::BadEncoding(e.into_bytes()))
    }

    fn get_secret(&self) -> keyring::Result<Vec<u8>> {
        if self.state.locked.load(Ordering::SeqCst) {
            return Err(keyring::Error::NoStorageAccess(Box::new(
                std::io::Error::new(std::io::ErrorKind::PermissionDenied, "mock keyring locked"),
            )));
        }
        self.state
            .entries
            .lock()
            .unwrap()
            .get(&self.key)
            .cloned()
            .ok_or(keyring::Error::NoEntry)
    }

    fn delete_credential(&self) -> keyring::Result<()> {
        if self.state.locked.load(Ordering::SeqCst) {
            return Err(keyring::Error::NoStorageAccess(Box::new(
                std::io::Error::new(std::io::ErrorKind::PermissionDenied, "mock keyring locked"),
            )));
        }
        self.state
            .entries
            .lock()
            .unwrap()
            .remove(&self.key)
            .map(|_| ())
            .ok_or(keyring::Error::NoEntry)
    }

    fn as_any(&self) -> &dyn std::any::Any {
        self
    }

    fn debug_fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("MockCredential([REDACTED])")
    }
}

struct MockCredentialBuilder(Arc<MockKeyringState>);

impl CredentialBuilderApi for MockCredentialBuilder {
    fn build(
        &self,
        _target: Option<&str>,
        service: &str,
        user: &str,
    ) -> keyring::Result<Box<Credential>> {
        Ok(Box::new(MockCredential {
            state: Arc::clone(&self.0),
            key: (service.to_string(), user.to_string()),
        }))
    }

    fn as_any(&self) -> &dyn std::any::Any {
        self
    }

    fn persistence(&self) -> CredentialPersistence {
        CredentialPersistence::ProcessOnly
    }
}

fn scan_dir_for_plaintext_markers(dir: &Path, markers: &[&[u8]]) -> Vec<String> {
    let mut hits = Vec::new();
    let mut stack = vec![dir.to_path_buf()];
    while let Some(cur) = stack.pop() {
        let Ok(entries) = fs::read_dir(&cur) else {
            continue;
        };
        for entry in entries.flatten() {
            let path = entry.path();
            if path.is_dir() {
                stack.push(path);
            } else if let Ok(bytes) = fs::read(&path) {
                for marker in markers {
                    if bytes.windows(marker.len()).any(|w| w == *marker) {
                        hits.push(format!(
                            "{} contains {:?}",
                            path.display(),
                            String::from_utf8_lossy(marker)
                        ));
                    }
                }
            }
        }
    }
    hits
}

fn pump_until(timeout: Duration, mut cond: impl FnMut() -> bool) -> bool {
    let main = glib::MainContext::default();
    let deadline = Instant::now() + timeout;
    while Instant::now() < deadline {
        if cond() {
            return true;
        }
        main.iteration(false);
        thread::sleep(Duration::from_millis(10));
    }
    cond()
}

fn now_unix_secs() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs() as i64)
        .unwrap_or(0)
}

fn seed_legacy_sqlite(sqlite_path: &Path, now_unix: i64) {
    #[link(name = "sqlite3")]
    unsafe extern "C" {
        fn sqlite3_open(filename: *const c_char, pp_db: *mut *mut c_void) -> c_int;
        fn sqlite3_exec(
            db: *mut c_void,
            sql: *const c_char,
            cb: *const c_void,
            arg: *mut c_void,
            errmsg: *mut *mut c_char,
        ) -> c_int;
        fn sqlite3_close(db: *mut c_void) -> c_int;
    }

    let exp_future = now_unix + 86_400 * 30;
    let exp_past = now_unix - 3600;
    let sql = format!(
        "CREATE TABLE moz_cookies (id INTEGER PRIMARY KEY, name TEXT, value TEXT, host TEXT, path TEXT, expiry INTEGER, lastAccessed INTEGER, isSecure INTEGER, isHttpOnly INTEGER, sameSite INTEGER);\
         INSERT INTO moz_cookies VALUES (1, 'sqlite_samesite_none', 'sqlite_secret_none_999', '.migrated.test', '/sub', {exp_future}, {now_unix}, 1, 1, 0);\
         INSERT INTO moz_cookies VALUES (2, 'sqlite_strict', 'sqlite_secret_strict_888', 'migrated.test', '/', {exp_future}, {now_unix}, 1, 0, 2);\
         INSERT INTO moz_cookies VALUES (3, 'sqlite_expired', 'sqlite_dead_value_777', '.migrated.test', '/', {exp_past}, {exp_past}, 0, 0, 1);"
    );
    let c_path = CString::new(sqlite_path.to_string_lossy().as_bytes()).unwrap();
    let c_sql = CString::new(sql).unwrap();
    unsafe {
        let mut db: *mut c_void = ptr::null_mut();
        assert_eq!(sqlite3_open(c_path.as_ptr(), &mut db), 0);
        assert_eq!(
            sqlite3_exec(
                db,
                c_sql.as_ptr(),
                ptr::null(),
                ptr::null_mut(),
                ptr::null_mut()
            ),
            0
        );
        sqlite3_close(db);
    }
}

#[test]
fn end_to_end_encrypted_cookies_restart_deletion_locking_and_migration() {
    let root = tempfile::Builder::new()
        .prefix("nimble-cookie-protection-e2e-")
        .tempdir()
        .expect("create disposable temp root");
    let home = root.path().join("home");
    for dir in [
        home.join(".cache"),
        home.join(".local/share"),
        home.join(".local/state"),
        home.join(".config"),
    ] {
        fs::create_dir_all(&dir).expect("create isolated XDG dir");
    }

    // SAFETY: single-test integration binary; environment is isolated before GTK/WebKit start.
    unsafe {
        std::env::set_var("HOME", &home);
        std::env::set_var("XDG_CACHE_HOME", home.join(".cache"));
        std::env::set_var("XDG_DATA_HOME", home.join(".local/share"));
        std::env::set_var("XDG_STATE_HOME", home.join(".local/state"));
        std::env::set_var("XDG_CONFIG_HOME", home.join(".config"));
    }

    let keyring_state = Arc::new(MockKeyringState::default());
    let builder: Box<CredentialBuilder> =
        Box::new(MockCredentialBuilder(Arc::clone(&keyring_state)));
    keyring::set_default_credential_builder(builder);

    if gtk::init().is_err() {
        eprintln!("Skipping WebKit cookie protection test without a display");
        return;
    }

    let main = glib::MainContext::default();

    // -------------------------------------------------------------------------
    // 1. Live HTTP Set-Cookie + CookieManager persistent & session encryption
    // -------------------------------------------------------------------------
    let profile_dir = root.path().join("profile-main");
    let expected_expiry = now_unix_secs() + 86_400 * 7;

    let listener = TcpListener::bind("127.0.0.1:0").expect("bind local test server");
    let port = listener.local_addr().unwrap().port();
    let server_done = Arc::new(AtomicBool::new(false));
    let server_done_bg = Arc::clone(&server_done);
    thread::spawn(move || {
        listener.set_nonblocking(true).unwrap();
        while !server_done_bg.load(Ordering::SeqCst) {
            if let Ok((mut stream, _)) = listener.accept() {
                let mut buf = [0u8; 2048];
                let _ = stream.read(&mut buf);
                let body =
                    "<!doctype html><html><head><title>SET_OK</title></head><body>ok</body></html>";
                let resp = format!(
                    "HTTP/1.1 200 OK\r\n\
                     Content-Type: text/html\r\n\
                     Set-Cookie: http_pers=http_pers_secret_42; Path=/app; Max-Age=86400; HttpOnly; SameSite=Strict\r\n\
                     Set-Cookie: http_sess=http_sess_secret_99; Path=/; HttpOnly; SameSite=Lax\r\n\
                     Content-Length: {}\r\n\
                     Connection: close\r\n\r\n{}",
                    body.len(),
                    body
                );
                let _ = stream.write_all(resp.as_bytes());
            } else {
                thread::sleep(Duration::from_millis(10));
            }
        }
    });

    {
        let ctx = build_persistent_context(&profile_dir, true, false);
        let view = WebView::builder().web_context(&ctx).build();
        let loaded = Arc::new(AtomicUsize::new(0));
        let loaded_cb = Arc::clone(&loaded);
        view.connect_load_changed(move |_, ev| {
            if ev == LoadEvent::Finished {
                loaded_cb.fetch_add(1, Ordering::SeqCst);
            }
        });
        view.load_uri(&format!("http://127.0.0.1:{port}/app/login"));
        assert!(
            pump_until(Duration::from_secs(8), || {
                loaded.load(Ordering::SeqCst) >= 1
            }),
            "local HTTP cookie test page did not finish loading"
        );

        let cm = ctx
            .website_data_manager()
            .and_then(|dm| dm.cookie_manager())
            .expect("cookie manager");
        let mut samesite_none = soup::Cookie::new(
            "cross_site_auth",
            "cross_site_secret_777",
            ".auth.example.test",
            "/secure",
            -1,
        );
        samesite_none.set_expires(&glib::DateTime::from_unix_utc(expected_expiry).unwrap());
        samesite_none.set_secure(true);
        samesite_none.set_http_only(true);
        samesite_none.set_same_site_policy(soup::SameSitePolicy::None);
        main.block_on(cm.add_cookie_future(&mut samesite_none))
            .expect("add SameSite=None persistent cookie");

        let mut other_site = soup::Cookie::new(
            "other_tok",
            "other_site_secret_555",
            ".keep.example.test",
            "/",
            86_400,
        );
        other_site.set_secure(true);
        main.block_on(cm.add_cookie_future(&mut other_site))
            .expect("add second site cookie");

        snapshot_context_cookies_sync(&profile_dir, &ctx, true)
            .expect("encrypt and snapshot cookies");
    }
    server_done.store(true, Ordering::SeqCst);

    // Keyring separation and zero plaintext cookies on disk.
    assert!(keyring_state.has_cookie_key());
    assert!(!keyring_state.has_vault_key());
    assert!(!legacy_sqlite_cookies_path(&profile_dir).exists());
    assert!(!legacy_session_cookies_json_path(&profile_dir).exists());
    assert!(persistent_cookies_path(&profile_dir).is_file());
    assert!(session_cookies_path(&profile_dir).is_file());
    assert_eq!(
        fs::metadata(&profile_dir).unwrap().permissions().mode() & 0o777,
        0o700
    );
    assert_eq!(
        fs::metadata(persistent_cookies_path(&profile_dir))
            .unwrap()
            .permissions()
            .mode()
            & 0o777,
        0o600
    );
    assert_eq!(
        fs::metadata(session_cookies_path(&profile_dir))
            .unwrap()
            .permissions()
            .mode()
            & 0o777,
        0o600
    );

    let secret_markers: [&[u8]; 4] = [
        b"http_pers_secret_42",
        b"http_sess_secret_99",
        b"cross_site_secret_777",
        b"other_site_secret_555",
    ];
    let leaks = scan_dir_for_plaintext_markers(&profile_dir, &secret_markers);
    assert!(
        leaks.is_empty(),
        "plaintext cookie values leaked to disk: {leaks:?}"
    );

    // -------------------------------------------------------------------------
    // 2. Restart survival with full attribute + path + expiry fidelity
    // -------------------------------------------------------------------------
    {
        let ctx = build_persistent_context(&profile_dir, true, false);
        let cm = ctx
            .website_data_manager()
            .and_then(|dm| dm.cookie_manager())
            .expect("cookie manager");

        let mut app_cookies = main
            .block_on(cm.cookies_future(&format!("http://127.0.0.1:{port}/app/page")))
            .expect("read restored HTTP cookies");
        let http_pers = app_cookies
            .iter_mut()
            .find_map(|c| (c.name().as_deref() == Some("http_pers")).then_some(c))
            .expect("non-root /app persistent cookie must survive restart");
        assert_eq!(http_pers.value().as_deref(), Some("http_pers_secret_42"));
        assert_eq!(http_pers.path().as_deref(), Some("/app"));
        assert_eq!(http_pers.same_site_policy(), soup::SameSitePolicy::Strict);
        assert!(http_pers.is_http_only());
        assert!(http_pers.expires().is_some());

        let http_sess = app_cookies
            .iter_mut()
            .find_map(|c| (c.name().as_deref() == Some("http_sess")).then_some(c))
            .expect("session cookie must survive restart when restore_session_cookies=true");
        assert_eq!(http_sess.value().as_deref(), Some("http_sess_secret_99"));
        assert!(http_sess.expires().is_none());

        let mut auth_cookies = main
            .block_on(cm.cookies_future("https://sub.auth.example.test/secure/check"))
            .expect("read restored SameSite=None cookie");
        let auth_c = auth_cookies
            .iter_mut()
            .find_map(|c| (c.name().as_deref() == Some("cross_site_auth")).then_some(c))
            .expect("SameSite=None /secure cookie must survive restart");
        assert_eq!(auth_c.value().as_deref(), Some("cross_site_secret_777"));
        assert_eq!(auth_c.same_site_policy(), soup::SameSitePolicy::None);
        assert!(auth_c.is_secure() && auth_c.is_http_only());
        assert_eq!(
            auth_c.expires().map(|dt| dt.to_unix()),
            Some(expected_expiry),
            "exact expiry timestamp must survive restart"
        );
    }

    // -------------------------------------------------------------------------
    // 3. Locked keyring & missing key must never overwrite existing stores
    // -------------------------------------------------------------------------
    let pers_snapshot = fs::read(persistent_cookies_path(&profile_dir)).unwrap();
    let sess_snapshot = fs::read(session_cookies_path(&profile_dir)).unwrap();

    keyring_state.set_locked(true);
    {
        let ctx = build_persistent_context(&profile_dir, true, false);
        let err = snapshot_context_cookies_sync(&profile_dir, &ctx, true)
            .expect_err("snapshot while keyring locked must fail closed");
        assert!(matches!(err, CookieStoreError::KeyringLocked(_)));
    }
    assert_eq!(
        fs::read(persistent_cookies_path(&profile_dir)).unwrap(),
        pers_snapshot
    );
    assert_eq!(
        fs::read(session_cookies_path(&profile_dir)).unwrap(),
        sess_snapshot
    );

    keyring_state.set_locked(false);
    let saved_key = keyring_state.take_cookie_key().expect("key must exist");
    {
        let ctx = build_persistent_context(&profile_dir, true, false);
        let err = snapshot_context_cookies_sync(&profile_dir, &ctx, true)
            .expect_err("snapshot with missing key must fail closed without creating a new key");
        assert!(matches!(err, CookieStoreError::KeyMissing));
        assert!(!keyring_state.has_cookie_key());
    }
    assert_eq!(
        fs::read(persistent_cookies_path(&profile_dir)).unwrap(),
        pers_snapshot
    );
    keyring_state.set_cookie_key(saved_key);

    // -------------------------------------------------------------------------
    // 4. Restore-session=false drops session cookies while keeping persistent
    // -------------------------------------------------------------------------
    {
        let ctx = build_persistent_context(&profile_dir, false, false);
        assert!(!session_cookies_path(&profile_dir).exists());
        assert!(persistent_cookies_path(&profile_dir).is_file());
        let cm = ctx
            .website_data_manager()
            .and_then(|dm| dm.cookie_manager())
            .expect("cookie manager");
        let mut cookies = main
            .block_on(cm.cookies_future(&format!("http://127.0.0.1:{port}/app/page")))
            .expect("read cookies with restore_session=false");
        assert!(
            cookies
                .iter_mut()
                .any(|c| c.name().as_deref() == Some("http_pers"))
        );
        assert!(
            !cookies
                .iter_mut()
                .any(|c| c.name().as_deref() == Some("http_sess"))
        );
    }

    // -------------------------------------------------------------------------
    // 5. Private mode never writes cookies to disk
    // -------------------------------------------------------------------------
    let private_dir = root.path().join("private-check");
    fs::create_dir_all(&private_dir).unwrap();
    {
        let priv_ctx = build_private_ephemeral_context(true);
        let cm = priv_ctx
            .website_data_manager()
            .and_then(|dm| dm.cookie_manager())
            .expect("private cookie manager");
        let mut priv_c = soup::Cookie::new("priv_tok", "priv_secret", ".priv.test", "/", 3600);
        main.block_on(cm.add_cookie_future(&mut priv_c))
            .expect("add private cookie");
        snapshot_context_cookies_sync(&private_dir, &priv_ctx, true)
            .expect("ephemeral snapshot must be a safe no-op");
        assert_eq!(fs::read_dir(&private_dir).unwrap().count(), 0);
    }

    // -------------------------------------------------------------------------
    // 6. Single-cookie delete, per-site clear, and full clear persist across restart
    // -------------------------------------------------------------------------
    {
        let ctx = build_persistent_context(&profile_dir, false, false);
        let deleted = delete_site_cookie_sync(
            &ctx,
            Some(&profile_dir),
            "https://sub.auth.example.test/secure/check",
            "cross_site_auth",
            ".auth.example.test",
            "/secure",
        )
        .expect("delete single cookie");
        assert!(deleted, "single non-root-path cookie must be deleted");
    }
    {
        let ctx = build_persistent_context(&profile_dir, false, false);
        let cm = ctx
            .website_data_manager()
            .and_then(|dm| dm.cookie_manager())
            .expect("cookie manager");
        let mut auth_after = main
            .block_on(cm.cookies_future("https://sub.auth.example.test/secure/check"))
            .unwrap();
        assert!(
            auth_after
                .iter_mut()
                .all(|c| c.name().as_deref() != Some("cross_site_auth"))
        );

        // Clear all data for 127.0.0.1 while keeping .keep.example.test.
        clear_site_data_sync(
            &ctx,
            Some(&profile_dir),
            &format!("http://127.0.0.1:{port}/app/page"),
            "127.0.0.1",
        )
        .expect("clear site data");
    }
    {
        let ctx = build_persistent_context(&profile_dir, false, false);
        let cm = ctx
            .website_data_manager()
            .and_then(|dm| dm.cookie_manager())
            .expect("cookie manager");
        let app_after = main
            .block_on(cm.cookies_future(&format!("http://127.0.0.1:{port}/app/page")))
            .unwrap();
        assert!(app_after.is_empty(), "cleared host cookies must stay gone");
        let mut keep_after = main
            .block_on(cm.cookies_future("https://keep.example.test/"))
            .unwrap();
        assert!(
            keep_after
                .iter_mut()
                .any(|c| c.name().as_deref() == Some("other_tok"))
        );

        clear_website_data_sync(&ctx, WebsiteDataTypes::COOKIES, None)
            .expect("clear all website cookies");
        clear_all_cookie_stores_explicit(&profile_dir);
    }
    assert!(!persistent_cookies_path(&profile_dir).exists());
    assert!(!session_cookies_path(&profile_dir).exists());

    // -------------------------------------------------------------------------
    // 7. Recoverable live migration from cookies.sqlite + cookies + session_cookies.json
    // -------------------------------------------------------------------------
    let mig_dir = root.path().join("profile-migration");
    fs::create_dir_all(&mig_dir).unwrap();
    let now = now_unix_secs();
    seed_legacy_sqlite(&legacy_sqlite_cookies_path(&mig_dir), now);
    fs::write(
        legacy_netscape_cookies_path(&mig_dir),
        format!(
            "# Netscape HTTP Cookie File\n\
             #HttpOnly_.legacy-netscape.test\tTRUE\t/\tTRUE\t{}\tlegacy_net_c\tnetscape_secret_111\n",
            now + 86_400
        ),
    )
    .unwrap();
    fs::write(
        legacy_session_cookies_json_path(&mig_dir),
        r#"{"version":1,"cookies":[{"name":"legacy_json_sess","value":"json_secret_222","domain":".migrated.test","path":"/","secure":true,"httpOnly":true,"sameSite":"lax"}]}"#,
    )
    .unwrap();

    // Boot 1 with locked keyring -> all legacy sources stay intact (zero data loss).
    keyring_state.set_locked(true);
    {
        let _ctx = build_persistent_context(&mig_dir, true, false);
        assert!(legacy_sqlite_cookies_path(&mig_dir).is_file());
        assert!(legacy_netscape_cookies_path(&mig_dir).is_file());
        assert!(legacy_session_cookies_json_path(&mig_dir).is_file());
        assert!(!persistent_cookies_path(&mig_dir).exists());
        assert!(!session_cookies_path(&mig_dir).exists());
    }

    // Boot 2 with unlocked keyring -> all non-expired cookies migrate into WebKit & encrypted stores,
    // and all legacy plaintext files are removed.
    keyring_state.set_locked(false);
    {
        let ctx = build_persistent_context(&mig_dir, true, false);
        let cm = ctx
            .website_data_manager()
            .and_then(|dm| dm.cookie_manager())
            .expect("cookie manager");

        let mut migrated_sub = main
            .block_on(cm.cookies_future("https://app.migrated.test/sub/x"))
            .unwrap();
        let ss_none = migrated_sub
            .iter_mut()
            .find_map(|c| (c.name().as_deref() == Some("sqlite_samesite_none")).then_some(c))
            .expect("migrated sqlite SameSite=None cookie");
        assert_eq!(ss_none.value().as_deref(), Some("sqlite_secret_none_999"));
        assert_eq!(ss_none.same_site_policy(), soup::SameSitePolicy::None);
        assert!(ss_none.is_secure() && ss_none.is_http_only());
        assert!(
            migrated_sub
                .iter_mut()
                .any(|c| c.name().as_deref() == Some("legacy_json_sess")),
            "migrated legacy JSON session cookie must be loaded"
        );
        assert!(
            migrated_sub
                .iter_mut()
                .all(|c| c.name().as_deref() != Some("sqlite_expired")),
            "expired sqlite row must not be restored"
        );

        let mut migrated_net = main
            .block_on(cm.cookies_future("https://a.legacy-netscape.test/"))
            .unwrap();
        assert!(
            migrated_net
                .iter_mut()
                .any(|c| c.name().as_deref() == Some("legacy_net_c")),
            "migrated Netscape cookie must be loaded"
        );
    }

    assert!(!legacy_sqlite_cookies_path(&mig_dir).exists());
    assert!(!legacy_netscape_cookies_path(&mig_dir).exists());
    assert!(!legacy_session_cookies_json_path(&mig_dir).exists());
    assert!(persistent_cookies_path(&mig_dir).is_file());
    assert!(session_cookies_path(&mig_dir).is_file());

    let mig_leaks = scan_dir_for_plaintext_markers(
        &mig_dir,
        &[
            b"sqlite_secret_none_999",
            b"sqlite_secret_strict_888",
            b"sqlite_dead_value_777",
            b"netscape_secret_111",
            b"json_secret_222",
        ],
    );
    assert!(
        mig_leaks.is_empty(),
        "plaintext legacy cookie values remained on disk after migration: {mig_leaks:?}"
    );
}
