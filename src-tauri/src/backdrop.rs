use std::cell::{Cell, RefCell};
use std::collections::HashMap;
use std::sync::OnceLock;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{self, SyncSender};
use std::thread;
use std::time::{Duration, Instant};

use base64::Engine;
use glib::WeakRef;
use glib::prelude::ObjectExt;
use gtk::cairo::{Context, Extend, Filter, Format, ImageSurface};
use gtk::prelude::WidgetExt;
use image::{RgbImage, codecs::jpeg::JpegEncoder, imageops::fast_blur};
use tauri::{AppHandle, Manager, Webview};
use webkit2gtk::{LoadEvent, SnapshotOptions, SnapshotRegion, WebViewExt};

use crate::layout::LogicalRect;
use crate::preferences::GlassStyle;
use crate::security::topbar_label_for_window;
use crate::{ShellSnapshot, ShellState};

const UPDATE_INTERVAL: Duration = Duration::from_millis(300);
// Once an initial glass backdrop is rendered, throttle steady-state re-snapshots on
// continuously animating pages (e.g. CSS/SVG hero loops, Figma, trythocci.app) to avoid
// hammering GPU readback on the main thread.
const STEADY_RESAMPLE_INTERVAL: Duration = Duration::from_millis(1200);
const LOADING_RESAMPLE_INTERVAL: Duration = Duration::from_millis(1600);
const TOOLBAR_SETTLE: Duration = Duration::from_millis(120);
const GESTURE_SETTLE: Duration = Duration::from_millis(600);
const FROSTED_DOWNSAMPLE: f64 = 6.0;
const LIQUID_DOWNSAMPLE: f64 = 2.0;
const BLEED: f64 = 48.0;

fn downsample_for_style(style: GlassStyle) -> f64 {
    match style {
        GlassStyle::FrostedGlass => FROSTED_DOWNSAMPLE,
        GlassStyle::LiquidGlass => LIQUID_DOWNSAMPLE,
    }
}
// Skip blur + JPEG encode + shell repaint when the sampled strip under the glass
// changed by less than 2/255 on average (e.g. animations below the floating toolbar).
const MEAN_DIFF_THRESHOLD: f64 = 2.0;

static BACKDROP_ACTIVE: AtomicBool = AtomicBool::new(false);
static GESTURE_PAUSED: AtomicBool = AtomicBool::new(false);

struct RawFrame {
    width: u32,
    height: u32,
    rgb: Vec<u8>,
}

struct EncodeJob {
    app: AppHandle,
    win: String,
    target: BackdropTarget,
    expected_gen: u64,
    frame: RawFrame,
}

fn encode_worker() -> &'static SyncSender<EncodeJob> {
    static WORKER: OnceLock<SyncSender<EncodeJob>> = OnceLock::new();
    WORKER.get_or_init(|| {
        let (tx, rx) = mpsc::sync_channel::<EncodeJob>(4);
        let _ = thread::Builder::new()
            .name("nimble-backdrop".into())
            .spawn(move || {
                while let Ok(job) = rx.recv() {
                    let encoded = blur_and_encode_jpeg(job.frame, job.target.style);
                    let app_clone = job.app.clone();
                    let _ = job.app.run_on_main_thread(move || {
                        let apply = COORDINATORS.with(|cell| {
                            let mut map = cell.borrow_mut();
                            let Some(coord) = map.get_mut(&job.win) else {
                                return false;
                            };
                            coord.pending = false;
                            let current = current_target(&app_clone, &job.win);
                            if current != Some(job.target) || coord.generation != job.expected_gen {
                                if current.is_some() {
                                    coord.dirty = true;
                                    coord.immediate = true;
                                }
                                return false;
                            }
                            if encoded.is_some() {
                                coord.has_image = true;
                            }
                            true
                        });
                        if apply && let Some(image) = encoded {
                            set_image(&app_clone, &job.win, Some((&image, job.target.surface)));
                        }
                    });
                }
            });
        tx
    })
}

#[derive(Clone, Copy, PartialEq)]
struct BackdropTarget {
    style: GlassStyle,
    tab_id: u64,
    content: LogicalRect,
    surface: LogicalRect,
}

#[derive(Default)]
struct BackdropCoordinator {
    views: HashMap<u64, WeakRef<webkit2gtk::WebView>>,
    timer_active: bool,
    pending: bool,
    dirty: bool,
    immediate: bool,
    generation: u64,
    last_target: Option<BackdropTarget>,
    ready_at: Option<Instant>,
    gesture_paused_until: Option<Instant>,
    last_snapshot_at: Option<Instant>,
    last_frame: Option<(u32, u32, Vec<u8>)>,
    has_image: bool,
}

thread_local! {
    static COORDINATORS: RefCell<HashMap<String, BackdropCoordinator>> =
        RefCell::new(HashMap::new());
    static LAST_GESTURE_AT: Cell<Option<Instant>> = const { Cell::new(None) };
}

fn recompute_active_flag(map: &HashMap<String, BackdropCoordinator>) {
    let any_active = map.values().any(|c| c.last_target.is_some());
    BACKDROP_ACTIVE.store(any_active, Ordering::Relaxed);
    let now = Instant::now();
    let any_paused = map
        .values()
        .any(|c| c.gesture_paused_until.is_some_and(|until| now < until));
    GESTURE_PAUSED.store(any_paused, Ordering::Relaxed);
}

fn target_from_snapshot(shell: &ShellSnapshot) -> Option<BackdropTarget> {
    if shell.active_page.is_internal() {
        return None;
    }
    // Docked layouts render an opaque solid chrome bar above the page rather than a
    // translucent floating toolbar, so only sample the webpage when floating tools or
    // a translucent sidebar/popup surface is actually visible over the page.
    let has_dialog = shell.qr_dialog.is_some() || shell.close_window_prompt.is_some();
    let needs_glass = crate::has_dismissable_floating_tools(shell)
        || shell.sidebar_surface_visible
        || shell.popup_surface_visible
        || shell.find_in_page.visible
        || shell.permission_prompt.is_some()
        || shell.save_password_prompt.is_some()
        || has_dialog;
    if !needs_glass {
        return None;
    }

    let mut max_bottom = shell.topbar_rect.y + shell.topbar_rect.height;
    if shell.sidebar_surface_visible {
        max_bottom = max_bottom.max(shell.sidebar_rect.y + shell.sidebar_rect.height);
    }
    if shell.popup_surface_visible {
        max_bottom = max_bottom.max(shell.popup_rect.y + shell.popup_rect.height);
    }
    if shell.find_in_page.visible {
        max_bottom = max_bottom.max(shell.content_rect.y + 120.0);
    }
    if shell.permission_prompt.is_some() {
        max_bottom = max_bottom.max(shell.content_rect.y + 240.0);
    }
    if shell.save_password_prompt.is_some() {
        max_bottom = max_bottom.max(shell.content_rect.y + 420.0);
    }
    if has_dialog {
        max_bottom = shell.viewport.height;
    }
    let height = max_bottom.min(shell.viewport.height.round().max(1.0));
    let content = shell
        .inspector
        .as_ref()
        .filter(|insp| insp.tab_id == shell.active_tab && insp.responsive.is_some())
        .map_or_else(
            || shell.tab_bounds(shell.active_tab),
            |insp| insp.stage_rect,
        );
    Some(BackdropTarget {
        style: shell.preferences.glass_style,
        tab_id: shell.active_tab,
        content,
        surface: LogicalRect {
            x: 0.0,
            y: 0.0,
            width: shell.viewport.width.round().max(1.0),
            height,
        },
    })
}

fn current_target(app: &AppHandle, win: &str) -> Option<BackdropTarget> {
    let state = app.state::<ShellState>();
    // The sampler needs only one small copy of the current geometry. Avoid
    // cloning every tab, favicon and panel on every check.
    let browser = state.browser.lock().expect("shell state lock poisoned");
    target_from_snapshot(&browser.windows.get(win)?.snapshot)
}

pub(super) fn notify_state_changed(app: &AppHandle, win: &str) {
    let app_handle = app.clone();
    let win_label = win.to_string();
    let _ = app.run_on_main_thread(move || {
        let target = current_target(&app_handle, &win_label);
        let should_start_timer = COORDINATORS.with(|cell| {
            let mut map = cell.borrow_mut();
            let coord = map.entry(win_label.clone()).or_default();
            let Some(target) = target else {
                coord.last_target = None;
                coord.ready_at = None;
                coord.gesture_paused_until = None;
                coord.last_snapshot_at = None;
                coord.last_frame = None;
                coord.dirty = false;
                coord.immediate = false;
                if coord.has_image {
                    coord.has_image = false;
                    set_image(&app_handle, &win_label, None);
                }
                recompute_active_flag(&map);
                return false;
            };

            if coord.last_target != Some(target) {
                let newly_opened = coord.last_target.is_none();
                coord.last_target = Some(target);
                coord.last_frame = None;
                coord.dirty = true;
                coord.immediate = true;
                if newly_opened {
                    coord.ready_at = Some(Instant::now() + TOOLBAR_SETTLE);
                }
            }

            let start = if !coord.timer_active {
                coord.timer_active = true;
                true
            } else {
                false
            };
            recompute_active_flag(&map);
            start
        });

        if should_start_timer {
            start_sampler_loop(app_handle, win_label);
        }
    });
}

pub(super) fn is_gesture_active() -> bool {
    GESTURE_PAUSED.load(Ordering::Relaxed)
        || LAST_GESTURE_AT.with(|cell| {
            cell.get()
                .is_some_and(|at| Instant::now().saturating_duration_since(at) < GESTURE_SETTLE)
        })
}

pub(super) fn defer_during_gesture(win: &str) {
    let now = Instant::now();
    LAST_GESTURE_AT.with(|cell| cell.set(Some(now)));
    if !BACKDROP_ACTIVE.load(Ordering::Relaxed) {
        return;
    }
    COORDINATORS.with(|cell| {
        if let Ok(mut map) = cell.try_borrow_mut()
            && let Some(coord) = map.get_mut(win)
            && coord.last_target.is_some()
        {
            if coord.gesture_paused_until.is_none_or(|until| now >= until) {
                // Prevent an in-flight capture from repainting the chrome mid-gesture.
                coord.generation = coord.generation.wrapping_add(1);
                coord.last_frame = None;
                coord.dirty = true;
                coord.immediate = true;
            }
            coord.gesture_paused_until = Some(now + GESTURE_SETTLE);
            GESTURE_PAUSED.store(true, Ordering::Relaxed);
        }
    });
}

pub(super) fn detach(app: &AppHandle, win: &str, id: u64) {
    let win_label = win.to_string();
    let _ = app.run_on_main_thread(move || {
        COORDINATORS.with(|cell| {
            if let Some(coord) = cell.borrow_mut().get_mut(&win_label) {
                coord.views.remove(&id);
            }
        });
    });
}

pub(super) fn detach_window(app: &AppHandle, win: &str) {
    let win_label = win.to_string();
    let _ = app.run_on_main_thread(move || {
        COORDINATORS.with(|cell| {
            let mut map = cell.borrow_mut();
            map.remove(&win_label);
            recompute_active_flag(&map);
        });
    });
}

pub(super) fn attach_webkit(app: &AppHandle, win: &str, view: &webkit2gtk::WebView, id: u64) {
    let app = app.clone();
    let win_label = win.to_string();
    COORDINATORS.with(|cell| {
        cell.borrow_mut()
            .entry(win_label.clone())
            .or_default()
            .views
            .insert(id, view.downgrade());
    });

    {
        let win_for_draw = win_label.clone();
        view.connect_draw(move |wv, _| {
            if !BACKDROP_ACTIVE.load(Ordering::Relaxed)
                || GESTURE_PAUSED.load(Ordering::Relaxed)
                || wv.is_loading()
            {
                return glib::Propagation::Proceed;
            }
            let now = Instant::now();
            COORDINATORS.with(|cell| {
                if let Some(coord) = cell.borrow_mut().get_mut(&win_for_draw)
                    && !coord.pending
                    && !coord.dirty
                    && coord.last_target.is_some_and(|t| t.tab_id == id)
                    && coord.last_snapshot_at.is_none_or(|last| {
                        now.saturating_duration_since(last) >= Duration::from_millis(600)
                    })
                {
                    coord.dirty = true;
                }
            });
            glib::Propagation::Proceed
        });
    }

    view.connect_load_changed({
        let app = app.clone();
        move |_, event| {
            COORDINATORS.with(|cell| {
                if let Some(coord) = cell.borrow_mut().get_mut(&win_label)
                    && coord.last_target.is_some_and(|t| t.tab_id == id)
                {
                    if event == LoadEvent::Committed {
                        coord.generation = coord.generation.wrapping_add(1);
                        coord.last_frame = None;
                        coord.immediate = true;
                        if coord.has_image {
                            coord.has_image = false;
                            set_image(&app, &win_label, None);
                        }
                    } else if event == LoadEvent::Finished {
                        coord.immediate = true;
                    }
                    coord.dirty = true;
                }
            });
        }
    });
}

#[allow(dead_code)]
pub(super) fn attach(app: &AppHandle, win: &str, content: &Webview, id: u64) {
    let app = app.clone();
    let win_label = win.to_string();
    let _ = content.with_webview(move |platform| {
        let view = platform.inner();
        attach_webkit(&app, &win_label, &view, id);
    });
}

fn start_sampler_loop(app: AppHandle, win: String) {
    glib::timeout_add_local(UPDATE_INTERVAL, move || {
        let target = current_target(&app, &win);
        let now = Instant::now();
        let action = COORDINATORS.with(|cell| {
            let mut map = cell.borrow_mut();
            let Some(coord) = map.get_mut(&win) else {
                recompute_active_flag(&map);
                return None;
            };
            let Some(target) = target else {
                coord.timer_active = false;
                coord.last_target = None;
                coord.ready_at = None;
                coord.gesture_paused_until = None;
                coord.last_snapshot_at = None;
                coord.last_frame = None;
                coord.dirty = false;
                coord.immediate = false;
                if coord.has_image {
                    coord.has_image = false;
                    set_image(&app, &win, None);
                }
                recompute_active_flag(&map);
                return None;
            };

            if coord.last_target != Some(target) {
                coord.last_target = Some(target);
                coord.last_frame = None;
                coord.dirty = true;
                coord.immediate = true;
            }

            if coord.pending
                || coord.ready_at.is_some_and(|ready| now < ready)
                || coord.gesture_paused_until.is_some_and(|until| now < until)
                || !coord.dirty
            {
                recompute_active_flag(&map);
                return Some(None);
            }
            coord.gesture_paused_until = None;

            // Throttle steady-state resamples once an image is already displayed.
            if coord.has_image
                && !coord.immediate
                && coord.last_snapshot_at.is_some_and(|last| {
                    now.saturating_duration_since(last) < STEADY_RESAMPLE_INTERVAL
                })
            {
                recompute_active_flag(&map);
                return Some(None);
            }

            let view = coord.views.get(&target.tab_id).and_then(|w| w.upgrade());
            let Some(view) = view else {
                recompute_active_flag(&map);
                return Some(None);
            };
            if !view.is_drawable() {
                recompute_active_flag(&map);
                return Some(None);
            }
            // Defer heavy GPU->CPU surface readback while a page is actively loading
            // so heavy apps (Figma, WebGL, SPA hero animations) don't stall on load.
            if view.is_loading()
                && coord.last_snapshot_at.is_some_and(|last| {
                    now.saturating_duration_since(last) < LOADING_RESAMPLE_INTERVAL
                })
            {
                recompute_active_flag(&map);
                return Some(None);
            }

            coord.ready_at = None;
            coord.dirty = false;
            coord.immediate = false;
            coord.pending = true;
            let generation = coord.generation;
            recompute_active_flag(&map);
            Some(Some((view, target, generation)))
        });

        let Some(maybe_job) = action else {
            return glib::ControlFlow::Break;
        };

        if let Some((view, target, expected_gen)) = maybe_job {
            let app_clone = app.clone();
            let win_clone = win.clone();
            view.snapshot(
                SnapshotRegion::Visible,
                SnapshotOptions::NONE,
                gio::Cancellable::NONE,
                move |result| {
                    // A gesture or tab change may have invalidated an in-flight
                    // snapshot. Check before mapping and downsampling its pixels.
                    let stale = COORDINATORS.with(|cell| {
                        let mut map = cell.borrow_mut();
                        let Some(coord) = map.get_mut(&win_clone) else {
                            return true;
                        };
                        if coord.generation == expected_gen && coord.last_target == Some(target) {
                            return false;
                        }
                        coord.pending = false;
                        if coord.last_target.is_some() {
                            coord.dirty = true;
                            coord.immediate = true;
                        }
                        true
                    });
                    if stale {
                        return;
                    }
                    let snapshot = result
                        .ok()
                        .and_then(|surface| ImageSurface::try_from(surface).ok());
                    let frame = snapshot.and_then(|surface| {
                        extract_downsampled_rgb(
                            &surface,
                            target.content,
                            target.surface,
                            target.style,
                        )
                    });

                    let should_encode = COORDINATORS.with(|cell| {
                        let mut map = cell.borrow_mut();
                        let coord = map.get_mut(&win_clone)?;
                        coord.last_snapshot_at = Some(Instant::now());
                        let current = current_target(&app_clone, &win_clone);
                        if current != Some(target) || coord.generation != expected_gen {
                            coord.pending = false;
                            if current.is_some() {
                                coord.dirty = true;
                                coord.immediate = true;
                            }
                            return None;
                        }
                        let Some(frame) = frame else {
                            coord.pending = false;
                            return None;
                        };
                        if coord.has_image
                            && let Some((pw, ph, ref prev_rgb)) = coord.last_frame
                            && !frames_differ(
                                pw,
                                ph,
                                prev_rgb,
                                frame.width,
                                frame.height,
                                &frame.rgb,
                            )
                        {
                            coord.pending = false;
                            return None;
                        }
                        coord.last_frame = Some((frame.width, frame.height, frame.rgb.clone()));
                        Some(frame)
                    });

                    let Some(frame) = should_encode else {
                        return;
                    };

                    let job = EncodeJob {
                        app: app_clone.clone(),
                        win: win_clone.clone(),
                        target,
                        expected_gen,
                        frame,
                    };
                    if encode_worker().try_send(job).is_err() {
                        COORDINATORS.with(|cell| {
                            if let Some(coord) = cell.borrow_mut().get_mut(&win_clone) {
                                coord.pending = false;
                                coord.dirty = true;
                            }
                        });
                    }
                },
            );
        }

        glib::ControlFlow::Continue
    });
}

fn frames_differ(
    prev_w: u32,
    prev_h: u32,
    prev_rgb: &[u8],
    next_w: u32,
    next_h: u32,
    next_rgb: &[u8],
) -> bool {
    if prev_w != next_w || prev_h != next_h || prev_rgb.len() != next_rgb.len() {
        return true;
    }
    if prev_rgb.is_empty() {
        return false;
    }
    let total_diff: u64 = prev_rgb
        .iter()
        .zip(next_rgb.iter())
        .map(|(&a, &b)| u64::from(a.abs_diff(b)))
        .sum();
    (total_diff as f64) / (prev_rgb.len() as f64) >= MEAN_DIFF_THRESHOLD
}

fn extract_downsampled_rgb(
    snapshot: &ImageSurface,
    content: LogicalRect,
    shell: LogicalRect,
    style: GlassStyle,
) -> Option<RawFrame> {
    let downsample = downsample_for_style(style);
    let width = ((shell.width + 2.0 * BLEED) / downsample).ceil() as i32;
    let height = ((shell.height + 2.0 * BLEED) / downsample).ceil() as i32;
    if width <= 0 || height <= 0 || snapshot.width() <= 0 || snapshot.height() <= 0 {
        return None;
    }
    let mut crop = ImageSurface::create(Format::Rgb24, width, height).ok()?;
    let ctx = Context::new(&crop).ok()?;
    ctx.scale(
        f64::from(width) / (shell.width + 2.0 * BLEED),
        f64::from(height) / (shell.height + 2.0 * BLEED),
    );
    ctx.translate(content.x - shell.x + BLEED, content.y - shell.y + BLEED);
    let (device_x, device_y) = snapshot.device_scale();
    ctx.scale(
        content.width * device_x / f64::from(snapshot.width()),
        content.height * device_y / f64::from(snapshot.height()),
    );
    ctx.set_source_surface(snapshot, 0.0, 0.0).ok()?;
    ctx.source().set_extend(Extend::Pad);
    ctx.source().set_filter(Filter::Good);
    ctx.paint().ok()?;
    drop(ctx);

    let w = width as usize;
    let h = height as usize;
    let stride = crop.stride() as usize;
    let data = crop.data().ok()?;
    let mut rgb = Vec::with_capacity(w * h * 3);
    for y in 0..h {
        let row = &data[y * stride..y * stride + w * 4];
        for px in row.as_chunks::<4>().0 {
            let pixel = u32::from_ne_bytes([px[0], px[1], px[2], px[3]]);
            let [_, red, green, blue] = pixel.to_be_bytes();
            rgb.push(red);
            rgb.push(green);
            rgb.push(blue);
        }
    }
    Some(RawFrame {
        width: width as u32,
        height: height as u32,
        rgb,
    })
}

fn blur_and_encode_jpeg(frame: RawFrame, style: GlassStyle) -> Option<String> {
    let (radius, quality) = match style {
        GlassStyle::FrostedGlass => (15.0f32, 78u8),
        GlassStyle::LiquidGlass => (2.0f32, 86u8),
    };
    let downsample = downsample_for_style(style) as f32;
    let crop = RgbImage::from_raw(frame.width, frame.height, frame.rgb)?;
    let blurred = fast_blur(&crop, radius / downsample);
    let mut image = Vec::with_capacity(8192);
    JpegEncoder::new_with_quality(&mut image, quality)
        .encode_image(&blurred)
        .ok()?;
    Some(base64::engine::general_purpose::STANDARD.encode(image))
}

fn set_image(app: &AppHandle, win: &str, image: Option<(&str, LogicalRect)>) {
    let topbar_label = topbar_label_for_window(win);
    let Some(shell) = app.get_webview(&topbar_label) else {
        return;
    };
    let css = match image {
        Some((image, rect)) => format!(
            "style.setProperty('--glass-image', 'url(data:image/jpeg;base64,{image})');\
             style.setProperty('--glass-image-size', '{}px {}px');\
             style.setProperty('--glass-image-bleed', '{BLEED}px');\
             root.dataset.glassBackdrop = '';",
            rect.width + 2.0 * BLEED,
            rect.height + 2.0 * BLEED,
        ),
        None => {
            "style.removeProperty('--glass-image'); style.removeProperty('--glass-image-size');\
             style.removeProperty('--glass-image-bleed'); delete root.dataset.glassBackdrop;"
                .into()
        }
    };
    let _ = shell.eval(format!(
        "{{ const root = document.documentElement; const style = root.style; {css} window.dispatchEvent(new Event('nimble-glass-frame')); }}"
    ));
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn skips_near_identical_frames_and_detects_real_changes() {
        let a = vec![120u8; 30 * 10 * 3];
        let mut b = a.clone();
        // Minor sub-threshold noise (1/255 average) should be skipped.
        for byte in b.iter_mut().step_by(2) {
            *byte = 121;
        }
        assert!(!frames_differ(30, 10, &a, 30, 10, &b));

        // Noticeable change across the strip should trigger re-encoding.
        let c = vec![140u8; 30 * 10 * 3];
        assert!(frames_differ(30, 10, &a, 30, 10, &c));

        // Dimension change always triggers re-encoding.
        assert!(frames_differ(30, 10, &a, 32, 10, &vec![120u8; 32 * 10 * 3]));
    }

    #[test]
    fn blurs_and_encodes_downsampled_frame_to_jpeg_base64() {
        for style in [GlassStyle::FrostedGlass, GlassStyle::LiquidGlass] {
            let frame = RawFrame {
                width: 32,
                height: 12,
                rgb: vec![64u8; 32 * 12 * 3],
            };
            let encoded = blur_and_encode_jpeg(frame, style).expect("encoded jpeg");
            let decoded = base64::engine::general_purpose::STANDARD
                .decode(encoded)
                .expect("valid base64");
            assert!(decoded.starts_with(&[0xFF, 0xD8]));
        }
        assert!(
            downsample_for_style(GlassStyle::LiquidGlass)
                < downsample_for_style(GlassStyle::FrostedGlass)
        );
    }
}
