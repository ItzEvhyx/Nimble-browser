//! Live visual E2E benchmark for Nimble Shields v2 on Linux WebKitGTK.
//!
//! Marked `#[ignore]` so offline CI runs stay deterministic. Run explicitly with:
//! `cargo test --manifest-path src-tauri/Cargo.toml --test adblock_e2e_visual -- --ignored --nocapture`

#![cfg(target_os = "linux")]

use std::cell::RefCell;
use std::fs;
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

use gtk::cairo::ImageSurface;
use gtk::prelude::*;
use nimble_lib::adblock_engine;
use nimble_lib::filter_lists;
use nimble_lib::ipc_validation::{self, ValidatedShieldsMsg};
use nimble_lib::shields::{self, BlockingLevel, SiteShieldsConfig};
use webkit2gtk::{
    LoadEvent, SnapshotOptions, SnapshotRegion, UserContentManager, UserContentManagerExt,
    WebContext, WebView, WebViewExt,
};

const INTERNAL_WORLD: &str = nimble_lib::NIMBLE_INTERNAL_WORLD;

fn pump_until(timeout: Duration, mut cond: impl FnMut() -> bool) -> bool {
    let deadline = Instant::now() + timeout;
    let main = glib::MainContext::default();
    while Instant::now() < deadline {
        if cond() {
            return true;
        }
        while main.pending() {
            main.iteration(false);
        }
        std::thread::sleep(Duration::from_millis(15));
    }
    cond()
}

fn pump_for(dur: Duration) {
    let deadline = Instant::now() + dur;
    let main = glib::MainContext::default();
    while Instant::now() < deadline {
        while main.pending() {
            main.iteration(false);
        }
        std::thread::sleep(Duration::from_millis(15));
    }
}

fn eval_js_string(view: &WebView, js: &str) -> Option<String> {
    let slot: Rc<RefCell<Option<Option<String>>>> = Rc::new(RefCell::new(None));
    let slot_cb = Rc::clone(&slot);
    view.evaluate_javascript(js, None, None, gio::Cancellable::NONE, move |res| {
        let out = res.ok().map(|v| v.to_string());
        *slot_cb.borrow_mut() = Some(out);
    });
    pump_until(Duration::from_secs(5), || slot.borrow().is_some());
    slot.borrow_mut().take().flatten()
}

fn capture_png(view: &WebView, path: &Path) -> bool {
    let done: Rc<RefCell<Option<bool>>> = Rc::new(RefCell::new(None));
    let done_cb = Rc::clone(&done);
    let out_path = path.to_path_buf();
    view.snapshot(
        SnapshotRegion::Visible,
        SnapshotOptions::NONE,
        gio::Cancellable::NONE,
        move |res| {
            let ok = res
                .ok()
                .and_then(|surface| ImageSurface::try_from(surface).ok())
                .and_then(|mut surface| {
                    surface.flush();
                    let w = surface.width() as u32;
                    let h = surface.height() as u32;
                    let stride = surface.stride() as usize;
                    let data = surface.data().ok()?;
                    let mut rgba = vec![0u8; (w * h * 4) as usize];
                    for y in 0..h as usize {
                        for x in 0..w as usize {
                            let src = y * stride + x * 4;
                            let dst = (y * w as usize + x) * 4;
                            rgba[dst] = data[src + 2];
                            rgba[dst + 1] = data[src + 1];
                            rgba[dst + 2] = data[src];
                            rgba[dst + 3] = 255;
                        }
                    }
                    image::save_buffer(&out_path, &rgba, w, h, image::ColorType::Rgba8).ok()
                })
                .is_some();
            *done_cb.borrow_mut() = Some(ok);
        },
    );
    pump_until(Duration::from_secs(8), || done.borrow().is_some());
    done.borrow().unwrap_or(false)
}

#[test]
#[ignore]
fn live_visual_e2e_adblock_benchmarks() {
    assert!(gtk::init().is_ok(), "GTK display required for visual E2E");

    let out_dir = std::env::var("NIMBLE_E2E_OUT_DIR")
        .map(PathBuf::from)
        .unwrap_or_else(|_| std::env::temp_dir().join("nimble-adblock-e2e"));
    fs::create_dir_all(&out_dir).expect("create output dir");

    let profile_dir =
        std::env::temp_dir().join(format!("nimble-adblock-e2e-prof-{}", std::process::id()));
    let _ = fs::remove_dir_all(&profile_dir);
    let filters_dir = profile_dir.join("content-filters");
    let lists_dir = profile_dir.join("shields-lists");
    fs::create_dir_all(&filters_dir).unwrap();
    fs::create_dir_all(&lists_dir).unwrap();

    let level = match std::env::var("NIMBLE_E2E_LEVEL").as_deref() {
        Ok("strict") => BlockingLevel::Strict,
        _ => BlockingLevel::Standard,
    };
    let tag = match level {
        BlockingLevel::Strict => "strict",
        _ => "standard",
    };

    let enabled_lists = filter_lists::default_enabled_list_ids();
    let rt = adblock_engine::reload_global_runtime(
        Some(&lists_dir),
        Some(&filters_dir),
        &enabled_lists,
        "",
    );
    println!(
        "[E2E] Runtime ready: fp={} std_rules={} strict_rules={}",
        rt.fingerprint, rt.standard_rule_count, rt.strict_rule_count
    );

    let chunks_ready = Arc::new(AtomicBool::new(false));
    let chunks_ready_cb = Arc::clone(&chunks_ready);
    shields::linux::set_on_chunks_ready_callback(move |_reload_active| {
        chunks_ready_cb.store(true, Ordering::SeqCst);
    });

    let cfg = SiteShieldsConfig {
        enabled: true,
        level,
        https_upgrade: false,
        block_scripts: false,
        block_third_party_cookies: false,
    };

    let ucm = UserContentManager::new();
    shields::linux::apply_site_config_to_manager(
        &filters_dir,
        &lists_dir,
        &enabled_lists,
        "",
        &ucm,
        &cfg,
        "https://adblock.turtlecute.org/",
    );

    println!("[E2E] Waiting for async WebKit content filter chunks to finish compiling...");
    let compiled_ok = pump_until(Duration::from_secs(25), || {
        chunks_ready.load(Ordering::SeqCst)
    });
    println!("[E2E] Chunks compiled: {compiled_ok}");
    assert!(compiled_ok, "async WebKit filter chunks failed to compile!");

    // Re-apply now that full chunks are compiled.
    shields::linux::apply_site_config_to_manager(
        &filters_dir,
        &lists_dir,
        &enabled_lists,
        "",
        &ucm,
        &cfg,
        "https://adblock.turtlecute.org/",
    );

    let ctx = WebContext::new_ephemeral();
    let view = WebView::builder()
        .web_context(&ctx)
        .user_content_manager(&ucm)
        .build();

    // Wire Pass 2 dynamic cosmetic lookup handler just like Nimble's real browser.
    let view_for_cosmetic = view.clone();
    assert!(ucm.register_script_message_handler_in_world("nimbleShields", INTERNAL_WORLD));
    ucm.connect_script_message_received(Some("nimbleShields"), move |_mgr, js_result| {
        let Some(val) = js_result.js_value() else {
            return;
        };
        let raw = val.to_string();
        if let Some(ValidatedShieldsMsg::CosmeticLookup { classes, ids, .. }) =
            ipc_validation::parse_hostile_shields_ipc(&raw)
            && let Some(rt) = adblock_engine::current_runtime()
        {
            let url = view_for_cosmetic
                .uri()
                .map(|u| u.to_string())
                .unwrap_or_default();
            let selectors = rt.lookup_dynamic_selectors(&url, level, &classes, &ids);
            if !selectors.is_empty()
                && let Ok(json) = serde_json::to_string(&selectors)
            {
                let js = format!(
                    "if(window.__nimbleApplyCosmeticSelectors)window.__nimbleApplyCosmeticSelectors({json});"
                );
                view_for_cosmetic.evaluate_javascript(
                    &js,
                    Some(INTERNAL_WORLD),
                    None,
                    gio::Cancellable::NONE,
                    |_| {},
                );
            }
        }
    });

    let win = gtk::Window::new(gtk::WindowType::Toplevel);
    win.set_default_size(1280, 900);
    win.add(&view);
    win.show_all();

    let loaded = Arc::new(AtomicBool::new(false));
    let loaded_cb = Arc::clone(&loaded);
    view.connect_load_changed(move |_, ev| {
        if ev == LoadEvent::Finished {
            loaded_cb.store(true, Ordering::SeqCst);
        }
    });

    // ---- Benchmark 1: adblock.turtlecute.org ----
    println!("[E2E] Loading https://adblock.turtlecute.org/ ({tag})...");
    view.load_uri("https://adblock.turtlecute.org/");
    assert!(
        pump_until(Duration::from_secs(20), || loaded.load(Ordering::SeqCst)),
        "turtlecute page load timed out"
    );
    // Let all 130 async network/cosmetic probes settle.
    pump_for(Duration::from_secs(7));

    let shot_top = out_dir.join(format!("turtlecute-{tag}-top.png"));
    assert!(
        capture_png(&view, &shot_top),
        "failed to capture top screenshot"
    );
    println!("[E2E] Saved screenshot: {}", shot_top.display());

    let report_js = r#"
    (function() {
      const text = document.body.innerText || '';
      const pct = (text.match(/(\d+%)/) || [])[1] || 'unknown';
      const total = (text.match(/Total:\s*(\d+)/) || [])[1] || '?';
      const blocked = (text.match(/(\d+)\s+blocked/i) || [])[1] || '?';
      const notBlocked = (text.match(/(\d+)\s+not blocked/i) || [])[1] || '?';
      const unblockedHosts = [];
      document.querySelectorAll('.test').forEach(card => {
        const group = card.id || '';
        card.querySelectorAll('div > div').forEach(row => {
          const svg = row.querySelector('svg');
          const span = row.querySelector('span');
          if (!svg || !span) return;
          if ((svg.getAttribute('stroke') || '').includes('--red')) {
            unblockedHosts.push(group + ': ' + span.textContent.trim());
          }
        });
      });
      const cosmeticStatic = document.getElementById('ct_static');
      const cosmeticDynamic = document.getElementById('ct_dynamic');
      const scriptAds = document.getElementById('sc_ads');
      const scriptPagead = document.getElementById('sc_pagead');
      return JSON.stringify({
        pct, total, blocked, notBlocked,
        ctStaticBg: cosmeticStatic ? cosmeticStatic.style.background : 'none',
        ctDynamicBg: cosmeticDynamic ? cosmeticDynamic.style.background : 'none',
        ctsDisplay: document.getElementById('cts_test') ? getComputedStyle(document.getElementById('cts_test')).display : 'missing',
        ctdDisplay: document.getElementById('ad_ctd') ? getComputedStyle(document.getElementById('ad_ctd')).display : 'missing',
        unblockedCount: unblockedHosts.length,
        unblocked: unblockedHosts
      });
    })();
    "#;
    if let Some(report) = eval_js_string(&view, report_js) {
        println!("[E2E] TURTLECUTE ({tag}) REPORT: {report}");
    }

    // Scroll down to capture detailed categories visually.
    let _ = eval_js_string(&view, "window.scrollTo(0, 720); 'ok';");
    pump_for(Duration::from_millis(600));
    let shot_mid = out_dir.join(format!("turtlecute-{tag}-mid.png"));
    let _ = capture_png(&view, &shot_mid);
    println!("[E2E] Saved screenshot: {}", shot_mid.display());

    let _ = eval_js_string(&view, "window.scrollTo(0, 1500); 'ok';");
    pump_for(Duration::from_millis(600));
    let shot_bot = out_dir.join(format!("turtlecute-{tag}-bot.png"));
    let _ = capture_png(&view, &shot_bot);
    println!("[E2E] Saved screenshot: {}", shot_bot.display());

    // ---- Benchmark 2: d3ward.github.io/toolz/adblock ----
    shields::linux::apply_site_config_to_manager(
        &filters_dir,
        &lists_dir,
        &enabled_lists,
        "",
        &ucm,
        &cfg,
        "https://d3ward.github.io/toolz/adblock",
    );
    loaded.store(false, Ordering::SeqCst);
    println!("[E2E] Loading https://d3ward.github.io/toolz/adblock ({tag})...");
    view.load_uri("https://d3ward.github.io/toolz/adblock");
    if pump_until(Duration::from_secs(20), || loaded.load(Ordering::SeqCst)) {
        pump_for(Duration::from_secs(6));
        let shot_d3 = out_dir.join(format!("d3ward-{tag}.png"));
        let _ = capture_png(&view, &shot_d3);
        println!("[E2E] Saved screenshot: {}", shot_d3.display());
        let d3_js = r#"
        (function() {
          const score = (document.querySelector('#percent, .percent, h1, h2') || {}).innerText || '';
          const unblocked = [];
          document.querySelectorAll('li, tr, div').forEach(el => {
            if (el.children.length > 3) return;
            const cls = String(el.className || '');
            if (/not|red|fail|allow|loaded/i.test(cls)) {
              const t = (el.innerText || '').trim().replace(/\s+/g, ' ');
              if (t && t.length < 120) unblocked.push(t);
            }
          });
          return JSON.stringify({
            bodyHead: (document.body.innerText || '').slice(0, 400).replace(/\s+/g, ' '),
            score,
            unblocked: Array.from(new Set(unblocked)).slice(0, 80)
          });
        })();
        "#;
        if let Some(d3_rep) = eval_js_string(&view, d3_js) {
            println!("[E2E] D3WARD ({tag}) REPORT: {d3_rep}");
        }
    }

    win.close();
    let _ = fs::remove_dir_all(&profile_dir);
}
