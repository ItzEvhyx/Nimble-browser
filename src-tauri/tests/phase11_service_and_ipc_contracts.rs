//! Phase 11 offline service contract tests against Nimble's disposable loopback
//! browser-hosted page server (`LoopbackFixtureServer`) and cross-crate IPC/URL
//! validation boundaries.
//!
//! Scope & boundaries:
//! - Runs completely offline against ephemeral `127.0.0.1:0` loopback sockets.
//! - Nimble Browser has no account/sync backend in this build (verified in Phase 7
//!   and `docs/network-inventory.md`), so no sync service endpoints exist to test.
//! - These local contract tests verify expected HTTP headers, allowed responses,
//!   and fail-closed rejections; they do not substitute for an external web-service
//!   assessment (e.g., OWASP ZAP / Burp against hosted infrastructure).

use std::collections::HashMap;
use std::io::{Read, Write};
use std::net::TcpStream;
use std::sync::Arc;
use std::thread;

use nimble_lib::fixture::LoopbackFixtureServer;
use nimble_lib::ipc_validation::{
    MAX_ADDRESS_INPUT_BYTES, MAX_AUTH_IPC_BYTES, MAX_SHIELDS_IPC_BYTES, MAX_SPELL_IPC_BYTES,
    ValidatedShieldsMsg, ValidatedSpellMsg, parse_hostile_auth_ipc, parse_hostile_shields_ipc,
    parse_hostile_spell_ipc, parse_hostile_zoom_ipc, validate_ipc_text_bound,
};
use nimble_lib::security::{
    is_allowed_top_level_web_navigation, is_internal_browser_url,
    is_web_navigation_to_internal_fixture, validate_public_https_remote_url,
};

struct RawHttpResponse {
    status_line: String,
    headers: HashMap<String, String>,
    body: Vec<u8>,
}

fn http_get_raw(addr: &str, path: &str) -> RawHttpResponse {
    let mut stream = TcpStream::connect(addr).expect("connect to loopback fixture server");
    let req = format!("GET {path} HTTP/1.1\r\nHost: {addr}\r\nConnection: close\r\n\r\n");
    stream.write_all(req.as_bytes()).expect("write request");
    let mut buf = Vec::new();
    stream.read_to_end(&mut buf).expect("read response");

    let split = buf
        .windows(4)
        .position(|w| w == b"\r\n\r\n")
        .expect("HTTP header/body delimiter");
    let head = std::str::from_utf8(&buf[..split]).expect("UTF-8 HTTP headers");
    let mut lines = head.split("\r\n");
    let status_line = lines.next().expect("status line").to_string();
    let mut headers = HashMap::new();
    for line in lines {
        if let Some((k, v)) = line.split_once(':') {
            headers.insert(k.trim().to_ascii_lowercase(), v.trim().to_string());
        }
    }
    let body = buf[split + 4..].to_vec();
    RawHttpResponse {
        status_line,
        headers,
        body,
    }
}

#[test]
fn loopback_browser_hosted_pages_headers_and_content_contracts() {
    let fixture = LoopbackFixtureServer::start().expect("start disposable loopback fixture");
    let base_url = fixture.url();
    let addr = base_url
        .trim_start_matches("http://")
        .trim_end_matches('/')
        .to_string();

    // 1. `/new-tab`: strict CSP, X-Frame-Options: DENY, nosniff, CORP same-origin, external script only.
    let new_tab = http_get_raw(&addr, "/new-tab");
    assert_eq!(new_tab.status_line, "HTTP/1.1 200 OK");
    assert_eq!(
        new_tab.headers.get("content-type").map(String::as_str),
        Some("text/html; charset=utf-8")
    );
    assert_eq!(
        new_tab.headers.get("x-frame-options").map(String::as_str),
        Some("DENY")
    );
    assert_eq!(
        new_tab
            .headers
            .get("x-content-type-options")
            .map(String::as_str),
        Some("nosniff")
    );
    assert_eq!(
        new_tab
            .headers
            .get("cross-origin-resource-policy")
            .map(String::as_str),
        Some("same-origin")
    );
    assert_eq!(
        new_tab.headers.get("cache-control").map(String::as_str),
        Some("no-store")
    );
    let csp = new_tab
        .headers
        .get("content-security-policy")
        .expect("CSP header on /new-tab");
    for directive in [
        "default-src 'none'",
        "script-src 'self'",
        "img-src 'self'",
        "frame-ancestors 'none'",
        "base-uri 'none'",
        "form-action 'none'",
        "object-src 'none'",
    ] {
        assert!(
            csp.contains(directive),
            "expected `{directive}` in /new-tab CSP: {csp}"
        );
    }
    assert_eq!(
        new_tab
            .headers
            .get("content-length")
            .and_then(|v| v.parse::<usize>().ok()),
        Some(new_tab.body.len()),
        "Content-Length must match exact response body length"
    );
    let new_tab_html = String::from_utf8(new_tab.body).expect("UTF-8 HTML");
    assert!(new_tab_html.contains(r#"<script src="/new-tab.js" defer></script>"#));
    assert!(
        !new_tab_html.contains("onclick="),
        "/new-tab must not contain inline event handlers"
    );

    // 2. `/new-tab.js`: JS MIME type, nosniff, CORP same-origin, no-store.
    let new_tab_js = http_get_raw(&addr, "/new-tab.js");
    assert_eq!(new_tab_js.status_line, "HTTP/1.1 200 OK");
    assert_eq!(
        new_tab_js.headers.get("content-type").map(String::as_str),
        Some("application/javascript; charset=utf-8")
    );
    assert_eq!(
        new_tab_js
            .headers
            .get("x-content-type-options")
            .map(String::as_str),
        Some("nosniff")
    );
    assert_eq!(
        new_tab_js
            .headers
            .get("cross-origin-resource-policy")
            .map(String::as_str),
        Some("same-origin")
    );
    assert_eq!(
        new_tab_js.headers.get("cache-control").map(String::as_str),
        Some("no-store")
    );
    assert!(!new_tab_js.body.is_empty());

    // 3. `/` placeholder surface: strict framing & sniffing headers.
    let root_page = http_get_raw(&addr, "/");
    assert_eq!(root_page.status_line, "HTTP/1.1 200 OK");
    assert_eq!(
        root_page.headers.get("x-frame-options").map(String::as_str),
        Some("DENY")
    );
    assert_eq!(
        root_page
            .headers
            .get("x-content-type-options")
            .map(String::as_str),
        Some("nosniff")
    );
    assert_eq!(
        root_page
            .headers
            .get("cross-origin-resource-policy")
            .map(String::as_str),
        Some("same-origin")
    );
    assert!(
        root_page
            .headers
            .get("content-security-policy")
            .is_some_and(|c| c.contains("frame-ancestors 'none'"))
    );

    // 4. `/wallpaper/0` valid asset vs `/wallpaper/999999` 404 vs non-numeric traversal paths.
    let wp_ok = http_get_raw(&addr, "/wallpaper/0");
    assert_eq!(wp_ok.status_line, "HTTP/1.1 200 OK");
    assert_eq!(
        wp_ok.headers.get("content-type").map(String::as_str),
        Some("image/webp")
    );
    assert_eq!(
        wp_ok
            .headers
            .get("x-content-type-options")
            .map(String::as_str),
        Some("nosniff")
    );
    assert_eq!(
        wp_ok
            .headers
            .get("cross-origin-resource-policy")
            .map(String::as_str),
        Some("same-origin")
    );
    assert!(
        wp_ok.body.len() >= 12 && &wp_ok.body[0..4] == b"RIFF" && &wp_ok.body[8..12] == b"WEBP",
        "bundled wallpaper must be a valid WebP payload"
    );

    let wp_missing = http_get_raw(&addr, "/wallpaper/999999");
    assert_eq!(wp_missing.status_line, "HTTP/1.1 404 Not Found");
    assert!(wp_missing.body.is_empty());

    let wp_traversal = http_get_raw(&addr, "/wallpaper/..%2Fetc%2Fpasswd");
    assert!(
        !String::from_utf8_lossy(&wp_traversal.body).contains("root:x:0:0"),
        "non-numeric wallpaper path must never read filesystem paths"
    );

    // 5. Local test download endpoints emit explicit attachment Content-Disposition & no-store.
    let dl_txt = http_get_raw(&addr, "/download-small");
    assert_eq!(dl_txt.status_line, "HTTP/1.1 200 OK");
    assert_eq!(
        dl_txt.headers.get("content-type").map(String::as_str),
        Some("text/plain; charset=utf-8")
    );
    assert!(
        dl_txt
            .headers
            .get("content-disposition")
            .is_some_and(|v| v.contains("attachment"))
    );
    assert_eq!(
        dl_txt.headers.get("cache-control").map(String::as_str),
        Some("no-store")
    );

    let dl_pdf = http_get_raw(&addr, "/download-pdf");
    assert_eq!(dl_pdf.status_line, "HTTP/1.1 200 OK");
    assert_eq!(
        dl_pdf.headers.get("content-type").map(String::as_str),
        Some("application/pdf")
    );
    assert!(dl_pdf.body.starts_with(b"%PDF-"));

    // 6. Internal-origin isolation blocks web origins from framing or navigating to this fixture.
    let fixture_new_tab_url = format!("{base_url}new-tab");
    assert!(is_internal_browser_url(
        &fixture_new_tab_url,
        Some(&base_url)
    ));
    assert!(is_web_navigation_to_internal_fixture(
        &fixture_new_tab_url,
        Some("https://example.org/page"),
        &base_url
    ));
}

#[test]
fn loopback_browser_hosted_pages_concurrent_requests_and_ipc_validators() {
    let fixture = LoopbackFixtureServer::start().expect("start concurrent fixture");
    let base_url = Arc::new(fixture.url());
    let addr = Arc::new(
        base_url
            .trim_start_matches("http://")
            .trim_end_matches('/')
            .to_string(),
    );

    let mut handles = Vec::new();
    for worker in 0..6usize {
        let addr_clone = Arc::clone(&addr);
        let base_clone = Arc::clone(&base_url);
        handles.push(thread::spawn(move || {
            for iter in 0..10usize {
                let path = match (worker + iter) % 4 {
                    0 => "/new-tab",
                    1 => "/new-tab.js",
                    2 => "/wallpaper/0",
                    _ => "/wallpaper/999999",
                };
                let resp = http_get_raw(&addr_clone, path);
                if path == "/wallpaper/999999" {
                    assert_eq!(resp.status_line, "HTTP/1.1 404 Not Found");
                } else {
                    assert_eq!(resp.status_line, "HTTP/1.1 200 OK");
                }

                // Exercise pure-Rust IPC & URL validators concurrently (also covered under TSan/ASan).
                let spell = parse_hostile_spell_ipc(
                    r#"{"kind":"check","seq":1,"words":["nimble","browser"]}"#,
                );
                assert!(matches!(spell, Some(ValidatedSpellMsg::Check { seq: 1, .. })));
                assert_eq!(parse_hostile_zoom_ipc("reset", true), Some("reset"));
                assert_eq!(
                    parse_hostile_shields_ipc("domain:example.org"),
                    Some(ValidatedShieldsMsg::Domain("example.org".to_string()))
                );
                assert!(
                    parse_hostile_auth_ipc(
                        r#"{"username":"alice","password":"sample-pass","url":"https://other.example/login"}"#,
                        "https://app.example/login",
                        true
                    )
                    .is_none()
                );
                assert!(parse_hostile_spell_ipc(&"a".repeat(MAX_SPELL_IPC_BYTES + 1)).is_none());
                assert!(
                    parse_hostile_auth_ipc(
                        &"b".repeat(MAX_AUTH_IPC_BYTES + 1),
                        "https://app.example/",
                        true
                    )
                    .is_none()
                );
                assert!(parse_hostile_shields_ipc(&"c".repeat(MAX_SHIELDS_IPC_BYTES + 1)).is_none());
                assert!(
                    validate_ipc_text_bound("https://example.org/", MAX_ADDRESS_INPUT_BYTES, "addr")
                        .is_ok()
                );
                assert!(!is_allowed_top_level_web_navigation("nimble://settings"));
                assert!(validate_public_https_remote_url("https://127.0.0.1/a.png").is_err());
                assert!(is_internal_browser_url(
                    &format!("{base_clone}new-tab"),
                    Some(&base_clone)
                ));
            }
        }));
    }

    for h in handles {
        h.join().expect("worker thread completed cleanly");
    }
}
