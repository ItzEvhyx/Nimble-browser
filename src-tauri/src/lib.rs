#[cfg(target_os = "linux")]
mod backdrop;
mod downloads;
mod fixture;
mod layout;
mod navigation;
mod security;

#[cfg(target_os = "linux")]
use std::cell::RefCell;
use std::collections::{HashMap, HashSet};
use std::env;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
#[cfg(target_os = "linux")]
use std::rc::Rc;
use std::sync::Mutex;
#[cfg(target_os = "linux")]
use std::time::{Duration, Instant};

use serde::{Deserialize, Serialize};
use tauri::webview::WebviewBuilder;
use tauri::window::WindowBuilder;
use tauri::{
    AppHandle, Emitter, LogicalPosition, LogicalSize, Manager, PhysicalPosition, PhysicalSize,
    Rect, State, Webview, WebviewUrl, WindowEvent,
};
use url::Url;

use crate::downloads::{DownloadRecord, DownloadStore, now_epoch_ms};
use crate::fixture::LoopbackFixtureServer;
use crate::layout::{
    ActiveOverlay, INITIAL_WINDOW_HEIGHT, INITIAL_WINDOW_WIDTH, LogicalRect, MIN_WINDOW_HEIGHT,
    MIN_WINDOW_WIDTH, ViewportMetrics, compute_content_rect, compute_popup_input_rect,
    compute_popup_rect, compute_sidebar_input_rect, compute_sidebar_rect, compute_topbar_rect,
    physical_to_logical, toggle_overlay as compute_toggled_overlay,
};
use crate::navigation::{
    ConnectionSecurity, SearchProvider, classify_url_security, parse_address_bar_input,
};
#[cfg(target_os = "linux")]
use crate::navigation::{render_load_error_html, render_tls_error_html};
use crate::security::{
    MAIN_WINDOW_LABEL, TOPBAR_WEBVIEW_LABEL, TRUSTED_SHELL_WEBVIEWS, ensure_trusted_shell,
    is_allowed_content_navigation, is_allowed_popup_url, is_allowed_shell_navigation,
    should_open_as_popup_window,
};

const SHELL_STATE_EVENT: &str = "shell:state";
const SHELL_FOCUS_EVENT: &str = "shell:focus";

#[cfg(target_os = "linux")]
const SUPER_DOUBLE_TAP: Duration = Duration::from_millis(400);
#[cfg(target_os = "linux")]
const SLASH_DOUBLE_TAP: Duration = Duration::from_millis(350);

#[cfg(target_os = "linux")]
struct ContentLayer {
    root_fixed: gtk::Fixed,
    content_host: gtk::EventBox,
    content_fixed: gtk::Fixed,
    topbar: webkit2gtk::WebView,
    content_views: HashMap<u64, webkit2gtk::WebView>,
    content_bounds: HashMap<u64, LogicalRect>,
}

#[cfg(target_os = "linux")]
thread_local! {
    static ACTIVE_DOWNLOADS: RefCell<HashMap<u64, webkit2gtk::Download>> =
        RefCell::new(HashMap::new());
    static CONTENT_LAYER: RefCell<Option<ContentLayer>> = const { RefCell::new(None) };
    static CONFIGURED_CONTEXTS: RefCell<HashSet<usize>> = RefCell::new(HashSet::new());
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct NavigationSnapshot {
    pub url: String,
    pub title: String,
    pub is_loading: bool,
    pub load_progress: f64,
    pub can_go_back: bool,
    pub can_go_forward: bool,
    pub security: ConnectionSecurity,
    pub error_summary: Option<String>,
    pub search_provider: SearchProvider,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "kebab-case")]
pub enum ShellPage {
    NewTab,
    Web,
    Downloads,
    PdfViewer {
        path: String,
        filename: String,
        #[serde(rename = "pageCount")]
        page_count: u32,
    },
}

impl ShellPage {
    fn is_internal(&self) -> bool {
        !matches!(self, Self::Web)
    }

    fn kind_str(&self) -> &'static str {
        match self {
            Self::NewTab => "new-tab",
            Self::Web => "web",
            Self::Downloads => "downloads",
            Self::PdfViewer { .. } => "pdf-viewer",
        }
    }
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ShellSnapshot {
    pub revision: u64,
    pub tools_visible: bool,
    pub tools_surface_visible: bool,
    pub active_tab: u64,
    pub tabs: Vec<TabSummary>,
    pub is_new_tab: bool,
    pub active_page: ShellPage,
    pub active_overlay: Option<ActiveOverlay>,
    pub sidebar_open: bool,
    pub sidebar_surface_visible: bool,
    pub active_popup: Option<ActiveOverlay>,
    pub popup_surface_visible: bool,
    pub viewport: ViewportMetrics,
    pub topbar_rect: LogicalRect,
    pub content_rect: LogicalRect,
    pub sidebar_rect: LogicalRect,
    pub popup_rect: LogicalRect,
    pub navigation: NavigationSnapshot,
    pub downloads: Vec<DownloadRecord>,
    pub has_active_download: bool,
    pub aggregate_download_progress: f64,
    pub wallpaper_count: usize,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
struct FocusDirective {
    target: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct TabSummary {
    id: u64,
    title: String,
    page_kind: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "kebab-case")]
enum DetachSide {
    Left,
    Right,
}

impl DetachSide {
    fn as_arg(self) -> &'static str {
        match self {
            Self::Left => "left",
            Self::Right => "right",
        }
    }
}

#[derive(Debug, Deserialize)]
#[serde(tag = "kind", rename_all = "kebab-case")]
enum TabAction {
    New,
    Select {
        id: u64,
    },
    Close {
        id: u64,
    },
    Reorder {
        id: u64,
        #[serde(rename = "toIndex")]
        to_index: usize,
    },
    Detach {
        id: u64,
        side: DetachSide,
    },
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "kebab-case")]
enum WindowAction {
    Minimize,
    Maximize,
    Close,
    Drag,
}

struct ShellInner {
    snapshot: ShellSnapshot,
    tools_requested: bool,
    next_tab_id: u64,
    navigated_tabs: HashSet<u64>,
    tab_pages: HashMap<u64, ShellPage>,
    background_navigation: HashMap<u64, NavigationSnapshot>,
    chrome_rects: Vec<LogicalRect>,
    downloads: DownloadStore,
}

struct ShellState {
    fixture_server: LoopbackFixtureServer,
    home_url: String,
    profile_dir: PathBuf,
    downloads_path: PathBuf,
    inner: Mutex<ShellInner>,
}

impl ShellState {
    fn snapshot(&self) -> ShellSnapshot {
        self.inner
            .lock()
            .expect("shell state lock poisoned")
            .snapshot
            .clone()
    }
}

fn is_home_url(home_url: &str, current_url: &str) -> bool {
    current_url.is_empty() || current_url.trim_end_matches('/') == home_url.trim_end_matches('/')
}

#[cfg(target_os = "linux")]
fn default_downloads_dir() -> Option<PathBuf> {
    let home = env::var_os("HOME").map(PathBuf::from)?;
    let downloads = home.join("Downloads");
    if downloads.is_dir() {
        Some(downloads)
    } else if home.is_dir() {
        Some(home)
    } else {
        None
    }
}

fn emit_shell_state(app: &AppHandle, snapshot: &ShellSnapshot) {
    for label in TRUSTED_SHELL_WEBVIEWS {
        let _ = app.emit_to(label, SHELL_STATE_EVENT, snapshot);
    }
}

fn update_window_title(app: &AppHandle, page_title: &str) {
    if let Some(window) = app.get_window(MAIN_WINDOW_LABEL) {
        let trimmed = page_title.trim();
        let next_title = if trimmed.is_empty() || trimmed == "New tab" {
            "Nimble".to_string()
        } else {
            format!("{trimmed} — Nimble")
        };
        let _ = window.set_title(&next_title);
    }
}

fn apply_webview_bounds(app: &AppHandle, label: &str, rect: LogicalRect) -> Result<(), String> {
    if let Some(webview) = app.get_webview(label) {
        webview
            .set_bounds(Rect {
                position: LogicalPosition::new(rect.x, rect.y).into(),
                size: LogicalSize::new(rect.width, rect.height).into(),
            })
            .map_err(|err| format!("failed to update `{label}` bounds: {err}"))?;
    }
    Ok(())
}

fn content_label(id: u64) -> String {
    format!("content-{id}")
}

fn tab_page_for(inner: &ShellInner, id: u64) -> ShellPage {
    if let Some(page) = inner.tab_pages.get(&id) {
        return page.clone();
    }
    if inner.navigated_tabs.contains(&id) {
        ShellPage::Web
    } else {
        ShellPage::NewTab
    }
}

fn active_content(app: &AppHandle) -> Option<Webview> {
    let state = app.state::<ShellState>();
    let (id, is_internal) = {
        let inner = state.inner.lock().expect("shell state lock poisoned");
        (
            inner.snapshot.active_tab,
            inner.snapshot.active_page.is_internal(),
        )
    };
    if is_internal {
        return None;
    }
    app.get_webview(&content_label(id))
}

fn chrome_surface_bounds(snapshot: &ShellSnapshot) -> LogicalRect {
    let needs_full_viewport = snapshot.active_page.is_internal()
        || snapshot.tools_surface_visible
        || snapshot.sidebar_surface_visible
        || snapshot.popup_surface_visible;
    if cfg!(target_os = "linux") && needs_full_viewport {
        LogicalRect {
            x: 0.0,
            y: 0.0,
            width: snapshot.viewport.width.round().max(1.0),
            height: snapshot.viewport.height.round().max(1.0),
        }
    } else {
        LogicalRect {
            x: 0.0,
            y: 0.0,
            width: snapshot.viewport.width.round().max(1.0),
            height: snapshot.content_rect.y.round().max(1.0),
        }
    }
}

#[cfg(target_os = "linux")]
fn enforce_chrome_z_order() {
    CONTENT_LAYER.with(|cell| {
        if let Ok(borrow) = cell.try_borrow()
            && let Some(layer) = borrow.as_ref()
        {
            use gtk::prelude::WidgetExt;
            if let Some(host_win) = layer.content_host.window() {
                host_win.lower();
            }
            if layer.topbar.has_window()
                && let Some(top_win) = layer.topbar.window()
            {
                top_win.raise();
            }
        }
    });
}

#[cfg(target_os = "linux")]
fn sync_content_host(app: &AppHandle, show_content: bool, viewport: ViewportMetrics) {
    let vw = viewport.width.round().max(1.0) as i32;
    let vh = viewport.height.round().max(1.0) as i32;
    let _ = app.run_on_main_thread(move || {
        let handles = CONTENT_LAYER.with(|cell| {
            cell.borrow()
                .as_ref()
                .map(|layer| (layer.content_host.clone(), layer.content_fixed.clone()))
        });
        if let Some((content_host, content_fixed)) = handles {
            use gtk::prelude::WidgetExt;
            content_host.set_size_request(vw, vh);
            content_fixed.set_size_request(vw, vh);
            if show_content {
                content_host.show();
            } else {
                content_host.hide();
            }
        }
        enforce_chrome_z_order();
    });
}

#[cfg(not(target_os = "linux"))]
fn sync_content_host(_app: &AppHandle, _show_content: bool, _viewport: ViewportMetrics) {}

#[cfg(target_os = "linux")]
fn init_linux_shell_layers(app: &AppHandle, topbar: &Webview, viewport: ViewportMetrics) {
    let app_for_realize = app.clone();
    let vw = viewport.width.round().max(1.0) as i32;
    let vh = viewport.height.round().max(1.0) as i32;

    let _ = topbar.with_webview(move |platform| {
        use gtk::prelude::{
            Cast, ContainerExt, CssProviderExt, EventBoxExt, FixedExt, StyleContextExt, WidgetExt,
        };
        use webkit2gtk::{CacheModel, SettingsExt, WebContextExt, WebViewExt};

        let topbar_wv = platform.inner();

        // Keep the trusted shell renderer lean: no page cache, WebGL, media, or DNS prefetching.
        if let Some(ctx) = topbar_wv.context() {
            ctx.set_cache_model(CacheModel::DocumentViewer);
        }
        if let Some(settings) = WebViewExt::settings(&topbar_wv) {
            settings.set_enable_page_cache(false);
            settings.set_enable_webgl(false);
            settings.set_enable_webaudio(false);
            settings.set_enable_media(false);
            settings.set_enable_dns_prefetching(false);
            settings.set_enable_developer_extras(false);
        }

        let Some(root_fixed) = topbar_wv
            .parent()
            .and_then(|p| p.downcast::<gtk::Fixed>().ok())
        else {
            return;
        };

        // Dedicated lower container with its own GdkWindow so content webviews can NEVER stack
        // above the trusted chrome overlay on either X11 or Wayland.
        let content_host = gtk::EventBox::new();
        content_host.set_visible_window(true);
        content_host.set_above_child(false);
        content_host.set_size_request(vw, vh);

        let provider = gtk::CssProvider::new();
        let _ = provider.load_from_data(b"eventbox { background-color: #1f1f23; }");
        content_host
            .style_context()
            .add_provider(&provider, gtk::STYLE_PROVIDER_PRIORITY_APPLICATION);

        let content_fixed = gtk::Fixed::new();
        content_fixed.set_size_request(vw, vh);
        content_host.add(&content_fixed);
        root_fixed.put(&content_host, 0, 0);

        // Move topbar to the tail of root_fixed so GTK draws it strictly ABOVE content_host.
        root_fixed.remove(&topbar_wv);
        topbar_wv.set_size_request(vw, vh);
        root_fixed.put(&topbar_wv, 0, 0);

        content_fixed.show();
        content_host.hide();

        content_host.connect_realize(|_| enforce_chrome_z_order());
        content_host.connect_map(|_| enforce_chrome_z_order());

        {
            let app_h = app_for_realize.clone();
            topbar_wv.connect_realize(move |_| {
                enforce_chrome_z_order();
                sync_chrome_input_from_state(&app_h);
            });
        }
        {
            let app_h = app_for_realize;
            topbar_wv.connect_map(move |_| {
                enforce_chrome_z_order();
                sync_chrome_input_from_state(&app_h);
            });
        }

        CONTENT_LAYER.with(|cell| {
            *cell.borrow_mut() = Some(ContentLayer {
                root_fixed,
                content_host,
                content_fixed,
                topbar: topbar_wv,
                content_views: HashMap::new(),
                content_bounds: HashMap::new(),
            });
        });
    });
}

#[cfg(target_os = "linux")]
fn reparent_content_into_layer(id: u64, content: &Webview, bounds: LogicalRect, show_now: bool) {
    let x = bounds.x.round() as i32;
    let y = bounds.y.round() as i32;
    let w = bounds.width.round().max(1.0) as i32;
    let h = bounds.height.round().max(1.0) as i32;

    let _ = content.with_webview(move |platform| {
        use gtk::prelude::{ContainerExt, FixedExt, WidgetExt};

        let wv = platform.inner();
        let handles = CONTENT_LAYER.with(|cell| {
            let mut borrow = cell.borrow_mut();
            let layer = borrow.as_mut()?;
            layer.content_views.insert(id, wv.clone());
            layer.content_bounds.insert(id, bounds);
            Some((
                layer.root_fixed.clone(),
                layer.content_host.clone(),
                layer.content_fixed.clone(),
            ))
        });
        if let Some((root_fixed, content_host, content_fixed)) = handles {
            wv.hide();
            if wv.parent().is_some() {
                root_fixed.remove(&wv);
            }
            wv.set_size_request(w, h);
            content_fixed.put(&wv, x, y);
            if show_now {
                content_host.show();
                wv.show();
            } else {
                wv.hide();
            }
        }
        wv.connect_map(|_| enforce_chrome_z_order());
        enforce_chrome_z_order();
    });
}

#[cfg(target_os = "linux")]
fn switch_linux_content_tab(
    app: &AppHandle,
    previous: u64,
    next: u64,
    next_is_navigated: bool,
    bounds: LogicalRect,
    chrome_surface: LogicalRect,
    viewport: ViewportMetrics,
) {
    let vw = viewport.width.round().max(1.0) as i32;
    let vh = viewport.height.round().max(1.0) as i32;
    let cw = chrome_surface.width.round().max(1.0) as i32;
    let ch = chrome_surface.height.round().max(1.0) as i32;
    let bx = bounds.x.round() as i32;
    let by = bounds.y.round() as i32;
    let bw = bounds.width.round().max(1.0) as i32;
    let bh = bounds.height.round().max(1.0) as i32;

    let _ = app.run_on_main_thread(move || {
        let state = CONTENT_LAYER.with(|cell| {
            let mut borrow = cell.borrow_mut();
            let layer = borrow.as_mut()?;
            let next_wv = next_is_navigated
                .then(|| layer.content_views.get(&next).cloned())
                .flatten();
            let needs_resize =
                next_is_navigated && layer.content_bounds.get(&next) != Some(&bounds);
            if needs_resize {
                layer.content_bounds.insert(next, bounds);
            }
            let prev_wv = if previous != next {
                layer.content_views.get(&previous).cloned()
            } else {
                None
            };
            Some((
                layer.root_fixed.clone(),
                layer.content_host.clone(),
                layer.content_fixed.clone(),
                layer.topbar.clone(),
                next_wv,
                prev_wv,
                needs_resize,
            ))
        });

        if let Some((
            root_fixed,
            content_host,
            content_fixed,
            topbar,
            next_wv,
            prev_wv,
            needs_resize,
        )) = state
        {
            use gtk::prelude::{FixedExt, WidgetExt};

            topbar.set_size_request(cw, ch);
            root_fixed.move_(&topbar, 0, 0);

            if next_is_navigated {
                content_host.set_size_request(vw, vh);
                content_fixed.set_size_request(vw, vh);
                if !content_host.is_visible() {
                    content_host.show();
                }
                if let Some(next_wv) = next_wv {
                    if needs_resize {
                        next_wv.set_size_request(bw, bh);
                        content_fixed.move_(&next_wv, bx, by);
                    }
                    if !next_wv.is_visible() {
                        next_wv.show();
                    }
                    next_wv.grab_focus();
                }
                if let Some(prev_wv) = prev_wv {
                    prev_wv.hide();
                }
            } else {
                if let Some(prev_wv) = prev_wv {
                    prev_wv.hide();
                }
                if content_host.is_visible() {
                    content_host.hide();
                }
                topbar.grab_focus();
            }
        }
        enforce_chrome_z_order();
    });
}

#[cfg(target_os = "linux")]
fn remove_linux_content_tab(app: &AppHandle, id: u64, destroy_widget: bool) {
    let _ = app.run_on_main_thread(move || {
        let removed = CONTENT_LAYER.with(|cell| {
            let mut borrow = cell.borrow_mut();
            let layer = borrow.as_mut()?;
            layer.content_bounds.remove(&id);
            layer.content_views.remove(&id)
        });
        if destroy_widget && let Some(wv) = removed {
            use gtk::prelude::WidgetExtManual;
            unsafe {
                wv.destroy();
            }
        }
    });
}

#[cfg(target_os = "linux")]
fn with_linux_content_tab(
    app: &AppHandle,
    id: u64,
    f: impl FnOnce(webkit2gtk::WebView) + Send + 'static,
) {
    let _ = app.run_on_main_thread(move || {
        let wv = CONTENT_LAYER.with(|cell| {
            cell.borrow()
                .as_ref()
                .and_then(|layer| layer.content_views.get(&id).cloned())
        });
        if let Some(wv) = wv {
            f(wv);
        }
    });
}

#[cfg(target_os = "linux")]
fn apply_linux_content_bounds(app: &AppHandle, id: u64, bounds: LogicalRect) {
    let x = bounds.x.round() as i32;
    let y = bounds.y.round() as i32;
    let w = bounds.width.round().max(1.0) as i32;
    let h = bounds.height.round().max(1.0) as i32;
    let _ = app.run_on_main_thread(move || {
        let handles = CONTENT_LAYER.with(|cell| {
            let mut borrow = cell.borrow_mut();
            let layer = borrow.as_mut()?;
            layer.content_bounds.insert(id, bounds);
            Some((
                layer.content_fixed.clone(),
                layer.content_views.get(&id).cloned()?,
            ))
        });
        if let Some((content_fixed, wv)) = handles {
            use gtk::prelude::{FixedExt, WidgetExt};
            wv.set_size_request(w, h);
            content_fixed.move_(&wv, x, y);
        }
    });
}

fn apply_all_bounds(app: &AppHandle, snapshot: &ShellSnapshot) {
    let is_web = !snapshot.active_page.is_internal();
    sync_content_host(app, is_web, snapshot.viewport);
    if is_web {
        let _ = apply_webview_bounds(
            app,
            &content_label(snapshot.active_tab),
            snapshot.content_rect,
        );
        #[cfg(target_os = "linux")]
        apply_linux_content_bounds(app, snapshot.active_tab, snapshot.content_rect);
    }
    let chrome_surface = chrome_surface_bounds(snapshot);
    let _ = apply_webview_bounds(app, TOPBAR_WEBVIEW_LABEL, chrome_surface);
    sync_chrome_input_from_state(app);
}

#[derive(Default)]
struct SurfaceSyncPlan {
    chrome_bounds_changed: bool,
    content_bounds_changed: bool,
    input_region_changed: bool,
    backdrop_relevant_changed: bool,
}

fn recompute_layout_and_visibility(inner: &mut ShellInner, home_url: &str) -> SurfaceSyncPlan {
    let active_overlay = inner.snapshot.active_overlay;
    let sidebar_open = active_overlay == Some(ActiveOverlay::Sidebar);
    let active_popup = active_overlay.filter(|o| o.is_toolbar_popup());
    let tools_visible = inner.tools_requested || active_overlay.is_some();
    let vw = inner.snapshot.viewport.width;
    let vh = inner.snapshot.viewport.height;
    let next_topbar = compute_topbar_rect(vw, vh, tools_visible);
    let next_content = compute_content_rect(vw, vh);
    let next_sidebar = compute_sidebar_rect(vw, vh);
    let next_popup = match active_popup {
        Some(popup_kind) => compute_popup_rect(vw, vh, popup_kind),
        None => inner.snapshot.popup_rect,
    };

    let prev_chrome_surface = chrome_surface_bounds(&inner.snapshot);
    let next_active_page = tab_page_for(inner, inner.snapshot.active_tab);
    let next_is_new_tab = matches!(next_active_page, ShellPage::NewTab);
    let prev_is_internal = inner.snapshot.active_page.is_internal();
    let next_is_internal = next_active_page.is_internal();

    let content_bounds_changed = inner.snapshot.content_rect != next_content;

    let prev_tools = inner.snapshot.tools_visible;
    let prev_sidebar_surface = inner.snapshot.sidebar_surface_visible;
    let prev_popup_surface = inner.snapshot.popup_surface_visible;

    inner.snapshot.revision += 1;
    inner.snapshot.tools_visible = tools_visible;
    if tools_visible {
        inner.snapshot.tools_surface_visible = true;
    }
    inner.snapshot.is_new_tab = next_is_new_tab;
    inner.snapshot.active_page = next_active_page;

    for tab in &mut inner.snapshot.tabs {
        let page = if let Some(explicit) = inner.tab_pages.get(&tab.id) {
            explicit.clone()
        } else if inner.navigated_tabs.contains(&tab.id) {
            ShellPage::Web
        } else {
            ShellPage::NewTab
        };
        tab.page_kind = page.kind_str().to_string();
        match page {
            ShellPage::NewTab => {
                tab.title = "New tab".to_string();
            }
            ShellPage::Downloads => {
                tab.title = "Downloads".to_string();
            }
            ShellPage::PdfViewer { filename, .. } => {
                tab.title = filename;
            }
            ShellPage::Web => {
                let navigation = if tab.id == inner.snapshot.active_tab {
                    Some(&inner.snapshot.navigation)
                } else {
                    inner.background_navigation.get(&tab.id)
                };
                if let Some(navigation) = navigation {
                    tab.title = if is_home_url(home_url, &navigation.url) {
                        "New tab".to_string()
                    } else if navigation.title.is_empty() {
                        navigation.url.clone()
                    } else {
                        navigation.title.clone()
                    };
                }
            }
        }
    }

    inner.snapshot.sidebar_open = sidebar_open;
    inner.snapshot.active_popup = active_popup;
    inner.snapshot.topbar_rect = next_topbar;
    inner.snapshot.content_rect = next_content;
    inner.snapshot.sidebar_rect = next_sidebar;
    inner.snapshot.popup_rect = next_popup;
    inner.snapshot.downloads = inner.downloads.items();
    inner.snapshot.has_active_download = inner.downloads.has_active();
    inner.snapshot.aggregate_download_progress = inner.downloads.aggregate_progress();

    if sidebar_open {
        inner.snapshot.sidebar_surface_visible = true;
    }
    if active_popup.is_some() {
        inner.snapshot.popup_surface_visible = true;
    }

    let next_chrome_surface = chrome_surface_bounds(&inner.snapshot);
    let chrome_bounds_changed = prev_chrome_surface != next_chrome_surface;

    let input_region_changed = prev_tools != tools_visible
        || prev_is_internal != next_is_internal
        || prev_sidebar_surface != inner.snapshot.sidebar_surface_visible
        || prev_popup_surface != inner.snapshot.popup_surface_visible
        || chrome_bounds_changed;

    let backdrop_relevant_changed = prev_tools != tools_visible
        || prev_is_internal != next_is_internal
        || prev_sidebar_surface != inner.snapshot.sidebar_surface_visible
        || prev_popup_surface != inner.snapshot.popup_surface_visible
        || content_bounds_changed;

    SurfaceSyncPlan {
        chrome_bounds_changed,
        content_bounds_changed,
        input_region_changed,
        backdrop_relevant_changed,
    }
}

fn execute_surface_plan(app: &AppHandle, snapshot: &ShellSnapshot, plan: SurfaceSyncPlan) {
    let is_web = !snapshot.active_page.is_internal();
    if plan.content_bounds_changed && is_web {
        let _ = apply_webview_bounds(
            app,
            &content_label(snapshot.active_tab),
            snapshot.content_rect,
        );
        #[cfg(target_os = "linux")]
        apply_linux_content_bounds(app, snapshot.active_tab, snapshot.content_rect);
    }
    if plan.chrome_bounds_changed {
        let chrome_surface = chrome_surface_bounds(snapshot);
        let _ = apply_webview_bounds(app, TOPBAR_WEBVIEW_LABEL, chrome_surface);
    }
    if plan.input_region_changed {
        sync_content_host(app, is_web, snapshot.viewport);
        sync_chrome_input_from_state(app);
    }
    #[cfg(target_os = "linux")]
    if plan.backdrop_relevant_changed {
        backdrop::notify_state_changed(app);
    }
}

fn sync_shell_after_mutation(
    app: &AppHandle,
    state: &ShellState,
    mutator: impl FnOnce(&mut ShellInner),
) -> ShellSnapshot {
    let (snapshot, plan) = {
        let mut inner = state.inner.lock().expect("shell state lock poisoned");
        mutator(&mut inner);
        let plan = recompute_layout_and_visibility(&mut inner, &state.home_url);
        (inner.snapshot.clone(), plan)
    };

    execute_surface_plan(app, &snapshot, plan);
    emit_shell_state(app, &snapshot);
    snapshot
}

fn apply_overlay_selection(
    app: &AppHandle,
    state: &ShellState,
    next_overlay: Option<ActiveOverlay>,
    focus_opened_overlay: bool,
) -> ShellSnapshot {
    let snapshot = sync_shell_after_mutation(app, state, |inner| {
        inner.snapshot.active_overlay = next_overlay;
    });

    if focus_opened_overlay {
        if let Some(topbar) = app.get_webview(TOPBAR_WEBVIEW_LABEL) {
            let _ = topbar.set_focus();
        }
        match next_overlay {
            Some(ActiveOverlay::Sidebar) => {
                let _ = app.emit_to(
                    TOPBAR_WEBVIEW_LABEL,
                    SHELL_FOCUS_EVENT,
                    FocusDirective {
                        target: "sidebar-drawer".to_string(),
                    },
                );
            }
            Some(popup_kind) if popup_kind.is_toolbar_popup() => {
                let _ = app.emit_to(
                    TOPBAR_WEBVIEW_LABEL,
                    SHELL_FOCUS_EVENT,
                    FocusDirective {
                        target: "popup-panel".to_string(),
                    },
                );
            }
            _ => {}
        }
    }

    snapshot
}

fn dismiss_tools_and_overlays(app: &AppHandle, state: &ShellState) -> ShellSnapshot {
    let snapshot = sync_shell_after_mutation(app, state, |inner| {
        inner.snapshot.active_overlay = None;
        inner.tools_requested = false;
    });
    if let Some(content) = active_content(app) {
        let _ = content.set_focus();
    }
    snapshot
}

fn dismiss_active_overlay_or_tools(app: &AppHandle, state: &ShellState) -> ShellSnapshot {
    if let Some(active) = state.snapshot().active_overlay {
        let snapshot = apply_overlay_selection(app, state, None, false);
        if snapshot.tools_visible {
            if let Some(topbar) = app.get_webview(TOPBAR_WEBVIEW_LABEL) {
                let _ = topbar.set_focus();
            }
            let _ = app.emit_to(
                TOPBAR_WEBVIEW_LABEL,
                SHELL_FOCUS_EVENT,
                FocusDirective {
                    target: active.trigger_focus_target().to_string(),
                },
            );
        } else if let Some(content) = active_content(app) {
            let _ = content.set_focus();
        }
        return snapshot;
    }

    dismiss_tools_and_overlays(app, state)
}

#[cfg(target_os = "linux")]
fn describe_tls_flags(flags: gio::TlsCertificateFlags) -> Vec<String> {
    let mut reasons = Vec::new();
    if flags.contains(gio::TlsCertificateFlags::UNKNOWN_CA) {
        reasons.push("The certificate authority is not trusted by the system.".to_string());
    }
    if flags.contains(gio::TlsCertificateFlags::BAD_IDENTITY) {
        reasons.push("The certificate does not match the requested domain name.".to_string());
    }
    if flags.contains(gio::TlsCertificateFlags::NOT_ACTIVATED) {
        reasons.push("The certificate is not valid yet.".to_string());
    }
    if flags.contains(gio::TlsCertificateFlags::EXPIRED) {
        reasons.push("The certificate has expired.".to_string());
    }
    if flags.contains(gio::TlsCertificateFlags::REVOKED) {
        reasons.push("The certificate has been revoked.".to_string());
    }
    if flags.contains(gio::TlsCertificateFlags::INSECURE) {
        reasons.push("The certificate uses an insecure cryptographic algorithm.".to_string());
    }
    if flags.contains(gio::TlsCertificateFlags::GENERIC_ERROR) || reasons.is_empty() {
        reasons.push("TLS certificate validation failed.".to_string());
    }
    reasons
}

#[cfg(target_os = "linux")]
fn attach_webkit_downloads(app: &AppHandle, wv: &webkit2gtk::WebView) {
    use gtk::prelude::{FileChooserExt, NativeDialogExt};
    use webkit2gtk::{DownloadExt, URIRequestExt, URIResponseExt, WebContextExt, WebViewExt};

    let Some(context) = wv.context() else {
        return;
    };

    // wry installs a default download-started handler that auto-saves into ~/Downloads
    // and consumes WebKitDownload::decide-destination before custom handlers can run.
    // Disconnect wry's default handler on this content WebContext so Nimble owns the
    // native Save chooser, live progress, cancellation, and download history.
    unsafe {
        use glib::object::{ObjectExt, ObjectType};
        use glib::translate::IntoGlib;
        let signal_id = glib::gobject_ffi::g_signal_lookup(
            c"download-started".as_ptr(),
            context.type_().into_glib(),
        );
        if signal_id != 0 {
            glib::gobject_ffi::g_signal_handlers_disconnect_matched(
                context.as_ptr() as *mut _,
                glib::gobject_ffi::G_SIGNAL_MATCH_ID,
                signal_id,
                0,
                std::ptr::null_mut(),
                std::ptr::null_mut(),
                std::ptr::null_mut(),
            );
        }
    }

    let app_handle = app.clone();
    context.connect_download_started(move |_ctx, download| {
        let app_for_decide = app_handle.clone();
        download.connect_decide_destination(move |dl, suggested_filename| {
            let source_url = dl
                .request()
                .and_then(|req| req.uri())
                .map(|u| u.to_string())
                .unwrap_or_default();

            let total_bytes = dl
                .response()
                .map(|resp| resp.content_length())
                .filter(|&len| len > 0);

            let parent_win = app_for_decide
                .get_window(MAIN_WINDOW_LABEL)
                .and_then(|w| w.gtk_window().ok());

            let chooser = gtk::FileChooserNative::new(
                Some("Save File — Nimble"),
                parent_win.as_ref(),
                gtk::FileChooserAction::Save,
                Some("Save"),
                Some("Cancel"),
            );
            chooser.set_do_overwrite_confirmation(true);
            chooser.set_current_name(suggested_filename);
            if let Some(dir) = default_downloads_dir() {
                let _ = chooser.set_current_folder(dir);
            }

            let response = chooser.run();
            let chosen_path = if response == gtk::ResponseType::Accept {
                chooser.filename()
            } else {
                None
            };
            chooser.destroy();

            let state = app_for_decide.state::<ShellState>();
            let Some(path) = chosen_path else {
                dl.cancel();
                sync_shell_after_mutation(&app_for_decide, &state, |inner| {
                    inner.downloads.record_cancelled_before_save(
                        suggested_filename.to_string(),
                        source_url.clone(),
                    );
                    let _ = inner.downloads.save_to_path(&state.downloads_path);
                    inner.snapshot.active_overlay = Some(ActiveOverlay::Downloads);
                });
                return true;
            };

            let display_name = path
                .file_name()
                .and_then(|n| n.to_str())
                .unwrap_or(suggested_filename)
                .to_string();
            let destination_str = path.to_string_lossy().to_string();

            dl.set_allow_overwrite(true);
            dl.set_destination(&destination_str);

            let download_id = {
                let mut inner = state.inner.lock().expect("shell state lock poisoned");
                let id = inner.downloads.start_download(
                    display_name,
                    source_url,
                    Some(destination_str),
                    total_bytes,
                );
                let _ = inner.downloads.save_to_path(&state.downloads_path);
                inner.snapshot.active_overlay = Some(ActiveOverlay::Downloads);
                id
            };

            ACTIVE_DOWNLOADS.with(|map| {
                map.borrow_mut().insert(download_id, dl.clone());
            });

            sync_shell_after_mutation(&app_for_decide, &state, |_| {});

            let received_acc = Rc::new(RefCell::new(0u64));
            let last_emit = Rc::new(RefCell::new(Instant::now() - Duration::from_millis(200)));
            {
                let app_h = app_for_decide.clone();
                let acc = Rc::clone(&received_acc);
                let emit_clock = Rc::clone(&last_emit);
                dl.connect_received_data(move |d, data_len| {
                    let mut total_received = acc.borrow_mut();
                    *total_received = total_received.saturating_add(data_len);
                    let total_len = d
                        .response()
                        .map(|r| r.content_length())
                        .filter(|&len| len > 0);
                    let est = d.estimated_progress();
                    let finished_bytes = total_len.is_some_and(|t| *total_received >= t);
                    let should_emit = finished_bytes
                        || emit_clock.borrow().elapsed() >= Duration::from_millis(120);
                    if !should_emit {
                        return;
                    }
                    *emit_clock.borrow_mut() = Instant::now();
                    let state = app_h.state::<ShellState>();
                    sync_shell_after_mutation(&app_h, &state, |inner| {
                        inner.downloads.update_progress(
                            download_id,
                            *total_received,
                            total_len,
                            est,
                        );
                    });
                });
            }

            {
                let app_h = app_for_decide.clone();
                dl.connect_failed(move |_d, err| {
                    ACTIVE_DOWNLOADS.with(|map| {
                        map.borrow_mut().remove(&download_id);
                    });
                    let state = app_h.state::<ShellState>();
                    let is_cancelled = err.matches(webkit2gtk::DownloadError::CancelledByUser);
                    sync_shell_after_mutation(&app_h, &state, |inner| {
                        if is_cancelled {
                            inner.downloads.mark_cancelled(download_id);
                        } else {
                            inner
                                .downloads
                                .mark_failed(download_id, err.message().to_string());
                        }
                        let _ = inner.downloads.save_to_path(&state.downloads_path);
                    });
                });
            }

            {
                let app_h = app_for_decide.clone();
                dl.connect_finished(move |_d| {
                    ACTIVE_DOWNLOADS.with(|map| {
                        map.borrow_mut().remove(&download_id);
                    });
                    let state = app_h.state::<ShellState>();
                    sync_shell_after_mutation(&app_h, &state, |inner| {
                        inner.downloads.mark_completed(download_id);
                        let _ = inner.downloads.save_to_path(&state.downloads_path);
                    });
                });
            }

            true
        });
    });
}

#[cfg(target_os = "linux")]
fn configure_content_web_context(app: &AppHandle, wv: &webkit2gtk::WebView) {
    use glib::object::ObjectType;
    use webkit2gtk::{
        CacheModel, CookieAcceptPolicy, CookieManagerExt, CookiePersistentStorage, WebContextExt,
        WebViewExt, WebsiteDataManagerExt,
    };

    let Some(ctx) = wv.context() else {
        return;
    };
    let ctx_ptr = ctx.as_ptr() as usize;
    let first_time = CONFIGURED_CONTEXTS.with(|set| set.borrow_mut().insert(ctx_ptr));
    if !first_time {
        return;
    }

    // Use WebBrowser cache model so image-heavy infinite-scroll sites keep decoded tiles resident.
    ctx.set_cache_model(CacheModel::WebBrowser);

    // Enable shared persistent login session & cross-site OAuth login awareness
    // (e.g. "Continue with Facebook" / Google / GitHub across tabs and popups).
    if let Some(data_mgr) = ctx.website_data_manager() {
        data_mgr.set_itp_enabled(false);
        if let Some(cookie_mgr) = data_mgr.cookie_manager() {
            let state = app.state::<ShellState>();
            let sqlite_path = state.profile_dir.join("cookies.sqlite");
            cookie_mgr.set_persistent_storage(
                &sqlite_path.to_string_lossy(),
                CookiePersistentStorage::Sqlite,
            );
            cookie_mgr.set_accept_policy(CookieAcceptPolicy::Always);
        }
    }

    attach_webkit_downloads(app, wv);
}

#[cfg(target_os = "linux")]
fn configure_content_webview_settings(wv: &webkit2gtk::WebView) {
    use webkit2gtk::{SettingsExt, WebViewExt};

    if let Some(settings) = WebViewExt::settings(wv) {
        // Keep multi-tab RAM lean (no bfcache DOM retention) while enabling smooth GPU-assisted browsing.
        settings.set_enable_page_cache(false);
        settings.set_enable_smooth_scrolling(true);
        settings.set_enable_site_specific_quirks(true);
        // Required so async OAuth flows (e.g. `await fetch()` -> `window.open()` for Facebook/Google login)
        // are not silently dropped after the initial click gesture expires.
        settings.set_javascript_can_open_windows_automatically(true);
        settings.set_allow_modal_dialogs(true);

        // Ensure standard browser UA token is present so identity providers (Google/Facebook OAuth)
        // recognize Nimble as a full desktop browser rather than an embedded webview.
        if let Some(ua) = settings.user_agent()
            && !ua.contains("Safari/")
        {
            settings.set_user_agent(Some(&format!("{ua} Version/18.0 Safari/605.1.15")));
        }
    }
}

#[cfg(target_os = "linux")]
fn attach_webkit_policy_and_new_window(
    app: &AppHandle,
    wv: &webkit2gtk::WebView,
    enforce_navigation_scheme: bool,
) {
    use gtk::prelude::Cast;
    use webkit2gtk::{
        NavigationPolicyDecision, NavigationPolicyDecisionExt, PolicyDecisionExt,
        PolicyDecisionType, ResponsePolicyDecision, ResponsePolicyDecisionExt, URIRequestExt,
        URIResponseExt, WebViewExt, WindowPropertiesExt,
    };

    // Enforce safe schemes and trigger WebKitGTK downloads for attachments, PDFs, and unsupported MIME types.
    wv.connect_decide_policy(move |_view, decision, decision_type| {
        if enforce_navigation_scheme
            && decision_type == PolicyDecisionType::NavigationAction
            && let Some(nav_decision) = decision.dynamic_cast_ref::<NavigationPolicyDecision>()
            && let Some(action) = nav_decision.navigation_action()
            && let Some(uri) = action.request().and_then(|r| r.uri())
        {
            if !is_allowed_popup_url(uri.as_str()) {
                decision.ignore();
                return true;
            }
        }

        if decision_type == PolicyDecisionType::Response
            && let Some(resp_decision) = decision.dynamic_cast_ref::<ResponsePolicyDecision>()
        {
            let response = resp_decision.response();
            let mime = response
                .as_ref()
                .and_then(|r| r.mime_type())
                .map(|m| m.to_ascii_lowercase());
            let is_html = matches!(mime.as_deref(), Some("text/html" | "application/xhtml+xml"));
            let is_pdf = mime.as_deref() == Some("application/pdf");
            let has_attachment = response
                .as_ref()
                .and_then(|r| r.suggested_filename())
                .is_some();

            if !resp_decision.is_mime_type_supported() || is_pdf || (has_attachment && !is_html) {
                decision.download();
                return true;
            }
        }
        false
    });

    // Support OAuth login popups ("Continue with Facebook/Google/GitHub") and site-requested
    // `target="_blank"` tabs using `related_view` so shared session cookies, `window.opener`,
    // `postMessage`, and `window.close()` work seamlessly across websites.
    let app_for_create = app.clone();
    wv.connect_create(move |opener_wv, action| {
        let initial_url = action
            .request()
            .and_then(|req| req.uri())
            .map(|u| u.to_string())
            .unwrap_or_default();

        if !is_allowed_popup_url(&initial_url) {
            return None;
        }

        let child_wv = webkit2gtk::WebView::builder()
            .related_view(opener_wv)
            .build();
        configure_content_webview_settings(&child_wv);
        attach_webkit_policy_and_new_window(&app_for_create, &child_wv, true);

        let app_for_show = app_for_create.clone();
        let shown = Rc::new(RefCell::new(false));
        let url_hint = initial_url.clone();
        child_wv.connect_ready_to_show(move |view| {
            if *shown.borrow() {
                return;
            }
            *shown.borrow_mut() = true;

            let live_url = view
                .uri()
                .map(|u| u.to_string())
                .filter(|u| !u.is_empty())
                .unwrap_or_else(|| url_hint.clone());
            let props = view.window_properties();
            let geom = props.as_ref().map(|p| p.geometry());
            let has_explicit_geometry = geom
                .as_ref()
                .is_some_and(|g| g.width() > 0 || g.height() > 0);
            let toolbar_visible = props.as_ref().is_none_or(|p| p.is_toolbar_visible());

            if should_open_as_popup_window(&live_url, has_explicit_geometry, toolbar_visible) {
                let (w, h) = match geom {
                    Some(g) if g.width() > 100 && g.height() > 100 => {
                        (g.width().clamp(420, 1100), g.height().clamp(520, 860))
                    }
                    _ => (560, 700),
                };
                open_related_popup_window(&app_for_show, view, &live_url, w, h);
            } else {
                open_related_tab(&app_for_show, view, &live_url);
            }
        });

        Some(child_wv.upcast::<gtk::Widget>())
    });
}

#[cfg(target_os = "linux")]
fn format_popup_origin(uri: &str) -> String {
    if let Ok(parsed) = Url::parse(uri)
        && let Some(host) = parsed.host_str()
    {
        let scheme = parsed.scheme();
        if let Some(port) = parsed.port() {
            return format!("{scheme}://{host}:{port}");
        }
        return format!("{scheme}://{host}");
    }
    if uri.is_empty() || uri == "about:blank" {
        "Connecting…".to_string()
    } else {
        uri.to_string()
    }
}

#[cfg(target_os = "linux")]
fn open_related_popup_window(
    app: &AppHandle,
    popup_wv: &webkit2gtk::WebView,
    initial_url: &str,
    width: i32,
    height: i32,
) {
    use gtk::prelude::{
        BoxExt, ContainerExt, CssProviderExt, GtkWindowExt, LabelExt, StyleContextExt, WidgetExt,
    };
    use webkit2gtk::WebViewExt;

    let popup_win = gtk::Window::new(gtk::WindowType::Toplevel);
    popup_win.set_title("Sign in — Nimble");
    popup_win.set_default_size(width, height);
    popup_win.set_position(gtk::WindowPosition::CenterOnParent);
    popup_win.set_type_hint(gdk::WindowTypeHint::Dialog);

    if let Some(main_win) = app
        .get_window(MAIN_WINDOW_LABEL)
        .and_then(|w| w.gtk_window().ok())
    {
        popup_win.set_transient_for(Some(&main_win));
    }

    let vbox = gtk::Box::new(gtk::Orientation::Vertical, 0);

    // Trusted, read-only origin bar so users can verify the identity provider (Facebook/Google/etc.)
    let bar = gtk::Box::new(gtk::Orientation::Horizontal, 8);
    bar.set_size_request(-1, 32);
    let css = gtk::CssProvider::new();
    let _ = css.load_from_data(
        b".nimble-popup-bar { background-color: #1f1f23; border-bottom: 1px solid #35353a; padding: 4px 12px; }
          .nimble-popup-url { color: #d4d4d8; font-size: 12px; font-weight: 600; }",
    );
    bar.style_context().add_class("nimble-popup-bar");
    bar.style_context()
        .add_provider(&css, gtk::STYLE_PROVIDER_PRIORITY_APPLICATION);

    let url_label = gtk::Label::new(Some(&format_popup_origin(initial_url)));
    url_label.set_xalign(0.0);
    url_label.set_ellipsize(gtk::pango::EllipsizeMode::End);
    url_label.style_context().add_class("nimble-popup-url");
    url_label
        .style_context()
        .add_provider(&css, gtk::STYLE_PROVIDER_PRIORITY_APPLICATION);
    bar.pack_start(&url_label, true, true, 0);

    vbox.pack_start(&bar, false, false, 0);
    vbox.pack_start(popup_wv, true, true, 0);
    popup_win.add(&vbox);

    {
        let label_ref = url_label.clone();
        let win_ref = popup_win.clone();
        popup_wv.connect_uri_notify(move |view| {
            if let Some(uri) = view.uri() {
                let text = format_popup_origin(uri.as_str());
                label_ref.set_text(&text);
                if view.title().is_none_or(|t| t.is_empty()) {
                    win_ref.set_title(&format!("{text} — Nimble"));
                }
            }
        });
    }

    {
        let win_ref = popup_win.clone();
        popup_wv.connect_title_notify(move |view| {
            if let Some(title) = view.title()
                && !title.trim().is_empty()
            {
                win_ref.set_title(&format!("{} — Nimble", title.trim()));
            }
        });
    }

    {
        let win_ref = popup_win.clone();
        popup_wv.connect_close(move |_| {
            win_ref.close();
        });
    }

    // Keep TLS errors blocking inside OAuth popups too.
    popup_wv.connect_load_failed_with_tls_errors(move |view, failing_uri, _cert, flags| {
        let reasons = describe_tls_flags(flags);
        let html = render_tls_error_html(failing_uri, &reasons);
        view.load_alternate_html(&html, failing_uri, None);
        true
    });

    popup_win.show_all();
    popup_win.present();
}

#[cfg(target_os = "linux")]
fn open_related_tab(app: &AppHandle, child_wv: &webkit2gtk::WebView, initial_url: &str) {
    use gtk::prelude::{FixedExt, WidgetExt};
    use webkit2gtk::WebViewExt;

    let state = app.state::<ShellState>();
    let (tab_id, bounds) = {
        let mut inner = state.inner.lock().expect("shell state lock poisoned");
        let id = inner.next_tab_id;
        inner.next_tab_id += 1;
        let mut nav = new_tab_navigation();
        nav.url = initial_url.to_string();
        nav.title = initial_url.to_string();
        nav.is_loading = true;
        nav.load_progress = 0.1;
        nav.security = classify_url_security(initial_url);
        inner.background_navigation.insert(id, nav);
        inner.navigated_tabs.insert(id);
        inner.tab_pages.insert(id, ShellPage::Web);
        inner.snapshot.tabs.push(TabSummary {
            id,
            title: if initial_url.is_empty() {
                "New tab".to_string()
            } else {
                initial_url.to_string()
            },
            page_kind: "web".to_string(),
        });
        (id, inner.snapshot.content_rect)
    };

    let x = bounds.x.round() as i32;
    let y = bounds.y.round() as i32;
    let w = bounds.width.round().max(1.0) as i32;
    let h = bounds.height.round().max(1.0) as i32;

    let handles = CONTENT_LAYER.with(|cell| {
        let mut borrow = cell.borrow_mut();
        let layer = borrow.as_mut()?;
        layer.content_views.insert(tab_id, child_wv.clone());
        layer.content_bounds.insert(tab_id, bounds);
        Some(layer.content_fixed.clone())
    });
    if let Some(content_fixed) = handles {
        child_wv.hide();
        child_wv.set_size_request(w, h);
        content_fixed.put(child_wv, x, y);
        child_wv.connect_map(|_| enforce_chrome_z_order());
    }

    attach_webkit_content_signals_on_view(app, child_wv, tab_id, false);
    backdrop::attach_webkit(app, child_wv, tab_id);

    {
        let app_for_close = app.clone();
        child_wv.connect_close(move |_| {
            let _ = change_tab(&app_for_close, TabAction::Close { id: tab_id });
        });
    }

    let _ = activate_tab(app, &state, tab_id);
}

#[cfg(target_os = "linux")]
fn attach_webkit_navigation_signals(app: &AppHandle, content: &Webview, id: u64) {
    let app_handle = app.clone();
    let _ = content.with_webview(move |platform_wv| {
        let wv = platform_wv.inner();
        attach_webkit_content_signals_on_view(&app_handle, &wv, id, true);
    });
}

#[cfg(target_os = "linux")]
fn attach_webkit_content_signals_on_view(
    app: &AppHandle,
    wv: &webkit2gtk::WebView,
    id: u64,
    attach_policy_and_popup: bool,
) {
    use gtk::prelude::WidgetExt;
    use webkit2gtk::{LoadEvent, NetworkError, WebViewExt};

    #[derive(Default)]
    struct ErrorTrack {
        active: Option<(String, ConnectionSecurity, String)>,
        expecting_alternate_start: bool,
    }

    let app_handle = app.clone();
    let error_track = Rc::new(RefCell::new(ErrorTrack::default()));

    configure_content_web_context(&app_handle, wv);
    configure_content_webview_settings(wv);
    if attach_policy_and_popup {
        attach_webkit_policy_and_new_window(&app_handle, wv, false);
    }

    // Outside click on website dismisses browser controls and any open overlay cleanly.
    {
        let app_h = app_handle.clone();
        wv.connect_button_press_event(move |_view, _event| {
            let should_dismiss = {
                let state = app_h.state::<ShellState>();
                let inner = state.inner.lock().expect("shell state lock poisoned");
                inner.snapshot.tools_visible || inner.snapshot.active_overlay.is_some()
            };
            if should_dismiss {
                let state = app_h.state::<ShellState>();
                dismiss_tools_and_overlays(&app_h, &state);
            }
            glib::Propagation::Proceed
        });
    }

    {
        let app_h = app_handle.clone();
        let track = Rc::clone(&error_track);
        wv.connect_load_failed_with_tls_errors(move |view, failing_uri, _cert, flags| {
            let reasons = describe_tls_flags(flags);
            let summary = reasons.join(" ");
            {
                let mut t = track.borrow_mut();
                t.active = Some((
                    failing_uri.to_string(),
                    ConnectionSecurity::TlsError,
                    summary.clone(),
                ));
                t.expecting_alternate_start = true;
            }

            update_tab_navigation(&app_h, id, |navigation| {
                navigation.url = failing_uri.to_string();
                navigation.title = "Certificate Error".to_string();
                navigation.is_loading = false;
                navigation.load_progress = 0.0;
                navigation.can_go_back = view.can_go_back();
                navigation.can_go_forward = view.can_go_forward();
                navigation.security = ConnectionSecurity::TlsError;
                navigation.error_summary = Some(summary);
            });

            let html = render_tls_error_html(failing_uri, &reasons);
            view.load_alternate_html(&html, failing_uri, None);
            true
        });
    }

    {
        let app_h = app_handle.clone();
        let track = Rc::clone(&error_track);
        wv.connect_load_failed(move |view, _event, failing_uri, error| {
            if error.matches(NetworkError::Cancelled)
                || error.matches(webkit2gtk::PolicyError::FrameLoadInterruptedByPolicyChange)
            {
                return false;
            }

            if let Some((active_uri, ConnectionSecurity::TlsError, _)) = &track.borrow().active
                && active_uri == failing_uri
            {
                return true;
            }

            let detail = error.message().to_string();
            {
                let mut t = track.borrow_mut();
                t.active = Some((
                    failing_uri.to_string(),
                    ConnectionSecurity::LoadError,
                    detail.clone(),
                ));
                t.expecting_alternate_start = true;
            }

            update_tab_navigation(&app_h, id, |navigation| {
                navigation.url = failing_uri.to_string();
                navigation.title = "Unable to Load Page".to_string();
                navigation.is_loading = false;
                navigation.load_progress = 0.0;
                navigation.can_go_back = view.can_go_back();
                navigation.can_go_forward = view.can_go_forward();
                navigation.security = ConnectionSecurity::LoadError;
                navigation.error_summary = Some(detail.clone());
            });

            let html = render_load_error_html(failing_uri, &detail);
            view.load_alternate_html(&html, failing_uri, None);
            true
        });
    }

    {
        let app_h = app_handle.clone();
        let track = Rc::clone(&error_track);
        wv.connect_load_changed(move |view, event| {
            let uri = view.uri().map(|u| u.to_string()).unwrap_or_default();
            let title = view.title().map(|t| t.to_string()).unwrap_or_default();

            if event == LoadEvent::Started {
                let mut t = track.borrow_mut();
                if t.expecting_alternate_start {
                    t.expecting_alternate_start = false;
                } else {
                    t.active = None;
                }
            }

            let active_err = track.borrow().active.clone();
            let matching_err = active_err.filter(|(err_uri, _, _)| err_uri == &uri);

            update_tab_navigation(&app_h, id, |navigation| {
                if !uri.is_empty() {
                    navigation.url = uri.clone();
                }
                if !title.is_empty() {
                    navigation.title = title;
                }
                navigation.can_go_back = view.can_go_back();
                navigation.can_go_forward = view.can_go_forward();

                match event {
                    LoadEvent::Started => {
                        if matching_err.is_none() {
                            navigation.is_loading = true;
                            navigation.load_progress =
                                view.estimated_load_progress().clamp(0.08, 0.95);
                            navigation.security = classify_url_security(&uri);
                            navigation.error_summary = None;
                        }
                    }
                    LoadEvent::Redirected => {
                        navigation.is_loading = true;
                        navigation.load_progress = view.estimated_load_progress().clamp(0.12, 0.95);
                        if matching_err.is_none() {
                            navigation.security = classify_url_security(&uri);
                            navigation.error_summary = None;
                        }
                    }
                    LoadEvent::Committed => {
                        if let Some((_, sec, summary)) = matching_err {
                            navigation.security = sec;
                            navigation.error_summary = Some(summary);
                        } else {
                            let mut sec = classify_url_security(&uri);
                            if sec == ConnectionSecurity::Secure
                                && let Some((_, tls_flags)) = view.tls_info()
                                && !tls_flags.is_empty()
                            {
                                sec = ConnectionSecurity::TlsError;
                            }
                            navigation.security = sec;
                            navigation.error_summary = None;
                        }
                    }
                    LoadEvent::Finished => {
                        navigation.is_loading = false;
                        navigation.load_progress = if matching_err.is_some() { 0.0 } else { 1.0 };
                        if let Some((_, sec, summary)) = matching_err {
                            navigation.security = sec;
                            navigation.error_summary = Some(summary);
                        }
                    }
                    _ => {}
                }
            });
        });
    }

    {
        let app_h = app_handle.clone();
        let track = Rc::clone(&error_track);
        wv.connect_uri_notify(move |view| {
            let Some(uri) = view.uri().map(|u| u.to_string()) else {
                return;
            };
            let matching_err = track
                .borrow()
                .active
                .clone()
                .filter(|(err_uri, _, _)| err_uri == &uri);

            update_tab_navigation(&app_h, id, |navigation| {
                navigation.url = uri.clone();
                navigation.can_go_back = view.can_go_back();
                navigation.can_go_forward = view.can_go_forward();
                if let Some((_, sec, summary)) = matching_err {
                    navigation.security = sec;
                    navigation.error_summary = Some(summary);
                } else {
                    navigation.security = classify_url_security(&uri);
                    navigation.error_summary = None;
                }
            });
        });
    }

    {
        let app_h = app_handle.clone();
        wv.connect_title_notify(move |view| {
            let title = view.title().map(|t| t.to_string()).unwrap_or_default();
            update_tab_navigation(&app_h, id, |navigation| {
                navigation.title = title;
            });
        });
    }

    {
        let app_h = app_handle;
        wv.connect_estimated_load_progress_notify(move |view| {
            let progress = view.estimated_load_progress().clamp(0.0, 1.0);
            let is_loading = view.is_loading();
            update_tab_navigation(&app_h, id, |navigation| {
                navigation.is_loading = is_loading;
                navigation.load_progress = progress;
            });
        });
    }
}

fn new_tab_navigation() -> NavigationSnapshot {
    NavigationSnapshot {
        url: String::new(),
        title: "New tab".to_string(),
        is_loading: false,
        load_progress: 0.0,
        can_go_back: false,
        can_go_forward: false,
        security: ConnectionSecurity::Neutral,
        error_summary: None,
        search_provider: SearchProvider::Google,
    }
}

fn create_content_view(
    app: &AppHandle,
    id: u64,
    url: Url,
    profile: &std::path::Path,
    bounds: LogicalRect,
    show_now: bool,
) -> Result<Webview, String> {
    let window = app
        .get_window(MAIN_WINDOW_LABEL)
        .ok_or("window is unavailable")?;
    let builder = WebviewBuilder::new(content_label(id), WebviewUrl::External(url))
        .data_directory(profile.to_path_buf())
        .focused(false)
        .on_navigation(is_allowed_content_navigation);
    let view = window
        .add_child(
            builder,
            LogicalPosition::new(bounds.x, bounds.y),
            LogicalSize::new(bounds.width, bounds.height),
        )
        .map_err(|error| format!("failed to create tab: {error}"))?;
    #[cfg(target_os = "linux")]
    {
        reparent_content_into_layer(id, &view, bounds, show_now);
        attach_webkit_navigation_signals(app, &view, id);
        backdrop::attach(app, &view, id);
    }
    #[cfg(not(target_os = "linux"))]
    if !show_now {
        let _ = view.hide();
    }
    Ok(view)
}

/// Creating a new tab is instantaneous and allocates ZERO WebKitWebView/process until navigation.
fn create_tab_with_page(state: &ShellState, page: ShellPage) -> u64 {
    let mut inner = state.inner.lock().expect("shell state lock poisoned");
    let id = inner.next_tab_id;
    inner.next_tab_id += 1;
    let title = match &page {
        ShellPage::NewTab => "New tab".to_string(),
        ShellPage::Downloads => "Downloads".to_string(),
        ShellPage::PdfViewer { filename, .. } => filename.clone(),
        ShellPage::Web => "New tab".to_string(),
    };
    let page_kind = page.kind_str().to_string();
    let mut nav = new_tab_navigation();
    nav.title = title.clone();
    inner.background_navigation.insert(id, nav);
    inner.tab_pages.insert(id, page);
    inner.snapshot.tabs.push(TabSummary {
        id,
        title,
        page_kind,
    });
    id
}

fn create_tab(state: &ShellState) -> u64 {
    create_tab_with_page(state, ShellPage::NewTab)
}

fn reorder_tabs(tabs: &mut Vec<TabSummary>, id: u64, to_index: usize) -> bool {
    let Some(from_index) = tabs.iter().position(|tab| tab.id == id) else {
        return false;
    };
    let clamped = to_index.min(tabs.len().saturating_sub(1));
    if from_index == clamped {
        return false;
    }
    let tab = tabs.remove(from_index);
    tabs.insert(clamped, tab);
    true
}

fn spawn_detached_window(
    side: DetachSide,
    page: &ShellPage,
    url: Option<&str>,
) -> Result<(), String> {
    let exe = env::current_exe().map_err(|err| format!("failed to locate Nimble binary: {err}"))?;

    #[cfg(target_os = "linux")]
    if env::var_os("HYPRLAND_INSTANCE_SIGNATURE").is_some() {
        let dir = match side {
            DetachSide::Left => "l",
            DetachSide::Right => "r",
        };
        let _ = Command::new("hyprctl")
            .args(["dispatch", "layoutmsg", "preselect", dir])
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .status();
    }

    let mut cmd = Command::new(exe);
    cmd.arg(format!("--window-side={}", side.as_arg()));
    match page {
        ShellPage::Downloads => {
            cmd.arg("--open-downloads");
        }
        ShellPage::PdfViewer { path, .. } => {
            cmd.arg(format!("--open-pdf={path}"));
        }
        ShellPage::Web => {
            if let Some(target) = url.filter(|u| !u.is_empty())
                && let Ok(parsed) = Url::parse(target)
                && is_allowed_content_navigation(&parsed)
            {
                cmd.arg(parsed.as_str());
            }
        }
        ShellPage::NewTab => {}
    }

    cmd.stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
        .map_err(|err| format!("failed to open detached browser window: {err}"))?;
    Ok(())
}

fn activate_tab(app: &AppHandle, state: &ShellState, id: u64) -> Result<ShellSnapshot, String> {
    let (previous, bounds, next_is_web, viewport) = {
        let inner = state.inner.lock().expect("shell state lock poisoned");
        if inner.snapshot.active_tab == id {
            return Ok(inner.snapshot.clone());
        }
        if !inner.background_navigation.contains_key(&id) {
            return Err("tab is unavailable".to_string());
        }
        let next_page = tab_page_for(&inner, id);
        (
            inner.snapshot.active_tab,
            inner.snapshot.content_rect,
            !next_page.is_internal(),
            inner.snapshot.viewport,
        )
    };

    let snapshot = {
        let mut inner = state.inner.lock().expect("shell state lock poisoned");
        let navigation = inner
            .background_navigation
            .remove(&id)
            .expect("tab has navigation state");
        let previous_nav = std::mem::replace(&mut inner.snapshot.navigation, navigation);
        inner.background_navigation.insert(previous, previous_nav);
        inner.snapshot.active_tab = id;
        inner.snapshot.active_overlay = None;
        if !inner.tools_requested {
            inner.snapshot.tools_surface_visible = false;
            inner.snapshot.sidebar_surface_visible = false;
            inner.snapshot.popup_surface_visible = false;
        }
        recompute_layout_and_visibility(&mut inner, &state.home_url);
        inner.snapshot.clone()
    };

    #[cfg(target_os = "linux")]
    {
        let chrome_surface = chrome_surface_bounds(&snapshot);
        switch_linux_content_tab(
            app,
            previous,
            id,
            next_is_web,
            bounds,
            chrome_surface,
            viewport,
        );
        sync_chrome_input_from_state(app);
        backdrop::notify_state_changed(app);
    }

    #[cfg(not(target_os = "linux"))]
    {
        let _ = viewport;
        if next_is_web {
            let next_view = app
                .get_webview(&content_label(id))
                .ok_or("tab is unavailable")?;
            apply_webview_bounds(app, next_view.label(), bounds)?;
            next_view.show().map_err(|error| error.to_string())?;
            if let Some(previous_view) = app.get_webview(&content_label(previous)) {
                let _ = previous_view.hide();
            }
            let _ = next_view.set_focus();
        } else {
            if let Some(previous_view) = app.get_webview(&content_label(previous)) {
                let _ = previous_view.hide();
            }
            if let Some(topbar) = app.get_webview(TOPBAR_WEBVIEW_LABEL) {
                let _ = topbar.set_focus();
            }
        }
    }

    emit_shell_state(app, &snapshot);
    let win_title = match &snapshot.active_page {
        ShellPage::NewTab => "New tab",
        ShellPage::Downloads => "Downloads",
        ShellPage::PdfViewer { filename, .. } => filename.as_str(),
        ShellPage::Web => snapshot.navigation.title.as_str(),
    };
    update_window_title(app, win_title);
    Ok(snapshot)
}

fn change_tab(app: &AppHandle, action: TabAction) -> Result<ShellSnapshot, String> {
    let state = app.state::<ShellState>();
    match action {
        TabAction::New => {
            let id = create_tab(&state);
            activate_tab(app, &state, id)?;
            focus_address_bar(app);
            Ok(state.snapshot())
        }
        TabAction::Select { id } => activate_tab(app, &state, id),
        TabAction::Reorder { id, to_index } => {
            Ok(sync_shell_after_mutation(app, &state, |inner| {
                reorder_tabs(&mut inner.snapshot.tabs, id, to_index);
            }))
        }
        TabAction::Detach { id, side } => {
            let detach_info = {
                let inner = state.inner.lock().expect("shell state lock poisoned");
                if inner.snapshot.tabs.len() <= 1
                    || !inner.snapshot.tabs.iter().any(|tab| tab.id == id)
                {
                    None
                } else {
                    let page = tab_page_for(&inner, id);
                    let url = if inner.snapshot.active_tab == id {
                        Some(inner.snapshot.navigation.url.clone())
                    } else {
                        inner
                            .background_navigation
                            .get(&id)
                            .map(|nav| nav.url.clone())
                    };
                    Some((page, url))
                }
            };
            let Some((page, url)) = detach_info else {
                return Ok(state.snapshot());
            };
            spawn_detached_window(side, &page, url.as_deref())?;
            change_tab(app, TabAction::Close { id })
        }
        TabAction::Close { id } => {
            let snapshot = state.snapshot();
            let Some(index) = snapshot.tabs.iter().position(|tab| tab.id == id) else {
                return Ok(snapshot);
            };
            if id == snapshot.active_tab {
                let replacement = snapshot.tabs.get(index + 1).or_else(|| {
                    snapshot
                        .tabs
                        .get(index.saturating_sub(1))
                        .filter(|tab| tab.id != id)
                });
                let replacement_id = match replacement {
                    Some(tab) => tab.id,
                    None => create_tab(&state),
                };
                activate_tab(app, &state, replacement_id)?;
            }
            if let Some(view) = app.get_webview(&content_label(id)) {
                #[cfg(target_os = "linux")]
                {
                    backdrop::detach(app, id);
                    remove_linux_content_tab(app, id, false);
                }
                view.close()
                    .map_err(|error| format!("failed to close tab: {error}"))?;
            } else {
                #[cfg(target_os = "linux")]
                {
                    backdrop::detach(app, id);
                    remove_linux_content_tab(app, id, true);
                }
            }
            Ok(sync_shell_after_mutation(app, &state, |inner| {
                inner.snapshot.tabs.retain(|tab| tab.id != id);
                inner.background_navigation.remove(&id);
                inner.navigated_tabs.remove(&id);
                inner.tab_pages.remove(&id);
            }))
        }
    }
}

#[cfg(target_os = "linux")]
fn update_tab_navigation(app: &AppHandle, id: u64, update: impl FnOnce(&mut NavigationSnapshot)) {
    let state = app.state::<ShellState>();
    let (snapshot, plan, title_changed) = {
        let mut inner = state.inner.lock().expect("shell state lock poisoned");
        let mut title_changed = false;
        if inner.snapshot.active_tab == id {
            let previous = inner.snapshot.navigation.title.clone();
            update(&mut inner.snapshot.navigation);
            title_changed = previous != inner.snapshot.navigation.title;
        } else if let Some(navigation) = inner.background_navigation.get_mut(&id) {
            update(navigation);
        } else {
            return;
        }
        let plan = recompute_layout_and_visibility(&mut inner, &state.home_url);
        (inner.snapshot.clone(), plan, title_changed)
    };
    execute_surface_plan(app, &snapshot, plan);
    emit_shell_state(app, &snapshot);
    if title_changed {
        update_window_title(app, &snapshot.navigation.title);
    }
}

#[tauri::command]
fn tab_action(
    action: TabAction,
    webview: Webview,
    app: AppHandle,
) -> Result<ShellSnapshot, String> {
    ensure_trusted_shell(webview.label())?;
    change_tab(&app, action)
}

#[tauri::command]
fn get_wallpaper(
    index: usize,
    webview: Webview,
    state: State<'_, ShellState>,
) -> Result<tauri::ipc::Response, String> {
    ensure_trusted_shell(webview.label())?;
    let bytes = state
        .fixture_server
        .read_wallpaper(index)
        .unwrap_or_default();
    Ok(tauri::ipc::Response::new(bytes))
}

#[tauri::command]
fn set_chrome_input_region(
    rects: Vec<LogicalRect>,
    webview: Webview,
    app: AppHandle,
    state: State<'_, ShellState>,
) -> Result<(), String> {
    if webview.label() != TOPBAR_WEBVIEW_LABEL || rects.len() > 16 {
        return Err("invalid browser chrome input region".to_string());
    }
    {
        let mut inner = state.inner.lock().expect("shell state lock poisoned");
        inner.chrome_rects = rects;
    }
    sync_chrome_input_from_state(&app);
    Ok(())
}

fn sync_chrome_input_from_state(app: &AppHandle) {
    let Some(topbar) = app.get_webview(TOPBAR_WEBVIEW_LABEL) else {
        return;
    };
    let state = app.state::<ShellState>();
    let (
        viewport,
        page_top,
        is_internal_page,
        tools_visible,
        sidebar_visible,
        popup_visible,
        sidebar_rect,
        popup_rect,
        rects,
    ) = {
        let inner = state.inner.lock().expect("shell state lock poisoned");
        (
            inner.snapshot.viewport,
            inner.snapshot.content_rect.y,
            inner.snapshot.active_page.is_internal(),
            inner.snapshot.tools_visible,
            inner.snapshot.sidebar_surface_visible,
            inner.snapshot.popup_surface_visible,
            inner.snapshot.sidebar_rect,
            inner.snapshot.popup_rect,
            inner.chrome_rects.clone(),
        )
    };

    let active_rects = if is_internal_page {
        None
    } else if tools_visible || sidebar_visible || popup_visible {
        if rects.is_empty() {
            // Immediate fallback rects until JS reports exact measured layout rects.
            let mut fallback = Vec::new();
            if tools_visible {
                fallback.push(LogicalRect {
                    x: 16.0,
                    y: 52.0,
                    width: (viewport.width - 32.0).max(1.0),
                    height: 40.0,
                });
            }
            if sidebar_visible {
                let hit = compute_sidebar_input_rect(sidebar_rect);
                fallback.push(LogicalRect {
                    x: sidebar_rect.x + hit.x,
                    y: sidebar_rect.y + hit.y,
                    width: hit.width,
                    height: hit.height,
                });
            }
            if popup_visible {
                let hit = compute_popup_input_rect(popup_rect);
                fallback.push(LogicalRect {
                    x: popup_rect.x + hit.x,
                    y: popup_rect.y + hit.y,
                    width: hit.width,
                    height: hit.height,
                });
            }
            Some(fallback)
        } else {
            Some(rects)
        }
    } else {
        Some(Vec::new())
    };

    let _ = set_native_chrome_input(&topbar, viewport, page_top, active_rects);
}

fn set_native_chrome_input(
    webview: &Webview,
    viewport: ViewportMetrics,
    page_top: f64,
    rects: Option<Vec<LogicalRect>>,
) -> Result<(), String> {
    #[cfg(target_os = "linux")]
    webview
        .with_webview(move |platform| {
            use gtk::{
                cairo::{RectangleInt, Region},
                prelude::WidgetExt,
            };

            let widget = platform.inner();
            if !widget.has_window() {
                return;
            }
            let Some(rects) = rects else {
                // Full-viewport input on the built-in instant New Tab stage.
                widget.input_shape_combine_region(None);
                return;
            };
            let vw = viewport.width.round().max(1.0);
            let vh = viewport.height.round().max(1.0);
            let strip = RectangleInt::new(0, 0, vw as i32, page_top.round() as i32);
            let region = Region::create_rectangle(&strip);
            for rect in rects {
                let left = rect.x.floor().clamp(0.0, vw);
                let right = (rect.x + rect.width).ceil().clamp(0.0, vw);
                let top = rect.y.floor().clamp(page_top, vh);
                let bottom = (rect.y + rect.height).ceil().clamp(page_top, vh);
                if right > left && bottom > top {
                    let _ = region.union_rectangle(&RectangleInt::new(
                        left as i32,
                        top as i32,
                        (right - left) as i32,
                        (bottom - top) as i32,
                    ));
                }
            }
            widget.input_shape_combine_region(Some(&region));
        })
        .map_err(|error| error.to_string())?;
    Ok(())
}

#[tauri::command]
fn window_action(action: WindowAction, webview: Webview, app: AppHandle) -> Result<(), String> {
    ensure_trusted_shell(webview.label())?;
    let window = app
        .get_window(MAIN_WINDOW_LABEL)
        .ok_or("window is unavailable")?;
    let result = match action {
        WindowAction::Minimize => window.minimize(),
        WindowAction::Maximize if window.is_maximized().unwrap_or(false) => window.unmaximize(),
        WindowAction::Maximize => window.maximize(),
        WindowAction::Close => window.close(),
        WindowAction::Drag => window.start_dragging(),
    };
    result.map_err(|error| error.to_string())
}

fn focus_address_bar(app: &AppHandle) {
    let state = app.state::<ShellState>();
    sync_shell_after_mutation(app, &state, |inner| {
        inner.tools_requested = true;
        inner.snapshot.active_overlay = None;
    });
    send_address_focus(app);
}

fn send_address_focus(app: &AppHandle) {
    #[cfg(target_os = "linux")]
    let _ = app.run_on_main_thread(enforce_chrome_z_order);

    if let Some(topbar) = app.get_webview(TOPBAR_WEBVIEW_LABEL) {
        let _ = topbar.set_focus();
    }
    let _ = app.emit_to(
        TOPBAR_WEBVIEW_LABEL,
        SHELL_FOCUS_EVENT,
        FocusDirective {
            target: "address-bar".to_string(),
        },
    );
}

fn toggle_tools(app: &AppHandle) {
    let state = app.state::<ShellState>();
    let snapshot = sync_shell_after_mutation(app, &state, |inner| {
        inner.tools_requested = !inner.snapshot.tools_visible;
        inner.snapshot.active_overlay = None;
    });
    if snapshot.tools_visible {
        send_address_focus(app);
    } else if let Some(content) = active_content(app) {
        let _ = content.set_focus();
    }
}

#[cfg(target_os = "linux")]
fn attach_window_shortcuts(app: &AppHandle, window: &tauri::Window) {
    use gdk::keys::{Key, constants as keys};
    use gtk::prelude::{EventControllerExt, WidgetExt};
    use std::cell::Cell;

    let Ok(gtk_window) = window.gtk_window() else {
        return;
    };
    let last_super_tap = Rc::new(Cell::new(None::<Instant>));
    let super_pressed = Rc::new(Cell::new(false));
    let last_slash_tap = Rc::new(Cell::new(None::<Instant>));
    let controller = gtk::EventControllerKey::new(&gtk_window);
    // Handle browser shortcuts before a focused WebKit view consumes them.
    controller.set_propagation_phase(gtk::PropagationPhase::Capture);
    let app_handle = app.clone();
    controller.connect_key_pressed({
        let last_super_tap = Rc::clone(&last_super_tap);
        let super_pressed = Rc::clone(&super_pressed);
        let last_slash_tap = Rc::clone(&last_slash_tap);
        move |_, keyval, _keycode, state| {
            let key = Key::from(keyval);
            let mods = state & gtk::accelerator_get_default_mod_mask();
            if matches!(key, keys::Super_L | keys::Super_R) {
                if mods.is_empty() {
                    super_pressed.set(true);
                }
                last_slash_tap.set(None);
                return false;
            }
            super_pressed.set(false);
            last_super_tap.set(None);

            // Double-tap `/` activates browser controls when hidden (never interferes with `https://` in omnibox).
            if mods.is_empty() && key == keys::slash {
                let tools_visible = app_handle.state::<ShellState>().snapshot().tools_visible;
                if !tools_visible {
                    if last_slash_tap
                        .take()
                        .is_some_and(|tap| tap.elapsed() <= SLASH_DOUBLE_TAP)
                    {
                        let app_for_focus = app_handle.clone();
                        glib::idle_add_local_once(move || {
                            focus_address_bar(&app_for_focus);
                        });
                        return true;
                    }
                    last_slash_tap.set(Some(Instant::now()));
                } else {
                    last_slash_tap.set(None);
                }
                return false;
            }
            last_slash_tap.set(None);

            let ctrl = mods == gdk::ModifierType::CONTROL_MASK;
            if ctrl && matches!(key, keys::l | keys::L) {
                focus_address_bar(&app_handle);
                return true;
            }
            if ctrl && matches!(key, keys::t | keys::T) {
                let _ = change_tab(&app_handle, TabAction::New);
                return true;
            }
            if ctrl && matches!(key, keys::w | keys::W) {
                let id = app_handle.state::<ShellState>().snapshot().active_tab;
                let _ = change_tab(&app_handle, TabAction::Close { id });
                return true;
            }
            if mods.is_empty() && key == keys::Escape {
                let shell_state = app_handle.state::<ShellState>();
                let snap = shell_state.snapshot();
                if snap.active_overlay.is_some() || snap.tools_visible {
                    dismiss_active_overlay_or_tools(&app_handle, &shell_state);
                    return true;
                }
                return false;
            }
            false
        }
    });
    let app_handle = app.clone();
    controller.connect_key_released({
        let last_super_tap = Rc::clone(&last_super_tap);
        let super_pressed = Rc::clone(&super_pressed);
        move |_, keyval, _keycode, _| {
            if matches!(Key::from(keyval), keys::Super_L | keys::Super_R)
                && super_pressed.replace(false)
            {
                if last_super_tap
                    .take()
                    .is_some_and(|tap| tap.elapsed() <= SUPER_DOUBLE_TAP)
                {
                    toggle_tools(&app_handle);
                } else {
                    last_super_tap.set(Some(Instant::now()));
                }
            }
        }
    });
    gtk_window.connect_focus_out_event(move |_, _| {
        super_pressed.set(false);
        last_super_tap.set(None);
        last_slash_tap.set(None);
        glib::Propagation::Proceed
    });
    // Keep the capture controller alive for the native window's lifetime.
    gtk_window.connect_destroy(move |_| controller.reset());
}

#[tauri::command]
fn get_shell_state(
    webview: Webview,
    state: State<'_, ShellState>,
) -> Result<ShellSnapshot, String> {
    ensure_trusted_shell(webview.label())?;
    Ok(state.snapshot())
}

#[tauri::command]
fn toggle_overlay(
    overlay: ActiveOverlay,
    webview: Webview,
    app: AppHandle,
    state: State<'_, ShellState>,
) -> Result<ShellSnapshot, String> {
    ensure_trusted_shell(webview.label())?;
    let current = state.snapshot().active_overlay;
    let next = compute_toggled_overlay(current, overlay);
    if next == Some(ActiveOverlay::Downloads) {
        let mut inner = state.inner.lock().expect("shell state lock poisoned");
        inner.downloads.prune_older_than_retention(now_epoch_ms());
        inner.downloads.refresh_file_existence();
    }
    Ok(apply_overlay_selection(&app, &state, next, next.is_some()))
}

#[tauri::command]
fn toggle_sidebar(
    webview: Webview,
    app: AppHandle,
    state: State<'_, ShellState>,
) -> Result<ShellSnapshot, String> {
    toggle_overlay(ActiveOverlay::Sidebar, webview, app, state)
}

#[tauri::command]
fn set_sidebar_open(
    open: bool,
    webview: Webview,
    app: AppHandle,
    state: State<'_, ShellState>,
) -> Result<ShellSnapshot, String> {
    ensure_trusted_shell(webview.label())?;
    let next = if open {
        Some(ActiveOverlay::Sidebar)
    } else if state.snapshot().active_overlay == Some(ActiveOverlay::Sidebar) {
        None
    } else {
        state.snapshot().active_overlay
    };
    Ok(apply_overlay_selection(&app, &state, next, open))
}

#[tauri::command]
fn sidebar_transition_finished(
    webview: Webview,
    app: AppHandle,
    state: State<'_, ShellState>,
) -> Result<ShellSnapshot, String> {
    ensure_trusted_shell(webview.label())?;

    let (changed, snapshot) = {
        let mut inner = state.inner.lock().expect("shell state lock poisoned");
        if !inner.snapshot.sidebar_open && inner.snapshot.sidebar_surface_visible {
            inner.snapshot.sidebar_surface_visible = false;
            inner.snapshot.revision += 1;
            (true, inner.snapshot.clone())
        } else {
            (false, inner.snapshot.clone())
        }
    };

    if changed {
        let chrome_surface = chrome_surface_bounds(&snapshot);
        let _ = apply_webview_bounds(&app, TOPBAR_WEBVIEW_LABEL, chrome_surface);
        sync_chrome_input_from_state(&app);
        #[cfg(target_os = "linux")]
        backdrop::notify_state_changed(&app);
        emit_shell_state(&app, &snapshot);
    }

    Ok(snapshot)
}

#[tauri::command]
fn popup_transition_finished(
    webview: Webview,
    app: AppHandle,
    state: State<'_, ShellState>,
) -> Result<ShellSnapshot, String> {
    ensure_trusted_shell(webview.label())?;

    let (changed, snapshot) = {
        let mut inner = state.inner.lock().expect("shell state lock poisoned");
        if inner.snapshot.active_popup.is_none() && inner.snapshot.popup_surface_visible {
            inner.snapshot.popup_surface_visible = false;
            inner.snapshot.revision += 1;
            (true, inner.snapshot.clone())
        } else {
            (false, inner.snapshot.clone())
        }
    };

    if changed {
        let chrome_surface = chrome_surface_bounds(&snapshot);
        let _ = apply_webview_bounds(&app, TOPBAR_WEBVIEW_LABEL, chrome_surface);
        sync_chrome_input_from_state(&app);
        #[cfg(target_os = "linux")]
        backdrop::notify_state_changed(&app);
        emit_shell_state(&app, &snapshot);
    }

    Ok(snapshot)
}

#[tauri::command]
fn tools_transition_finished(
    webview: Webview,
    app: AppHandle,
    state: State<'_, ShellState>,
) -> Result<ShellSnapshot, String> {
    ensure_trusted_shell(webview.label())?;

    let (changed, snapshot) = {
        let mut inner = state.inner.lock().expect("shell state lock poisoned");
        if !inner.snapshot.tools_visible && inner.snapshot.tools_surface_visible {
            inner.snapshot.tools_surface_visible = false;
            inner.snapshot.revision += 1;
            (true, inner.snapshot.clone())
        } else {
            (false, inner.snapshot.clone())
        }
    };

    if changed {
        let chrome_surface = chrome_surface_bounds(&snapshot);
        let _ = apply_webview_bounds(&app, TOPBAR_WEBVIEW_LABEL, chrome_surface);
        sync_chrome_input_from_state(&app);
        #[cfg(target_os = "linux")]
        backdrop::notify_state_changed(&app);
        emit_shell_state(&app, &snapshot);
    }

    Ok(snapshot)
}

#[tauri::command]
fn dismiss_active_overlay(
    webview: Webview,
    app: AppHandle,
    state: State<'_, ShellState>,
) -> Result<ShellSnapshot, String> {
    ensure_trusted_shell(webview.label())?;
    Ok(dismiss_active_overlay_or_tools(&app, &state))
}

#[tauri::command]
fn dismiss_popup_outside(
    webview: Webview,
    app: AppHandle,
    state: State<'_, ShellState>,
) -> Result<ShellSnapshot, String> {
    ensure_trusted_shell(webview.label())?;
    if state.snapshot().active_popup.is_some() {
        return Ok(apply_overlay_selection(&app, &state, None, false));
    }
    Ok(state.snapshot())
}

#[tauri::command]
fn dismiss_tools_outside(
    webview: Webview,
    app: AppHandle,
    state: State<'_, ShellState>,
) -> Result<ShellSnapshot, String> {
    ensure_trusted_shell(webview.label())?;
    Ok(dismiss_tools_and_overlays(&app, &state))
}

#[tauri::command]
fn navigate_address(
    input: String,
    webview: Webview,
    app: AppHandle,
    state: State<'_, ShellState>,
) -> Result<ShellSnapshot, String> {
    ensure_trusted_shell(webview.label())?;

    let (provider, active_id, bounds, viewport) = {
        let inner = state.inner.lock().expect("shell state lock poisoned");
        (
            inner.snapshot.navigation.search_provider,
            inner.snapshot.active_tab,
            inner.snapshot.content_rect,
            inner.snapshot.viewport,
        )
    };
    let resolved = parse_address_bar_input(&input, provider).map_err(|err| err.to_string())?;
    let target_url = resolved.url().clone();

    let has_tauri_webview = app.get_webview(&content_label(active_id)).is_some();
    let is_existing_navigated = {
        let inner = state.inner.lock().expect("shell state lock poisoned");
        inner.navigated_tabs.contains(&active_id)
    };

    if has_tauri_webview {
        let existing = app
            .get_webview(&content_label(active_id))
            .ok_or("tab is unavailable")?;
        existing
            .navigate(target_url.clone())
            .map_err(|err| format!("failed to navigate content webview: {err}"))?;
        sync_content_host(&app, true, viewport);
        existing.show().map_err(|err| err.to_string())?;
        let _ = existing.set_focus();
    } else if cfg!(target_os = "linux") && is_existing_navigated {
        #[cfg(target_os = "linux")]
        {
            let url_str = target_url.to_string();
            sync_content_host(&app, true, viewport);
            with_linux_content_tab(&app, active_id, move |wv| {
                use gtk::prelude::WidgetExt;
                use webkit2gtk::WebViewExt;
                wv.load_uri(&url_str);
                wv.show();
                wv.grab_focus();
            });
        }
    } else {
        let content = create_content_view(
            &app,
            active_id,
            target_url.clone(),
            &state.profile_dir,
            bounds,
            true,
        )?;
        let _ = content.set_focus();
    }

    let snapshot = sync_shell_after_mutation(&app, &state, |inner| {
        inner.navigated_tabs.insert(active_id);
        inner.tab_pages.insert(active_id, ShellPage::Web);
        if inner.snapshot.active_popup.is_some() || inner.snapshot.sidebar_open {
            inner.snapshot.active_overlay = None;
        }
        inner.snapshot.navigation.url = target_url.to_string();
        inner.snapshot.navigation.is_loading = true;
        inner.snapshot.navigation.load_progress = 0.08;
        inner.snapshot.navigation.security = classify_url_security(target_url.as_str());
        inner.snapshot.navigation.error_summary = None;
    });

    Ok(snapshot)
}

#[tauri::command]
fn navigate_back(
    webview: Webview,
    app: AppHandle,
    state: State<'_, ShellState>,
) -> Result<ShellSnapshot, String> {
    ensure_trusted_shell(webview.label())?;
    let snap = state.snapshot();
    if snap.active_page.is_internal() {
        return Ok(snap);
    }

    #[cfg(target_os = "linux")]
    with_linux_content_tab(&app, snap.active_tab, |wv| {
        use webkit2gtk::WebViewExt;
        if wv.can_go_back() {
            wv.go_back();
        }
    });

    Ok(state.snapshot())
}

#[tauri::command]
fn navigate_forward(
    webview: Webview,
    app: AppHandle,
    state: State<'_, ShellState>,
) -> Result<ShellSnapshot, String> {
    ensure_trusted_shell(webview.label())?;
    let snap = state.snapshot();
    if snap.active_page.is_internal() {
        return Ok(snap);
    }

    #[cfg(target_os = "linux")]
    with_linux_content_tab(&app, snap.active_tab, |wv| {
        use webkit2gtk::WebViewExt;
        if wv.can_go_forward() {
            wv.go_forward();
        }
    });

    Ok(state.snapshot())
}

#[tauri::command]
fn reload_or_stop(
    webview: Webview,
    app: AppHandle,
    state: State<'_, ShellState>,
) -> Result<ShellSnapshot, String> {
    ensure_trusted_shell(webview.label())?;
    let snap = state.snapshot();
    if snap.active_page.is_internal() {
        return Ok(snap);
    }

    #[cfg(target_os = "linux")]
    {
        let tab_id = snap.active_tab;
        let app_handle = app.clone();
        with_linux_content_tab(&app, tab_id, move |wv| {
            use webkit2gtk::WebViewExt;
            if wv.is_loading() {
                wv.stop_loading();
                update_tab_navigation(&app_handle, tab_id, |nav| {
                    nav.is_loading = false;
                    nav.load_progress = 0.0;
                });
            } else {
                wv.reload();
            }
        });
    }

    Ok(state.snapshot())
}

#[tauri::command]
fn focus_content(
    webview: Webview,
    app: AppHandle,
    state: State<'_, ShellState>,
) -> Result<ShellSnapshot, String> {
    ensure_trusted_shell(webview.label())?;
    let snap = state.snapshot();
    if snap.active_page.is_internal() {
        return Ok(snap);
    }
    if let Some(content) = active_content(&app) {
        let _ = content.set_focus();
    } else {
        #[cfg(target_os = "linux")]
        with_linux_content_tab(&app, snap.active_tab, |wv| {
            use gtk::prelude::WidgetExt;
            wv.grab_focus();
        });
    }
    Ok(state.snapshot())
}

#[tauri::command]
fn cancel_download(
    id: u64,
    webview: Webview,
    app: AppHandle,
    state: State<'_, ShellState>,
) -> Result<ShellSnapshot, String> {
    ensure_trusted_shell(webview.label())?;

    #[cfg(target_os = "linux")]
    {
        use webkit2gtk::DownloadExt;
        let _ = app.run_on_main_thread(move || {
            ACTIVE_DOWNLOADS.with(|map| {
                if let Some(dl) = map.borrow_mut().remove(&id) {
                    dl.cancel();
                }
            });
        });
    }

    let snapshot = sync_shell_after_mutation(&app, &state, |inner| {
        inner.downloads.mark_cancelled(id);
        let _ = inner.downloads.save_to_path(&state.downloads_path);
    });
    Ok(snapshot)
}

#[tauri::command]
fn clear_finished_downloads(
    webview: Webview,
    app: AppHandle,
    state: State<'_, ShellState>,
) -> Result<ShellSnapshot, String> {
    ensure_trusted_shell(webview.label())?;

    let snapshot = sync_shell_after_mutation(&app, &state, |inner| {
        inner.downloads.clear_finished();
        let _ = inner.downloads.save_to_path(&state.downloads_path);
    });
    Ok(snapshot)
}

#[tauri::command]
fn remove_download(
    id: u64,
    webview: Webview,
    app: AppHandle,
    state: State<'_, ShellState>,
) -> Result<ShellSnapshot, String> {
    ensure_trusted_shell(webview.label())?;

    let snapshot = sync_shell_after_mutation(&app, &state, |inner| {
        if inner.downloads.remove(id) {
            let _ = inner.downloads.save_to_path(&state.downloads_path);
        }
    });
    Ok(snapshot)
}

fn is_pdf_path(path: &Path) -> bool {
    path.extension()
        .and_then(|ext| ext.to_str())
        .is_some_and(|ext| ext.eq_ignore_ascii_case("pdf"))
}

fn parse_pdfinfo_pages(stdout: &str) -> Option<u32> {
    for line in stdout.lines() {
        if let Some(rest) = line.strip_prefix("Pages:")
            && let Ok(count) = rest.trim().parse::<u32>()
            && count > 0
        {
            return Some(count);
        }
    }
    None
}

fn probe_pdf_page_count(path: &Path) -> u32 {
    let Ok(output) = Command::new("pdfinfo").arg(path).output() else {
        return 1;
    };
    if !output.status.success() {
        return 1;
    }
    let stdout = String::from_utf8_lossy(&output.stdout);
    parse_pdfinfo_pages(&stdout).unwrap_or(1)
}

fn open_path_with_os_app(path: &Path) -> Result<(), String> {
    if !path.exists() {
        return Err("File no longer exists on disk".to_string());
    }
    let gio_attempt = Command::new("gio")
        .arg("open")
        .arg(path)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn();
    if gio_attempt.is_ok() {
        return Ok(());
    }
    Command::new("xdg-open")
        .arg(path)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
        .map(|_| ())
        .map_err(|err| format!("failed to launch system handler: {err}"))
}

fn open_pdf_in_tab(
    app: &AppHandle,
    state: &ShellState,
    path: &Path,
) -> Result<ShellSnapshot, String> {
    if !path.is_file() {
        return Err("PDF file no longer exists on disk".to_string());
    }
    let canonical = fs::canonicalize(path).unwrap_or_else(|_| path.to_path_buf());
    let path_str = canonical.to_string_lossy().to_string();
    let filename = canonical
        .file_name()
        .and_then(|n| n.to_str())
        .unwrap_or("Document.pdf")
        .to_string();
    let page_count = probe_pdf_page_count(&canonical);

    let existing_tab = {
        let inner = state.inner.lock().expect("shell state lock poisoned");
        inner
            .tab_pages
            .iter()
            .find_map(|(&tab_id, page)| match page {
                ShellPage::PdfViewer { path: p, .. } if p == &path_str => Some(tab_id),
                _ => None,
            })
    };

    let target_id = if let Some(tab_id) = existing_tab {
        tab_id
    } else {
        create_tab_with_page(
            state,
            ShellPage::PdfViewer {
                path: path_str,
                filename,
                page_count,
            },
        )
    };

    {
        let mut inner = state.inner.lock().expect("shell state lock poisoned");
        inner.tools_requested = false;
        inner.snapshot.active_overlay = None;
    }

    if state.snapshot().active_tab == target_id {
        Ok(sync_shell_after_mutation(app, state, |_| {}))
    } else {
        activate_tab(app, state, target_id)
    }
}

#[tauri::command]
fn open_downloads_tab(
    webview: Webview,
    app: AppHandle,
    state: State<'_, ShellState>,
) -> Result<ShellSnapshot, String> {
    ensure_trusted_shell(webview.label())?;

    let existing_tab = {
        let mut inner = state.inner.lock().expect("shell state lock poisoned");
        inner.downloads.prune_older_than_retention(now_epoch_ms());
        inner.downloads.refresh_file_existence();
        inner.tools_requested = false;
        inner.snapshot.active_overlay = None;
        inner
            .tab_pages
            .iter()
            .find_map(|(&tab_id, page)| matches!(page, ShellPage::Downloads).then_some(tab_id))
    };

    let target_id = match existing_tab {
        Some(tab_id) => tab_id,
        None => create_tab_with_page(&state, ShellPage::Downloads),
    };

    if state.snapshot().active_tab == target_id {
        Ok(sync_shell_after_mutation(&app, &state, |_| {}))
    } else {
        activate_tab(&app, &state, target_id)
    }
}

#[tauri::command]
fn open_download(
    id: u64,
    webview: Webview,
    app: AppHandle,
    state: State<'_, ShellState>,
) -> Result<ShellSnapshot, String> {
    ensure_trusted_shell(webview.label())?;

    let destination = {
        let inner = state.inner.lock().expect("shell state lock poisoned");
        inner
            .downloads
            .find(id)
            .and_then(|item| item.destination.clone())
    };
    let Some(dest_str) = destination else {
        return Err("Download has no local file path".to_string());
    };
    let path = PathBuf::from(&dest_str);
    if !path.exists() {
        let _ = sync_shell_after_mutation(&app, &state, |inner| {
            inner.downloads.set_file_exists(id, false);
            let _ = inner.downloads.save_to_path(&state.downloads_path);
        });
        return Err("File was moved or deleted".to_string());
    }

    if is_pdf_path(&path) {
        return open_pdf_in_tab(&app, &state, &path);
    }

    open_path_with_os_app(&path)?;
    Ok(sync_shell_after_mutation(&app, &state, |inner| {
        inner.snapshot.active_overlay = None;
        inner.tools_requested = false;
    }))
}

#[tauri::command]
fn open_download_externally(
    path: String,
    webview: Webview,
    state: State<'_, ShellState>,
) -> Result<(), String> {
    ensure_trusted_shell(webview.label())?;
    let target = PathBuf::from(&path);
    let allowed = {
        let inner = state.inner.lock().expect("shell state lock poisoned");
        inner.downloads.has_destination(&target)
            || inner.tab_pages.values().any(|page| match page {
                ShellPage::PdfViewer { path: p, .. } => Path::new(p) == target,
                _ => false,
            })
    };
    if !allowed {
        return Err("requested path is not an authorized downloaded document".to_string());
    }
    open_path_with_os_app(&target)
}

#[tauri::command]
fn show_download_in_folder(
    id: u64,
    webview: Webview,
    app: AppHandle,
    state: State<'_, ShellState>,
) -> Result<ShellSnapshot, String> {
    ensure_trusted_shell(webview.label())?;

    let destination = {
        let inner = state.inner.lock().expect("shell state lock poisoned");
        inner
            .downloads
            .find(id)
            .and_then(|item| item.destination.clone())
    };
    let Some(dest_str) = destination else {
        return Err("Download has no local file path".to_string());
    };
    let path = PathBuf::from(&dest_str);
    if !path.exists() {
        let _ = sync_shell_after_mutation(&app, &state, |inner| {
            inner.downloads.set_file_exists(id, false);
            let _ = inner.downloads.save_to_path(&state.downloads_path);
        });
        return Err("File was moved or deleted".to_string());
    }

    if let Ok(file_url) = Url::from_file_path(&path) {
        let arg = format!("['{}']", file_url.as_str().replace('\'', "\\'"));
        let dbus = Command::new("gdbus")
            .args([
                "call",
                "--session",
                "--dest",
                "org.freedesktop.FileManager1",
                "--object-path",
                "/org/freedesktop/FileManager1",
                "--method",
                "org.freedesktop.FileManager1.ShowItems",
                &arg,
                "",
            ])
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .status();
        if dbus.is_ok_and(|s| s.success()) {
            return Ok(state.snapshot());
        }
    }

    let parent = path.parent().unwrap_or(path.as_path());
    open_path_with_os_app(parent)?;
    Ok(state.snapshot())
}

#[tauri::command]
async fn render_pdf_page(
    path: String,
    page: u32,
    dpi: u32,
    webview: Webview,
    state: State<'_, ShellState>,
) -> Result<tauri::ipc::Response, String> {
    ensure_trusted_shell(webview.label())?;

    let target = PathBuf::from(&path);
    let allowed = {
        let inner = state.inner.lock().expect("shell state lock poisoned");
        inner.downloads.has_destination(&target)
            || inner.tab_pages.values().any(|p| match p {
                ShellPage::PdfViewer { path: open_p, .. } => Path::new(open_p) == target,
                _ => false,
            })
    };
    if !allowed || !is_pdf_path(&target) || !target.is_file() {
        return Err("PDF document is unavailable".to_string());
    }

    let safe_page = page.max(1);
    let safe_dpi = dpi.clamp(72, 240);

    let png_bytes = tauri::async_runtime::spawn_blocking(move || -> Result<Vec<u8>, String> {
        let output = Command::new("pdftoppm")
            .args([
                "-png",
                "-r",
                &safe_dpi.to_string(),
                "-f",
                &safe_page.to_string(),
                "-l",
                &safe_page.to_string(),
                "-singlefile",
            ])
            .arg(&target)
            .output()
            .map_err(|err| format!("pdftoppm failed to launch: {err}"))?;

        if !output.status.success() || output.stdout.is_empty() {
            let stderr = String::from_utf8_lossy(&output.stderr);
            return Err(format!("failed to render PDF page {safe_page}: {stderr}"));
        }
        Ok(output.stdout)
    })
    .await
    .map_err(|err| format!("PDF render worker failed: {err}"))??;

    Ok(tauri::ipc::Response::new(png_bytes))
}

#[derive(Debug, Default, PartialEq, Eq)]
struct StartupArgs {
    window_side: Option<DetachSide>,
    open_downloads: bool,
    open_pdf: Option<PathBuf>,
    url: Option<Url>,
}

fn parse_startup_args<I, S>(args: I) -> StartupArgs
where
    I: IntoIterator<Item = S>,
    S: AsRef<str>,
{
    let mut parsed = StartupArgs::default();
    for raw in args {
        let arg = raw.as_ref();
        if let Some(side) = arg.strip_prefix("--window-side=") {
            parsed.window_side = match side {
                "left" => Some(DetachSide::Left),
                "right" => Some(DetachSide::Right),
                _ => parsed.window_side,
            };
        } else if arg == "--open-downloads" {
            parsed.open_downloads = true;
        } else if let Some(pdf_path) = arg.strip_prefix("--open-pdf=") {
            if !pdf_path.is_empty() {
                parsed.open_pdf = Some(PathBuf::from(pdf_path));
            }
        } else if parsed.url.is_none()
            && let Ok(url) = Url::parse(arg)
            && is_allowed_content_navigation(&url)
        {
            parsed.url = Some(url);
        }
    }
    parsed
}

fn apply_window_side_placement(window: &tauri::Window, side: DetachSide) {
    let monitor = window
        .current_monitor()
        .ok()
        .flatten()
        .or_else(|| window.primary_monitor().ok().flatten());
    let Some(monitor) = monitor else {
        return;
    };
    let pos = monitor.position();
    let size = monitor.size();
    let half_w = (size.width / 2).max(MIN_WINDOW_WIDTH as u32);
    let target_x = match side {
        DetachSide::Left => pos.x,
        DetachSide::Right => pos.x + (size.width as i32 - half_w as i32).max(0),
    };
    let _ = window.set_size(PhysicalSize::new(half_w, size.height));
    let _ = window.set_position(PhysicalPosition::new(target_x, pos.y));
}

#[cfg_attr(mobile, tauri::mobile_entry_point)]
pub fn run() {
    tauri::Builder::default()
        .setup(|app| {
            let app_data_dir = app
                .path()
                .app_data_dir()
                .map_err(|err| format!("failed to resolve app data dir: {err}"))?;
            let profile_dir = app_data_dir.join("profiles").join("default");
            fs::create_dir_all(&profile_dir)?;
            let downloads_path = app_data_dir.join("downloads.json");
            let loaded_downloads = DownloadStore::load_from_path(&downloads_path);
            let initial_downloads = loaded_downloads.items();
            let initial_has_active = loaded_downloads.has_active();
            let initial_agg_progress = loaded_downloads.aggregate_progress();

            let startup = parse_startup_args(env::args().skip(1));

            let fixture_server = LoopbackFixtureServer::start()?;
            let wallpaper_count = fixture_server.wallpaper_count();
            let home_url = format!("{}new-tab", fixture_server.url());

            let initial_viewport = ViewportMetrics {
                width: INITIAL_WINDOW_WIDTH,
                height: INITIAL_WINDOW_HEIGHT,
                scale_factor: 1.0,
            };
            let initial_topbar =
                compute_topbar_rect(initial_viewport.width, initial_viewport.height, false);
            let initial_content =
                compute_content_rect(initial_viewport.width, initial_viewport.height);
            let initial_sidebar =
                compute_sidebar_rect(initial_viewport.width, initial_viewport.height);
            let initial_popup = compute_popup_rect(
                initial_viewport.width,
                initial_viewport.height,
                ActiveOverlay::Menu,
            );

            let (initial_page, initial_tab_title) = if startup.open_downloads {
                (ShellPage::Downloads, "Downloads".to_string())
            } else if let Some(ref pdf_path) = startup.open_pdf
                && pdf_path.is_file()
                && is_pdf_path(pdf_path)
            {
                let canonical = fs::canonicalize(pdf_path).unwrap_or_else(|_| pdf_path.clone());
                let filename = canonical
                    .file_name()
                    .and_then(|n| n.to_str())
                    .unwrap_or("Document.pdf")
                    .to_string();
                let page_count = probe_pdf_page_count(&canonical);
                (
                    ShellPage::PdfViewer {
                        path: canonical.to_string_lossy().to_string(),
                        filename: filename.clone(),
                        page_count,
                    },
                    filename,
                )
            } else {
                (ShellPage::NewTab, "New tab".to_string())
            };

            let mut initial_tab_pages = HashMap::new();
            initial_tab_pages.insert(0, initial_page.clone());

            app.manage(ShellState {
                fixture_server,
                home_url,
                profile_dir,
                downloads_path,
                inner: Mutex::new(ShellInner {
                    snapshot: ShellSnapshot {
                        revision: 0,
                        tools_visible: false,
                        tools_surface_visible: false,
                        active_tab: 0,
                        is_new_tab: matches!(initial_page, ShellPage::NewTab),
                        active_page: initial_page.clone(),
                        tabs: vec![TabSummary {
                            id: 0,
                            title: initial_tab_title,
                            page_kind: initial_page.kind_str().to_string(),
                        }],
                        active_overlay: None,
                        sidebar_open: false,
                        sidebar_surface_visible: false,
                        active_popup: None,
                        popup_surface_visible: false,
                        viewport: initial_viewport,
                        topbar_rect: initial_topbar,
                        content_rect: initial_content,
                        sidebar_rect: initial_sidebar,
                        popup_rect: initial_popup,
                        navigation: new_tab_navigation(),
                        downloads: initial_downloads,
                        has_active_download: initial_has_active,
                        aggregate_download_progress: initial_agg_progress,
                        wallpaper_count,
                    },
                    tools_requested: false,
                    next_tab_id: 1,
                    navigated_tabs: HashSet::new(),
                    tab_pages: initial_tab_pages,
                    background_navigation: HashMap::new(),
                    chrome_rects: Vec::new(),
                    downloads: loaded_downloads,
                }),
            });

            let window = WindowBuilder::new(app, MAIN_WINDOW_LABEL)
                .title("Nimble")
                .theme(Some(tauri::Theme::Dark))
                .inner_size(INITIAL_WINDOW_WIDTH, INITIAL_WINDOW_HEIGHT)
                .min_inner_size(MIN_WINDOW_WIDTH, MIN_WINDOW_HEIGHT)
                .resizable(true)
                .decorations(false)
                .visible(false)
                .background_color(tauri::window::Color(31, 31, 35, 255))
                .build()?;

            if let Some(icon) = app.default_window_icon() {
                let _ = window.set_icon(icon.clone());
            }

            if let Some(side) = startup.window_side {
                apply_window_side_placement(&window, side);
            }

            #[cfg(target_os = "linux")]
            {
                attach_window_shortcuts(app.handle(), &window);
            }

            // Single unified trusted shell webview (hosts tab strip, floating controls, sidebar,
            // anchored popups, and internal shell stages — saving 2-3 WebKit processes).
            let topbar_builder =
                WebviewBuilder::new(TOPBAR_WEBVIEW_LABEL, WebviewUrl::App("index.html".into()))
                    .transparent(true)
                    .on_navigation(|url| is_allowed_shell_navigation(url, cfg!(debug_assertions)));

            let chrome_surface = {
                let state = app.state::<ShellState>();
                chrome_surface_bounds(&state.snapshot())
            };
            let topbar = window.add_child(
                topbar_builder,
                LogicalPosition::new(chrome_surface.x, chrome_surface.y),
                LogicalSize::new(chrome_surface.width, chrome_surface.height),
            )?;

            #[cfg(target_os = "linux")]
            {
                init_linux_shell_layers(app.handle(), &topbar, initial_viewport);
            }

            let window_for_events = window.clone();
            let app_handle_for_events = app.handle().clone();
            window.on_window_event(move |event| {
                let updated_metrics = match event {
                    WindowEvent::Resized(size) => {
                        let scale = window_for_events.scale_factor().unwrap_or(1.0);
                        Some(physical_to_logical(size.width, size.height, scale))
                    }
                    WindowEvent::ScaleFactorChanged {
                        scale_factor,
                        new_inner_size,
                        ..
                    } => Some(physical_to_logical(
                        new_inner_size.width,
                        new_inner_size.height,
                        *scale_factor,
                    )),
                    _ => None,
                };

                if let Some(metrics) = updated_metrics {
                    let state = app_handle_for_events.state::<ShellState>();
                    let snapshot = {
                        let mut inner = state.inner.lock().expect("shell state lock poisoned");
                        inner.snapshot.viewport = metrics;
                        recompute_layout_and_visibility(&mut inner, &state.home_url);
                        inner.snapshot.clone()
                    };
                    apply_all_bounds(&app_handle_for_events, &snapshot);
                    emit_shell_state(&app_handle_for_events, &snapshot);
                    #[cfg(target_os = "linux")]
                    backdrop::notify_state_changed(&app_handle_for_events);
                }
            });

            if let (Ok(size), Ok(scale)) = (window.inner_size(), window.scale_factor()) {
                let metrics = physical_to_logical(size.width, size.height, scale);
                let state = app.state::<ShellState>();
                let snapshot = {
                    let mut inner = state.inner.lock().expect("shell state lock poisoned");
                    inner.snapshot.viewport = metrics;
                    recompute_layout_and_visibility(&mut inner, &state.home_url);
                    inner.snapshot.clone()
                };
                apply_all_bounds(app.handle(), &snapshot);
            }

            window.show()?;
            let _ = topbar.set_focus();

            // Support optional startup URL argument (e.g. `nimble https://example.com`).
            if let Some(url) = startup.url {
                let state = app.state::<ShellState>();
                let bounds = state.snapshot().content_rect;
                if create_content_view(
                    app.handle(),
                    0,
                    url.clone(),
                    &state.profile_dir,
                    bounds,
                    true,
                )
                .is_ok()
                {
                    sync_shell_after_mutation(app.handle(), &state, |inner| {
                        inner.navigated_tabs.insert(0);
                        inner.tab_pages.insert(0, ShellPage::Web);
                        inner.snapshot.navigation.url = url.to_string();
                        inner.snapshot.navigation.is_loading = true;
                        inner.snapshot.navigation.load_progress = 0.08;
                        inner.snapshot.navigation.security = classify_url_security(url.as_str());
                    });
                }
            }

            Ok(())
        })
        .invoke_handler(tauri::generate_handler![
            get_shell_state,
            get_wallpaper,
            toggle_overlay,
            toggle_sidebar,
            set_sidebar_open,
            sidebar_transition_finished,
            popup_transition_finished,
            tools_transition_finished,
            tab_action,
            set_chrome_input_region,
            window_action,
            dismiss_active_overlay,
            dismiss_popup_outside,
            dismiss_tools_outside,
            navigate_address,
            navigate_back,
            navigate_forward,
            reload_or_stop,
            focus_content,
            cancel_download,
            clear_finished_downloads,
            remove_download,
            open_download,
            open_download_externally,
            show_download_in_folder,
            open_downloads_tab,
            render_pdf_page
        ])
        .run(tauri::generate_context!())
        .expect("error while running Nimble");
}

#[cfg(test)]
mod tests {
    use super::*;

    fn test_shell_inner() -> ShellInner {
        let viewport = ViewportMetrics {
            width: INITIAL_WINDOW_WIDTH,
            height: INITIAL_WINDOW_HEIGHT,
            scale_factor: 1.0,
        };
        let mut tab_pages = HashMap::new();
        tab_pages.insert(0, ShellPage::NewTab);
        ShellInner {
            snapshot: ShellSnapshot {
                revision: 0,
                tools_visible: false,
                tools_surface_visible: false,
                active_tab: 0,
                is_new_tab: true,
                active_page: ShellPage::NewTab,
                tabs: vec![TabSummary {
                    id: 0,
                    title: "New tab".to_string(),
                    page_kind: "new-tab".to_string(),
                }],
                active_overlay: None,
                sidebar_open: false,
                sidebar_surface_visible: false,
                active_popup: None,
                popup_surface_visible: false,
                viewport,
                topbar_rect: compute_topbar_rect(viewport.width, viewport.height, false),
                content_rect: compute_content_rect(viewport.width, viewport.height),
                sidebar_rect: compute_sidebar_rect(viewport.width, viewport.height),
                popup_rect: compute_popup_rect(
                    viewport.width,
                    viewport.height,
                    ActiveOverlay::Menu,
                ),
                navigation: new_tab_navigation(),
                downloads: Vec::new(),
                has_active_download: false,
                aggregate_download_progress: 0.0,
                wallpaper_count: 0,
            },
            tools_requested: false,
            next_tab_id: 1,
            navigated_tabs: HashSet::new(),
            tab_pages,
            background_navigation: HashMap::new(),
            chrome_rects: Vec::new(),
            downloads: DownloadStore::default(),
        }
    }

    #[test]
    fn recognizes_home_wallpaper_url_with_or_without_trailing_slash() {
        let home = "http://127.0.0.1:41234/";
        assert!(is_home_url(home, ""));
        assert!(is_home_url(home, home));
        assert!(is_home_url(home, "http://127.0.0.1:41234"));
        assert!(!is_home_url(home, "https://www.youtube.com/"));
        assert!(!is_home_url(home, "http://localhost:5173/"));
    }

    #[test]
    fn reorders_tabs_clamping_target_index() {
        let mut tabs = vec![
            TabSummary {
                id: 10,
                title: "A".to_string(),
                page_kind: "web".to_string(),
            },
            TabSummary {
                id: 20,
                title: "B".to_string(),
                page_kind: "web".to_string(),
            },
            TabSummary {
                id: 30,
                title: "C".to_string(),
                page_kind: "web".to_string(),
            },
        ];

        assert!(reorder_tabs(&mut tabs, 10, 2));
        assert_eq!(
            tabs.iter().map(|t| t.id).collect::<Vec<_>>(),
            vec![20, 30, 10]
        );
        assert!(reorder_tabs(&mut tabs, 10, 0));
        assert_eq!(
            tabs.iter().map(|t| t.id).collect::<Vec<_>>(),
            vec![10, 20, 30]
        );
        assert!(!reorder_tabs(&mut tabs, 10, 0));
        assert!(reorder_tabs(&mut tabs, 20, 99));
        assert_eq!(
            tabs.iter().map(|t| t.id).collect::<Vec<_>>(),
            vec![10, 30, 20]
        );
    }

    #[test]
    fn parses_startup_args_for_detached_windows_and_internal_pages() {
        let parsed = parse_startup_args(["--window-side=left", "https://example.com/docs"]);
        assert_eq!(parsed.window_side, Some(DetachSide::Left));
        assert_eq!(
            parsed.url.as_ref().map(Url::as_str),
            Some("https://example.com/docs")
        );
        assert!(!parsed.open_downloads);

        let dl = parse_startup_args(["--window-side=right", "--open-downloads"]);
        assert_eq!(dl.window_side, Some(DetachSide::Right));
        assert!(dl.open_downloads);

        let pdf = parse_startup_args(["--open-pdf=/tmp/report.pdf"]);
        assert_eq!(pdf.open_pdf, Some(PathBuf::from("/tmp/report.pdf")));

        assert_eq!(
            parse_pdfinfo_pages("Title: Sample\nPages:          14\n"),
            Some(14)
        );
        assert_eq!(parse_pdfinfo_pages("Pages: 0\n"), None);
    }

    #[test]
    fn layout_plan_tracks_new_tab_tools_and_outside_dismissal_transitions() {
        let mut inner = test_shell_inner();
        let home = "http://127.0.0.1:41234/new-tab";

        // Opening tools on New Tab flips tools_visible and flags input/backdrop sync.
        inner.tools_requested = true;
        let open_plan = recompute_layout_and_visibility(&mut inner, home);
        assert!(inner.snapshot.tools_visible);
        assert!(inner.snapshot.is_new_tab);
        assert!(open_plan.input_region_changed);

        // Navigating marks tab 0 as navigated (website tab) and updates title/new-tab flag.
        inner.navigated_tabs.insert(0);
        inner.tab_pages.insert(0, ShellPage::Web);
        inner.snapshot.navigation.url = "http://127.0.0.1:5173/".to_string();
        inner.snapshot.navigation.title = "Local App".to_string();
        let nav_plan = recompute_layout_and_visibility(&mut inner, home);
        assert!(!inner.snapshot.is_new_tab);
        assert_eq!(inner.snapshot.active_page, ShellPage::Web);
        assert_eq!(inner.snapshot.tabs[0].title, "Local App");
        assert!(nav_plan.input_region_changed);
        assert!(nav_plan.backdrop_relevant_changed);

        // Outside click dismissal clears both overlay and tools_requested.
        inner.snapshot.active_overlay = Some(ActiveOverlay::Menu);
        recompute_layout_and_visibility(&mut inner, home);
        assert!(inner.snapshot.popup_surface_visible);

        inner.snapshot.active_overlay = None;
        inner.tools_requested = false;
        let dismiss_plan = recompute_layout_and_visibility(&mut inner, home);
        assert!(!inner.snapshot.tools_visible);
        assert!(inner.snapshot.active_overlay.is_none());
        assert!(dismiss_plan.input_region_changed);
        assert!(dismiss_plan.backdrop_relevant_changed);

        // Once close animations settle on a website tab, chrome shrinks to PAGE_TOP (0 overlap).
        inner.snapshot.tools_surface_visible = false;
        inner.snapshot.sidebar_surface_visible = false;
        inner.snapshot.popup_surface_visible = false;
        let compact = chrome_surface_bounds(&inner.snapshot);
        assert_eq!(compact.height, inner.snapshot.content_rect.y);

        // Switching to internal Downloads tab keeps full-viewport shell surface without wallpaper.
        inner.tab_pages.insert(0, ShellPage::Downloads);
        recompute_layout_and_visibility(&mut inner, home);
        assert!(!inner.snapshot.is_new_tab);
        assert_eq!(inner.snapshot.active_page, ShellPage::Downloads);
        assert_eq!(inner.snapshot.tabs[0].title, "Downloads");
        assert_eq!(
            chrome_surface_bounds(&inner.snapshot).height,
            inner.snapshot.viewport.height
        );
    }
}
