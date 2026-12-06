use std::cell::RefCell;
use std::collections::HashMap;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

use base64::Engine;
use glib::WeakRef;
use glib::prelude::ObjectExt;
use gtk::cairo::{Context, Extend, Filter, Format, ImageSurface};
use gtk::prelude::WidgetExt;
use image::{Rgb, RgbImage, codecs::jpeg::JpegEncoder, imageops::fast_blur};
use tauri::{AppHandle, Manager, Webview};
use webkit2gtk::{LoadEvent, SnapshotOptions, SnapshotRegion, WebViewExt};

use crate::layout::LogicalRect;
use crate::security::TOPBAR_WEBVIEW_LABEL;
use crate::{ShellSnapshot, ShellState};

const UPDATE_INTERVAL: Duration = Duration::from_millis(300);
const TOOLBAR_SETTLE: Duration = Duration::from_millis(120);
const DOWNSAMPLE: f64 = 4.0;
const BLUR_RADIUS: f32 = 11.0;
const BLEED: f64 = 48.0;

static BACKDROP_ACTIVE: AtomicBool = AtomicBool::new(false);

#[derive(Clone, Copy, PartialEq)]
struct BackdropTarget {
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
    generation: u64,
    last_target: Option<BackdropTarget>,
    ready_at: Option<Instant>,
    has_image: bool,
}

thread_local! {
    static COORDINATOR: RefCell<BackdropCoordinator> = RefCell::new(BackdropCoordinator::default());
}

fn target_from_snapshot(shell: &ShellSnapshot) -> Option<BackdropTarget> {
    if shell.active_page.is_internal() {
        return None;
    }
    let needs_glass =
        shell.tools_visible || shell.sidebar_surface_visible || shell.popup_surface_visible;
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
    let height = max_bottom.min(shell.viewport.height.round().max(1.0));
    Some(BackdropTarget {
        tab_id: shell.active_tab,
        content: shell.content_rect,
        surface: LogicalRect {
            x: 0.0,
            y: 0.0,
            width: shell.viewport.width.round().max(1.0),
            height,
        },
    })
}

fn current_target(app: &AppHandle) -> Option<BackdropTarget> {
    let state = app.state::<ShellState>();
    let inner = state.inner.lock().expect("shell state lock poisoned");
    target_from_snapshot(&inner.snapshot)
}

pub(super) fn notify_state_changed(app: &AppHandle) {
    let app_handle = app.clone();
    let _ = app.run_on_main_thread(move || {
        let target = current_target(&app_handle);
        let should_start_timer = COORDINATOR.with(|cell| {
            let mut coord = cell.borrow_mut();
            let Some(target) = target else {
                BACKDROP_ACTIVE.store(false, Ordering::Relaxed);
                coord.last_target = None;
                coord.ready_at = None;
                coord.dirty = false;
                if coord.has_image {
                    coord.has_image = false;
                    set_image(&app_handle, None);
                }
                return false;
            };
            BACKDROP_ACTIVE.store(true, Ordering::Relaxed);

            if coord.last_target != Some(target) {
                let newly_opened = coord.last_target.is_none();
                coord.last_target = Some(target);
                coord.dirty = true;
                if newly_opened {
                    coord.ready_at = Some(Instant::now() + TOOLBAR_SETTLE);
                }
            }

            if !coord.timer_active {
                coord.timer_active = true;
                true
            } else {
                false
            }
        });

        if should_start_timer {
            start_sampler_loop(app_handle);
        }
    });
}

pub(super) fn detach(app: &AppHandle, id: u64) {
    let _ = app.run_on_main_thread(move || {
        COORDINATOR.with(|cell| {
            cell.borrow_mut().views.remove(&id);
        });
    });
}

pub(super) fn attach_webkit(app: &AppHandle, view: &webkit2gtk::WebView, id: u64) {
    let app = app.clone();
    COORDINATOR.with(|cell| {
        cell.borrow_mut().views.insert(id, view.downgrade());
    });

    view.connect_draw({
        move |_, _| {
            if !BACKDROP_ACTIVE.load(Ordering::Relaxed) {
                return glib::Propagation::Proceed;
            }
            COORDINATOR.with(|cell| {
                let mut coord = cell.borrow_mut();
                if coord.last_target.is_some_and(|t| t.tab_id == id) {
                    coord.dirty = true;
                }
            });
            glib::Propagation::Proceed
        }
    });

    view.connect_load_changed({
        let app = app.clone();
        move |_, event| {
            COORDINATOR.with(|cell| {
                let mut coord = cell.borrow_mut();
                if coord.last_target.is_some_and(|t| t.tab_id == id) {
                    if event == LoadEvent::Committed {
                        coord.generation = coord.generation.wrapping_add(1);
                        if coord.has_image {
                            coord.has_image = false;
                            set_image(&app, None);
                        }
                    }
                    coord.dirty = true;
                }
            });
        }
    });
}

pub(super) fn attach(app: &AppHandle, content: &Webview, id: u64) {
    let app = app.clone();
    let _ = content.with_webview(move |platform| {
        let view = platform.inner();
        attach_webkit(&app, &view, id);
    });
}

fn start_sampler_loop(app: AppHandle) {
    glib::timeout_add_local(UPDATE_INTERVAL, move || {
        let target = current_target(&app);
        let action = COORDINATOR.with(|cell| {
            let mut coord = cell.borrow_mut();
            let Some(target) = target else {
                // Chrome hidden or switched to instant New Tab: stop polling completely (0 idle CPU).
                BACKDROP_ACTIVE.store(false, Ordering::Relaxed);
                coord.timer_active = false;
                coord.last_target = None;
                coord.ready_at = None;
                coord.dirty = false;
                if coord.has_image {
                    coord.has_image = false;
                    set_image(&app, None);
                }
                return None;
            };

            if coord.last_target != Some(target) {
                coord.last_target = Some(target);
                coord.dirty = true;
            }

            if coord.pending
                || coord.ready_at.is_some_and(|ready| Instant::now() < ready)
                || !coord.dirty
            {
                return Some(None);
            }

            let view = coord.views.get(&target.tab_id).and_then(|w| w.upgrade());
            let Some(view) = view else {
                return Some(None);
            };
            if !view.is_drawable() {
                return Some(None);
            }

            coord.ready_at = None;
            coord.dirty = false;
            coord.pending = true;
            Some(Some((view, target, coord.generation)))
        });

        let Some(maybe_job) = action else {
            return glib::ControlFlow::Break;
        };

        if let Some((view, target, expected_gen)) = maybe_job {
            let app_clone = app.clone();
            view.snapshot(
                SnapshotRegion::Visible,
                SnapshotOptions::NONE,
                gio::Cancellable::NONE,
                move |result| {
                    let still_valid = COORDINATOR.with(|cell| {
                        let mut coord = cell.borrow_mut();
                        coord.pending = false;
                        let current = current_target(&app_clone);
                        if current != Some(target) || coord.generation != expected_gen {
                            if current.is_some() {
                                coord.dirty = true;
                            }
                            return false;
                        }
                        true
                    });

                    if !still_valid {
                        return;
                    }

                    let Some(snapshot) = result
                        .ok()
                        .and_then(|surface| ImageSurface::try_from(surface).ok())
                    else {
                        return;
                    };

                    if let Some(image) = crop_image(&snapshot, target.content, target.surface) {
                        COORDINATOR.with(|cell| {
                            cell.borrow_mut().has_image = true;
                        });
                        set_image(&app_clone, Some((&image, target.surface)));
                    }
                },
            );
        }

        glib::ControlFlow::Continue
    });
}

fn crop_image(snapshot: &ImageSurface, content: LogicalRect, shell: LogicalRect) -> Option<String> {
    let width = ((shell.width + 2.0 * BLEED) / DOWNSAMPLE).ceil() as i32;
    let height = ((shell.height + 2.0 * BLEED) / DOWNSAMPLE).ceil() as i32;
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

    let stride = crop.stride() as usize;
    let data = crop.data().ok()?;
    let crop = RgbImage::from_fn(width as u32, height as u32, |x, y| {
        let offset = y as usize * stride + x as usize * 4;
        let pixel = u32::from_ne_bytes(data[offset..offset + 4].try_into().unwrap());
        let [_, red, green, blue] = pixel.to_be_bytes();
        Rgb([red, green, blue])
    });
    let blurred = fast_blur(&crop, BLUR_RADIUS / DOWNSAMPLE as f32);
    let mut image = Vec::new();
    JpegEncoder::new_with_quality(&mut image, 78)
        .encode_image(&blurred)
        .ok()?;
    Some(base64::engine::general_purpose::STANDARD.encode(image))
}

fn set_image(app: &AppHandle, image: Option<(&str, LogicalRect)>) {
    let Some(shell) = app.get_webview(TOPBAR_WEBVIEW_LABEL) else {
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
        "{{ const root = document.documentElement; const style = root.style; {css} }}"
    ));
}
