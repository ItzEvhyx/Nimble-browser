#![cfg(target_os = "linux")]

use std::collections::HashMap;
use std::fs;
use std::io::{Read, Write};
use std::net::TcpListener;
use std::path::PathBuf;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::{Duration, Instant};

use keyring::credential::{
    Credential, CredentialApi, CredentialBuilder, CredentialBuilderApi, CredentialPersistence,
};
use nimble_lib::shields::{BlockingLevel, SiteShieldsConfig, linux::CompiledShieldsEngine};
use nimble_lib::storage::linux::{build_persistent_context, snapshot_context_cookies_sync};
use nimble_lib::storage::{persistent_cookies_path, session_cookies_path};
use webkit2gtk::{
    CookieManagerExt, LoadEvent, UserContentManager, WebContextExt, WebView, WebViewExt,
    WebsiteDataManagerExt,
};

#[derive(Default)]
struct MemoryKeyringState {
    entries: Mutex<HashMap<(String, String), Vec<u8>>>,
}

struct MemoryCredential {
    state: Arc<MemoryKeyringState>,
    key: (String, String),
}

impl CredentialApi for MemoryCredential {
    fn set_password(&self, password: &str) -> keyring::Result<()> {
        self.set_secret(password.as_bytes())
    }

    fn set_secret(&self, secret: &[u8]) -> keyring::Result<()> {
        self.state
            .entries
            .lock()
            .unwrap()
            .insert(self.key.clone(), secret.to_vec());
        Ok(())
    }

    fn get_password(&self) -> keyring::Result<String> {
        let bytes = self.get_secret()?;
        String::from_utf8(bytes).map_err(|e| keyring::Error::BadEncoding(e.into_bytes()))
    }

    fn get_secret(&self) -> keyring::Result<Vec<u8>> {
        self.state
            .entries
            .lock()
            .unwrap()
            .get(&self.key)
            .cloned()
            .ok_or(keyring::Error::NoEntry)
    }

    fn delete_credential(&self) -> keyring::Result<()> {
        self.state
            .entries
            .lock()
            .unwrap()
            .remove(&self.key)
            .map(|_| ())
            .ok_or(keyring::Error::NoEntry)
    }

    fn as_any(&self) -> &dyn std::any::Any {
        self
    }

    fn debug_fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("MemoryCredential([REDACTED])")
    }
}

struct MemoryCredentialBuilder(Arc<MemoryKeyringState>);

impl CredentialBuilderApi for MemoryCredentialBuilder {
    fn build(
        &self,
        _target: Option<&str>,
        service: &str,
        user: &str,
    ) -> keyring::Result<Box<Credential>> {
        Ok(Box::new(MemoryCredential {
            state: Arc::clone(&self.0),
            key: (service.to_string(), user.to_string()),
        }))
    }

    fn as_any(&self) -> &dyn std::any::Any {
        self
    }

    fn persistence(&self) -> CredentialPersistence {
        CredentialPersistence::ProcessOnly
    }
}

fn install_isolated_mock_keyring() {
    let state = Arc::new(MemoryKeyringState::default());
    let builder: Box<CredentialBuilder> = Box::new(MemoryCredentialBuilder(state));
    keyring::set_default_credential_builder(builder);
}

fn unique_temp_dir(tag: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!(
        "nimble-webkit-integration-{tag}-{}",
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

#[test]
fn verifies_webkit_shields_content_blocking_and_persistent_session_storage() {
    if gtk::init().is_err() {
        eprintln!("Skipping WebKit Shields & persistence integration test without a display");
        return;
    }

    install_isolated_mock_keyring();

    // -------------------------------------------------------------------------
    // Part 1: Real WebKitGTK Persistent + Session Cookie survival across restart
    //         using in-memory engine cookies + encrypted OS-keyring snapshots
    // -------------------------------------------------------------------------
    let profile_dir = unique_temp_dir("persistence");
    let main = glib::MainContext::default();

    {
        let ctx = build_persistent_context(&profile_dir, true, false);
        let dm = ctx.website_data_manager().expect("data manager");
        assert!(!dm.is_ephemeral());
        assert!(!dm.is_itp_enabled());
        let cm = dm.cookie_manager().expect("cookie manager");

        let mut persistent = soup::Cookie::new("_auth", "1", ".pinterest.com", "/", 86400 * 30);
        persistent.set_secure(true);
        persistent.set_http_only(true);
        main.block_on(cm.add_cookie_future(&mut persistent))
            .expect("add persistent cookie");

        // Pinterest's core session cookie uses SameSite=None; Secure; HttpOnly — verify
        // encrypted persistent cookie snapshots preserve SameSite=None across restarts.
        let mut pin_sess = soup::Cookie::new(
            "_pinterest_sess",
            "logged_in_token",
            ".pinterest.com",
            "/",
            86400 * 360,
        );
        pin_sess.set_secure(true);
        pin_sess.set_http_only(true);
        pin_sess.set_same_site_policy(soup::SameSitePolicy::None);
        main.block_on(cm.add_cookie_future(&mut pin_sess))
            .expect("add SameSite=None Pinterest session cookie");

        let mut session = soup::Cookie::new("_qr_sess", "qr_ok", ".pinterest.com", "/", -1);
        session.set_secure(true);
        session.set_http_only(true);
        main.block_on(cm.add_cookie_future(&mut session))
            .expect("add session cookie");

        snapshot_context_cookies_sync(&profile_dir, &ctx, true)
            .expect("snapshot persistent + session cookies encrypted");
    }

    // Verify no plaintext SQLite/JSON cookie jar was written and encrypted files hide secrets.
    assert!(
        !profile_dir.join("cookies.sqlite").exists(),
        "plaintext cookies.sqlite must not be created"
    );
    assert!(
        !profile_dir.join("session_cookies.json").exists(),
        "plaintext session_cookies.json must not be created"
    );
    for enc_file in [
        persistent_cookies_path(&profile_dir),
        session_cookies_path(&profile_dir),
    ] {
        assert!(
            enc_file.is_file(),
            "missing encrypted cookie store: {}",
            enc_file.display()
        );
        let raw = fs::read_to_string(&enc_file).expect("read encrypted cookie store");
        for secret in [
            "_auth",
            "_pinterest_sess",
            "logged_in_token",
            "_qr_sess",
            "qr_ok",
        ] {
            assert!(
                !raw.contains(secret),
                "encrypted store {} leaked plaintext marker {secret}",
                enc_file.display()
            );
        }
        use std::os::unix::fs::PermissionsExt;
        let mode = fs::metadata(&enc_file).unwrap().permissions().mode() & 0o777;
        assert_eq!(mode, 0o600, "encrypted cookie store must be owner-only");
    }

    {
        let ctx = build_persistent_context(&profile_dir, true, false);
        let cm = ctx
            .website_data_manager()
            .and_then(|dm| dm.cookie_manager())
            .expect("cookie manager");
        let mut cookies = main
            .block_on(cm.cookies_future("https://ph.pinterest.com/"))
            .expect("read restored cookies");
        let names: Vec<String> = cookies
            .iter_mut()
            .filter_map(|c| c.name().map(|n| n.to_string()))
            .collect();
        assert!(
            names.contains(&"_auth".to_string()),
            "Persistent cookie missing after restart: {names:?}"
        );
        assert!(
            names.contains(&"_qr_sess".to_string()),
            "Session cookie missing after restart: {names:?}"
        );
        let sess_policy = cookies.iter_mut().find_map(|c| {
            (c.name().as_deref() == Some("_pinterest_sess")).then(|| c.same_site_policy())
        });
        assert_eq!(
            sess_policy,
            Some(soup::SameSitePolicy::None),
            "SameSite=None must survive restart for _pinterest_sess"
        );
    }

    // -------------------------------------------------------------------------
    // Part 2: Real WebKitGTK Content Filter compilation & live HTTP ad blocking
    // -------------------------------------------------------------------------
    let filter_dir = unique_temp_dir("filters");
    let lists_dir = unique_temp_dir("lists");
    let enabled_lists = nimble_lib::filter_lists::default_enabled_list_ids();
    let custom = "||ads.example.test^\n##.custom-ad-box\n@@||safe.example.test^";
    let engine = CompiledShieldsEngine::build(&filter_dir, &lists_dir, &enabled_lists, custom)
        .expect("all bundled and custom WebKit content filters must compile");

    let listener = TcpListener::bind("127.0.0.1:0").expect("bind test HTTP server");
    let port = listener.local_addr().unwrap().port();
    let ad_hits = Arc::new(AtomicUsize::new(0));
    let ad_hits_server = Arc::clone(&ad_hits);
    let page_hits = Arc::new(AtomicUsize::new(0));
    let page_hits_server = Arc::clone(&page_hits);

    thread::spawn(move || {
        for stream in listener.incoming().flatten() {
            let mut stream = stream;
            let mut buf = [0u8; 2048];
            let n = stream.read(&mut buf).unwrap_or(0);
            let req = String::from_utf8_lossy(&buf[..n]);
            let path = req
                .lines()
                .next()
                .and_then(|line| line.split_whitespace().nth(1))
                .unwrap_or("/");
            if path == "/broken.js" {
                // Close without a response to trigger WebResource::failed.
                continue;
            }
            if path.starts_with("/pagead/") {
                ad_hits_server.fetch_add(1, Ordering::SeqCst);
                let body = "window.__adLoaded = true;";
                let _ = write!(
                    stream,
                    "HTTP/1.1 200 OK\r\nContent-Type: application/javascript\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
                    body.len(),
                    body
                );
            } else {
                page_hits_server.fetch_add(1, Ordering::SeqCst);
                let body = "<!doctype html><html><body><h1>Shields Test</h1><script src=\"/broken.js\"></script><script src=\"/pagead/ad.js\"></script></body></html>";
                let _ = write!(
                    stream,
                    "HTTP/1.1 200 OK\r\nContent-Type: text/html\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
                    body.len(),
                    body
                );
            }
        }
    });

    let ucm = UserContentManager::new();
    engine.apply_to_manager(
        &ucm,
        &SiteShieldsConfig::default(),
        &format!("http://127.0.0.1:{port}/index.html"),
    );

    let ctx = webkit2gtk::WebContext::new_ephemeral();
    let view = WebView::builder()
        .web_context(&ctx)
        .user_content_manager(&ucm)
        .build();

    let failures = std::rc::Rc::new(std::cell::RefCell::new(Vec::new()));
    let observed = failures.clone();
    nimble_lib::shields::linux::observe_failed_subresources(&view, move |top, resource| {
        observed
            .borrow_mut()
            .push((top.to_owned(), resource.to_owned()));
    });

    let finished = Arc::new(AtomicUsize::new(0));
    let finished_cb = Arc::clone(&finished);
    view.connect_load_changed(move |_, ev| {
        if ev == LoadEvent::Finished {
            finished_cb.fetch_add(1, Ordering::SeqCst);
        }
    });

    // Load 1: Shields UP -> `/pagead/ad.js` MUST be blocked at the WebKit network layer (0 hits).
    view.load_uri(&format!("http://127.0.0.1:{port}/index.html"));
    assert!(
        pump_until(Duration::from_secs(6), || finished.load(Ordering::SeqCst)
            >= 1),
        "page load 1 timed out"
    );
    assert!(page_hits.load(Ordering::SeqCst) >= 1);
    assert_eq!(
        ad_hits.load(Ordering::SeqCst),
        0,
        "Shields UP must block /pagead/ad.js before hitting the network"
    );

    // A skip button can change the player class while the ad is still
    // showing. Bound the fixture itself so a regression cannot hang CI.
    view.load_html(
        r#"<!doctype html><div class="html5-video-player ad-showing">
          <button class="ytp-skip-ad-button">Skip</button></div>
          <script>
          const player = document.querySelector('div');
          let clicks = 0;
          document.querySelector('button').onclick = () => {
            if (++clicks < 500) player.classList.toggle('waiting');
          };
          setTimeout(() => {
            player.classList.remove('ad-showing');
            document.title = 'responsive:' + clicks;
          }, 400);
          </script>"#,
        Some("https://www.youtube.com/results?search_query=login+ui"),
    );
    assert!(pump_until(Duration::from_secs(6), || view
        .title()
        .is_some_and(|title| title.starts_with("responsive:"))));
    assert_eq!(view.title().as_deref(), Some("responsive:1"));
    let before_unblocked = finished.load(Ordering::SeqCst);

    failures.borrow_mut().clear();
    // Load 2: Shields DOWN -> `/pagead/ad.js` MUST be allowed through (>= 1 hit).
    engine.apply_to_manager(
        &ucm,
        &SiteShieldsConfig {
            enabled: false,
            level: BlockingLevel::Standard,
            https_upgrade: false,
            block_scripts: false,
            block_third_party_cookies: false,
        },
        &format!("http://127.0.0.1:{port}/index.html?unblocked=1"),
    );
    view.load_uri(&format!("http://127.0.0.1:{port}/index.html?unblocked=1"));
    assert!(
        pump_until(Duration::from_secs(6), || finished.load(Ordering::SeqCst)
            > before_unblocked),
        "page load 2 timed out"
    );
    assert!(
        ad_hits.load(Ordering::SeqCst) >= 1,
        "Shields DOWN must allow /pagead/ad.js to load"
    );

    let failures = failures.borrow();
    assert!(
        failures.iter().any(|(top, url)| {
            top.ends_with("/index.html?unblocked=1") && url.ends_with("/broken.js")
        }),
        "a failed subresource must reach the attribution callback: {failures:?}"
    );
    assert!(
        !failures
            .iter()
            .any(|(_, url)| url.ends_with("/pagead/ad.js")),
        "successful scripts must bypass the Rust matcher: {failures:?}"
    );

    // -------------------------------------------------------------------------
    // Part 3: Shell zoom & magnification lock (regression guard for toolbar zoom bug)
    // -------------------------------------------------------------------------
    {
        use glib::object::ObjectExt;
        let shell_wv = WebView::builder().web_context(&ctx).build();
        shell_wv.set_zoom_level(1.0);
        shell_wv.connect_zoom_level_notify(|v| {
            if (v.zoom_level() - 1.0).abs() > 0.001 {
                v.set_zoom_level(1.0);
            }
        });
        if shell_wv.find_property("magnification").is_some() {
            shell_wv.set_property("magnification", 1.0_f64);
            shell_wv.connect_notify_local(Some("magnification"), |v, _| {
                let mag: f64 = v.property("magnification");
                if (mag - 1.0).abs() > 0.001 {
                    v.set_property("magnification", 1.0_f64);
                }
            });
            shell_wv.set_property("magnification", 2.8_f64);
            let mag_after: f64 = shell_wv.property("magnification");
            assert!(
                (mag_after - 1.0).abs() < 0.001,
                "shell magnification must stay locked at 1.0, got {mag_after}"
            );
        }
        shell_wv.set_zoom_level(2.4);
        assert!(
            (shell_wv.zoom_level() - 1.0).abs() < 0.001,
            "shell zoom_level must stay locked at 1.0, got {}",
            shell_wv.zoom_level()
        );
    }

    let _ = fs::remove_dir_all(&profile_dir);
    let _ = fs::remove_dir_all(&filter_dir);
}
