use super::*;

pub(super) struct PrivateSession {
    pub id: u64,
    pub block_third_party_cookies: bool,
    pub preferences: UserPreferences,
    pub downloads: DownloadStore,
    pub wallpapers: WallpaperStore,
    pub site_permissions: SitePermissionsStore,
    #[cfg(target_os = "linux")]
    pdf_cache: Option<tempfile::TempDir>,
}

impl PrivateSession {
    pub fn new(id: u64, mut preferences: UserPreferences) -> Self {
        preferences.muted_origins.clear();
        // Keep Private windows isolated from account-gated search engines (Google/Bing) that
        // redirect signed-out private searches to SafeSearch / age-verification sign-in walls.
        if matches!(
            preferences.search_provider,
            SearchProvider::Google | SearchProvider::Bing
        ) {
            preferences.search_provider = SearchProvider::DuckDuckGo;
        }
        Self {
            id,
            block_third_party_cookies: true,
            preferences,
            downloads: DownloadStore::default(),
            wallpapers: WallpaperStore::with_defaults(PathBuf::new()),
            site_permissions: SitePermissionsStore::default(),
            #[cfg(target_os = "linux")]
            pdf_cache: None,
        }
    }

    #[cfg(target_os = "linux")]
    pub(super) fn pdf_cache_dir(&mut self) -> std::io::Result<PathBuf> {
        if self.pdf_cache.is_none() {
            self.pdf_cache = Some(create_ephemeral_pdf_cache_dir()?);
        }
        Ok(self.pdf_cache.as_ref().unwrap().path().to_path_buf())
    }
}

/// The private session owns the only cleanup handle. Never reopen a directory by ID.
#[cfg(target_os = "linux")]
pub fn create_ephemeral_pdf_cache_dir() -> std::io::Result<tempfile::TempDir> {
    use std::os::unix::fs::PermissionsExt;
    tempfile::Builder::new()
        .prefix("nimble-private-pdf-")
        .permissions(fs::Permissions::from_mode(0o700))
        .tempdir()
}

#[cfg(target_os = "linux")]
thread_local! {
    static CONTEXT: RefCell<Option<(u64, webkit2gtk::WebContext)>> = const { RefCell::new(None) };
}

#[cfg(target_os = "linux")]
fn apply_cookie_policy(context: &webkit2gtk::WebContext, blocked: bool) {
    use webkit2gtk::{CookieAcceptPolicy, CookieManagerExt, WebContextExt};

    if let Some(cookies) = context.cookie_manager() {
        cookies.set_accept_policy(if blocked {
            CookieAcceptPolicy::NoThirdParty
        } else {
            CookieAcceptPolicy::Always
        });
    }
}

#[cfg(target_os = "linux")]
pub(crate) fn create_context(block_third_party_cookies: bool) -> webkit2gtk::WebContext {
    use webkit2gtk::{CacheModel, WebContextExt, WebsiteDataManager, WebsiteDataManagerExt};

    let data = WebsiteDataManager::new_ephemeral();
    // WebKit's tracking prevention overrides the explicit cookie acceptance policy.
    data.set_itp_enabled(false);
    let mps = build_memory_pressure_settings();
    let context = webkit2gtk::WebContext::builder()
        .website_data_manager(&data)
        .memory_pressure_settings(&mps)
        .build();
    crate::sandbox::configure_linux_web_context(&context);
    crate::attach_procname_web_extension(&context);
    context.set_cache_model(CacheModel::DocumentBrowser);
    apply_cookie_policy(&context, block_third_party_cookies);
    context
}

#[cfg(target_os = "linux")]
pub(super) fn context(app: &AppHandle, id: u64) -> Result<webkit2gtk::WebContext, String> {
    let state = app.state::<ShellState>();
    let browser = state.browser.lock().expect("shell state lock poisoned");
    let session = browser
        .private_session
        .as_ref()
        .filter(|session| session.id == id)
        .ok_or("private session has ended")?;
    CONTEXT.with(|slot| {
        let mut slot = slot.borrow_mut();
        if let Some((existing_id, context)) = slot.as_ref()
            && *existing_id == id
        {
            return Ok(context.clone());
        }

        let context = create_context(session.block_third_party_cookies);
        attach_webkit_downloads(app, &context, Some(id));
        *slot = Some((id, context.clone()));
        Ok(context)
    })
}

#[cfg(target_os = "linux")]
pub(super) fn release_context(id: u64) {
    use webkit2gtk::DownloadExt;

    let downloads = ACTIVE_DOWNLOADS.with(|active| {
        let mut active = active.borrow_mut();
        let keys: Vec<_> = active
            .keys()
            .filter(|key| key.0 == Some(id))
            .copied()
            .collect();
        keys.into_iter()
            .filter_map(|key| active.remove(&key))
            .collect::<Vec<_>>()
    });
    for download in downloads {
        download.cancel();
    }

    CONTEXT.with(|slot| {
        let mut slot = slot.borrow_mut();
        if slot.as_ref().is_some_and(|(current, _)| *current == id) {
            slot.take();
        }
    });
    crate::clear_web_process_pool_for_profile(Some(id));
}

pub(super) fn open(app: &AppHandle, state: &ShellState, source: &str) -> Result<(), String> {
    dismiss_tools_and_overlays(app, state, source);
    open_browser_window(app, state, new_window_payload(None), None, None, true)?;
    Ok(())
}

#[cfg(target_os = "linux")]
pub(super) fn set_cookie_policy(
    app: &AppHandle,
    state: &ShellState,
    win: &str,
    blocked: bool,
) -> Result<(), String> {
    let id = {
        let mut browser = state.browser.lock().expect("shell state lock poisoned");
        let id = browser
            .profile_for(win)?
            .ok_or("Cookie control is available in private windows")?;
        let session = browser
            .private_session
            .as_mut()
            .ok_or("private session has ended")?;
        session.block_third_party_cookies = blocked;
        id
    };
    let handle = app.clone();
    run_on_gtk_main_sync(app, move || {
        let context = context(&handle, id)?;
        let state = handle.state::<ShellState>();
        let browser = state.browser.lock().expect("shell state lock poisoned");
        if let Some(session) = browser
            .private_session
            .as_ref()
            .filter(|session| session.id == id)
        {
            apply_cookie_policy(&context, session.block_third_party_cookies);
        }
        Ok(())
    })?;
    sync_shared_mutation_and_broadcast(app, state, win, |_| {});
    Ok(())
}

#[cfg(test)]
mod search_isolation_tests {
    use super::*;

    #[test]
    fn private_session_defaults_account_gated_search_providers_to_duckduckgo() {
        let google_prefs = UserPreferences {
            search_provider: SearchProvider::Google,
            ..Default::default()
        };
        let private_from_google = PrivateSession::new(1, google_prefs);
        assert_eq!(
            private_from_google.preferences.search_provider,
            SearchProvider::DuckDuckGo
        );

        let brave_prefs = UserPreferences {
            search_provider: SearchProvider::Brave,
            ..Default::default()
        };
        let private_from_brave = PrivateSession::new(2, brave_prefs);
        assert_eq!(
            private_from_brave.preferences.search_provider,
            SearchProvider::Brave
        );
    }
}

#[cfg(all(test, target_os = "linux"))]
mod tests {
    use super::*;
    use webkit2gtk::{CookieAcceptPolicy, CookieManagerExt, WebContextExt, WebsiteDataManagerExt};

    #[test]
    fn pdf_cache_lives_only_as_long_as_its_session() {
        let mut session = PrivateSession::new(3, UserPreferences::default());
        let dir = session.pdf_cache_dir().unwrap();
        assert_eq!(session.pdf_cache_dir().unwrap(), dir);
        fs::write(dir.join("preview.pdf"), b"%PDF").unwrap();
        drop(session);
        assert!(!dir.exists());
    }

    #[test]
    fn private_cookie_switch_sets_webkits_accept_policy() {
        crate::tests::run_on_test_gtk_thread(|| {
            if gtk::init().is_err() {
                eprintln!("Skipping the private WebKit policy test without a display");
                return;
            }

            let context = create_context(true);
            assert!(context.is_ephemeral());
            let data = context.website_data_manager().unwrap();
            assert!(data.is_ephemeral());
            assert!(!data.is_itp_enabled());

            let cookies = context.cookie_manager().unwrap();
            let main = glib::MainContext::default();
            assert_eq!(
                main.block_on(cookies.accept_policy_future()).unwrap(),
                CookieAcceptPolicy::NoThirdParty
            );
            apply_cookie_policy(&context, false);
            assert_eq!(
                main.block_on(cookies.accept_policy_future()).unwrap(),
                CookieAcceptPolicy::Always
            );
            apply_cookie_policy(&context, true);
            assert_eq!(
                main.block_on(cookies.accept_policy_future()).unwrap(),
                CookieAcceptPolicy::NoThirdParty
            );
        });
    }
}
