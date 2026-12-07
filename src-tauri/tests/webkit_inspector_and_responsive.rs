#![cfg(target_os = "linux")]

use std::cell::{Cell, RefCell};
use std::env;
use std::fs;
use std::io::{Read, Write};
use std::net::{SocketAddr, TcpListener, TcpStream};
use std::rc::Rc;
use std::sync::{
    Arc,
    atomic::{AtomicBool, Ordering},
};
use std::thread;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use gdk::prelude::SeatExt;
use gtk::prelude::{
    AdjustmentExt, BoxExt, ContainerExt, FixedExt, GtkWindowExt, ScrolledWindowExt, ViewportExt,
    WidgetExt,
};
use webkit2gtk::{
    LoadEvent, SettingsExt, WebContext, WebInspectorExt, WebView, WebViewExt, WebsiteDataManager,
};

struct ResponsiveFixtureServer {
    addr: SocketAddr,
    stop: Arc<AtomicBool>,
}

impl ResponsiveFixtureServer {
    fn start() -> Self {
        let listener = TcpListener::bind("127.0.0.1:0").expect("bind loopback responsive fixture");
        let addr = listener.local_addr().expect("fixture addr");
        let stop = Arc::new(AtomicBool::new(false));
        let stop_t = Arc::clone(&stop);

        thread::spawn(move || {
            for incoming in listener.incoming() {
                if stop_t.load(Ordering::Relaxed) {
                    break;
                }
                let Ok(mut stream) = incoming else {
                    break;
                };
                let mut buf = [0_u8; 4096];
                let _ = stream.set_read_timeout(Some(Duration::from_millis(250)));
                let _ = stream.read(&mut buf);

                let body = r#"<!doctype html>
<html>
<head>
<meta charset="utf-8">
<meta name="viewport" content="width=device-width, initial-scale=1">
<title>init</title>
<style>
  html, body { margin: 0; padding: 0; width: 100%; height: 100%; overflow: hidden; }
  #mq::after { content: "base"; }
  @media (max-width: 480px) { #mq::after { content: "mobile"; } }
  @media (min-width: 700px) and (max-width: 900px) { #mq::after { content: "tablet"; } }
  @media (min-width: 1200px) { #mq::after { content: "desktop"; } }
  #btn-a {
    position: fixed;
    left: 100px;
    top: 120px;
    width: 80px;
    height: 40px;
    border: 0;
    padding: 0;
    background: #3366ff;
  }
  #btn-b {
    position: fixed;
    left: 1300px;
    top: 800px;
    width: 80px;
    height: 40px;
    border: 0;
    padding: 0;
    background: #22aa66;
  }
</style>
</head>
<body>
<div id="mq"></div>
<button id="btn-a" type="button">A</button>
<button id="btn-b" type="button">B</button>
<script>
  window.__lastClick = "none";
  for (const id of ["btn-a", "btn-b"]) {
    document.getElementById(id).addEventListener("click", (ev) => {
      window.__lastClick = `${ev.target.id}:${Math.round(ev.clientX)},${Math.round(ev.clientY)}`;
      report();
    });
  }
  function report() {
    const mq = getComputedStyle(document.getElementById("mq"), "::after").content.replace(/"/g, "");
    const mMobile = window.matchMedia("(max-width: 480px)").matches ? 1 : 0;
    const mTablet = window.matchMedia("(min-width: 700px) and (max-width: 900px)").matches ? 1 : 0;
    const mDesktop = window.matchMedia("(min-width: 1200px)").matches ? 1 : 0;
    document.title = `${window.innerWidth}x${window.innerHeight}|${mq}|${mMobile}${mTablet}${mDesktop}|${window.__lastClick}`;
  }
  window.addEventListener("resize", report);
  report();
</script>
</body>
</html>"#;

                let response = format!(
                    "HTTP/1.1 200 OK\r\n\
                     Content-Type: text/html; charset=utf-8\r\n\
                     Content-Length: {}\r\n\
                     Connection: close\r\n\r\n\
                     {body}",
                    body.len()
                );
                let _ = stream.write_all(response.as_bytes());
                let _ = stream.flush();
            }
        });

        Self { addr, stop }
    }

    fn url(&self) -> String {
        format!("http://{}/", self.addr)
    }
}

impl Drop for ResponsiveFixtureServer {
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

fn pump_for(duration: Duration) {
    let start = Instant::now();
    while start.elapsed() < duration {
        while gtk::events_pending() {
            gtk::main_iteration_do(false);
        }
        thread::sleep(Duration::from_millis(10));
    }
}

/// Dispatches a real GDK left-button press+release at `(x, y)` in `target_widget`'s local coordinates.
fn dispatch_widget_click(widget: &WebView, x: f64, y: f64) {
    let Some(gdk_win) = widget.window() else {
        panic!("WebView must be realized with a GdkWindow for pointer mapping verification");
    };
    let pointer = gdk_win
        .display()
        .default_seat()
        .and_then(|seat| seat.pointer());

    let mut press = gdk::Event::new(gdk::EventType::ButtonPress);
    if let Some(ev) = press.downcast_mut::<gdk::EventButton>() {
        let raw = ev.as_mut();
        raw.window = glib::translate::ToGlibPtr::to_glib_full(&gdk_win);
        if let Some(ref dev) = pointer {
            raw.device = glib::translate::ToGlibPtr::to_glib_none(dev).0;
        }
        raw.send_event = 1;
        raw.time = 0;
        raw.x = x;
        raw.y = y;
        raw.button = 1;
        raw.state = 0;
    }
    gtk::main_do_event(&mut press);

    let mut release = gdk::Event::new(gdk::EventType::ButtonRelease);
    if let Some(ev) = release.downcast_mut::<gdk::EventButton>() {
        let raw = ev.as_mut();
        raw.window = glib::translate::ToGlibPtr::to_glib_full(&gdk_win);
        if let Some(ref dev) = pointer {
            raw.device = glib::translate::ToGlibPtr::to_glib_none(dev).0;
        }
        raw.send_event = 1;
        raw.time = 0;
        raw.x = x;
        raw.y = y;
        raw.button = 1;
        raw.state = gdk::ModifierType::BUTTON1_MASK.bits();
    }
    gtk::main_do_event(&mut release);
}

#[test]
fn verifies_webkit_right_dock_lifecycle_detach_fallback_and_responsive_viewport_mapping() {
    if env::var_os("DISPLAY").is_none() && env::var_os("WAYLAND_DISPLAY").is_none() {
        return;
    }
    if gtk::init().is_err() {
        return;
    }

    let server = ResponsiveFixtureServer::start();
    let stamp = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap()
        .as_nanos();
    let profile_dir = env::temp_dir().join(format!("nimble-inspector-test-{stamp}"));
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
    host_window.set_default_size(1200, 720);
    host_window.set_resizable(true);

    let fixed = gtk::Fixed::new();
    fixed.set_size_request(1200, 720);
    host_window.add(&fixed);

    let wv = WebView::with_context(&context);
    if let Some(settings) = WebViewExt::settings(&wv) {
        settings.set_enable_developer_extras(true);
    }
    wv.set_size_request(1200, 720);
    fixed.put(&wv, 0, 0);

    let title = Rc::new(RefCell::new(String::new()));
    let loaded = Rc::new(Cell::new(false));
    {
        let t = Rc::clone(&title);
        wv.connect_title_notify(move |v| {
            *t.borrow_mut() = v.title().map(|s| s.to_string()).unwrap_or_default();
        });
    }
    {
        let l = Rc::clone(&loaded);
        wv.connect_load_changed(move |_, ev| {
            if ev == LoadEvent::Finished {
                l.set(true);
            }
        });
    }

    let dock_box = gtk::Box::new(gtk::Orientation::Vertical, 0);
    dock_box.set_size_request(400, 720);
    fixed.put(&dock_box, 800, 0);

    let closed_count = Rc::new(Cell::new(0_usize));
    let open_window_count = Rc::new(Cell::new(0_usize));
    let want_dock = Rc::new(Cell::new(true));

    let inspector = wv.inspector().expect("WebView has WebInspector");
    {
        let dock_box = dock_box.clone();
        let want_dock = Rc::clone(&want_dock);
        inspector.connect_attach(move |insp| {
            if want_dock.get()
                && let Some(iwv) = insp.web_view()
            {
                if let Some(parent) = iwv.parent()
                    && let Ok(container) = glib::object::Cast::downcast::<gtk::Container>(parent)
                {
                    container.remove(&iwv);
                }
                dock_box.pack_start(&iwv, true, true, 0);
                iwv.show();
                dock_box.show();
                return true;
            }
            false
        });
    }
    {
        let dock_box = dock_box.clone();
        let want_dock = Rc::clone(&want_dock);
        let open_window_count = Rc::clone(&open_window_count);
        inspector.connect_open_window(move |insp| {
            open_window_count.set(open_window_count.get() + 1);
            if want_dock.get()
                && let Some(iwv) = insp.web_view()
            {
                if let Some(parent) = iwv.parent()
                    && let Ok(container) = glib::object::Cast::downcast::<gtk::Container>(parent)
                {
                    container.remove(&iwv);
                }
                dock_box.pack_start(&iwv, true, true, 0);
                iwv.show();
                dock_box.show();
                return true;
            }
            false
        });
    }
    {
        let dock_box = dock_box.clone();
        inspector.connect_detach(move |insp| {
            if let Some(iwv) = insp.web_view()
                && iwv.parent().is_some_and(|p| p == dock_box)
            {
                dock_box.remove(&iwv);
            }
            dock_box.hide();
            false
        });
    }
    {
        let dock_box = dock_box.clone();
        let closed_count = Rc::clone(&closed_count);
        inspector.connect_closed(move |insp| {
            closed_count.set(closed_count.get() + 1);
            if let Some(iwv) = insp.web_view()
                && iwv.parent().is_some_and(|p| p == dock_box)
            {
                dock_box.remove(&iwv);
            }
            dock_box.hide();
        });
    }

    host_window.show_all();
    dock_box.hide();

    wv.load_uri(&server.url());
    assert!(
        pump_until(Duration::from_secs(10), || {
            loaded.get() && title.borrow().starts_with("1200x720|desktop|001|")
        }),
        "initial load should report 1200x720 desktop, got {}",
        title.borrow()
    );

    // 1. Open right-docked inspector and shrink page width beside the 400px dock + 8px divider.
    wv.set_size_request(792, 720);
    inspector.show();
    assert!(
        pump_until(Duration::from_secs(5), || {
            inspector.is_attached()
                && dock_box.children().len() == 1
                && title.borrow().starts_with("792x720|tablet|010|")
        }),
        "docked inspector should attach and resize page to 792x720, got {} (dock_children={})",
        title.borrow(),
        dock_box.children().len()
    );

    // 2. Host live WebView inside the responsive 1:1 ScrolledWindow stage while inspector stays docked.
    let stage = gtk::ScrolledWindow::new(gtk::Adjustment::NONE, gtk::Adjustment::NONE);
    stage.set_policy(gtk::PolicyType::Automatic, gtk::PolicyType::Automatic);
    stage.set_overlay_scrolling(false);
    stage.set_size_request(792, 680);

    let viewport = gtk::Viewport::new(gtk::Adjustment::NONE, gtk::Adjustment::NONE);
    viewport.set_shadow_type(gtk::ShadowType::None);
    let stage_fixed = gtk::Fixed::new();
    viewport.add(&stage_fixed);
    stage.add(&viewport);
    fixed.put(&stage, 0, 40);

    let center_responsive = {
        let viewport = viewport.clone();
        let stage_fixed = stage_fixed.clone();
        let wv = wv.clone();
        move |rw: i32, rh: i32| {
            wv.set_size_request(rw, rh);
            stage_fixed.set_size_request(rw, rh);
            let avail_w = viewport.allocated_width();
            let offset_x = ((avail_w - rw) / 2).max(0);
            stage_fixed.move_(&wv, offset_x, 0);
            wv.queue_resize();
            stage_fixed.queue_resize();
        }
    };

    // Mobile preset: 390 x 844
    fixed.remove(&wv);
    stage_fixed.put(&wv, 0, 0);
    stage.show_all();
    pump_for(Duration::from_millis(60));
    center_responsive(390, 844);

    assert!(
        pump_until(Duration::from_secs(5), || {
            title.borrow().starts_with("390x844|mobile|100|")
        }),
        "Mobile 390x844 failed, got {}",
        title.borrow()
    );
    // Re-center once the vertical scrollbar has settled viewport's allocated width.
    center_responsive(390, 844);
    pump_for(Duration::from_millis(60));
    assert!(
        stage.hadjustment().upper() <= stage.hadjustment().page_size() + 1.0,
        "Mobile 390x844 should fit horizontally without horizontal scrollbar"
    );
    assert!(stage.vadjustment().upper() >= 844.0);

    // Verify genuine pointer click on centered Mobile 390x844 viewport hits #btn-a at (140, 140).
    let (btn_a_stage_x, btn_a_stage_y) = wv
        .translate_coordinates(&viewport, 140, 140)
        .expect("translate Mobile coordinates to viewport");
    assert!(
        btn_a_stage_x > 140,
        "Mobile 390px view should be horizontally centered inside 792px stage (got x={btn_a_stage_x})"
    );
    assert_eq!(btn_a_stage_y, 140);
    dispatch_widget_click(&wv, 140.0, 140.0);
    assert!(
        pump_until(Duration::from_secs(3), || {
            title.borrow().ends_with("|btn-a:140,140")
        }),
        "Mobile pointer click should hit btn-a at (140,140), got {}",
        title.borrow()
    );

    // Rotate Mobile -> 844 x 390
    center_responsive(844, 390);
    assert!(
        pump_until(Duration::from_secs(5), || {
            title.borrow().starts_with("844x390|tablet|010|")
        }),
        "Rotated Mobile 844x390 failed, got {}",
        title.borrow()
    );
    assert!(stage.hadjustment().upper() >= 844.0);
    assert!(stage.vadjustment().upper() <= stage.vadjustment().page_size() + 1.0);

    // Tablet preset: 768 x 1024
    center_responsive(768, 1024);
    assert!(
        pump_until(Duration::from_secs(5), || {
            title.borrow().starts_with("768x1024|tablet|010|")
        }),
        "Tablet 768x1024 failed, got {}",
        title.borrow()
    );
    assert!(stage.vadjustment().upper() >= 1024.0);

    // Desktop preset: 1440 x 900 inside 792 x 680 stage (1:1 scrollable on both axes)
    center_responsive(1440, 900);
    assert!(
        pump_until(Duration::from_secs(5), || {
            title.borrow().starts_with("1440x900|desktop|001|")
        }),
        "Desktop 1440x900 failed, got {}",
        title.borrow()
    );
    assert!(stage.hadjustment().upper() >= 1440.0);
    assert!(stage.vadjustment().upper() >= 900.0);

    // Scroll to the bottom-right region of 1440x900 and verify #btn-b at (1340, 820) maps inside
    // the visible viewport and receives genuine pointer click coordinates (1340, 820).
    let max_h = (stage.hadjustment().upper() - stage.hadjustment().page_size()).max(0.0);
    let max_v = (stage.vadjustment().upper() - stage.vadjustment().page_size()).max(0.0);
    stage.hadjustment().set_value(max_h);
    stage.vadjustment().set_value(max_v);
    pump_for(Duration::from_millis(120));
    let (btn_b_vis_x, btn_b_vis_y) = wv
        .translate_coordinates(&viewport, 1340, 820)
        .expect("translate scrolled Desktop coordinates");
    assert!(
        btn_b_vis_x >= 0 && btn_b_vis_x < 792 && btn_b_vis_y >= 0 && btn_b_vis_y < 680,
        "scrolled Desktop btn-b should lie inside visible stage viewport, got ({btn_b_vis_x}, {btn_b_vis_y})"
    );
    dispatch_widget_click(&wv, 1340.0, 820.0);
    assert!(
        pump_until(Duration::from_secs(3), || {
            title.borrow().ends_with("|btn-b:1340,820")
        }),
        "Desktop scrolled pointer click should hit btn-b at (1340,820), got {}",
        title.borrow()
    );

    // Page zoom stays independent of responsive GTK viewport dimensions.
    wv.set_zoom_level(1.25);
    assert!(
        pump_until(Duration::from_secs(3), || {
            (wv.zoom_level() - 1.25).abs() < 0.01 && wv.allocation().width() == 1440
        }),
        "page zoom should stay independent of responsive GTK viewport allocation"
    );
    wv.set_zoom_level(1.0);
    assert!(
        pump_until(Duration::from_secs(3), || {
            title.borrow().starts_with("1440x900|desktop|001|")
        }),
        "resetting page zoom should restore 1440x900 CSS px"
    );

    // Exit responsive mode: reparent back to fixed at full 792x720 while docked inspector stays open.
    stage_fixed.remove(&wv);
    stage.hide();
    wv.set_size_request(792, 720);
    fixed.put(&wv, 0, 0);
    wv.show();
    assert!(
        pump_until(Duration::from_secs(5), || {
            title.borrow().starts_with("792x720|tablet|010|")
        }),
        "exiting responsive mode should restore 792x720, got {}",
        title.borrow()
    );
    assert_eq!(dock_box.children().len(), 1);

    // 3. Close and reopen right-docked inspector cleanly.
    let closes_before = closed_count.get();
    inspector.close();
    assert!(
        pump_until(Duration::from_secs(3), || {
            closed_count.get() > closes_before && dock_box.children().is_empty()
        }),
        "closing inspector should remove dock widget and fire closed signal"
    );

    inspector.show();
    assert!(
        pump_until(Duration::from_secs(5), || {
            inspector.is_attached() && dock_box.children().len() == 1
        }),
        "reopening inspector should re-dock cleanly"
    );

    // 4. Native detached inspector fallback when docking is disabled (e.g. narrow split view).
    want_dock.set(false);
    let open_wins_before = open_window_count.get();
    inspector.detach();
    assert!(
        pump_until(Duration::from_secs(5), || {
            !inspector.is_attached()
                && dock_box.children().is_empty()
                && open_window_count.get() > open_wins_before
        }),
        "detach fallback should clear dock and hand off to WebKit native inspector window"
    );

    // Close detached fallback and verify subsequent reopen returns to right-docked mode.
    let closes_before_detached = closed_count.get();
    inspector.close();
    assert!(
        pump_until(Duration::from_secs(3), || {
            closed_count.get() > closes_before_detached
        }),
        "closing detached inspector should fire closed signal"
    );

    want_dock.set(true);
    inspector.show();
    assert!(
        pump_until(Duration::from_secs(5), || {
            inspector.is_attached() && dock_box.children().len() == 1
        }),
        "reopening after detached fallback should dock again when space allows"
    );

    inspector.close();
    pump_for(Duration::from_millis(150));

    host_window.close();
    let _ = fs::remove_dir_all(&profile_dir);
}
