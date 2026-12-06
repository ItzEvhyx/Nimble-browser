use url::Url;

pub const MAIN_WINDOW_LABEL: &str = "main";
pub const TOPBAR_WEBVIEW_LABEL: &str = "shell-topbar";

pub const TRUSTED_SHELL_WEBVIEWS: [&str; 1] = [TOPBAR_WEBVIEW_LABEL];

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

pub fn should_open_as_popup_window(
    url: &str,
    has_explicit_geometry: bool,
    toolbar_visible: bool,
) -> bool {
    if has_explicit_geometry || !toolbar_visible {
        return true;
    }
    let trimmed = url.trim();
    if trimmed.is_empty() || trimmed.eq_ignore_ascii_case("about:blank") {
        return true;
    }
    let Ok(parsed) = Url::parse(trimmed) else {
        return true;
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

    path.contains("/oauth")
        || path.contains("/authorize")
        || query.contains("response_type=code")
        || query.contains("response_type=token")
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;
    use std::path::PathBuf;

    #[test]
    fn enforces_trusted_shell_labels() {
        assert!(ensure_trusted_shell(TOPBAR_WEBVIEW_LABEL).is_ok());
        assert!(ensure_trusted_shell("content-0").is_err());
        assert!(ensure_trusted_shell("main").is_err());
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

        // Explicit popup geometry or hidden toolbar always opens as a popup window.
        assert!(should_open_as_popup_window(
            "https://example.com/",
            true,
            true
        ));
        assert!(should_open_as_popup_window(
            "https://example.com/",
            false,
            false
        ));
        // Blank script-driven OAuth popup opens as a popup window.
        assert!(should_open_as_popup_window("about:blank", false, true));
        // Federated login URLs (Facebook / Google OAuth) open as a login popup window.
        assert!(should_open_as_popup_window(
            "https://www.facebook.com/v20.0/dialog/oauth?client_id=1&redirect_uri=https://canva.com",
            false,
            true
        ));
        assert!(should_open_as_popup_window(
            "https://accounts.google.com/o/oauth2/v2/auth?client_id=abc",
            false,
            true
        ));
        // Normal external target=_blank links open as a new browser tab.
        assert!(!should_open_as_popup_window(
            "https://github.com/ItzEvhyx/Nimble-browser",
            false,
            true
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
            "allow-render-pdf-page",
        ] {
            assert!(
                granted_permissions.iter().any(|p| p == expected),
                "missing expected shell command permission `{expected}`"
            );
        }
    }
}
