#![cfg(target_os = "linux")]

//! Live Phase 4 TLS & HSTS integration tests on Linux WebKitGTK 4.1.
//!
//! Verifies:
//! 1. Regular and ephemeral WebContexts enforce `TLSErrorsPolicy::Fail`.
//! 2. A real self-signed HTTPS server triggers `connect_load_failed_with_tls_errors`,
//!    renders Nimble's no-bypass certificate error interstitial (`render_tls_error_html`),
//!    and never renders the untrusted page body.
//! 3. Nimble's Rust HTTP client (`platform::http_get_bytes` / `ureq` + `rustls`) rejects
//!    the live self-signed HTTPS server.
//! 4. Persisted HSTS policies in `<profile_dir>/hsts-storage.sqlite` survive restart and
//!    are visible to a freshly restarted `WebContext`'s `WebsiteDataManager` (`HSTS_CACHE`).

use std::fs;
use std::io::{BufRead, BufReader};
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::thread;
use std::time::{Duration, Instant};

use nimble_lib::navigation::render_tls_error_html;
use nimble_lib::platform::http_get_bytes;
use nimble_lib::sandbox::configure_linux_web_context;
use nimble_lib::storage::linux::build_persistent_context;
use soup::prelude::HSTSEnforcerExt;
use webkit2gtk::{
    TLSErrorsPolicy, WebContext, WebContextExt, WebView, WebViewExt, WebsiteDataManager,
    WebsiteDataManagerExt, WebsiteDataTypes,
};

fn unique_temp_dir(tag: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("nimble-tls-{tag}-{}", std::process::id()));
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

struct ChildGuard(Child);
impl Drop for ChildGuard {
    fn drop(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}

fn spawn_self_signed_https_server(work_dir: &Path) -> (u16, ChildGuard) {
    let cert_path = work_dir.join("selfsigned.crt");
    let key_path = work_dir.join("selfsigned.key");
    let status = Command::new("openssl")
        .args([
            "req",
            "-x509",
            "-newkey",
            "rsa:2048",
            "-nodes",
            "-keyout",
            key_path.to_str().unwrap(),
            "-out",
            cert_path.to_str().unwrap(),
            "-days",
            "1",
            "-subj",
            "/CN=127.0.0.1",
            "-addext",
            "subjectAltName=IP:127.0.0.1",
        ])
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status()
        .expect("spawn openssl to create disposable test cert");
    assert!(status.success(), "openssl cert generation failed");

    let py_server = r#"
import http.server, ssl, sys
cert, key = sys.argv[1], sys.argv[2]
class H(http.server.BaseHTTPRequestHandler):
    def do_GET(self):
        body = b"<!doctype html><html><head><title>SECRET_UNTRUSTED_BODY</title></head><body>SECRET</body></html>"
        self.send_response(200)
        self.send_header("Content-Type", "text/html")
        self.send_header("Content-Length", str(len(body)))
        self.end_headers()
        self.wfile.write(body)
    def log_message(self, *args):
        pass
srv = http.server.ThreadingHTTPServer(("127.0.0.1", 0), H)
ctx = ssl.SSLContext(ssl.PROTOCOL_TLS_SERVER)
ctx.load_cert_chain(certfile=cert, keyfile=key)
srv.socket = ctx.wrap_socket(srv.socket, server_side=True)
print(srv.server_address[1], flush=True)
srv.serve_forever()
"#;
    let mut child = Command::new("python3")
        .args([
            "-c",
            py_server,
            cert_path.to_str().unwrap(),
            key_path.to_str().unwrap(),
        ])
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .expect("spawn local self-signed HTTPS server");

    let mut line = String::new();
    {
        let stdout = child.stdout.as_mut().expect("child stdout");
        let mut reader = BufReader::new(stdout);
        reader.read_line(&mut line).expect("read TLS server port");
    }
    let port: u16 = line.trim().parse().expect("parse TLS server port");
    (port, ChildGuard(child))
}

#[test]
fn verifies_tls_rejection_interstitial_rust_http_and_persisted_hsts_across_restart() {
    if gtk::init().is_err() {
        eprintln!("Skipping WebKit TLS & HSTS integration test without a display");
        return;
    }

    let work_dir = unique_temp_dir("cert-server");
    let profile_dir = unique_temp_dir("profile");
    let (tls_port, _server_guard) = spawn_self_signed_https_server(&work_dir);
    let tls_url = format!("https://127.0.0.1:{tls_port}/");

    // 1. Verify Rust HTTP client (ureq + rustls) strictly rejects the self-signed HTTPS server.
    let rust_http_res = http_get_bytes(&tls_url, 4096, 5);
    assert!(
        rust_http_res.is_err(),
        "Rust HTTP client must reject untrusted self-signed certificate"
    );

    // 2. Verify regular & ephemeral WebContexts explicitly enforce TLSErrorsPolicy::Fail.
    let ctx = build_persistent_context(&profile_dir, false, false);
    assert_eq!(
        ctx.website_data_manager()
            .expect("data manager")
            .tls_errors_policy(),
        TLSErrorsPolicy::Fail
    );

    let eph_dm = WebsiteDataManager::new_ephemeral();
    let eph_ctx = WebContext::builder().website_data_manager(&eph_dm).build();
    configure_linux_web_context(&eph_ctx);
    assert_eq!(eph_dm.tls_errors_policy(), TLSErrorsPolicy::Fail);

    // 3. Verify live WebKitGTK TLS error blocking + no-bypass interstitial rendering.
    let view = WebView::builder().web_context(&ctx).build();
    let tls_error_fired = Arc::new(AtomicBool::new(false));
    let saw_unknown_ca = Arc::new(AtomicBool::new(false));
    {
        let fired = Arc::clone(&tls_error_fired);
        let unknown_ca = Arc::clone(&saw_unknown_ca);
        view.connect_load_failed_with_tls_errors(move |v, failing_uri, _cert, flags| {
            fired.store(true, Ordering::SeqCst);
            if flags.contains(gio::TlsCertificateFlags::UNKNOWN_CA) {
                unknown_ca.store(true, Ordering::SeqCst);
            }
            let reasons =
                vec!["The certificate authority is not trusted by the system.".to_string()];
            let html = render_tls_error_html(failing_uri, &reasons);
            assert!(html.contains("cannot be bypassed"));
            assert!(!html.to_ascii_lowercase().contains("proceed anyway"));
            v.load_alternate_html(&html, failing_uri, None);
            true
        });
    }

    view.load_uri(&tls_url);
    assert!(
        pump_until(Duration::from_secs(10), || {
            tls_error_fired.load(Ordering::SeqCst)
                && view
                    .title()
                    .is_some_and(|t| t == "Certificate Error — Nimble")
        }),
        "timed out waiting for TLS error interstitial (fired={}, title={:?})",
        tls_error_fired.load(Ordering::SeqCst),
        view.title()
    );
    assert!(
        saw_unknown_ca.load(Ordering::SeqCst),
        "expected UNKNOWN_CA TLS flag for self-signed certificate"
    );
    assert_ne!(
        view.title().as_deref(),
        Some("SECRET_UNTRUSTED_BODY"),
        "untrusted HTTPS page body must never render"
    );

    view.terminate_web_process();
    drop(view);
    drop(ctx);
    drain_glib();

    // 4. Verify persisted HSTS store in `<profile_dir>/hsts-storage.sqlite` survives restart
    //    and is recognized by a freshly restarted WebContext's WebsiteDataManager.
    let hsts_db_path = profile_dir.join("hsts-storage.sqlite");
    {
        let enforcer = soup::HSTSEnforcerDB::new(hsts_db_path.to_str().unwrap());
        let mut policy = soup::HSTSPolicy::new("hsts-persisted.example", 31_536_000, true);
        enforcer.set_policy(&mut policy);
    }
    assert!(
        hsts_db_path.is_file(),
        "persisted HSTS SQLite store must exist in profile dir"
    );

    // Reload from disk in a brand-new HSTSEnforcerDB and brand-new WebContext (simulated restart).
    {
        let reloaded_enforcer = soup::HSTSEnforcerDB::new(hsts_db_path.to_str().unwrap());
        let mut policies = reloaded_enforcer.policies(false);
        assert!(
            policies
                .iter_mut()
                .any(|p| p.domain().as_deref() == Some("hsts-persisted.example")
                    && p.includes_subdomains()),
            "persisted HSTS policy must survive restart in hsts-storage.sqlite"
        );
    }

    {
        let restarted_ctx = build_persistent_context(&profile_dir, false, false);
        let dm = restarted_ctx.website_data_manager().expect("data manager");
        let main = glib::MainContext::default();
        let hsts_entries = main
            .block_on(dm.fetch_future(WebsiteDataTypes::HSTS_CACHE))
            .expect("fetch persisted HSTS_CACHE from restarted WebContext");
        let domains: Vec<String> = hsts_entries
            .into_iter()
            .filter_map(|entry| entry.name().map(|n| n.to_string()))
            .collect();
        assert!(
            domains.iter().any(|d| d == "hsts-persisted.example"),
            "restarted WebContext WebsiteDataManager must read persisted HSTS_CACHE: {domains:?}"
        );
    }

    let _ = fs::remove_dir_all(&work_dir);
    let _ = fs::remove_dir_all(&profile_dir);
}
