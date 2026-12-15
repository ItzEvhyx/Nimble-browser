use std::path::Path;

use url::Url;

pub const MAIN_WINDOW_LABEL: &str = "main";
pub const BROWSER_WINDOW_PREFIX: &str = "window-";
pub const TOPBAR_WEBVIEW_LABEL: &str = "shell-topbar";
pub const TOPBAR_WEBVIEW_PREFIX: &str = "shell-topbar-";

#[cfg(test)]
pub const TRUSTED_SHELL_CAPABILITY_PATTERNS: [&str; 2] = [TOPBAR_WEBVIEW_LABEL, "shell-topbar-*"];

fn parse_secondary_window_number(suffix: &str) -> Option<u64> {
    if suffix.is_empty() || suffix.starts_with('0') {
        return None;
    }
    let seq = suffix.parse::<u64>().ok()?;
    (seq >= 2).then_some(seq)
}

pub fn browser_window_label(window_seq: u64) -> String {
    if window_seq <= 1 {
        MAIN_WINDOW_LABEL.to_string()
    } else {
        format!("{BROWSER_WINDOW_PREFIX}{window_seq}")
    }
}

pub fn is_primary_browser_window(window_label: &str) -> bool {
    window_label == MAIN_WINDOW_LABEL
}

pub fn is_valid_browser_window_label(window_label: &str) -> bool {
    if window_label == MAIN_WINDOW_LABEL {
        return true;
    }
    window_label
        .strip_prefix(BROWSER_WINDOW_PREFIX)
        .and_then(parse_secondary_window_number)
        .is_some()
}

pub fn window_label_for_shell(shell_label: &str) -> Option<String> {
    if shell_label == TOPBAR_WEBVIEW_LABEL {
        return Some(MAIN_WINDOW_LABEL.to_string());
    }
    let seq = shell_label
        .strip_prefix(TOPBAR_WEBVIEW_PREFIX)
        .and_then(parse_secondary_window_number)?;
    Some(format!("{BROWSER_WINDOW_PREFIX}{seq}"))
}

pub fn topbar_label_for_window(window_label: &str) -> String {
    if window_label == MAIN_WINDOW_LABEL {
        return TOPBAR_WEBVIEW_LABEL.to_string();
    }
    if let Some(seq) = window_label
        .strip_prefix(BROWSER_WINDOW_PREFIX)
        .and_then(parse_secondary_window_number)
    {
        return format!("{TOPBAR_WEBVIEW_PREFIX}{seq}");
    }
    TOPBAR_WEBVIEW_LABEL.to_string()
}

pub fn ensure_trusted_shell(webview_label: &str) -> Result<String, String> {
    window_label_for_shell(webview_label)
        .ok_or_else(|| format!("unauthorized command caller webview `{webview_label}`"))
}

pub fn ensure_trusted_shell_owner(
    webview_label: &str,
    owning_window_label: &str,
) -> Result<String, String> {
    let expected_window = ensure_trusted_shell(webview_label)?;
    if expected_window != owning_window_label {
        return Err(format!(
            "trusted shell `{webview_label}` does not match owning window `{owning_window_label}`"
        ));
    }
    Ok(expected_window)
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

pub fn is_http_or_https_url(url: &Url) -> bool {
    matches!(url.scheme(), "http" | "https")
}

pub fn is_local_html_path(path: &Path) -> bool {
    path.extension()
        .and_then(|ext| ext.to_str())
        .is_some_and(|ext| {
            ext.eq_ignore_ascii_case("html")
                || ext.eq_ignore_ascii_case("htm")
                || ext.eq_ignore_ascii_case("xhtml")
                || ext.eq_ignore_ascii_case("xht")
                || ext.eq_ignore_ascii_case("mhtml")
                || ext.eq_ignore_ascii_case("mht")
        })
}

pub fn is_local_pdf_path(path: &Path) -> bool {
    path.extension()
        .and_then(|ext| ext.to_str())
        .is_some_and(|ext| ext.eq_ignore_ascii_case("pdf"))
}

pub fn is_local_plain_text_or_code_path(path: &Path) -> bool {
    path.extension()
        .and_then(|ext| ext.to_str())
        .is_some_and(|ext| {
            matches!(
                ext.to_ascii_lowercase().as_str(),
                "txt"
                    | "text"
                    | "md"
                    | "markdown"
                    | "json"
                    | "jsonl"
                    | "geojson"
                    | "csv"
                    | "tsv"
                    | "css"
                    | "js"
                    | "mjs"
                    | "cjs"
                    | "ts"
                    | "tsx"
                    | "jsx"
                    | "log"
                    | "yaml"
                    | "yml"
                    | "toml"
                    | "ini"
                    | "cfg"
                    | "conf"
                    | "rs"
                    | "py"
                    | "go"
                    | "java"
                    | "kt"
                    | "c"
                    | "h"
                    | "cpp"
                    | "hpp"
                    | "cc"
                    | "cs"
                    | "rb"
                    | "php"
                    | "sh"
                    | "bash"
                    | "zsh"
                    | "sql"
                    | "dart"
                    | "swift"
                    | "vue"
                    | "svelte"
            )
        })
}

pub fn is_browser_viewable_local_file_path(path: &Path) -> bool {
    if is_local_html_path(path) || is_local_plain_text_or_code_path(path) {
        return true;
    }
    path.extension()
        .and_then(|ext| ext.to_str())
        .is_some_and(|ext| {
            matches!(
                ext.to_ascii_lowercase().as_str(),
                "svg"
                    | "svgz"
                    | "xml"
                    | "xsl"
                    | "xslt"
                    | "png"
                    | "jpg"
                    | "jpeg"
                    | "jpe"
                    | "jfif"
                    | "gif"
                    | "webp"
                    | "avif"
                    | "bmp"
                    | "ico"
                    | "cur"
                    | "apng"
                    | "mp4"
                    | "m4v"
                    | "webm"
                    | "ogv"
                    | "mov"
                    | "mp3"
                    | "wav"
                    | "ogg"
                    | "oga"
                    | "flac"
                    | "m4a"
                    | "aac"
                    | "opus"
                    | "weba"
            )
        })
}

#[allow(dead_code)]
pub fn is_allowed_local_html_url(url: &Url) -> bool {
    url.scheme() == "file"
        && url
            .to_file_path()
            .ok()
            .is_some_and(|path| is_local_html_path(&path))
}

pub fn is_allowed_local_file_url(url: &Url) -> bool {
    url.scheme() == "file"
        && url.to_file_path().ok().is_some_and(|path| {
            is_browser_viewable_local_file_path(&path) || is_local_pdf_path(&path)
        })
}

pub fn is_allowed_content_navigation(url: &Url) -> bool {
    is_http_or_https_url(url) || is_allowed_local_file_url(url)
}

/// Returns `true` when `url` is a safe external desktop/application protocol URI
/// (such as `codex://connector/...`, `antigravity://...`, `vscode://...`, `cursor://...`,
/// `claude-cli://...`, `figma://...`, `notion://...`, `mailto:...`, `tel:...`) that should be
/// handed off to the OS protocol handler instead of failing inside the WebView.
pub fn is_allowed_external_app_uri(url: &Url) -> bool {
    const MAX_EXTERNAL_URI_BYTES: usize = 8192;
    let raw = url.as_str();
    if raw.is_empty()
        || raw.len() > MAX_EXTERNAL_URI_BYTES
        || raw.bytes().any(|b| b < 0x20 || b == 0x7f)
    {
        return false;
    }

    let scheme = url.scheme();
    if scheme.len() < 2 || scheme.len() > 64 {
        return false;
    }
    let mut chars = scheme.chars();
    let Some(first) = chars.next() else {
        return false;
    };
    if !first.is_ascii_alphabetic()
        || !chars.all(|c| c.is_ascii_alphanumeric() || matches!(c, '+' | '-' | '.'))
    {
        return false;
    }

    // Never hand off browser-native, internal, script, or dangerous OS-shell schemes.
    let lower = scheme.to_ascii_lowercase();
    !matches!(
        lower.as_str(),
        "http"
            | "https"
            | "file"
            | "about"
            | "blob"
            | "data"
            | "javascript"
            | "vbscript"
            | "view-source"
            | "filesystem"
            | "ws"
            | "wss"
            | "ftp"
            | "ftps"
            | "chrome"
            | "chrome-extension"
            | "edge"
            | "moz-extension"
            | "safari"
            | "nimble"
            | "tauri"
            | "ipc"
            | "asset"
            | "smb"
            | "nfs"
            | "afp"
            | "ldap"
            | "ldaps"
            | "jar"
            | "mhtml"
            | "search-ms"
            | "ms-msdt"
            | "shell"
            | "ms-cxh"
            | "hcp"
            | "res"
            | "mk"
            | "its"
    )
}

pub fn is_allowed_content_subresource_url(raw: &str) -> bool {
    let trimmed = raw.trim();
    if is_allowed_popup_url(trimmed) {
        return true;
    }
    let lower = trimmed.to_ascii_lowercase();
    if let Some(rest) = lower.strip_prefix("blob:") {
        return rest.starts_with("https://") || rest.starts_with("http://");
    }
    if let Some(rest) = lower.strip_prefix("data:") {
        return rest.starts_with("image/")
            || rest.starts_with("video/")
            || rest.starts_with("audio/")
            || rest.starts_with("application/pdf")
            || rest.starts_with("application/json")
            || rest.starts_with("application/octet-stream")
            || rest.starts_with("application/zip")
            || rest.starts_with("application/xml")
            || rest.starts_with("text/plain")
            || rest.starts_with("text/csv")
            || rest.starts_with("text/xml")
            || rest.starts_with("text/calendar")
            || rest.starts_with("text/vcard");
    }
    false
}

pub fn is_allowed_popup_url(raw: &str) -> bool {
    let trimmed = raw.trim();
    if trimmed.is_empty() || trimmed.eq_ignore_ascii_case("about:blank") {
        return true;
    }
    Url::parse(trimmed)
        .map(|u| is_http_or_https_url(&u))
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
        assert_eq!(
            ensure_trusted_shell(TOPBAR_WEBVIEW_LABEL).as_deref(),
            Ok(MAIN_WINDOW_LABEL)
        );
        assert_eq!(
            ensure_trusted_shell("shell-topbar-2").as_deref(),
            Ok("window-2")
        );
        assert_eq!(
            ensure_trusted_shell("shell-topbar-3").as_deref(),
            Ok("window-3")
        );
        assert_eq!(
            ensure_trusted_shell("shell-topbar-42").as_deref(),
            Ok("window-42")
        );

        for rejected in [
            "shell-topbar-0",
            "shell-topbar-1",
            "shell-topbar-02",
            "shell-topbar-",
            "shell-topbar-evil",
            "shell-topbar-3-extra",
            "content-0",
            "content-3",
            "popup-1",
            "main",
            "window-2",
        ] {
            assert!(
                ensure_trusted_shell(rejected).is_err(),
                "expected `{rejected}` to be rejected"
            );
        }

        assert_eq!(
            ensure_trusted_shell_owner(TOPBAR_WEBVIEW_LABEL, MAIN_WINDOW_LABEL).as_deref(),
            Ok(MAIN_WINDOW_LABEL)
        );
        assert_eq!(
            ensure_trusted_shell_owner("shell-topbar-3", "window-3").as_deref(),
            Ok("window-3")
        );
        assert!(ensure_trusted_shell_owner("shell-topbar-3", MAIN_WINDOW_LABEL).is_err());
        assert!(ensure_trusted_shell_owner("shell-topbar-3", "window-2").is_err());
        assert!(ensure_trusted_shell_owner("content-0", "window-3").is_err());

        assert_eq!(
            topbar_label_for_window(MAIN_WINDOW_LABEL),
            TOPBAR_WEBVIEW_LABEL
        );
        assert_eq!(topbar_label_for_window("window-2"), "shell-topbar-2");
        assert_eq!(topbar_label_for_window("window-3"), "shell-topbar-3");
        assert_eq!(browser_window_label(1), MAIN_WINDOW_LABEL);
        assert_eq!(browser_window_label(2), "window-2");
        assert_eq!(browser_window_label(3), "window-3");
        assert!(is_primary_browser_window(MAIN_WINDOW_LABEL));
        assert!(!is_primary_browser_window("window-2"));
        assert!(is_valid_browser_window_label(MAIN_WINDOW_LABEL));
        assert!(is_valid_browser_window_label("window-3"));
        assert!(!is_valid_browser_window_label("window-1"));
        assert!(!is_valid_browser_window_label("window-03"));
        assert!(!is_valid_browser_window_label("popup-1"));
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
        let (file_root, disallowed_file) = if cfg!(windows) {
            (
                "file:///C:/Users/user",
                "file:///C:/Windows/System32/drivers/etc/hosts",
            )
        } else {
            ("file:///home/user", "file:///etc/hosts")
        };
        assert!(is_allowed_content_navigation(
            &Url::parse(&format!("{file_root}/project/index.html")).unwrap()
        ));
        assert!(is_allowed_content_navigation(
            &Url::parse(&format!("{file_root}/page.HTM")).unwrap()
        ));
        assert!(!is_allowed_content_navigation(
            &Url::parse("tauri://localhost/index.html").unwrap()
        ));
        assert!(!is_allowed_content_navigation(
            &Url::parse(disallowed_file).unwrap()
        ));
        assert!(is_allowed_content_navigation(
            &Url::parse(&format!("{file_root}/photo.png")).unwrap()
        ));
        assert!(is_allowed_content_navigation(
            &Url::parse(&format!("{file_root}/video.mp4")).unwrap()
        ));
        assert!(is_allowed_content_navigation(
            &Url::parse(&format!("{file_root}/report.pdf")).unwrap()
        ));
        assert!(is_allowed_content_subresource_url(
            "blob:https://www.canva.com/1234-5678"
        ));
        assert!(is_allowed_content_subresource_url(
            "data:image/png;base64,iVBORw0KGgo="
        ));
        assert!(!is_allowed_content_subresource_url(
            "data:text/html,<script>alert(1)</script>"
        ));
        assert!(!is_allowed_popup_url("file:///home/user/index.html"));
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
                TRUSTED_SHELL_CAPABILITY_PATTERNS.to_vec(),
                "capabilities must target only the trusted shell webview patterns"
            );
            let matches_capability = |label: &str| {
                webviews.iter().any(|pat| {
                    if let Some(prefix) = pat.strip_suffix('*') {
                        label.starts_with(prefix)
                    } else {
                        label == *pat
                    }
                })
            };
            assert!(matches_capability("shell-topbar"));
            assert!(matches_capability("shell-topbar-2"));
            assert!(matches_capability("shell-topbar-3"));
            assert!(!matches_capability("content-0"));
            assert!(!matches_capability("content-3"));
            assert!(!matches_capability("popup-1"));
            assert!(!matches_capability("main"));
            assert!(!matches_capability("window-3"));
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
            "allow-get-wallpaper-asset",
            "allow-wallpaper-action",
            "allow-dismiss-qr-dialog",
            "allow-save-qr-image",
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
            "allow-query-address-suggestions",
            "allow-navigate-back",
            "allow-navigate-forward",
            "allow-reload-or-stop",
            "allow-reload-tab",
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
            "allow-open-legal-tab",
            "allow-open-history-entry",
            "allow-remove-history-entry",
            "allow-clear-history",
            "allow-set-page-zoom",
            "allow-update-preferences",
            "allow-save-browser-layout-and-restart",
            "allow-inspect-active-page",
            "allow-find-in-page",
            "allow-pin-local-project",
            "allow-remove-pinned-project",
            "allow-open-pinned-project",
            "allow-render-pdf-page",
            "allow-extract-pdf-page-text",
            "allow-get-site-info",
            "allow-update-site-permission",
            "allow-reset-site-permissions",
            "allow-respond-permission-prompt",
            "allow-delete-site-cookie",
            "allow-clear-site-data",
            "allow-get-browsing-data-summary",
            "allow-delete-browsing-data",
            "allow-copy-qr-image",
            "allow-open-page-qr-dialog",
            "allow-copy-url-as-qr-to-clipboard",
            "allow-save-page-as",
            "allow-create-webapp-shortcut",
            "allow-get-task-manager-snapshot",
            "allow-end-tab-process",
            "allow-reset-preferences-to-defaults",
            "allow-get-default-browser-status",
            "allow-get-spellcheck-status",
            "allow-set-as-default-browser",
            "allow-list-saved-logins",
            "allow-save-login-credential",
            "allow-delete-saved-login",
            "allow-reveal-login-password",
            "allow-copy-login-password",
            "allow-respond-save-password-prompt",
            "allow-respond-close-window-prompt",
            "allow-autofill-active-tab",
            "allow-translate-text",
            "allow-copy-plain-text",
        ] {
            assert!(
                granted_permissions.iter().any(|p| p == expected),
                "missing expected shell command permission `{expected}`"
            );
        }
    }

    #[test]
    fn allows_legitimate_external_app_uris_and_blocks_internal_or_unsafe_schemes() {
        for allowed in [
            "codex://connector/callback?code=abc123&state=xyz",
            "antigravity://connector/oauth?token=1&scope=mcp",
            "cursor://anysphere.cursor-mcp/oauth/callback?code=42",
            "vscode://vscode.github-authentication/did-authenticate?code=1",
            "claude-cli://auth/callback?state=ok",
            "figma://file/abc123",
            "notion://www.notion.so/page",
            "mailto:user@example.com",
            "tel:+15551234567",
            "web+msteams://auth",
        ] {
            let parsed = Url::parse(allowed).expect("valid external app URI");
            assert!(
                is_allowed_external_app_uri(&parsed),
                "expected `{allowed}` to be handed off to OS app"
            );
        }

        for blocked in [
            "https://example.com/auth",
            "http://127.0.0.1:8080/callback",
            "file:///etc/passwd",
            "about:blank",
            "javascript:alert(1)",
            "data:text/html,<h1>x</h1>",
            "blob:https://example.com/123",
            "nimble://settings",
            "tauri://localhost",
            "ms-msdt:/id%20PCWDiagnostic",
            "search-ms:query=test",
            "shell:startup",
            "smb://192.168.1.1/share",
        ] {
            let parsed = Url::parse(blocked).expect("valid URL");
            assert!(
                !is_allowed_external_app_uri(&parsed),
                "expected `{blocked}` NOT to be handed off as external app URI"
            );
        }

        let oversized = format!("codex://connector/{}", "a".repeat(9000));
        let parsed_oversized = Url::parse(&oversized).expect("valid long URI");
        assert!(!is_allowed_external_app_uri(&parsed_oversized));
    }
}
