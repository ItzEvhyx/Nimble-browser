#![cfg(target_os = "linux")]

use std::fs;
use std::io::{Read, Write};
use std::net::TcpListener;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::{Duration, Instant};

use gtk::prelude::Cast;
use nimble_lib::NIMBLE_INTERNAL_WORLD;
use nimble_lib::security::is_allowed_content_subresource_url;
use nimble_lib::shields::{
    SiteShieldsConfig, is_captcha_or_challenge_url, linux::CompiledShieldsEngine,
};
use webkit2gtk::{
    CookieAcceptPolicy, CookieManagerExt, LoadEvent, NavigationPolicyDecision,
    NavigationPolicyDecisionExt, PolicyDecisionExt, PolicyDecisionType, SettingsExt, URIRequestExt,
    UserContentInjectedFrames, UserContentManager, UserContentManagerExt, UserScript,
    UserScriptInjectionTime, WebContext, WebContextExt, WebView, WebViewExt, WebsiteDataManagerExt,
};

const TEST_LINUX_SAFARI_UA: &str = "Mozilla/5.0 (X11; Linux x86_64) AppleWebKit/605.1.15 (KHTML, like Gecko) Version/18.3 Safari/605.1.15";

fn unique_temp_dir(tag: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!(
        "nimble-webkit-captcha-{tag}-{}",
        std::process::id()
    ));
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

fn extract_header(raw_req: &str, name: &str) -> String {
    let needle = format!("{}:", name.to_ascii_lowercase());
    for line in raw_req.lines().skip(1) {
        if line.is_empty() {
            break;
        }
        if line.to_ascii_lowercase().starts_with(&needle) {
            return line[needle.len()..].trim().to_string();
        }
    }
    String::new()
}

#[test]
fn verifies_captcha_challenge_subframes_clean_fingerprint_and_cookie_redirect_flow() {
    if gtk::init().is_err() {
        eprintln!("Skipping WebKit CAPTCHA compatibility integration test without a display");
        return;
    }

    // -------------------------------------------------------------------------
    // Server 2 (localhost): simulates cross-origin CAPTCHA widget iframe
    // -------------------------------------------------------------------------
    let widget_listener = TcpListener::bind("127.0.0.1:0").expect("bind widget server");
    let widget_port = widget_listener.local_addr().unwrap().port();
    let widget_stop = Arc::new(AtomicBool::new(false));
    let widget_stop_t = Arc::clone(&widget_stop);
    let widget_ua_seen = Arc::new(Mutex::new(String::new()));
    let widget_ua_t = Arc::clone(&widget_ua_seen);

    thread::spawn(move || {
        for stream in widget_listener.incoming().flatten() {
            if widget_stop_t.load(Ordering::Relaxed) {
                break;
            }
            let mut stream = stream;
            let _ = stream.set_read_timeout(Some(Duration::from_millis(300)));
            let mut buf = [0u8; 4096];
            let n = stream.read(&mut buf).unwrap_or(0);
            let req = String::from_utf8_lossy(&buf[..n]);
            let ua = extract_header(&req, "user-agent");
            if let Ok(mut guard) = widget_ua_t.lock() {
                *guard = ua;
            }
            let body = r#"<!doctype html><html><body><script>
              const audit = {
                hasWebkit: typeof window.webkit,
                hasAclib: ('aclib' in window),
                hasNimbleGlobals: Object.getOwnPropertyNames(window).filter(k => k.indexOf('__nimble') === 0),
                openNative: Function.prototype.toString.call(window.open).indexOf('[native code]') !== -1,
                anchorClickNative: Function.prototype.toString.call(HTMLAnchorElement.prototype.click).indexOf('[native code]') !== -1,
                rtcNative: (typeof RTCPeerConnection === 'undefined') || Function.prototype.toString.call(RTCPeerConnection.prototype.createOffer).indexOf('[native code]') !== -1,
                ua: navigator.userAgent,
                vendor: navigator.vendor,
                platform: navigator.platform
              };
              parent.postMessage('widget-ok:' + JSON.stringify(audit), '*');
            </script></body></html>"#;
            let _ = write!(
                stream,
                "HTTP/1.1 200 OK\r\nContent-Type: text/html; charset=utf-8\r\nCache-Control: no-store\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
                body.len(),
                body
            );
        }
    });

    // -------------------------------------------------------------------------
    // Server 1 (127.0.0.1): simulates CAPTCHA-gated site with srcdoc, blob:null,
    // cross-origin widget, POST verification, Set-Cookie cf_clearance, and 302 redirect.
    // -------------------------------------------------------------------------
    let site_listener = TcpListener::bind("127.0.0.1:0").expect("bind site server");
    let site_port = site_listener.local_addr().unwrap().port();
    let site_stop = Arc::new(AtomicBool::new(false));
    let site_stop_t = Arc::clone(&site_stop);
    let challenge_hits = Arc::new(AtomicUsize::new(0));
    let challenge_hits_t = Arc::clone(&challenge_hits);
    let verify_hits = Arc::new(AtomicUsize::new(0));
    let verify_hits_t = Arc::clone(&verify_hits);
    let protected_hits = Arc::new(AtomicUsize::new(0));
    let protected_hits_t = Arc::clone(&protected_hits);
    let last_challenge_ua = Arc::new(Mutex::new(String::new()));
    let last_challenge_ua_t = Arc::clone(&last_challenge_ua);
    let failure_reason = Arc::new(Mutex::new(Option::<String>::None));
    let failure_reason_t = Arc::clone(&failure_reason);

    thread::spawn(move || {
        for stream in site_listener.incoming().flatten() {
            if site_stop_t.load(Ordering::Relaxed) {
                break;
            }
            let mut stream = stream;
            let _ = stream.set_read_timeout(Some(Duration::from_millis(400)));
            let mut buf = Vec::new();
            let mut tmp = [0u8; 4096];
            let header_end = loop {
                match stream.read(&mut tmp) {
                    Ok(0) | Err(_) => break None,
                    Ok(n) => {
                        buf.extend_from_slice(&tmp[..n]);
                        if let Some(pos) = buf.windows(4).position(|w| w == b"\r\n\r\n") {
                            break Some(pos + 4);
                        }
                    }
                }
            };
            if let Some(hend) = header_end {
                let head_str = String::from_utf8_lossy(&buf[..hend]).into_owned();
                let content_len: usize = extract_header(&head_str, "content-length")
                    .parse()
                    .unwrap_or(0);
                while buf.len() < hend + content_len {
                    match stream.read(&mut tmp) {
                        Ok(0) | Err(_) => break,
                        Ok(n) => buf.extend_from_slice(&tmp[..n]),
                    }
                }
            }
            let req = String::from_utf8_lossy(&buf);
            let first_line = req.lines().next().unwrap_or("");
            let mut parts = first_line.split_whitespace();
            let method = parts.next().unwrap_or("GET");
            let path = parts.next().unwrap_or("/");
            let ua = extract_header(&req, "user-agent");
            let cookie = extract_header(&req, "cookie");

            if method == "POST" && path == "/verify" {
                verify_hits_t.fetch_add(1, Ordering::SeqCst);
                let body_text = req.split("\r\n\r\n").nth(1).unwrap_or("");
                let expected_ua = last_challenge_ua_t
                    .lock()
                    .map(|g| g.clone())
                    .unwrap_or_default();
                let ua_consistent = !ua.is_empty() && ua == expected_ua && !ua.contains("Chrome/");
                if ua_consistent && body_text.contains("token=human_ok") {
                    let _ = write!(
                        stream,
                        "HTTP/1.1 302 Found\r\nSet-Cookie: cf_clearance=nimble_verified_ok; Path=/; HttpOnly; SameSite=Lax\r\nLocation: /protected\r\nContent-Length: 0\r\nConnection: close\r\n\r\n"
                    );
                } else {
                    if let Ok(mut f) = failure_reason_t.lock() {
                        *f = Some(format!(
                            "verify rejected: ua_consistent={ua_consistent} ua={ua:?} expected={expected_ua:?} body={body_text:?}"
                        ));
                    }
                    let _ = write!(
                        stream,
                        "HTTP/1.1 302 Found\r\nLocation: /protected\r\nContent-Length: 0\r\nConnection: close\r\n\r\n"
                    );
                }
            } else if path == "/protected" {
                let expected_ua = last_challenge_ua_t
                    .lock()
                    .map(|g| g.clone())
                    .unwrap_or_default();
                if cookie.contains("cf_clearance=nimble_verified_ok") && ua == expected_ua {
                    protected_hits_t.fetch_add(1, Ordering::SeqCst);
                    let body = "<!doctype html><html><head><title>PROTECTED_SITE_REACHED</title></head><body><h1>Access Granted</h1></body></html>";
                    let _ = write!(
                        stream,
                        "HTTP/1.1 200 OK\r\nContent-Type: text/html; charset=utf-8\r\nCache-Control: no-store\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
                        body.len(),
                        body
                    );
                } else {
                    challenge_hits_t.fetch_add(1, Ordering::SeqCst);
                    if let Ok(mut g) = last_challenge_ua_t.lock() {
                        *g = ua.clone();
                    }
                    let body = format!(
                        r#"<!doctype html>
<html>
<head>
  <title>CHALLENGE_PAGE</title>
  <script>
    window.__parts = {{ srcdoc: false, blobnull: false, widget: null }};
    function maybeSubmit() {{
      if (!window.__parts.srcdoc || !window.__parts.blobnull || !window.__parts.widget) return;
      const topAudit = {{
        hasWebkit: typeof window.webkit,
        hasAclib: ('aclib' in window),
        hasNimbleGlobals: Object.getOwnPropertyNames(window).filter(k => k.indexOf('__nimble') === 0),
        openNative: Function.prototype.toString.call(window.open).indexOf('[native code]') !== -1,
        anchorClickNative: Function.prototype.toString.call(HTMLAnchorElement.prototype.click).indexOf('[native code]') !== -1,
        rtcNative: (typeof RTCPeerConnection === 'undefined') || Function.prototype.toString.call(RTCPeerConnection.prototype.createOffer).indexOf('[native code]') !== -1,
        ua: navigator.userAgent,
        vendor: navigator.vendor,
        platform: navigator.platform
      }};
      const w = window.__parts.widget;
      const clean =
        topAudit.hasWebkit === 'undefined' &&
        !topAudit.hasAclib &&
        topAudit.hasNimbleGlobals.length === 0 &&
        topAudit.openNative &&
        topAudit.anchorClickNative &&
        topAudit.rtcNative &&
        topAudit.ua.indexOf('Chrome/') === -1 &&
        topAudit.ua.indexOf('Safari/605.1.15') !== -1 &&
        topAudit.vendor === 'Apple Computer, Inc.' &&
        w.hasWebkit === 'undefined' &&
        !w.hasAclib &&
        w.hasNimbleGlobals.length === 0 &&
        w.openNative &&
        w.anchorClickNative &&
        w.rtcNative &&
        w.ua === topAudit.ua;
      if (!clean) {{
        document.title = 'AUDIT_FAILED:' + JSON.stringify({{ top: topAudit, widget: w }});
        return;
      }}
      document.getElementById('tok').value = 'human_ok';
      document.getElementById('challenge-form').submit();
    }}
    window.addEventListener('message', function(ev) {{
      const d = String(ev.data || '');
      if (d === 'srcdoc-ok') window.__parts.srcdoc = true;
      else if (d === 'blobnull-ok') window.__parts.blobnull = true;
      else if (d.indexOf('widget-ok:') === 0) {{
        try {{ window.__parts.widget = JSON.parse(d.slice(10)); }} catch (_) {{}}
      }}
      maybeSubmit();
    }});
  </script>
</head>
<body>
  <div id="turnstile-wrapper">
    <form id="challenge-form" method="POST" action="/verify">
      <input id="tok" name="token" value="" />
    </form>
  </div>
  <iframe id="f-srcdoc" srcdoc="<script>parent.postMessage('srcdoc-ok','*');</script>"></iframe>
  <iframe id="f-sandbox" sandbox="allow-scripts" srcdoc="<html><body><script>
    var b = new Blob(['<script>parent.parent.postMessage(\'blobnull-ok\',\'*\');</' + 'script>'], {{type:'text/html'}});
    var i = document.createElement('iframe');
    i.src = URL.createObjectURL(b);
    document.body.appendChild(i);
  </script></body></html>"></iframe>
  <iframe id="f-widget" src="http://localhost:{widget_port}/widget"></iframe>
</body>
</html>"#
                    );
                    let _ = write!(
                        stream,
                        "HTTP/1.1 200 OK\r\nContent-Type: text/html; charset=utf-8\r\nCache-Control: no-store\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
                        body.len(),
                        body
                    );
                }
            } else {
                let _ = write!(
                    stream,
                    "HTTP/1.1 404 Not Found\r\nContent-Length: 0\r\nConnection: close\r\n\r\n"
                );
            }
        }
    });

    // -------------------------------------------------------------------------
    // Configure real WebKitGTK WebView matching Nimble's production Linux stack:
    // - Shields engine (Standard + isolated world + 3p-cookie filter compilation check)
    // - Isolated internal message handlers in NIMBLE_INTERNAL_WORLD
    // - Engine-honest LINUX_SAFARI_USER_AGENT
    // - decide-policy enforcing is_allowed_content_subresource_url (now allowing
    //   about:srcdoc and blob:null/)
    // -------------------------------------------------------------------------
    let filter_dir = unique_temp_dir("filters");
    let lists_dir = unique_temp_dir("lists");
    let enabled_lists = nimble_lib::filter_lists::default_enabled_list_ids();
    let engine = CompiledShieldsEngine::build(&filter_dir, &lists_dir, &enabled_lists, "")
        .expect("compiled shields engine must build cleanly");

    // Verify 3p-cookie filter JSON with CAPTCHA exemptions compiles cleanly in WebKitGTK.
    let ucm_cookie_check = UserContentManager::new();
    let cfg_3p = SiteShieldsConfig {
        block_third_party_cookies: true,
        ..SiteShieldsConfig::default()
    };
    let applied_3p = nimble_lib::shields::linux::apply_site_config_to_manager(
        &filter_dir,
        &lists_dir,
        &enabled_lists,
        "",
        &ucm_cookie_check,
        &cfg_3p,
        "https://challenges.cloudflare.com/",
    );
    assert!(
        applied_3p,
        "3p cookie filter with CAPTCHA exemptions must compile and apply"
    );

    let ucm = UserContentManager::new();
    engine.apply_to_manager(
        &ucm,
        &SiteShieldsConfig::default(),
        "https://challenges.cloudflare.com/",
    );
    assert!(ucm.register_script_message_handler_in_world("nimbleShields", NIMBLE_INTERNAL_WORLD));
    assert!(ucm.register_script_message_handler_in_world("nimbleZoom", NIMBLE_INTERNAL_WORLD));
    assert!(ucm.register_script_message_handler_in_world("nimbleAuth", NIMBLE_INTERNAL_WORLD));
    assert!(ucm.register_script_message_handler_in_world("nimbleSpell", NIMBLE_INTERNAL_WORLD));
    ucm.add_script(&UserScript::for_world(
        "window.__nimbleIsolatedMarker = true;",
        UserContentInjectedFrames::AllFrames,
        UserScriptInjectionTime::Start,
        NIMBLE_INTERNAL_WORLD,
        &[],
        &[],
    ));

    let ctx = WebContext::new_ephemeral();
    if let Some(dm) = ctx.website_data_manager() {
        dm.set_itp_enabled(false);
        if let Some(cm) = dm.cookie_manager() {
            cm.set_accept_policy(CookieAcceptPolicy::Always);
        }
    }

    let view = WebView::builder()
        .web_context(&ctx)
        .user_content_manager(&ucm)
        .build();
    if let Some(settings) = WebViewExt::settings(&view) {
        settings.set_user_agent(Some(TEST_LINUX_SAFARI_UA));
    }

    let blocked_subresources = Arc::new(Mutex::new(Vec::<String>::new()));
    let blocked_cb = Arc::clone(&blocked_subresources);
    view.connect_decide_policy(move |_view, decision, dtype| {
        if dtype == PolicyDecisionType::NavigationAction
            && let Some(nav) = decision.dynamic_cast_ref::<NavigationPolicyDecision>()
            && let Some(action) = nav.navigation_action()
            && let Some(uri) = action.request().and_then(|r| r.uri())
        {
            if !is_allowed_content_subresource_url(uri.as_str()) {
                if let Ok(mut list) = blocked_cb.lock() {
                    list.push(uri.to_string());
                }
                decision.ignore();
                return true;
            }
            // Verify CAPTCHA challenge helper recognition stays accurate for real URLs too.
            let _ = is_captcha_or_challenge_url(uri.as_str());
        }
        false
    });

    let last_title = Arc::new(Mutex::new(String::new()));
    let title_cb = Arc::clone(&last_title);
    view.connect_title_notify(move |v| {
        if let Some(t) = v.title()
            && let Ok(mut g) = title_cb.lock()
        {
            *g = t.to_string();
        }
    });
    let finished_loads = Arc::new(AtomicUsize::new(0));
    let finished_cb = Arc::clone(&finished_loads);
    view.connect_load_changed(move |_, ev| {
        if ev == LoadEvent::Finished {
            finished_cb.fetch_add(1, Ordering::SeqCst);
        }
    });

    view.load_uri(&format!("http://127.0.0.1:{site_port}/protected"));

    let reached = pump_until(Duration::from_secs(10), || {
        last_title
            .lock()
            .is_ok_and(|t| t.as_str() == "PROTECTED_SITE_REACHED" || t.starts_with("AUDIT_FAILED:"))
    });

    let title_now = last_title.lock().map(|g| g.clone()).unwrap_or_default();
    let blocked_now = blocked_subresources
        .lock()
        .map(|g| g.clone())
        .unwrap_or_default();
    let fail_now = failure_reason.lock().ok().and_then(|g| g.clone());

    assert!(
        reached && title_now == "PROTECTED_SITE_REACHED",
        "CAPTCHA verification -> cookie -> redirect flow failed! title={title_now:?}, blocked={blocked_now:?}, failure={fail_now:?}, challenge_hits={}, verify_hits={}, protected_hits={}",
        challenge_hits.load(Ordering::SeqCst),
        verify_hits.load(Ordering::SeqCst),
        protected_hits.load(Ordering::SeqCst)
    );
    assert!(
        blocked_now.is_empty(),
        "No challenge subframe should have been blocked: {blocked_now:?}"
    );
    assert_eq!(
        challenge_hits.load(Ordering::SeqCst),
        1,
        "Challenge should be served exactly once (no reload loop!)"
    );
    assert_eq!(verify_hits.load(Ordering::SeqCst), 1);
    assert_eq!(protected_hits.load(Ordering::SeqCst), 1);
    assert_eq!(
        widget_ua_seen.lock().map(|g| g.clone()).unwrap_or_default(),
        TEST_LINUX_SAFARI_UA,
        "Cross-origin CAPTCHA widget must see the exact same WebKit UA as top-level document"
    );

    site_stop.store(true, Ordering::Relaxed);
    widget_stop.store(true, Ordering::Relaxed);
    let _ = fs::remove_dir_all(&filter_dir);
}
