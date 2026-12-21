#![cfg(target_os = "linux")]

use std::cell::Cell;
use std::env;
use std::fs;
use std::path::PathBuf;
use std::rc::Rc;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use nimble_lib::navigation::{SearchProvider, parse_address_bar_input};
use nimble_lib::platform;
use nimble_lib::preferences::{
    AppearanceMode, DownloadBehavior, StartupPreference, UserPreferences, UserPreferencesUpdate,
    unique_download_path,
};
use nimble_lib::shields::{self, BlockingLevel, SiteShieldsConfig};
use nimble_lib::site_permissions::{PermissionState, SitePermissionKind, SitePermissionsStore};
use nimble_lib::spellcheck;
use nimble_lib::system_integration;
use url::Url;
use webkit2gtk::{LoadEvent, SettingsExt, UserContentManager, WebContext, WebView, WebViewExt};

fn init_gtk_for_test() -> bool {
    if env::var_os("DISPLAY").is_none() && env::var_os("WAYLAND_DISPLAY").is_none() {
        return false;
    }
    gtk::init().is_ok()
}

fn temp_dir(name: &str) -> PathBuf {
    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_nanos();
    let dir = env::temp_dir().join(format!("nimble-e2e-{name}-{nanos}"));
    fs::create_dir_all(&dir).expect("create temp dir");
    dir
}

fn pump_until(timeout: Duration, mut pred: impl FnMut() -> bool) -> bool {
    let deadline = Instant::now() + timeout;
    let main = glib::MainContext::default();
    while Instant::now() < deadline {
        if pred() {
            return true;
        }
        main.iteration(false);
        std::thread::sleep(Duration::from_millis(8));
    }
    pred()
}

fn eval_js_string(wv: &WebView, js: &str) -> Option<String> {
    let result: Rc<std::cell::RefCell<Option<String>>> = Rc::new(std::cell::RefCell::new(None));
    let done = Rc::new(Cell::new(false));
    let res_cb = Rc::clone(&result);
    let done_cb = Rc::clone(&done);
    wv.evaluate_javascript(js, None, None, None::<&gio::Cancellable>, move |outcome| {
        if let Ok(val) = outcome {
            *res_cb.borrow_mut() = Some(val.to_string());
        }
        done_cb.set(true);
    });
    pump_until(Duration::from_secs(4), || done.get());
    result.borrow().clone()
}

#[test]
fn e2e_settings_startup_appearance_search_performance_downloads_and_reset() {
    let dir = temp_dir("prefs");
    let prefs_path = dir.join("preferences.json");
    let custom_dl_dir = dir.join("custom-downloads");
    fs::create_dir_all(&custom_dl_dir).unwrap();

    // 1. On startup + Appearance + Search engines (Google, Brave, DuckDuckGo, Bing)
    let mut prefs = UserPreferences::default();
    prefs
        .apply_update(UserPreferencesUpdate {
            startup: Some(StartupPreference::NewTab),
            appearance: Some(AppearanceMode::Light),
            search_provider: Some(SearchProvider::DuckDuckGo),
            download_behavior: Some(DownloadBehavior::AutoSave),
            download_dir: Some(custom_dl_dir.to_string_lossy().to_string()),
            tab_sleep_minutes: Some(30),
            sleep_exclusions: Some(vec!["Mail.Google.COM".to_string(), "localhost".to_string()]),
            default_font_family: Some("DM Sans".to_string()),
            default_font_size: Some(18),
            minimum_font_size: Some(12),
            caret_browsing: Some(true),
            spellcheck_enabled: Some(true),
            spellcheck_languages: Some(vec!["en_US".to_string(), "en_GB".to_string()]),
            translate_language: Some("tl".to_string()),
            translate_endpoint: Some(String::new()),
            custom_shortcuts: Some(std::collections::BTreeMap::from([
                ("new-tab".to_string(), "Alt+T".to_string()),
                ("open-settings".to_string(), "Ctrl+Shift+,".to_string()),
                ("reload".to_string(), "Ctrl+R".to_string()), // matches default -> pruned
            ])),
            confirm_close_multiple_tabs: Some(false),
            ..Default::default()
        })
        .expect("apply update");
    prefs.save_to_path(&prefs_path).expect("save preferences");

    let reloaded = UserPreferences::load_from_path(&prefs_path);
    assert!(!reloaded.confirm_close_multiple_tabs);
    assert_eq!(reloaded.startup, StartupPreference::NewTab);
    assert_eq!(reloaded.appearance, AppearanceMode::Light);
    assert_eq!(reloaded.search_provider, SearchProvider::DuckDuckGo);
    assert_eq!(reloaded.download_behavior, DownloadBehavior::AutoSave);
    assert_eq!(reloaded.tab_sleep_minutes, 30);
    assert_eq!(
        reloaded.sleep_exclusions,
        vec!["mail.google.com".to_string(), "localhost".to_string()]
    );
    assert_eq!(reloaded.default_font_family, "DM Sans");
    assert_eq!(reloaded.default_font_size, 18);
    assert_eq!(reloaded.minimum_font_size, 12);
    assert!(reloaded.caret_browsing);
    assert!(reloaded.spellcheck_enabled);
    assert_eq!(reloaded.translate_language, "tl");
    assert_eq!(reloaded.effective_shortcut("new-tab"), "Alt+T");
    assert_eq!(reloaded.effective_shortcut("open-settings"), "Ctrl+Shift+,");
    assert_eq!(reloaded.effective_shortcut("reload"), "Ctrl+R");
    assert!(!reloaded.is_shortcut_custom("reload"));
    assert!(reloaded.is_shortcut_custom("new-tab"));

    // 2. All 4 search providers resolve queries cleanly
    for (provider, expected_prefix) in [
        (SearchProvider::Google, "https://www.google.com/search?q="),
        (SearchProvider::Brave, "https://search.brave.com/search?q="),
        (SearchProvider::DuckDuckGo, "https://duckduckgo.com/?q="),
        (SearchProvider::Bing, "https://www.bing.com/search?q="),
    ] {
        let resolved = parse_address_bar_input("nimble browser test", provider).unwrap();
        assert!(
            resolved.url().as_str().starts_with(expected_prefix),
            "provider {:?} resolved to {}",
            provider,
            resolved.url()
        );
    }

    // 3. Downloads unique path collision handling in custom directory
    let p1 = unique_download_path(&custom_dl_dir, "report.pdf");
    fs::write(&p1, b"pdf1").unwrap();
    let p2 = unique_download_path(&custom_dl_dir, "report.pdf");
    assert_eq!(p2, custom_dl_dir.join("report (2).pdf"));

    // 4. Privacy & Site permissions roundtrip + range clear
    let perms_path = dir.join("site-permissions.json");
    let mut perms = SitePermissionsStore::default();
    perms.set_permission(
        "https://meet.example.com",
        SitePermissionKind::Camera,
        PermissionState::Allow,
        1_700_000_000_000,
    );
    perms.set_permission(
        "https://meet.example.com",
        SitePermissionKind::Microphone,
        PermissionState::Block,
        1_700_000_000_000,
    );
    perms.save_to_path(&perms_path).unwrap();
    let mut perms_reloaded = SitePermissionsStore::load_from_path(&perms_path);
    assert_eq!(
        perms_reloaded
            .for_origin(Some("https://meet.example.com"))
            .camera,
        PermissionState::Allow
    );
    assert_eq!(
        perms_reloaded
            .for_origin(Some("https://meet.example.com"))
            .microphone,
        PermissionState::Block
    );
    perms_reloaded.clear_since(None);
    assert!(perms_reloaded.entries().is_empty());

    // 5. Reset preferences to defaults
    let defaults = UserPreferences::default();
    assert_eq!(defaults.startup, StartupPreference::RestoreSession);
    assert_eq!(defaults.appearance, AppearanceMode::Dark);
    assert_eq!(defaults.search_provider, SearchProvider::Google);
    assert_eq!(defaults.tab_sleep_minutes, 120);
    assert_eq!(defaults.default_font_size, 16);
    assert_eq!(defaults.minimum_font_size, 0);
    assert!(!defaults.caret_browsing);

    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn e2e_spellcheck_and_live_translation_and_default_browser_status() {
    // 1. Spellcheck status always available via Nimble's built-in engine
    let status = system_integration::detect_spellcheck_status();
    assert!(status.available, "spellcheck should be available");
    assert!(status.available_languages.iter().any(|l| l == "en_US"));

    // 2. Real spellcheck detection & correction suggestions
    for (wrong, expected) in [
        ("mispelled", "misspelled"),
        ("recieve", "receive"),
        ("teh", "the"),
        ("definately", "definitely"),
        ("seperate", "separate"),
        ("Browsr", "Browser"),
    ] {
        assert!(
            spellcheck::is_misspelled(wrong),
            "`{wrong}` should be flagged"
        );
        let suggestions = spellcheck::suggest(wrong, 3);
        assert!(
            suggestions.iter().any(|s| s == expected),
            "expected `{expected}` in suggestions for `{wrong}`, got {suggestions:?}"
        );
    }
    assert!(!spellcheck::is_misspelled("misspelled"));
    assert!(!spellcheck::is_misspelled("definitely"));

    // 3. Default browser status completes cleanly
    let db_status = system_integration::get_default_browser_status();
    let _ = db_status.is_default;

    // 4. Live Google Translate HTTP request verification
    let req_url = Url::parse_with_params(
        "https://translate.googleapis.com/translate_a/single",
        &[
            ("client", "gtx"),
            ("sl", "auto"),
            ("tl", "en"),
            ("dt", "t"),
            ("q", "Kumusta ka"),
        ],
    )
    .unwrap();
    let bytes = platform::http_get_bytes(req_url.as_str(), 262_144, 10)
        .expect("live translation request should reach translate.googleapis.com");
    let json: serde_json::Value = serde_json::from_slice(&bytes).expect("valid JSON");
    let translated = json
        .get(0)
        .and_then(|v| v.as_array())
        .and_then(|arr| arr.first())
        .and_then(|seg| seg.get(0))
        .and_then(|s| s.as_str())
        .unwrap_or("");
    assert!(
        translated.to_ascii_lowercase().contains("how are you"),
        "expected 'How are you' translation for 'Kumusta ka', got `{translated}`"
    );
}

#[test]
fn e2e_webkit_custom_filter_rules_and_accessibility_fonts_live() {
    if !init_gtk_for_test() {
        return;
    }

    let dir = temp_dir("webkit-e2e");
    let filters_dir = dir.join("content-filters");
    let lists_dir = dir.join("shields-lists");
    let enabled_lists = nimble_lib::filter_lists::default_enabled_list_ids();
    fs::create_dir_all(&filters_dir).unwrap();
    fs::create_dir_all(&lists_dir).unwrap();

    // 1. Custom filter rules (including cosmetic CSS hiding `##.e2e-sponsored`) compiled by real WebKitGTK
    let custom_rules = "! E2E custom filter test\n||ads-e2e.invalid^\n##.e2e-sponsored\n@@||allowed-e2e.invalid^\n";
    let compiled_count = shields::linux::update_rules_in_engine(
        &filters_dir,
        &lists_dir,
        &enabled_lists,
        custom_rules,
    )
    .expect("custom rules must compile into WebKit ContentFilterStore");
    assert_eq!(compiled_count, 3);

    let manager = UserContentManager::new();
    let cfg = SiteShieldsConfig {
        enabled: true,
        level: BlockingLevel::Standard,
        https_upgrade: false,
        block_scripts: false,
        block_third_party_cookies: false,
    };
    shields::linux::apply_site_config_to_manager(
        &filters_dir,
        &lists_dir,
        &enabled_lists,
        custom_rules,
        &manager,
        &cfg,
        "https://example.org/",
    );

    let ctx = WebContext::new_ephemeral();
    let wv = WebView::builder()
        .web_context(&ctx)
        .user_content_manager(&manager)
        .build();

    // 2. Accessibility & Fonts settings applied directly to real WebKitGTK WebView
    let settings = WebViewExt::settings(&wv).expect("webview settings");
    settings.set_default_font_family("DM Sans");
    settings.set_sans_serif_font_family("DM Sans");
    settings.set_default_font_size(20);
    settings.set_minimum_font_size(14);
    settings.set_enable_caret_browsing(true);

    assert_eq!(settings.default_font_family().as_deref(), Some("DM Sans"));
    assert_eq!(
        settings.sans_serif_font_family().as_deref(),
        Some("DM Sans")
    );
    assert_eq!(settings.default_font_size(), 20);
    assert_eq!(settings.minimum_font_size(), 14);
    assert!(settings.enables_caret_browsing());

    // 3. Load HTML into live WebKitGTK WebView and verify custom cosmetic rule hides `.e2e-sponsored`
    //    AND minimum font size (14px) clamps tiny 8px text!
    let loaded = Rc::new(Cell::new(false));
    let loaded_cb = Rc::clone(&loaded);
    wv.connect_load_changed(move |_, ev| {
        if ev == LoadEvent::Finished {
            loaded_cb.set(true);
        }
    });
    wv.load_html(
        r#"<!doctype html><html><body>
            <div class="e2e-sponsored" id="ad">Sponsored Ad</div>
            <div id="content">Real Content</div>
            <p id="tiny" style="font-size: 8px;">Tiny text</p>
        </body></html>"#,
        Some("https://example.com/"),
    );
    assert!(
        pump_until(Duration::from_secs(6), || loaded.get()),
        "WebKitGTK page load timed out"
    );

    let ad_display = eval_js_string(
        &wv,
        "getComputedStyle(document.getElementById('ad')).display",
    );
    let content_display = eval_js_string(
        &wv,
        "getComputedStyle(document.getElementById('content')).display",
    );
    let tiny_font = eval_js_string(
        &wv,
        "getComputedStyle(document.getElementById('tiny')).fontSize",
    );

    assert_eq!(
        ad_display.as_deref(),
        Some("none"),
        "custom filter `##.e2e-sponsored` must hide matching elements in live WebKitGTK"
    );
    assert_eq!(content_display.as_deref(), Some("block"));
    assert_eq!(
        tiny_font.as_deref(),
        Some("14px"),
        "minimum_font_size=14 must clamp 8px text to 14px in live WebKitGTK"
    );

    let _ = fs::remove_dir_all(&dir);
}
