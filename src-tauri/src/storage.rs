pub mod cookie_crypto;
pub mod cookie_jar;

#[cfg(target_os = "linux")]
use std::cell::{Cell, RefCell};
use std::path::{Path, PathBuf};
#[cfg(target_os = "linux")]
use std::time::Duration;
use std::time::{SystemTime, UNIX_EPOCH};

use serde::{Deserialize, Serialize};

pub use cookie_crypto::{
    COOKIE_KEYRING_ACCOUNT, COOKIE_KEYRING_SERVICE, CookieKeyStore, CookieStoreError,
    OsKeyringStore, StoreKind, ZeroizingKey,
};
pub use cookie_jar::{
    PersistedCookie, clear_all_cookie_stores_explicit, load_persistent_cookies_checked,
    load_session_cookies_checked, persistent_cookies_enc_path as persistent_cookies_path,
    save_persistent_cookies_checked, save_session_cookies_checked,
};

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
    cookie_jar::session_cookies_enc_path(profile_dir)
}

pub fn load_session_cookies(profile_dir: &Path) -> Vec<PersistedSessionCookie> {
    match load_session_cookies_checked(profile_dir) {
        Ok(cookies) => cookies,
        Err(err) => {
            eprintln!(
                "nimble: unable to load encrypted session cookies: {}",
                crate::diagnostics::redact_diagnostic_text(&err.to_string())
            );
            Vec::new()
        }
    }
}

pub fn save_session_cookies(
    profile_dir: &Path,
    cookies: &[PersistedSessionCookie],
) -> Result<(), String> {
    save_session_cookies_checked(profile_dir, cookies).map_err(|err| err.to_string())
}

pub fn load_persistent_cookies(profile_dir: &Path) -> Vec<PersistedCookie> {
    match load_persistent_cookies_checked(profile_dir, now_unix_secs()) {
        Ok(cookies) => cookies,
        Err(err) => {
            eprintln!(
                "nimble: unable to load encrypted persistent cookies: {}",
                crate::diagnostics::redact_diagnostic_text(&err.to_string())
            );
            Vec::new()
        }
    }
}

pub fn save_persistent_cookies(
    profile_dir: &Path,
    cookies: &[PersistedCookie],
) -> Result<(), String> {
    save_persistent_cookies_checked(profile_dir, cookies, now_unix_secs())
        .map_err(|err| err.to_string())
}

pub fn clear_session_cookies_file(profile_dir: &Path) {
    cookie_jar::clear_session_cookie_files_explicit(profile_dir);
}

pub fn remove_session_cookies_for_host(profile_dir: &Path, host: &str) {
    if let Err(err) = cookie_jar::remove_session_cookies_for_host_checked(profile_dir, host) {
        eprintln!(
            "nimble: unable to update encrypted session cookies for host removal: {}",
            crate::diagnostics::redact_diagnostic_text(&err.to_string())
        );
    }
}

pub fn remove_persistent_cookies_for_host(profile_dir: &Path, host: &str) {
    if let Err(err) =
        cookie_jar::remove_persistent_cookies_for_host_checked(profile_dir, host, now_unix_secs())
    {
        eprintln!(
            "nimble: unable to update encrypted persistent cookies for host removal: {}",
            crate::diagnostics::redact_diagnostic_text(&err.to_string())
        );
    }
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
    use std::ffi::{c_char, c_void};
    use std::ptr;
    use std::rc::Rc;
    use std::sync::{Arc, Mutex, OnceLock};
    use tauri::AppHandle;
    use webkit2gtk::{
        CacheModel, CookieAcceptPolicy, CookieManagerExt, WebContext, WebContextExt, WebsiteData,
        WebsiteDataManager, WebsiteDataManagerExt, WebsiteDataManagerExtManual, WebsiteDataTypes,
    };

    /// Upper bound for GLib `DateTime::from_unix_utc` (`9999-12-31T23:59:59Z`).
    const MAX_GLIB_UNIX_SECS: i64 = 253_402_300_799;

    struct RegularContextSlot {
        profile_dir: PathBuf,
        context: WebContext,
        persist_session_cookies: bool,
        persistent_store_writable: Cell<bool>,
        session_store_writable: Cell<bool>,
        save_scheduled: Rc<Cell<bool>>,
        dirty: Rc<Cell<bool>>,
        in_flight: Rc<Cell<bool>>,
    }

    thread_local! {
        static REGULAR_CONTEXT: RefCell<Option<RegularContextSlot>> = const { RefCell::new(None) };
    }

    type GetAllCookiesFn = unsafe extern "C" fn(
        cookie_manager: *mut webkit2gtk::ffi::WebKitCookieManager,
        cancellable: *mut gio::ffi::GCancellable,
        callback: gio::ffi::GAsyncReadyCallback,
        user_data: glib::ffi::gpointer,
    );

    type GetAllCookiesFinishFn = unsafe extern "C" fn(
        cookie_manager: *mut webkit2gtk::ffi::WebKitCookieManager,
        result: *mut gio::ffi::GAsyncResult,
        error: *mut *mut glib::ffi::GError,
    ) -> *mut glib::ffi::GList;

    unsafe extern "C" {
        fn dlsym(handle: *mut c_void, symbol: *const c_char) -> *mut c_void;
    }

    fn resolve_get_all_cookies_symbols() -> Option<(GetAllCookiesFn, GetAllCookiesFinishFn)> {
        static SYMBOLS: OnceLock<Option<(GetAllCookiesFn, GetAllCookiesFinishFn)>> =
            OnceLock::new();
        *SYMBOLS.get_or_init(|| {
            let major = unsafe { webkit2gtk::ffi::webkit_get_major_version() };
            let minor = unsafe { webkit2gtk::ffi::webkit_get_minor_version() };
            if major < 2 || (major == 2 && minor < 42) {
                return None;
            }
            // RTLD_DEFAULT is NULL on glibc and musl Linux.
            let start_ptr = unsafe {
                dlsym(
                    ptr::null_mut(),
                    c"webkit_cookie_manager_get_all_cookies".as_ptr(),
                )
            };
            let finish_ptr = unsafe {
                dlsym(
                    ptr::null_mut(),
                    c"webkit_cookie_manager_get_all_cookies_finish".as_ptr(),
                )
            };
            if start_ptr.is_null() || finish_ptr.is_null() {
                return None;
            }
            // SAFETY: symbol names and WebKitGTK >= 2.42 runtime version were verified above,
            // matching `webkit_cookie_manager_get_all_cookies(_finish)` C ABI signatures.
            let start: GetAllCookiesFn = unsafe { std::mem::transmute(start_ptr) };
            let finish: GetAllCookiesFinishFn = unsafe { std::mem::transmute(finish_ptr) };
            Some((start, finish))
        })
    }

    /// Calls WebKitGTK 2.42+'s `webkit_cookie_manager_get_all_cookies` when present at runtime
    /// so cookies with non-root paths (e.g. `/app`) and all domains/schemes are captured in a
    /// single network-process roundtrip. Returns `None` if the runtime is older than 2.42.
    async fn try_get_all_cookies_v2_42(
        cookie_mgr: &webkit2gtk::CookieManager,
    ) -> Option<Result<Vec<soup::Cookie>, glib::Error>> {
        use glib::translate::{FromGlibPtrContainer, ToGlibPtr, from_glib_full};

        let (start_fn, finish_fn) = resolve_get_all_cookies_symbols()?;

        let future = gio::GioFuture::new(cookie_mgr, move |obj, cancellable, send| {
            type Callback = Box<dyn FnOnce(Result<Vec<soup::Cookie>, glib::Error>) + 'static>;
            struct UserData {
                finish_fn: GetAllCookiesFinishFn,
                callback: Callback,
            }

            let callback: Callback = Box::new(move |res| {
                send.resolve(res);
            });
            let user_data = Box::new(glib::thread_guard::ThreadGuard::new(UserData {
                finish_fn,
                callback,
            }));

            unsafe extern "C" fn trampoline(
                source_object: *mut glib::gobject_ffi::GObject,
                res: *mut gio::ffi::GAsyncResult,
                user_data: glib::ffi::gpointer,
            ) {
                unsafe {
                    let guard: Box<glib::thread_guard::ThreadGuard<UserData>> =
                        Box::from_raw(user_data as *mut _);
                    let data = guard.into_inner();
                    let mut error: *mut glib::ffi::GError = ptr::null_mut();
                    let ret = (data.finish_fn)(
                        source_object as *mut webkit2gtk::ffi::WebKitCookieManager,
                        res,
                        &mut error,
                    );
                    let result = if error.is_null() {
                        Ok(FromGlibPtrContainer::from_glib_full(ret))
                    } else {
                        Err(from_glib_full(error))
                    };
                    (data.callback)(result);
                }
            }

            unsafe {
                start_fn(
                    obj.to_glib_none().0,
                    cancellable.to_glib_none().0,
                    Some(trampoline),
                    Box::into_raw(user_data) as glib::ffi::gpointer,
                );
            }
        });

        Some(future.await)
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

    fn soup_cookie_to_persistent(
        cookie: &mut soup::Cookie,
        now_unix: i64,
    ) -> Option<PersistedCookie> {
        let expires_unix = cookie.expires()?.to_unix();
        if expires_unix <= now_unix {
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
        Some(PersistedCookie {
            name,
            value,
            domain,
            path,
            secure: cookie.is_secure(),
            http_only: cookie.is_http_only(),
            same_site: same_site_to_str(cookie.same_site_policy()).to_string(),
            expires_unix,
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

    fn persistent_cookie_to_soup(saved: &PersistedCookie, now_unix: i64) -> Option<soup::Cookie> {
        if saved.expires_unix <= now_unix {
            return None;
        }
        let clamped_expiry = saved.expires_unix.min(MAX_GLIB_UNIX_SECS);
        let dt = glib::DateTime::from_unix_utc(clamped_expiry).ok()?;
        let mut cookie =
            soup::Cookie::new(&saved.name, &saved.value, &saved.domain, &saved.path, -1);
        cookie.set_expires(&dt);
        cookie.set_secure(saved.secure);
        cookie.set_http_only(saved.http_only);
        cookie.set_same_site_policy(same_site_from_str(&saved.same_site));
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
    async fn fetch_all_cookies_async(
        cookie_mgr: webkit2gtk::CookieManager,
    ) -> Result<Vec<soup::Cookie>, String> {
        if let Some(res) = try_get_all_cookies_v2_42(&cookie_mgr).await {
            return res.map_err(|err| format!("WebKitGTK get_all_cookies failed: {err}"));
        }

        let domains = cookie_mgr
            .domains_with_cookies_future()
            .await
            .map_err(|err| format!("WebKitGTK domains_with_cookies failed: {err}"))?;
        let mut all = Vec::new();
        let mut seen = std::collections::HashSet::new();
        for domain in domains {
            let host = domain.trim_start_matches('.');
            if host.is_empty() {
                continue;
            }
            let uri = format!("https://{host}/");
            let cookies = cookie_mgr
                .cookies_future(&uri)
                .await
                .map_err(|err| format!("WebKitGTK cookies fetch failed: {err}"))?;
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
        Ok(all)
    }

    fn fetch_all_cookies_bounded(
        cookie_mgr: &webkit2gtk::CookieManager,
        timeout: Duration,
    ) -> Result<Vec<soup::Cookie>, String> {
        let mgr = cookie_mgr.clone();
        match block_on_with_timeout(fetch_all_cookies_async(mgr), timeout) {
            Some(res) => res,
            None => Err("timed out reading cookies from WebKitGTK network process".to_string()),
        }
    }

    fn split_soup_cookies(
        mut cookies: Vec<soup::Cookie>,
        now_unix: i64,
    ) -> (Vec<PersistedCookie>, Vec<PersistedSessionCookie>) {
        let mut persistent = Vec::new();
        let mut session = Vec::new();
        for cookie in &mut cookies {
            if let Some(p) = soup_cookie_to_persistent(cookie, now_unix) {
                persistent.push(p);
            } else if let Some(s) = soup_cookie_to_session(cookie) {
                session.push(s);
            }
        }
        (persistent, session)
    }

    fn persist_cookie_snapshot_sync(
        profile_dir: &Path,
        cookies: Vec<soup::Cookie>,
        save_persistent: bool,
        save_session: bool,
        clear_session_when_disabled: bool,
    ) -> Result<(), CookieStoreError> {
        let now_unix = now_unix_secs();
        let (persistent, session) = split_soup_cookies(cookies, now_unix);
        let mut first_err: Option<CookieStoreError> = None;

        if save_persistent
            && let Err(err) = save_persistent_cookies_checked(profile_dir, &persistent, now_unix)
        {
            eprintln!(
                "nimble: failed to save encrypted persistent cookies: {}",
                crate::diagnostics::redact_diagnostic_text(&err.to_string())
            );
            first_err = Some(err);
        }

        if save_session {
            if let Err(err) = save_session_cookies_checked(profile_dir, &session) {
                eprintln!(
                    "nimble: failed to save encrypted session cookies: {}",
                    crate::diagnostics::redact_diagnostic_text(&err.to_string())
                );
                if first_err.is_none() {
                    first_err = Some(err);
                }
            }
        } else if clear_session_when_disabled {
            clear_session_cookies_file(profile_dir);
        }

        match first_err {
            Some(err) => Err(err),
            None => Ok(()),
        }
    }

    fn save_cookies_from_soup_bg(
        cookies: Vec<soup::Cookie>,
        profile_dir: PathBuf,
        save_persistent: bool,
        save_session: bool,
        clear_session_when_disabled: bool,
        expected_generation: u64,
    ) {
        let now_unix = now_unix_secs();
        let (persistent, session) = split_soup_cookies(cookies, now_unix);
        let _ = std::thread::Builder::new()
            .name("nimble-cookie-save".to_string())
            .spawn(move || {
                if save_persistent
                    && let Err(err) = cookie_jar::save_persistent_cookies_if_generation_checked(
                        &profile_dir,
                        &persistent,
                        now_unix,
                        expected_generation,
                    )
                {
                    eprintln!(
                        "nimble: failed to save encrypted persistent cookies: {}",
                        crate::diagnostics::redact_diagnostic_text(&err.to_string())
                    );
                }
                if save_session {
                    if let Err(err) = cookie_jar::save_session_cookies_if_generation_checked(
                        &profile_dir,
                        &session,
                        expected_generation,
                    ) {
                        eprintln!(
                            "nimble: failed to save encrypted session cookies: {}",
                            crate::diagnostics::redact_diagnostic_text(&err.to_string())
                        );
                    }
                } else if clear_session_when_disabled
                    && cookie_jar::current_snapshot_generation() == expected_generation
                {
                    clear_session_cookies_file(&profile_dir);
                }
            });
    }

    fn snapshot_cookies_async(
        cookie_mgr: webkit2gtk::CookieManager,
        profile_dir: PathBuf,
        dirty: Rc<Cell<bool>>,
        in_flight: Rc<Cell<bool>>,
    ) {
        if in_flight.replace(true) {
            return;
        }
        dirty.set(false);
        let expected_generation = cookie_jar::current_snapshot_generation();
        glib::MainContext::default().spawn_local(async move {
            match fetch_all_cookies_async(cookie_mgr).await {
                Ok(cookies) => {
                    if cookie_jar::current_snapshot_generation() == expected_generation {
                        let flags = REGULAR_CONTEXT.with(|s| {
                            s.borrow()
                                .as_ref()
                                .filter(|c| c.profile_dir == profile_dir)
                                .map(|c| {
                                    (
                                        c.persistent_store_writable.get(),
                                        c.persist_session_cookies && c.session_store_writable.get(),
                                        !c.persist_session_cookies,
                                    )
                                })
                        });
                        if let Some((save_persistent, save_session, clear_session)) = flags
                            && (save_persistent || save_session || clear_session)
                        {
                            save_cookies_from_soup_bg(
                                cookies,
                                profile_dir,
                                save_persistent,
                                save_session,
                                clear_session,
                                expected_generation,
                            );
                        }
                    }
                }
                Err(err) => {
                    eprintln!(
                        "nimble: skipping encrypted cookie snapshot after incomplete engine fetch: {}",
                        crate::diagnostics::redact_diagnostic_text(&err)
                    );
                }
            }
            in_flight.set(false);
        });
    }

    /// Synchronously snapshots all in-memory cookies from a non-ephemeral `WebContext` into
    /// the profile's encrypted persistent (and optionally session) cookie stores.
    ///
    /// Ephemeral (private) contexts are never persisted.
    pub fn snapshot_context_cookies_sync(
        profile_dir: &Path,
        context: &WebContext,
        persist_session_cookies: bool,
    ) -> Result<(), CookieStoreError> {
        if context.is_ephemeral() {
            return Ok(());
        }
        let Some(cookie_mgr) = context
            .website_data_manager()
            .and_then(|dm| dm.cookie_manager())
        else {
            return Ok(());
        };
        let cookies = fetch_all_cookies_bounded(&cookie_mgr, Duration::from_secs(2))
            .map_err(CookieStoreError::Io)?;
        persist_cookie_snapshot_sync(
            profile_dir,
            cookies,
            true,
            persist_session_cookies,
            !persist_session_cookies,
        )
    }

    fn build_persistent_context_with_health(
        profile_dir: &Path,
        restore_session_cookies: bool,
        block_third_party_cookies: bool,
    ) -> (WebContext, bool, bool) {
        let _ = cookie_crypto::ensure_private_dir(profile_dir);
        let favicons_dir =
            crate::profile_security::ensure_private_child_dir(profile_dir, "favicons")
                .unwrap_or_else(|_| profile_dir.join("favicons"));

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

        // Keep WebKitGTK's CookieManager in memory instead of configuring a plaintext
        // `cookies.sqlite` jar. Persistent and session cookies are persisted separately in
        // OS-keyring-encrypted stores (`persistent_cookies.enc` and `session_cookies.enc`).
        if let Some(cookie_mgr) = data_manager.cookie_manager() {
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
        crate::sandbox::configure_linux_web_context(&context);
        crate::attach_procname_web_extension(&context);
        context.set_cache_model(CacheModel::DocumentBrowser);
        context.set_favicon_database_directory(Some(&favicons_dir.to_string_lossy()));

        let mut persistent_writable = true;
        let mut session_writable = true;

        if let Some(cookie_mgr) = data_manager.cookie_manager() {
            let now_unix = now_unix_secs();
            let mut persistent_to_restore: Vec<soup::Cookie> = Vec::new();
            let mut session_to_restore: Vec<soup::Cookie> = Vec::new();

            match load_persistent_cookies_checked(profile_dir, now_unix) {
                Ok(saved_persistent) => {
                    for entry in &saved_persistent {
                        if let Some(soup_cookie) = persistent_cookie_to_soup(entry, now_unix) {
                            persistent_to_restore.push(soup_cookie);
                        }
                    }
                }
                Err(err) => {
                    eprintln!(
                        "nimble: unable to load persistent cookie store: {}",
                        crate::diagnostics::redact_diagnostic_text(&err.to_string())
                    );
                    persistent_writable = false;
                }
            }

            if restore_session_cookies {
                match load_session_cookies_checked(profile_dir) {
                    Ok(saved_session) => {
                        for entry in &saved_session {
                            session_to_restore.push(session_cookie_to_soup(entry));
                        }
                    }
                    Err(err) => {
                        eprintln!(
                            "nimble: unable to load session cookie store: {}",
                            crate::diagnostics::redact_diagnostic_text(&err.to_string())
                        );
                        session_writable = false;
                    }
                }
            } else {
                clear_session_cookies_file(profile_dir);
            }

            if !persistent_to_restore.is_empty() || !session_to_restore.is_empty() {
                let had_persistent = !persistent_to_restore.is_empty();
                let had_session = !session_to_restore.is_empty();
                let mgr_restore = cookie_mgr.clone();
                match block_on_with_timeout(
                    async move {
                        let mut persistent_ok = true;
                        for mut soup_cookie in persistent_to_restore {
                            if mgr_restore
                                .add_cookie_future(&mut soup_cookie)
                                .await
                                .is_err()
                            {
                                persistent_ok = false;
                            }
                        }
                        let mut session_ok = true;
                        for mut soup_cookie in session_to_restore {
                            if mgr_restore
                                .add_cookie_future(&mut soup_cookie)
                                .await
                                .is_err()
                            {
                                session_ok = false;
                            }
                        }
                        (persistent_ok, session_ok)
                    },
                    Duration::from_secs(4),
                ) {
                    Some((persistent_ok, session_ok)) => {
                        if had_persistent && !persistent_ok {
                            eprintln!(
                                "nimble: incomplete persistent cookie restore; keeping existing encrypted store read-only"
                            );
                            persistent_writable = false;
                        }
                        if had_session && !session_ok {
                            eprintln!(
                                "nimble: incomplete session cookie restore; keeping existing encrypted store read-only"
                            );
                            session_writable = false;
                        }
                    }
                    None => {
                        eprintln!(
                            "nimble: timed out restoring cookies into WebKitGTK; keeping existing encrypted stores read-only"
                        );
                        if had_persistent {
                            persistent_writable = false;
                        }
                        if had_session {
                            session_writable = false;
                        }
                    }
                }
            }
        }

        (context, persistent_writable, session_writable)
    }

    /// Creates a unified, fully pre-configured persistent WebKitGTK `WebContext` for a profile
    /// directory BEFORE any WebView or network request runs.
    ///
    /// Guarantees:
    /// - `base_data_directory` and `base_cache_directory` both point to `profile_dir`
    ///   (localStorage, IndexedDB, ServiceWorkers, CacheStorage, HSTS, MediaKeys).
    /// - WebKitGTK's `CookieManager` stays in memory (no plaintext `cookies.sqlite` jar is
    ///   configured here); persistent and session cookies are loaded from and persisted to
    ///   OS-keyring-encrypted stores (`persistent_cookies.enc` and `session_cookies.enc`).
    /// - Legacy plaintext `cookies.sqlite`, Netscape `cookies`, and `session_cookies.json` are
    ///   recoverably migrated once and never deleted on keyring/corruption errors.
    /// - ITP is disabled so WebKit does not purge 7-day-old auth cookies / localStorage / IndexedDB.
    /// - `MemoryPressureSettings` are attached so heavy sites purge decoded buffers cleanly.
    /// - Saved persistent cookies (with exact expiration and `SameSite` attributes) and optional
    ///   session cookies (when `restore_session_cookies` is true) are restored before navigation.
    pub fn build_persistent_context(
        profile_dir: &Path,
        restore_session_cookies: bool,
        block_third_party_cookies: bool,
    ) -> WebContext {
        let (context, _, _) = build_persistent_context_with_health(
            profile_dir,
            restore_session_cookies,
            block_third_party_cookies,
        );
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

        let (context, persistent_writable, session_writable) = build_persistent_context_with_health(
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
                    if let Some(mgr) = mgr_weak_inner.upgrade() {
                        snapshot_cookies_async(mgr, dir_inner, dirty_inner, in_flight_inner);
                    }
                });
            });
        }

        REGULAR_CONTEXT.with(|slot| {
            *slot.borrow_mut() = Some(RegularContextSlot {
                profile_dir: profile_dir.to_path_buf(),
                context: context.clone(),
                persist_session_cookies: restore_session_cookies,
                persistent_store_writable: Cell::new(persistent_writable),
                session_store_writable: Cell::new(session_writable),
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
            let trigger_snapshot = REGULAR_CONTEXT.with(|slot| {
                let mut borrow = slot.borrow_mut();
                let existing = borrow.as_mut()?;
                existing.persist_session_cookies = persist;
                if !persist {
                    clear_session_cookies_file(&existing.profile_dir);
                    return None;
                }
                if existing.session_store_writable.get() {
                    existing.dirty.set(true);
                    let mgr = existing
                        .context
                        .website_data_manager()
                        .and_then(|dm| dm.cookie_manager())?;
                    return Some((
                        mgr,
                        existing.profile_dir.clone(),
                        Rc::clone(&existing.dirty),
                        Rc::clone(&existing.in_flight),
                    ));
                }
                None
            });
            if let Some((mgr, dir, dirty, in_flight)) = trigger_snapshot {
                snapshot_cookies_async(mgr, dir, dirty, in_flight);
            }
        });
    }

    /// Best-effort bounded cookie flush on browser shutdown so encrypted persistent cookies and
    /// (when enabled) session cookies survive restarts without hanging shutdown or overwriting
    /// locked/corrupt stores.
    pub fn flush_session_cookies_sync(app: &AppHandle) {
        let _ = crate::run_on_gtk_main_sync(app, || {
            let flush_target = REGULAR_CONTEXT.with(|slot| {
                let borrow = slot.borrow();
                let existing = borrow.as_ref()?;
                existing.save_scheduled.set(false);
                let is_dirty = existing.dirty.replace(false) || existing.in_flight.get();
                let mgr = existing
                    .context
                    .website_data_manager()
                    .and_then(|dm| dm.cookie_manager());
                Some((
                    existing.profile_dir.clone(),
                    existing.persistent_store_writable.get(),
                    existing.persist_session_cookies && existing.session_store_writable.get(),
                    !existing.persist_session_cookies,
                    mgr,
                    is_dirty,
                ))
            });

            let Some((
                profile_dir,
                save_persistent,
                save_session,
                clear_session,
                cookie_mgr,
                is_dirty,
            )) = flush_target
            else {
                return Ok(());
            };
            if clear_session {
                clear_session_cookies_file(&profile_dir);
            }
            if !is_dirty || (!save_persistent && !save_session) {
                return Ok(());
            }
            if let Some(mgr) = cookie_mgr
                && let Ok(cookies) = fetch_all_cookies_bounded(&mgr, Duration::from_millis(500))
            {
                let _ = persist_cookie_snapshot_sync(
                    &profile_dir,
                    cookies,
                    save_persistent,
                    save_session,
                    clear_session,
                );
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
        use glib::object::ObjectType;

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
        })?;

        if types.contains(WebsiteDataTypes::COOKIES) {
            if !context.is_ephemeral() {
                // Invalidate any in-flight async cookie snapshot before clearing engine/disk state.
                cookie_jar::bump_snapshot_generation();
            }
            if timespan_secs.is_none()
                && let Some(cookie_mgr) = dm.cookie_manager()
            {
                #[allow(deprecated)]
                cookie_mgr.delete_all_cookies();
            }

            if !context.is_ephemeral() {
                let ctx_ptr = context.as_ptr() as usize;
                let regular_match = REGULAR_CONTEXT.with(|slot| {
                    let borrow = slot.borrow();
                    let existing = borrow.as_ref()?;
                    if existing.context.as_ptr() as usize != ctx_ptr {
                        return None;
                    }
                    if timespan_secs.is_none() {
                        existing.persistent_store_writable.set(true);
                        existing.session_store_writable.set(true);
                        existing.dirty.set(false);
                    }
                    Some((
                        existing.profile_dir.clone(),
                        existing.persistent_store_writable.get(),
                        existing.persist_session_cookies && existing.session_store_writable.get(),
                        !existing.persist_session_cookies,
                    ))
                });

                if let Some((profile_dir, save_persistent, save_session, clear_session)) =
                    regular_match
                {
                    if timespan_secs.is_none() {
                        clear_all_cookie_stores_explicit(&profile_dir);
                    } else if let Some(cookie_mgr) = dm.cookie_manager() {
                        let cookies =
                            fetch_all_cookies_bounded(&cookie_mgr, Duration::from_secs(2))?;
                        persist_cookie_snapshot_sync(
                            &profile_dir,
                            cookies,
                            save_persistent,
                            save_session,
                            clear_session,
                        )
                        .map_err(|err| err.to_string())?;
                    }
                }
            }
        }

        Ok(())
    }

    pub fn resnapshot_regular_session_cookies(profile_dir: &Path, context: &WebContext) {
        if context.is_ephemeral() {
            return;
        }
        let flags = REGULAR_CONTEXT.with(|s| {
            s.borrow()
                .as_ref()
                .filter(|c| c.profile_dir == profile_dir)
                .map(|c| (Rc::clone(&c.dirty), Rc::clone(&c.in_flight)))
        });
        let Some((dirty, in_flight)) = flags else {
            return;
        };
        if let Some(cookie_mgr) = context
            .website_data_manager()
            .and_then(|dm| dm.cookie_manager())
        {
            snapshot_cookies_async(cookie_mgr, profile_dir.to_path_buf(), dirty, in_flight);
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
            let mut candidates: Vec<soup::Cookie> = Vec::new();
            if let Ok(all) = fetch_all_cookies_bounded(&cookie_mgr, Duration::from_secs(2)) {
                for mut c in all {
                    if let Some(dom) = c.domain()
                        && host_matches_site_domain(dom.as_str(), host)
                    {
                        candidates.push(c);
                    }
                }
            }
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
                    candidates.extend(list);
                }
            }
            for mut c in candidates {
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

        let mut candidates: Vec<soup::Cookie> =
            fetch_all_cookies_bounded(&cookie_mgr, Duration::from_secs(2)).unwrap_or_default();
        if candidates.is_empty() {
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
                    candidates.extend(list);
                }
            }
        }

        for mut cookie in candidates {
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

        if deleted
            && !context.is_ephemeral()
            && let Some(dir) = profile_dir
        {
            cookie_jar::remove_single_cookie_checked(
                dir,
                target_name,
                target_domain,
                target_path,
                now_unix_secs(),
            )
            .map_err(|err| {
                format!("unable to remove deleted cookie from encrypted store: {err}")
            })?;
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
            // Delete matching cookies across all paths and subdomains via CookieManager.
            if let Ok(all) = fetch_all_cookies_bounded(&cookie_mgr, Duration::from_secs(2)) {
                for mut cookie in all {
                    if let Some(dom) = cookie.domain()
                        && host_matches_site_domain(dom.as_str(), host)
                    {
                        let _ = main.block_on(cookie_mgr.delete_cookie_future(&mut cookie));
                    }
                }
            }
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

        if !context.is_ephemeral()
            && let Some(dir) = profile_dir
        {
            cookie_jar::remove_session_cookies_for_host_checked(dir, host).map_err(|err| {
                format!("unable to remove cleared site session cookies from encrypted store: {err}")
            })?;
            cookie_jar::remove_persistent_cookies_for_host_checked(dir, host, now_unix_secs())
                .map_err(|err| {
                    format!(
                        "unable to remove cleared site persistent cookies from encrypted store: {err}"
                    )
                })?;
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
    use std::fs;
    use std::sync::Mutex;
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

    #[derive(Clone, Debug)]
    enum MockMode {
        Normal,
        Locked,
        Unavailable,
        RejectWrites,
    }

    struct MockKeyStore {
        key: Mutex<Option<ZeroizingKey>>,
        mode: Mutex<MockMode>,
        reads: AtomicU64,
        writes: AtomicU64,
    }

    impl MockKeyStore {
        fn new() -> Self {
            Self {
                key: Mutex::new(None),
                mode: Mutex::new(MockMode::Normal),
                reads: AtomicU64::new(0),
                writes: AtomicU64::new(0),
            }
        }

        fn with_key(bytes: [u8; 32]) -> Self {
            Self {
                key: Mutex::new(Some(ZeroizingKey::from_bytes(bytes))),
                mode: Mutex::new(MockMode::Normal),
                reads: AtomicU64::new(0),
                writes: AtomicU64::new(0),
            }
        }

        fn set_mode(&self, mode: MockMode) {
            *self.mode.lock().unwrap() = mode;
        }

        fn clear_key(&self) {
            *self.key.lock().unwrap() = None;
        }

        fn set_raw_key(&self, bytes: [u8; 32]) {
            *self.key.lock().unwrap() = Some(ZeroizingKey::from_bytes(bytes));
        }

        fn read_count(&self) -> u64 {
            self.reads.load(Ordering::SeqCst)
        }
    }

    impl CookieKeyStore for MockKeyStore {
        fn get_key(&self) -> Result<Option<ZeroizingKey>, CookieStoreError> {
            self.reads.fetch_add(1, Ordering::SeqCst);
            match self.mode.lock().unwrap().clone() {
                MockMode::Normal | MockMode::RejectWrites => Ok(self.key.lock().unwrap().clone()),
                MockMode::Locked => Err(CookieStoreError::KeyringLocked("mock locked".into())),
                MockMode::Unavailable => Err(CookieStoreError::KeyringUnavailable(
                    "mock unavailable".into(),
                )),
            }
        }

        fn set_key(&self, key: &ZeroizingKey) -> Result<(), CookieStoreError> {
            self.writes.fetch_add(1, Ordering::SeqCst);
            match self.mode.lock().unwrap().clone() {
                MockMode::Normal => {
                    *self.key.lock().unwrap() = Some(key.clone());
                    Ok(())
                }
                MockMode::Locked => Err(CookieStoreError::KeyringLocked("mock locked".into())),
                MockMode::Unavailable | MockMode::RejectWrites => Err(
                    CookieStoreError::KeyringUnavailable("mock write rejected".into()),
                ),
            }
        }
    }

    fn sample_session_cookie(name: &str, value: &str, domain: &str) -> PersistedSessionCookie {
        PersistedSessionCookie {
            name: name.to_string(),
            value: value.to_string(),
            domain: domain.to_string(),
            path: "/".to_string(),
            secure: true,
            http_only: true,
            same_site: "lax".to_string(),
        }
    }

    fn sample_persistent_cookie(
        name: &str,
        value: &str,
        domain: &str,
        path: &str,
        expires_unix: i64,
        same_site: &str,
    ) -> PersistedCookie {
        PersistedCookie {
            name: name.to_string(),
            value: value.to_string(),
            domain: domain.to_string(),
            path: path.to_string(),
            secure: true,
            http_only: true,
            same_site: same_site.to_string(),
            expires_unix,
        }
    }

    #[test]
    fn keyring_account_is_separate_from_password_vault() {
        assert_ne!(COOKIE_KEYRING_ACCOUNT, "vault-master-key");
    }

    #[test]
    fn zeroizing_key_redacts_debug_output() {
        let key = ZeroizingKey::from_bytes([0xab; 32]);
        let dbg = format!("{key:?}");
        assert_eq!(dbg, "ZeroizingKey([REDACTED])");
        assert!(!dbg.contains("abab"));
    }

    #[test]
    fn roundtrips_encrypted_session_cookies_with_owner_only_perms_and_no_plaintext() {
        let dir = temp_profile_dir("roundtrip-enc");
        let store = MockKeyStore::new();
        let cookies = vec![sample_session_cookie(
            "_pinterest_sess",
            "tok_secret_value_123",
            ".pinterest.com",
        )];

        cookie_jar::save_session_cookies_with_store(&dir, &cookies, &store)
            .expect("save encrypted session cookies");

        let enc_path = session_cookies_path(&dir);
        assert!(enc_path.is_file());
        assert!(!cookie_jar::legacy_session_cookies_json_path(&dir).exists());

        // Ciphertext on disk must never contain cookie names, domains, or values.
        let disk_raw = fs::read_to_string(&enc_path).expect("read enc envelope");
        assert!(!disk_raw.contains("_pinterest_sess"));
        assert!(!disk_raw.contains("tok_secret_value_123"));
        assert!(!disk_raw.contains("pinterest.com"));

        // Must never write any fallback key file to disk.
        let entries: Vec<String> = fs::read_dir(&dir)
            .unwrap()
            .flatten()
            .map(|e| e.file_name().to_string_lossy().into_owned())
            .collect();
        assert_eq!(entries, vec!["session_cookies.enc".to_string()]);

        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let file_mode = fs::metadata(&enc_path).unwrap().permissions().mode() & 0o777;
            assert_eq!(file_mode, 0o600);
            let dir_mode = fs::metadata(&dir).unwrap().permissions().mode() & 0o777;
            assert_eq!(dir_mode, 0o700);
        }

        assert_eq!(
            cookie_jar::load_or_migrate_session_cookies(&dir, &store).expect("load"),
            cookies
        );

        cookie_jar::save_session_cookies_with_store(&dir, &[], &store).expect("clear on empty");
        assert!(!enc_path.exists());

        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn fresh_profile_does_not_touch_keyring_when_no_cookie_files_exist() {
        let dir = temp_profile_dir("lazy-keyring");
        let store = MockKeyStore::new();
        store.set_mode(MockMode::Locked);

        assert!(
            cookie_jar::load_or_migrate_session_cookies(&dir, &store)
                .expect("empty session load")
                .is_empty()
        );
        assert!(
            cookie_jar::load_or_migrate_persistent_cookies(&dir, 1_700_000_000, &store)
                .expect("empty persistent load")
                .is_empty()
        );
        assert_eq!(store.read_count(), 0);
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn refuses_plaintext_fallback_when_keyring_unavailable_or_locked() {
        let dir = temp_profile_dir("no-fallback");
        let store = MockKeyStore::new();
        store.set_mode(MockMode::Unavailable);
        let cookies = vec![sample_session_cookie("sid", "secret_val", ".example.test")];

        let err = cookie_jar::save_session_cookies_with_store(&dir, &cookies, &store)
            .expect_err("must fail without plaintext fallback");
        assert!(matches!(err, CookieStoreError::KeyringUnavailable(_)));
        assert!(!session_cookies_path(&dir).exists());
        assert!(!cookie_jar::legacy_session_cookies_json_path(&dir).exists());
        assert_eq!(fs::read_dir(&dir).unwrap().count(), 0);

        store.set_mode(MockMode::Locked);
        let err = cookie_jar::save_persistent_cookies_with_store(
            &dir,
            &[sample_persistent_cookie(
                "pid",
                "psecret",
                ".example.test",
                "/app",
                2_000_000_000,
                "none",
            )],
            1_700_000_000,
            &store,
        )
        .expect_err("must fail when keyring locked");
        assert!(matches!(err, CookieStoreError::KeyringLocked(_)));
        assert_eq!(fs::read_dir(&dir).unwrap().count(), 0);

        // Keyring read succeeds (NoEntry) but write fails -> must fail closed without disk writes.
        store.set_mode(MockMode::RejectWrites);
        let err = cookie_jar::save_session_cookies_with_store(&dir, &cookies, &store)
            .expect_err("must fail when keyring rejects key store");
        assert!(matches!(err, CookieStoreError::KeyringUnavailable(_)));
        assert_eq!(fs::read_dir(&dir).unwrap().count(), 0);

        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn each_encrypted_save_uses_a_fresh_nonce() {
        let dir = temp_profile_dir("fresh-nonce");
        let store = MockKeyStore::with_key([0x5a; 32]);
        let cookies = vec![sample_session_cookie("tok", "same_secret", ".example.test")];

        cookie_jar::save_session_cookies_with_store(&dir, &cookies, &store).expect("save 1");
        let first = fs::read(session_cookies_path(&dir)).unwrap();
        cookie_jar::save_session_cookies_with_store(&dir, &cookies, &store).expect("save 2");
        let second = fs::read(session_cookies_path(&dir)).unwrap();

        assert_ne!(first, second, "re-encrypting must use a fresh random nonce");
        assert_eq!(
            cookie_jar::load_or_migrate_session_cookies(&dir, &store).unwrap(),
            cookies
        );
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn host_and_single_cookie_removal_preserve_unrelated_cookies_and_locked_stores() {
        let dir = temp_profile_dir("selective-delete");
        let store = MockKeyStore::with_key([0x33; 32]);
        let now = 1_700_000_000;

        let sess = vec![
            sample_session_cookie("a", "va", ".alpha.test"),
            sample_session_cookie("b", "vb", ".beta.test"),
        ];
        let pers = vec![
            sample_persistent_cookie("pa", "vpa", ".alpha.test", "/sub", now + 3600, "strict"),
            sample_persistent_cookie("pb", "vpb", ".beta.test", "/", now + 3600, "lax"),
        ];
        cookie_jar::save_session_cookies_with_store(&dir, &sess, &store).unwrap();
        cookie_jar::save_persistent_cookies_with_store(&dir, &pers, now, &store).unwrap();

        // While locked, selective removal must fail without clobbering existing stores.
        let sess_before = fs::read(session_cookies_path(&dir)).unwrap();
        let pers_before = fs::read(persistent_cookies_path(&dir)).unwrap();
        store.set_mode(MockMode::Locked);
        assert!(
            cookie_jar::remove_session_cookies_for_host_with_store(&dir, "alpha.test", &store)
                .is_err()
        );
        assert!(
            cookie_jar::remove_persistent_cookies_for_host_with_store(
                &dir,
                "alpha.test",
                now,
                &store
            )
            .is_err()
        );
        assert_eq!(fs::read(session_cookies_path(&dir)).unwrap(), sess_before);
        assert_eq!(
            fs::read(persistent_cookies_path(&dir)).unwrap(),
            pers_before
        );

        // Once unlocked, remove single cookie and per-host cookies cleanly.
        store.set_mode(MockMode::Normal);
        cookie_jar::remove_single_cookie_with_store(&dir, "pa", ".alpha.test", "/sub", now, &store)
            .unwrap();
        let pers_after_single =
            cookie_jar::load_or_migrate_persistent_cookies(&dir, now, &store).unwrap();
        assert_eq!(pers_after_single.len(), 1);
        assert_eq!(pers_after_single[0].name, "pb");

        cookie_jar::remove_session_cookies_for_host_with_store(&dir, "alpha.test", &store).unwrap();
        let sess_after_host = cookie_jar::load_or_migrate_session_cookies(&dir, &store).unwrap();
        assert_eq!(sess_after_host.len(), 1);
        assert_eq!(sess_after_host[0].name, "b");

        // Clearing only session cookies must preserve persistent cookies.
        clear_session_cookies_file(&dir);
        assert!(!session_cookies_path(&dir).exists());
        assert!(persistent_cookies_path(&dir).is_file());

        // Explicit full clear removes both stores.
        clear_all_cookie_stores_explicit(&dir);
        assert!(!persistent_cookies_path(&dir).exists());

        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn preserves_existing_encrypted_store_when_locked_missing_key_wrong_key_or_corrupt() {
        let dir = temp_profile_dir("no-clobber");
        let store = MockKeyStore::with_key([0x11; 32]);
        let original = vec![sample_session_cookie("auth", "keep_me", ".example.test")];
        cookie_jar::save_session_cookies_with_store(&dir, &original, &store).expect("initial save");
        let original_bytes = fs::read(session_cookies_path(&dir)).unwrap();

        // 1. Keyring locked -> load fails, save (both non-empty and empty) refuses to overwrite/delete.
        store.set_mode(MockMode::Locked);
        assert!(matches!(
            cookie_jar::load_or_migrate_session_cookies(&dir, &store),
            Err(CookieStoreError::KeyringLocked(_))
        ));
        assert!(matches!(
            cookie_jar::save_session_cookies_with_store(&dir, &[], &store),
            Err(CookieStoreError::KeyringLocked(_))
        ));
        assert!(matches!(
            cookie_jar::save_session_cookies_with_store(
                &dir,
                &[sample_session_cookie("new", "v", ".x.test")],
                &store,
            ),
            Err(CookieStoreError::KeyringLocked(_))
        ));
        assert_eq!(
            fs::read(session_cookies_path(&dir)).unwrap(),
            original_bytes
        );

        // 2. Missing key in keyring -> must NOT generate a new key or overwrite existing file.
        store.set_mode(MockMode::Normal);
        store.clear_key();
        assert!(matches!(
            cookie_jar::load_or_migrate_session_cookies(&dir, &store),
            Err(CookieStoreError::KeyMissing)
        ));
        assert!(matches!(
            cookie_jar::save_session_cookies_with_store(&dir, &[], &store),
            Err(CookieStoreError::KeyMissing)
        ));
        assert!(matches!(
            cookie_jar::save_session_cookies_with_store(
                &dir,
                &[sample_session_cookie("new", "v", ".x.test")],
                &store,
            ),
            Err(CookieStoreError::KeyMissing)
        ));
        assert_eq!(
            fs::read(session_cookies_path(&dir)).unwrap(),
            original_bytes
        );

        // 3. Wrong key in keyring -> AEAD tag check fails, original ciphertext preserved.
        store.set_raw_key([0x22; 32]);
        assert!(matches!(
            cookie_jar::load_or_migrate_session_cookies(&dir, &store),
            Err(CookieStoreError::CorruptedOrWrongKey(_))
        ));
        assert!(matches!(
            cookie_jar::save_session_cookies_with_store(&dir, &[], &store),
            Err(CookieStoreError::CorruptedOrWrongKey(_))
        ));
        assert_eq!(
            fs::read(session_cookies_path(&dir)).unwrap(),
            original_bytes
        );

        // 4. Restoring the original key recovers all cookies intact!
        store.set_raw_key([0x11; 32]);
        assert_eq!(
            cookie_jar::load_or_migrate_session_cookies(&dir, &store).expect("recover"),
            original
        );

        // 5. Corrupt ciphertext on disk -> load and save fail closed without deleting corrupt bytes.
        let mut tampered = original_bytes.clone();
        let last = tampered.len() - 5;
        tampered[last] ^= 0xff;
        fs::write(session_cookies_path(&dir), &tampered).unwrap();
        assert!(matches!(
            cookie_jar::load_or_migrate_session_cookies(&dir, &store),
            Err(CookieStoreError::CorruptedOrWrongKey(_))
        ));
        assert!(matches!(
            cookie_jar::save_session_cookies_with_store(
                &dir,
                &[sample_session_cookie("new", "v", ".x.test")],
                &store,
            ),
            Err(CookieStoreError::CorruptedOrWrongKey(_))
        ));
        assert_eq!(fs::read(session_cookies_path(&dir)).unwrap(), tampered);

        // 6. Cross-store substitution (moving session envelope into persistent slot) fails AAD/kind check.
        fs::write(persistent_cookies_path(&dir), &original_bytes).unwrap();
        assert!(matches!(
            cookie_jar::load_or_migrate_persistent_cookies(&dir, 1_700_000_000, &store),
            Err(CookieStoreError::CorruptedOrWrongKey(_))
        ));

        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn migrates_legacy_session_json_recoverably_across_lock_and_interruption() {
        let dir = temp_profile_dir("migrate-json");
        let legacy_path = cookie_jar::legacy_session_cookies_json_path(&dir);
        let legacy_json = r#"{
            "version": 1,
            "cookies": [
                {
                    "name": "legacy_sess",
                    "value": "old_secret_tok",
                    "domain": ".example.test",
                    "path": "/account",
                    "secure": true,
                    "httpOnly": true,
                    "sameSite": "strict"
                }
            ]
        }"#;
        fs::write(&legacy_path, legacy_json).unwrap();

        // While keyring is locked: migration fails, legacy JSON stays intact.
        let store = MockKeyStore::new();
        store.set_mode(MockMode::Locked);
        assert!(matches!(
            cookie_jar::load_or_migrate_session_cookies(&dir, &store),
            Err(CookieStoreError::KeyringLocked(_))
        ));
        assert!(legacy_path.is_file());
        assert!(!session_cookies_path(&dir).exists());

        // Once unlocked: migrates to encrypted store and removes plaintext JSON.
        store.set_mode(MockMode::Normal);
        let migrated =
            cookie_jar::load_or_migrate_session_cookies(&dir, &store).expect("migrate legacy json");
        assert_eq!(migrated.len(), 1);
        assert_eq!(migrated[0].name, "legacy_sess");
        assert_eq!(migrated[0].value, "old_secret_tok");
        assert_eq!(migrated[0].path, "/account");
        assert_eq!(migrated[0].same_site, "strict");
        assert!(session_cookies_path(&dir).is_file());
        assert!(!legacy_path.exists());

        // Simulate interrupted migration: both `.enc` and legacy `.json` (with an extra cookie) exist.
        let interrupted_json = r#"{
            "version": 1,
            "cookies": [
                {
                    "name": "legacy_sess",
                    "value": "stale_value_must_not_clobber",
                    "domain": ".example.test",
                    "path": "/account",
                    "secure": true,
                    "httpOnly": true,
                    "sameSite": "strict"
                },
                {
                    "name": "extra_sess",
                    "value": "recovered_tok",
                    "domain": ".example.test",
                    "path": "/",
                    "secure": false,
                    "httpOnly": false,
                    "sameSite": "lax"
                }
            ]
        }"#;
        fs::write(&legacy_path, interrupted_json).unwrap();

        let recovered = cookie_jar::load_or_migrate_session_cookies(&dir, &store)
            .expect("recover interrupted migration");
        assert_eq!(recovered.len(), 2);
        assert_eq!(
            recovered
                .iter()
                .find(|c| c.name == "legacy_sess")
                .map(|c| c.value.as_str()),
            Some("old_secret_tok"),
            "newer encrypted entry must win over stale legacy JSON entry"
        );
        assert_eq!(
            recovered
                .iter()
                .find(|c| c.name == "extra_sess")
                .map(|c| c.value.as_str()),
            Some("recovered_tok"),
            "missing entry from interrupted migration must be preserved"
        );
        assert!(!legacy_path.exists());

        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn corrupt_legacy_session_json_is_preserved_not_deleted() {
        let dir = temp_profile_dir("corrupt-legacy-json");
        let legacy_path = cookie_jar::legacy_session_cookies_json_path(&dir);
        fs::write(&legacy_path, b"{not valid json").unwrap();

        let store = MockKeyStore::new();
        assert!(matches!(
            cookie_jar::load_or_migrate_session_cookies(&dir, &store),
            Err(CookieStoreError::CorruptedLegacySource(_))
        ));
        assert!(legacy_path.is_file());
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn persistent_cookies_preserve_expiry_and_filter_expired_on_reload() {
        let dir = temp_profile_dir("persistent-expiry");
        let store = MockKeyStore::new();
        let now = 1_700_000_000;
        let cookies = vec![
            sample_persistent_cookie(
                "short_lived",
                "short_val",
                ".example.test",
                "/sub",
                now + 60,
                "strict",
            ),
            sample_persistent_cookie(
                "long_lived",
                "long_val",
                ".example.test",
                "/",
                now + 3600,
                "none",
            ),
            sample_persistent_cookie(
                "already_expired",
                "dead_val",
                ".example.test",
                "/",
                now - 10,
                "lax",
            ),
        ];

        cookie_jar::save_persistent_cookies_with_store(&dir, &cookies, now, &store)
            .expect("save persistent");

        let disk_raw = fs::read_to_string(persistent_cookies_path(&dir)).unwrap();
        assert!(!disk_raw.contains("short_val"));
        assert!(!disk_raw.contains("long_val"));
        assert!(!disk_raw.contains("example.test"));

        let loaded_soon = cookie_jar::load_or_migrate_persistent_cookies(&dir, now + 30, &store)
            .expect("load at +30s");
        assert_eq!(loaded_soon.len(), 2);

        let loaded_later = cookie_jar::load_or_migrate_persistent_cookies(&dir, now + 120, &store)
            .expect("load at +120s");
        assert_eq!(loaded_later.len(), 1);
        assert_eq!(loaded_later[0].name, "long_lived");
        assert_eq!(loaded_later[0].expires_unix, now + 3600);
        assert_eq!(loaded_later[0].same_site, "none");

        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn migrates_legacy_netscape_cookies_and_preserves_on_locked_keyring() {
        let dir = temp_profile_dir("migrate-netscape");
        let legacy_txt = cookie_jar::legacy_netscape_cookies_path(&dir);
        let raw = "\
# Netscape HTTP Cookie File
.example.test\tTRUE\t/\tTRUE\t2000000000\t_auth\tnetscape_val_1
#HttpOnly_.example.test\tTRUE\t/app\tTRUE\t2000000000\t_sess\tnetscape_secret_2
.expired.test\tTRUE\t/\tFALSE\t1000\told\texpired_val
";
        fs::write(&legacy_txt, raw).unwrap();

        let store = MockKeyStore::new();
        store.set_mode(MockMode::Locked);
        assert!(matches!(
            cookie_jar::load_or_migrate_persistent_cookies(&dir, 1_700_000_000, &store),
            Err(CookieStoreError::KeyringLocked(_))
        ));
        assert!(legacy_txt.is_file());
        assert!(!persistent_cookies_path(&dir).exists());

        store.set_mode(MockMode::Normal);
        let migrated = cookie_jar::load_or_migrate_persistent_cookies(&dir, 1_700_000_000, &store)
            .expect("migrate netscape");
        assert_eq!(migrated.len(), 2);
        assert!(!legacy_txt.exists());
        assert!(persistent_cookies_path(&dir).is_file());
        let disk = fs::read_to_string(persistent_cookies_path(&dir)).unwrap();
        assert!(!disk.contains("netscape_secret_2"));

        let _ = fs::remove_dir_all(&dir);
    }

    #[cfg(target_os = "linux")]
    #[test]
    fn migrates_legacy_sqlite_cookies_recoverably_and_preserves_corrupt_db() {
        use std::ffi::{CString, c_char, c_int, c_void};
        use std::ptr;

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

        let dir = temp_profile_dir("migrate-sqlite");
        let sqlite_path = cookie_jar::legacy_sqlite_cookies_path(&dir);
        let c_path = CString::new(sqlite_path.to_string_lossy().as_bytes()).unwrap();
        let sql = CString::new(
            "CREATE TABLE moz_cookies (id INTEGER PRIMARY KEY, name TEXT, value TEXT, host TEXT, path TEXT, expiry INTEGER, lastAccessed INTEGER, isSecure INTEGER, isHttpOnly INTEGER, sameSite INTEGER);\
             INSERT INTO moz_cookies VALUES (1, '_pinterest_sess', 'old_tok', '.pinterest.com', '/', 2000000000, 1700000000, 1, 1, 0);\
             INSERT INTO moz_cookies VALUES (2, '_pinterest_sess', 'newest_tok', '.pinterest.com', '/', 2000000500, 1700000001, 1, 1, 0);\
             INSERT INTO moz_cookies VALUES (3, 'strict_c', 'strict_val', 'app.example.test', '/sub', 2000001000, 1700000002, 1, 0, 2);\
             INSERT INTO moz_cookies VALUES (4, 'expired_c', 'dead', '.example.test', '/', 1000, 1000, 0, 0, 1);",
        )
        .unwrap();

        unsafe {
            let mut db: *mut c_void = ptr::null_mut();
            assert_eq!(sqlite3_open(c_path.as_ptr(), &mut db), 0);
            assert_eq!(
                sqlite3_exec(
                    db,
                    sql.as_ptr(),
                    ptr::null(),
                    ptr::null_mut(),
                    ptr::null_mut()
                ),
                0
            );
            sqlite3_close(db);
        }

        let store = MockKeyStore::new();
        // Locked keyring must preserve cookies.sqlite completely untouched.
        store.set_mode(MockMode::Locked);
        assert!(matches!(
            cookie_jar::load_or_migrate_persistent_cookies(&dir, 1_700_000_000, &store),
            Err(CookieStoreError::KeyringLocked(_))
        ));
        assert!(sqlite_path.is_file());

        // Unlocked keyring migrates newest rows with exact attributes and removes cookies.sqlite.
        store.set_mode(MockMode::Normal);
        let migrated = cookie_jar::load_or_migrate_persistent_cookies(&dir, 1_700_000_000, &store)
            .expect("migrate sqlite");
        assert_eq!(migrated.len(), 2);
        assert!(!sqlite_path.exists());
        assert!(persistent_cookies_path(&dir).is_file());

        let pin = migrated
            .iter()
            .find(|c| c.name == "_pinterest_sess")
            .expect("migrated _pinterest_sess");
        assert_eq!(pin.value, "newest_tok");
        assert_eq!(pin.same_site, "none");
        assert_eq!(pin.expires_unix, 2_000_000_500);
        assert!(pin.secure && pin.http_only);

        let strict_c = migrated
            .iter()
            .find(|c| c.name == "strict_c")
            .expect("migrated strict_c");
        assert_eq!(strict_c.path, "/sub");
        assert_eq!(strict_c.same_site, "strict");
        assert!(strict_c.secure && !strict_c.http_only);

        let disk = fs::read_to_string(persistent_cookies_path(&dir)).unwrap();
        assert!(!disk.contains("newest_tok"));
        assert!(!disk.contains("strict_val"));

        // Interrupted SQLite migration: both `persistent_cookies.enc` and `cookies.sqlite` + sidecars exist.
        let interrupted_sql = CString::new(
            "CREATE TABLE moz_cookies (id INTEGER PRIMARY KEY, name TEXT, value TEXT, host TEXT, path TEXT, expiry INTEGER, lastAccessed INTEGER, isSecure INTEGER, isHttpOnly INTEGER, sameSite INTEGER);\
             INSERT INTO moz_cookies VALUES (1, '_pinterest_sess', 'stale_sqlite_tok', '.pinterest.com', '/', 2000000100, 1700000000, 1, 1, 0);\
             INSERT INTO moz_cookies VALUES (2, 'recovered_from_sqlite', 'extra_val', '.extra.test', '/p', 2000002000, 1700000000, 1, 1, 1);",
        )
        .unwrap();
        unsafe {
            let mut db: *mut c_void = ptr::null_mut();
            assert_eq!(sqlite3_open(c_path.as_ptr(), &mut db), 0);
            assert_eq!(
                sqlite3_exec(
                    db,
                    interrupted_sql.as_ptr(),
                    ptr::null(),
                    ptr::null_mut(),
                    ptr::null_mut()
                ),
                0
            );
            sqlite3_close(db);
        }
        let wal_path = dir.join("cookies.sqlite-wal");
        let shm_path = dir.join("cookies.sqlite-shm");
        fs::write(&wal_path, b"dummy-wal").unwrap();
        fs::write(&shm_path, b"dummy-shm").unwrap();

        let recovered = cookie_jar::load_or_migrate_persistent_cookies(&dir, 1_700_000_000, &store)
            .expect("recover interrupted sqlite migration");
        assert_eq!(recovered.len(), 3);
        assert_eq!(
            recovered
                .iter()
                .find(|c| c.name == "_pinterest_sess")
                .map(|c| c.value.as_str()),
            Some("newest_tok"),
            "newer encrypted entry must win over stale sqlite row"
        );
        assert!(recovered.iter().any(|c| c.name == "recovered_from_sqlite"));
        assert!(!sqlite_path.exists());
        assert!(!wal_path.exists());
        assert!(!shm_path.exists());

        // Corrupt cookies.sqlite must NOT be deleted.
        let corrupt_dir = temp_profile_dir("corrupt-sqlite");
        let corrupt_sqlite = cookie_jar::legacy_sqlite_cookies_path(&corrupt_dir);
        fs::write(&corrupt_sqlite, b"not a valid sqlite database").unwrap();
        assert!(matches!(
            cookie_jar::load_or_migrate_persistent_cookies(&corrupt_dir, 1_700_000_000, &store),
            Err(CookieStoreError::CorruptedLegacySource(_))
        ));
        assert!(corrupt_sqlite.is_file());

        let _ = fs::remove_dir_all(&dir);
        let _ = fs::remove_dir_all(&corrupt_dir);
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

    struct WriteOnlyOrCorruptReadbackKeyStore {
        mode: &'static str,
        wrote: std::sync::atomic::AtomicBool,
    }

    impl CookieKeyStore for WriteOnlyOrCorruptReadbackKeyStore {
        fn get_key(&self) -> Result<Option<ZeroizingKey>, CookieStoreError> {
            if !self.wrote.load(std::sync::atomic::Ordering::Acquire) {
                return Ok(None);
            }
            match self.mode {
                "none" => Ok(None),
                "wrong" => Ok(Some(ZeroizingKey::from_bytes([0x5A; 32]))),
                _ => Err(CookieStoreError::KeyringUnavailable(
                    "simulated keyring readback error".into(),
                )),
            }
        }

        fn set_key(&self, _key: &ZeroizingKey) -> Result<(), CookieStoreError> {
            self.wrote.store(true, std::sync::atomic::Ordering::Release);
            Ok(())
        }
    }

    #[test]
    fn keyring_write_that_fails_readback_fails_closed_and_preserves_legacy_cookies() {
        for mode in ["none", "wrong", "err"] {
            let dir = temp_profile_dir(&format!("readback-{mode}"));
            let legacy_json_path = cookie_jar::legacy_session_cookies_json_path(&dir);
            let legacy_json = r#"{"version":1,"cookies":[{"name":"sid","value":"legacy_tok_keep","domain":".example.test","path":"/","secure":true,"httpOnly":true,"sameSite":"lax"}]}"#;
            fs::write(&legacy_json_path, legacy_json).unwrap();

            let store = WriteOnlyOrCorruptReadbackKeyStore {
                mode,
                wrote: std::sync::atomic::AtomicBool::new(false),
            };
            assert!(
                cookie_jar::load_or_migrate_session_cookies(&dir, &store).is_err(),
                "mode={mode} must fail closed when keyring readback fails"
            );
            assert!(
                !session_cookies_path(&dir).exists(),
                "mode={mode} must not write encrypted file when readback fails"
            );
            assert_eq!(
                fs::read_to_string(&legacy_json_path).unwrap(),
                legacy_json,
                "mode={mode} must preserve legacy session JSON untouched"
            );

            let cookie = PersistedCookie {
                name: "auth".into(),
                value: "synthetic_tok".into(),
                domain: ".example.test".into(),
                path: "/".into(),
                secure: true,
                http_only: true,
                same_site: "lax".into(),
                expires_unix: 2_000_000_000,
            };
            let store2 = WriteOnlyOrCorruptReadbackKeyStore {
                mode,
                wrote: std::sync::atomic::AtomicBool::new(false),
            };
            assert!(
                cookie_jar::save_persistent_cookies_with_store(
                    &dir,
                    &[cookie],
                    1_700_000_000,
                    &store2
                )
                .is_err(),
                "mode={mode} must fail closed on fresh persistent save"
            );
            assert!(!persistent_cookies_path(&dir).exists());

            let _ = fs::remove_dir_all(&dir);
        }
    }

    #[test]
    fn stale_snapshot_generation_never_resurrects_cleared_cookies() {
        let dir = temp_profile_dir("stale-gen");
        let store = MockKeyStore::new();
        let persistent = vec![PersistedCookie {
            name: "auth".into(),
            value: "tok_before_clear".into(),
            domain: ".example.test".into(),
            path: "/".into(),
            secure: true,
            http_only: true,
            same_site: "lax".into(),
            expires_unix: 2_000_000_000,
        }];
        let session = vec![PersistedSessionCookie {
            name: "sid".into(),
            value: "sess_before_clear".into(),
            domain: ".example.test".into(),
            path: "/".into(),
            secure: true,
            http_only: true,
            same_site: "lax".into(),
        }];

        cookie_jar::save_persistent_cookies_with_store(&dir, &persistent, 1_700_000_000, &store)
            .expect("initial persistent save");
        cookie_jar::save_session_cookies_with_store(&dir, &session, &store)
            .expect("initial session save");

        // Capture generation BEFORE clear (simulating an in-flight async snapshot).
        let stale_gen = cookie_jar::current_snapshot_generation();

        // User clears all cookies.
        clear_all_cookie_stores_explicit(&dir);
        assert!(!persistent_cookies_path(&dir).exists());
        assert!(!session_cookies_path(&dir).exists());

        // Stale snapshot finishes AFTER clear -> must be skipped and leave disk empty.
        let wrote_p = cookie_jar::save_persistent_cookies_if_generation_with_store(
            &dir,
            &persistent,
            1_700_000_000,
            stale_gen,
            &store,
        )
        .expect("stale persistent save skipped");
        let wrote_s = cookie_jar::save_session_cookies_if_generation_with_store(
            &dir, &session, stale_gen, &store,
        )
        .expect("stale session save skipped");
        assert!(!wrote_p);
        assert!(!wrote_s);
        assert!(!persistent_cookies_path(&dir).exists());
        assert!(!session_cookies_path(&dir).exists());

        // A fresh snapshot captured AFTER clear succeeds.
        let fresh_gen = cookie_jar::current_snapshot_generation();
        let wrote_fresh = cookie_jar::save_persistent_cookies_if_generation_with_store(
            &dir,
            &persistent,
            1_700_000_000,
            fresh_gen,
            &store,
        )
        .expect("fresh persistent save");
        assert!(wrote_fresh);
        assert!(persistent_cookies_path(&dir).is_file());

        let _ = fs::remove_dir_all(&dir);
    }

    #[cfg(unix)]
    #[test]
    fn cookie_crypto_private_write_refuses_symlink_destination() {
        use std::os::unix::fs::symlink;

        let dir = temp_profile_dir("cookie-symlink");
        let outside = dir.join("outside.txt");
        fs::write(&outside, b"untouched").unwrap();
        let link = persistent_cookies_path(&dir);
        symlink(&outside, &link).unwrap();

        assert!(cookie_crypto::write_private_file_atomic(&link, b"payload").is_err());
        assert_eq!(fs::read(&outside).unwrap(), b"untouched");

        let _ = fs::remove_dir_all(&dir);
    }
}
