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
            | "about"
            | "chrome"
            | "tauri"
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

    format!(
        r#"<!doctype html>
<html lang="en">
  <head>
    <meta charset="utf-8" />
    <meta name="viewport" content="width=device-width, initial-scale=1" />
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
        trust store. Certificate errors are never bypassed automatically.
      </p>
      <div class="uri">{safe_uri}</div>
      <ul>{reason_items}</ul>
      <div class="actions">
        <button class="primary" type="button" onclick="history.back()">Go Back</button>
        <button type="button" onclick="location.reload()">Try Again</button>
      </div>
    </main>
  </body>
</html>"#
    )
}

pub fn render_load_error_html(failing_uri: &str, detail: &str) -> String {
    let safe_uri = escape_html(failing_uri);
    let safe_detail = escape_html(detail);

    format!(
        r#"<!doctype html>
<html lang="en">
  <head>
    <meta charset="utf-8" />
    <meta name="viewport" content="width=device-width, initial-scale=1" />
    <title>Unable to Load Page — Nimble</title>
    <style>
      :root {{
        color-scheme: dark;
        font-family: system-ui, -apple-system, BlinkMacSystemFont, "Segoe UI", sans-serif;
      }}
      * {{ box-sizing: border-box; }}
      html, body {{
        margin: 0;
        min-height: 100vh;
        background: #0f1217;
        color: #f4f5f7;
        display: grid;
        place-items: center;
        padding: 72px 24px 32px;
      }}
      .card {{
        width: 100%;
        max-width: 540px;
        border-radius: 20px;
        background: rgba(24, 27, 34, 0.92);
        border: 1px solid rgba(255, 255, 255, 0.14);
        box-shadow: 0 18px 42px rgba(0, 0, 0, 0.42);
        padding: 26px 28px;
      }}
      .badge {{
        display: inline-block;
        font-size: 11px;
        font-weight: 700;
        letter-spacing: 0.08em;
        text-transform: uppercase;
        color: #cbd5e1;
        background: rgba(255, 255, 255, 0.08);
        border: 1px solid rgba(255, 255, 255, 0.16);
        border-radius: 999px;
        padding: 4px 10px;
        margin-bottom: 14px;
      }}
      h1 {{
        margin: 0 0 10px;
        font-size: 21px;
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
        color: #e2e8f0;
        background: rgba(0, 0, 0, 0.3);
        border: 1px solid rgba(255, 255, 255, 0.1);
        border-radius: 10px;
        padding: 10px 12px;
        margin-bottom: 14px;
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
    </style>
  </head>
  <body>
    <main class="card" role="alert">
      <span class="badge">Navigation Error</span>
      <h1>Nimble couldn&rsquo;t open this page</h1>
      <div class="uri">{safe_uri}</div>
      <p>{safe_detail}</p>
      <div class="actions">
        <button class="primary" type="button" onclick="location.reload()">Try Again</button>
        <button type="button" onclick="history.back()">Go Back</button>
      </div>
    </main>
  </body>
</html>"#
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
            "ftp://example.com/file.zip",
            "tauri://localhost/index.html",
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
    }
}
