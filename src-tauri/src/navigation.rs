use std::net::{Ipv4Addr, Ipv6Addr};
use std::path::Path;

use serde::{Deserialize, Serialize};
use url::{Host, Url, form_urlencoded};

use crate::security::{
    is_allowed_local_file_url, is_browser_viewable_local_file_path, is_local_pdf_path,
};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "kebab-case")]
pub enum SearchProvider {
    #[default]
    Google,
    Brave,
    #[serde(rename = "duckduckgo")]
    DuckDuckGo,
    Bing,
}

impl SearchProvider {
    pub fn search_origin_host(self) -> &'static str {
        match self {
            Self::Google => "www.google.com",
            Self::Brave => "search.brave.com",
            Self::DuckDuckGo => "duckduckgo.com",
            Self::Bing => "www.bing.com",
        }
    }

    pub fn build_search_url(self, query: &str) -> Url {
        let encoded: String = form_urlencoded::byte_serialize(query.as_bytes()).collect();
        let raw = match self {
            Self::Google => format!("https://www.google.com/search?q={encoded}"),
            Self::Brave => format!("https://search.brave.com/search?q={encoded}"),
            Self::DuckDuckGo => format!("https://duckduckgo.com/?q={encoded}"),
            Self::Bing => format!("https://www.bing.com/search?q={encoded}"),
        };
        Url::parse(&raw).expect("search provider template produces valid HTTPS URL")
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "kebab-case")]
pub enum ConnectionSecurity {
    #[default]
    Neutral,
    Secure,
    Local,
    Insecure,
    TlsError,
    LoadError,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ResolvedInput {
    Url(Url),
    Search { query: String, url: Url },
}

impl ResolvedInput {
    pub fn url(&self) -> &Url {
        match self {
            Self::Url(url) | Self::Search { url, .. } => url,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum AddressParseError {
    Empty,
    UnsupportedScheme(String),
    InvalidUrl(String),
}

impl std::fmt::Display for AddressParseError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Empty => write!(f, "enter a web address or search query"),
            Self::UnsupportedScheme(scheme) => {
                write!(f, "unsupported address scheme `{scheme}:`")
            }
            Self::InvalidUrl(msg) => write!(f, "invalid URL: {msg}"),
        }
    }
}

pub fn parse_address_bar_input(
    raw: &str,
    provider: SearchProvider,
) -> Result<ResolvedInput, AddressParseError> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return Err(AddressParseError::Empty);
    }

    // Any internal whitespace is treated as a search query unless it has an explicit
    // disallowed scheme prefix with no spaces before the colon (e.g. `javascript: alert(1)`).
    if let Some(scheme) = extract_explicit_scheme(trimmed) {
        let lower = scheme.to_ascii_lowercase();
        if lower == "http" || lower == "https" {
            if trimmed.chars().any(char::is_whitespace) {
                return Ok(search_result(trimmed, provider));
            }
            let parsed = Url::parse(trimmed)
                .map_err(|err| AddressParseError::InvalidUrl(err.to_string()))?;
            if parsed.host_str().is_none() {
                return Err(AddressParseError::InvalidUrl(
                    "URL must include a host".to_string(),
                ));
            }
            return Ok(ResolvedInput::Url(parsed));
        }

        if lower == "file" {
            let parsed = Url::parse(trimmed)
                .map_err(|err| AddressParseError::InvalidUrl(err.to_string()))?;
            if is_allowed_local_file_url(&parsed) {
                return Ok(ResolvedInput::Url(parsed));
            }
            return Err(AddressParseError::UnsupportedScheme(lower));
        }

        return Err(AddressParseError::UnsupportedScheme(lower));
    }

    let is_local_abs_path = if cfg!(windows) {
        let bytes = trimmed.as_bytes();
        bytes.len() >= 3
            && bytes[0].is_ascii_alphabetic()
            && bytes[1] == b':'
            && matches!(bytes[2], b'\\' | b'/')
    } else {
        trimmed.starts_with('/')
    };
    if is_local_abs_path {
        let local_path = Path::new(trimmed);
        if is_browser_viewable_local_file_path(local_path) || is_local_pdf_path(local_path) {
            let parsed = Url::from_file_path(trimmed).map_err(|()| {
                AddressParseError::InvalidUrl("invalid local file path".to_string())
            })?;
            return Ok(ResolvedInput::Url(parsed));
        }
    }

    if trimmed.chars().any(char::is_whitespace) {
        return Ok(search_result(trimmed, provider));
    }

    if let Some(local_url) = try_parse_loopback_or_ip(trimmed)? {
        return Ok(ResolvedInput::Url(local_url));
    }

    if let Some(domain_url) = try_parse_bare_public_domain(trimmed) {
        return Ok(ResolvedInput::Url(domain_url));
    }

    Ok(search_result(trimmed, provider))
}

fn search_result(query: &str, provider: SearchProvider) -> ResolvedInput {
    ResolvedInput::Search {
        query: query.to_string(),
        url: provider.build_search_url(query),
    }
}

/// Detects an explicit URI scheme such as `https://`, `http://`, `file://`, `javascript:`,
/// `data:`, `ftp://`, `tauri://`, etc., without misclassifying `localhost:5173`,
/// `127.0.0.1:3000`, `[::1]:5173`, `example.com:8080`, or plain-text colons with spaces.
fn extract_explicit_scheme(input: &str) -> Option<&str> {
    if input.starts_with('[') || input.starts_with("::1") {
        return None;
    }

    let colon_idx = input.find(':')?;
    let prefix = &input[..colon_idx];
    let rest = &input[colon_idx + 1..];

    let mut chars = prefix.chars();
    let first = chars.next()?;
    if !first.is_ascii_alphabetic() {
        return None;
    }
    if !chars.all(|c| c.is_ascii_alphanumeric() || matches!(c, '+' | '-' | '.')) {
        return None;
    }

    // `scheme://...` is always an explicit scheme.
    if rest.starts_with("//") {
        return Some(prefix);
    }

    // `host:port` (e.g. `localhost:5173`, `example.com:8080/path`) is NOT a scheme.
    if starts_with_port_segment(rest) {
        return None;
    }

    // Known non-hierarchical or dangerous schemes without `//` (e.g. `javascript:`, `data:`,
    // `about:`, `mailto:`, `blob:`, `file:`).
    let lower = prefix.to_ascii_lowercase();
    if matches!(
        lower.as_str(),
        "javascript"
            | "data"
            | "file"
            | "blob"
            | "filesystem"
            | "about"
            | "chrome"
            | "nimble"
            | "tauri"
            | "ipc"
            | "asset"
            | "mailto"
            | "tel"
            | "view-source"
            | "vbscript"
            | "ftp"
            | "ftps"
            | "ws"
            | "wss"
            | "http"
            | "https"
    ) {
        return Some(prefix);
    }

    None
}

fn starts_with_port_segment(after_colon: &str) -> bool {
    let port_end = after_colon
        .find(['/', '?', '#'])
        .unwrap_or(after_colon.len());
    let port_part = &after_colon[..port_end];
    !port_part.is_empty()
        && port_part.len() <= 5
        && port_part.bytes().all(|b| b.is_ascii_digit())
        && port_part.parse::<u16>().is_ok()
}

fn split_authority_and_tail(input: &str) -> (&str, &str) {
    let idx = input.find(['/', '?', '#']).unwrap_or(input.len());
    (&input[..idx], &input[idx..])
}

fn try_parse_loopback_or_ip(input: &str) -> Result<Option<Url>, AddressParseError> {
    let (authority, tail) = split_authority_and_tail(input);
    if authority.is_empty() {
        return Ok(None);
    }

    // Bracketed IPv6 literal, e.g. `[::1]:5173/app?a=1` or `[::1]`
    if authority.starts_with('[') {
        let candidate = format!("http://{input}");
        let parsed =
            Url::parse(&candidate).map_err(|err| AddressParseError::InvalidUrl(err.to_string()))?;
        return Ok(Some(parsed));
    }

    // Bare `::1` without brackets
    if authority == "::1" {
        let candidate = format!("http://[::1]{tail}");
        let parsed =
            Url::parse(&candidate).map_err(|err| AddressParseError::InvalidUrl(err.to_string()))?;
        return Ok(Some(parsed));
    }

    // Split optional `:port` from host
    let (host, port_opt) = match authority.rsplit_once(':') {
        Some((h, p)) if !h.contains(':') => {
            if p.is_empty() || !p.bytes().all(|b| b.is_ascii_digit()) || p.parse::<u16>().is_err() {
                return Ok(None);
            }
            (h, Some(p))
        }
        _ => (authority, None),
    };

    let lower_host = host.to_ascii_lowercase();
    let is_localhost = lower_host == "localhost" || lower_host.ends_with(".localhost");
    let is_ipv4 = host.parse::<Ipv4Addr>().is_ok();

    if is_localhost || is_ipv4 {
        let _ = port_opt;
        let candidate = format!("http://{input}");
        let parsed =
            Url::parse(&candidate).map_err(|err| AddressParseError::InvalidUrl(err.to_string()))?;
        return Ok(Some(parsed));
    }

    Ok(None)
}

fn try_parse_bare_public_domain(input: &str) -> Option<Url> {
    let (authority, _tail) = split_authority_and_tail(input);
    if authority.is_empty() || authority.contains('@') {
        return None;
    }

    let host = match authority.rsplit_once(':') {
        Some((h, p)) => {
            if p.is_empty() || !p.bytes().all(|b| b.is_ascii_digit()) || p.parse::<u16>().is_err() {
                return None;
            }
            h
        }
        None => authority,
    };

    if !is_plausible_domain_host(host) {
        return None;
    }

    let candidate = format!("https://{input}");
    let parsed = Url::parse(&candidate).ok()?;
    parsed.host_str()?;
    Some(parsed)
}

fn is_plausible_domain_host(host: &str) -> bool {
    if host.is_empty() || host.starts_with('.') || host.ends_with('.') || !host.contains('.') {
        return false;
    }

    let labels: Vec<&str> = host.split('.').collect();
    if labels.len() < 2 {
        return false;
    }

    for label in &labels {
        if label.is_empty()
            || label.len() > 63
            || label.starts_with('-')
            || label.ends_with('-')
            || !label
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || b == b'-')
        {
            return false;
        }
    }

    let tld = labels.last().copied().unwrap_or("");
    tld.len() >= 2 && tld.bytes().all(|b| b.is_ascii_alphabetic())
}

pub fn is_loopback_url(url: &Url) -> bool {
    match url.host() {
        Some(Host::Domain(domain)) => {
            let lower = domain.to_ascii_lowercase();
            lower == "localhost" || lower.ends_with(".localhost")
        }
        Some(Host::Ipv4(ip)) => ip.is_loopback() || ip == Ipv4Addr::UNSPECIFIED,
        Some(Host::Ipv6(ip)) => ip.is_loopback() || ip == Ipv6Addr::UNSPECIFIED,
        None => false,
    }
}

pub fn classify_url_security(url_str: &str) -> ConnectionSecurity {
    let Ok(url) = Url::parse(url_str) else {
        return ConnectionSecurity::Neutral;
    };

    match url.scheme() {
        "https" => ConnectionSecurity::Secure,
        "http" => {
            if is_loopback_url(&url) {
                ConnectionSecurity::Local
            } else {
                ConnectionSecurity::Insecure
            }
        }
        "file" => ConnectionSecurity::Local,
        _ => ConnectionSecurity::Neutral,
    }
}

pub fn escape_html(input: &str) -> String {
    let mut out = String::with_capacity(input.len());
    for ch in input.chars() {
        match ch {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '"' => out.push_str("&quot;"),
            '\'' => out.push_str("&#39;"),
            _ => out.push(ch),
        }
    }
    out
}

/// Returns `true` when `url` is a public cleartext `http://` URL (excluding loopback,
/// `.local` / `.localhost`, and RFC1918/link-local LAN addresses used for local development).
pub fn is_public_cleartext_http_url(url: &Url) -> bool {
    if url.scheme() != "http" {
        return false;
    }
    match url.host() {
        Some(Host::Domain(domain)) => {
            let lower = domain.trim_end_matches('.').to_ascii_lowercase();
            !(lower == "localhost"
                || lower.ends_with(".localhost")
                || lower.ends_with(".local")
                || lower.ends_with(".internal")
                || lower == "tauri.localhost")
        }
        Some(Host::Ipv4(ip)) => {
            !(ip.is_loopback() || ip.is_private() || ip.is_link_local() || ip.is_unspecified())
        }
        Some(Host::Ipv6(ip)) => {
            !(ip.is_loopback()
                || ip.is_unspecified()
                || (ip.segments()[0] & 0xfe00) == 0xfc00
                || (ip.segments()[0] & 0xffc0) == 0xfe80)
        }
        None => false,
    }
}

/// Upgrades a public cleartext `http://` URL on the default port to `https://`.
/// Returns `None` for non-HTTP URLs, loopback/private LAN hosts, or explicit non-80 ports.
pub fn upgrade_public_http_to_https(url: &Url) -> Option<Url> {
    if !is_public_cleartext_http_url(url) {
        return None;
    }
    if url.port().is_some_and(|p| p != 80) {
        return None;
    }
    let mut upgraded = url.clone();
    upgraded.set_scheme("https").ok()?;
    let _ = upgraded.set_port(None);
    Some(upgraded)
}

fn interstitial_script_csp(script_body: &str) -> String {
    use base64::Engine;
    use sha2::{Digest, Sha256};

    let digest = Sha256::digest(script_body.as_bytes());
    let hash_b64 = base64::engine::general_purpose::STANDARD.encode(digest);
    format!(
        "default-src 'none'; style-src 'unsafe-inline'; script-src 'sha256-{hash_b64}'; base-uri 'none'; form-action 'none'; object-src 'none'"
    )
}

pub fn render_http_fallback_warning_html(http_url: &str, reason: Option<&str>) -> String {
    let safe_uri = escape_html(http_url);
    let detail = reason
        .map(|r| format!("<p class=\"detail\">{}</p>", escape_html(r)))
        .unwrap_or_default();
    const SCRIPT_BODY: &str = r#"(function(){var b=document.getElementById("back-btn");if(b){b.addEventListener("click",function(){history.back();});}})();"#;
    let csp = interstitial_script_csp(SCRIPT_BODY);
    format!(
        r#"<!doctype html>
<html lang="en">
  <head>
    <meta charset="utf-8" />
    <meta name="viewport" content="width=device-width, initial-scale=1" />
    <meta http-equiv="Content-Security-Policy" content="{csp}" />
    <title>Insecure HTTP Connection — Nimble</title>
    <style>
      :root {{
        color-scheme: dark;
        font-family: system-ui, -apple-system, BlinkMacSystemFont, "Segoe UI", sans-serif;
      }}
      * {{ box-sizing: border-box; }}
      html, body {{
        margin: 0;
        min-height: 100vh;
        background: radial-gradient(circle at top, #2c2112 0%, #121318 55%, #0c0e12 100%);
        color: #f4f5f7;
        display: grid;
        place-items: center;
        padding: 72px 24px 32px;
      }}
      .card {{
        width: 100%;
        max-width: 560px;
        border-radius: 20px;
        background: rgba(24, 24, 29, 0.92);
        border: 1px solid rgba(251, 191, 36, 0.42);
        box-shadow: 0 18px 42px rgba(0, 0, 0, 0.45);
        padding: 26px 28px;
      }}
      .badge {{
        display: inline-block;
        font-size: 11px;
        font-weight: 700;
        letter-spacing: 0.08em;
        text-transform: uppercase;
        color: #fde68a;
        background: rgba(245, 158, 11, 0.18);
        border: 1px solid rgba(251, 191, 36, 0.42);
        border-radius: 999px;
        padding: 4px 10px;
        margin-bottom: 14px;
      }}
      h1 {{ margin: 0 0 10px; font-size: 22px; line-height: 1.25; }}
      p {{ margin: 0 0 14px; font-size: 14px; line-height: 1.55; color: #cbd5e1; }}
      .detail {{ font-size: 13px; color: #fde68a; }}
      .uri {{
        font-family: ui-monospace, SFMono-Regular, Menlo, monospace;
        font-size: 12px;
        word-break: break-all;
        color: #fcd34d;
        background: rgba(0, 0, 0, 0.34);
        border: 1px solid rgba(255, 255, 255, 0.1);
        border-radius: 10px;
        padding: 10px 12px;
        margin-bottom: 18px;
      }}
      .actions {{ display: flex; flex-wrap: wrap; gap: 10px; align-items: center; }}
      button, a.fallback {{
        appearance: none;
        display: inline-block;
        text-decoration: none;
        border-radius: 999px;
        padding: 9px 16px;
        font-size: 13px;
        font-weight: 600;
        cursor: pointer;
        border: 1px solid rgba(255, 255, 255, 0.2);
        background: rgba(255, 255, 255, 0.1);
        color: #f6f6f6;
      }}
      button.primary {{
        background: #f6f6f6;
        color: #111318;
        border-color: transparent;
      }}
    </style>
  </head>
  <body>
    <main class="card" role="alert">
      <span class="badge">HTTPS-First · Insecure HTTP Warning</span>
      <h1>This site does not use a secure HTTPS connection</h1>
      <p>
        Data sent over unencrypted HTTP (including passwords, cookies, and messages) can be viewed
        or altered by others on the network.
      </p>
      {detail}
      <div class="uri">{safe_uri}</div>
      <div class="actions">
        <button class="primary" type="button" id="back-btn">Go Back</button>
        <a class="fallback" href="{safe_uri}">Continue to HTTP Site</a>
      </div>
    </main>
    <script id="nimble-interstitial-script">{SCRIPT_BODY}</script>
  </body>
</html>"#
    )
}

pub fn render_tls_error_html(failing_uri: &str, reasons: &[String]) -> String {
    let safe_uri = escape_html(failing_uri);
    let reason_items = if reasons.is_empty() {
        "<li>TLS certificate validation failed against the system trust store.</li>".to_string()
    } else {
        reasons
            .iter()
            .map(|r| format!("<li>{}</li>", escape_html(r)))
            .collect::<Vec<_>>()
            .join("")
    };
    const SCRIPT_BODY: &str = r#"(function(){var b=document.getElementById("back-btn");if(b){b.addEventListener("click",function(){history.back();});}var r=document.getElementById("reload-btn");if(r){r.addEventListener("click",function(){location.reload();});}})();"#;
    let csp = interstitial_script_csp(SCRIPT_BODY);

    format!(
        r#"<!doctype html>
<html lang="en">
  <head>
    <meta charset="utf-8" />
    <meta name="viewport" content="width=device-width, initial-scale=1" />
    <meta http-equiv="Content-Security-Policy" content="{csp}" />
    <title>Certificate Error — Nimble</title>
    <style>
      :root {{
        color-scheme: dark;
        font-family: system-ui, -apple-system, BlinkMacSystemFont, "Segoe UI", sans-serif;
      }}
      * {{ box-sizing: border-box; }}
      html, body {{
        margin: 0;
        min-height: 100vh;
        background: radial-gradient(circle at top, #291519 0%, #121318 55%, #0c0e12 100%);
        color: #f4f5f7;
        display: grid;
        place-items: center;
        padding: 72px 24px 32px;
      }}
      .card {{
        width: 100%;
        max-width: 560px;
        border-radius: 20px;
        background: rgba(24, 24, 29, 0.9);
        border: 1px solid rgba(248, 113, 113, 0.38);
        box-shadow: 0 18px 42px rgba(0, 0, 0, 0.45);
        padding: 26px 28px;
      }}
      .badge {{
        display: inline-block;
        font-size: 11px;
        font-weight: 700;
        letter-spacing: 0.08em;
        text-transform: uppercase;
        color: #fecaca;
        background: rgba(239, 68, 68, 0.2);
        border: 1px solid rgba(248, 113, 113, 0.4);
        border-radius: 999px;
        padding: 4px 10px;
        margin-bottom: 14px;
      }}
      h1 {{
        margin: 0 0 10px;
        font-size: 22px;
        line-height: 1.25;
      }}
      p {{
        margin: 0 0 14px;
        font-size: 14px;
        line-height: 1.55;
        color: #cbd5e1;
      }}
      .uri {{
        font-family: ui-monospace, SFMono-Regular, Menlo, monospace;
        font-size: 12px;
        word-break: break-all;
        color: #fca5a5;
        background: rgba(0, 0, 0, 0.34);
        border: 1px solid rgba(255, 255, 255, 0.1);
        border-radius: 10px;
        padding: 10px 12px;
        margin-bottom: 14px;
      }}
      ul {{
        margin: 0 0 20px;
        padding-left: 18px;
        color: #e2e8f0;
        font-size: 13px;
        line-height: 1.5;
      }}
      .actions {{
        display: flex;
        flex-wrap: wrap;
        gap: 10px;
      }}
      button {{
        appearance: none;
        border-radius: 999px;
        padding: 9px 16px;
        font-size: 13px;
        font-weight: 600;
        cursor: pointer;
        border: 1px solid rgba(255, 255, 255, 0.2);
        background: rgba(255, 255, 255, 0.1);
        color: #f6f6f6;
      }}
      button.primary {{
        background: #f6f6f6;
        color: #111318;
        border-color: transparent;
      }}
      button:hover {{
        filter: brightness(1.08);
      }}
    </style>
  </head>
  <body>
    <main class="card" role="alert">
      <span class="badge">Connection Blocked · TLS Error</span>
      <h1>Your connection is not private</h1>
      <p>
        Nimble blocked this page because its TLS certificate could not be verified by the system
        trust store. Certificate errors cannot be bypassed in Nimble.
      </p>
      <div class="uri">{safe_uri}</div>
      <ul>{reason_items}</ul>
      <div class="actions">
        <button class="primary" type="button" id="back-btn">Go Back</button>
        <button type="button" id="reload-btn">Try Again</button>
      </div>
    </main>
    <script id="nimble-interstitial-script">{SCRIPT_BODY}</script>
  </body>
</html>"#
    )
}

const DNS_PROBLEM_SVG: &str = include_str!("../../src/assets/icons/dns-problem.svg");

const POPULAR_DOMAINS: &[&str] = &[
    "google.com",
    "youtube.com",
    "github.com",
    "facebook.com",
    "instagram.com",
    "wikipedia.org",
    "reddit.com",
    "amazon.com",
    "netflix.com",
    "pinterest.com",
    "linkedin.com",
    "discord.com",
    "twitch.tv",
    "spotify.com",
    "twitter.com",
    "x.com",
    "stackoverflow.com",
    "gmail.com",
    "outlook.com",
    "yahoo.com",
    "bing.com",
    "duckduckgo.com",
    "brave.com",
    "apple.com",
    "microsoft.com",
    "cloudflare.com",
    "notion.so",
    "figma.com",
    "canva.com",
    "vercel.com",
    "netlify.com",
    "npmjs.com",
    "crates.io",
    "docs.rs",
    "rust-lang.org",
    "python.org",
    "mozilla.org",
    "openai.com",
    "chatgpt.com",
    "claude.ai",
    "whatsapp.com",
    "telegram.org",
    "tiktok.com",
    "ebay.com",
    "paypal.com",
    "stripe.com",
    "dropbox.com",
    "zoom.us",
    "slack.com",
    "trello.com",
    "gitlab.com",
    "bitbucket.org",
    "medium.com",
    "substack.com",
    "nytimes.com",
    "bbc.com",
    "cnn.com",
    "imdb.com",
    "steampowered.com",
    "epicgames.com",
    "roblox.com",
    "minecraft.net",
    "archive.org",
    "archlinux.org",
    "ubuntu.com",
    "tauri.app",
    "messenger.com",
    "shopee.ph",
    "lazada.com.ph",
    "bilibili.com",
    "myanimelist.net",
    "anilist.co",
    "crunchyroll.com",
    "mangadex.org",
    "soundcloud.com",
    "codepen.io",
    "huggingface.co",
    "kaggle.com",
    "coursera.org",
    "udemy.com",
];

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SuggestedDomain {
    pub display_host: String,
    pub url: String,
}

fn damerau_levenshtein(a: &str, b: &str) -> usize {
    let a_chars: Vec<char> = a.chars().collect();
    let b_chars: Vec<char> = b.chars().collect();
    let m = a_chars.len();
    let n = b_chars.len();
    if m == 0 {
        return n;
    }
    if n == 0 {
        return m;
    }
    let mut dp = vec![vec![0usize; n + 1]; m + 1];
    for (i, row) in dp.iter_mut().enumerate().take(m + 1) {
        row[0] = i;
    }
    for (j, cell) in dp[0].iter_mut().enumerate().take(n + 1) {
        *cell = j;
    }
    for i in 1..=m {
        for j in 1..=n {
            let cost = usize::from(a_chars[i - 1] != b_chars[j - 1]);
            let mut best = (dp[i - 1][j] + 1)
                .min(dp[i][j - 1] + 1)
                .min(dp[i - 1][j - 1] + cost);
            if i > 1
                && j > 1
                && a_chars[i - 1] == b_chars[j - 2]
                && a_chars[i - 2] == b_chars[j - 1]
            {
                best = best.min(dp[i - 2][j - 2] + 1);
            }
            dp[i][j] = best;
        }
    }
    dp[m][n]
}

fn is_anagram(a: &str, b: &str) -> bool {
    if a.len() != b.len() {
        return false;
    }
    let mut ca: Vec<char> = a.chars().collect();
    let mut cb: Vec<char> = b.chars().collect();
    ca.sort_unstable();
    cb.sort_unstable();
    ca == cb
}

fn registrable_parts(host: &str) -> (String, String) {
    let clean = host.trim().trim_end_matches('.').to_ascii_lowercase();
    let stripped = clean.strip_prefix("www.").unwrap_or(&clean);
    let labels: Vec<&str> = stripped.split('.').collect();
    if labels.len() >= 2 {
        // Use the primary domain label before the TLD (handles e.g. ph.pinterest.com -> pinterest).
        let primary_idx = if labels.len() >= 3
            && labels[labels.len() - 1].len() == 2
            && labels[labels.len() - 2].len() <= 3
        {
            labels.len() - 3
        } else {
            labels.len() - 2
        };
        (labels[primary_idx].to_string(), stripped.to_string())
    } else {
        (stripped.to_string(), stripped.to_string())
    }
}

fn format_suggested_host(host: &str) -> String {
    let mut chars = host.chars();
    match chars.next() {
        Some(first) => format!("{}{}", first.to_ascii_uppercase(), chars.as_str()),
        None => host.to_string(),
    }
}

/// Suggests the closest matching domain (from popular sites + user's history/quick-sites)
/// for a typoed or unreachable host such as `https://guthib.org/` -> `Github.com`.
pub fn suggest_closest_domain(
    failing_uri: &str,
    extra_hosts: &[String],
) -> Option<SuggestedDomain> {
    let parsed = Url::parse(failing_uri).ok()?;
    let host = parsed.host_str()?.to_ascii_lowercase();
    if is_loopback_url(&parsed)
        || host.parse::<Ipv4Addr>().is_ok()
        || host.parse::<Ipv6Addr>().is_ok()
    {
        return None;
    }
    let (query_sld, query_full) = registrable_parts(&host);
    if query_sld.len() < 3 {
        return None;
    }

    let mut candidates: Vec<(String, bool)> =
        Vec::with_capacity(POPULAR_DOMAINS.len() + extra_hosts.len());
    for &domain in POPULAR_DOMAINS {
        candidates.push((domain.to_string(), true));
    }
    for extra in extra_hosts {
        let trimmed = extra.trim().to_ascii_lowercase();
        let trimmed = trimmed.strip_prefix("www.").unwrap_or(&trimmed);
        if trimmed.contains('.')
            && !trimmed.eq_ignore_ascii_case(&query_full)
            && !candidates.iter().any(|(c, _)| c == trimmed)
        {
            candidates.push((trimmed.to_string(), false));
        }
    }

    let mut best: Option<(i32, String)> = None;
    for (candidate_host, is_popular) in candidates {
        let (cand_sld, cand_full) = registrable_parts(&candidate_host);
        if cand_full == query_full || cand_sld.len() < 3 {
            continue;
        }
        let sld_dist = damerau_levenshtein(&query_sld, &cand_sld);
        let max_len = query_sld.len().max(cand_sld.len());
        let anagram = is_anagram(&query_sld, &cand_sld);

        // Allow:
        // - exact SLD match with different TLD (e.g. github.org -> github.com)
        // - edit distance 1 for len >= 4
        // - edit distance 2 for len >= 5 (or anagram swap like guthib -> github)
        // - edit distance 3 for len >= 9
        let allowed = if sld_dist == 0 {
            true
        } else if sld_dist == 1 {
            max_len >= 4
        } else if sld_dist == 2 {
            max_len >= 5 && (anagram || query_sld.as_bytes().first() == cand_sld.as_bytes().first())
        } else if sld_dist == 3 {
            max_len >= 9 && query_sld.as_bytes().first() == cand_sld.as_bytes().first()
        } else {
            false
        };

        if !allowed {
            continue;
        }

        let full_dist = damerau_levenshtein(&query_full, &cand_full);
        let first_char_penalty =
            i32::from(query_sld.as_bytes().first() != cand_sld.as_bytes().first()) * 15;
        let anagram_bonus = if anagram && sld_dist > 0 { -12 } else { 0 };
        let popular_bonus = if is_popular { -4 } else { 0 };
        let score = (sld_dist as i32) * 30
            + (full_dist as i32) * 4
            + first_char_penalty
            + anagram_bonus
            + popular_bonus;

        if best
            .as_ref()
            .is_none_or(|(best_score, _)| score < *best_score)
        {
            best = Some((score, cand_full));
        }
    }

    let (_, best_host) = best?;
    let mut suggested_url = format!("https://{best_host}");
    if parsed.path() != "/" && !parsed.path().is_empty() {
        suggested_url.push_str(parsed.path());
    } else {
        suggested_url.push('/');
    }
    if let Some(q) = parsed.query() {
        suggested_url.push('?');
        suggested_url.push_str(q);
    }

    Some(SuggestedDomain {
        display_host: format_suggested_host(&best_host),
        url: suggested_url,
    })
}

struct LoadErrorPresentation {
    heading: &'static str,
    description_html: String,
    code: &'static str,
    is_dns_error: bool,
}

fn classify_load_error(failing_uri: &str, detail: &str) -> LoadErrorPresentation {
    let lower = detail.to_ascii_lowercase();
    let host = Url::parse(failing_uri)
        .ok()
        .and_then(|u| u.host_str().map(str::to_string))
        .filter(|h| !h.is_empty())
        .unwrap_or_else(|| failing_uri.to_string());
    let safe_host = escape_html(&host);

    if lower.contains("name or service not known")
        || lower.contains("temporary failure in name resolution")
        || lower.contains("cannot resolve hostname")
        || lower.contains("error resolving")
        || lower.contains("dns")
        || lower.contains("host not found")
        || lower.contains("no address associated")
    {
        return LoadErrorPresentation {
            heading: "This site can\u{2019}t be reached",
            description_html: format!(
                "<strong>{safe_host}</strong>\u{2019}s DNS address could not be found. Diagnosing the problem."
            ),
            code: "DNS_PROBE_POSSIBLE",
            is_dns_error: true,
        };
    }

    if lower.contains("connection refused") || lower.contains("could not connect") {
        return LoadErrorPresentation {
            heading: "This site can\u{2019}t be reached",
            description_html: format!("<strong>{safe_host}</strong> refused to connect."),
            code: "ERR_CONNECTION_REFUSED",
            is_dns_error: false,
        };
    }

    if lower.contains("timed out") || lower.contains("timeout") {
        return LoadErrorPresentation {
            heading: "This site can\u{2019}t be reached",
            description_html: format!("<strong>{safe_host}</strong> took too long to respond."),
            code: "ERR_CONNECTION_TIMED_OUT",
            is_dns_error: false,
        };
    }

    if lower.contains("network is unreachable")
        || lower.contains("no internet")
        || lower.contains("offline")
        || lower.contains("disconnected")
    {
        return LoadErrorPresentation {
            heading: "No internet",
            description_html:
                "Check your network connection, cables, modem, or router and try again.".to_string(),
            code: "ERR_INTERNET_DISCONNECTED",
            is_dns_error: false,
        };
    }

    if lower.contains("renderer process exited") || lower.contains("crashed") {
        return LoadErrorPresentation {
            heading: "Aw, Snap!",
            description_html: "Something went wrong while displaying this webpage.".to_string(),
            code: "RESULT_CODE_CRASHED",
            is_dns_error: false,
        };
    }

    LoadErrorPresentation {
        heading: "This site can\u{2019}t be reached",
        description_html: format!("<strong>{safe_host}</strong> could not be loaded right now."),
        code: "ERR_FAILED",
        is_dns_error: true,
    }
}

pub fn render_load_error_html(failing_uri: &str, detail: &str) -> String {
    render_load_error_html_with_hosts(failing_uri, detail, &[], true)
}

pub fn render_load_error_html_with_hosts(
    failing_uri: &str,
    detail: &str,
    extra_hosts: &[String],
    dark_theme: bool,
) -> String {
    let safe_uri = escape_html(failing_uri);
    let safe_detail = escape_html(detail);
    let presentation = classify_load_error(failing_uri, detail);
    let suggestion = if presentation.is_dns_error {
        suggest_closest_domain(failing_uri, extra_hosts)
    } else {
        None
    };

    let suggestion_html = match suggestion {
        Some(s) => {
            let safe_href = escape_html(&s.url);
            let safe_label = escape_html(&s.display_host);
            format!(
                r#"<div class="suggestion-row">
        <span>Did you mean </span><a class="suggestion-link" href="{safe_href}">{safe_label}</a><span>?</span>
      </div>"#
            )
        }
        None => String::new(),
    };

    let inline_svg = DNS_PROBLEM_SVG
        .replace("fill=\"#000\"", "fill=\"currentColor\"")
        .replace(
            ".squirrel-mark { fill: #fff; }",
            ".squirrel-mark { fill: currentColor; }",
        )
        .replace("#light:target ~ .squirrel-mark { fill: #000; }", "")
        .replace("#dark:target ~ .squirrel-mark { fill: #fff; }", "");

    let page_title = Url::parse(failing_uri)
        .ok()
        .and_then(|u| u.host_str().map(str::to_string))
        .filter(|h| !h.is_empty())
        .unwrap_or_else(|| "Unable to Load Page".to_string());
    let safe_title = escape_html(&page_title);

    let theme_attr = if dark_theme { "dark" } else { "light" };

    const NAV_ERR_SCRIPT: &str = r#"(function(){var detailsBtn=document.getElementById("details-btn");var detailsBox=document.getElementById("details-box");var backBtn=document.getElementById("back-btn");var reloadBtn=document.getElementById("reload-btn");if(backBtn&&window.history&&window.history.length>1){backBtn.hidden=false;}if(backBtn){backBtn.addEventListener("click",function(){history.back();});}if(reloadBtn){reloadBtn.addEventListener("click",function(){location.reload();});}if(detailsBtn&&detailsBox){detailsBtn.addEventListener("click",function(){var next=detailsBox.hidden;detailsBox.hidden=!next;detailsBtn.textContent=next?"Hide details":"Details";detailsBtn.setAttribute("aria-expanded",String(next));});}})();"#;
    let nav_err_csp = interstitial_script_csp(NAV_ERR_SCRIPT);

    format!(
        r#"<!doctype html>
<html lang="en" data-theme="{theme_attr}">
  <head>
    <meta charset="utf-8" />
    <meta name="viewport" content="width=device-width, initial-scale=1" />
    <meta http-equiv="Content-Security-Policy" content="{nav_err_csp}" />
    <title>{safe_title}</title>
    <style>
      :root {{
        color-scheme: {theme_attr};
        --bg: #202124;
        --text-primary: #e8eaed;
        --text-secondary: #9aa0a6;
        --text-muted: #80868b;
        --icon-color: #9aa0a6;
        --accent: #a8c7fa;
        --accent-text: #062e6f;
        --accent-hover: #c2d7fa;
        --btn-subtle-bg: transparent;
        --btn-subtle-border: rgba(255, 255, 255, 0.22);
        --btn-subtle-text: #a8c7fa;
        --btn-subtle-hover: rgba(168, 199, 250, 0.1);
        --surface: rgba(255, 255, 255, 0.05);
        --border: rgba(255, 255, 255, 0.12);
        font-family: "DM Sans", system-ui, -apple-system, BlinkMacSystemFont, "Segoe UI", Roboto, sans-serif;
      }}
      html[data-theme="light"] {{
        --bg: #ffffff;
        --text-primary: #202124;
        --text-secondary: #5f6368;
        --text-muted: #70757a;
        --icon-color: #5f6368;
        --accent: #1a73e8;
        --accent-text: #ffffff;
        --accent-hover: #1765cc;
        --btn-subtle-border: rgba(32, 33, 36, 0.2);
        --btn-subtle-text: #1a73e8;
        --btn-subtle-hover: rgba(26, 115, 232, 0.08);
        --surface: rgba(32, 33, 36, 0.04);
        --border: rgba(32, 33, 36, 0.12);
      }}
      * {{ box-sizing: border-box; }}
      html, body {{
        margin: 0;
        min-height: 100vh;
        background: var(--bg);
        color: var(--text-primary);
      }}
      .interstitial {{
        width: 100%;
        max-width: 600px;
        margin: 0 auto;
        padding: 14vh 28px 56px;
      }}
      .error-icon {{
        width: 104px;
        height: 104px;
        color: var(--icon-color);
        margin-bottom: 8px;
      }}
      .error-icon svg {{
        width: 100%;
        height: 100%;
        display: block;
      }}
      h1 {{
        margin: 0 0 14px;
        font-size: 24px;
        font-weight: 500;
        line-height: 1.3;
        letter-spacing: -0.01em;
        color: var(--text-primary);
      }}
      .description {{
        margin: 0;
        font-size: 15px;
        line-height: 1.55;
        color: var(--text-secondary);
      }}
      .description strong {{
        color: var(--text-primary);
        font-weight: 600;
      }}
      .suggestion-row {{
        margin-top: 16px;
        padding: 11px 14px;
        border-radius: 10px;
        background: var(--surface);
        border: 1px solid var(--border);
        font-size: 14.5px;
        line-height: 1.45;
        color: var(--text-primary);
      }}
      .suggestion-link {{
        color: var(--accent);
        font-weight: 600;
        text-decoration: none;
        border-bottom: 1px solid transparent;
      }}
      .suggestion-link:hover {{
        text-decoration: underline;
      }}
      .error-code {{
        margin-top: 18px;
        font-size: 12px;
        font-weight: 500;
        letter-spacing: 0.04em;
        color: var(--text-muted);
        text-transform: uppercase;
      }}
      .actions {{
        margin-top: 44px;
        display: flex;
        align-items: center;
        justify-content: space-between;
        gap: 12px;
        flex-wrap: wrap;
      }}
      .actions-left {{
        display: flex;
        align-items: center;
        gap: 10px;
      }}
      button {{
        appearance: none;
        border-radius: 999px;
        padding: 8px 20px;
        font-size: 13.5px;
        font-weight: 500;
        font-family: inherit;
        cursor: pointer;
        border: 1px solid var(--btn-subtle-border);
        background: var(--btn-subtle-bg);
        color: var(--btn-subtle-text);
        transition: background-color 140ms ease, filter 140ms ease;
      }}
      button:hover {{
        background: var(--btn-subtle-hover);
      }}
      button.primary {{
        background: var(--accent);
        color: var(--accent-text);
        border-color: transparent;
        padding: 9px 24px;
      }}
      button.primary:hover {{
        background: var(--accent-hover);
      }}
      .details-box {{
        margin-top: 24px;
        padding: 14px 16px;
        border-radius: 10px;
        background: var(--surface);
        border: 1px solid var(--border);
        font-size: 13px;
        line-height: 1.55;
        color: var(--text-secondary);
      }}
      .details-box[hidden] {{
        display: none;
      }}
      .details-uri {{
        font-family: ui-monospace, SFMono-Regular, Menlo, Consolas, monospace;
        font-size: 12px;
        word-break: break-all;
        color: var(--text-primary);
        margin-bottom: 8px;
      }}
    </style>
  </head>
  <body>
    <main class="interstitial" role="alert">
      <div class="error-icon" aria-hidden="true">{inline_svg}</div>
      <h1>{heading}</h1>
      <p class="description">{description_html}</p>
      {suggestion_html}
      <div class="error-code">{code}</div>
      <div class="actions">
        <div class="actions-left">
          <button type="button" id="details-btn" aria-expanded="false">Details</button>
          <button type="button" id="back-btn" hidden>Go back</button>
        </div>
        <button class="primary" type="button" id="reload-btn">Reload</button>
      </div>
      <div class="details-box" id="details-box" hidden>
        <div class="details-uri">{safe_uri}</div>
        <div>{safe_detail}</div>
      </div>
    </main>
    <script id="nimble-interstitial-script">{NAV_ERR_SCRIPT}</script>
  </body>
</html>"#,
        heading = presentation.heading,
        description_html = presentation.description_html,
        code = presentation.code,
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn preserves_explicit_http_and_https_schemes_ports_paths_and_queries() {
        let https = parse_address_bar_input(
            "https://example.com:8443/docs/page?q=rust+tauri&v=2#intro",
            SearchProvider::Google,
        )
        .unwrap();
        assert_eq!(
            https,
            ResolvedInput::Url(
                Url::parse("https://example.com:8443/docs/page?q=rust+tauri&v=2#intro").unwrap()
            )
        );

        let http =
            parse_address_bar_input("http://example.com/status?check=1", SearchProvider::Google)
                .unwrap();
        assert_eq!(
            http,
            ResolvedInput::Url(Url::parse("http://example.com/status?check=1").unwrap())
        );
    }

    #[test]
    fn treats_bare_public_domains_as_https_and_preserves_paths_and_queries() {
        let basic = parse_address_bar_input("example.com", SearchProvider::Google).unwrap();
        assert_eq!(
            basic,
            ResolvedInput::Url(Url::parse("https://example.com/").unwrap())
        );

        let with_path = parse_address_bar_input(
            "docs.rs/tauri/latest/tauri/?search=webview#top",
            SearchProvider::Google,
        )
        .unwrap();
        assert_eq!(
            with_path,
            ResolvedInput::Url(
                Url::parse("https://docs.rs/tauri/latest/tauri/?search=webview#top").unwrap()
            )
        );

        let with_port =
            parse_address_bar_input("expired.badssl.com:443/test", SearchProvider::Google).unwrap();
        assert_eq!(
            with_port,
            ResolvedInput::Url(Url::parse("https://expired.badssl.com:443/test").unwrap())
        );
    }

    #[test]
    fn treats_loopback_addresses_as_local_http_with_ports_and_paths() {
        let localhost =
            parse_address_bar_input("localhost:5173/app?hot=1", SearchProvider::Google).unwrap();
        assert_eq!(
            localhost,
            ResolvedInput::Url(Url::parse("http://localhost:5173/app?hot=1").unwrap())
        );

        let ipv4 =
            parse_address_bar_input("127.0.0.1:3000/api/health", SearchProvider::Google).unwrap();
        assert_eq!(
            ipv4,
            ResolvedInput::Url(Url::parse("http://127.0.0.1:3000/api/health").unwrap())
        );

        let ipv6 =
            parse_address_bar_input("[::1]:5173/dev?mode=watch", SearchProvider::Google).unwrap();
        assert_eq!(
            ipv6,
            ResolvedInput::Url(Url::parse("http://[::1]:5173/dev?mode=watch").unwrap())
        );

        let bare_localhost = parse_address_bar_input("localhost", SearchProvider::Google).unwrap();
        assert_eq!(
            bare_localhost,
            ResolvedInput::Url(Url::parse("http://localhost/").unwrap())
        );
    }

    #[test]
    fn encodes_plain_text_queries_for_google_and_brave() {
        assert_eq!(SearchProvider::default(), SearchProvider::Google);
        assert_eq!(
            serde_json::to_string(&SearchProvider::Google).unwrap(),
            "\"google\""
        );
        assert_eq!(
            serde_json::to_string(&SearchProvider::Brave).unwrap(),
            "\"brave\""
        );

        let google =
            parse_address_bar_input("webkitgtk 4.1 & tauri=2?", SearchProvider::Google).unwrap();
        assert_eq!(
            google.url().as_str(),
            "https://www.google.com/search?q=webkitgtk+4.1+%26+tauri%3D2%3F"
        );

        let brave = parse_address_bar_input("arch linux hyprland", SearchProvider::Brave).unwrap();
        assert_eq!(
            brave.url().as_str(),
            "https://search.brave.com/search?q=arch+linux+hyprland"
        );

        let ddg = parse_address_bar_input("nimble browser", SearchProvider::DuckDuckGo).unwrap();
        assert_eq!(
            ddg.url().as_str(),
            "https://duckduckgo.com/?q=nimble+browser"
        );

        let bing = parse_address_bar_input("nimble browser", SearchProvider::Bing).unwrap();
        assert_eq!(
            bing.url().as_str(),
            "https://www.bing.com/search?q=nimble+browser"
        );

        let single_word = parse_address_bar_input("nimble", SearchProvider::Google).unwrap();
        assert_eq!(
            single_word.url().as_str(),
            "https://www.google.com/search?q=nimble"
        );

        // Numeric suffix like `v2.0` should be searched, not treated as a domain.
        let version_str = parse_address_bar_input("v2.0", SearchProvider::Google).unwrap();
        assert_eq!(
            version_str.url().as_str(),
            "https://www.google.com/search?q=v2.0"
        );
    }

    #[test]
    fn rejects_unsupported_and_unsafe_schemes() {
        for bad in [
            "javascript:alert(1)",
            "file:///etc/passwd",
            "data:text/html,<h1>hi</h1>",
            "data:image/svg+xml,<svg onload=alert(1)>",
            "filesystem:https://example.com/temporary/a.txt",
            "ftp://example.com/file.zip",
            "tauri://localhost/index.html",
            "nimble://settings",
            "ipc://localhost/invoke",
            "asset://localhost/secret",
            "about:blank",
            "chrome://settings",
        ] {
            let err = parse_address_bar_input(bad, SearchProvider::Google)
                .expect_err(&format!("expected `{bad}` to be rejected"));
            assert!(
                matches!(err, AddressParseError::UnsupportedScheme(_)),
                "unexpected error for `{bad}`: {err:?}"
            );
        }

        assert_eq!(
            parse_address_bar_input("   ", SearchProvider::Google),
            Err(AddressParseError::Empty)
        );
    }

    #[test]
    fn classifies_secure_local_and_insecure_urls() {
        assert_eq!(
            classify_url_security("https://example.com/"),
            ConnectionSecurity::Secure
        );
        assert_eq!(
            classify_url_security("http://localhost:5173/"),
            ConnectionSecurity::Local
        );
        assert_eq!(
            classify_url_security("http://127.0.0.1:3000/"),
            ConnectionSecurity::Local
        );
        assert_eq!(
            classify_url_security("http://[::1]:5173/"),
            ConnectionSecurity::Local
        );
        assert_eq!(
            classify_url_security("http://example.com/"),
            ConnectionSecurity::Insecure
        );
        let (sample_file_url, bare_path_input, expected_bare_url) = if cfg!(windows) {
            (
                "file:///C:/Users/user/project/index.html",
                r"C:\Users\user\My Project\demo.htm",
                "file:///C:/Users/user/My%20Project/demo.htm",
            )
        } else {
            (
                "file:///home/user/project/index.html",
                "/home/user/My Project/demo.htm",
                "file:///home/user/My%20Project/demo.htm",
            )
        };
        assert_eq!(
            classify_url_security(sample_file_url),
            ConnectionSecurity::Local
        );

        let local_html = parse_address_bar_input(sample_file_url, SearchProvider::Google).unwrap();
        assert_eq!(local_html.url().as_str(), sample_file_url);

        let bare_html_path =
            parse_address_bar_input(bare_path_input, SearchProvider::Google).unwrap();
        assert_eq!(bare_html_path.url().as_str(), expected_bare_url);
    }

    #[test]
    fn escapes_html_in_local_error_views() {
        let html = render_tls_error_html(
            "https://bad.test/?a=<script>",
            &["Expired <cert>".to_string()],
        );
        assert!(!html.contains("<script>"));
        assert!(html.contains("&lt;script&gt;"));
        assert!(html.contains("Your connection is not private"));
        assert!(html.contains("Expired &lt;cert&gt;"));
        assert!(html.contains("cannot be bypassed"));
        assert!(!html.to_ascii_lowercase().contains("proceed anyway"));

        // HTTPS-first classification, upgrade, and HTTP fallback warning interstitial
        assert!(is_public_cleartext_http_url(
            &Url::parse("http://example.com/login").unwrap()
        ));
        assert!(!is_public_cleartext_http_url(
            &Url::parse("https://example.com/login").unwrap()
        ));
        assert!(!is_public_cleartext_http_url(
            &Url::parse("http://localhost:5173/").unwrap()
        ));
        assert!(!is_public_cleartext_http_url(
            &Url::parse("http://127.0.0.1:8080/").unwrap()
        ));
        assert!(!is_public_cleartext_http_url(
            &Url::parse("http://192.168.1.50/admin").unwrap()
        ));
        assert!(!is_public_cleartext_http_url(
            &Url::parse("http://printer.local/").unwrap()
        ));

        assert_eq!(
            upgrade_public_http_to_https(&Url::parse("http://example.com/a?b=1").unwrap())
                .map(|u| u.to_string()),
            Some("https://example.com/a?b=1".to_string())
        );
        assert_eq!(
            upgrade_public_http_to_https(&Url::parse("http://example.com:8080/a").unwrap()),
            None
        );
        assert_eq!(
            upgrade_public_http_to_https(&Url::parse("http://127.0.0.1:3000/").unwrap()),
            None
        );

        let warn_html = render_http_fallback_warning_html(
            "http://example.com/test?a=<script>",
            Some("HTTPS connection failed: <timeout>"),
        );
        assert!(warn_html.contains("HTTPS-First"));
        assert!(warn_html.contains("Continue to HTTP Site"));
        assert!(warn_html.contains("&lt;script&gt;"));
        assert!(warn_html.contains("&lt;timeout&gt;"));
        assert!(!warn_html.contains("<script>"));
    }

    #[test]
    fn suggests_closest_domain_for_typos_and_renders_brave_style_dns_page() {
        let github = suggest_closest_domain("https://guthib.org/", &[]).expect("github match");
        assert_eq!(github.display_host, "Github.com");
        assert_eq!(github.url, "https://github.com/");

        let google =
            suggest_closest_domain("https://gogle.com/search?q=hi", &[]).expect("google match");
        assert_eq!(google.display_host, "Google.com");
        assert_eq!(google.url, "https://google.com/search?q=hi");

        let pinterest =
            suggest_closest_domain("https://pintrest.com/", &[]).expect("pinterest match");
        assert_eq!(pinterest.display_host, "Pinterest.com");

        let from_history =
            suggest_closest_domain("https://myprojct.dev/", &["myproject.dev".to_string()])
                .expect("history host match");
        assert_eq!(from_history.display_host, "Myproject.dev");

        assert_eq!(
            suggest_closest_domain("https://zzzzxq99999.invalid/", &[]),
            None
        );

        let html = render_load_error_html(
            "https://guthib.org/",
            "Error resolving \"guthib.org\": Name or service not known",
        );
        assert!(html.contains("data-theme=\"dark\""));
        assert!(html.contains("This site can\u{2019}t be reached"));
        assert!(html.contains("DNS_PROBE_POSSIBLE"));
        assert!(html.contains("Did you mean"));
        assert!(html.contains("Github.com"));
        assert!(html.contains("https://github.com/"));
        assert!(html.contains("Nimble squirrel with a question mark"));

        let light_html = render_load_error_html_with_hosts(
            "https://guthib.org/",
            "Error resolving \"guthib.org\": Name or service not known",
            &[],
            false,
        );
        assert!(light_html.contains("data-theme=\"light\""));
    }
}
