use std::collections::{HashMap, VecDeque};
use std::path::Path;
use std::time::{Duration, Instant};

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

/// Returns `true` iff `ip` is a globally routable public IP address (rejecting loopback,
/// RFC1918 private networks, link-local / cloud metadata `169.254.0.0/16` & `fe80::/10`,
/// CGNAT `100.64.0.0/10`, unspecified, broadcast, documentation, benchmarking, multicast,
/// IPv6 ULA `fc00::/7`, and IPv4-mapped IPv6 addresses wrapping non-public IPv4).
pub fn is_public_ip(ip: std::net::IpAddr) -> bool {
    use std::net::{IpAddr, Ipv4Addr, Ipv6Addr};

    fn is_public_v4(v4: Ipv4Addr) -> bool {
        let [a, b, c, _] = v4.octets();
        if v4.is_loopback()
            || v4.is_private()
            || v4.is_link_local()
            || v4.is_broadcast()
            || v4.is_documentation()
            || v4.is_unspecified()
            || v4.is_multicast()
        {
            return false;
        }
        // Carrier-grade NAT (RFC 6598): 100.64.0.0/10
        if a == 100 && (64..=127).contains(&b) {
            return false;
        }
        // Benchmarking (RFC 2544): 198.18.0.0/15
        if a == 198 && (b == 18 || b == 19) {
            return false;
        }
        // Reserved / future use (240.0.0.0/4) and 0.0.0.0/8
        if a == 0 || a >= 240 {
            return false;
        }
        // IETF protocol assignments 192.0.0.0/24
        if a == 192 && b == 0 && c == 0 {
            return false;
        }
        true
    }

    fn is_public_v6(v6: Ipv6Addr) -> bool {
        if let Some(mapped) = v6.to_ipv4_mapped() {
            return is_public_v4(mapped);
        }
        let segs = v6.segments();
        if v6.is_loopback() || v6.is_unspecified() || v6.is_multicast() {
            return false;
        }
        // Unique local addresses (fc00::/7)
        if (segs[0] & 0xfe00) == 0xfc00 {
            return false;
        }
        // Link-local unicast (fe80::/10)
        if (segs[0] & 0xffc0) == 0xfe80 {
            return false;
        }
        // Documentation prefix (2001:db8::/32)
        if segs[0] == 0x2001 && segs[1] == 0x0db8 {
            return false;
        }
        true
    }

    match ip {
        IpAddr::V4(v4) => is_public_v4(v4),
        IpAddr::V6(v6) => is_public_v6(v6),
    }
}

/// Validates that a remote asset URL requested by an extension (such as a BetterMarks remote
/// background image) is a safe public HTTPS URL (no cleartext HTTP, no embedded credentials,
/// standard port 443 only, and no loopback/private/link-local/internal hosts).
pub fn validate_public_https_remote_url(raw: &str) -> Result<Url, String> {
    let trimmed = raw.trim();
    let parsed = Url::parse(trimmed).map_err(|_| "invalid remote URL".to_string())?;
    if parsed.scheme() != "https" {
        return Err("remote background imports require HTTPS".to_string());
    }
    if !parsed.username().is_empty() || parsed.password().is_some() {
        return Err("remote URLs with embedded credentials are not allowed".to_string());
    }
    if let Some(port) = parsed.port()
        && port != 443
    {
        return Err("remote background imports only allow standard HTTPS port 443".to_string());
    }
    let Some(host) = parsed.host() else {
        return Err("remote URL is missing a host".to_string());
    };
    match host {
        url::Host::Ipv4(v4) => {
            if !is_public_ip(std::net::IpAddr::V4(v4)) {
                return Err("remote URL points to a non-public IPv4 address".to_string());
            }
        }
        url::Host::Ipv6(v6) => {
            if !is_public_ip(std::net::IpAddr::V6(v6)) {
                return Err("remote URL points to a non-public IPv6 address".to_string());
            }
        }
        url::Host::Domain(dom) => {
            let lower = dom.trim_end_matches('.').to_ascii_lowercase();
            if lower.is_empty()
                || lower == "localhost"
                || lower.ends_with(".localhost")
                || lower.ends_with(".local")
                || lower.ends_with(".internal")
                || lower.ends_with(".localdomain")
                || !lower.contains('.')
            {
                return Err("remote URL points to a local or internal hostname".to_string());
            }
        }
    }
    Ok(parsed)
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

    // Never hand off browser-native, internal, script, or dangerous OS-shell/remote-admin schemes.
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
            | "jnlp"
            | "jnlps"
            | "mhtml"
            | "search"
            | "search-ms"
            | "ms-msdt"
            | "ms-appinstaller"
            | "ms-officecmd"
            | "ms-excel"
            | "ms-word"
            | "ms-powerpoint"
            | "ms-access"
            | "ms-visio"
            | "ms-publisher"
            | "ms-settings"
            | "shell"
            | "cmd"
            | "powershell"
            | "ms-cxh"
            | "hcp"
            | "res"
            | "mk"
            | "its"
            | "ssh"
            | "sftp"
            | "telnet"
            | "rlogin"
            | "rdp"
            | "vnc"
    )
}

/// Returns `true` when `host` is a reserved Tauri internal host (`tauri.localhost`,
/// `ipc.localhost`, `asset.localhost`, or any subdomain thereof) that web content must never
/// navigate to, embed in an `<iframe>`, or open via `window.open`.
pub fn is_reserved_tauri_host(host: &str) -> bool {
    let lower = host.trim_end_matches('.').to_ascii_lowercase();
    matches!(
        lower.as_str(),
        "tauri.localhost" | "ipc.localhost" | "asset.localhost"
    ) || lower.ends_with(".tauri.localhost")
        || lower.ends_with(".ipc.localhost")
        || lower.ends_with(".asset.localhost")
}

/// Returns `true` when `raw` targets an internal browser page, Tauri/IPC/asset origin, or
/// (when provided) Nimble's internal loopback fixture origin (`http://127.0.0.1:<port>/...`).
pub fn is_internal_browser_url(raw: &str, internal_fixture_base: Option<&str>) -> bool {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return false;
    }
    let lower = trimmed.to_ascii_lowercase();
    if lower.starts_with("nimble:")
        || lower.starts_with("tauri:")
        || lower.starts_with("ipc:")
        || lower.starts_with("asset:")
    {
        return true;
    }
    if lower.starts_with("about:") {
        return !lower.eq("about:blank") && !lower.eq("about:srcdoc");
    }
    if let Some(rest) = trimmed.strip_prefix("blob:").or_else(|| {
        lower
            .starts_with("blob:")
            .then(|| &trimmed["blob:".len()..])
    }) {
        return is_internal_browser_url(rest, internal_fixture_base);
    }
    let Ok(parsed) = Url::parse(trimmed) else {
        return false;
    };
    if parsed.host_str().is_some_and(is_reserved_tauri_host) {
        return true;
    }
    if let Some(fixture_base) = internal_fixture_base
        && let Ok(fixture_url) = Url::parse(fixture_base)
        && parsed.origin() == fixture_url.origin()
    {
        return true;
    }
    false
}

/// Returns `true` when an untrusted web page (`current_url`) is attempting to navigate to,
/// embed (`<iframe>`), or pop up (`window.open`) Nimble's internal loopback fixture server.
/// Allows browser-initiated new-tab loads when `current_url` is empty, `about:blank`, or
/// already on the internal fixture origin.
pub fn is_web_navigation_to_internal_fixture(
    target_raw: &str,
    current_url: Option<&str>,
    internal_fixture_base: &str,
) -> bool {
    let Ok(fixture_url) = Url::parse(internal_fixture_base) else {
        return false;
    };
    let target_candidate = target_raw.trim();
    let target_url = if target_candidate.to_ascii_lowercase().starts_with("blob:") {
        Url::parse(&target_candidate["blob:".len()..]).ok()
    } else {
        Url::parse(target_candidate).ok()
    };
    let Some(target) = target_url else {
        return false;
    };
    if target.origin() != fixture_url.origin() {
        return false;
    }
    let Some(cur) = current_url.map(str::trim).filter(|s| !s.is_empty()) else {
        return false;
    };
    if cur.eq_ignore_ascii_case("about:blank") {
        return false;
    }
    if let Ok(cur_parsed) = Url::parse(cur)
        && cur_parsed.origin() == fixture_url.origin()
    {
        return false;
    }
    true
}

/// Returns `true` when `raw` is safe for top-level navigation initiated by untrusted web content.
///
/// Explicitly blocks top-level `data:` (including `data:text/html` and `data:image/svg+xml`),
/// `javascript:`, `vbscript:`, `filesystem:`, `file://` (handled only through explicit user-intent
/// gates), `blob:file://`, `blob:null/`, and internal schemes/origins (`tauri:`, `nimble:`,
/// `ipc:`, `asset:`, `about:settings`, `http(s)://tauri.localhost`, `http(s)://ipc.localhost`).
pub fn is_allowed_top_level_web_navigation(raw: &str) -> bool {
    let trimmed = raw.trim();
    if is_internal_browser_url(trimmed, None) {
        return false;
    }
    if trimmed.eq_ignore_ascii_case("about:blank") {
        return true;
    }
    let lower = trimmed.to_ascii_lowercase();
    if let Some(rest) = lower.strip_prefix("blob:") {
        return rest.starts_with("https://") || rest.starts_with("http://");
    }
    Url::parse(trimmed)
        .map(|u| is_http_or_https_url(&u))
        .unwrap_or(false)
}

/// Returns `true` when `raw` is safe for an embedded subframe or subresource navigation.
///
/// Never permits `javascript:`, `filesystem:`, `data:text/html`, `data:image/svg+xml`,
/// `data:application/xml`, `data:text/xml`, `blob:file://`, or internal browser URLs.
pub fn is_allowed_content_subresource_url(raw: &str) -> bool {
    let trimmed = raw.trim();
    if is_internal_browser_url(trimmed, None) {
        return false;
    }
    if is_allowed_popup_url(trimmed) || trimmed.eq_ignore_ascii_case("about:srcdoc") {
        return true;
    }
    let lower = trimmed.to_ascii_lowercase();
    if let Some(rest) = lower.strip_prefix("blob:") {
        return rest.starts_with("https://")
            || rest.starts_with("http://")
            || rest.starts_with("null/");
    }
    if let Some(rest) = lower.strip_prefix("data:") {
        // Explicitly reject SVG and XML data URIs because they can execute scripts.
        if rest.starts_with("image/svg") {
            return false;
        }
        return rest.starts_with("image/png")
            || rest.starts_with("image/jpeg")
            || rest.starts_with("image/jpg")
            || rest.starts_with("image/gif")
            || rest.starts_with("image/webp")
            || rest.starts_with("image/avif")
            || rest.starts_with("image/bmp")
            || rest.starts_with("image/x-icon")
            || rest.starts_with("image/vnd.microsoft.icon")
            || rest.starts_with("video/")
            || rest.starts_with("audio/")
            || rest.starts_with("application/pdf")
            || rest.starts_with("application/json")
            || rest.starts_with("application/octet-stream")
            || rest.starts_with("application/zip")
            || rest.starts_with("text/plain")
            || rest.starts_with("text/csv")
            || rest.starts_with("text/calendar")
            || rest.starts_with("text/vcard");
    }
    false
}

/// Sliding-window rate limiter preventing popup bombs and OS protocol handler spam.
#[derive(Debug)]
pub struct SlidingWindowRateLimiter {
    max_events: usize,
    window: Duration,
    buckets: HashMap<String, VecDeque<Instant>>,
}

impl SlidingWindowRateLimiter {
    pub fn new(max_events: usize, window: Duration) -> Self {
        Self {
            max_events: max_events.max(1),
            window,
            buckets: HashMap::new(),
        }
    }

    pub fn allow_at(&mut self, key: &str, now: Instant) -> bool {
        if self.buckets.len() > 256 {
            self.buckets.retain(|_, q| {
                while q
                    .front()
                    .is_some_and(|&ts| now.saturating_duration_since(ts) >= self.window)
                {
                    q.pop_front();
                }
                !q.is_empty()
            });
        }
        let queue = self.buckets.entry(key.to_string()).or_default();
        while queue
            .front()
            .is_some_and(|&ts| now.saturating_duration_since(ts) >= self.window)
        {
            queue.pop_front();
        }
        if queue.len() >= self.max_events {
            return false;
        }
        queue.push_back(now);
        true
    }
}

pub fn is_allowed_popup_url(raw: &str) -> bool {
    let trimmed = raw.trim();
    if trimmed.is_empty() || trimmed.eq_ignore_ascii_case("about:blank") {
        return true;
    }
    if is_internal_browser_url(trimmed, None) {
        return false;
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

const MAX_NESTED_URL_SANITIZE_DEPTH: u8 = 2;

enum SanitizedPart {
    Unchanged,
    Empty,
    Replaced(String),
}

fn normalize_param_key(key: &str) -> (String, String) {
    let norm: String = key
        .trim()
        .to_ascii_lowercase()
        .chars()
        .map(|c| match c {
            '-' | '.' => '_',
            other => other,
        })
        .collect();
    let compact: String = norm.chars().filter(|&c| c != '_').collect();
    (norm, compact)
}

fn is_base64url_segment(segment: &str) -> bool {
    !segment.is_empty()
        && segment
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_' | b'='))
}

fn is_jwt_like(value: &str) -> bool {
    let trimmed = value.trim();
    if trimmed.len() < 36 || !trimmed.starts_with("eyJ") {
        return false;
    }
    let mut parts = trimmed.split('.');
    let (Some(header), Some(payload), Some(sig), None) =
        (parts.next(), parts.next(), parts.next(), parts.next())
    else {
        return false;
    };
    header.len() >= 8
        && payload.len() >= 8
        && sig.len() >= 8
        && is_base64url_segment(header)
        && is_base64url_segment(payload)
        && is_base64url_segment(sig)
}

fn is_sensitive_value(value: &str) -> bool {
    let trimmed = value.trim();
    if trimmed.is_empty() {
        return false;
    }
    if is_jwt_like(trimmed) {
        return true;
    }
    let lower = trimmed.to_ascii_lowercase();
    if let Some(rest) = lower
        .strip_prefix("bearer ")
        .or_else(|| lower.strip_prefix("basic "))
    {
        let token = rest.trim();
        if token.len() >= 8 && !token.contains(char::is_whitespace) {
            return true;
        }
    }
    if trimmed.len() >= 20
        && (trimmed.starts_with("ghp_")
            || trimmed.starts_with("gho_")
            || trimmed.starts_with("ghu_")
            || trimmed.starts_with("ghs_")
            || trimmed.starts_with("ghr_")
            || trimmed.starts_with("github_pat_")
            || trimmed.starts_with("glpat-")
            || trimmed.starts_with("xoxb-")
            || trimmed.starts_with("xoxp-")
            || trimmed.starts_with("xoxa-")
            || trimmed.starts_with("xoxr-")
            || trimmed.starts_with("xoxs-")
            || trimmed.starts_with("sk_live_")
            || trimmed.starts_with("sk_test_")
            || trimmed.starts_with("rk_live_")
            || trimmed.starts_with("rk_test_"))
    {
        return true;
    }
    if trimmed.len() >= 35
        && trimmed.starts_with("AIza")
        && trimmed
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_'))
    {
        return true;
    }
    if trimmed.len() == 20
        && (trimmed.starts_with("AKIA") || trimmed.starts_with("ASIA"))
        && trimmed
            .bytes()
            .all(|b| b.is_ascii_uppercase() || b.is_ascii_digit())
    {
        return true;
    }
    if trimmed.len() >= 24
        && trimmed.starts_with("sk-")
        && trimmed
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_'))
    {
        return true;
    }
    false
}

fn is_non_sensitive_pagination_key(norm: &str, compact: &str) -> bool {
    matches!(
        norm,
        "page_token"
            | "next_page_token"
            | "prev_page_token"
            | "previous_page_token"
            | "pagination_token"
            | "continuation_token"
            | "sync_token"
            | "scroll_token"
            | "cursor_token"
    ) || matches!(
        compact,
        "pagetoken"
            | "nextpagetoken"
            | "prevpagetoken"
            | "previouspagetoken"
            | "paginationtoken"
            | "continuationtoken"
            | "synctoken"
            | "scrolltoken"
            | "cursortoken"
    )
}

fn is_signed_url_sig_key(norm: &str, compact: &str) -> bool {
    matches!(
        norm,
        "sig"
            | "signature"
            | "x_amz_signature"
            | "x_goog_signature"
            | "x_oss_signature"
            | "x_cos_signature"
            | "x_obs_signature"
            | "q_signature"
            | "key_pair_id"
            | "aws_access_key_id"
            | "awsaccesskeyid"
            | "googleaccessid"
            | "ossaccesskeyid"
    ) || matches!(
        compact,
        "keypairid" | "awsaccesskeyid" | "googleaccessid" | "ossaccesskeyid"
    ) || norm.ends_with("_signature")
        || norm.ends_with("_sig")
}

fn is_oauth_credential_key(norm: &str, compact: &str) -> bool {
    matches!(
        norm,
        "code"
            | "oauth_code"
            | "auth_code"
            | "authorization_code"
            | "access_token"
            | "id_token"
            | "refresh_token"
            | "oauth_token"
            | "oauth_token_secret"
            | "oauth_verifier"
            | "code_verifier"
            | "token"
    ) || matches!(
        compact,
        "oauthcode"
            | "authcode"
            | "authorizationcode"
            | "accesstoken"
            | "idtoken"
            | "refreshtoken"
            | "oauthtoken"
            | "oauthtokensecret"
            | "oauthverifier"
            | "codeverifier"
    )
}

fn is_oauth_companion_key(norm: &str, compact: &str) -> bool {
    matches!(
        norm,
        "state"
            | "token_type"
            | "expires_in"
            | "scope"
            | "nonce"
            | "session_state"
            | "authuser"
            | "prompt"
            | "hd"
    ) || matches!(compact, "tokentype" | "expiresin" | "sessionstate")
}

fn is_signed_url_companion_key(norm: &str, compact: &str) -> bool {
    matches!(
        norm,
        "expires"
            | "exp"
            | "policy"
            | "signature_version"
            | "sv"
            | "se"
            | "sp"
            | "sr"
            | "st"
            | "spr"
            | "sip"
            | "sdd"
            | "ss"
            | "srt"
            | "skoid"
            | "sktid"
            | "skt"
            | "ske"
            | "sks"
            | "skv"
    ) || compact == "signatureversion"
}

fn looks_like_opaque_auth_code(value: &str) -> bool {
    let trimmed = value.trim();
    if trimmed.len() >= 16 {
        return true;
    }
    if trimmed.len() < 12 {
        return false;
    }
    let has_digit = trimmed.bytes().any(|b| b.is_ascii_digit());
    let has_alpha = trimmed.bytes().any(|b| b.is_ascii_alphabetic());
    let has_symbol = trimmed
        .bytes()
        .any(|b| matches!(b, b'/' | b'-' | b'_' | b'.' | b'+' | b'='));
    (has_digit && has_alpha) || (has_symbol && (has_digit || has_alpha))
}

fn is_directly_sensitive_param(
    norm: &str,
    compact: &str,
    value: &str,
    has_oauth_path: bool,
    has_oauth_peer_param: bool,
    has_signed_url_sig: bool,
) -> bool {
    if is_sensitive_value(value) {
        return true;
    }
    if is_non_sensitive_pagination_key(norm, compact) {
        return false;
    }

    if norm == "token"
        || norm == "bearer"
        || norm == "jwt"
        || norm == "pat"
        || norm.ends_with("_token")
        || norm.starts_with("token_")
        || compact.ends_with("token")
    {
        return true;
    }

    if is_signed_url_sig_key(norm, compact) {
        return true;
    }

    if matches!(
        norm,
        "password"
            | "passwd"
            | "pwd"
            | "pass"
            | "passphrase"
            | "passcode"
            | "pin_code"
            | "pincode"
            | "secret"
            | "credential"
            | "credentials"
            | "creds"
            | "authorization"
            | "auth_header"
            | "x_authorization"
            | "x_auth"
            | "auth_key"
            | "auth_code"
            | "authorization_code"
            | "oauth_code"
            | "oauth_verifier"
            | "code_verifier"
            | "api_key"
            | "x_api_key"
            | "access_key"
            | "access_key_id"
            | "aws_secret_access_key"
            | "secret_key"
            | "private_key"
            | "priv_key"
            | "signing_key"
            | "encryption_key"
            | "master_key"
            | "license_key"
            | "subscription_key"
            | "ocp_apim_subscription_key"
            | "x_functions_key"
            | "app_key"
            | "client_key"
            | "consumer_key"
            | "passkey"
            | "pass_key"
            | "cookie"
            | "cookies"
            | "set_cookie"
            | "session"
            | "session_id"
            | "sess_id"
            | "session_key"
            | "session_state"
            | "phpsessid"
            | "jsessionid"
            | "aspsessionid"
            | "connect_sid"
            | "sid"
            | "xsrf"
            | "csrf"
            | "_csrf"
            | "otp"
            | "totp"
            | "mfa_code"
            | "verify_code"
            | "verification_code"
            | "recovery_code"
            | "login_code"
            | "sso_code"
            | "access_code"
            | "invite_code"
            | "reset_code"
            | "hmac"
            | "sas"
            | "x_amz_credential"
            | "x_amz_algorithm"
            | "x_amz_date"
            | "x_amz_expires"
            | "x_amz_signedheaders"
            | "x_goog_credential"
            | "x_goog_algorithm"
            | "x_goog_date"
            | "x_goog_expires"
            | "x_goog_signedheaders"
            | "x_oss_credential"
            | "x_oss_expires"
            | "x_oss_date"
            | "x_oss_additional_headers"
            | "x_oss_signature_version"
            | "x_cos_credential"
            | "q_ak"
            | "q_sign_algorithm"
            | "q_key_time"
            | "q_sign_time"
            | "q_header_list"
            | "q_url_param_list"
    ) || matches!(
        compact,
        "apikey"
            | "xapikey"
            | "accesskey"
            | "accesskeyid"
            | "secretkey"
            | "privatekey"
            | "authkey"
            | "appkey"
            | "clientkey"
            | "consumerkey"
            | "sessionid"
            | "sessid"
            | "sessionstate"
            | "sessionkey"
            | "clientsecret"
            | "apisecret"
            | "appsecret"
            | "sharedsecret"
            | "signingsecret"
            | "webhooksecret"
            | "oauthverifier"
            | "codeverifier"
            | "authcode"
            | "oauthcode"
            | "authorizationcode"
            | "awssecretaccesskey"
    ) || norm.ends_with("_secret")
        || norm.starts_with("secret_")
        || norm.ends_with("_password")
        || norm.ends_with("_passwd")
        || norm.ends_with("_credential")
        || norm.ends_with("_credentials")
        || norm.ends_with("_apikey")
        || norm.ends_with("_api_key")
        || norm.ends_with("_private_key")
        || norm.ends_with("_secret_key")
        || norm.ends_with("_access_key")
        || norm.ends_with("_session_id")
        || norm.ends_with("_sessid")
    {
        return true;
    }

    if norm == "auth" {
        let lower_val = value.trim().to_ascii_lowercase();
        return !lower_val.is_empty()
            && !matches!(
                lower_val.as_str(),
                "0" | "1" | "true" | "false" | "yes" | "no"
            );
    }

    if norm == "key" {
        return value.trim().len() >= 16 || has_signed_url_sig;
    }

    if norm == "code" {
        return has_oauth_path || has_oauth_peer_param || looks_like_opaque_auth_code(value);
    }

    false
}

fn path_looks_oauth(url_path: &str) -> bool {
    let lower = url_path.to_ascii_lowercase();
    [
        "/oauth",
        "/auth",
        "/callback",
        "/login",
        "/signin",
        "/sign-in",
        "/sso",
        "/oidc",
        "/authorize",
        "/connect",
        "/token",
    ]
    .iter()
    .any(|needle| lower.contains(needle))
}

fn sanitize_query_string(raw_query: &str, url_path: &str, depth: u8) -> SanitizedPart {
    let pairs: Vec<(String, String)> = url::form_urlencoded::parse(raw_query.as_bytes())
        .map(|(k, v)| (k.into_owned(), v.into_owned()))
        .collect();
    if pairs.is_empty() {
        return SanitizedPart::Unchanged;
    }

    let normalized: Vec<(String, String)> =
        pairs.iter().map(|(k, _)| normalize_param_key(k)).collect();

    let has_oauth_path = path_looks_oauth(url_path);
    let has_oauth_peer_param = normalized.iter().any(|(norm, compact)| {
        matches!(
            norm.as_str(),
            "state"
                | "scope"
                | "session_state"
                | "iss"
                | "id_token"
                | "access_token"
                | "refresh_token"
                | "token_type"
                | "expires_in"
                | "authuser"
                | "prompt"
                | "hd"
                | "client_id"
                | "code_verifier"
                | "code_challenge"
                | "redirect_uri"
                | "oauth_token"
                | "oauth_verifier"
        ) || matches!(
            compact.as_str(),
            "sessionstate"
                | "idtoken"
                | "accesstoken"
                | "refreshtoken"
                | "tokentype"
                | "expiresin"
                | "clientid"
                | "codeverifier"
                | "codechallenge"
                | "redirecturi"
                | "oauthtoken"
                | "oauthverifier"
        )
    });
    let has_signed_url_sig = normalized
        .iter()
        .any(|(norm, compact)| is_signed_url_sig_key(norm, compact));

    let direct_flags: Vec<bool> = pairs
        .iter()
        .zip(normalized.iter())
        .map(|((_, value), (norm, compact))| {
            is_directly_sensitive_param(
                norm,
                compact,
                value,
                has_oauth_path,
                has_oauth_peer_param,
                has_signed_url_sig,
            )
        })
        .collect();

    let stripped_oauth_credential = direct_flags
        .iter()
        .zip(normalized.iter())
        .any(|(&stripped, (norm, compact))| stripped && is_oauth_credential_key(norm, compact));

    let mut changed = false;
    let mut kept: Vec<(String, String)> = Vec::with_capacity(pairs.len());

    for (((key, value), (norm, compact)), directly_sensitive) in
        pairs.into_iter().zip(normalized).zip(direct_flags)
    {
        if directly_sensitive
            || (stripped_oauth_credential && is_oauth_companion_key(&norm, &compact))
            || (has_signed_url_sig && is_signed_url_companion_key(&norm, &compact))
        {
            changed = true;
            continue;
        }

        let mut final_value = value;
        if depth < MAX_NESTED_URL_SANITIZE_DEPTH {
            let trimmed_val = final_value.trim();
            let lower_val = trimmed_val.to_ascii_lowercase();
            if (lower_val.starts_with("http://") || lower_val.starts_with("https://"))
                && let Ok(nested) = Url::parse(trimmed_val)
            {
                let sanitized_nested = sanitize_url_for_persistence_inner(&nested, depth + 1);
                if sanitized_nested.as_str() != nested.as_str() {
                    final_value = sanitized_nested.to_string();
                    changed = true;
                }
            }
        }
        kept.push((key, final_value));
    }

    if !changed {
        return SanitizedPart::Unchanged;
    }
    if kept.is_empty() {
        return SanitizedPart::Empty;
    }

    let mut serializer = url::form_urlencoded::Serializer::new(String::new());
    for (k, v) in kept {
        serializer.append_pair(&k, &v);
    }
    SanitizedPart::Replaced(serializer.finish())
}

fn sanitize_fragment(raw_frag: &str, url_path: &str, depth: u8) -> SanitizedPart {
    if raw_frag.is_empty() || raw_frag.starts_with(":~:") {
        return SanitizedPart::Unchanged;
    }

    if let Some((route, query)) = raw_frag.split_once('?') {
        let combined_path = if route.is_empty() {
            url_path.to_string()
        } else if route.starts_with('/') {
            format!("{url_path}{route}")
        } else {
            format!("{url_path}/{route}")
        };
        return match sanitize_query_string(query, &combined_path, depth) {
            SanitizedPart::Unchanged => SanitizedPart::Unchanged,
            SanitizedPart::Empty => {
                if route.is_empty() {
                    SanitizedPart::Empty
                } else {
                    SanitizedPart::Replaced(route.to_string())
                }
            }
            SanitizedPart::Replaced(new_q) => SanitizedPart::Replaced(format!("{route}?{new_q}")),
        };
    }

    if raw_frag.contains('=') {
        let (prefix, body) = if let Some(rest) = raw_frag.strip_prefix('!') {
            ("!", rest)
        } else {
            ("", raw_frag)
        };
        return match sanitize_query_string(body, url_path, depth) {
            SanitizedPart::Unchanged => SanitizedPart::Unchanged,
            SanitizedPart::Empty => SanitizedPart::Empty,
            SanitizedPart::Replaced(new_q) => SanitizedPart::Replaced(format!("{prefix}{new_q}")),
        };
    }

    if is_sensitive_value(raw_frag) {
        return SanitizedPart::Empty;
    }

    SanitizedPart::Unchanged
}

fn sanitize_url_for_persistence_inner(url: &Url, depth: u8) -> Url {
    if url.scheme() == "blob"
        && let Some(inner_raw) = url.as_str().strip_prefix("blob:")
        && let Ok(inner) = Url::parse(inner_raw)
        && is_http_or_https_url(&inner)
    {
        let sanitized_inner = sanitize_url_for_persistence_inner(&inner, depth + 1);
        if sanitized_inner.as_str() != inner.as_str()
            && let Ok(rebuilt) = Url::parse(&format!("blob:{}", sanitized_inner.as_str()))
        {
            return rebuilt;
        }
        return url.clone();
    }

    let mut sanitized = url.clone();
    if !sanitized.username().is_empty() || sanitized.password().is_some() {
        let _ = sanitized.set_username("");
        let _ = sanitized.set_password(None);
    }

    if let Some(raw_query) = sanitized.query().map(str::to_string) {
        match sanitize_query_string(&raw_query, sanitized.path(), depth) {
            SanitizedPart::Unchanged => {}
            SanitizedPart::Empty => sanitized.set_query(None),
            SanitizedPart::Replaced(new_q) => sanitized.set_query(Some(&new_q)),
        }
    }

    if let Some(raw_frag) = sanitized.fragment().map(str::to_string) {
        match sanitize_fragment(&raw_frag, sanitized.path(), depth) {
            SanitizedPart::Unchanged => {}
            SanitizedPart::Empty => sanitized.set_fragment(None),
            SanitizedPart::Replaced(new_f) => sanitized.set_fragment(Some(&new_f)),
        }
    }

    sanitized
}

/// Central defensive URL sanitizer for persisted browser metadata (browsing history,
/// session/workspace restore, download records, Quick Sites, and Windows `Zone.Identifier`).
///
/// Strips credential-bearing userinfo, recognizable sensitive query parameters (tokens,
/// OAuth codes, signed download signatures, API keys, session IDs, secrets, cookies, JWTs),
/// and sensitive query-like fragments while preserving legitimate non-sensitive query strings,
/// anchor fragments, and local `file://` links. Never modifies live navigations.
pub fn sanitize_url_for_persistence(url: &Url) -> Url {
    sanitize_url_for_persistence_inner(url, 0)
}

/// Parses and sanitizes `raw` using [`sanitize_url_for_persistence`].
pub fn sanitize_url_str_for_persistence(raw: &str) -> Option<String> {
    let parsed = Url::parse(raw.trim()).ok()?;
    Some(sanitize_url_for_persistence(&parsed).to_string())
}

fn try_parse_schemeless_url_title(trimmed: &str, sanitized_url: &Url) -> Option<Url> {
    if trimmed.is_empty() || trimmed.contains(char::is_whitespace) {
        return None;
    }
    let synthetic = Url::parse(&format!("https://{trimmed}")).ok()?;
    let host = synthetic.host_str()?;
    let page_host = sanitized_url.host_str();

    let host_matches_page = page_host.is_some_and(|ph| {
        let a = host.strip_prefix("www.").unwrap_or(host);
        let b = ph.strip_prefix("www.").unwrap_or(ph);
        a.eq_ignore_ascii_case(b)
    });
    let looks_like_host = host.contains('.') || host.eq_ignore_ascii_case("localhost");
    if !looks_like_host && !host_matches_page {
        return None;
    }

    let has_path_or_query = trimmed.contains('/') || trimmed.contains('?') || trimmed.contains('#');
    let has_port = synthetic.port().is_some();
    let has_password = synthetic.password().is_some();
    let has_username = !synthetic.username().is_empty();

    // Avoid mistaking a plain email address (`alice@example.com`) for a URL.
    if has_username && !has_password && !has_path_or_query && !has_port {
        return None;
    }

    if has_password
        || (has_username && (has_path_or_query || has_port))
        || (host_matches_page && has_path_or_query)
    {
        Some(synthetic)
    } else {
        None
    }
}

/// Returns `true` when `raw_title` is a URL fallback title (either full URL with scheme
/// or a schemeless URL matching the page host / carrying credential userinfo).
pub fn is_url_like_title(raw_title: &str, sanitized_url: &Url) -> bool {
    let trimmed = raw_title.trim();
    if trimmed.is_empty() || trimmed.contains(char::is_whitespace) {
        return false;
    }
    if let Ok(parsed) = Url::parse(trimmed)
        && matches!(parsed.scheme(), "http" | "https" | "file" | "blob")
    {
        return true;
    }
    try_parse_schemeless_url_title(trimmed, sanitized_url).is_some()
}

/// Sanitizes any embedded `http://`, `https://`, `file://`, or `blob:` URLs inside free-form
/// text (such as page titles or download error messages) while preserving surrounding text.
pub fn sanitize_embedded_urls_in_text(raw: &str) -> String {
    let lower = raw.to_ascii_lowercase();
    if !lower.contains("http://")
        && !lower.contains("https://")
        && !lower.contains("file://")
        && !lower.contains("blob:")
    {
        return raw.to_string();
    }

    let mut out = String::with_capacity(raw.len());
    let mut cursor = 0;
    let bytes = raw.as_bytes();
    while cursor < bytes.len() {
        if bytes[cursor].is_ascii_whitespace() {
            let start = cursor;
            while cursor < bytes.len() && bytes[cursor].is_ascii_whitespace() {
                cursor += 1;
            }
            out.push_str(&raw[start..cursor]);
            continue;
        }
        let start = cursor;
        while cursor < bytes.len() && !bytes[cursor].is_ascii_whitespace() {
            cursor += 1;
        }
        let token = &raw[start..cursor];
        let mut lead = 0;
        let mut trail = token.len();
        while lead < trail
            && matches!(
                token.as_bytes()[lead],
                b'(' | b'[' | b'{' | b'<' | b'"' | b'\''
            )
        {
            lead += 1;
        }
        while trail > lead
            && matches!(
                token.as_bytes()[trail - 1],
                b')' | b']' | b'}' | b'>' | b'"' | b'\'' | b',' | b';'
            )
        {
            // Keep balanced closing parens that belong to the URL itself (e.g. Wikipedia links).
            if token.as_bytes()[trail - 1] == b')' {
                let inner = &token[lead..trail];
                let opens = inner.bytes().filter(|&b| b == b'(').count();
                let closes = inner.bytes().filter(|&b| b == b')').count();
                if opens >= closes {
                    break;
                }
            }
            trail -= 1;
        }
        let candidate = &token[lead..trail];
        let cand_lower = candidate.to_ascii_lowercase();
        let is_url_candidate = cand_lower.starts_with("http://")
            || cand_lower.starts_with("https://")
            || cand_lower.starts_with("file://")
            || cand_lower.starts_with("blob:http://")
            || cand_lower.starts_with("blob:https://");
        if is_url_candidate && let Ok(parsed) = Url::parse(candidate) {
            out.push_str(&token[..lead]);
            out.push_str(sanitize_url_for_persistence(&parsed).as_str());
            out.push_str(&token[trail..]);
        } else {
            out.push_str(token);
        }
    }
    out
}

/// Sanitizes a persisted page title (including URL fallback titles) so userinfo and sensitive
/// URL parameters never leak into history, session, workspace, or Quick Site metadata.
pub fn sanitize_title_for_persistence(
    raw_title: &str,
    sanitized_url: &Url,
    empty_fallback: &str,
    max_chars: usize,
) -> String {
    let trimmed = raw_title.trim();
    if trimmed.is_empty() || trimmed == "New tab" {
        return empty_fallback.chars().take(max_chars).collect();
    }

    if !trimmed.contains(char::is_whitespace) {
        if let Ok(parsed) = Url::parse(trimmed)
            && matches!(parsed.scheme(), "http" | "https" | "file" | "blob")
        {
            return sanitize_url_for_persistence(&parsed)
                .to_string()
                .chars()
                .take(max_chars)
                .collect();
        }
        if let Some(synthetic) = try_parse_schemeless_url_title(trimmed, sanitized_url) {
            let cleaned = sanitize_url_for_persistence(&synthetic);
            let stripped = cleaned
                .as_str()
                .strip_prefix("https://")
                .unwrap_or(cleaned.as_str());
            let final_str =
                if !trimmed.ends_with('/') && stripped.ends_with('/') && !trimmed.contains('/') {
                    stripped.trim_end_matches('/')
                } else {
                    stripped
                };
            return final_str.chars().take(max_chars).collect();
        }
    }

    sanitize_embedded_urls_in_text(trimmed)
        .chars()
        .take(max_chars)
        .collect()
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
        assert!(is_allowed_content_subresource_url("about:srcdoc"));
        assert!(is_allowed_content_subresource_url("ABOUT:SRCDOC"));
        assert!(is_allowed_content_subresource_url(
            "blob:null/fbce0751-b44d-4679-bf43-33c033289f3d"
        ));
        assert!(is_allowed_content_subresource_url(
            "blob:https://www.canva.com/1234-5678"
        ));
        assert!(is_allowed_content_subresource_url(
            "data:image/png;base64,iVBORw0KGgo="
        ));
        assert!(!is_allowed_content_subresource_url("about:settings"));
        assert!(!is_allowed_content_subresource_url(
            "blob:file:///etc/passwd"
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
            "allow-get-tab-hover-preview",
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
            "filesystem:https://example.com/temporary/a.txt",
            "nimble://settings",
            "tauri://localhost",
            "ms-msdt:/id%20PCWDiagnostic",
            "ms-appinstaller:?source=https://evil.example/a.msix",
            "ms-officecmd:ofe|u|https://evil.example/a.docx",
            "search-ms:query=test",
            "shell:startup",
            "smb://192.168.1.1/share",
            "ssh://user@host",
            "jnlp://evil.example/run.jnlp",
            "rdp://10.0.0.1",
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

    #[test]
    fn blocks_top_level_data_javascript_filesystem_and_svg_data_uris() {
        for allowed in [
            "https://example.com/path",
            "http://127.0.0.1:8080/",
            "about:blank",
            "blob:https://example.com/1234-5678",
            "blob:http://127.0.0.1:8080/1234",
        ] {
            assert!(
                is_allowed_top_level_web_navigation(allowed),
                "expected top-level navigation `{allowed}` to be allowed"
            );
        }

        for blocked in [
            "data:text/html,<script>alert(1)</script>",
            "data:text/plain,hello",
            "data:image/svg+xml,<svg onload=alert(1)>",
            "data:image/png;base64,iVBORw0KGgo=",
            "javascript:alert(1)",
            "JAVASCRIPT:void(0)",
            "vbscript:msgbox(1)",
            "filesystem:https://example.com/temporary/x.html",
            "file:///etc/passwd",
            "file:///home/user/index.html",
            "blob:file:///etc/passwd",
            "blob:null/1234",
            "about:srcdoc",
            "about:settings",
            "tauri://localhost/index.html",
            "nimble://settings",
        ] {
            assert!(
                !is_allowed_top_level_web_navigation(blocked),
                "expected top-level navigation `{blocked}` to be blocked"
            );
        }

        // Subresource helper must reject executable SVG/XML data URIs while allowing safe raster/media.
        assert!(!is_allowed_content_subresource_url(
            "data:image/svg+xml,<svg onload=alert(1)>"
        ));
        assert!(!is_allowed_content_subresource_url(
            "data:image/svg+xml;base64,PHN2Zz4="
        ));
        assert!(!is_allowed_content_subresource_url(
            "data:application/xml,<x/>"
        ));
        assert!(!is_allowed_content_subresource_url("data:text/xml,<x/>"));
        assert!(!is_allowed_content_subresource_url("javascript:alert(1)"));
        assert!(!is_allowed_content_subresource_url(
            "filesystem:https://example.com/temporary/a.png"
        ));
        assert!(is_allowed_content_subresource_url(
            "data:image/png;base64,iVBORw0KGgo="
        ));
        assert!(is_allowed_content_subresource_url(
            "data:image/webp;base64,UklGRg=="
        ));
    }

    #[test]
    fn sliding_window_rate_limiter_bounds_bursts_and_recovers_after_window() {
        let mut limiter = SlidingWindowRateLimiter::new(3, Duration::from_secs(10));
        let t0 = Instant::now();
        assert!(limiter.allow_at("https://spam.example", t0));
        assert!(limiter.allow_at("https://spam.example", t0 + Duration::from_secs(1)));
        assert!(limiter.allow_at("https://spam.example", t0 + Duration::from_secs(2)));
        assert!(!limiter.allow_at("https://spam.example", t0 + Duration::from_secs(3)));
        // Independent origin is unaffected.
        assert!(limiter.allow_at("https://other.example", t0 + Duration::from_secs(3)));
        // After the 10-second window passes, quota recovers cleanly.
        assert!(limiter.allow_at("https://spam.example", t0 + Duration::from_secs(11)));
    }

    #[test]
    fn central_persistence_sanitizer_strips_credentials_and_sensitive_params_while_preserving_legit_urls()
     {
        let fake_jwt =
            "eyJhbGciOiJIUzI1NiIsInR5cCI6IkpXVCJ9.eyJzdWIiOiJmYWtlLTEyMyJ9.fakeSigValue1234567890";

        // Userinfo + token stripped while preserving non-sensitive query params and anchor fragment.
        let cleaned = sanitize_url_str_for_persistence(
            "https://alice:fakePass99@docs.example.test/guide?page=2&access_token=fake_tok_123&sort=asc#section-2",
        )
        .unwrap();
        assert_eq!(
            cleaned,
            "https://docs.example.test/guide?page=2&sort=asc#section-2"
        );
        assert!(!cleaned.contains("alice"));
        assert!(!cleaned.contains("fakePass99"));
        assert!(!cleaned.contains("fake_tok_123"));

        // OAuth authorization code + state + session_state stripped on callback.
        let oauth_cb = sanitize_url_str_for_persistence(
            "https://app.example.test/oauth/callback?code=fake_code_987&state=fake_state_xyz&session_state=fake_ss&tab=welcome",
        )
        .unwrap();
        assert_eq!(
            oauth_cb,
            "https://app.example.test/oauth/callback?tab=welcome"
        );

        // OAuth implicit query-like fragment fully scrubbed.
        let implicit = sanitize_url_str_for_persistence(
            "https://app.example.test/done#access_token=fake_access_99&id_token=fake_id_99&token_type=bearer&expires_in=3600&state=fake_st",
        )
        .unwrap();
        assert_eq!(implicit, "https://app.example.test/done");

        // Hash-route query strips sensitive params while preserving route and non-sensitive hash query.
        let hash_route = sanitize_url_str_for_persistence(
            "https://app.example.test/#/callback?code=fake_oauth_code_1234&state=fake_st&tab=overview",
        )
        .unwrap();
        assert_eq!(
            hash_route,
            "https://app.example.test/#/callback?tab=overview"
        );

        // AWS SigV4 signed download URL scrubbed while preserving non-sensitive version param.
        let s3 = sanitize_url_str_for_persistence(
            "https://bucket.s3.example.test/releases/app.zip?version=1.0.9&X-Amz-Algorithm=AWS4-HMAC-SHA256&X-Amz-Credential=AKIAFAKEEXAMPLE12345%2F20261220%2Fus-east-1%2Fs3%2Faws4_request&X-Amz-Date=20261220T000000Z&X-Amz-Expires=300&X-Amz-SignedHeaders=host&X-Amz-Signature=deadbeefcafebabe0123456789",
        )
        .unwrap();
        assert_eq!(
            s3,
            "https://bucket.s3.example.test/releases/app.zip?version=1.0.9"
        );

        // Azure SAS signed URL scrubbed completely.
        let azure = sanitize_url_str_for_persistence(
            "https://acct.blob.example.test/dl/file.bin?sv=2022-11-02&sp=r&se=2026-12-21T00:00:00Z&spr=https&sig=FakeAzureSasSig%3D",
        )
        .unwrap();
        assert_eq!(azure, "https://acct.blob.example.test/dl/file.bin");

        // CloudFront signed URL scrubbed.
        let cf = sanitize_url_str_for_persistence(
            "https://cdn.example.test/dl/pkg.tar.gz?Policy=eyJfakePolicy&Signature=FakeCfSig&Key-Pair-Id=APKAIEXAMPLE",
        )
        .unwrap();
        assert_eq!(cf, "https://cdn.example.test/dl/pkg.tar.gz");

        // JWT value stripped even under unknown parameter name, and bare JWT fragment stripped.
        let jwt_url = sanitize_url_str_for_persistence(&format!(
            "https://app.example.test/view?p={fake_jwt}&page=3#{fake_jwt}"
        ))
        .unwrap();
        assert_eq!(jwt_url, "https://app.example.test/view?page=3");

        // Nested redirect URL with credentials & tokens is recursively sanitized.
        let nested = sanitize_url_str_for_persistence(
            "https://gate.example.test/out?next=https%3A%2F%2Fbob%3Asecret%40target.example.test%2Fdl%3Ftoken%3Dfake_nested%26id%3D7",
        )
        .unwrap();
        assert!(!nested.contains("bob"));
        assert!(!nested.contains("secret"));
        assert!(!nested.contains("fake_nested"));
        assert!(nested.contains("next="));
        assert!(nested.contains("id%3D7"));

        // Legitimate non-sensitive URLs, query strings, pagination cursors, anchor fragments,
        // Scroll-to-Text-Fragments, and local file links are preserved verbatim.
        for preserved in [
            "https://www.youtube.com/watch?v=dQw4w9WgXcQ&t=42s&list=PL12345",
            "https://github.com/org/repo/issues?q=is%3Aopen+is%3Aissue&state=open&sort=updated",
            "https://docs.example.test/search?q=rust+browser&page=2#results",
            "https://api.example.test/items?next_page_token=cursor_abc123&limit=20",
            "https://example.test/status?code=404&key=price&policy=returns",
            "https://docs.example.test/manual.html#installation",
            "https://docs.example.test/manual.html#:~:text=hello%20world",
            "https://app.example.test/#/docs/install?os=linux&arch=x64",
            "file:///home/user/docs/guide.html?view=print#chapter-3",
            "file:///home/user/report.pdf",
            "blob:https://example.test/550e8400-e29b-41d4-a716-446655440000",
        ] {
            assert_eq!(
                sanitize_url_str_for_persistence(preserved).as_deref(),
                Some(preserved),
                "expected legitimate URL `{preserved}` to be preserved verbatim"
            );
        }
    }

    #[test]
    fn sanitizes_url_fallback_titles_and_embedded_urls_without_mangling_normal_titles() {
        let sanitized_url = Url::parse("https://app.example.test/cb?page=2").unwrap();

        assert_eq!(
            sanitize_title_for_persistence(
                "https://alice:fakePass@app.example.test/cb?page=2&access_token=fake_tok#id_token=fake_id",
                &sanitized_url,
                "app.example.test",
                160,
            ),
            "https://app.example.test/cb?page=2"
        );
        assert_eq!(
            sanitize_title_for_persistence(
                "alice:fakePass@app.example.test/cb?token=fake_tok&page=2",
                &sanitized_url,
                "app.example.test",
                160,
            ),
            "app.example.test/cb?page=2"
        );
        assert_eq!(
            sanitize_title_for_persistence(
                "Redirecting to https://alice:fakePass@app.example.test/cb?code=fake_code_123&state=xyz",
                &sanitized_url,
                "app.example.test",
                160,
            ),
            "Redirecting to https://app.example.test/cb"
        );
        // Normal titles and plain emails remain untouched.
        assert_eq!(
            sanitize_title_for_persistence(
                "Contact alice@example.test",
                &sanitized_url,
                "app.example.test",
                160
            ),
            "Contact alice@example.test"
        );
        assert_eq!(
            sanitize_title_for_persistence(
                "alice@example.test",
                &sanitized_url,
                "app.example.test",
                160
            ),
            "alice@example.test"
        );
        assert_eq!(
            sanitize_title_for_persistence("", &sanitized_url, "app.example.test", 160),
            "app.example.test"
        );
    }

    #[test]
    fn public_https_remote_url_guard_blocks_ssrf_private_loopback_and_cleartext() {
        assert!(validate_public_https_remote_url("https://images.unsplash.com/photo.jpg").is_ok());
        assert!(validate_public_https_remote_url("https://cdn.example.org:443/bg.png").is_ok());

        for blocked in [
            "http://images.unsplash.com/photo.jpg",
            "https://127.0.0.1/secret",
            "https://169.254.169.254/latest/meta-data/",
            "https://10.0.0.1/admin",
            "https://172.16.0.1/internal",
            "https://192.168.1.1/router",
            "https://100.64.0.1/cgnat",
            "https://[::1]/loopback",
            "https://[::ffff:127.0.0.1]/mapped",
            "https://[fc00::1]/ula",
            "https://[fe80::1]/linklocal",
            "https://localhost/internal",
            "https://router.local/admin",
            "https://metadata.google.internal/computeMetadata/v1/",
            "https://intranet/secret",
            "https://user:pass@images.unsplash.com/photo.jpg",
            "https://images.unsplash.com:8443/photo.jpg",
            "file:///etc/passwd",
        ] {
            assert!(
                validate_public_https_remote_url(blocked).is_err(),
                "expected SSRF guard to reject `{blocked}`"
            );
        }
    }
}
