use std::collections::HashSet;
use std::fs;
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};
use url::Url;

use crate::security::{
    MAIN_WINDOW_LABEL, is_allowed_content_navigation, is_browser_viewable_local_file_path,
    is_local_pdf_path,
};

pub const NIMBLE_TAB_MIME: &str = "application/x-nimble-tab";
#[cfg(target_os = "linux")]
pub const URI_LIST_MIME: &str = "text/uri-list";
#[cfg(target_os = "linux")]
const TAB_DRAG_INFO: u32 = 4201;
#[cfg(target_os = "linux")]
const URI_LIST_DRAG_INFO: u32 = 4202;
const MAX_PAYLOAD_BYTES: usize = 64 * 1024;
const MAX_FAVICON_DATA_URL_LEN: usize = 32 * 1024;
pub const MAX_DROPPED_FILES: usize = 16;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum DroppedFileAction {
    Pdf(PathBuf),
    BrowserViewable(PathBuf, Url),
    Unsupported,
}

/// Returns `true` when an OS file drop at shell CSS coordinates `(x, y)` should be accepted by
/// `shell-topbar` (opening the file in Nimble) rather than passing through to an underlying live
/// webpage dropzone (e.g. Gemini chatbox, Messenger, Gmail, Discord).
pub fn should_topbar_accept_file_drop(snapshot: &crate::ShellSnapshot, x: f64, y: f64) -> bool {
    if !x.is_finite() || !y.is_finite() {
        return false;
    }
    if snapshot.active_overlay.is_some() || snapshot.tab_ui.is_some() {
        return true;
    }
    let visible_web = snapshot.visible_web_tabs();
    if visible_web.is_empty() {
        return true;
    }
    let mut min_web_y = f64::INFINITY;
    let mut min_web_x = f64::INFINITY;
    for (_tab_id, rect) in &visible_web {
        min_web_y = min_web_y.min(rect.y);
        min_web_x = min_web_x.min(rect.x);
        if x >= rect.x && x <= rect.x + rect.width && y >= rect.y && y <= rect.y + rect.height {
            return false;
        }
    }
    // Accept drops only inside the actual top chrome strip or vertical tab rail (or an
    // internal split-view pane), never on outer border/rim pixels beside a live webpage.
    if y < min_web_y {
        return true;
    }
    if snapshot.preferences.vertical_tabs && x < min_web_x {
        return true;
    }
    if let Some(split) = snapshot.visible_split() {
        let (left, right) = split.bounds(snapshot.content_rect);
        for (id, pane) in [(split.left, left), (split.right, right)] {
            if x >= pane.x
                && x <= pane.x + pane.width
                && y >= pane.y
                && y <= pane.y + pane.height
                && !visible_web.iter().any(|(web_id, _)| *web_id == id)
            {
                return true;
            }
        }
    }
    false
}

/// Parses an RFC 2483 `text/uri-list` payload (or newline-separated local paths) into
/// deduplicated local file paths, capped at `MAX_DROPPED_FILES`.
pub fn parse_uri_list_paths(raw: &str) -> Vec<PathBuf> {
    let mut out = Vec::new();
    let mut seen = HashSet::new();
    for line in raw.lines() {
        let trimmed = line.trim();
        if trimmed.is_empty() || trimmed.starts_with('#') {
            continue;
        }
        let path_opt = if let Ok(url) = Url::parse(trimmed) {
            if url.scheme() == "file" {
                url.to_file_path().ok()
            } else {
                None
            }
        } else {
            let candidate = PathBuf::from(trimmed);
            candidate.is_absolute().then_some(candidate)
        };
        if let Some(path) = path_opt
            && seen.insert(path.clone())
        {
            out.push(path);
            if out.len() >= MAX_DROPPED_FILES {
                break;
            }
        }
    }
    out
}

/// Classifies a dropped local filesystem path into the appropriate browser action.
/// Directories, non-existent paths, and non-viewable binary/archive/document formats
/// are rejected as `DroppedFileAction::Unsupported`.
pub fn classify_dropped_local_path(path: &Path) -> DroppedFileAction {
    if !path.is_file() {
        return DroppedFileAction::Unsupported;
    }
    let canonical = fs::canonicalize(path).unwrap_or_else(|_| path.to_path_buf());
    if is_local_pdf_path(&canonical) {
        return DroppedFileAction::Pdf(canonical);
    }
    if is_browser_viewable_local_file_path(&canonical)
        && let Ok(file_url) = Url::from_file_path(&canonical)
    {
        return DroppedFileAction::BrowserViewable(canonical, file_url);
    }
    DroppedFileAction::Unsupported
}

pub fn unsupported_drop_message(paths: &[PathBuf]) -> String {
    if paths.len() == 1 {
        let path = &paths[0];
        if path.is_dir() {
            return "Folders cannot be opened in Nimble".to_string();
        }
        if let Some(ext) = path.extension().and_then(|e| e.to_str()) {
            let clean = ext.trim();
            if !clean.is_empty() && clean.len() <= 12 {
                return format!("Can't open .{clean} files in Nimble");
            }
        }
        return "Can't open this file type in Nimble".to_string();
    }
    "Can't open those file types in Nimble".to_string()
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct FileDropPreviewEvent {
    pub active: bool,
}

fn default_source_window() -> String {
    MAIN_WINDOW_LABEL.to_string()
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct TabDragPayload {
    pub source_pid: u32,
    #[serde(default = "default_source_window")]
    pub source_window: String,
    pub tab_id: u64,
    pub title: String,
    pub url: String,
    pub page_kind: String,
    #[serde(default)]
    pub pdf_path: Option<String>,
    #[serde(default)]
    pub favicon_data_url: Option<String>,
    #[serde(default)]
    pub pinned: bool,
    #[serde(default)]
    pub muted: bool,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct TabDropTargetEvent {
    pub active: bool,
    pub insert_index: Option<usize>,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct TabTearPreviewEvent {
    pub active: bool,
    pub side: Option<String>,
    pub has_peer_window: bool,
}

impl TabDragPayload {
    pub fn to_json_bytes(&self) -> Result<Vec<u8>, String> {
        serde_json::to_vec(self).map_err(|err| format!("failed to serialize dragged tab: {err}"))
    }

    pub fn from_json_bytes(bytes: &[u8]) -> Option<Self> {
        if bytes.is_empty() || bytes.len() > MAX_PAYLOAD_BYTES {
            return None;
        }
        let mut payload: Self = serde_json::from_slice(bytes).ok()?;
        if payload.source_window.trim().is_empty() {
            payload.source_window = default_source_window();
        }
        payload.title = payload.title.trim().chars().take(180).collect();
        if payload.title.is_empty() {
            payload.title = "New tab".to_string();
        }
        payload.favicon_data_url = payload.favicon_data_url.filter(|s| {
            s.starts_with("data:image/png;base64,") && s.len() <= MAX_FAVICON_DATA_URL_LEN
        });

        match payload.page_kind.as_str() {
            "web" => {
                let parsed = Url::parse(payload.url.trim()).ok()?;
                if !is_allowed_content_navigation(&parsed) {
                    return None;
                }
                payload.url = parsed.to_string();
                payload.pdf_path = None;
            }
            "downloads" => {
                payload.url.clear();
                payload.pdf_path = None;
                payload.title = "Downloads".to_string();
            }
            "history" => {
                payload.url.clear();
                payload.pdf_path = None;
                payload.title = "History".to_string();
            }
            "settings" => {
                payload.url.clear();
                payload.pdf_path = None;
                payload.title = "Settings".to_string();
            }
            "privacy-policy" => {
                payload.url.clear();
                payload.pdf_path = None;
                payload.title = "Privacy Policy".to_string();
            }
            "legal-terms" => {
                payload.url.clear();
                payload.pdf_path = None;
                payload.title = "Legal Terms".to_string();
            }
            "pdf-viewer" => {
                payload.url.clear();
                let path = payload.pdf_path.as_deref()?.trim();
                if path.is_empty() {
                    return None;
                }
            }
            "new-tab" | "private-tab" => {
                payload.url.clear();
                payload.pdf_path = None;
                payload.title = "New tab".to_string();
            }
            _ => return None,
        }

        Some(payload)
    }
}

#[derive(Debug, Clone, Deserialize)]
pub struct TabDropSlot {
    pub index: usize,
    pub midpoint: f64,
}

/// Maps a drop X coordinate over a window's tab bar into an insertion index in `0..=tab_count`.
pub fn compute_drop_tab_index(drop_x: f64, tab_count: usize) -> usize {
    // Matches the tab bar's 10px inset, 26px logo, and 6px gap in styles.css.
    const TAB_STRIP_LEFT_OFFSET_PX: f64 = 42.0;
    const ESTIMATED_TAB_SLOT_PX: f64 = 196.0;
    if tab_count == 0 || !drop_x.is_finite() || drop_x <= TAB_STRIP_LEFT_OFFSET_PX {
        return 0;
    }
    let strip_x = drop_x - TAB_STRIP_LEFT_OFFSET_PX;
    let idx = ((strip_x + ESTIMATED_TAB_SLOT_PX * 0.45) / ESTIMATED_TAB_SLOT_PX).floor() as usize;
    idx.min(tab_count)
}

#[cfg(target_os = "linux")]
pub mod linux {
    use std::cell::RefCell;
    use std::collections::{HashMap, HashSet};
    use std::f64::consts::FRAC_PI_2;
    use std::fs;
    use std::path::{Path, PathBuf};
    use std::process;

    use base64::Engine;
    use gdk::gdk_pixbuf::{Pixbuf, PixbufLoader};
    use gdk::prelude::{DeviceExt, GdkContextExt, MonitorExt, PixbufLoaderExt, SeatExt};
    use glib::object::{ObjectExt, ObjectType};
    use gtk::cairo::{Context, Extend, Filter, Format, ImageSurface, Surface};
    use gtk::prelude::{DragContextExtManual, WidgetExt, WidgetExtManual};
    use serde::Serialize;
    use tauri::{AppHandle, Emitter, Manager};
    use url::Url;
    use webkit2gtk::{SnapshotOptions, SnapshotRegion, WebViewExt};

    use super::{
        FileDropPreviewEvent, MAX_DROPPED_FILES, NIMBLE_TAB_MIME, TAB_DRAG_INFO, TabDragPayload,
        TabDropTargetEvent, TabTearPreviewEvent, URI_LIST_DRAG_INFO, URI_LIST_MIME,
        compute_drop_tab_index, parse_uri_list_paths,
    };
    use crate::security::topbar_label_for_window;
    use crate::{DetachSide, ShellState};

    const PREVIEW_W: i32 = 296;
    const PREVIEW_H: i32 = 196;
    const HEADER_H: f64 = 28.0;
    const CORNER_R: f64 = 10.0;
    const HOT_X: i32 = 148;
    const HOT_Y: i32 = 16;

    const TAB_DROP_TARGET_EVENT: &str = "shell:tab-drop-target";
    const TAB_TEAR_PREVIEW_EVENT: &str = "shell:tab-tear-preview";
    const TAB_DRAG_ENDED_EVENT: &str = "shell:tab-drag-ended";
    const FILE_DROP_PREVIEW_EVENT: &str = "shell:file-drop-preview";

    #[derive(Clone)]
    struct PreparedPreview {
        tab_id: u64,
        pixbuf: Pixbuf,
    }

    struct ActiveOutgoingDrag {
        source_window: String,
        tab_id: u64,
        payload: TabDragPayload,
        context: gdk::DragContext,
        last_client_x: f64,
        accepted_by_peer: bool,
        dropped_on_self: bool,
        cancelled_by_user: bool,
    }

    thread_local! {
        static TOPBAR_WIDGETS: RefCell<HashMap<String, gtk::Widget>> =
            RefCell::new(HashMap::new());
        static LAST_POINTER_EVENTS: RefCell<HashMap<String, gdk::Event>> =
            RefCell::new(HashMap::new());
        static PREPARED_PREVIEW: RefCell<Option<PreparedPreview>> = const { RefCell::new(None) };
        static ACTIVE_DRAG: RefCell<Option<ActiveOutgoingDrag>> = const { RefCell::new(None) };
        static DROP_STATES: RefCell<HashMap<String, (bool, Option<usize>)>> =
            RefCell::new(HashMap::new());
        static TEAR_PREVIEW_SIDES: RefCell<HashMap<String, Option<(DetachSide, bool)>>> =
            RefCell::new(HashMap::new());
        static FILE_DROP_PREVIEWS: RefCell<HashMap<String, bool>> =
            RefCell::new(HashMap::new());
        static PENDING_TOPBAR_FILE_DROPS: RefCell<HashMap<String, std::time::Instant>> =
            RefCell::new(HashMap::new());
        static PENDING_CONTENT_FILE_DROPS: RefCell<HashMap<usize, (std::time::Instant, i32, i32)>> =
            RefCell::new(HashMap::new());
        static HOVERED_CONTENT_FILE_DROPS: RefCell<HashMap<usize, (std::time::Instant, Vec<PathBuf>)>> =
            RefCell::new(HashMap::new());
        static TOPBAR_DND_PASSTHROUGH: RefCell<HashMap<String, (std::time::Instant, bool)>> =
            RefCell::new(HashMap::new());
        static PENDING_DROP_BRIDGE_VIEWS: RefCell<HashMap<u64, glib::WeakRef<webkit2gtk::WebView>>> =
            RefCell::new(HashMap::new());
    }

    static NEXT_DROP_BRIDGE_TOKEN: std::sync::atomic::AtomicU64 =
        std::sync::atomic::AtomicU64::new(1);

    const MAX_DROP_UPLOAD_FILE_BYTES: u64 = 48 * 1024 * 1024;

    fn guess_mime_type(path: &Path) -> &'static str {
        match path
            .extension()
            .and_then(|e| e.to_str())
            .map(|e| e.to_ascii_lowercase())
            .as_deref()
        {
            Some("pdf") => "application/pdf",
            Some("png") => "image/png",
            Some("jpg" | "jpeg") => "image/jpeg",
            Some("gif") => "image/gif",
            Some("webp") => "image/webp",
            Some("svg") => "image/svg+xml",
            Some("bmp") => "image/bmp",
            Some("ico") => "image/x-icon",
            Some("mp4") => "video/mp4",
            Some("webm") => "video/webm",
            Some("mp3") => "audio/mpeg",
            Some("wav") => "audio/wav",
            Some("ogg") => "audio/ogg",
            Some("txt" | "log") => "text/plain",
            Some("md") => "text/markdown",
            Some("html" | "htm") => "text/html",
            Some("css") => "text/css",
            Some("js" | "mjs") => "text/javascript",
            Some("json") => "application/json",
            Some("csv") => "text/csv",
            Some("xml") => "application/xml",
            Some("zip") => "application/zip",
            Some("gz") => "application/gzip",
            Some("docx") => {
                "application/vnd.openxmlformats-officedocument.wordprocessingml.document"
            }
            Some("xlsx") => "application/vnd.openxmlformats-officedocument.spreadsheetml.sheet",
            Some("pptx") => {
                "application/vnd.openxmlformats-officedocument.presentationml.presentation"
            }
            _ => "application/octet-stream",
        }
    }

    fn dispatch_linux_file_drop_bridge(
        app: &AppHandle,
        win: &str,
        content_wv: &webkit2gtk::WebView,
        x: i32,
        y: i32,
        paths: Vec<PathBuf>,
    ) {
        if paths.is_empty() {
            return;
        }
        let app_h = app.clone();
        let win_l = win.to_string();
        let token = NEXT_DROP_BRIDGE_TOKEN.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        PENDING_DROP_BRIDGE_VIEWS.with(|cell| {
            cell.borrow_mut().insert(token, content_wv.downgrade());
        });
        let paths_for_fallback = paths.clone();
        std::thread::spawn(move || {
            #[derive(Serialize)]
            #[serde(rename_all = "camelCase")]
            struct DropFileJs {
                name: String,
                r#type: &'static str,
                last_modified: u64,
                b64: String,
            }

            let mut encoded = Vec::new();
            for path in paths.into_iter().take(MAX_DROPPED_FILES) {
                let Ok(meta) = fs::metadata(&path) else {
                    continue;
                };
                if !meta.is_file() || meta.len() > MAX_DROP_UPLOAD_FILE_BYTES {
                    continue;
                }
                let Ok(bytes) = fs::read(&path) else {
                    continue;
                };
                let name = path
                    .file_name()
                    .and_then(|n| n.to_str())
                    .unwrap_or("file")
                    .to_string();
                let last_modified = meta
                    .modified()
                    .ok()
                    .and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok())
                    .map(|d| d.as_millis() as u64)
                    .unwrap_or(0);
                encoded.push(DropFileJs {
                    name,
                    r#type: guess_mime_type(&path),
                    last_modified,
                    b64: base64::engine::general_purpose::STANDARD.encode(&bytes),
                });
            }
            let payload_json = if encoded.is_empty() {
                None
            } else {
                serde_json::to_string(&encoded).ok()
            };
            let app_main = app_h.clone();
            let _ = app_h.run_on_main_thread(move || {
                let wv_weak =
                    PENDING_DROP_BRIDGE_VIEWS.with(|cell| cell.borrow_mut().remove(&token));
                let (Some(wv_weak), Some(payload_json)) = (wv_weak, payload_json) else {
                    return;
                };
                let js = format!(
                    "(function(){{ return typeof window.__nimbleDeliverDroppedFiles === 'function' ? window.__nimbleDeliverDroppedFiles({x}, {y}, {payload_json}) : 'missing'; }})()"
                );
                // Wait a brief beat so WebKitGTK's native `drop` event runs first (if native
                // `dataTransfer.files` already worked, the JS bridge detects it and is a no-op).
                glib::timeout_add_local_once(std::time::Duration::from_millis(35), move || {
                    let Some(wv) = wv_weak.upgrade() else {
                        return;
                    };
                    let app_cb = app_main.clone();
                    let win_cb = win_l.clone();
                    let fallback_paths = paths_for_fallback.clone();
                    wv.evaluate_javascript(
                        &js,
                        Some(crate::NIMBLE_INTERNAL_WORLD),
                        None,
                        None::<&gio::Cancellable>,
                        move |res| {
                            if let Ok(val) = res
                                && val.to_string().trim() == "unhandled"
                            {
                                let _ = crate::open_dropped_local_files(
                                    &app_cb,
                                    &win_cb,
                                    fallback_paths,
                                );
                            }
                        },
                    );
                });
            });
        });
    }

    /// Temporarily shrinks `topbar_wv` out of the live webpage area during an active external
    /// OS drag (e.g. dragging files from Nautilus/Dolphin into Google Drive, Gemini, or ChatGPT).
    /// GTK3's `gtk_drag_find_widget()` tests widget allocations rather than `input_shape_combine_region`,
    /// so a full-viewport `topbar_wv` layered above `content_host` would otherwise intercept all
    /// `drag-motion`/`drag-drop` events before `content_wv` ever sees them.
    fn begin_topbar_dnd_passthrough(
        app: &AppHandle,
        win: &str,
        topbar_widget: &gtk::Widget,
        snap: &crate::ShellSnapshot,
    ) {
        let now = std::time::Instant::now();
        let newly_entered = TOPBAR_DND_PASSTHROUGH.with(|cell| {
            let mut map = cell.borrow_mut();
            let was_active = map.contains_key(win);
            let inside_content = map.get(win).is_some_and(|(_, active)| *active);
            map.insert(win.to_string(), (now, inside_content));
            !was_active
        });

        let scale = snap.preferences.ui_scale();
        let vw = (snap.viewport.width * scale).round().max(1.0) as i32;
        let visible_web = snap.visible_web_tabs();
        let min_web_y = visible_web
            .iter()
            .map(|(_, r)| r.y)
            .fold(f64::INFINITY, f64::min);
        let strip_h = if min_web_y.is_finite() && min_web_y >= 1.0 {
            (min_web_y * scale).floor() as i32
        } else {
            1
        };
        topbar_widget.set_size_request(vw, strip_h);
        topbar_widget.queue_resize();

        if newly_entered {
            let app_w = app.clone();
            let win_w = win.to_string();
            glib::timeout_add_local(std::time::Duration::from_millis(240), move || {
                // Never expire while the user is actively holding/hovering a drag inside
                // `content_wv` (even if motionless for several seconds while aiming at a folder).
                // Only expire if the drag left `content_wv` (or never entered it) for >= 400ms.
                let should_restore =
                    TOPBAR_DND_PASSTHROUGH.with(|cell| match cell.borrow().get(&win_w) {
                        None => false,
                        Some((ts, inside_content)) => {
                            !*inside_content
                                && ts.elapsed() >= std::time::Duration::from_millis(400)
                        }
                    });
                let still_tracked =
                    TOPBAR_DND_PASSTHROUGH.with(|cell| cell.borrow().contains_key(&win_w));
                if !still_tracked {
                    glib::ControlFlow::Break
                } else if should_restore {
                    restore_topbar_dnd_passthrough(&app_w, &win_w);
                    glib::ControlFlow::Break
                } else {
                    glib::ControlFlow::Continue
                }
            });
        }
    }

    fn set_content_dnd_active(win: &str, active: bool) {
        TOPBAR_DND_PASSTHROUGH.with(|cell| {
            let mut map = cell.borrow_mut();
            if let Some(entry) = map.get_mut(win) {
                entry.0 = std::time::Instant::now();
                entry.1 = active;
            }
        });
    }

    fn restore_topbar_dnd_passthrough(app: &AppHandle, win: &str) {
        let was_active =
            TOPBAR_DND_PASSTHROUGH.with(|cell| cell.borrow_mut().remove(win).is_some());
        if !was_active {
            return;
        }
        let Some(snap) = app.state::<ShellState>().snapshot_for(win) else {
            return;
        };
        let scale = snap.preferences.ui_scale();
        let vw = (snap.viewport.width * scale).round().max(1.0) as i32;
        let vh = (snap.viewport.height * scale).round().max(1.0) as i32;
        TOPBAR_WIDGETS.with(|cell| {
            if let Some(widget) = cell.borrow().get(win) {
                widget.set_size_request(vw, vh);
                widget.queue_resize();
            }
        });
        crate::sync_chrome_input_from_state(app, win);
    }

    pub fn detach_window(win: &str) {
        TOPBAR_WIDGETS.with(|m| {
            m.borrow_mut().remove(win);
        });
        LAST_POINTER_EVENTS.with(|m| {
            m.borrow_mut().remove(win);
        });
        DROP_STATES.with(|m| {
            m.borrow_mut().remove(win);
        });
        TEAR_PREVIEW_SIDES.with(|m| {
            m.borrow_mut().remove(win);
        });
        FILE_DROP_PREVIEWS.with(|m| {
            m.borrow_mut().remove(win);
        });
        PENDING_TOPBAR_FILE_DROPS.with(|m| {
            m.borrow_mut().remove(win);
        });
        TOPBAR_DND_PASSTHROUGH.with(|m| {
            m.borrow_mut().remove(win);
        });
    }

    fn emit_file_drop_preview(app: &AppHandle, win: &str, active: bool) {
        let changed = FILE_DROP_PREVIEWS.with(|cell| {
            let mut map = cell.borrow_mut();
            let cur = map.entry(win.to_string()).or_insert(false);
            if *cur == active {
                false
            } else {
                *cur = active;
                true
            }
        });
        if changed {
            let _ = app.emit_to(
                topbar_label_for_window(win),
                FILE_DROP_PREVIEW_EVENT,
                FileDropPreviewEvent { active },
            );
        }
    }

    fn emit_tear_preview(app: &AppHandle, win: &str, preview: Option<(DetachSide, bool)>) {
        let changed = TEAR_PREVIEW_SIDES.with(|cell| {
            let mut map = cell.borrow_mut();
            let cur = map.entry(win.to_string()).or_insert(None);
            if *cur == preview {
                false
            } else {
                *cur = preview;
                true
            }
        });
        if changed {
            let _ = app.emit_to(
                topbar_label_for_window(win),
                TAB_TEAR_PREVIEW_EVENT,
                TabTearPreviewEvent {
                    active: preview.is_some(),
                    side: preview.map(|(s, _)| s.as_arg().to_string()),
                    has_peer_window: preview.is_some_and(|(_, has_peer)| has_peer),
                },
            );
        }
    }

    fn nimble_tab_atom() -> gdk::Atom {
        gdk::Atom::intern(NIMBLE_TAB_MIME)
    }

    fn uri_list_atom() -> gdk::Atom {
        gdk::Atom::intern(URI_LIST_MIME)
    }

    fn context_has_nimble_tab(ctx: &gdk::DragContext) -> bool {
        let atom = nimble_tab_atom();
        ctx.list_targets().into_iter().any(|t| t == atom)
    }

    fn context_has_uri_list(ctx: &gdk::DragContext) -> bool {
        let atom = uri_list_atom();
        ctx.list_targets().into_iter().any(|t| t == atom)
    }

    fn extract_selection_file_paths(selection: &gtk::SelectionData) -> Vec<PathBuf> {
        let uris = selection.uris();
        if !uris.is_empty() {
            let mut out = Vec::new();
            let mut seen = HashSet::new();
            for raw in uris {
                if let Ok(url) = Url::parse(raw.as_str().trim())
                    && url.scheme() == "file"
                    && let Ok(path) = url.to_file_path()
                    && seen.insert(path.clone())
                {
                    out.push(path);
                    if out.len() >= MAX_DROPPED_FILES {
                        break;
                    }
                }
            }
            if !out.is_empty() {
                return out;
            }
        }
        let bytes = selection.data();
        let text = String::from_utf8_lossy(&bytes);
        parse_uri_list_paths(&text)
    }

    fn emit_drop_target(app: &AppHandle, win: &str, active: bool, insert_index: Option<usize>) {
        let changed = DROP_STATES.with(|cell| {
            let mut map = cell.borrow_mut();
            let entry = map.entry(win.to_string()).or_insert((false, None));
            if *entry == (active, insert_index) {
                false
            } else {
                *entry = (active, insert_index);
                true
            }
        });
        if changed {
            let _ = app.emit_to(
                topbar_label_for_window(win),
                TAB_DROP_TARGET_EVENT,
                TabDropTargetEvent {
                    active,
                    insert_index,
                },
            );
        }
    }

    fn draw_rounded_rect(ctx: &Context, x: f64, y: f64, w: f64, h: f64, r: f64) {
        let r = r.min(w * 0.5).min(h * 0.5);
        ctx.new_sub_path();
        ctx.arc(x + w - r, y + r, r, -FRAC_PI_2, 0.0);
        ctx.arc(x + w - r, y + h - r, r, 0.0, FRAC_PI_2);
        ctx.arc(x + r, y + h - r, r, FRAC_PI_2, std::f64::consts::PI);
        ctx.arc(x + r, y + r, r, std::f64::consts::PI, 3.0 * FRAC_PI_2);
        ctx.close_path();
    }

    fn decode_favicon_pixbuf(data_url: Option<&str>) -> Option<Pixbuf> {
        let raw = data_url?.strip_prefix("data:image/png;base64,")?;
        let bytes = base64::engine::general_purpose::STANDARD.decode(raw).ok()?;
        let loader = PixbufLoader::new();
        loader.write(&bytes).ok()?;
        loader.close().ok()?;
        loader.pixbuf()
    }

    fn render_preview_card(
        title: &str,
        subtitle: &str,
        favicon_data_url: Option<&str>,
        page_surface: Option<&Surface>,
    ) -> Option<Pixbuf> {
        let surface = ImageSurface::create(Format::ARgb32, PREVIEW_W, PREVIEW_H).ok()?;
        let ctx = Context::new(&surface).ok()?;
        let w = f64::from(PREVIEW_W);
        let h = f64::from(PREVIEW_H);

        draw_rounded_rect(&ctx, 1.0, 1.0, w - 2.0, h - 2.0, CORNER_R);
        ctx.save().ok()?;
        ctx.clip();

        ctx.set_source_rgba(0.11, 0.11, 0.13, 0.94);
        ctx.paint().ok()?;

        ctx.set_source_rgba(0.16, 0.16, 0.19, 0.98);
        ctx.rectangle(0.0, 0.0, w, HEADER_H);
        ctx.fill().ok()?;

        ctx.set_source_rgba(1.0, 1.0, 1.0, 0.14);
        ctx.rectangle(0.0, HEADER_H - 1.0, w, 1.0);
        ctx.fill().ok()?;

        let text_x = if let Some(fav) = decode_favicon_pixbuf(favicon_data_url) {
            ctx.save().ok()?;
            let fw = f64::from(fav.width().max(1));
            let fh = f64::from(fav.height().max(1));
            ctx.translate(10.0, 7.0);
            ctx.scale(14.0 / fw, 14.0 / fh);
            ctx.set_source_pixbuf(&fav, 0.0, 0.0);
            ctx.paint().ok()?;
            ctx.restore().ok()?;
            30.0
        } else {
            ctx.set_source_rgba(0.45, 0.68, 0.98, 0.92);
            ctx.arc(16.0, HEADER_H * 0.5, 4.0, 0.0, std::f64::consts::TAU);
            ctx.fill().ok()?;
            27.0
        };

        ctx.select_font_face(
            "Sans",
            gtk::cairo::FontSlant::Normal,
            gtk::cairo::FontWeight::Bold,
        );
        ctx.set_font_size(11.5);
        ctx.set_source_rgba(0.96, 0.96, 0.98, 0.96);
        let short_title: String = if title.chars().count() > 30 {
            format!("{}…", title.chars().take(29).collect::<String>())
        } else {
            title.to_string()
        };
        ctx.move_to(text_x, 18.0);
        let _ = ctx.show_text(&short_title);

        let body_y = HEADER_H;
        let body_h = h - HEADER_H;
        ctx.save().ok()?;
        ctx.rectangle(0.0, body_y, w, body_h);
        ctx.clip();

        if let Some(page) = page_surface
            && let Ok(img) = ImageSurface::try_from(page.clone())
            && img.width() > 0
            && img.height() > 0
        {
            let sw = f64::from(img.width());
            let sh = f64::from(img.height());
            let scale = (w / sw).min(body_h / sh);
            let draw_w = sw * scale;
            let draw_h = sh * scale;
            let offset_x = (w - draw_w) * 0.5;
            let offset_y = body_y + (body_h - draw_h) * 0.5;
            ctx.set_source_rgba(0.11, 0.11, 0.13, 0.94);
            ctx.rectangle(0.0, body_y, w, body_h);
            ctx.fill().ok()?;
            ctx.translate(offset_x, offset_y);
            ctx.scale(scale, scale);
            ctx.set_source_surface(&img, 0.0, 0.0).ok()?;
            let pattern = ctx.source();
            pattern.set_filter(Filter::Good);
            pattern.set_extend(Extend::Pad);
            ctx.paint_with_alpha(0.95).ok()?;
        } else {
            ctx.set_source_rgba(0.13, 0.13, 0.16, 0.92);
            ctx.rectangle(0.0, body_y, w, body_h);
            ctx.fill().ok()?;

            draw_rounded_rect(&ctx, 18.0, body_y + 18.0, w - 36.0, body_h - 36.0, 8.0);
            ctx.set_source_rgba(1.0, 1.0, 1.0, 0.05);
            ctx.fill_preserve().ok()?;
            ctx.set_source_rgba(1.0, 1.0, 1.0, 0.12);
            ctx.set_line_width(1.0);
            ctx.stroke().ok()?;

            ctx.select_font_face(
                "Sans",
                gtk::cairo::FontSlant::Normal,
                gtk::cairo::FontWeight::Bold,
            );
            ctx.set_font_size(13.0);
            ctx.set_source_rgba(0.92, 0.92, 0.96, 0.9);
            let center_title: String = if title.chars().count() > 26 {
                format!("{}…", title.chars().take(25).collect::<String>())
            } else {
                title.to_string()
            };
            ctx.move_to(32.0, body_y + body_h * 0.48);
            let _ = ctx.show_text(&center_title);

            if !subtitle.is_empty() {
                ctx.select_font_face(
                    "Sans",
                    gtk::cairo::FontSlant::Normal,
                    gtk::cairo::FontWeight::Normal,
                );
                ctx.set_font_size(10.5);
                ctx.set_source_rgba(0.72, 0.74, 0.80, 0.85);
                let short_sub: String = if subtitle.chars().count() > 36 {
                    format!("{}…", subtitle.chars().take(35).collect::<String>())
                } else {
                    subtitle.to_string()
                };
                ctx.move_to(32.0, body_y + body_h * 0.64);
                let _ = ctx.show_text(&short_sub);
            }
        }
        ctx.restore().ok()?;
        ctx.restore().ok()?;

        draw_rounded_rect(&ctx, 1.0, 1.0, w - 2.0, h - 2.0, CORNER_R);
        ctx.set_source_rgba(0.96, 0.96, 0.98, 0.42);
        ctx.set_line_width(1.5);
        ctx.stroke().ok()?;

        drop(ctx);
        gdk::pixbuf_get_from_surface(&surface, 0, 0, PREVIEW_W, PREVIEW_H)
    }

    pub fn prepare_drag_preview(app: &AppHandle, win: &str, tab_id: u64) {
        let Some(payload) = crate::build_tab_drag_payload(app, win, tab_id) else {
            return;
        };
        let title = payload.title.clone();
        let subtitle = payload.url.clone();
        let fav = payload.favicon_data_url.clone();
        let win_label = win.to_string();

        let app_clone = app.clone();
        let _ = app.run_on_main_thread(move || {
            if let Some(fallback) = render_preview_card(&title, &subtitle, fav.as_deref(), None) {
                PREPARED_PREVIEW.with(|cell| {
                    *cell.borrow_mut() = Some(PreparedPreview {
                        tab_id,
                        pixbuf: fallback,
                    });
                });
            }

            let title_async = title.clone();
            let sub_async = subtitle.clone();
            let fav_async = fav.clone();
            crate::with_linux_content_tab(&app_clone, &win_label, tab_id, move |wv| {
                if !wv.is_visible() && wv.allocated_width() <= 1 {
                    return;
                }
                wv.snapshot(
                    SnapshotRegion::Visible,
                    SnapshotOptions::NONE,
                    gio::Cancellable::NONE,
                    move |result| {
                        let Ok(surface) = result else {
                            return;
                        };
                        let Some(upgraded) = render_preview_card(
                            &title_async,
                            &sub_async,
                            fav_async.as_deref(),
                            Some(&surface),
                        ) else {
                            return;
                        };
                        PREPARED_PREVIEW.with(|cell| {
                            *cell.borrow_mut() = Some(PreparedPreview {
                                tab_id,
                                pixbuf: upgraded.clone(),
                            });
                        });
                        ACTIVE_DRAG.with(|cell| {
                            if let Some(active) = cell.borrow().as_ref()
                                && active.tab_id == tab_id
                            {
                                active.context.drag_set_icon_pixbuf(&upgraded, HOT_X, HOT_Y);
                            }
                        });
                    },
                );
            });
        });
    }

    fn query_hyprland_cursor_x() -> Option<i32> {
        std::env::var_os("HYPRLAND_INSTANCE_SIGNATURE")?;
        let output = std::process::Command::new("hyprctl")
            .arg("cursorpos")
            .output()
            .ok()?;
        if !output.status.success() {
            return None;
        }
        let text = String::from_utf8_lossy(&output.stdout);
        let first = text.split(',').next()?.trim();
        first.parse::<i32>().ok()
    }

    fn resolve_detach_side(app: &AppHandle, source_win: &str, last_client_x: f64) -> DetachSide {
        if let Some(cursor_x) = query_hyprland_cursor_x()
            && let Some(window) = app.get_window(source_win)
            && let Some(monitor) = window
                .current_monitor()
                .ok()
                .flatten()
                .or_else(|| window.primary_monitor().ok().flatten())
        {
            let pos = monitor.position();
            let size = monitor.size();
            if size.width > 0 {
                let scale = window.scale_factor().unwrap_or(1.0).max(0.5);
                let logical_left = (f64::from(pos.x) / scale).round() as i32;
                let logical_w = (f64::from(size.width) / scale).round() as i32;
                let mid = logical_left + logical_w / 2;
                return if cursor_x < mid {
                    DetachSide::Left
                } else {
                    DetachSide::Right
                };
            }
        }

        if std::env::var_os("WAYLAND_DISPLAY").is_none()
            && let Some(display) = gdk::Display::default()
            && let Some(seat) = display.default_seat()
            && let Some(pointer) = seat.pointer()
        {
            let (_screen, ptr_x, ptr_y) = pointer.position();
            if (ptr_x != 0 || ptr_y != 0)
                && let Some(monitor) = display.monitor_at_point(ptr_x, ptr_y)
            {
                let geom = monitor.geometry();
                if geom.width() > 0 {
                    let mid = geom.x() + geom.width() / 2;
                    return if ptr_x < mid {
                        DetachSide::Left
                    } else {
                        DetachSide::Right
                    };
                }
            }
        }

        let viewport_w = app
            .state::<ShellState>()
            .snapshot_for(source_win)
            .map_or(1280.0, |s| s.viewport.width);
        if last_client_x < viewport_w * 0.5 {
            DetachSide::Left
        } else {
            DetachSide::Right
        }
    }

    pub fn begin_native_drag(
        app: &AppHandle,
        win: &str,
        tab_id: u64,
        exit_client_x: f64,
        exit_client_y: f64,
    ) -> Result<bool, String> {
        let Some(payload) = crate::build_tab_drag_payload(app, win, tab_id) else {
            return Ok(false);
        };

        let app_handle = app.clone();
        let win_label = win.to_string();
        let _ = app.run_on_main_thread(move || {
            let widget = TOPBAR_WIDGETS.with(|cell| cell.borrow().get(&win_label).cloned());
            let Some(widget) = widget else {
                return;
            };

            let target_entry =
                gtk::TargetEntry::new(NIMBLE_TAB_MIME, gtk::TargetFlags::empty(), TAB_DRAG_INFO);
            let target_list = gtk::TargetList::new(&[target_entry]);
            let last_event =
                LAST_POINTER_EVENTS.with(|cell| cell.borrow().get(&win_label).cloned());

            let Some(context) = widget.drag_begin_with_coordinates(
                &target_list,
                gdk::DragAction::MOVE,
                1,
                last_event.as_ref(),
                exit_client_x.round() as i32,
                exit_client_y.round() as i32,
            ) else {
                let _ = app_handle.emit_to(
                    topbar_label_for_window(&win_label),
                    TAB_DRAG_ENDED_EVENT,
                    (),
                );
                return;
            };

            let pixbuf = PREPARED_PREVIEW
                .with(|cell| {
                    cell.borrow()
                        .as_ref()
                        .filter(|p| p.tab_id == tab_id)
                        .map(|p| p.pixbuf.clone())
                })
                .or_else(|| {
                    render_preview_card(
                        &payload.title,
                        &payload.url,
                        payload.favicon_data_url.as_deref(),
                        None,
                    )
                });
            if let Some(pb) = pixbuf {
                context.drag_set_icon_pixbuf(&pb, HOT_X, HOT_Y);
            }

            ACTIVE_DRAG.with(|cell| {
                *cell.borrow_mut() = Some(ActiveOutgoingDrag {
                    source_window: win_label,
                    tab_id,
                    payload,
                    context,
                    last_client_x: exit_client_x,
                    accepted_by_peer: false,
                    dropped_on_self: false,
                    cancelled_by_user: false,
                });
            });
        });

        Ok(true)
    }

    fn drop_index(app: &AppHandle, win: &str, x: i32, y: i32, on_chrome: bool) -> usize {
        let state = app.state::<ShellState>();
        let browser = state.browser.lock().expect("shell state lock poisoned");
        let Some(inner) = browser.windows.get(win) else {
            return 0;
        };
        let count = inner.snapshot.tabs.len();
        let vertical = inner.snapshot.preferences.vertical_tabs;
        let scale = inner.chrome_scale;
        let css_x = f64::from(x) / scale;
        let css_y = f64::from(y) / scale;
        if vertical && (!on_chrome || css_x > inner.snapshot.content_rect.x) {
            return count;
        }
        if on_chrome && !inner.tab_drop_slots.is_empty() {
            let coordinate = if vertical { css_y } else { css_x };
            return inner
                .tab_drop_slots
                .iter()
                .find(|slot| coordinate < slot.midpoint)
                .map_or_else(
                    || {
                        inner
                            .tab_drop_slots
                            .last()
                            .map_or(count, |slot| slot.index + 1)
                    },
                    |slot| slot.index,
                )
                .min(count);
        }
        if vertical {
            count
        } else {
            compute_drop_tab_index(css_x, count)
        }
    }

    fn over_tab_strip(app: &AppHandle, win: &str, x: i32, y: i32) -> bool {
        app.state::<ShellState>()
            .snapshot_for(win)
            .is_some_and(|snapshot| {
                let scale = snapshot.preferences.ui_scale();
                if snapshot.preferences.vertical_tabs {
                    f64::from(x) / scale < snapshot.content_rect.x
                } else {
                    f64::from(y) / scale <= 52.0
                }
            })
    }

    fn handle_received_tab_drop(
        app: &AppHandle,
        target_win: &str,
        ctx: &gdk::DragContext,
        position: (i32, i32),
        on_chrome: bool,
        selection: &gtk::SelectionData,
        time: u32,
    ) {
        emit_drop_target(app, target_win, false, None);
        if selection.target() != nimble_tab_atom() {
            return;
        }
        let Some(payload) = TabDragPayload::from_json_bytes(&selection.data()) else {
            ctx.drag_finish(false, false, time);
            return;
        };
        let insert_index = drop_index(app, target_win, position.0, position.1, on_chrome);

        if payload.source_pid == process::id() {
            let payload = ACTIVE_DRAG.with(|cell| {
                let active = cell.borrow();
                let dragged = &active.as_ref()?.payload;
                (ctx.drag_get_source_widget().is_some()
                    && dragged.source_window == payload.source_window
                    && dragged.tab_id == payload.tab_id)
                    .then(|| dragged.clone())
            });
            let Some(payload) = payload else {
                ctx.drag_finish(false, false, time);
                return;
            };
            if payload.source_window == target_win {
                ACTIVE_DRAG.with(|cell| {
                    if let Some(active) = cell.borrow_mut().as_mut() {
                        active.dropped_on_self = true;
                    }
                });
                crate::handle_same_window_tab_drop(app, target_win, payload.tab_id, insert_index);
                ctx.drag_finish(true, false, time);
            } else {
                // Same-process cross-window drag between the two Nimble windows!
                let source_win = payload.source_window.clone();
                let source_tab_id = payload.tab_id;
                let ok =
                    crate::adopt_transferred_tab(app, target_win, payload, insert_index).is_ok();
                if ok {
                    ACTIVE_DRAG.with(|cell| {
                        if let Some(active) = cell.borrow_mut().as_mut() {
                            active.accepted_by_peer = true;
                        }
                    });
                    crate::complete_transferred_tab_removal(app, &source_win, source_tab_id);
                }
                ctx.drag_finish(ok, false, time);
            }
        } else {
            let ok = payload.page_kind != "private-tab"
                && crate::adopt_transferred_tab(app, target_win, payload, insert_index).is_ok();
            ctx.drag_finish(ok, ok, time);
        }
    }

    pub fn attach_topbar_dnd(app: &AppHandle, win: &str, topbar_widget: &gtk::Widget) {
        let win_label = win.to_string();
        TOPBAR_WIDGETS.with(|cell| {
            cell.borrow_mut()
                .insert(win_label.clone(), topbar_widget.clone());
        });

        {
            let w = win_label.clone();
            topbar_widget.connect_button_press_event(move |_, event| {
                if event.button() == 1 {
                    let raw: gdk::Event = (**event).clone();
                    LAST_POINTER_EVENTS.with(|cell| {
                        cell.borrow_mut().insert(w.clone(), raw);
                    });
                }
                glib::Propagation::Proceed
            });
        }

        {
            let w = win_label.clone();
            topbar_widget.connect_motion_notify_event(move |_, event| {
                if event.state().contains(gdk::ModifierType::BUTTON1_MASK) {
                    let raw: gdk::Event = (**event).clone();
                    LAST_POINTER_EVENTS.with(|cell| {
                        cell.borrow_mut().insert(w.clone(), raw);
                    });
                }
                glib::Propagation::Proceed
            });
        }

        let tab_target =
            gtk::TargetEntry::new(NIMBLE_TAB_MIME, gtk::TargetFlags::empty(), TAB_DRAG_INFO);
        let uri_target =
            gtk::TargetEntry::new(URI_LIST_MIME, gtk::TargetFlags::empty(), URI_LIST_DRAG_INFO);
        topbar_widget.drag_dest_set(
            gtk::DestDefaults::empty(),
            &[tab_target, uri_target],
            gdk::DragAction::MOVE | gdk::DragAction::COPY | gdk::DragAction::LINK,
        );

        {
            let app_h = app.clone();
            let w = win_label.clone();
            topbar_widget.connect_drag_motion(move |widget, ctx, x, y, time| {
                if context_has_nimble_tab(ctx) {
                    emit_file_drop_preview(&app_h, &w, false);
                    let is_source_window = ACTIVE_DRAG.with(|cell| {
                        if let Some(active) = cell.borrow_mut().as_mut()
                            && active.source_window == w
                        {
                            active.last_client_x = app_h
                                .state::<ShellState>()
                                .snapshot_for(&w)
                                .map_or(f64::from(x), |snap| {
                                    f64::from(x) / snap.preferences.ui_scale()
                                });
                            true
                        } else {
                            false
                        }
                    });
                    if is_source_window && !over_tab_strip(&app_h, &w, x, y) {
                        emit_drop_target(&app_h, &w, false, None);
                        let has_peer = crate::has_other_browser_window(&app_h, &w);
                        if let Some(snap) = app_h.state::<ShellState>().snapshot_for(&w)
                            && (snap.tabs.len() > 1 || has_peer)
                        {
                            let side = if f64::from(x) / snap.preferences.ui_scale()
                                < snap.viewport.width * 0.5
                            {
                                DetachSide::Left
                            } else {
                                DetachSide::Right
                            };
                            emit_tear_preview(&app_h, &w, Some((side, has_peer)));
                        }
                        ctx.drag_status(gdk::DragAction::empty(), time);
                        widget.stop_signal_emission_by_name("drag-motion");
                        return true;
                    }
                    emit_tear_preview(&app_h, &w, None);
                    ctx.drag_status(gdk::DragAction::MOVE, time);
                    let insert_index = drop_index(&app_h, &w, x, y, true);
                    emit_drop_target(&app_h, &w, true, Some(insert_index));
                    widget.stop_signal_emission_by_name("drag-motion");
                    return true;
                }
                let snap_opt = app_h.state::<ShellState>().snapshot_for(&w);
                let over_topbar_dropzone = snap_opt.as_ref().is_none_or(|snap| {
                    super::should_topbar_accept_file_drop(
                        snap,
                        f64::from(x) / snap.preferences.ui_scale(),
                        f64::from(y) / snap.preferences.ui_scale(),
                    )
                });
                if context_has_uri_list(ctx) {
                    PENDING_TOPBAR_FILE_DROPS.with(|cell| {
                        cell.borrow_mut().remove(&w);
                    });
                    emit_drop_target(&app_h, &w, false, None);
                    emit_tear_preview(&app_h, &w, None);
                    if !over_topbar_dropzone {
                        emit_file_drop_preview(&app_h, &w, false);
                        if let Some(ref snap) = snap_opt {
                            begin_topbar_dnd_passthrough(&app_h, &w, widget, snap);
                        }
                        // Stop WebKitWebViewBase's default drag-motion handler on `topbar_wv`
                        // so it neither calls `gtk_drag_get_data` during hover nor steals the
                        // drag from the live webpage `content_wv` layered underneath.
                        widget.stop_signal_emission_by_name("drag-motion");
                        return false;
                    }
                    emit_file_drop_preview(&app_h, &w, true);
                    ctx.drag_status(gdk::DragAction::COPY, time);
                    // Prevent WebKitWebViewBase from calling `gtk_drag_get_data` on hover.
                    widget.stop_signal_emission_by_name("drag-motion");
                    return true;
                }
                if !over_topbar_dropzone {
                    if let Some(ref snap) = snap_opt {
                        begin_topbar_dnd_passthrough(&app_h, &w, widget, snap);
                    }
                    widget.stop_signal_emission_by_name("drag-motion");
                }
                false
            });
        }

        {
            let app_h = app.clone();
            let w = win_label.clone();
            topbar_widget.connect_drag_leave(move |_widget, _ctx, _time| {
                emit_drop_target(&app_h, &w, false, None);
                emit_file_drop_preview(&app_h, &w, false);
            });
        }

        {
            let app_h = app.clone();
            let w = win_label.clone();
            topbar_widget.connect_drag_drop(move |widget, ctx, x, y, time| {
                if context_has_nimble_tab(ctx) {
                    let is_source_window = ACTIVE_DRAG.with(|cell| {
                        cell.borrow()
                            .as_ref()
                            .is_some_and(|active| active.source_window == w)
                    });
                    if is_source_window && !over_tab_strip(&app_h, &w, x, y) {
                        return false;
                    }
                    widget.drag_get_data(ctx, &nimble_tab_atom(), time);
                    widget.stop_signal_emission_by_name("drag-drop");
                    return true;
                }
                let over_topbar_dropzone =
                    app_h
                        .state::<ShellState>()
                        .snapshot_for(&w)
                        .is_none_or(|snap| {
                            super::should_topbar_accept_file_drop(
                                &snap,
                                f64::from(x) / snap.preferences.ui_scale(),
                                f64::from(y) / snap.preferences.ui_scale(),
                            )
                        });
                if context_has_uri_list(ctx) {
                    if !over_topbar_dropzone {
                        emit_file_drop_preview(&app_h, &w, false);
                        // Pass the drop cleanly through `topbar_wv` to `content_wv` underneath.
                        widget.stop_signal_emission_by_name("drag-drop");
                        return false;
                    }
                    PENDING_TOPBAR_FILE_DROPS.with(|cell| {
                        cell.borrow_mut()
                            .insert(w.clone(), std::time::Instant::now());
                    });
                    widget.drag_get_data(ctx, &uri_list_atom(), time);
                    widget.stop_signal_emission_by_name("drag-drop");
                    return true;
                }
                if !over_topbar_dropzone {
                    widget.stop_signal_emission_by_name("drag-drop");
                }
                false
            });
        }

        {
            let app_h = app.clone();
            let w = win_label.clone();
            topbar_widget.connect_drag_data_received(
                move |widget, ctx, x, y, selection, _info, time| {
                    if selection.target() == nimble_tab_atom() {
                        handle_received_tab_drop(&app_h, &w, ctx, (x, y), true, selection, time);
                        widget.stop_signal_emission_by_name("drag-data-received");
                        return;
                    }
                    if selection.target() == uri_list_atom() {
                        emit_file_drop_preview(&app_h, &w, false);
                        let was_real_drop = PENDING_TOPBAR_FILE_DROPS.with(|cell| {
                            cell.borrow_mut()
                                .remove(&w)
                                .is_some_and(|ts| ts.elapsed() < std::time::Duration::from_secs(2))
                        });
                        let over_topbar_dropzone = app_h
                            .state::<ShellState>()
                            .snapshot_for(&w)
                            .is_none_or(|snap| {
                                super::should_topbar_accept_file_drop(
                                    &snap,
                                    f64::from(x) / snap.preferences.ui_scale(),
                                    f64::from(y) / snap.preferences.ui_scale(),
                                )
                            });
                        if was_real_drop && over_topbar_dropzone {
                            let paths = extract_selection_file_paths(selection);
                            let opened = crate::open_dropped_local_files(&app_h, &w, paths);
                            ctx.drag_finish(opened > 0, false, time);
                        }
                        widget.stop_signal_emission_by_name("drag-data-received");
                    }
                },
            );
        }

        let app_for_drag_data = app.clone();
        topbar_widget.connect_drag_data_get(move |_widget, _ctx, selection, _info, _time| {
            if selection.target() != nimble_tab_atom() {
                return;
            }
            ACTIVE_DRAG.with(|cell| {
                let active = cell.borrow();
                let Some(active) = active.as_ref() else {
                    return;
                };
                let state = app_for_drag_data.state::<ShellState>();
                let Ok(profile) = state.profile_for(&active.payload.source_window) else {
                    return;
                };
                let mut payload = active.payload.clone();
                if profile.is_some() {
                    // Native drag data is visible outside Nimble. Send only an in-process reference.
                    payload.title.clear();
                    payload.url.clear();
                    payload.page_kind = "private-tab".to_string();
                    payload.pdf_path = None;
                    payload.favicon_data_url = None;
                }
                if let Ok(bytes) = payload.to_json_bytes() {
                    selection.set(&nimble_tab_atom(), 8, &bytes);
                }
            });
        });

        {
            let app_h = app.clone();
            topbar_widget.connect_drag_data_delete(move |_widget, _ctx| {
                let transferred = ACTIVE_DRAG.with(|cell| {
                    if let Some(active) = cell.borrow_mut().as_mut() {
                        if active.accepted_by_peer {
                            return None;
                        }
                        active.accepted_by_peer = true;
                        Some((active.source_window.clone(), active.tab_id))
                    } else {
                        None
                    }
                });
                if let Some((source_win, tab_id)) = transferred {
                    crate::complete_transferred_tab_removal(&app_h, &source_win, tab_id);
                }
            });
        }

        topbar_widget.connect_drag_failed(|_widget, _ctx, result| {
            if result == gtk::DragResult::UserCancelled {
                ACTIVE_DRAG.with(|cell| {
                    if let Some(active) = cell.borrow_mut().as_mut() {
                        active.cancelled_by_user = true;
                    }
                });
            }
            glib::Propagation::Stop
        });

        {
            let app_h = app.clone();
            let w = win_label;
            topbar_widget.connect_drag_end(move |_widget, _ctx| {
                emit_drop_target(&app_h, &w, false, None);
                emit_tear_preview(&app_h, &w, None);
                let finished = ACTIVE_DRAG.with(|cell| cell.borrow_mut().take());
                let _ = app_h.emit_to(topbar_label_for_window(&w), TAB_DRAG_ENDED_EVENT, ());

                let Some(drag) = finished else {
                    return;
                };
                if drag.accepted_by_peer || drag.dropped_on_self || drag.cancelled_by_user {
                    return;
                }

                let side = resolve_detach_side(&app_h, &drag.source_window, drag.last_client_x);
                crate::complete_tab_tear_out(&app_h, &drag.source_window, drag.tab_id, side);
            });
        }
    }

    pub fn attach_content_dnd(app: &AppHandle, win: &str, content_wv: &webkit2gtk::WebView) {
        let win_label = win.to_string();
        if let Some(list) = content_wv.drag_dest_get_target_list() {
            list.add(
                &nimble_tab_atom(),
                gtk::TargetFlags::empty().bits(),
                TAB_DRAG_INFO,
            );
        }

        {
            let app_h = app.clone();
            let w = win_label.clone();
            content_wv.connect_drag_motion(move |_widget, ctx, x, _y, time| {
                if !context_has_nimble_tab(ctx) {
                    set_content_dnd_active(&w, true);
                    return false;
                }
                let is_source_window = ACTIVE_DRAG.with(|cell| {
                    if let Some(active) = cell.borrow_mut().as_mut()
                        && active.source_window == w
                    {
                        active.last_client_x = app_h
                            .state::<ShellState>()
                            .snapshot_for(&w)
                            .map_or(f64::from(x), |snap| {
                                f64::from(x) / snap.preferences.ui_scale()
                            });
                        true
                    } else {
                        false
                    }
                });
                if is_source_window {
                    emit_drop_target(&app_h, &w, false, None);
                    let has_peer = crate::has_other_browser_window(&app_h, &w);
                    if let Some(snap) = app_h.state::<ShellState>().snapshot_for(&w)
                        && (snap.tabs.len() > 1 || has_peer)
                    {
                        let side = if f64::from(x) / snap.preferences.ui_scale()
                            < snap.viewport.width * 0.5
                        {
                            DetachSide::Left
                        } else {
                            DetachSide::Right
                        };
                        emit_tear_preview(&app_h, &w, Some((side, has_peer)));
                    }
                    ctx.drag_status(gdk::DragAction::empty(), time);
                    return true;
                }
                ctx.drag_status(gdk::DragAction::MOVE, time);
                let insert_index = drop_index(&app_h, &w, x, 0, false);
                emit_drop_target(&app_h, &w, true, Some(insert_index));
                true
            });
        }

        {
            let app_h = app.clone();
            let w = win_label.clone();
            content_wv.connect_drag_leave(move |_widget, _ctx, _time| {
                emit_drop_target(&app_h, &w, false, None);
                set_content_dnd_active(&w, false);
            });
        }

        {
            let app_h = app.clone();
            let w = win_label.clone();
            content_wv.connect_drag_drop(move |widget, ctx, x, y, time| {
                if !context_has_nimble_tab(ctx) {
                    set_content_dnd_active(&w, false);
                    if context_has_uri_list(ctx) {
                        let view_ptr = widget.as_ptr() as usize;
                        let hovered_paths = HOVERED_CONTENT_FILE_DROPS.with(|cell| {
                            let mut map = cell.borrow_mut();
                            map.retain(|_, (ts, _)| {
                                ts.elapsed() < std::time::Duration::from_secs(30)
                            });
                            map.remove(&view_ptr).map(|(_, p)| p)
                        });
                        if let Some(paths) = hovered_paths {
                            crate::record_pending_local_file_drop(view_ptr, paths.clone());
                            dispatch_linux_file_drop_bridge(&app_h, &w, widget, x, y, paths);
                        } else {
                            PENDING_CONTENT_FILE_DROPS.with(|cell| {
                                cell.borrow_mut()
                                    .insert(view_ptr, (std::time::Instant::now(), x, y));
                            });
                        }
                    }
                    let app_r = app_h.clone();
                    let win_r = w.clone();
                    glib::timeout_add_local_once(
                        std::time::Duration::from_millis(140),
                        move || {
                            restore_topbar_dnd_passthrough(&app_r, &win_r);
                        },
                    );
                    return false;
                }
                let is_source_window = ACTIVE_DRAG.with(|cell| {
                    cell.borrow()
                        .as_ref()
                        .is_some_and(|active| active.source_window == w)
                });
                if is_source_window {
                    return false;
                }
                widget.drag_get_data(ctx, &nimble_tab_atom(), time);
                true
            });
        }

        {
            let app_h = app.clone();
            let w = win_label;
            content_wv.connect_drag_data_received(
                move |widget, ctx, x, y, selection, _info, time| {
                    if selection.target() == nimble_tab_atom() {
                        handle_received_tab_drop(&app_h, &w, ctx, (x, y), false, selection, time);
                        widget.stop_signal_emission_by_name("drag-data-received");
                        return;
                    }
                    if selection.target() == uri_list_atom() {
                        let paths = extract_selection_file_paths(selection);
                        if paths.is_empty() {
                            return;
                        }
                        let view_ptr = widget.as_ptr() as usize;
                        let pending_drop = PENDING_CONTENT_FILE_DROPS.with(|cell| {
                            let mut map = cell.borrow_mut();
                            map.retain(|_, (ts, _, _)| {
                                ts.elapsed() < std::time::Duration::from_secs(3)
                            });
                            map.remove(&view_ptr)
                        });
                        if let Some((_, dx, dy)) = pending_drop {
                            crate::record_pending_local_file_drop(view_ptr, paths.clone());
                            dispatch_linux_file_drop_bridge(&app_h, &w, widget, dx, dy, paths);
                        } else {
                            // On Wayland/GTK3, WebKitGTK queries `text/uri-list` during hover
                            // `drag-motion` before `drag-drop`. Cache the paths so `drag-drop`
                            // has them immediately when the user releases the mouse.
                            HOVERED_CONTENT_FILE_DROPS.with(|cell| {
                                let mut map = cell.borrow_mut();
                                map.retain(|_, (ts, _)| {
                                    ts.elapsed() < std::time::Duration::from_secs(30)
                                });
                                map.insert(view_ptr, (std::time::Instant::now(), paths));
                            });
                        }
                    }
                },
            );
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn roundtrips_and_sanitizes_cross_window_tab_drag_payloads() {
        let payload = TabDragPayload {
            pinned: false,
            muted: false,
            source_pid: 4242,
            source_window: "secondary".to_string(),
            tab_id: 7,
            title: "  Canva Design  ".to_string(),
            url: "https://www.canva.com/design/123".to_string(),
            page_kind: "web".to_string(),
            pdf_path: None,
            favicon_data_url: Some("data:image/png;base64,AAAA".to_string()),
        };

        let bytes = payload.to_json_bytes().expect("serialize payload");
        let parsed = TabDragPayload::from_json_bytes(&bytes).expect("parse payload");
        assert_eq!(parsed.source_pid, 4242);
        assert_eq!(parsed.source_window, "secondary");
        assert_eq!(parsed.tab_id, 7);
        assert_eq!(parsed.title, "Canva Design");
        assert_eq!(parsed.url, "https://www.canva.com/design/123");
        assert_eq!(
            parsed.favicon_data_url.as_deref(),
            Some("data:image/png;base64,AAAA")
        );

        let unsafe_payload = TabDragPayload {
            url: "file:///etc/passwd".to_string(),
            ..payload.clone()
        };
        assert!(
            TabDragPayload::from_json_bytes(&unsafe_payload.to_json_bytes().unwrap()).is_none()
        );

        let svg_fav = TabDragPayload {
            favicon_data_url: Some("data:image/svg+xml;base64,AAAA".to_string()),
            ..payload
        };
        let sanitized = TabDragPayload::from_json_bytes(&svg_fav.to_json_bytes().unwrap()).unwrap();
        assert!(sanitized.favicon_data_url.is_none());
    }

    #[test]
    fn computes_target_drop_index_clamped_to_tab_count() {
        assert_eq!(compute_drop_tab_index(0.0, 0), 0);
        assert_eq!(compute_drop_tab_index(30.0, 3), 0);
        assert_eq!(compute_drop_tab_index(140.0, 3), 0);
        assert_eq!(compute_drop_tab_index(182.0, 3), 1);
        assert_eq!(compute_drop_tab_index(382.0, 3), 2);
        assert_eq!(compute_drop_tab_index(900.0, 3), 3);
    }

    #[test]
    fn parses_uri_list_deduplicating_comments_and_non_file_schemes() {
        let raw = if cfg!(windows) {
            "# comment\r\nfile:///C:/Users/user/Downloads/SAD%20(2).pdf\r\nhttps://example.com/a.html\r\nfile:///C:/Users/user/Downloads/SAD%20(2).pdf\r\nfile:///C:/Users/user/Downloads/quiz.html\r\n"
        } else {
            "# comment\r\nfile:///home/user/Downloads/SAD%20(2).pdf\r\nhttps://example.com/a.html\r\nfile:///home/user/Downloads/SAD%20(2).pdf\r\nfile:///home/user/Downloads/quiz.html\r\n"
        };
        let paths = parse_uri_list_paths(raw);
        assert_eq!(paths.len(), 2);
        if cfg!(windows) {
            assert_eq!(
                paths[0],
                PathBuf::from(r"C:\Users\user\Downloads\SAD (2).pdf")
            );
            assert_eq!(
                paths[1],
                PathBuf::from(r"C:\Users\user\Downloads\quiz.html")
            );
        } else {
            assert_eq!(paths[0], PathBuf::from("/home/user/Downloads/SAD (2).pdf"));
            assert_eq!(paths[1], PathBuf::from("/home/user/Downloads/quiz.html"));
        }
    }

    #[test]
    fn classifies_appropriate_and_unsupported_dropped_local_files() {
        let dir = std::env::temp_dir().join(format!("nimble-drop-test-{}", std::process::id()));
        let _ = fs::create_dir_all(&dir);

        let pdf = dir.join("reviewer.pdf");
        let html = dir.join("quiz.html");
        let png = dir.join("diagram.png");
        let code = dir.join("notes.md");
        let archive = dir.join("bundle.zip");
        let subdir = dir.join("folder");
        fs::write(&pdf, b"%PDF-1.4").unwrap();
        fs::write(&html, b"<h1>hi</h1>").unwrap();
        fs::write(&png, b"png").unwrap();
        fs::write(&code, b"# notes").unwrap();
        fs::write(&archive, b"PK").unwrap();
        let _ = fs::create_dir_all(&subdir);

        assert!(matches!(
            classify_dropped_local_path(&pdf),
            DroppedFileAction::Pdf(_)
        ));
        assert!(matches!(
            classify_dropped_local_path(&html),
            DroppedFileAction::BrowserViewable(_, ref url) if url.scheme() == "file"
        ));
        assert!(matches!(
            classify_dropped_local_path(&png),
            DroppedFileAction::BrowserViewable(_, _)
        ));
        assert!(matches!(
            classify_dropped_local_path(&code),
            DroppedFileAction::BrowserViewable(_, _)
        ));
        assert_eq!(
            classify_dropped_local_path(&archive),
            DroppedFileAction::Unsupported
        );
        assert_eq!(
            classify_dropped_local_path(&subdir),
            DroppedFileAction::Unsupported
        );
        assert_eq!(
            unsupported_drop_message(&[archive]),
            "Can't open .zip files in Nimble"
        );
        assert_eq!(
            unsupported_drop_message(&[subdir]),
            "Folders cannot be opened in Nimble"
        );

        let _ = fs::remove_dir_all(&dir);
    }
}
