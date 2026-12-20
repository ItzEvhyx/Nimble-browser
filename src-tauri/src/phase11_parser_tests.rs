//! Phase 11 deterministic functional and boundary regression tests.
//!
//! Covers documented behavior of URL handling, custom HTML/CSS/filename sanitization,
//! and hostile-renderer IPC validation using harmless synthetic fixtures and explicit
//! boundary assertions. These deterministic contract tests are distinct from continuous
//! coverage-guided fuzzing (`cargo-fuzz` / `libFuzzer` / `AFL++`), which remains tracked
//! as an open Phase 11 gate.

use std::net::{IpAddr, Ipv4Addr, Ipv6Addr};

use url::Url;

use crate::downloads::{classify_download_danger, sanitize_download_filename};
use crate::extensions::bettermarks::{
    BetterMarksBookmark, BetterMarksCategory, BetterMarksCustomFont, BetterMarksState,
    BetterMarksStore,
};
use crate::ipc_validation::{
    MAX_ADDRESS_INPUT_BYTES, MAX_AUTH_IDENTITY_CHARS, MAX_AUTH_IPC_BYTES, MAX_AUTH_PASSWORD_CHARS,
    MAX_AUTH_SITE_NAME_CHARS, MAX_SHIELDS_DOMAIN_LEN, MAX_SHIELDS_IPC_BYTES, MAX_SPELL_IPC_BYTES,
    MAX_SPELL_SELECTION_CHARS, MAX_SPELL_WORD_CHARS, MAX_SPELL_WORDS_PER_BATCH, MAX_ZOOM_IPC_BYTES,
    ValidatedShieldsMsg, ValidatedSpellMsg, parse_hostile_auth_ipc, parse_hostile_shields_ipc,
    parse_hostile_spell_ipc, parse_hostile_zoom_ipc, validate_ipc_text_bound,
};
use crate::navigation::{
    AddressParseError, ResolvedInput, SearchProvider, is_loopback_url,
    is_public_cleartext_http_url, parse_address_bar_input, render_http_fallback_warning_html,
    render_load_error_html, render_tls_error_html, upgrade_public_http_to_https,
};
use crate::security::{
    is_allowed_content_subresource_url, is_allowed_external_app_uri, is_allowed_popup_url,
    is_allowed_top_level_web_navigation, is_internal_browser_url, is_public_ip,
    sanitize_url_for_persistence, validate_public_https_remote_url,
};

#[test]
fn phase11_url_address_parser_preserves_valid_inputs_and_enforces_scheme_boundaries() {
    // Ordinary bare public domains upgrade cleanly to HTTPS.
    let domain = parse_address_bar_input("example.org/docs?page=2#top", SearchProvider::Google)
        .expect("bare public domain");
    assert_eq!(
        domain,
        ResolvedInput::Url(Url::parse("https://example.org/docs?page=2#top").unwrap())
    );

    // Loopback hosts and explicit ports stay HTTP without triggering search fallback.
    for (raw, expected) in [
        ("localhost:5173/app", "http://localhost:5173/app"),
        ("127.0.0.1:8080/health", "http://127.0.0.1:8080/health"),
        ("[::1]:3000/status", "http://[::1]:3000/status"),
        ("::1/metrics", "http://[::1]/metrics"),
    ] {
        let parsed = parse_address_bar_input(raw, SearchProvider::Brave)
            .unwrap_or_else(|e| panic!("expected loopback URL for {raw}: {e}"));
        assert_eq!(parsed, ResolvedInput::Url(Url::parse(expected).unwrap()));
        assert!(is_loopback_url(parsed.url()));
        assert!(!is_public_cleartext_http_url(parsed.url()));
    }

    // Ordinary search queries (including spaces and harmless colons) resolve to Search.
    let search = parse_address_bar_input("rust: trait bounds guide", SearchProvider::DuckDuckGo)
        .expect("ordinary search query");
    match search {
        ResolvedInput::Search { query, url } => {
            assert_eq!(query, "rust: trait bounds guide");
            assert_eq!(url.host_str(), Some("duckduckgo.com"));
        }
        other => panic!("expected Search, got {other:?}"),
    }

    // Empty / whitespace-only input returns Empty.
    assert_eq!(
        parse_address_bar_input("   \t\n  ", SearchProvider::Google),
        Err(AddressParseError::Empty)
    );

    // Disallowed non-web / internal schemes are rejected deterministically.
    for (raw, expected_scheme) in [
        ("data:text/plain,hello", "data"),
        (
            "filesystem:https://example.org/temporary/a.txt",
            "filesystem",
        ),
        ("nimble://settings", "nimble"),
        ("tauri://localhost/index.html", "tauri"),
        ("ipc://localhost/cmd", "ipc"),
        ("asset://localhost/icon.png", "asset"),
        ("about:settings", "about"),
        ("ftp://files.example.org/readme.txt", "ftp"),
    ] {
        assert_eq!(
            parse_address_bar_input(raw, SearchProvider::Google),
            Err(AddressParseError::UnsupportedScheme(
                expected_scheme.to_string()
            )),
            "expected UnsupportedScheme for {raw}"
        );
    }

    // Port boundary: 65535 accepted on bare domain; 65536 falls back to search rather than invalid port.
    let max_port = parse_address_bar_input("example.org:65535/ok", SearchProvider::Google)
        .expect("port 65535");
    assert_eq!(
        max_port,
        ResolvedInput::Url(Url::parse("https://example.org:65535/ok").unwrap())
    );
    let over_port = parse_address_bar_input("example.org:65536/over", SearchProvider::Google)
        .expect("fallback");
    assert!(matches!(over_port, ResolvedInput::Search { .. }));

    // Public cleartext HTTP detection & HTTPS upgrade helper.
    let public_http = Url::parse("http://example.org/news?page=1#lead").unwrap();
    assert!(is_public_cleartext_http_url(&public_http));
    let upgraded = upgrade_public_http_to_https(&public_http).expect("upgrade public HTTP");
    assert_eq!(upgraded.as_str(), "https://example.org/news?page=1#lead");
    assert!(upgrade_public_http_to_https(&Url::parse("http://127.0.0.1:8080/").unwrap()).is_none());
}

#[test]
fn phase11_url_security_ip_boundaries_and_navigation_policies() {
    // Public vs non-public IP boundary pairs (IPv4 & IPv6).
    let public_ips: [IpAddr; 6] = [
        IpAddr::V4(Ipv4Addr::new(93, 184, 216, 34)),
        IpAddr::V4(Ipv4Addr::new(100, 63, 255, 255)), // just below CGNAT 100.64.0.0/10
        IpAddr::V4(Ipv4Addr::new(100, 128, 0, 0)),    // just above CGNAT 100.64.0.0/10
        IpAddr::V4(Ipv4Addr::new(198, 17, 255, 255)), // just below 198.18.0.0/15
        IpAddr::V4(Ipv4Addr::new(198, 20, 0, 0)),     // just above 198.18.0.0/15
        IpAddr::V6(
            "2606:2800:220:1:248:1893:25c8:1946"
                .parse::<Ipv6Addr>()
                .unwrap(),
        ),
    ];
    for ip in public_ips {
        assert!(is_public_ip(ip), "expected public IP: {ip}");
    }

    let non_public_ips: [IpAddr; 11] = [
        IpAddr::V4(Ipv4Addr::new(127, 0, 0, 1)),
        IpAddr::V4(Ipv4Addr::new(10, 0, 0, 1)),
        IpAddr::V4(Ipv4Addr::new(172, 16, 0, 1)),
        IpAddr::V4(Ipv4Addr::new(192, 168, 1, 1)),
        IpAddr::V4(Ipv4Addr::new(169, 254, 169, 254)),
        IpAddr::V4(Ipv4Addr::new(100, 64, 0, 1)),
        IpAddr::V4(Ipv4Addr::new(100, 127, 255, 255)),
        IpAddr::V4(Ipv4Addr::new(198, 18, 0, 1)),
        IpAddr::V6(Ipv6Addr::LOCALHOST),
        IpAddr::V6("fc00::1".parse::<Ipv6Addr>().unwrap()),
        IpAddr::V6("::ffff:127.0.0.1".parse::<Ipv6Addr>().unwrap()),
    ];
    for ip in non_public_ips {
        assert!(!is_public_ip(ip), "expected non-public IP rejection: {ip}");
    }

    // Remote HTTPS asset URL boundary checks.
    assert!(validate_public_https_remote_url("https://images.example.org/bg.webp").is_ok());
    assert!(validate_public_https_remote_url("https://images.example.org:443/bg.webp").is_ok());
    for invalid in [
        "http://images.example.org/bg.webp",
        "https://images.example.org:8443/bg.webp",
        "https://user:pass@images.example.org/bg.webp",
        "https://localhost/bg.webp",
        "https://printer.local/bg.webp",
        "https://service.internal/bg.webp",
        "https://127.0.0.1/bg.webp",
        "https://169.254.169.254/latest/meta-data",
    ] {
        assert!(
            validate_public_https_remote_url(invalid).is_err(),
            "expected remote URL rejection: {invalid}"
        );
    }

    // Navigation policy consistency across top-level, subframe, popup, external URI, and internal URLs.
    assert!(is_allowed_top_level_web_navigation(
        "https://example.org/page"
    ));
    assert!(is_allowed_popup_url("https://example.org/oauth"));
    assert!(is_allowed_content_subresource_url(
        "https://cdn.example.org/frame"
    ));
    assert!(is_allowed_content_subresource_url("about:blank"));
    for blocked in [
        "data:text/plain,sample",
        "data:image/svg+xml;base64,PHN2Zz48L3N2Zz4=",
        "filesystem:https://example.org/temp/item",
        "nimble://settings",
        "tauri://localhost/index.html",
        "http://tauri.localhost/index.html",
        "https://ipc.localhost/call",
    ] {
        assert!(!is_allowed_top_level_web_navigation(blocked));
        assert!(!is_allowed_popup_url(blocked));
    }

    assert!(is_internal_browser_url(
        "http://127.0.0.1:41234/new-tab",
        Some("http://127.0.0.1:41234/")
    ));
    assert!(!is_internal_browser_url(
        "http://127.0.0.1:5173/dev-app",
        Some("http://127.0.0.1:41234/")
    ));

    // External app URI policy preserves ordinary mailto/tel while blocking risky OS schemes.
    assert!(is_allowed_external_app_uri(
        &Url::parse("mailto:hello@example.org").unwrap()
    ));
    assert!(is_allowed_external_app_uri(
        &Url::parse("tel:+15550100").unwrap()
    ));
    for blocked_ext in [
        "file:///etc/hosts",
        "ssh://host.example.org",
        "rdp://host.example.org",
        "ms-appinstaller://example.org/app",
    ] {
        assert!(
            !is_allowed_external_app_uri(&Url::parse(blocked_ext).unwrap()),
            "expected external URI block: {blocked_ext}"
        );
    }

    // URL persistence sanitization strips credentials while preserving ordinary query parameters.
    let ordinary = Url::parse("https://example.org/search?q=nimble+docs&page=3#section-2").unwrap();
    assert_eq!(sanitize_url_for_persistence(&ordinary), ordinary);
    let with_cred =
        Url::parse("https://alice:sample-pass@example.org/docs?page=1&token=synthetic123").unwrap();
    let cleaned = sanitize_url_for_persistence(&with_cred);
    assert!(cleaned.username().is_empty());
    assert!(cleaned.password().is_none());
    assert!(cleaned.as_str().contains("page=1"));
    assert!(!cleaned.as_str().contains("synthetic123"));
}

#[test]
fn phase11_custom_html_css_and_filename_sanitization_contracts() {
    // 1. Interstitial HTML generators escape markup characters cleanly, emit strict CSP,
    //    and include zero inline `onclick=` attributes or TLS bypass controls.
    let synthetic_uri = "https://example.org/path?a=1&b=<tag>&c=\"quoted\"";
    let synthetic_detail = "Synthetic error <detail> & \"notes\"";

    let tls_html = render_tls_error_html(synthetic_uri, &[synthetic_detail.to_string()]);
    assert!(tls_html.contains("http-equiv=\"Content-Security-Policy\""));
    assert!(tls_html.contains("default-src 'none'"));
    assert!(tls_html.contains("script-src 'sha256-"));
    assert!(!tls_html.contains("onclick="));
    assert!(!tls_html.contains("<tag>"));
    assert!(!tls_html.contains("<detail>"));
    assert!(tls_html.contains("&lt;tag&gt;"));
    assert!(tls_html.contains("&lt;detail&gt;"));
    assert!(!tls_html.to_ascii_lowercase().contains("proceed anyway"));

    let http_warn_html = render_http_fallback_warning_html(
        "http://example.org/page?k=<v>",
        Some("HTTPS unavailable <check>"),
    );
    assert!(http_warn_html.contains("http-equiv=\"Content-Security-Policy\""));
    assert!(http_warn_html.contains("script-src 'sha256-"));
    assert!(!http_warn_html.contains("onclick="));
    assert!(!http_warn_html.contains("<v>"));
    assert!(http_warn_html.contains("&lt;v&gt;"));

    let load_err_html = render_load_error_html(synthetic_uri, "connection refused <check>");
    assert!(load_err_html.contains("http-equiv=\"Content-Security-Policy\""));
    assert!(!load_err_html.contains("onclick="));
    assert!(!load_err_html.contains("<check>"));

    // 2. BetterMarks state sanitization preserves ordinary valid settings/fonts/backgrounds
    //    and rejects invalid CSS, SVG data URLs, non-Google fonts, and oversized collections.
    let temp_dir = std::env::temp_dir().join(format!("nimble-phase11-bm-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&temp_dir);
    std::fs::create_dir_all(&temp_dir).expect("create temp dir");
    let mut store = BetterMarksStore::load_from_dir(temp_dir.clone());

    let mut state = BetterMarksState::default();
    state.settings.bg = "linear-gradient(135deg, #0f172a, #1e293b)".to_string();
    state.settings.favourites_bg = Some("data:image/svg+xml;base64,PHN2Zz48L3N2Zz4=".to_string());
    state.settings.modal_bg =
        Some("#111827; background: url(https://example.org/a.png)".to_string());
    state.settings.custom_fonts = vec![
        // Ordinary valid Google Fonts entry -> preserved.
        BetterMarksCustomFont {
            label: "DM Sans".to_string(),
            family: "  DM   Sans  ".to_string(),
            url: "https://fonts.googleapis.com/css2?family=DM+Sans:wght@400;700&display=swap"
                .to_string(),
        },
        // 65-char family name -> rejected.
        BetterMarksCustomFont {
            label: "TooLong".to_string(),
            family: "A".repeat(65),
            url: "https://fonts.googleapis.com/css2?family=Inter".to_string(),
        },
        // Non-Google origin -> rejected.
        BetterMarksCustomFont {
            label: "External".to_string(),
            family: "Inter".to_string(),
            url: "https://cdn.example.org/css2?family=Inter".to_string(),
        },
        // CSS delimiter in family -> rejected.
        BetterMarksCustomFont {
            label: "Delimiter".to_string(),
            family: "Inter;Bad".to_string(),
            url: "https://fonts.googleapis.com/css2?family=Inter".to_string(),
        },
    ];
    // Exceed MAX_CATEGORIES (100) to verify deterministic truncation.
    state.categories = (0..105)
        .map(|i| BetterMarksCategory {
            id: format!("cat-{i}"),
            name: format!("Category {i}"),
            bg: Some("#2563eb".to_string()),
            bg_asset_id: None,
            bg_public_id: None,
            bookmarks: vec![BetterMarksBookmark {
                id: format!("bm-{i}"),
                name: format!("Docs {i}"),
                url: format!("https://docs.example.org/item/{i}?page=1"),
                pinned: false,
            }],
        })
        .collect();

    store
        .save_state(state)
        .expect("save sanitized BetterMarks state");
    let saved = store.load_hydrated();
    assert_eq!(
        saved.settings.bg,
        "linear-gradient(135deg, #0f172a, #1e293b)"
    );
    assert_eq!(saved.settings.favourites_bg.as_deref(), Some("nimble-auto"));
    assert_eq!(saved.settings.modal_bg.as_deref(), Some("nimble-auto"));
    assert_eq!(saved.settings.custom_fonts.len(), 1);
    assert_eq!(saved.settings.custom_fonts[0].family, "DM Sans");
    assert_eq!(saved.categories.len(), 100);
    assert_eq!(
        saved.categories[0].bookmarks[0].url,
        "https://docs.example.org/item/0?page=1"
    );
    let _ = std::fs::remove_dir_all(&temp_dir);

    // 3. Download filename sanitization & danger classification preserve ordinary filenames
    //    while neutralizing path traversal / Bidi overrides and flagging executables.
    assert_eq!(
        sanitize_download_filename("quarterly-report-2026.pdf"),
        "quarterly-report-2026.pdf"
    );
    let sanitized_bidi = sanitize_download_filename("../notes\u{202e}fdp.exe");
    assert!(!sanitized_bidi.contains('\u{202e}'));
    assert!(!sanitized_bidi.contains(".."));
    assert!(!sanitized_bidi.contains('/'));

    assert!(classify_download_danger("report.pdf").is_none());
    assert!(classify_download_danger("installer.exe").is_some());
    assert!(classify_download_danger("helper.sh").is_some());
}

#[test]
fn phase11_ipc_validation_exact_boundaries_and_valid_preservation() {
    // 1. nimbleSpell: exact MAX_SPELL_IPC_BYTES accepted; +1 rejected.
    let prefix = r#"{"kind":"context","word":"hello","editable":true,"selection":""#;
    let suffix = r#""}"#;
    let fill_len = MAX_SPELL_IPC_BYTES - prefix.len() - suffix.len();
    let exact_spell = format!("{prefix}{}{suffix}", "a".repeat(fill_len));
    assert_eq!(exact_spell.len(), MAX_SPELL_IPC_BYTES);
    let parsed_exact =
        parse_hostile_spell_ipc(&exact_spell).expect("exact max spell bytes accepted");
    match parsed_exact {
        ValidatedSpellMsg::Context {
            word,
            editable,
            selection,
        } => {
            assert_eq!(word, "hello");
            assert!(editable);
            assert_eq!(selection.chars().count(), MAX_SPELL_SELECTION_CHARS);
        }
        other => panic!("expected Context, got {other:?}"),
    }
    let over_spell = format!("{prefix}{}{suffix}", "a".repeat(fill_len + 1));
    assert_eq!(over_spell.len(), MAX_SPELL_IPC_BYTES + 1);
    assert!(parse_hostile_spell_ipc(&over_spell).is_none());

    // Exact word batch and word length boundaries.
    let batch_words: Vec<String> = (0..(MAX_SPELL_WORDS_PER_BATCH + 10))
        .map(|i| format!("w{i}_{}", "x".repeat(MAX_SPELL_WORD_CHARS + 5)))
        .collect();
    let batch_json = serde_json::json!({
        "kind": "check",
        "seq": 42,
        "words": batch_words,
    })
    .to_string();
    // Use smaller per-word count that fits within MAX_SPELL_IPC_BYTES to verify exact batch cap.
    assert!(batch_json.len() > MAX_SPELL_IPC_BYTES);
    assert!(parse_hostile_spell_ipc(&batch_json).is_none());

    let compact_words: Vec<String> = (0..(MAX_SPELL_WORDS_PER_BATCH + 25))
        .map(|i| format!("w{i}"))
        .collect();
    let compact_json = serde_json::json!({
        "kind": "check",
        "seq": 99,
        "words": compact_words,
    })
    .to_string();
    assert!(compact_json.len() <= MAX_SPELL_IPC_BYTES);
    let ValidatedSpellMsg::Check { seq, words } =
        parse_hostile_spell_ipc(&compact_json).expect("compact batch accepted")
    else {
        panic!("expected Check");
    };
    assert_eq!(seq, 99);
    assert_eq!(words.len(), MAX_SPELL_WORDS_PER_BATCH);

    // 2. nimbleZoom: exact allowed literals & MAX_ZOOM_IPC_BYTES boundary.
    assert_eq!(parse_hostile_zoom_ipc("in", true), Some("in"));
    assert_eq!(parse_hostile_zoom_ipc("  out  ", true), Some("out"));
    assert_eq!(parse_hostile_zoom_ipc("reset", true), Some("reset"));
    assert_eq!(parse_hostile_zoom_ipc("in", false), None);
    assert_eq!(
        parse_hostile_zoom_ipc(&format!("{}in", " ".repeat(MAX_ZOOM_IPC_BYTES)), true),
        None
    );

    // 3. nimbleAuth: exact password, identity, site_name, and payload byte boundaries.
    let exact_pw = "p".repeat(MAX_AUTH_PASSWORD_CHARS);
    let auth_ok = serde_json::json!({
        "username": "u".repeat(MAX_AUTH_IDENTITY_CHARS + 20),
        "email": "user@example.org",
        "password": exact_pw,
        "url": "https://app.example.org/login",
        "siteName": "S".repeat(MAX_AUTH_SITE_NAME_CHARS + 10),
    })
    .to_string();
    assert!(auth_ok.len() <= MAX_AUTH_IPC_BYTES);
    let captured = parse_hostile_auth_ipc(&auth_ok, "https://app.example.org/account", true)
        .expect("exact max password with same origin accepted");
    assert_eq!(captured.origin, "https://app.example.org");
    assert_eq!(captured.url, "https://app.example.org/account");
    assert_eq!(captured.username.chars().count(), MAX_AUTH_IDENTITY_CHARS);
    assert_eq!(captured.email, "user@example.org");
    assert_eq!(captured.password.len(), MAX_AUTH_PASSWORD_CHARS);
    assert_eq!(
        captured.site_name.as_deref().map(str::len),
        Some(MAX_AUTH_SITE_NAME_CHARS)
    );

    let over_pw = serde_json::json!({
        "username": "alice",
        "password": "p".repeat(MAX_AUTH_PASSWORD_CHARS + 1),
        "url": "https://app.example.org/login",
    })
    .to_string();
    assert!(parse_hostile_auth_ipc(&over_pw, "https://app.example.org/login", true).is_none());

    // 4. nimbleShields: exact domain length (128) vs 129, valid http(s) URLs, and max payload bytes.
    let exact_dom = format!("{}.example.org", "a".repeat(MAX_SHIELDS_DOMAIN_LEN - 12));
    assert_eq!(exact_dom.len(), MAX_SHIELDS_DOMAIN_LEN);
    assert_eq!(
        parse_hostile_shields_ipc(&format!("domain:{exact_dom}")),
        Some(ValidatedShieldsMsg::Domain(exact_dom))
    );
    let over_dom = format!("{}.example.org", "a".repeat(MAX_SHIELDS_DOMAIN_LEN - 11));
    assert_eq!(over_dom.len(), MAX_SHIELDS_DOMAIN_LEN + 1);
    assert!(parse_hostile_shields_ipc(&format!("domain:{over_dom}")).is_none());

    assert_eq!(
        parse_hostile_shields_ipc("url:https://cdn.example.org/script.js"),
        Some(ValidatedShieldsMsg::Url(
            "https://cdn.example.org/script.js".to_string()
        ))
    );
    assert!(parse_hostile_shields_ipc(&"a".repeat(MAX_SHIELDS_IPC_BYTES + 1)).is_none());

    // 5. validate_ipc_text_bound: exact limit accepted, +1 and NUL rejected.
    let exact_addr = "a".repeat(MAX_ADDRESS_INPUT_BYTES);
    assert!(validate_ipc_text_bound(&exact_addr, MAX_ADDRESS_INPUT_BYTES, "address").is_ok());
    let over_addr = "a".repeat(MAX_ADDRESS_INPUT_BYTES + 1);
    assert!(validate_ipc_text_bound(&over_addr, MAX_ADDRESS_INPUT_BYTES, "address").is_err());
    assert!(
        validate_ipc_text_bound("https://example.org/\0", MAX_ADDRESS_INPUT_BYTES, "address")
            .is_err()
    );
}
