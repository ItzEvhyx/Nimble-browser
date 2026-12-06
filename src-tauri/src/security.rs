use url::Url;

pub const MAIN_WINDOW_LABEL: &str = "main";
pub const SECONDARY_WINDOW_LABEL: &str = "secondary";
pub const TOPBAR_WEBVIEW_LABEL: &str = "shell-topbar";
pub const SECONDARY_TOPBAR_WEBVIEW_LABEL: &str = "shell-topbar-2";
pub const MAX_BROWSER_WINDOWS: usize = 2;

pub const TRUSTED_SHELL_WEBVIEWS: [&str; MAX_BROWSER_WINDOWS] =
    [TOPBAR_WEBVIEW_LABEL, SECONDARY_TOPBAR_WEBVIEW_LABEL];

pub fn window_label_for_shell(shell_label: &str) -> &'static str {
    if shell_label == SECONDARY_TOPBAR_WEBVIEW_LABEL {
        SECONDARY_WINDOW_LABEL
    } else {
        MAIN_WINDOW_LABEL
    }
}

pub fn topbar_label_for_window(window_label: &str) -> &'static str {
    if window_label == SECONDARY_WINDOW_LABEL {
        SECONDARY_TOPBAR_WEBVIEW_LABEL
    } else {
        TOPBAR_WEBVIEW_LABEL
    }
}

pub fn peer_window_label(window_label: &str) -> &'static str {
    if window_label == SECONDARY_WINDOW_LABEL {
        MAIN_WINDOW_LABEL
    } else {
        SECONDARY_WINDOW_LABEL
    }
}

pub fn ensure_trusted_shell(webview_label: &str) -> Result<(), String> {
    if TRUSTED_SHELL_WEBVIEWS.contains(&webview_label) {
        Ok(())
    } else {
        Err(format!(
            "unauthorized command caller webview `{webview_label}`"
        ))
    }
}

pub fn is_allowed_shell_navigation(url: &Url, allow_dev_server: bool) -> bool {
    match url.scheme() {
        "tauri" => url.host_str() == Some("localhost"),
        "http" | "https" => {
            if url.host_str() == Some("tauri.localhost") {
                return true;
            }
            if allow_dev_server
                && url.scheme() == "http"
                && matches!(url.host_str(), Some("localhost" | "127.0.0.1"))
                && url.port() == Some(1420)
            {
                return true;
            }
            false
        }
        _ => false,
    }
}

pub fn is_allowed_content_navigation(url: &Url) -> bool {
    matches!(url.scheme(), "http" | "https")
}

pub fn is_allowed_popup_url(raw: &str) -> bool {
    let trimmed = raw.trim();
    if trimmed.is_empty() || trimmed.eq_ignore_ascii_case("about:blank") {
        return true;
    }
    Url::parse(trimmed)
        .map(|u| is_allowed_content_navigation(&u))
        .unwrap_or(false)
}

#[derive(Debug, Clone, Copy, Default)]
pub struct PopupWindowHints {
    pub width: i32,
    pub height: i32,
    pub parent_width: i32,
    pub parent_height: i32,
    pub toolbar_visible: bool,
    pub menubar_visible: bool,
    pub locationbar_visible: bool,
    pub is_link_click: bool,
}

pub fn should_open_as_popup_window(url: &str, hints: PopupWindowHints) -> bool {
    if hints.is_link_click {
        return false;
    }

    // Only treat window geometry as a popup when the site explicitly requested a compact dialog
    // strictly smaller than the opener window (WebKitGTK often copies the opener window's full
    // geometry onto normal `window.open(..., "_blank")` new tabs).
    let smaller_than_parent = (hints.parent_width <= 0 || hints.width < hints.parent_width - 60)
        && (hints.parent_height <= 0 || hints.height < hints.parent_height - 40);
    let has_compact_popup_geometry = hints.width > 100
        && hints.height > 100
        && hints.width <= 920
        && hints.height <= 820
        && smaller_than_parent;
    if has_compact_popup_geometry {
        return true;
    }

    let trimmed = url.trim();
    if trimmed.is_empty() || trimmed.eq_ignore_ascii_case("about:blank") {
        // Without explicit popup dimensions, `window.open("", "_blank")` opens a related new tab
        // (matching Chrome/Brave/Firefox — sites like Canva open designs this way).
        return false;
    }

    let Ok(parsed) = Url::parse(trimmed) else {
        return false;
    };
    let host = parsed.host_str().unwrap_or("").to_ascii_lowercase();
    let path = parsed.path().to_ascii_lowercase();
    let query = parsed.query().unwrap_or("").to_ascii_lowercase();

    let is_oauth_provider = matches!(
        host.as_str(),
        "accounts.google.com"
            | "appleid.apple.com"
            | "login.microsoftonline.com"
            | "login.live.com"
    ) || host.ends_with(".facebook.com")
        || host == "facebook.com"
        || host.ends_with(".auth0.com");

    if is_oauth_provider
        && (path.contains("oauth")
            || path.contains("login")
            || path.contains("signin")
            || path.contains("auth")
            || path.contains("dialog")
            || query.contains("redirect_uri")
            || query.contains("client_id"))
    {
        return true;
    }

    let chrome_hidden =
        !hints.toolbar_visible && !hints.menubar_visible && !hints.locationbar_visible;
    let looks_like_oauth = path.contains("/oauth")
        || path.contains("/authorize")
        || query.contains("response_type=code")
        || query.contains("response_type=token");

    looks_like_oauth || (chrome_hidden && path.contains("login"))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;
    use std::path::PathBuf;

    #[test]
    fn enforces_trusted_shell_labels() {
        assert!(ensure_trusted_shell(TOPBAR_WEBVIEW_LABEL).is_ok());
        assert!(ensure_trusted_shell(SECONDARY_TOPBAR_WEBVIEW_LABEL).is_ok());
        assert!(ensure_trusted_shell("shell-topbar-3").is_err());
        assert!(ensure_trusted_shell("content-0").is_err());
        assert!(ensure_trusted_shell("main").is_err());

        assert_eq!(
            window_label_for_shell(TOPBAR_WEBVIEW_LABEL),
            MAIN_WINDOW_LABEL
        );
        assert_eq!(
            window_label_for_shell(SECONDARY_TOPBAR_WEBVIEW_LABEL),
            SECONDARY_WINDOW_LABEL
        );
        assert_eq!(
            topbar_label_for_window(MAIN_WINDOW_LABEL),
            TOPBAR_WEBVIEW_LABEL
        );
        assert_eq!(
            topbar_label_for_window(SECONDARY_WINDOW_LABEL),
            SECONDARY_TOPBAR_WEBVIEW_LABEL
        );
        assert_eq!(peer_window_label(MAIN_WINDOW_LABEL), SECONDARY_WINDOW_LABEL);
        assert_eq!(peer_window_label(SECONDARY_WINDOW_LABEL), MAIN_WINDOW_LABEL);
        assert_eq!(MAX_BROWSER_WINDOWS, 2);
    }

    #[test]
    fn keeps_external_navigation_out_of_trusted_shell() {
        let tauri_url = Url::parse("tauri://localhost/index.html").unwrap();
        let tauri_http = Url::parse("http://tauri.localhost/index.html").unwrap();
        let dev_url = Url::parse("http://localhost:1420/index.html").unwrap();
        let external = Url::parse("https://example.com/").unwrap();
        let other_local = Url::parse("http://127.0.0.1:5173/").unwrap();
        let file_url = Url::parse("file:///etc/passwd").unwrap();

        assert!(is_allowed_shell_navigation(&tauri_url, false));
        assert!(is_allowed_shell_navigation(&tauri_http, false));
        assert!(is_allowed_shell_navigation(&dev_url, true));
        assert!(!is_allowed_shell_navigation(&dev_url, false));
        assert!(!is_allowed_shell_navigation(&external, true));
        assert!(!is_allowed_shell_navigation(&other_local, true));
        assert!(!is_allowed_shell_navigation(&file_url, true));
    }

    #[test]
    fn allows_only_http_and_https_in_content_webview() {
        assert!(is_allowed_content_navigation(
            &Url::parse("https://example.com/").unwrap()
        ));
        assert!(is_allowed_content_navigation(
            &Url::parse("http://127.0.0.1:41234/").unwrap()
        ));
        assert!(!is_allowed_content_navigation(
            &Url::parse("tauri://localhost/index.html").unwrap()
        ));
        assert!(!is_allowed_content_navigation(
            &Url::parse("file:///etc/hosts").unwrap()
        ));
    }

    #[test]
    fn allows_safe_oauth_popups_and_classifies_popup_vs_new_tab() {
        assert!(is_allowed_popup_url(""));
        assert!(is_allowed_popup_url("about:blank"));
        assert!(is_allowed_popup_url(
            "https://www.facebook.com/v19.0/dialog/oauth?client_id=123"
        ));
        assert!(!is_allowed_popup_url("file:///etc/passwd"));
        assert!(!is_allowed_popup_url("tauri://localhost/index.html"));

        let default_hints = PopupWindowHints {
            width: 0,
            height: 0,
            parent_width: 1280,
            parent_height: 800,
            toolbar_visible: true,
            menubar_visible: true,
            locationbar_visible: true,
            is_link_click: false,
        };

        // Explicit compact popup geometry opens as a popup window (e.g. async OAuth dialog).
        assert!(should_open_as_popup_window(
            "about:blank",
            PopupWindowHints {
                width: 560,
                height: 680,
                toolbar_visible: false,
                ..default_hints
            }
        ));
        // Full parent-sized inherited WebKit geometry opens as a normal new tab (e.g. Canva design).
        assert!(!should_open_as_popup_window(
            "https://www.canva.com/design/DAG123/edit",
            PopupWindowHints {
                width: 1280,
                height: 760,
                toolbar_visible: false,
                ..default_hints
            }
        ));
        // Blank script-driven `window.open("", "_blank")` without popup dimensions opens as a new tab.
        assert!(!should_open_as_popup_window("about:blank", default_hints));
        assert!(!should_open_as_popup_window("", default_hints));
        // Federated login URLs (Facebook / Google OAuth) open as a login popup window.
        assert!(should_open_as_popup_window(
            "https://www.facebook.com/v20.0/dialog/oauth?client_id=1&redirect_uri=https://canva.com",
            default_hints
        ));
        assert!(should_open_as_popup_window(
            "https://accounts.google.com/o/oauth2/v2/auth?client_id=abc",
            default_hints
        ));
        // Normal external target=_blank links always open as a new browser tab.
        assert!(!should_open_as_popup_window(
            "https://github.com/ItzEvhyx/Nimble-browser",
            default_hints
        ));
        assert!(!should_open_as_popup_window(
            "",
            PopupWindowHints {
                width: 560,
                height: 680,
                is_link_click: true,
                ..default_hints
            }
        ));
    }

    #[test]
    fn capabilities_scope_app_commands_exclusively_to_shell_webviews() {
        let manifest_dir = PathBuf::from(env!("CARGO_MANIFEST_DIR"));
        let config_raw = fs::read_to_string(manifest_dir.join("tauri.conf.json"))
            .expect("tauri.conf.json must exist");
        let config: serde_json::Value =
            serde_json::from_str(&config_raw).expect("tauri.conf.json must be valid JSON");

        assert_eq!(config["productName"], "Nimble");
        assert_eq!(config["identifier"], "io.github.itzevhyx.nimble");
        assert_eq!(config["app"]["withGlobalTauri"], false);

        let capabilities_dir = manifest_dir.join("capabilities");
        let entries: Vec<_> = fs::read_dir(&capabilities_dir)
            .expect("capabilities directory must exist")
            .filter_map(|entry| entry.ok())
            .filter(|entry| entry.path().extension().and_then(|s| s.to_str()) == Some("json"))
            .collect();
        assert!(
            !entries.is_empty(),
            "at least one capability JSON file must exist"
        );

        let mut granted_permissions = Vec::new();
        for entry in entries {
            let raw = fs::read_to_string(entry.path()).expect("readable capability file");
            let cap: serde_json::Value = serde_json::from_str(&raw).expect("valid capability JSON");

            let windows = cap.get("windows").and_then(|v| v.as_array());
            assert!(
                windows.is_none_or(|list| list.is_empty()),
                "capability `{}` must not use `windows` because that grants access to content child webviews",
                entry.path().display()
            );

            let webviews: Vec<&str> = cap["webviews"]
                .as_array()
                .expect("capability must specify `webviews`")
                .iter()
                .filter_map(|v| v.as_str())
                .collect();
            assert_eq!(
                webviews,
                TRUSTED_SHELL_WEBVIEWS.to_vec(),
                "capabilities must target only the trusted shell webview"
            );
            assert_eq!(cap["local"], true);

            for perm in cap["permissions"]
                .as_array()
                .expect("capability must list permissions")
            {
                let perm_str = perm.as_str().unwrap_or("");
                assert!(
                    !perm_str.contains('*'),
                    "avoid wildcard permission `{perm_str}`"
                );
                granted_permissions.push(perm_str.to_string());
            }
        }

        for expected in [
            "allow-get-shell-state",
            "allow-get-wallpaper",
            "allow-toggle-overlay",
            "allow-toggle-sidebar",
            "allow-set-sidebar-open",
            "allow-sidebar-transition-finished",
            "allow-popup-transition-finished",
            "allow-tools-transition-finished",
            "allow-tab-action",
            "allow-set-chrome-input-region",
            "allow-window-action",
            "allow-dismiss-active-overlay",
            "allow-dismiss-popup-outside",
            "allow-dismiss-tools-outside",
            "allow-navigate-address",
            "allow-navigate-back",
            "allow-navigate-forward",
            "allow-reload-or-stop",
            "allow-focus-content",
            "allow-cancel-download",
            "allow-clear-finished-downloads",
            "allow-remove-download",
            "allow-open-download",
            "allow-open-download-externally",
            "allow-show-download-in-folder",
            "allow-open-downloads-tab",
            "allow-open-history-tab",
            "allow-open-settings-tab",
            "allow-open-history-entry",
            "allow-remove-history-entry",
            "allow-clear-history",
            "allow-set-page-zoom",
            "allow-update-preferences",
            "allow-inspect-active-page",
            "allow-find-in-page",
            "allow-pin-local-project",
            "allow-remove-pinned-project",
            "allow-open-pinned-project",
            "allow-render-pdf-page",
        ] {
            assert!(
                granted_permissions.iter().any(|p| p == expected),
                "missing expected shell command permission `{expected}`"
            );
        }
    }
}
