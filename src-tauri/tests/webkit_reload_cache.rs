#![cfg(target_os = "linux")]

use std::cell::{Cell, RefCell};
use std::env;
use std::fs;
use std::io::{Read, Write};
use std::net::{SocketAddr, TcpListener, TcpStream};
use std::rc::Rc;
use std::sync::{
    Arc,
    atomic::{AtomicBool, AtomicUsize, Ordering},
};
use std::thread;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use gtk::prelude::{ContainerExt, GtkWindowExt, WidgetExt};
use webkit2gtk::{LoadEvent, WebContext, WebView, WebViewExt, WebsiteDataManager};

struct CacheFixtureServer {
    addr: SocketAddr,
    stop: Arc<AtomicBool>,
    version: Arc<AtomicUsize>,
    doc_hits: Arc<AtomicUsize>,
    sub_hits: Arc<AtomicUsize>,
}

impl CacheFixtureServer {
    fn start() -> Self {
        let listener = TcpListener::bind("127.0.0.1:0").expect("bind loopback cache fixture");
        let addr = listener.local_addr().expect("fixture addr");
        let stop = Arc::new(AtomicBool::new(false));
        let version = Arc::new(AtomicUsize::new(1));
        let doc_hits = Arc::new(AtomicUsize::new(0));
        let sub_hits = Arc::new(AtomicUsize::new(0));

        let stop_t = Arc::clone(&stop);
        let ver_t = Arc::clone(&version);
        let doc_t = Arc::clone(&doc_hits);
        let sub_t = Arc::clone(&sub_hits);

        thread::spawn(move || {
            for incoming in listener.incoming() {
                if stop_t.load(Ordering::Relaxed) {
                    break;
                }
                let Ok(mut stream) = incoming else {
                    break;
                };
                let ver = ver_t.load(Ordering::SeqCst);
                let mut buf = [0_u8; 4096];
                let _ = stream.set_read_timeout(Some(Duration::from_millis(250)));
                let n = stream.read(&mut buf).unwrap_or(0);
                let req = String::from_utf8_lossy(&buf[..n]);
                let path = req
                    .lines()
                    .next()
                    .and_then(|line| line.split_whitespace().nth(1))
                    .unwrap_or("/");

                let (content_type, body) = if path == "/sub.js" {
                    sub_t.fetch_add(1, Ordering::SeqCst);
                    (
                        "application/javascript; charset=utf-8",
                        format!("window.__SUB_VER = 'v{ver}';"),
                    )
                } else {
                    doc_t.fetch_add(1, Ordering::SeqCst);
                    (
                        "text/html; charset=utf-8",
                        format!(
                            "<!doctype html><html><head><title>loading</title>\
                             <script src=\"/sub.js\"></script></head><body>\
                             <script>\
                             if (!localStorage.getItem('nimble_keep')) localStorage.setItem('nimble_keep', 'saved');\
                             document.title = 'v{ver}:' + (window.__SUB_VER || 'missing') + ':' + localStorage.getItem('nimble_keep');\
                             </script></body></html>"
                        ),
                    )
                };

                let response = format!(
                    "HTTP/1.1 200 OK\r\n\
                     Content-Type: {content_type}\r\n\
                     Cache-Control: public, max-age=3600\r\n\
                     Content-Length: {}\r\n\
                     Connection: close\r\n\r\n\
                     {body}",
                    body.len()
                );
                let _ = stream.write_all(response.as_bytes());
                let _ = stream.flush();
            }
        });

        Self {
            addr,
            stop,
            version,
            doc_hits,
            sub_hits,
        }
    }

    fn url(&self) -> String {
        format!("http://{}/", self.addr)
    }
}

impl Drop for CacheFixtureServer {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Relaxed);
        let _ = TcpStream::connect_timeout(&self.addr, Duration::from_millis(50));
    }
}

fn pump_until(timeout: Duration, mut cond: impl FnMut() -> bool) -> bool {
    let start = Instant::now();
    while start.elapsed() < timeout {
        while gtk::events_pending() {
            gtk::main_iteration_do(false);
        }
        if cond() {
            return true;
        }
        thread::sleep(Duration::from_millis(10));
    }
    while gtk::events_pending() {
        gtk::main_iteration_do(false);
    }
    cond()
}

#[test]
fn verifies_webkit_live_force_reload_and_hidden_sleeping_wake_cache_bypass() {
    if env::var_os("DISPLAY").is_none() && env::var_os("WAYLAND_DISPLAY").is_none() {
        return;
    }
    if gtk::init().is_err() {
        return;
    }

    let server = CacheFixtureServer::start();
    let stamp = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap()
        .as_nanos();
    let profile_dir = env::temp_dir().join(format!("nimble-webkit-cache-test-{stamp}"));
    let data_dir = profile_dir.join("data");
    let cache_dir = profile_dir.join("cache");
    fs::create_dir_all(&data_dir).unwrap();
    fs::create_dir_all(&cache_dir).unwrap();

    let manager: WebsiteDataManager = WebsiteDataManager::builder()
        .base_data_directory(data_dir.to_string_lossy().as_ref())
        .base_cache_directory(cache_dir.to_string_lossy().as_ref())
        .build();
    let context = WebContext::with_website_data_manager(&manager);

    let host_window = gtk::Window::new(gtk::WindowType::Toplevel);
    host_window.set_default_size(640, 480);

    // 1. Initial load populates disk cache for both document `/` and cacheable subresource `/sub.js`.
    let wv1 = WebView::with_context(&context);
    host_window.add(&wv1);
    let finished_count = Rc::new(Cell::new(0_usize));
    let wv1_title = Rc::new(RefCell::new(String::new()));
    {
        let t = Rc::clone(&wv1_title);
        wv1.connect_title_notify(move |view| {
            *t.borrow_mut() = view.title().map(|s| s.to_string()).unwrap_or_default();
        });
    }
    {
        let fc = Rc::clone(&finished_count);
        wv1.connect_load_changed(move |_, ev| {
            if ev == LoadEvent::Finished {
                fc.set(fc.get() + 1);
            }
        });
    }
    wv1.load_uri(&server.url());
    assert!(
        pump_until(Duration::from_secs(10), || {
            finished_count.get() >= 1 && *wv1_title.borrow() == "v1:v1:saved"
        }),
        "initial load should render v1:v1:saved, got {:?}",
        wv1_title.borrow()
    );
    assert!(server.doc_hits.load(Ordering::SeqCst) >= 1);
    assert!(server.sub_hits.load(Ordering::SeqCst) >= 1);

    // 2. Bump server to v2. Ordinary reload uses cached subresource, whereas forced reload via
    //    `reload_bypass_cache()` must reach the origin for both document and subresource while
    //    preserving localStorage.
    server.version.store(2, Ordering::SeqCst);
    let before_normal_finish = finished_count.get();
    wv1.reload();
    assert!(
        pump_until(Duration::from_secs(10), || {
            finished_count.get() > before_normal_finish
        }),
        "normal reload should finish"
    );

    let doc_before_force = server.doc_hits.load(Ordering::SeqCst);
    let sub_before_force = server.sub_hits.load(Ordering::SeqCst);
    let before_force_finish = finished_count.get();
    wv1.reload_bypass_cache();
    assert!(
        pump_until(Duration::from_secs(10), || {
            finished_count.get() > before_force_finish && *wv1_title.borrow() == "v2:v2:saved"
        }),
        "reload_bypass_cache must refresh both document and cacheable subresource to v2:v2:saved, got {:?}",
        wv1_title.borrow()
    );
    assert!(
        server.doc_hits.load(Ordering::SeqCst) > doc_before_force,
        "forced reload must reach origin for document"
    );
    assert!(
        server.sub_hits.load(Ordering::SeqCst) > sub_before_force,
        "forced reload must reach origin for cacheable subresource"
    );

    // 3. Simulate tab sleep (destroy live WebView), bump server to v3, and wake in background
    //    (hidden WebView) using the one-shot Committed -> reload_bypass_cache() path.
    host_window.remove(&wv1);
    drop(wv1);
    server.version.store(3, Ordering::SeqCst);

    let doc_before_wake = server.doc_hits.load(Ordering::SeqCst);
    let sub_before_wake = server.sub_hits.load(Ordering::SeqCst);

    let wv2 = WebView::with_context(&context);
    host_window.add(&wv2);
    wv2.hide();
    assert!(!wv2.is_visible());

    let bypass_pending = Rc::new(Cell::new(true));
    let bypass_triggered = Rc::new(Cell::new(false));
    let wv2_title = Rc::new(RefCell::new(String::new()));
    {
        let lt = Rc::clone(&wv2_title);
        wv2.connect_title_notify(move |view| {
            *lt.borrow_mut() = view.title().map(|s| s.to_string()).unwrap_or_default();
        });
    }
    {
        let bp = Rc::clone(&bypass_pending);
        let bt = Rc::clone(&bypass_triggered);
        wv2.connect_load_changed(move |view, ev| {
            if ev == LoadEvent::Committed && bp.replace(false) {
                bt.set(true);
                let v = view.clone();
                glib::idle_add_local_once(move || {
                    v.reload_bypass_cache();
                });
            }
        });
    }
    wv2.load_uri(&server.url());
    assert!(
        pump_until(Duration::from_secs(10), || {
            bypass_triggered.get() && *wv2_title.borrow() == "v3:v3:saved"
        }),
        "background sleeping wake + bypass reload must reach origin for v3:v3:saved, got {:?}",
        wv2_title.borrow()
    );
    assert!(
        !wv2.is_visible(),
        "woken background tab must remain hidden in the background"
    );
    assert!(
        server.doc_hits.load(Ordering::SeqCst) > doc_before_wake,
        "sleeping wake force reload must reach origin for document"
    );
    assert!(
        server.sub_hits.load(Ordering::SeqCst) > sub_before_wake,
        "sleeping wake force reload must reach origin for cacheable subresource"
    );

    host_window.close();
    let _ = fs::remove_dir_all(&profile_dir);
}
