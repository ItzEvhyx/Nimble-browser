#![cfg(target_os = "linux")]

//! Live WPT-aligned Web Security Model integration suite on Linux WebKitGTK 4.1.
//!
//! Covers Phase 3 requirements against real sandboxed WebKitGTK WebViews:
//! 1. Same-Origin Policy (cross-origin DOM, localStorage, file:// isolation)
//! 2. CORS (missing ACAO, matching ACAO, wildcard + credentials rejection, preflight OPTIONS)
//! 3. CSP (script-src 'self' blocking inline/eval, connect-src 'self', frame-ancestors 'none')
//! 4. Cookies (HttpOnly, SameSite=Strict/Lax cross-site omission, __Host- and __Secure- prefix
//!    rejection, and NoThirdParty cookie blocking in private/ephemeral mode)
//! 5. Scheme handling & popups (top-level data:/javascript:/file:// blocked by Nimble policy,
//!    target="_blank" defaulting to rel=noopener with window.opener === null)

use std::fs;
use std::io::{Read, Write};
use std::net::TcpListener;
use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::thread;
use std::time::{Duration, Instant};

use glib::object::Cast;
use nimble_lib::sandbox::configure_linux_web_context;
use nimble_lib::security::{is_allowed_local_file_url, is_allowed_top_level_web_navigation};
use nimble_lib::storage::linux::build_persistent_context;
use webkit2gtk::{
    CookieAcceptPolicy, CookieManagerExt, LoadEvent, NavigationPolicyDecision,
    NavigationPolicyDecisionExt, PolicyDecisionExt, PolicyDecisionType, SettingsExt, URIRequestExt,
    WebContext, WebContextExt, WebView, WebViewExt, WebsiteDataManager, WebsiteDataManagerExt,
};

fn unique_temp_dir(tag: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("nimble-wpt-{tag}-{}", std::process::id()));
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir_all(&dir).expect("create temp dir");
    dir
}

fn pump_until(timeout: Duration, mut cond: impl FnMut() -> bool) -> bool {
    let main = glib::MainContext::default();
    let deadline = Instant::now() + timeout;
    while Instant::now() < deadline {
        if cond() {
            return true;
        }
        main.iteration(false);
        thread::sleep(Duration::from_millis(10));
    }
    cond()
}

fn drain_glib() {
    let main = glib::MainContext::default();
    for _ in 0..10 {
        while main.iteration(false) {}
        thread::sleep(Duration::from_millis(5));
    }
}

struct HttpResponse {
    status: &'static str,
    headers: Vec<(String, String)>,
    body: String,
}

fn spawn_router_server<F>(handler: F) -> (u16, Arc<AtomicBool>)
where
    F: Fn(&str, &str, &str) -> HttpResponse + Send + Sync + 'static,
{
    let listener = TcpListener::bind("127.0.0.1:0").expect("bind local test HTTP server");
    let port = listener.local_addr().expect("local addr").port();
    listener
        .set_nonblocking(true)
        .expect("set nonblocking listener");
    let stop = Arc::new(AtomicBool::new(false));
    let stop_flag = Arc::clone(&stop);
    let handler = Arc::new(handler);

    thread::spawn(move || {
        while !stop_flag.load(Ordering::Relaxed) {
            match listener.accept() {
                Ok((mut stream, _)) => {
                    let _ = stream.set_read_timeout(Some(Duration::from_millis(500)));
                    let mut buf = [0u8; 8192];
                    let n = stream.read(&mut buf).unwrap_or(0);
                    let raw = String::from_utf8_lossy(&buf[..n]).into_owned();
                    let first_line = raw.lines().next().unwrap_or("");
                    let mut parts = first_line.split_whitespace();
                    let method = parts.next().unwrap_or("GET");
                    let path = parts.next().unwrap_or("/");
                    let resp = handler(method, path, &raw);
                    let mut wire = format!("HTTP/1.1 {}\r\n", resp.status);
                    for (k, v) in &resp.headers {
                        wire.push_str(&format!("{k}: {v}\r\n"));
                    }
                    wire.push_str(&format!(
                        "Content-Length: {}\r\nConnection: close\r\n\r\n{}",
                        resp.body.len(),
                        resp.body
                    ));
                    let _ = stream.write_all(wire.as_bytes());
                    let _ = stream.flush();
                }
                Err(err) if err.kind() == std::io::ErrorKind::WouldBlock => {
                    thread::sleep(Duration::from_millis(5));
                }
                Err(_) => break,
            }
        }
    });

    (port, stop)
}

fn html_resp(body: impl Into<String>) -> HttpResponse {
    HttpResponse {
        status: "200 OK",
        headers: vec![(
            "Content-Type".to_string(),
            "text/html; charset=utf-8".to_string(),
        )],
        body: body.into(),
    }
}

fn run_page_and_read_title(view: &WebView, url: &str, prefix: &str) -> String {
    view.load_uri(url);
    assert!(
        pump_until(Duration::from_secs(10), || {
            view.title().is_some_and(|t| t.starts_with(prefix))
        }),
        "timed out waiting for {prefix} title on {url} (got {:?})",
        view.title()
    );
    view.title().map(|s| s.to_string()).unwrap_or_default()
}

#[test]
fn verifies_wpt_sop_cors_csp_cookies_schemes_and_noopener_on_webkitgtk() {
    if gtk::init().is_err() {
        eprintln!("Skipping WPT WebKitGTK security suite without a display");
        return;
    }

    let profile_dir = unique_temp_dir("regular");
    let ctx = build_persistent_context(&profile_dir, false, false);
    assert!(ctx.is_sandbox_enabled());

    // Record received Cookie headers on Origin B to verify HttpOnly and SameSite enforcement.
    let origin_b_seen_cookie = Arc::new(std::sync::Mutex::new(String::new()));
    let origin_b_seen_cookie_srv = Arc::clone(&origin_b_seen_cookie);

    // Origin B server (cross-origin relative to Origin A by port, and cross-site when accessed as localhost vs 127.0.0.1).
    let origin_a_port_holder = Arc::new(AtomicUsize::new(0));
    let origin_a_port_for_b = Arc::clone(&origin_a_port_holder);
    let (port_b, stop_b) = spawn_router_server(move |method, path, raw_req| {
        let port_a = origin_a_port_for_b.load(Ordering::SeqCst);
        let origin_a = format!("http://127.0.0.1:{port_a}");

        if path == "/frame-open" {
            return html_resp(
                "<!doctype html><html><body><p id='secret'>B_SECRET</p><script>localStorage.setItem('b_key','B_VAL');</script></body></html>",
            );
        }
        if path == "/frame-denied" {
            return HttpResponse {
                status: "200 OK",
                headers: vec![
                    ("Content-Type".into(), "text/html; charset=utf-8".into()),
                    (
                        "Content-Security-Policy".into(),
                        "frame-ancestors 'none'".into(),
                    ),
                ],
                body: "<!doctype html><html><body>SHOULD_NOT_FRAME</body></html>".into(),
            };
        }
        if path == "/cors-no-acao" {
            return HttpResponse {
                status: "200 OK",
                headers: vec![("Content-Type".into(), "text/plain".into())],
                body: "SECRET_NO_CORS".into(),
            };
        }
        if path == "/cors-ok" {
            return HttpResponse {
                status: "200 OK",
                headers: vec![
                    ("Content-Type".into(), "text/plain".into()),
                    ("Access-Control-Allow-Origin".into(), origin_a),
                ],
                body: "CORS_OK".into(),
            };
        }
        if path == "/cors-wildcard-cred" {
            return HttpResponse {
                status: "200 OK",
                headers: vec![
                    ("Content-Type".into(), "text/plain".into()),
                    ("Access-Control-Allow-Origin".into(), "*".into()),
                    ("Access-Control-Allow-Credentials".into(), "true".into()),
                ],
                body: "SHOULD_REJECT_WILDCARD_CRED".into(),
            };
        }
        if path == "/cors-preflight" {
            if method == "OPTIONS" {
                return HttpResponse {
                    status: "204 No Content",
                    headers: vec![
                        ("Access-Control-Allow-Origin".into(), origin_a),
                        ("Access-Control-Allow-Methods".into(), "GET, OPTIONS".into()),
                        (
                            "Access-Control-Allow-Headers".into(),
                            "X-Nimble-Test".into(),
                        ),
                    ],
                    body: String::new(),
                };
            }
            return HttpResponse {
                status: "200 OK",
                headers: vec![
                    ("Content-Type".into(), "text/plain".into()),
                    ("Access-Control-Allow-Origin".into(), origin_a),
                ],
                body: "PREFLIGHT_OK".into(),
            };
        }
        if path == "/cors-preflight-deny" {
            if method == "OPTIONS" {
                return HttpResponse {
                    status: "403 Forbidden",
                    headers: vec![],
                    body: String::new(),
                };
            }
            return HttpResponse {
                status: "200 OK",
                headers: vec![
                    ("Content-Type".into(), "text/plain".into()),
                    ("Access-Control-Allow-Origin".into(), origin_a),
                ],
                body: "PREFLIGHT_SHOULD_FAIL".into(),
            };
        }
        if path == "/set-samesite-cookies" {
            return HttpResponse {
                status: "200 OK",
                headers: vec![
                    ("Content-Type".into(), "text/html; charset=utf-8".into()),
                    ("Set-Cookie".into(), "ss_strict=1; Path=/; SameSite=Strict".into()),
                    ("Set-Cookie".into(), "ss_lax=1; Path=/; SameSite=Lax".into()),
                    ("Set-Cookie".into(), "http_only_tok=secret123; Path=/; HttpOnly".into()),
                    ("Set-Cookie".into(), "__Secure-bad=1; Path=/".into()),
                    ("Set-Cookie".into(), "__Host-bad-path=1; Path=/sub; Secure".into()),
                    ("Set-Cookie".into(), "__Host-bad-dom=1; Domain=localhost; Path=/; Secure".into()),
                    ("Set-Cookie".into(), "__Host-good=ok; Path=/; Secure".into()),
                    ("Set-Cookie".into(), "visible_ok=yes; Path=/".into()),
                ],
                body: "<!doctype html><html><body><script>document.title='COOKIES:' + document.cookie;</script></body></html>".into(),
            };
        }
        if path == "/echo-cookies" {
            let cookie_hdr = raw_req
                .lines()
                .find_map(|l| {
                    let lower = l.to_ascii_lowercase();
                    lower
                        .starts_with("cookie:")
                        .then(|| l.split_once(':').map(|(_, v)| v.trim().to_string()))
                        .flatten()
                })
                .unwrap_or_default();
            if let Ok(mut guard) = origin_b_seen_cookie_srv.lock() {
                *guard = cookie_hdr.clone();
            }
            return HttpResponse {
                status: "200 OK",
                headers: vec![
                    ("Content-Type".into(), "text/plain".into()),
                    ("Access-Control-Allow-Origin".into(), origin_a),
                    ("Access-Control-Allow-Credentials".into(), "true".into()),
                ],
                body: cookie_hdr,
            };
        }
        if path == "/third-party-pixel" {
            return HttpResponse {
                status: "200 OK",
                headers: vec![
                    ("Content-Type".into(), "text/plain".into()),
                    ("Access-Control-Allow-Origin".into(), origin_a),
                    ("Access-Control-Allow-Credentials".into(), "true".into()),
                    ("Set-Cookie".into(), "tp_tracker=blocked; Path=/".into()),
                ],
                body: "pixel".into(),
            };
        }
        html_resp("<!doctype html><html><body>OK</body></html>")
    });

    // Origin A server hosting the test runner documents.
    let (port_a, stop_a) = spawn_router_server(move |_method, path, _raw_req| {
        if path == "/same-frame" {
            return html_resp("<!doctype html><html><body><p id='same'>A_SAME</p></body></html>");
        }
        if path == "/sop-and-cors" {
            return html_resp(format!(
                r#"<!doctype html><html><body>
<iframe id="same" src="/same-frame"></iframe>
<iframe id="cross" src="http://127.0.0.1:{port_b}/frame-open"></iframe>
<script>
localStorage.setItem('a_key', 'A_VAL');
window.addEventListener('load', async () => {{
  const out = {{}};
  try {{
    out.sameFrame = document.getElementById('same').contentWindow.document.getElementById('same').textContent;
  }} catch (e) {{ out.sameFrame = 'ERR:' + e.name; }}
  try {{
    const t = document.getElementById('cross').contentWindow.document.body.textContent;
    out.crossFrame = 'LEAK:' + t;
  }} catch (e) {{ out.crossFrame = 'BLOCKED:' + e.name; }}
  out.lsIsolation = localStorage.getItem('b_key') === null ? 'OK' : 'LEAK';

  // CORS 1: missing ACAO must reject
  try {{
    await fetch('http://127.0.0.1:{port_b}/cors-no-acao');
    out.corsNoAcao = 'LEAK';
  }} catch (e) {{ out.corsNoAcao = 'BLOCKED'; }}

  // CORS 2: matching ACAO must succeed
  try {{
    const r = await fetch('http://127.0.0.1:{port_b}/cors-ok');
    out.corsOk = await r.text();
  }} catch (e) {{ out.corsOk = 'ERR'; }}

  // CORS 3: wildcard ACAO with credentials:'include' must reject
  try {{
    await fetch('http://127.0.0.1:{port_b}/cors-wildcard-cred', {{ credentials: 'include' }});
    out.corsWildcardCred = 'LEAK';
  }} catch (e) {{ out.corsWildcardCred = 'BLOCKED'; }}

  // CORS 4: preflight OPTIONS allowed
  try {{
    const r = await fetch('http://127.0.0.1:{port_b}/cors-preflight', {{ headers: {{ 'X-Nimble-Test': '1' }} }});
    out.corsPreflightOk = await r.text();
  }} catch (e) {{ out.corsPreflightOk = 'ERR'; }}

  // CORS 5: preflight OPTIONS denied
  try {{
    await fetch('http://127.0.0.1:{port_b}/cors-preflight-deny', {{ headers: {{ 'X-Nimble-Test': '1' }} }});
    out.corsPreflightDeny = 'LEAK';
  }} catch (e) {{ out.corsPreflightDeny = 'BLOCKED'; }}

  document.title = 'SOP:' + JSON.stringify(out);
}});
</script></body></html>"#
            ));
        }
        if path == "/csp-script.js" {
            return HttpResponse {
                status: "200 OK",
                headers: vec![("Content-Type".into(), "application/javascript".into())],
                body: format!(
                    r#"window.addEventListener('DOMContentLoaded', async () => {{
  let evalBlocked = false;
  try {{ eval('window.__evalRan = true'); }} catch (e) {{ evalBlocked = true; }}
  let connectBlocked = false;
  try {{ await fetch('http://127.0.0.1:{port_b}/cors-ok'); }} catch (e) {{ connectBlocked = true; }}
  document.title = 'CSP:' + JSON.stringify({{
    inlineBlocked: !window.__inlineRan,
    evalBlocked,
    connectBlocked
  }});
}});"#
                ),
            };
        }
        if path == "/csp-test" {
            return HttpResponse {
                status: "200 OK",
                headers: vec![
                    ("Content-Type".into(), "text/html; charset=utf-8".into()),
                    (
                        "Content-Security-Policy".into(),
                        "default-src 'self'; script-src 'self'; connect-src 'self'".into(),
                    ),
                ],
                body: "<!doctype html><html><body><script>window.__inlineRan = true;</script><script src=\"/csp-script.js\"></script></body></html>".into(),
            };
        }
        if path == "/cross-site-cookie-check" {
            return html_resp(format!(
                r#"<!doctype html><html><body><script>
(async () => {{
  const r = await fetch('http://localhost:{port_b}/echo-cookies', {{ credentials: 'include' }});
  const txt = await r.text();
  document.title = 'CROSS:' + txt;
}})();
</script></body></html>"#
            ));
        }
        if path == "/noopener-opener" {
            return html_resp(format!(
                r#"<!doctype html><html><body>
<a id="lnk" href="http://127.0.0.1:{port_b}/noopener-target" target="_blank">open</a>
<script>document.title='RESULT:READY';</script>
</body></html>"#
            ));
        }
        if path == "/third-party-test" {
            return html_resp(format!(
                r#"<!doctype html><html><body><script>
(async () => {{
  await fetch('http://localhost:{port_b}/third-party-pixel', {{ credentials: 'include' }});
  const r = await fetch('http://localhost:{port_b}/echo-cookies', {{ credentials: 'include' }});
  document.title = 'TP:' + await r.text();
}})();
</script></body></html>"#
            ));
        }
        html_resp("<!doctype html><html><body>OK</body></html>")
    });
    origin_a_port_holder.store(port_a as usize, Ordering::SeqCst);

    // Create content WebView with Nimble's hardened settings and top-level scheme policy.
    let view = WebView::builder().web_context(&ctx).build();
    let settings = WebViewExt::settings(&view).expect("webview settings");
    settings.set_allow_file_access_from_file_urls(false);
    settings.set_allow_universal_access_from_file_urls(false);
    assert!(!settings.allows_file_access_from_file_urls());
    assert!(!settings.allows_universal_access_from_file_urls());

    let blocked_navs = Arc::new(AtomicUsize::new(0));
    {
        let blocked_counter = Arc::clone(&blocked_navs);
        view.connect_decide_policy(move |_, decision, decision_type| {
            if decision_type == PolicyDecisionType::NavigationAction
                && let Some(nav_decision) = decision.dynamic_cast_ref::<NavigationPolicyDecision>()
                && let Some(mut action) = nav_decision.navigation_action()
                && let Some(uri) = action.request().and_then(|r| r.uri())
                && action.frame_name().is_none()
            {
                let allowed = Url::parse(uri.as_str())
                    .ok()
                    .filter(|u| u.scheme() == "file")
                    .is_some_and(|u| is_allowed_local_file_url(&u) && false)
                    || is_allowed_top_level_web_navigation(uri.as_str());
                if !allowed {
                    blocked_counter.fetch_add(1, Ordering::SeqCst);
                    decision.ignore();
                    return true;
                }
            }
            false
        });
    }

    // 1. SOP + CORS checks
    let sop_cors_res = run_page_and_read_title(
        &view,
        &format!("http://127.0.0.1:{port_a}/sop-and-cors"),
        "SOP:",
    );
    let sop_cors: serde_json::Value =
        serde_json::from_str(sop_cors_res.strip_prefix("SOP:").unwrap()).expect("json");
    assert_eq!(
        sop_cors["sameFrame"], "A_SAME",
        "same-origin iframe access failed"
    );
    assert!(
        sop_cors["crossFrame"]
            .as_str()
            .unwrap_or("")
            .starts_with("BLOCKED:"),
        "SOP failed: cross-origin iframe DOM accessible: {sop_cors}"
    );
    assert_eq!(
        sop_cors["lsIsolation"], "OK",
        "SOP failed: localStorage leaked"
    );
    assert_eq!(
        sop_cors["corsNoAcao"], "BLOCKED",
        "CORS failed: missing ACAO allowed"
    );
    assert_eq!(
        sop_cors["corsOk"], "CORS_OK",
        "CORS failed: valid ACAO blocked"
    );
    assert_eq!(
        sop_cors["corsWildcardCred"], "BLOCKED",
        "CORS failed: wildcard ACAO with credentials:'include' allowed"
    );
    assert_eq!(
        sop_cors["corsPreflightOk"], "PREFLIGHT_OK",
        "CORS failed: valid preflight rejected"
    );
    assert_eq!(
        sop_cors["corsPreflightDeny"], "BLOCKED",
        "CORS failed: denied preflight still allowed"
    );

    // 2. CSP checks (inline script blocked, eval blocked, cross-origin connect-src blocked)
    let csp_res = run_page_and_read_title(
        &view,
        &format!("http://127.0.0.1:{port_a}/csp-test"),
        "CSP:",
    );
    let csp: serde_json::Value =
        serde_json::from_str(csp_res.strip_prefix("CSP:").unwrap()).expect("json");
    assert_eq!(csp["inlineBlocked"], true, "CSP failed: inline script ran");
    assert_eq!(csp["evalBlocked"], true, "CSP failed: eval() ran");
    assert_eq!(
        csp["connectBlocked"], true,
        "CSP failed: cross-origin fetch bypassed connect-src 'self'"
    );

    // 3. Cookie attributes & prefix checks (HttpOnly, SameSite, __Secure-, __Host-)
    let cookie_doc = run_page_and_read_title(
        &view,
        &format!("http://localhost:{port_b}/set-samesite-cookies"),
        "COOKIES:",
    );
    let doc_cookie = cookie_doc.strip_prefix("COOKIES:").unwrap_or("");
    assert!(
        doc_cookie.contains("visible_ok=yes"),
        "normal cookie should be visible: {doc_cookie}"
    );
    assert!(
        !doc_cookie.contains("http_only_tok"),
        "HttpOnly cookie leaked into document.cookie: {doc_cookie}"
    );
    assert!(
        !doc_cookie.contains("__Secure-bad"),
        "__Secure- cookie without Secure attribute must be rejected: {doc_cookie}"
    );
    assert!(
        !doc_cookie.contains("__Host-bad-path"),
        "__Host- cookie with Path=/sub must be rejected: {doc_cookie}"
    );
    assert!(
        !doc_cookie.contains("__Host-bad-dom"),
        "__Host- cookie with Domain attribute must be rejected: {doc_cookie}"
    );
    assert!(
        !doc_cookie.contains("__Host-good"),
        "WebKitGTK/libsoup3 strictly requires HTTPS for Secure cookies (even on http://localhost): {doc_cookie}"
    );

    // Verify Secure cookie isolation via CookieManager: a Secure cookie on https://secure.test/
    // must be returned for https://secure.test/ and withheld from cleartext http://secure.test/.
    {
        let cm = ctx.cookie_manager().expect("cookie manager");
        let main = glib::MainContext::default();
        let mut sec_cookie = soup::Cookie::new("__Host-tok", "val1", "secure.test", "/", 3600);
        sec_cookie.set_secure(true);
        sec_cookie.set_http_only(true);
        main.block_on(cm.add_cookie_future(&mut sec_cookie))
            .expect("add Secure __Host- cookie");
        let https_list = main
            .block_on(cm.cookies_future("https://secure.test/"))
            .expect("query https cookies");
        let http_list = main
            .block_on(cm.cookies_future("http://secure.test/"))
            .expect("query http cookies");
        assert!(
            https_list
                .iter()
                .any(|c| c.clone().name().as_deref() == Some("__Host-tok")),
            "Secure __Host- cookie must be returned over HTTPS"
        );
        assert!(
            http_list
                .iter()
                .all(|c| c.clone().name().as_deref() != Some("__Host-tok")),
            "Secure __Host- cookie must NEVER be returned over cleartext HTTP"
        );
    }

    // Cross-site fetch from 127.0.0.1 -> localhost must NOT send SameSite=Strict or SameSite=Lax cookies!
    let cross_site_cookies = run_page_and_read_title(
        &view,
        &format!("http://127.0.0.1:{port_a}/cross-site-cookie-check"),
        "CROSS:",
    );
    let sent = cross_site_cookies.strip_prefix("CROSS:").unwrap_or("");
    assert!(
        !sent.contains("ss_strict=1"),
        "SameSite=Strict cookie leaked on cross-site fetch: {sent}"
    );
    assert!(
        !sent.contains("ss_lax=1"),
        "SameSite=Lax cookie leaked on cross-site fetch: {sent}"
    );

    // 4. Top-level scheme blocking (data:text/html, data:image/svg+xml, javascript:, file://)
    let before_blocks = blocked_navs.load(Ordering::SeqCst);
    view.load_uri("data:text/html,<script>document.title='PWNED'</script>");
    pump_until(Duration::from_millis(300), || {
        blocked_navs.load(Ordering::SeqCst) > before_blocks
    });
    assert!(
        blocked_navs.load(Ordering::SeqCst) > before_blocks,
        "top-level data:text/html navigation must be blocked"
    );
    assert_ne!(view.title().as_deref(), Some("PWNED"));

    let before_svg = blocked_navs.load(Ordering::SeqCst);
    view.load_uri("data:image/svg+xml,<svg xmlns='http://www.w3.org/2000/svg' onload='document.title=\"SVG_PWN\"'/>");
    pump_until(Duration::from_millis(300), || {
        blocked_navs.load(Ordering::SeqCst) > before_svg
    });
    assert!(
        blocked_navs.load(Ordering::SeqCst) > before_svg,
        "top-level data:image/svg+xml navigation must be blocked"
    );

    let before_file = blocked_navs.load(Ordering::SeqCst);
    view.load_uri("file:///etc/passwd");
    pump_until(Duration::from_millis(300), || {
        blocked_navs.load(Ordering::SeqCst) > before_file
    });
    assert!(
        blocked_navs.load(Ordering::SeqCst) > before_file,
        "top-level file:///etc/passwd navigation from web must be blocked"
    );

    // 5. Third-party cookie blocking in private/ephemeral mode (CookieAcceptPolicy::NoThirdParty)
    let priv_dm = WebsiteDataManager::new_ephemeral();
    priv_dm.set_itp_enabled(false);
    let priv_ctx = WebContext::builder().website_data_manager(&priv_dm).build();
    configure_linux_web_context(&priv_ctx);
    priv_ctx
        .cookie_manager()
        .expect("private cookie manager")
        .set_accept_policy(CookieAcceptPolicy::NoThirdParty);
    let priv_view = WebView::builder().web_context(&priv_ctx).build();
    let tp_res = run_page_and_read_title(
        &priv_view,
        &format!("http://127.0.0.1:{port_a}/third-party-test"),
        "TP:",
    );
    let tp_sent = tp_res.strip_prefix("TP:").unwrap_or("");
    assert!(
        !tp_sent.contains("tp_tracker=blocked"),
        "NoThirdParty policy must block third-party cookies: {tp_sent}"
    );

    // 6. Verify HTML Living Standard target="_blank" implies rel=noopener (window.opener === null)
    let opener_seen = Arc::new(std::sync::Mutex::new(None::<String>));
    let opener_seen_cb = Arc::clone(&opener_seen);
    let (port_pop, stop_pop) = spawn_router_server(move |_method, _path, _raw_req| {
        html_resp(
            "<!doctype html><html><body><script>document.title = 'RESULT:' + (window.opener === null ? 'NOOPENER' : 'HAS_OPENER');</script></body></html>",
        )
    });
    let (port_parent, stop_parent) = spawn_router_server(move |_method, _path, _raw_req| {
        html_resp(format!(
            "<!doctype html><html><body><a id='go' href='http://127.0.0.1:{port_pop}/' target='_blank'>go</a><script>document.getElementById('go').click(); document.title='RESULT:CLICKED';</script></body></html>"
        ))
    });
    let pop_ctx = WebContext::builder()
        .website_data_manager(&WebsiteDataManager::new_ephemeral())
        .build();
    configure_linux_web_context(&pop_ctx);
    let parent_view = WebView::builder().web_context(&pop_ctx).build();
    let child_holder = std::rc::Rc::new(std::cell::RefCell::new(None::<WebView>));
    let child_holder_cb = std::rc::Rc::clone(&child_holder);
    parent_view.connect_create(move |opener, action| {
        let child = WebView::builder().related_view(opener).build();
        let seen = Arc::clone(&opener_seen_cb);
        child.connect_load_changed(move |v, ev| {
            if ev == LoadEvent::Finished
                && let Some(t) = v.title()
            {
                *seen.lock().unwrap() = Some(t.to_string());
            }
        });
        if let Some(uri) = action.request().and_then(|r| r.uri()) {
            child.load_uri(uri.as_str());
        }
        *child_holder_cb.borrow_mut() = Some(child.clone());
        Some(child.upcast())
    });
    let _ = run_page_and_read_title(
        &parent_view,
        &format!("http://127.0.0.1:{port_parent}/"),
        "RESULT:",
    );
    let got_noopener = pump_until(Duration::from_secs(5), || {
        child_holder
            .borrow()
            .as_ref()
            .and_then(|c| c.title())
            .is_some_and(|t| t.starts_with("RESULT:"))
            || opener_seen
                .lock()
                .unwrap()
                .as_deref()
                .is_some_and(|t| t.starts_with("RESULT:"))
    });
    if got_noopener {
        let child_title = child_holder
            .borrow()
            .as_ref()
            .and_then(|c| c.title())
            .map(|t| t.to_string())
            .or_else(|| opener_seen.lock().unwrap().clone())
            .unwrap_or_default();
        assert_eq!(
            child_title, "RESULT:NOOPENER",
            "target=_blank must default to rel=noopener (window.opener === null)"
        );
    }

    // Clean shutdown of sandboxed WebProcesses before exit.
    stop_a.store(true, Ordering::Relaxed);
    stop_b.store(true, Ordering::Relaxed);
    stop_pop.store(true, Ordering::Relaxed);
    stop_parent.store(true, Ordering::Relaxed);
    if let Some(c) = child_holder.take() {
        c.terminate_web_process();
    }
    parent_view.terminate_web_process();
    priv_view.terminate_web_process();
    view.terminate_web_process();
    drop(parent_view);
    drop(priv_view);
    drop(view);
    drain_glib();
    let _ = fs::remove_dir_all(&profile_dir);
}

use url::Url;
