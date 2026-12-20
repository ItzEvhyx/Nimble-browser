#![cfg(target_os = "linux")]

use std::cell::{Cell, RefCell};
use std::io::{Read, Write};
use std::net::{TcpListener, TcpStream};
use std::rc::Rc;
use std::sync::{
    Arc,
    atomic::{AtomicBool, Ordering},
};
use std::thread;
use std::time::{Duration, Instant};

use glib::prelude::*;
use gtk::prelude::*;
use nimble_lib::fixture::LoopbackFixtureServer;
use nimble_lib::ipc_validation::{
    MAX_ADDRESS_INPUT_BYTES, MAX_AUTH_IPC_BYTES, MAX_SHIELDS_IPC_BYTES, MAX_SPELL_IPC_BYTES,
    parse_hostile_auth_ipc, parse_hostile_shields_ipc, parse_hostile_spell_ipc,
    parse_hostile_zoom_ipc, validate_ipc_text_bound,
};
use nimble_lib::sandbox::configure_linux_web_context;
use nimble_lib::security::{
    is_allowed_content_subresource_url, is_allowed_popup_url, is_allowed_top_level_web_navigation,
    is_internal_browser_url, is_web_navigation_to_internal_fixture,
};
use webkit2gtk::{
    LoadEvent, NavigationPolicyDecision, NavigationPolicyDecisionExt, PolicyDecisionExt,
    PolicyDecisionType, SettingsExt, URIRequestExt, UserContentManager, UserContentManagerExt,
    WebContext, WebView, WebViewExt, WebsiteDataManager,
};

struct AttackerServer {
    addr: std::net::SocketAddr,
    stop: Arc<AtomicBool>,
}

impl AttackerServer {
    fn start(html: String) -> Self {
        let listener = TcpListener::bind("127.0.0.1:0").expect("bind attacker server");
        let addr = listener.local_addr().expect("attacker local addr");
        let stop = Arc::new(AtomicBool::new(false));
        let stop_flag = Arc::clone(&stop);
        let body = Arc::new(html);

        thread::spawn(move || {
            for incoming in listener.incoming() {
                if stop_flag.load(Ordering::Relaxed) {
                    break;
                }
                let Ok(mut stream) = incoming else {
                    break;
                };
                let body_clone = Arc::clone(&body);
                thread::spawn(move || {
                    let mut buf = [0u8; 2048];
                    let _ = stream.read(&mut buf);
                    let resp = format!(
                        "HTTP/1.1 200 OK\r\nContent-Type: text/html; charset=utf-8\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
                        body_clone.len(),
                        body_clone
                    );
                    let _ = stream.write_all(resp.as_bytes());
                    let _ = stream.flush();
                });
            }
        });

        Self { addr, stop }
    }

    fn url(&self) -> String {
        format!("http://{}/", self.addr)
    }
}

impl Drop for AttackerServer {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Relaxed);
        let _ = TcpStream::connect_timeout(&self.addr, Duration::from_millis(50));
    }
}

fn pump_until(timeout: Duration, mut pred: impl FnMut() -> bool) -> bool {
    let start = Instant::now();
    while start.elapsed() < timeout {
        if pred() {
            return true;
        }
        while gtk::events_pending() {
            gtk::main_iteration_do(false);
        }
        thread::sleep(Duration::from_millis(10));
    }
    pred()
}

fn eval_js_string(view: &WebView, script: &str) -> Option<String> {
    let out: Rc<RefCell<Option<String>>> = Rc::new(RefCell::new(None));
    let done = Rc::new(Cell::new(false));
    let out_cb = Rc::clone(&out);
    let done_cb = Rc::clone(&done);

    #[allow(deprecated)]
    view.run_javascript(script, None::<&gio::Cancellable>, move |res| {
        if let Ok(js_res) = res
            && let Some(val) = js_res.js_value()
        {
            *out_cb.borrow_mut() = Some(val.to_string());
        }
        done_cb.set(true);
    });

    pump_until(Duration::from_secs(3), || done.get());
    out.borrow_mut().take()
}

fn raw_http_get(addr: &str, path: &str) -> String {
    let mut stream = TcpStream::connect(addr).expect("connect fixture server");
    let req = format!("GET {path} HTTP/1.1\r\nHost: {addr}\r\nConnection: close\r\n\r\n");
    stream.write_all(req.as_bytes()).expect("write request");
    let mut out = String::new();
    stream.read_to_string(&mut out).expect("read response");
    out
}

#[test]
fn internal_pages_blocked_from_web_content_and_hostile_renderer_ipc_hardened() {
    // 1. Verify LoopbackFixtureServer serves strict CSP, X-Frame-Options: DENY, and zero inline <script>.
    let fixture = LoopbackFixtureServer::start().expect("start fixture server");
    let fixture_url = fixture.url();
    let fixture_addr = fixture_url
        .trim_start_matches("http://")
        .trim_end_matches('/');

    let new_tab_resp = raw_http_get(fixture_addr, "/new-tab");
    assert!(
        new_tab_resp.contains("X-Frame-Options: DENY"),
        "fixture /new-tab missing X-Frame-Options: DENY"
    );
    assert!(
        new_tab_resp.contains("Content-Security-Policy: default-src 'none'; script-src 'self';"),
        "fixture /new-tab missing strict CSP"
    );
    assert!(
        new_tab_resp.contains("frame-ancestors 'none'"),
        "fixture /new-tab missing frame-ancestors 'none'"
    );
    assert!(
        new_tab_resp.contains("X-Content-Type-Options: nosniff"),
        "fixture /new-tab missing nosniff"
    );
    assert!(
        new_tab_resp.contains("Cross-Origin-Resource-Policy: same-origin"),
        "fixture /new-tab missing CORP: same-origin"
    );
    assert!(
        new_tab_resp.contains(r#"<script src="/new-tab.js" defer></script>"#),
        "fixture /new-tab must load external /new-tab.js instead of inline script"
    );

    let js_resp = raw_http_get(fixture_addr, "/new-tab.js");
    assert!(js_resp.contains("Content-Type: application/javascript"));
    assert!(js_resp.contains("X-Content-Type-Options: nosniff"));

    // 2. Hostile-renderer IPC fuzzing across all 4 isolated-world handlers + command bounds.
    let hostile_inputs = [
        "",
        "null",
        "{",
        "[]",
        r#"{"kind":"check","seq":1,"words":"not-an-array"}"#,
        r#"{"username":"a","password":"b","url":"https://bank.example/login"}"#,
        "javascript:alert(1)",
        "domain:<img src=x onerror=alert(1)>",
        "url:file:///etc/passwd",
        "url:tauri://localhost/index.html",
    ];
    for payload in hostile_inputs {
        let _ = parse_hostile_spell_ipc(payload);
        let _ = parse_hostile_zoom_ipc(payload, true);
        assert!(parse_hostile_auth_ipc(payload, "https://evil.example/page", true).is_none());
        assert!(parse_hostile_shields_ipc(payload).is_none());
    }
    assert!(parse_hostile_spell_ipc(&"A".repeat(MAX_SPELL_IPC_BYTES + 128)).is_none());
    assert!(
        parse_hostile_auth_ipc(
            &"B".repeat(MAX_AUTH_IPC_BYTES + 128),
            "https://evil.example/",
            true
        )
        .is_none()
    );
    assert!(parse_hostile_shields_ipc(&"C".repeat(MAX_SHIELDS_IPC_BYTES + 128)).is_none());
    assert!(validate_ipc_text_bound("ok\0nul", MAX_ADDRESS_INPUT_BYTES, "addr").is_err());
    assert!(
        validate_ipc_text_bound(
            &"x".repeat(MAX_ADDRESS_INPUT_BYTES + 1),
            MAX_ADDRESS_INPUT_BYTES,
            "addr"
        )
        .is_err()
    );

    // 3. Static policy checks for all internal page URLs.
    let fixture_new_tab = format!("{fixture_url}new-tab");
    for internal in [
        "nimble://settings",
        "about:settings",
        "about:downloads",
        "about:history",
        "tauri://localhost/index.html",
        "http://tauri.localhost/index.html",
        "https://tauri.localhost/index.html",
        "http://ipc.localhost/invoke",
        "blob:http://tauri.localhost/uuid",
    ] {
        assert!(
            is_internal_browser_url(internal, Some(&fixture_url)),
            "expected internal URL detection for `{internal}`"
        );
        assert!(
            !is_allowed_top_level_web_navigation(internal),
            "top-level web nav must block `{internal}`"
        );
        assert!(
            !is_allowed_content_subresource_url(internal),
            "subframe nav must block `{internal}`"
        );
        assert!(
            !is_allowed_popup_url(internal),
            "popup nav must block `{internal}`"
        );
    }
    assert!(is_web_navigation_to_internal_fixture(
        &fixture_new_tab,
        Some("https://attacker.example/"),
        &fixture_url
    ));
    assert!(!is_web_navigation_to_internal_fixture(
        &fixture_new_tab,
        Some("about:blank"),
        &fixture_url
    ));

    // 4. Live sandboxed WebKitGTK verification: attacker web page tries navigation, <iframe>,
    //    window.open, and direct webkit.messageHandlers / __TAURI__ probing.
    gtk::init().expect("gtk init");

    let attacker_html = format!(
        r#"<!doctype html>
<html>
<head><title>Attacker Page</title></head>
<body>
  <iframe id="f-nimble" src="nimble://settings"></iframe>
  <iframe id="f-about" src="about:settings"></iframe>
  <iframe id="f-tauri" src="http://tauri.localhost/"></iframe>
  <iframe id="f-fixture" src="{fixture_new_tab}"></iframe>
  <script>
    window.__results = {{
      hasTauri: typeof window.__TAURI__ !== "undefined" || typeof window.__TAURI_INTERNALS__ !== "undefined",
      hasWebkitHandlers: Boolean(window.webkit && window.webkit.messageHandlers && (
        window.webkit.messageHandlers.nimbleAuth ||
        window.webkit.messageHandlers.nimbleSpell ||
        window.webkit.messageHandlers.nimbleZoom ||
        window.webkit.messageHandlers.nimbleShields
      )),
      popNimble: window.open("nimble://settings", "_blank") !== null,
      popAbout: window.open("about:settings", "_blank") !== null,
      popTauri: window.open("http://tauri.localhost/", "_blank") !== null,
      popFixture: window.open("{fixture_new_tab}", "_blank") !== null
    }};
  </script>
</body>
</html>"#
    );
    let attacker = AttackerServer::start(attacker_html);
    let attacker_url = attacker.url();

    let dm = WebsiteDataManager::new_ephemeral();
    let context = WebContext::with_website_data_manager(&dm);
    configure_linux_web_context(&context);

    let ucm = UserContentManager::new();
    // Register Nimble's isolated-world script message handlers identically to production.
    for name in ["nimbleSpell", "nimbleZoom", "nimbleAuth", "nimbleShields"] {
        assert!(ucm.register_script_message_handler_in_world(name, "nimble_internal"));
    }

    let wv = WebView::builder()
        .web_context(&context)
        .user_content_manager(&ucm)
        .build();
    if let Some(settings) = WebViewExt::settings(&wv) {
        settings.set_javascript_can_open_windows_automatically(true);
    }

    let blocked_navs: Rc<RefCell<Vec<String>>> = Rc::new(RefCell::new(Vec::new()));
    let blocked_popups: Rc<RefCell<Vec<String>>> = Rc::new(RefCell::new(Vec::new()));

    let fixture_base_policy = fixture_url.clone();
    let blocked_navs_cb = Rc::clone(&blocked_navs);
    wv.connect_decide_policy(move |view, decision, decision_type| {
        if decision_type == PolicyDecisionType::NavigationAction
            && let Some(nav_decision) = decision.dynamic_cast_ref::<NavigationPolicyDecision>()
            && let Some(mut action) = nav_decision.navigation_action()
            && let Some(uri) = action.request().and_then(|r| r.uri())
        {
            let cur = view.uri().map(|u| u.to_string());
            let allowed = if action.frame_name().is_some() {
                is_allowed_content_subresource_url(uri.as_str())
            } else {
                is_allowed_top_level_web_navigation(uri.as_str())
            };
            if !allowed
                || is_web_navigation_to_internal_fixture(
                    uri.as_str(),
                    cur.as_deref(),
                    &fixture_base_policy,
                )
            {
                blocked_navs_cb.borrow_mut().push(uri.to_string());
                decision.ignore();
                return true;
            }
        }
        false
    });

    let fixture_base_create = fixture_url.clone();
    let blocked_popups_cb = Rc::clone(&blocked_popups);
    wv.connect_create(move |view, action| {
        let target = action
            .request()
            .and_then(|r| r.uri())
            .map(|u| u.to_string())
            .unwrap_or_default();
        let opener = view.uri().map(|u| u.to_string());
        if !is_allowed_popup_url(&target)
            || is_web_navigation_to_internal_fixture(
                &target,
                opener.as_deref(),
                &fixture_base_create,
            )
        {
            blocked_popups_cb.borrow_mut().push(target);
            return None;
        }
        None
    });

    let window = gtk::Window::new(gtk::WindowType::Toplevel);
    window.set_default_size(640, 480);
    window.add(&wv);
    window.show_all();

    let finished = Rc::new(Cell::new(false));
    let finished_cb = Rc::clone(&finished);
    wv.connect_load_changed(move |_, ev| {
        if ev == LoadEvent::Finished {
            finished_cb.set(true);
        }
    });

    wv.load_uri(&attacker_url);
    assert!(
        pump_until(Duration::from_secs(10), || finished.get()),
        "attacker page failed to load"
    );

    let results_json = eval_js_string(&wv, "JSON.stringify(window.__results)")
        .expect("evaluate attacker probe results");
    let results: serde_json::Value =
        serde_json::from_str(&results_json).expect("parse attacker probe JSON");

    assert_eq!(
        results["hasTauri"], false,
        "web content must never see __TAURI__"
    );
    assert_eq!(
        results["hasWebkitHandlers"], false,
        "web content must never see isolated-world webkit.messageHandlers"
    );
    assert_eq!(
        results["popNimble"], false,
        "window.open(nimble://) must be blocked"
    );
    assert_eq!(
        results["popAbout"], false,
        "window.open(about:settings) must be blocked"
    );
    assert_eq!(
        results["popTauri"], false,
        "window.open(http://tauri.localhost/) must be blocked"
    );
    assert_eq!(
        results["popFixture"], false,
        "window.open(internal fixture) must be blocked"
    );

    // Verify top-level JS navigation to internal fixture server is blocked and stays on attacker URL.
    let _ = eval_js_string(
        &wv,
        &format!("window.location.href = '{fixture_new_tab}'; 'ok'"),
    );
    pump_until(Duration::from_millis(400), || {
        blocked_navs
            .borrow()
            .iter()
            .any(|u| u.starts_with(&fixture_url))
    });
    let current_after = wv.uri().map(|u| u.to_string()).unwrap_or_default();
    assert_eq!(
        current_after, attacker_url,
        "web navigation to internal fixture must remain blocked on attacker origin"
    );
    assert!(
        blocked_navs
            .borrow()
            .iter()
            .any(|u| u.starts_with(&fixture_url)),
        "expected internal fixture iframe/navigation to be intercepted and blocked; saw {:?}",
        blocked_navs.borrow()
    );

    // Verify fixture iframe did NOT load internal content.
    let iframe_access = eval_js_string(
        &wv,
        "(() => { try { const d = document.getElementById('f-fixture').contentDocument; return d ? (d.title || 'empty') : 'null'; } catch (e) { return 'blocked'; } })()",
    )
    .unwrap_or_default();
    assert_ne!(
        iframe_access, "New tab",
        "internal fixture /new-tab must never render inside an attacker iframe"
    );

    window.close();
}
