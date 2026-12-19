// Until Milestones P1–P3 extract the WebKitGTK/WebView2/WKWebView engine backends,
// Linux-only imports, helpers, and variables inside `lib.rs` are unused on non-Linux
// targets. Keep Linux strictly checked under `-D warnings`.
#![cfg_attr(
    not(target_os = "linux"),
    allow(unused_imports, unused_variables, unused_mut, dead_code)
)]

#[cfg(target_os = "linux")]
mod backdrop;
mod downloads;
mod extensions;
mod fixture;
mod history;
mod inspector;
mod layout;
pub mod navigation;
pub mod passwords;
mod pinned_projects;
pub mod platform;
pub mod preferences;
mod private;
mod qr;
mod quick_sites;
mod security;
mod session;
pub mod shields;
pub mod site_permissions;
pub mod spellcheck;
pub mod storage;
mod suggestions;
pub mod system_integration;
mod tab_actions;
mod tab_drag;
mod tab_layout;
pub mod task_manager;
pub mod uninstall;
mod updater;
mod wallpapers;
mod webapp;
#[cfg(target_os = "linux")]
mod wheel;
#[cfg(target_os = "linux")]
mod workspace_visibility;
mod workspaces;

pub use uninstall::run_standalone_uninstall;

#[cfg(target_os = "linux")]
use std::cell::RefCell;
use std::collections::{HashMap, HashSet};
use std::env;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
#[cfg(target_os = "linux")]
use std::rc::Rc;
use std::sync::{Mutex, OnceLock};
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
use crate::extensions::bettermarks::{
    BETTERMARKS_EXT_ID, BetterMarksShortcutMap, BetterMarksState, BetterMarksStore,
    ImportedJsonFile, SavedBgAsset, matches_shortcut_combo,
};
use crate::fixture::LoopbackFixtureServer;
use crate::history::{HistoryEntry, HistoryStore};
use crate::inspector::{
    DEFAULT_RESPONSIVE_VIEWPORT, InspectorAction, InspectorSnapshot, InspectorWindowState,
    ResponsiveViewport, can_dock_in_content, clamp_preferred_dock_width, compute_inspector_layout,
};
use crate::layout::{
    ActiveOverlay, INITIAL_WINDOW_HEIGHT, INITIAL_WINDOW_WIDTH, LogicalRect, MIN_WINDOW_HEIGHT,
    MIN_WINDOW_WIDTH, ViewportMetrics, compute_content_rect, compute_find_bar_rect_with_top,
    compute_panel_input_rect, compute_popup_rect, compute_sidebar_rect, compute_toolbar_input_rect,
    compute_topbar_rect_for_layout, physical_to_logical, toggle_overlay as compute_toggled_overlay,
};
use crate::navigation::{
    ConnectionSecurity, SearchProvider, classify_url_security, parse_address_bar_input,
};
#[cfg(target_os = "linux")]
use crate::navigation::{render_load_error_html_with_hosts, render_tls_error_html};
use crate::passwords::{PasswordVault, PendingSavePasswordPrompt, SavedLoginSummary};
use crate::pinned_projects::{PinnedProject, PinnedProjectStore};
use crate::preferences::{
    AppearanceMode, BrowserLayout, DEFAULT_ZOOM_PERCENT, DownloadBehavior, StartupPreference,
    UserPreferences, UserPreferencesUpdate, ZoomAction, step_zoom, unique_download_path_excluding,
    zoom_level_from_percent,
};
use crate::qr::{QrDialogState, generate_qr_for_url, suggested_qr_filename};
use crate::quick_sites::{QuickSiteRecord, QuickSiteStore};
pub use crate::security::{
    MAIN_WINDOW_LABEL, browser_window_label, ensure_trusted_shell, ensure_trusted_shell_owner,
    is_primary_browser_window, is_valid_browser_window_label, topbar_label_for_window,
    window_label_for_shell,
};
use crate::security::{
    PopupWindowHints, is_allowed_content_navigation, is_allowed_content_subresource_url,
    is_allowed_external_app_uri, is_allowed_local_file_url, is_allowed_shell_navigation,
    is_browser_viewable_local_file_path, is_http_or_https_url, is_local_plain_text_or_code_path,
    should_open_as_popup_window,
};
use crate::session::{
    ClosedTabStack, PersistedSession, PersistedTab, select_replacement_index_after_close,
};
use crate::shields::{
    ShieldsSnapshot, ShieldsStore, SiteShieldsConfig, SiteShieldsPatch, TabShieldsStats,
    host_from_url,
};
use crate::site_permissions::{
    BrowsingDataSummary, BrowsingDataTimeRange, DeleteBrowsingDataRequest,
    DeleteBrowsingDataResult, PendingPermissionPrompt, PermissionPromptDecision, PermissionState,
    SiteInfoSnapshot, SitePermissionKind, SitePermissions, SitePermissionsEntry,
    SitePermissionsStore, TlsCertificateInfo, extract_pem_sha256_fingerprint, format_dn_summary,
};
use crate::suggestions::{
    AddressSuggestionsResponse, SuggestionTabCandidate, build_address_suggestions,
};
#[cfg(target_os = "linux")]
use crate::tab_actions::{apply_tab_mute, record_committed_url, select_clicked_split_pane};
use crate::tab_drag::{TabDragPayload, TabDropSlot};
use crate::tab_layout::{SplitView, TabUi, rail_width, site_origin};
use crate::task_manager::{
    CpuSampler, TaskManagerSnapshot, TaskManagerTabEntry, collect_process_entries,
};
use crate::wallpapers::{
    WallpaperAction, WallpaperSnapshot, WallpaperStore, WallpaperWindowState,
    bundled_wallpaper_by_index, prepare_custom_upload_from_path, write_file_atomic,
};
use crate::workspaces::{WorkspaceStore, WorkspaceSummary};

#[cfg(test)]
const TAB_SLEEP_TIMEOUT: Duration = Duration::from_secs(2 * 60 * 60);
const MIN_LIVE_WEB_TABS_BEFORE_SLEEP: usize = 8;

const SHELL_STATE_EVENT: &str = "shell:state";
const SHELL_FOCUS_EVENT: &str = "shell:focus";
const SHELL_TRANSLATE_SELECTION_EVENT: &str = "shell:translate-selection";
const SHELL_TOAST_EVENT: &str = "shell:toast";
const SHELL_PDF_ZOOM_EVENT: &str = "shell:pdf-zoom";

#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
struct ShellToastEvent {
    message: String,
}

#[derive(Clone, Debug, Serialize)]
#[serde(tag = "kind", rename_all = "kebab-case")]
enum PdfZoomEvent {
    #[cfg(target_os = "linux")]
    Pinch {
        phase: &'static str,
        scale: f64,
        x: f64,
        y: f64,
    },
    #[cfg(target_os = "linux")]
    Wheel {
        #[serde(rename = "deltaY")]
        delta_y: f64,
        x: f64,
        y: f64,
    },
    Step {
        action: ZoomAction,
        #[serde(skip_serializing_if = "Option::is_none")]
        x: Option<f64>,
        #[serde(skip_serializing_if = "Option::is_none")]
        y: Option<f64>,
    },
}

const SMOOTH_ZOOM_THRESHOLD: f64 = 0.55;
const SMOOTH_ZOOM_COOLDOWN: Duration = Duration::from_millis(120);
const SMOOTH_ZOOM_IDLE_RESET: Duration = Duration::from_millis(220);

#[cfg_attr(not(target_os = "linux"), allow(dead_code))]
const PINCH_MIN_SCALE: f64 = 0.25;
#[cfg_attr(not(target_os = "linux"), allow(dead_code))]
const PINCH_MAX_SCALE: f64 = 6.0;
#[cfg(target_os = "linux")]
const PINCH_PREWARM_SCALE: f64 = 1.001;
#[cfg_attr(not(target_os = "linux"), allow(dead_code))]
const PINCH_EMA_ALPHA: f64 = 0.55;
#[cfg_attr(not(target_os = "linux"), allow(dead_code))]
const PINCH_MAX_RELATIVE_STEP: f64 = 0.12;
#[cfg_attr(not(target_os = "linux"), allow(dead_code))]
const PINCH_END_BOUNCE_MAX_DELTA: f64 = 0.12;

/// Coalesces high-frequency (120–140 Hz) Wayland/libinput touchpad pinch updates onto display
/// vsync frames, applies responsive exponential smoothing with per-frame step clamping so
/// WebKitGTK's delayed geometry reply or libinput jitter cannot cause sudden scale jumps, and
/// rejects asymmetric finger-lift bounce right before gesture end.
#[cfg_attr(not(target_os = "linux"), allow(dead_code))]
#[derive(Debug, Clone)]
struct SmoothPinchFilter {
    active: bool,
    target_scale: f64,
    sent_scale: f64,
    prev_raw_scale: f64,
    trend_sign: f64,
    opposite_streak: u8,
    last_raw_delta: f64,
    dirty: bool,
}

impl Default for SmoothPinchFilter {
    fn default() -> Self {
        Self {
            active: false,
            target_scale: 1.0,
            sent_scale: 1.0,
            prev_raw_scale: 1.0,
            trend_sign: 0.0,
            opposite_streak: 0,
            last_raw_delta: 0.0,
            dirty: false,
        }
    }
}

#[cfg_attr(not(target_os = "linux"), allow(dead_code))]
impl SmoothPinchFilter {
    fn begin(&mut self) {
        self.active = true;
        self.target_scale = 1.0;
        self.sent_scale = 1.0;
        self.prev_raw_scale = 1.0;
        self.trend_sign = 0.0;
        self.opposite_streak = 0;
        self.last_raw_delta = 0.0;
        self.dirty = false;
    }

    fn feed_update(&mut self, raw_scale: f64) {
        if !self.active || !raw_scale.is_finite() || !(0.05..=10.0).contains(&raw_scale) {
            return;
        }
        let clamped = raw_scale.clamp(PINCH_MIN_SCALE, PINCH_MAX_SCALE);
        let delta = clamped - self.prev_raw_scale;
        if delta.abs() >= 0.008 {
            if self.trend_sign == 0.0 || self.trend_sign == delta.signum() {
                self.trend_sign = delta.signum();
                self.opposite_streak = 0;
            } else {
                self.opposite_streak = self.opposite_streak.saturating_add(1);
                if self.opposite_streak >= 2 || delta.abs() > PINCH_END_BOUNCE_MAX_DELTA {
                    self.trend_sign = delta.signum();
                    self.opposite_streak = 0;
                }
            }
        }
        self.last_raw_delta = delta;
        self.prev_raw_scale = clamped;
        self.target_scale = clamped;
        self.dirty = true;
    }

    fn tick(&mut self) -> Option<f64> {
        if !self.active || !self.dirty {
            return None;
        }
        let diff = self.target_scale - self.sent_scale;
        if diff.abs() < 0.0008 {
            self.dirty = false;
            return None;
        }
        let max_step = (self.sent_scale * PINCH_MAX_RELATIVE_STEP).max(0.05);
        let step = (diff * PINCH_EMA_ALPHA).clamp(-max_step, max_step);
        let mut next = (self.sent_scale + step).clamp(PINCH_MIN_SCALE, PINCH_MAX_SCALE);
        if (self.target_scale - next).abs() < 0.002 {
            next = self.target_scale;
            self.dirty = false;
        }
        self.sent_scale = next;
        Some(next)
    }

    fn finish(&mut self, cancelled: bool) -> Option<f64> {
        self.active = false;
        self.dirty = false;
        if cancelled {
            return None;
        }
        let remaining = self.target_scale - self.sent_scale;
        let is_release_bounce = self.trend_sign != 0.0
            && remaining.signum() == -self.trend_sign
            && self.last_raw_delta.signum() == -self.trend_sign
            && remaining.abs() <= PINCH_END_BOUNCE_MAX_DELTA;
        if is_release_bounce {
            return None;
        }
        if remaining.abs() > 0.002 {
            self.sent_scale = self.target_scale;
            return Some(self.sent_scale);
        }
        None
    }

    fn current_scale(&self) -> f64 {
        self.sent_scale
    }
}

#[cfg(target_os = "linux")]
fn dispatch_synthetic_pinch(
    template: &gdk::EventTouchpadPinch,
    phase: gdk::ffi::GdkTouchpadGesturePhase,
    scale: f64,
    dispatching: &std::cell::Cell<bool>,
) {
    let mut cloned = template.clone();
    {
        let raw = cloned.as_mut();
        raw.phase = phase as i8;
        raw.scale = scale;
        raw.dx = 0.0;
        raw.dy = 0.0;
        raw.angle_delta = 0.0;
    }
    dispatching.set(true);
    gtk::main_do_event(&mut cloned);
    dispatching.set(false);
}

/// Accumulates high-frequency trackpad smooth-scroll deltas (`Ctrl` + two-finger scroll)
/// so micro-jitter and kinetic tail events never oscillate zoom levels or trigger back-to-back
/// full-page reflows and repaints.
#[derive(Default)]
struct SmoothZoomAccumulator {
    accum_dy: f64,
    last_event_at: Option<Instant>,
    last_step_at: Option<Instant>,
}

impl SmoothZoomAccumulator {
    fn feed_discrete(&mut self, action: ZoomAction, now: Instant) -> Option<ZoomAction> {
        self.accum_dy = 0.0;
        self.last_event_at = Some(now);
        if self
            .last_step_at
            .is_some_and(|prev| now.saturating_duration_since(prev) < SMOOTH_ZOOM_COOLDOWN)
        {
            return None;
        }
        self.last_step_at = Some(now);
        Some(action)
    }

    fn feed_smooth(&mut self, dy: f64, is_stop: bool, now: Instant) -> Option<ZoomAction> {
        if is_stop {
            self.accum_dy = 0.0;
            self.last_event_at = Some(now);
            return None;
        }
        if self
            .last_event_at
            .is_some_and(|prev| now.saturating_duration_since(prev) >= SMOOTH_ZOOM_IDLE_RESET)
        {
            self.accum_dy = 0.0;
        }
        self.last_event_at = Some(now);
        if !dy.is_finite() || dy.abs() < 0.001 {
            return None;
        }
        // Reset on direction reversal so tiny finger-lift bounce cannot flip zoom In -> Out.
        if self.accum_dy != 0.0 && self.accum_dy.signum() != dy.signum() {
            self.accum_dy = 0.0;
        }
        self.accum_dy += dy;
        if self.accum_dy.abs() < SMOOTH_ZOOM_THRESHOLD {
            return None;
        }
        if self
            .last_step_at
            .is_some_and(|prev| now.saturating_duration_since(prev) < SMOOTH_ZOOM_COOLDOWN)
        {
            // Keep one notch capped so release does not fire a delayed burst.
            self.accum_dy = self
                .accum_dy
                .clamp(-SMOOTH_ZOOM_THRESHOLD, SMOOTH_ZOOM_THRESHOLD);
            return None;
        }
        let action = if self.accum_dy < 0.0 {
            ZoomAction::In
        } else {
            ZoomAction::Out
        };
        self.accum_dy = 0.0;
        self.last_step_at = Some(now);
        Some(action)
    }
}

#[cfg(target_os = "linux")]
fn handle_ctrl_scroll_zoom(
    scroll: &gdk::EventScroll,
    acc: &mut SmoothZoomAccumulator,
    now: Instant,
) -> Option<ZoomAction> {
    match scroll.direction() {
        gdk::ScrollDirection::Up => acc.feed_discrete(ZoomAction::In, now),
        gdk::ScrollDirection::Down => acc.feed_discrete(ZoomAction::Out, now),
        gdk::ScrollDirection::Smooth => {
            let (_, dy) = scroll.delta();
            acc.feed_smooth(dy, scroll.is_stop(), now)
        }
        _ => None,
    }
}

#[cfg(target_os = "linux")]
const SUPER_DOUBLE_TAP: Duration = Duration::from_millis(400);

#[cfg(target_os = "linux")]
struct ResponsiveStage {
    scroller: gtk::ScrolledWindow,
    viewport: gtk::Viewport,
    frame_fixed: gtk::Fixed,
    hosted_tab: Option<u64>,
    last_stage_rect: Option<LogicalRect>,
    last_viewport_size: Option<(i32, i32)>,
    last_offset_x: i32,
    saved_page_zoom: Option<f64>,
}

#[cfg(target_os = "linux")]
struct ContentLayer {
    #[allow(dead_code)]
    root_fixed: gtk::Fixed,
    content_host: gtk::EventBox,
    content_fixed: gtk::Fixed,
    last_host_size: Option<(i32, i32)>,
    inspector_dock: gtk::Box,
    inspector_dock_rect: Option<LogicalRect>,
    inspector_dock_tab: Option<u64>,
    responsive_stage: ResponsiveStage,
    topbar: webkit2gtk::WebView,
    content_views: HashMap<u64, webkit2gtk::WebView>,
    content_bounds: HashMap<u64, LogicalRect>,
}

#[cfg(target_os = "linux")]
struct WebProcessBucket {
    views: Vec<glib::WeakRef<webkit2gtk::WebView>>,
    last_trim: Option<Instant>,
}

#[cfg(target_os = "linux")]
thread_local! {
    static ACTIVE_DOWNLOADS: RefCell<HashMap<(Option<u64>, u64), webkit2gtk::Download>> =
        RefCell::new(HashMap::new());
    static CONTENT_LAYERS: RefCell<HashMap<String, ContentLayer>> =
        RefCell::new(HashMap::new());
    static CONFIGURED_CONTEXTS: RefCell<HashSet<usize>> = RefCell::new(HashSet::new());
    static INSPECTOR_OPEN_TABS: RefCell<HashSet<u64>> = RefCell::new(HashSet::new());
    static PENDING_USER_LOCAL_HTML_LOAD: RefCell<HashMap<usize, String>> =
        RefCell::new(HashMap::new());
    static PENDING_USER_LOCAL_FILE_DROPS: RefCell<HashMap<usize, (Instant, Vec<PathBuf>)>> =
        RefCell::new(HashMap::new());
    static PENDING_INLINE_PDF_PREVIEWS: RefCell<HashMap<usize, (String, u64, String)>> =
        RefCell::new(HashMap::new());
    static INSPECTOR_HOOKED_TABS: RefCell<HashSet<u64>> = RefCell::new(HashSet::new());
    static INSPECTOR_DETACHING_TABS: RefCell<HashSet<u64>> = RefCell::new(HashSet::new());
    static INSPECTOR_FORCE_DETACH_TABS: RefCell<HashSet<u64>> = RefCell::new(HashSet::new());
    static INSPECTOR_VIEW_HOOKED: RefCell<HashSet<usize>> = RefCell::new(HashSet::new());
    static BYPASS_RELOAD_ON_COMMIT: RefCell<HashSet<u64>> = RefCell::new(HashSet::new());
    static CONTEXT_MENU_CSS: RefCell<Option<gtk::CssProvider>> = const { RefCell::new(None) };
    // Bounded WebProcess pool per profile (`None` = regular, `Some(id)` = private session).
    // Each bucket holds WeakRefs to content WebViews sharing one WebKitWebProcess via
    // `related_view`, preventing unbounded per-tab GPU/Mesa/JSC process duplication while
    // keeping regular, private, and shell contexts strictly isolated.
    static WEB_PROCESS_POOL: RefCell<HashMap<Option<u64>, Vec<WebProcessBucket>>> =
        RefCell::new(HashMap::new());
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
    History,
    Settings,
    PrivacyPolicy,
    LegalTerms,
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
            Self::History => "history",
            Self::Settings => "settings",
            Self::PrivacyPolicy => "privacy-policy",
            Self::LegalTerms => "legal-terms",
            Self::PdfViewer { .. } => "pdf-viewer",
        }
    }
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct FindInPageState {
    pub visible: bool,
    pub query: String,
    pub match_count: u32,
    pub active_match: u32,
    pub failed: bool,
}

#[derive(Debug, Deserialize)]
#[serde(tag = "kind", rename_all = "kebab-case")]
enum FindAction {
    Open,
    Search { query: String },
    Next,
    Previous,
    Close,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct CloseWindowPrompt {
    pub tab_count: usize,
    pub active_downloads: usize,
    pub is_private: bool,
    pub restores_session: bool,
    pub can_disable_prompt: bool,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ShellSnapshot {
    pub revision: u64,
    pub private_mode: bool,
    pub app_mode: bool,
    pub browser_layout: BrowserLayout,
    pub fullscreen: bool,
    pub block_third_party_cookies: bool,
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
    pub find_in_page: FindInPageState,
    pub active_zoom_percent: u32,
    pub preferences: UserPreferences,
    pub history: Vec<HistoryEntry>,
    pub downloads: Vec<DownloadRecord>,
    pub has_active_download: bool,
    pub aggregate_download_progress: f64,
    pub can_reopen_closed_tab: bool,
    pub closed_tabs: Vec<ClosedTabSummary>,
    pub workspaces: Vec<WorkspaceSummary>,
    pub active_workspace_id: Option<String>,
    pub quick_sites: Vec<QuickSiteRecord>,
    pub pinned_projects: Vec<PinnedProject>,
    pub wallpaper_count: usize,
    pub wallpaper: WallpaperSnapshot,
    pub qr_dialog: Option<QrDialogState>,
    pub split_view: Option<SplitView>,
    pub inspector: Option<InspectorSnapshot>,
    pub shields: ShieldsSnapshot,
    pub site_permissions: Vec<SitePermissionsEntry>,
    pub permission_prompt: Option<PendingPermissionPrompt>,
    pub save_password_prompt: Option<PendingSavePasswordPrompt>,
    pub close_window_prompt: Option<CloseWindowPrompt>,
    pub has_saved_login_for_active_site: bool,
    pub banner_height: f64,
    #[serde(skip)]
    tab_ui: Option<TabUi>,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
struct FocusDirective {
    target: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ClosedTabSummary {
    pub title: String,
    pub url: String,
    pub page_kind: String,
    pub favicon_data_url: Option<String>,
    pub closed_at_ms: u64,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct TabSummary {
    pub id: u64,
    pub title: String,
    pub url: String,
    pub page_kind: String,
    pub favicon_data_url: Option<String>,
    pub is_loading: bool,
    pub is_unloaded: bool,
    pub pinned: bool,
    pub muted: bool,
    pub site_muted: bool,
    pub committed_url: Option<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub(crate) enum DetachSide {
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
    NewAfter {
        id: u64,
    },
    MoveToNewWindow {
        id: u64,
    },
    Duplicate {
        id: u64,
    },
    TogglePin {
        id: u64,
    },
    ToggleMuteTab {
        id: u64,
    },
    ToggleMuteSite {
        id: u64,
    },
    CloseDuplicates {
        id: u64,
    },
    CloseOthers {
        id: u64,
    },
    ToggleVertical,
    Split {
        id: u64,
        partner: Option<u64>,
    },
    SeparateSplit {
        id: u64,
    },
    ResizeSplit {
        ratio: f64,
    },
    FocusAddress,
    Next,
    Prev,
    Select {
        id: u64,
    },
    Close {
        id: u64,
    },
    ReopenClosed,
    ReopenClosedAt {
        index: usize,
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
#[serde(tag = "kind", rename_all = "kebab-case")]
enum WorkspaceAction {
    Create {
        name: String,
    },
    Switch {
        id: Option<String>,
    },
    Rename {
        id: String,
        name: String,
    },
    Remove {
        id: String,
        #[serde(rename = "moveTabsTo")]
        move_tabs_to: Option<String>,
    },
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "kebab-case")]
enum WindowAction {
    NewPrivate,
    BlockPrivateThirdPartyCookies,
    AllowPrivateThirdPartyCookies,
    Minimize,
    Maximize,
    ToggleFullscreen,
    Close,
    Drag,
}

struct ShellInner {
    private_session_id: Option<u64>,
    snapshot: ShellSnapshot,
    tools_requested: bool,
    find_requested: bool,
    navigated_tabs: HashSet<u64>,
    tab_pages: HashMap<u64, ShellPage>,
    tab_favicons: HashMap<u64, String>,
    tab_zooms: HashMap<u64, u32>,
    tab_shields: HashMap<u64, TabShieldsStats>,
    pending_restore_urls: HashMap<u64, Url>,
    tab_last_active: HashMap<u64, Instant>,
    closed_tabs: ClosedTabStack,
    background_navigation: HashMap<u64, NavigationSnapshot>,
    chrome_rects: Vec<LogicalRect>,
    tab_drop_slots: Vec<TabDropSlot>,
    suggestions_open: bool,
    sync_with_workspace: bool,
    wallpaper_state: WallpaperWindowState,
    qr_dialog_requested: Option<QrDialogState>,
    pending_qr_png: Option<Vec<u8>>,
    inspector_state: Option<InspectorWindowState>,
    pending_permission_prompts: Vec<PendingPermissionPrompt>,
    requested_site_permissions: HashMap<String, Vec<SitePermissionKind>>,
    pending_save_password_prompt: Option<PendingSavePasswordPrompt>,
    pending_close_prompt: Option<CloseWindowPrompt>,
    close_confirmed: bool,
    #[allow(dead_code)]
    chrome_scale: f64,
    banner_height: f64,
}

struct BrowserState {
    private_session: Option<private::PrivateSession>,
    next_tab_id: u64,
    next_window_seq: u64,
    workspace_store: WorkspaceStore,
    quick_sites_store: QuickSiteStore,
    pinned_projects: PinnedProjectStore,
    downloads: DownloadStore,
    history: HistoryStore,
    preferences: UserPreferences,
    wallpapers: WallpaperStore,
    shields: ShieldsStore,
    site_permissions: SitePermissionsStore,
    passwords: PasswordVault,
    bettermarks: BetterMarksStore,
    shortcut_recording: bool,
    restart_in_progress: bool,
    cpu_sampler: CpuSampler,
    windows: HashMap<String, ShellInner>,
}

impl BrowserState {
    fn profile_for(&self, win: &str) -> Result<Option<u64>, String> {
        self.windows
            .get(win)
            .map(|inner| inner.private_session_id)
            .ok_or_else(|| "window is unavailable".to_string())
    }

    fn preferences_for(&self, win: &str) -> &UserPreferences {
        self.profile_for(win)
            .ok()
            .flatten()
            .and_then(|id| {
                self.private_session
                    .as_ref()
                    .filter(|session| session.id == id)
            })
            .map_or(&self.preferences, |session| &session.preferences)
    }

    fn update_profile_preferences(
        &mut self,
        win: &str,
        persist_to: Option<&Path>,
        update: impl FnOnce(&mut UserPreferences),
    ) -> Result<(), String> {
        if let Some(id) = self.profile_for(win)? {
            let private = self
                .private_session
                .as_mut()
                .filter(|session| session.id == id)
                .ok_or("private session has ended")?;
            update(&mut private.preferences);
        } else {
            let mut next = self.preferences.clone();
            update(&mut next);
            if let Some(path) = persist_to {
                next.save_to_path(path)?;
            }
            self.preferences = next;
        }
        Ok(())
    }

    fn downloads_for(&self, profile: Option<u64>) -> Option<&DownloadStore> {
        match profile {
            None => Some(&self.downloads),
            Some(id) => self
                .private_session
                .as_ref()
                .filter(|session| session.id == id)
                .map(|session| &session.downloads),
        }
    }

    #[cfg(target_os = "linux")]
    fn active_download_destinations(&self) -> HashSet<PathBuf> {
        let mut active: HashSet<PathBuf> =
            self.downloads.active_destinations().into_iter().collect();
        if let Some(private) = &self.private_session {
            active.extend(private.downloads.active_destinations());
        }
        active
    }

    fn edit_downloads<T>(
        &mut self,
        profile: Option<u64>,
        persist_to: Option<&Path>,
        edit: impl FnOnce(&mut DownloadStore) -> T,
    ) -> Option<T> {
        if let Some(id) = profile {
            let session = self
                .private_session
                .as_mut()
                .filter(|session| session.id == id)?;
            return Some(edit(&mut session.downloads));
        }
        let result = edit(&mut self.downloads);
        if let Some(path) = persist_to {
            let _ = self.downloads.save_to_path(path);
        }
        Some(result)
    }

    fn site_permissions_for(&self, profile: Option<u64>) -> Option<&SitePermissionsStore> {
        match profile {
            None => Some(&self.site_permissions),
            Some(id) => self
                .private_session
                .as_ref()
                .filter(|session| session.id == id)
                .map(|session| &session.site_permissions),
        }
    }

    fn edit_site_permissions<T>(
        &mut self,
        profile: Option<u64>,
        persist_to: Option<&Path>,
        edit: impl FnOnce(&mut SitePermissionsStore) -> T,
    ) -> Option<T> {
        if let Some(id) = profile {
            let session = self
                .private_session
                .as_mut()
                .filter(|session| session.id == id)?;
            return Some(edit(&mut session.site_permissions));
        }
        let result = edit(&mut self.site_permissions);
        if let Some(path) = persist_to {
            let _ = self.site_permissions.save_to_path(path);
        }
        Some(result)
    }

    fn can_access_document(&self, win: &str, path: &Path) -> bool {
        let Ok(profile) = self.profile_for(win) else {
            return false;
        };
        self.downloads_for(profile).is_some_and(|downloads| downloads.has_destination(path))
            || self.windows.values().any(|inner| {
                inner.private_session_id == profile && inner.tab_pages.values().any(|page| {
                    matches!(page, ShellPage::PdfViewer { path: open, .. } if Path::new(open) == path)
                })
            })
    }

    fn allocate_window_label(&mut self) -> String {
        loop {
            let seq = self.next_window_seq.max(2);
            self.next_window_seq = seq.saturating_add(1);
            let candidate = browser_window_label(seq);
            if !self.windows.contains_key(&candidate) {
                return candidate;
            }
        }
    }
}

struct ShellState {
    #[allow(dead_code)]
    fixture_server: LoopbackFixtureServer,
    home_url: String,
    profile_dir: PathBuf,
    downloads_path: PathBuf,
    session_path: PathBuf,
    quick_sites_path: PathBuf,
    pinned_projects_path: PathBuf,
    history_path: PathBuf,
    preferences_path: PathBuf,
    shields_path: PathBuf,
    site_permissions_path: PathBuf,
    content_filters_dir: PathBuf,
    persist_session: bool,
    effective_browser_layout: BrowserLayout,
    wallpaper_count: usize,
    browser: Mutex<BrowserState>,
}

impl ShellState {
    pub(crate) fn snapshot_for(&self, win: &str) -> Option<ShellSnapshot> {
        self.browser
            .lock()
            .expect("shell state lock poisoned")
            .windows
            .get(win)
            .map(|inner| inner.snapshot.clone())
    }

    fn profile_for(&self, win: &str) -> Result<Option<u64>, String> {
        self.browser
            .lock()
            .expect("shell state lock poisoned")
            .profile_for(win)
    }

    fn require_regular(&self, win: &str) -> Result<(), String> {
        if self.profile_for(win)?.is_some() {
            return Err("This action is available in regular windows".to_string());
        }
        Ok(())
    }

    fn open_window_labels(&self) -> Vec<String> {
        let mut labels: Vec<String> = self
            .browser
            .lock()
            .expect("shell state lock poisoned")
            .windows
            .keys()
            .cloned()
            .collect();
        labels.sort();
        labels
    }
}

fn trusted_caller_window(webview: &Webview, state: &ShellState) -> Result<String, String> {
    let win = ensure_trusted_shell_owner(webview.label(), webview.window().label())?;
    let registered = state
        .browser
        .lock()
        .expect("shell state lock poisoned")
        .windows
        .contains_key(&win);
    if !registered {
        return Err(format!("trusted window `{win}` is not registered"));
    }
    Ok(win)
}

fn trusted_caller_window_from_app(webview: &Webview, app: &AppHandle) -> Result<String, String> {
    let state = app.state::<ShellState>();
    trusted_caller_window(webview, &state)
}

pub(crate) fn has_other_browser_window(app: &AppHandle, source_win: &str) -> bool {
    let state = app.state::<ShellState>();
    find_other_browser_window(app, &state, source_win).is_some()
}

fn find_other_browser_window(
    app: &AppHandle,
    state: &ShellState,
    source_win: &str,
) -> Option<String> {
    let profile = state.profile_for(source_win).ok()?;
    state.open_window_labels().into_iter().find(|label| {
        label != source_win
            && state.profile_for(label) == Ok(profile)
            && app.get_window(label).is_some()
    })
}

#[cfg(target_os = "linux")]
fn download_window(
    app: &AppHandle,
    profile: Option<u64>,
    download: &webkit2gtk::Download,
) -> Option<String> {
    use webkit2gtk::DownloadExt;

    let state = app.state::<ShellState>();
    if let Some(view) = download.web_view() {
        let owner = CONTENT_LAYERS.with(|layers| {
            layers.borrow().iter().find_map(|(win, layer)| {
                layer
                    .content_views
                    .values()
                    .any(|candidate| *candidate == view)
                    .then(|| win.clone())
            })
        });
        if let Some(win) = owner.filter(|win| state.profile_for(win) == Ok(profile)) {
            return Some(win);
        }
    }
    let mut windows = state
        .open_window_labels()
        .into_iter()
        .filter(|label| state.profile_for(label) == Ok(profile))
        .filter_map(|label| app.get_window(&label).map(|window| (label, window)));
    let first = windows.next()?;
    if first.1.is_focused().unwrap_or(false) {
        return Some(first.0);
    }
    windows
        .find(|(_, window)| window.is_focused().unwrap_or(false))
        .map(|(label, _)| label)
        .or(Some(first.0))
}

fn fallback_title_for_url(url: &str) -> String {
    if let Ok(parsed) = Url::parse(url)
        && parsed.scheme() == "file"
        && let Ok(path) = parsed.to_file_path()
        && let Some(name) = path.file_name().and_then(|n| n.to_str())
        && !name.is_empty()
    {
        return name.to_string();
    }
    url.to_string()
}

#[cfg(target_os = "linux")]
fn load_uri_allowing_local_html(wv: &webkit2gtk::WebView, uri: &str) {
    use glib::object::ObjectType;
    use webkit2gtk::WebViewExt;

    if uri.starts_with("file://") {
        let ptr = wv.as_ptr() as usize;
        PENDING_USER_LOCAL_HTML_LOAD.with(|map| {
            map.borrow_mut().insert(ptr, uri.to_string());
        });
    }
    wv.load_uri(uri);
}

fn is_home_url(home_url: &str, current_url: &str) -> bool {
    current_url.is_empty() || current_url.trim_end_matches('/') == home_url.trim_end_matches('/')
}

fn default_downloads_dir() -> Option<PathBuf> {
    #[cfg(target_os = "windows")]
    let home = env::var_os("USERPROFILE")
        .or_else(|| env::var_os("HOME"))
        .map(PathBuf::from)?;
    #[cfg(not(target_os = "windows"))]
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

fn emit_shell_state(app: &AppHandle, win: &str, snapshot: &ShellSnapshot) {
    let topbar_label = topbar_label_for_window(win);
    let _ = app.emit_to(&topbar_label, SHELL_STATE_EVENT, snapshot);
}

fn window_has_active_pdf(state: &ShellState, win: &str) -> bool {
    let browser = state.browser.lock().expect("shell state lock poisoned");
    browser
        .windows
        .get(win)
        .is_some_and(|inner| matches!(inner.snapshot.active_page, ShellPage::PdfViewer { .. }))
}

fn emit_pdf_zoom_event(app: &AppHandle, win: &str, event: PdfZoomEvent) {
    let topbar_label = topbar_label_for_window(win);
    let _ = app.emit_to(&topbar_label, SHELL_PDF_ZOOM_EVENT, event);
}

fn emit_shell_toast(app: &AppHandle, win: &str, message: impl Into<String>) {
    let topbar_label = topbar_label_for_window(win);
    let _ = app.emit_to(
        &topbar_label,
        SHELL_TOAST_EVENT,
        ShellToastEvent {
            message: message.into(),
        },
    );
}

#[cfg(target_os = "linux")]
pub(crate) fn record_pending_local_file_drop(view_ptr: usize, paths: Vec<PathBuf>) {
    if paths.is_empty() {
        return;
    }
    let now = Instant::now();
    PENDING_USER_LOCAL_FILE_DROPS.with(|cell| {
        let mut map = cell.borrow_mut();
        map.retain(|_, (ts, _)| now.saturating_duration_since(*ts) < Duration::from_secs(3));
        map.insert(view_ptr, (now, paths));
    });
}

#[cfg(target_os = "linux")]
fn take_pending_local_file_drop(view_ptr: usize, nav_url: &Url) -> Option<Vec<PathBuf>> {
    let nav_path = nav_url.to_file_path().ok()?;
    let nav_canonical = fs::canonicalize(&nav_path).unwrap_or(nav_path);
    let now = Instant::now();
    PENDING_USER_LOCAL_FILE_DROPS.with(|cell| {
        let mut map = cell.borrow_mut();
        map.retain(|_, (ts, _)| now.saturating_duration_since(*ts) < Duration::from_secs(3));
        let matches = map.get(&view_ptr).is_some_and(|(_, paths)| {
            paths.iter().any(|p| {
                let c = fs::canonicalize(p).unwrap_or_else(|_| p.clone());
                c == nav_canonical
            })
        });
        if matches {
            map.remove(&view_ptr).map(|(_, paths)| paths)
        } else {
            None
        }
    })
}

pub(crate) fn open_dropped_local_files(app: &AppHandle, win: &str, paths: Vec<PathBuf>) -> usize {
    if paths.is_empty() {
        return 0;
    }
    let state = app.state::<ShellState>();
    let mut opened = 0usize;
    let mut unsupported = Vec::new();
    for path in paths.into_iter().take(tab_drag::MAX_DROPPED_FILES) {
        match tab_drag::classify_dropped_local_path(&path) {
            tab_drag::DroppedFileAction::Pdf(canonical) => {
                if open_pdf_in_tab(app, &state, win, &canonical).is_ok() {
                    opened += 1;
                }
            }
            tab_drag::DroppedFileAction::BrowserViewable(_canonical, file_url) => {
                if open_url_in_window_tab(app, &state, win, file_url).is_ok() {
                    opened += 1;
                }
            }
            tab_drag::DroppedFileAction::Unsupported => {
                unsupported.push(path);
            }
        }
    }
    if opened == 0 && !unsupported.is_empty() {
        emit_shell_toast(app, win, tab_drag::unsupported_drop_message(&unsupported));
    } else if !unsupported.is_empty() {
        let skipped = unsupported.len();
        let plural = if skipped == 1 { "file" } else { "files" };
        emit_shell_toast(app, win, format!("Skipped {skipped} unsupported {plural}"));
    }
    opened
}

fn update_window_title(app: &AppHandle, win: &str, page_title: &str) {
    if let Some(window) = app.get_window(win) {
        let state = app.state::<ShellState>();
        let private = state.profile_for(win).ok().flatten().is_some();
        let trimmed = page_title.trim();
        let next_title = if trimmed.is_empty() || trimmed == "New tab" {
            "Nimble".to_string()
        } else {
            format!("{trimmed} — Nimble")
        };
        let _ = window.set_title(&private_window_title(next_title, private));
    }
}

fn private_window_title(title: String, private: bool) -> String {
    if private {
        format!("{title} — Private")
    } else {
        title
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

impl ShellSnapshot {
    fn visible_split(&self) -> Option<SplitView> {
        self.split_view
            .filter(|split| split.contains(self.active_tab))
    }

    fn tab_bounds(&self, id: u64) -> LogicalRect {
        if let Some(split) = self.visible_split().filter(|split| split.contains(id)) {
            let (left, right) = split.bounds(self.content_rect);
            return if id == split.left { left } else { right };
        }
        self.content_rect
    }

    pub(crate) fn visible_web_tabs(&self) -> Vec<(u64, LogicalRect)> {
        self.tabs
            .iter()
            .filter(|tab| {
                (self.active_tab == tab.id
                    || self
                        .visible_split()
                        .is_some_and(|split| split.contains(tab.id)))
                    && tab.page_kind == "web"
                    && !tab.is_unloaded
            })
            .map(|tab| (tab.id, self.tab_bounds(tab.id)))
            .collect()
    }
}

#[cfg(all(target_os = "linux", nimble_webext_embedded))]
const PROCNAME_WEBEXT_SO: &[u8] =
    include_bytes!(concat!(env!("OUT_DIR"), "/libnimble_procname.so"));

#[cfg(target_os = "linux")]
pub fn ensure_procname_webext_so() -> Option<PathBuf> {
    #[cfg(nimble_webext_embedded)]
    {
        let base = env::var_os("XDG_DATA_HOME")
            .map(PathBuf::from)
            .or_else(|| env::var_os("HOME").map(|h| PathBuf::from(h).join(".local/share")))?;
        let dir = base.join("com.nimble.browser").join("web-extensions");
        fs::create_dir_all(&dir).ok()?;
        let so_path = dir.join("libnimble_procname.so");
        let up_to_date = fs::read(&so_path)
            .map(|existing| existing == PROCNAME_WEBEXT_SO)
            .unwrap_or(false);
        if !up_to_date {
            let tmp = dir.join(format!("libnimble_procname.so.tmp.{}", std::process::id()));
            if fs::write(&tmp, PROCNAME_WEBEXT_SO).is_ok() {
                let _ = fs::rename(&tmp, &so_path);
            }
        }
        so_path.is_file().then_some(so_path)
    }
    #[cfg(not(nimble_webext_embedded))]
    {
        None
    }
}

#[cfg(target_os = "linux")]
pub(crate) fn attach_procname_web_extension(context: &webkit2gtk::WebContext) {
    use webkit2gtk::WebContextExt;

    let Some(so_path) = ensure_procname_webext_so() else {
        return;
    };
    let Some(dir) = so_path.parent() else {
        return;
    };
    let dir_str = dir.to_string_lossy().to_string();
    context.connect_initialize_web_extensions(move |ctx| {
        ctx.set_web_extensions_directory(&dir_str);
    });
}

fn chrome_surface_bounds(snapshot: &ShellSnapshot) -> LogicalRect {
    chrome_surface_bounds_with_suggestions(snapshot, false)
}

fn chrome_surface_bounds_with_suggestions(
    snapshot: &ShellSnapshot,
    suggestions_open: bool,
) -> LogicalRect {
    // On Linux, the transparent shell overlay spans the full viewport with Cairo
    // `input_shape_combine_region` pass-through so `.canvas-rim` renders the same 22px
    // rounded corners around every webpage container as on New Tab (and avoids resizing
    // the topbar WebView on Web <-> New Tab or toolbar transitions).
    // On Windows and macOS, delegate to `platform::webview::non_linux_chrome_bounds` so
    // `shell-topbar` sits cleanly below active content during normal browsing and rises
    // above content (compact strip on Windows for toolbar/find, full viewport for overlays
    // and macOS translucent layers) with zero click/press conflicts.
    #[cfg(target_os = "linux")]
    {
        let _ = suggestions_open;
        LogicalRect {
            x: 0.0,
            y: 0.0,
            width: snapshot.viewport.width.round().max(1.0),
            height: snapshot.viewport.height.round().max(1.0),
        }
    }
    #[cfg(not(target_os = "linux"))]
    {
        platform::webview::non_linux_chrome_bounds(
            snapshot,
            suggestions_open,
            cfg!(target_os = "windows"),
        )
    }
}

/// Runs a Tauri command body on a thread that is safe for creating windows/webviews or
/// invoking modal OS window operations:
/// - On Linux, dispatches onto the GTK main thread via `run_on_gtk_main_sync` (preserving
///   exact `CONTENT_LAYERS` and GTK widget thread affinity).
/// - On Windows & macOS, runs on a blocking worker thread OFF the Win32/AppKit UI thread
///   so `Window::add_child`, `WindowBuilder::build`, and `Window::start_dragging` never
///   trigger WebView2 `WebMessageReceived` or `tauri-runtime-wry` re-entrancy deadlocks.
async fn run_webview_command<T, F>(app: AppHandle, f: F) -> Result<T, String>
where
    T: Send + 'static,
    F: FnOnce(&AppHandle) -> Result<T, String> + Send + 'static,
{
    tauri::async_runtime::spawn_blocking(move || {
        #[cfg(target_os = "linux")]
        {
            let app_inner = app.clone();
            run_on_gtk_main_sync(&app, move || f(&app_inner))
        }
        #[cfg(not(target_os = "linux"))]
        {
            f(&app)
        }
    })
    .await
    .map_err(|err| format!("command task failed: {err}"))?
}

#[cfg(not(target_os = "linux"))]
fn raise_non_linux_webview(webview: &Webview) {
    #[cfg(target_os = "windows")]
    platform::webview::windows::raise_webview_to_top(webview);
    #[cfg(target_os = "macos")]
    platform::webview::macos::raise_webview_to_top(webview);
}

#[cfg(not(target_os = "linux"))]
fn lower_non_linux_webview(webview: &Webview) {
    #[cfg(target_os = "windows")]
    platform::webview::windows::lower_webview_to_bottom(webview);
    #[cfg(target_os = "macos")]
    platform::webview::macos::lower_webview_to_bottom(webview);
}

#[cfg(not(target_os = "linux"))]
fn resolve_windows_chrome_scale(window: &tauri::Window) -> f64 {
    #[cfg(target_os = "windows")]
    {
        let scale = window.scale_factor().unwrap_or(1.0);
        let monitor = window
            .current_monitor()
            .ok()
            .flatten()
            .or_else(|| window.primary_monitor().ok().flatten());
        if let Some(mon) = monitor {
            return platform::webview::compute_windows_chrome_scale(mon.size().width, scale);
        }
        1.0
    }
    #[cfg(not(target_os = "windows"))]
    {
        let _ = window;
        1.0
    }
}

#[cfg(not(target_os = "linux"))]
#[derive(Default)]
struct NonLinuxLayerCache {
    topbar_bounds: Option<LogicalRect>,
    mode: Option<platform::webview::NonLinuxChromeMode>,
    visible_bounds: HashMap<u64, LogicalRect>,
    visible_order: Vec<u64>,
}

#[cfg(not(target_os = "linux"))]
fn non_linux_layer_caches() -> &'static Mutex<HashMap<String, NonLinuxLayerCache>> {
    static CACHES: OnceLock<Mutex<HashMap<String, NonLinuxLayerCache>>> = OnceLock::new();
    CACHES.get_or_init(|| Mutex::new(HashMap::new()))
}

#[cfg(not(target_os = "linux"))]
fn clear_non_linux_window_layer_cache(win: &str) {
    if let Ok(mut map) = non_linux_layer_caches().lock() {
        map.remove(win);
    }
}

#[cfg(not(target_os = "linux"))]
fn clear_non_linux_content_caches(app: &AppHandle, label: &str) {
    let tab_id_opt = label
        .strip_prefix("content-")
        .and_then(|id_str| id_str.parse::<u64>().ok());
    #[cfg(target_os = "windows")]
    {
        platform::webview::windows::clear_content_corner_cache(label);
        platform::webview::windows::clear_shields_script_cache(label);
        if let Some(tab_id) = tab_id_opt {
            remove_windows_shields_fast_tab(tab_id);
            remove_windows_tab_trim_entry(tab_id);
            platform::webview::windows::clear_pending_permissions_for_tab(app, tab_id);
        }
    }
    #[cfg(target_os = "macos")]
    {
        platform::webview::macos::clear_content_corner_cache(label);
        platform::webview::macos::clear_content_delegate(app, label);
        if let Some(tab_id) = tab_id_opt {
            platform::webview::macos::clear_pending_permissions_for_tab(app, tab_id);
        }
    }
}

#[cfg(not(target_os = "linux"))]
fn apply_non_linux_content_corners(
    view: &Webview,
    label: &str,
    snapshot: &ShellSnapshot,
    tab_id: u64,
    scaled_rect: LogicalRect,
    chrome_scale: f64,
    window_scale: f64,
) {
    let mask = platform::webview::compute_content_corner_mask(snapshot, tab_id);
    #[cfg(target_os = "windows")]
    {
        let phys_w = (scaled_rect.width * window_scale).round() as i32;
        let phys_h = (scaled_rect.height * window_scale).round() as i32;
        let radius_phys = if mask.radius_logical > 0.0 {
            (mask.radius_logical * chrome_scale * window_scale).round() as i32
        } else {
            0
        };
        platform::webview::windows::apply_content_corner_clip(
            view,
            label,
            phys_w,
            phys_h,
            radius_phys,
            mask.round_top_left,
            mask.round_top_right,
        );
    }
    #[cfg(target_os = "macos")]
    {
        let _ = (scaled_rect, chrome_scale, window_scale);
        platform::webview::macos::apply_content_corner_clip(
            view,
            label,
            mask.radius_logical,
            mask.round_top_left,
            mask.round_top_right,
        );
    }
}

/// Synchronizes `shell-topbar` bounds, content WebView visibility/bounds/rounded-corners
/// (including split view), and exact native Win32/AppKit Z-order on Windows and macOS.
/// Caches last-applied geometry & Z-order per window to avoid redundant OS redraws.
#[cfg(not(target_os = "linux"))]
fn sync_non_linux_layers(app: &AppHandle, win: &str) {
    let state = app.state::<ShellState>();
    let (snapshot, suggestions_open, chrome_scale) = {
        let browser = state.browser.lock().expect("shell state lock poisoned");
        let Some(inner) = browser.windows.get(win) else {
            return;
        };
        (
            inner.snapshot.clone(),
            inner.suggestions_open,
            inner.chrome_scale,
        )
    };

    let window_scale = app
        .get_window(win)
        .and_then(|w| w.scale_factor().ok())
        .filter(|s| s.is_finite() && *s > 0.0)
        .unwrap_or(snapshot.viewport.scale_factor.max(1.0));

    let mode = platform::webview::compute_non_linux_chrome_mode(
        &snapshot,
        suggestions_open,
        cfg!(target_os = "windows"),
    );
    let chrome_rect = platform::webview::scale_rect_for_window(
        platform::webview::non_linux_chrome_bounds(
            &snapshot,
            suggestions_open,
            cfg!(target_os = "windows"),
        ),
        chrome_scale,
    );

    let topbar_label = topbar_label_for_window(win);
    let visible_web = snapshot.visible_web_tabs();
    let visible_ids: HashSet<u64> = visible_web.iter().map(|(id, _)| *id).collect();
    let active_unloaded = snapshot
        .tabs
        .iter()
        .any(|tab| tab.id == snapshot.active_tab && tab.is_unloaded);
    let hide_all_content = (snapshot.active_page.is_internal() || active_unloaded)
        && snapshot.visible_split().is_none();

    let next_visible_order: Vec<u64> = if hide_all_content {
        Vec::new()
    } else {
        visible_web.iter().map(|(id, _)| *id).collect()
    };

    let (topbar_changed, mode_or_order_changed, prev_visible_bounds) = {
        let mut caches = non_linux_layer_caches()
            .lock()
            .expect("layer cache lock poisoned");
        let entry = caches.entry(win.to_string()).or_default();
        let topbar_changed = entry.topbar_bounds != Some(chrome_rect);
        let mode_or_order_changed =
            entry.mode != Some(mode) || entry.visible_order != next_visible_order;
        let prev_visible = entry.visible_bounds.clone();
        entry.topbar_bounds = Some(chrome_rect);
        entry.mode = Some(mode);
        entry.visible_order = next_visible_order;
        entry.visible_bounds.clear();
        if !hide_all_content {
            for (tab_id, rect) in &visible_web {
                entry.visible_bounds.insert(
                    *tab_id,
                    platform::webview::scale_rect_for_window(*rect, chrome_scale),
                );
            }
        }
        (topbar_changed, mode_or_order_changed, prev_visible)
    };

    if topbar_changed {
        let _ = apply_webview_bounds(app, &topbar_label, chrome_rect);
    }

    for tab in &snapshot.tabs {
        if (hide_all_content || !visible_ids.contains(&tab.id))
            && (prev_visible_bounds.contains_key(&tab.id) || mode_or_order_changed)
            && let Some(view) = app.get_webview(&content_label(tab.id))
        {
            let _ = view.hide();
            #[cfg(target_os = "windows")]
            schedule_windows_tab_idle_trim(app, win, tab.id);
        }
    }

    if !hide_all_content {
        for (tab_id, rect) in &visible_web {
            let label = content_label(*tab_id);
            if let Some(view) = app.get_webview(&label) {
                let scaled = platform::webview::scale_rect_for_window(*rect, chrome_scale);
                let bounds_changed = prev_visible_bounds.get(tab_id) != Some(&scaled);
                let newly_shown = !prev_visible_bounds.contains_key(tab_id);
                if bounds_changed {
                    let _ = apply_webview_bounds(app, &label, scaled);
                }
                if bounds_changed || mode_or_order_changed || newly_shown {
                    apply_non_linux_content_corners(
                        &view,
                        &label,
                        &snapshot,
                        *tab_id,
                        scaled,
                        chrome_scale,
                        window_scale,
                    );
                }
                if newly_shown {
                    #[cfg(target_os = "windows")]
                    mark_windows_tab_visible(*tab_id, &view);
                    let _ = view.show();
                }
            }
        }
    }

    if mode_or_order_changed {
        match mode {
            platform::webview::NonLinuxChromeMode::BelowContent => {
                if let Some(topbar) = app.get_webview(&topbar_label) {
                    lower_non_linux_webview(&topbar);
                }
                if !hide_all_content {
                    for (tab_id, _) in &visible_web {
                        if let Some(view) = app.get_webview(&content_label(*tab_id)) {
                            raise_non_linux_webview(&view);
                        }
                    }
                }
            }
            platform::webview::NonLinuxChromeMode::AboveTopStrip { .. }
            | platform::webview::NonLinuxChromeMode::AboveFullViewport => {
                if let Some(topbar) = app.get_webview(&topbar_label) {
                    raise_non_linux_webview(&topbar);
                }
            }
        }
    }
}

/// Schedules `sync_non_linux_layers` asynchronously on the Tauri runtime, coalescing bursts per
/// window so synchronous `#[tauri::command]` invocations inside WebView2's `WebMessageReceived`
/// callback never re-entrantly block on Win32/COM bounds or Z-order calls.
#[cfg(not(target_os = "linux"))]
fn schedule_non_linux_layers(app: &AppHandle, win: &str) {
    static PENDING_WINDOWS: OnceLock<Mutex<HashSet<String>>> = OnceLock::new();
    let pending = PENDING_WINDOWS.get_or_init(|| Mutex::new(HashSet::new()));
    let should_spawn = {
        let mut set = pending.lock().expect("pending layer sync lock poisoned");
        set.insert(win.to_string())
    };
    if !should_spawn {
        return;
    }
    let app_h = app.clone();
    let win_l = win.to_string();
    tauri::async_runtime::spawn(async move {
        {
            let mut set = pending.lock().expect("pending layer sync lock poisoned");
            set.remove(&win_l);
        }
        sync_non_linux_layers(&app_h, &win_l);
    });
}

/// Returns `true` when an engine-level `file://` navigation inside a non-Linux content WebView
/// should be intercepted as an unhandled OS file drop and routed to `open_dropped_local_files`
/// rather than replacing the current webpage (and never looping on an intentional `file://` tab).
#[cfg_attr(target_os = "linux", allow(dead_code))]
pub(crate) fn should_intercept_dropped_file_navigation(
    target_url: &Url,
    initial_file_url: Option<&Url>,
    committed_url: Option<&str>,
    intended_url: Option<&str>,
) -> bool {
    if target_url.scheme() != "file" {
        return false;
    }
    let Ok(local_path) = target_url.to_file_path() else {
        return false;
    };
    if is_pdf_path(&local_path) {
        return true;
    }
    let same_file = |candidate: &str| {
        if candidate == target_url.as_str() {
            return true;
        }
        Url::parse(candidate)
            .ok()
            .and_then(|u| u.to_file_path().ok())
            .is_some_and(|p| p == local_path)
    };
    if committed_url.is_none() && initial_file_url.is_some_and(|init| same_file(init.as_str())) {
        return false;
    }
    if intended_url.is_some_and(same_file) {
        return false;
    }
    if committed_url.is_some_and(same_file) {
        return false;
    }
    true
}

#[cfg(target_os = "windows")]
pub(crate) fn sync_non_linux_tab_zoom_factor(app: &AppHandle, win: &str, tab_id: u64, factor: f64) {
    let percent = (factor * 100.0).round().clamp(25.0, 500.0) as u32;
    let state = app.state::<ShellState>();
    let updated = {
        let mut browser = state.browser.lock().expect("shell state lock poisoned");
        let changed = browser.windows.get_mut(win).is_some_and(|inner| {
            let prev = inner.tab_zooms.get(&tab_id).copied().unwrap_or(100);
            if prev == percent {
                return false;
            }
            if percent == 100 {
                inner.tab_zooms.remove(&tab_id);
            } else {
                inner.tab_zooms.insert(tab_id, percent);
            }
            true
        });
        if changed {
            recompute_window_in_browser(&mut browser, win, &state.home_url).map(|(snap, _)| snap)
        } else {
            None
        }
    };
    if let Some(snapshot) = updated {
        emit_shell_state(app, win, &snapshot);
    }
}

#[cfg(target_os = "windows")]
pub(crate) fn update_non_linux_find_matches(
    app: &AppHandle,
    win: &str,
    tab_id: u64,
    active: u32,
    total: u32,
) {
    let state = app.state::<ShellState>();
    let updated = {
        let mut browser = state.browser.lock().expect("shell state lock poisoned");
        let changed = browser.windows.get_mut(win).is_some_and(|inner| {
            if inner.snapshot.active_tab != tab_id || !inner.snapshot.find_in_page.visible {
                return false;
            }
            let clamped_total = total.min(999);
            let clamped_active = if clamped_total == 0 {
                0
            } else {
                active.clamp(1, clamped_total)
            };
            let failed = clamped_total == 0 && !inner.snapshot.find_in_page.query.is_empty();
            if inner.snapshot.find_in_page.match_count == clamped_total
                && inner.snapshot.find_in_page.active_match == clamped_active
                && inner.snapshot.find_in_page.failed == failed
            {
                return false;
            }
            inner.snapshot.find_in_page.match_count = clamped_total;
            inner.snapshot.find_in_page.active_match = clamped_active;
            inner.snapshot.find_in_page.failed = failed;
            true
        });
        if changed {
            recompute_window_in_browser(&mut browser, win, &state.home_url).map(|(snap, _)| snap)
        } else {
            None
        }
    };
    if let Some(snapshot) = updated {
        emit_shell_state(app, win, &snapshot);
    }
}

#[cfg(target_os = "windows")]
struct WindowsShieldsFastState {
    tabs: HashMap<u64, (shields::BlockingLevel, Option<String>)>,
    custom_source: String,
    custom_domains: std::sync::Arc<HashSet<String>>,
}

#[cfg(target_os = "windows")]
fn windows_shields_fast_state() -> &'static std::sync::RwLock<WindowsShieldsFastState> {
    use std::sync::{Arc, RwLock};
    static FAST: OnceLock<RwLock<WindowsShieldsFastState>> = OnceLock::new();
    FAST.get_or_init(|| {
        RwLock::new(WindowsShieldsFastState {
            tabs: HashMap::new(),
            custom_source: String::new(),
            custom_domains: Arc::new(HashSet::new()),
        })
    })
}

#[cfg(target_os = "windows")]
fn update_windows_shields_fast_tab(
    tab_id: u64,
    level: shields::BlockingLevel,
    page_host: Option<String>,
    custom_rules: &str,
) {
    use std::sync::Arc;
    if let Ok(mut guard) = windows_shields_fast_state().write() {
        guard.tabs.insert(tab_id, (level, page_host));
        if guard.custom_source != custom_rules {
            let compiled = shields::compile_custom_rules_json(custom_rules);
            guard.custom_source = custom_rules.to_string();
            guard.custom_domains = Arc::new(compiled.blocked_domains);
        }
    }
}

#[cfg(target_os = "windows")]
fn remove_windows_shields_fast_tab(tab_id: u64) {
    if let Ok(mut guard) = windows_shields_fast_state().write() {
        guard.tabs.remove(&tab_id);
    }
}

/// Lock-free (RwLock read-only) subresource blocker check called from WebView2's UI-thread
/// `WebResourceRequested` handler. Never contends on `ShellState::browser`, respects first-party
/// and brand-sibling domains (fixing Facebook QR login & Google OAuth), and runs in O(depth).
#[cfg(target_os = "windows")]
pub(crate) fn is_windows_shields_enabled_fast(tab_id: u64) -> bool {
    let Ok(guard) = windows_shields_fast_state().read() else {
        return false;
    };
    guard
        .tabs
        .get(&tab_id)
        .is_some_and(|(level, _)| *level != shields::BlockingLevel::Off)
}

#[cfg(target_os = "windows")]
pub(crate) fn check_windows_shields_block_fast(tab_id: u64, req_uri: &str) -> Option<String> {
    let guard = windows_shields_fast_state().read().ok()?;
    let (level, page_host) = guard.tabs.get(&tab_id)?;
    if *level == shields::BlockingLevel::Off {
        return None;
    }
    shields::matched_blocked_domain_for_page(
        req_uri,
        page_host.as_deref(),
        *level,
        &guard.custom_domains,
    )
}

#[cfg(target_os = "windows")]
pub(crate) fn record_non_linux_tab_shields_block(
    app: &AppHandle,
    win: &str,
    id: u64,
    domain: &str,
) {
    static PENDING_EMIT: OnceLock<Mutex<HashSet<String>>> = OnceLock::new();
    let state = app.state::<ShellState>();
    let should_emit = {
        let mut browser = state.browser.lock().expect("shell state lock poisoned");
        let is_regular = browser.profile_for(win) == Ok(None);
        let Some(inner) = browser.windows.get_mut(win) else {
            return;
        };
        if !inner.snapshot.tabs.iter().any(|tab| tab.id == id) {
            return;
        }
        inner.tab_shields.entry(id).or_default().record(domain);
        let is_active = inner.snapshot.active_tab == id;
        if is_regular {
            browser.shields.total_blocked = browser.shields.total_blocked.saturating_add(1);
        }
        is_active
    };
    if !should_emit {
        return;
    }
    let pending = PENDING_EMIT.get_or_init(|| Mutex::new(HashSet::new()));
    let inserted = pending
        .lock()
        .expect("shields emit pending lock poisoned")
        .insert(win.to_string());
    if !inserted {
        return;
    }
    let app_h = app.clone();
    let win_l = win.to_string();
    tauri::async_runtime::spawn_blocking(move || {
        std::thread::sleep(Duration::from_millis(200));
        pending
            .lock()
            .expect("shields emit pending lock poisoned")
            .remove(&win_l);
        let state = app_h.state::<ShellState>();
        let snapshot = {
            let mut browser = state.browser.lock().expect("shell state lock poisoned");
            recompute_window_in_browser(&mut browser, &win_l, &state.home_url).map(|(snap, _)| snap)
        };
        if let Some(snapshot) = snapshot {
            emit_shell_state(&app_h, &win_l, &snapshot);
        }
    });
}

#[cfg(target_os = "windows")]
pub(crate) fn handle_windows_shields_message(app: &AppHandle, win: &str, tab_id: u64, clean: &str) {
    if let Some(url) = clean.strip_prefix("url:") {
        if let Some(domain) = check_windows_shields_block_fast(tab_id, url) {
            record_non_linux_tab_shields_block(app, win, tab_id, &domain);
        }
    } else if let Some(domain) = clean.strip_prefix("domain:") {
        if !domain.is_empty() && domain.len() <= 128 {
            record_non_linux_tab_shields_block(app, win, tab_id, domain);
        }
    } else if !clean.is_empty() && clean.len() <= 128 {
        record_non_linux_tab_shields_block(app, win, tab_id, clean);
    }
}

#[cfg(target_os = "windows")]
fn sync_windows_tab_shields_fast_state(
    app: &AppHandle,
    tab_id: u64,
    url: &str,
) -> shields::BlockingLevel {
    let state = app.state::<ShellState>();
    let (level, host, custom_rules) = {
        let browser = state.browser.lock().expect("shell state lock poisoned");
        let host = host_from_url(url);
        let cfg = browser.shields.effective_for_host(host.as_deref());
        let level = if cfg.enabled {
            cfg.level
        } else {
            shields::BlockingLevel::Off
        };
        (level, host, browser.shields.custom_rules.clone())
    };
    update_windows_shields_fast_tab(tab_id, level, host, &custom_rules);
    level
}

#[cfg(target_os = "windows")]
fn sync_windows_tab_shields_script(app: &AppHandle, tab_id: u64, url: &str, view: &Webview) {
    let level = sync_windows_tab_shields_fast_state(app, tab_id, url);
    let label = content_label(tab_id);
    platform::webview::windows::sync_shields_script(view, &label, level);
}

#[cfg(target_os = "windows")]
fn reapply_windows_shields_to_open_tabs(
    app: &AppHandle,
    target_host: Option<&str>,
    reload_win: Option<&str>,
) {
    let target_host = target_host.map(shields::normalize_host);
    let reload_win = reload_win.map(str::to_string);
    let state = app.state::<ShellState>();
    let targets: Vec<(String, u64, String, bool)> = {
        let browser = state.browser.lock().expect("shell state lock poisoned");
        let mut out = Vec::new();
        for (win_label, inner) in &browser.windows {
            for tab in &inner.snapshot.tabs {
                let is_active = inner.snapshot.active_tab == tab.id;
                let url = if is_active {
                    inner.snapshot.navigation.url.clone()
                } else {
                    inner
                        .background_navigation
                        .get(&tab.id)
                        .map(|n| n.url.clone())
                        .unwrap_or_else(|| tab.url.clone())
                };
                if url.is_empty() {
                    continue;
                }
                let host = host_from_url(&url);
                let matches = match (&target_host, &host) {
                    (Some(wanted), Some(actual)) => wanted == actual,
                    (None, Some(_)) => true,
                    _ => false,
                };
                if matches {
                    out.push((win_label.clone(), tab.id, url, is_active));
                }
            }
        }
        out
    };

    for (win_label, tab_id, url, is_active) in targets {
        let Some(view) = app.get_webview(&content_label(tab_id)) else {
            continue;
        };
        sync_windows_tab_shields_script(app, tab_id, &url, &view);
        if is_active && reload_win.as_deref() == Some(win_label.as_str()) {
            platform::webview::windows::reload_bypass_cache(&view);
        }
    }
}

/// Returns `true` when Nimble's native key-event capture should immediately intercept a zoom
/// shortcut (`Ctrl++`, `Ctrl+-`, `Ctrl+0`) rather than letting the active webpage see the
/// `keydown` event first (so canvas/editor web apps like Figma, Canva, Google Maps, and
/// Excalidraw can call `event.preventDefault()` and zoom their own viewport).
pub(crate) fn should_capture_zoom_shortcut_natively(
    active_is_internal: bool,
    is_pdf: bool,
    shell_focused: bool,
    inspector_focused: bool,
    shortcut_customized: bool,
) -> bool {
    active_is_internal || is_pdf || shell_focused || inspector_focused || shortcut_customized
}

/// Returns `true` when the key combination matches Nimble's floating browser controls shortcut:
/// - Windows & Linux: `Alt+S`
/// - macOS: `Cmd+S` (passed via `ctrl_held` because AppKit maps `⌘` onto the primary modifier slot)
pub(crate) fn is_floating_controls_shortcut_for_os(
    is_macos: bool,
    ctrl_held: bool,
    shift_held: bool,
    alt_held: bool,
    super_held: bool,
    key_str: &str,
) -> bool {
    if !key_str.eq_ignore_ascii_case("s") || shift_held || super_held {
        return false;
    }
    if is_macos {
        ctrl_held && !alt_held
    } else {
        alt_held && !ctrl_held
    }
}

/// Handles the floating browser controls shortcut (`Alt+S` on Windows/Linux, `Cmd+S` on macOS)
/// across all 6 layouts:
/// - In Nimble Floating (or fullscreen/app mode): reveals floating browser controls & focuses
///   the address bar (or dismisses floating tools if already open).
/// - In docked layouts (Compact, Utility, Workspace, Centered, Classic): focuses & selects the
///   address bar, matching `src/main.ts` 1:1.
pub(crate) fn trigger_floating_controls_shortcut(app: &AppHandle, win: &str) {
    let state = app.state::<ShellState>();
    let action = {
        let browser = state.browser.lock().expect("shell state lock poisoned");
        if browser.shortcut_recording {
            return;
        }
        let Some(inner) = browser.windows.get(win) else {
            return;
        };
        if inner.snapshot.tab_ui.is_some() {
            return;
        }
        if has_dismissable_floating_tools(&inner.snapshot) {
            Some(false)
        } else {
            Some(true)
        }
    };
    match action {
        Some(true) => focus_address_bar(app, win),
        Some(false) => {
            let _ = dismiss_tools_and_overlays(app, &state, win);
        }
        None => {}
    }
}

#[cfg(target_os = "windows")]
pub(crate) fn handle_windows_source_changed(
    app: &AppHandle,
    win: &str,
    tab_id: u64,
    raw_uri: &str,
) {
    let Ok(parsed) = Url::parse(raw_uri) else {
        return;
    };
    if !is_allowed_content_navigation(&parsed) {
        return;
    }
    let url_str = parsed.to_string();
    sync_windows_tab_shields_fast_state(app, tab_id, &url_str);
    let state = app.state::<ShellState>();
    let changed = {
        let mut browser = state.browser.lock().expect("shell state lock poisoned");
        let Some(inner) = browser.windows.get_mut(win) else {
            return;
        };
        let Some(tab) = inner.snapshot.tabs.iter_mut().find(|t| t.id == tab_id) else {
            return;
        };
        let url_differs =
            tab.committed_url.as_deref() != Some(url_str.as_str()) || tab.url != url_str;
        if url_differs {
            tab.committed_url = Some(url_str.clone());
        }
        url_differs
    };
    if !changed {
        return;
    }
    update_tab_navigation(app, win, tab_id, |nav| {
        nav.url = url_str.clone();
        nav.security = classify_url_security(&url_str);
    });
    persist_regular_window_session(&state, win);
}

#[cfg(not(target_os = "linux"))]
pub(crate) fn update_non_linux_back_forward(
    app: &AppHandle,
    win: &str,
    tab_id: u64,
    can_go_back: bool,
    can_go_forward: bool,
) {
    update_tab_navigation(app, win, tab_id, |nav| {
        nav.can_go_back = can_go_back;
        nav.can_go_forward = can_go_forward;
    });
}

/// Returns true when the floating toolbar is open and can actually be dismissed
/// (i.e. not permanently docked in one of the five docked browser layouts).
fn has_dismissable_floating_tools(snapshot: &ShellSnapshot) -> bool {
    snapshot.tools_visible
        && (!snapshot.browser_layout.is_docked() || snapshot.app_mode || snapshot.fullscreen)
}

#[cfg_attr(target_os = "linux", allow(dead_code))]
fn should_dismiss_tools_on_content_focus(snapshot: &ShellSnapshot, tab_id: u64) -> bool {
    if snapshot.active_page.is_internal() {
        return false;
    }
    let is_visible_tab = snapshot.active_tab == tab_id
        || snapshot
            .visible_split()
            .is_some_and(|split| split.contains(tab_id));
    is_visible_tab
        && (has_dismissable_floating_tools(snapshot) || snapshot.active_overlay.is_some())
}

#[cfg(not(target_os = "linux"))]
pub(crate) fn dismiss_tools_when_content_focused(app: &AppHandle, win: &str, tab_id: u64) {
    let state = app.state::<ShellState>();
    let should_dismiss = state
        .snapshot_for(win)
        .is_some_and(|s| should_dismiss_tools_on_content_focus(&s, tab_id));
    if should_dismiss {
        let _ = dismiss_tools_and_overlays(app, &state, win);
    }
}

#[cfg(not(target_os = "linux"))]
#[allow(clippy::too_many_arguments)]
pub(crate) fn dispatch_non_linux_content_shortcut(
    app: &AppHandle,
    win: &str,
    ctrl_held: bool,
    shift_held: bool,
    alt_held: bool,
    super_held: bool,
    key_str: &str,
    is_repeat: bool,
) -> bool {
    let state = app.state::<ShellState>();
    let (
        is_recording_shortcut,
        tab_ui_open,
        suggestions_open,
        qr_open,
        find_visible,
        active_overlay,
        dismissable_tools,
        active_tab,
        active_is_internal,
        active_is_pdf,
        bm_shortcuts,
        prefs,
    ) = {
        let browser = state.browser.lock().expect("shell state lock poisoned");
        let Some(inner) = browser.windows.get(win) else {
            return false;
        };
        (
            browser.shortcut_recording,
            inner.snapshot.tab_ui.is_some(),
            inner.suggestions_open,
            inner.snapshot.qr_dialog.is_some(),
            inner.snapshot.find_in_page.visible,
            inner.snapshot.active_overlay,
            has_dismissable_floating_tools(&inner.snapshot),
            inner.snapshot.active_tab,
            inner.snapshot.active_page.is_internal(),
            matches!(inner.snapshot.active_page, ShellPage::PdfViewer { .. }),
            browser.bettermarks.shortcuts(),
            browser.preferences_for(win).clone(),
        )
    };

    if is_recording_shortcut {
        return false;
    }

    let matches_action = |action: &str| -> bool {
        !key_str.is_empty()
            && matches_shortcut_combo(
                prefs.effective_shortcut(action),
                ctrl_held,
                shift_held,
                alt_held,
                super_held,
                key_str,
            )
    };

    // BetterMarks shortcuts take precedence across webpages and shell.
    if !tab_ui_open {
        let bm_target = if matches_shortcut_combo(
            &bm_shortcuts._execute_action,
            ctrl_held,
            shift_held,
            alt_held,
            super_held,
            key_str,
        ) {
            Some("ext:bettermarks:toggle")
        } else if matches_shortcut_combo(
            &bm_shortcuts.trigger_bookmark,
            ctrl_held,
            shift_held,
            alt_held,
            super_held,
            key_str,
        ) {
            Some("ext:bettermarks:categorize")
        } else if matches_shortcut_combo(
            &bm_shortcuts.bookmark_all_tabs,
            ctrl_held,
            shift_held,
            alt_held,
            super_held,
            key_str,
        ) {
            Some("ext:bettermarks:bookmark-all")
        } else {
            None
        };

        if let Some(target) = bm_target {
            let app_h = app.clone();
            let w = win.to_string();
            let target = target.to_string();
            tauri::async_runtime::spawn(async move {
                let topbar_label = topbar_label_for_window(&w);
                if let Some(topbar) = app_h.get_webview(&topbar_label) {
                    let _ = topbar.set_focus();
                }
                let _ = app_h.emit_to(&topbar_label, SHELL_FOCUS_EVENT, FocusDirective { target });
            });
            return true;
        }
    }

    if tab_ui_open {
        return false;
    }

    // Floating browser controls shortcut (`Alt+S` on Windows, `Cmd+S` on macOS).
    // Checked before `save-page-as` so macOS `Cmd+S` reliably toggles floating controls.
    if is_floating_controls_shortcut_for_os(
        cfg!(target_os = "macos"),
        ctrl_held,
        shift_held,
        alt_held,
        super_held,
        key_str,
    ) {
        if !is_repeat {
            let app_h = app.clone();
            let w = win.to_string();
            tauri::async_runtime::spawn(async move {
                trigger_floating_controls_shortcut(&app_h, &w);
            });
        }
        return true;
    }

    // Back / Forward navigation (Ctrl+Left/Right on Windows/Linux, Cmd+Left/Right on macOS,
    // plus standard Alt+Left/Right on Windows and Cmd+[/] on macOS)
    let nav_back = matches_action("navigate-back")
        || (!prefs.is_shortcut_custom("navigate-back")
            && ((cfg!(target_os = "windows")
                && alt_held
                && !ctrl_held
                && !shift_held
                && key_str == "Left")
                || (cfg!(target_os = "macos")
                    && ctrl_held
                    && !alt_held
                    && !shift_held
                    && key_str == "bracketleft")));
    if nav_back && !active_is_internal {
        if !is_repeat {
            let app_h = app.clone();
            tauri::async_runtime::spawn(async move {
                if let Some(view) = app_h.get_webview(&content_label(active_tab)) {
                    #[cfg(target_os = "windows")]
                    platform::webview::windows::navigate_back(&view);
                    #[cfg(target_os = "macos")]
                    platform::webview::macos::navigate_back(&view);
                }
            });
        }
        return true;
    }

    let nav_forward = matches_action("navigate-forward")
        || (!prefs.is_shortcut_custom("navigate-forward")
            && ((cfg!(target_os = "windows")
                && alt_held
                && !ctrl_held
                && !shift_held
                && key_str == "Right")
                || (cfg!(target_os = "macos")
                    && ctrl_held
                    && !alt_held
                    && !shift_held
                    && key_str == "bracketright")));
    if nav_forward && !active_is_internal {
        if !is_repeat {
            let app_h = app.clone();
            tauri::async_runtime::spawn(async move {
                if let Some(view) = app_h.get_webview(&content_label(active_tab)) {
                    #[cfg(target_os = "windows")]
                    platform::webview::windows::navigate_forward(&view);
                    #[cfg(target_os = "macos")]
                    platform::webview::macos::navigate_forward(&view);
                }
            });
        }
        return true;
    }

    // Focus address bar: Ctrl+L / Cmd+L or Alt+D (Windows standard browser shortcut)
    if matches_action("focus-address-bar")
        || (cfg!(target_os = "windows") && alt_held && !ctrl_held && !shift_held && key_str == "d")
    {
        let app_h = app.clone();
        let w = win.to_string();
        tauri::async_runtime::spawn(async move {
            focus_address_bar(&app_h, &w);
        });
        return true;
    }

    if matches_action("toggle-fullscreen")
        || (!prefs.is_shortcut_custom("toggle-fullscreen")
            && alt_held
            && !ctrl_held
            && !shift_held
            && key_str == "f")
    {
        if !is_repeat {
            let app_h = app.clone();
            let w = win.to_string();
            tauri::async_runtime::spawn(async move {
                let shell_state = app_h.state::<ShellState>();
                let _ = toggle_fullscreen_for_window(&app_h, &shell_state, &w);
            });
        }
        return true;
    }

    if matches_action("save-page-as") {
        let app_h = app.clone();
        let w = win.to_string();
        tauri::async_runtime::spawn(async move {
            let topbar_label = topbar_label_for_window(&w);
            let _ = app_h.emit_to(
                &topbar_label,
                SHELL_FOCUS_EVENT,
                FocusDirective {
                    target: "save-page-as".to_string(),
                },
            );
        });
        return true;
    }

    if matches_action("new-private-window") {
        let app_h = app.clone();
        let w = win.to_string();
        tauri::async_runtime::spawn_blocking(move || {
            let shell_state = app_h.state::<ShellState>();
            let _ = private::open(&app_h, &shell_state, &w);
        });
        return true;
    }

    if matches_action("task-manager") {
        let app_h = app.clone();
        let w = win.to_string();
        tauri::async_runtime::spawn(async move {
            let topbar_label = topbar_label_for_window(&w);
            if let Some(topbar) = app_h.get_webview(&topbar_label) {
                let _ = topbar.set_focus();
            }
            let _ = app_h.emit_to(
                &topbar_label,
                SHELL_FOCUS_EVENT,
                FocusDirective {
                    target: "task-manager".to_string(),
                },
            );
        });
        return true;
    }

    if matches_action("delete-browsing-data") {
        let app_h = app.clone();
        let w = win.to_string();
        tauri::async_runtime::spawn(async move {
            let topbar_label = topbar_label_for_window(&w);
            if let Some(topbar) = app_h.get_webview(&topbar_label) {
                let _ = topbar.set_focus();
            }
            let _ = app_h.emit_to(
                &topbar_label,
                SHELL_FOCUS_EVENT,
                FocusDirective {
                    target: "delete-browsing-data".to_string(),
                },
            );
        });
        return true;
    }

    if matches_action("hard-reload")
        || (!prefs.is_shortcut_custom("hard-reload") && ctrl_held && !alt_held && key_str == "F5")
    {
        let app_h = app.clone();
        let w = win.to_string();
        tauri::async_runtime::spawn_blocking(move || {
            let shell_state = app_h.state::<ShellState>();
            let _ = reload_window_tab(&app_h, &shell_state, &w, None, true);
        });
        return true;
    }

    if matches_action("reload")
        || (!prefs.is_shortcut_custom("reload")
            && !ctrl_held
            && !shift_held
            && !alt_held
            && key_str == "F5")
    {
        let app_h = app.clone();
        let w = win.to_string();
        tauri::async_runtime::spawn_blocking(move || {
            let shell_state = app_h.state::<ShellState>();
            let _ = reload_window_tab(&app_h, &shell_state, &w, None, false);
        });
        return true;
    }

    if matches_action("next-tab") {
        let app_h = app.clone();
        let w = win.to_string();
        tauri::async_runtime::spawn_blocking(move || {
            let _ = change_tab(&app_h, &w, TabAction::Next);
        });
        return true;
    }

    if matches_action("prev-tab") {
        let app_h = app.clone();
        let w = win.to_string();
        tauri::async_runtime::spawn_blocking(move || {
            let _ = change_tab(&app_h, &w, TabAction::Prev);
        });
        return true;
    }

    if matches_action("reopen-closed-tab") {
        let app_h = app.clone();
        let w = win.to_string();
        tauri::async_runtime::spawn_blocking(move || {
            let _ = change_tab(&app_h, &w, TabAction::ReopenClosed);
        });
        return true;
    }

    if matches_action("new-tab") {
        let app_h = app.clone();
        let w = win.to_string();
        tauri::async_runtime::spawn_blocking(move || {
            let _ = change_tab(&app_h, &w, TabAction::New);
        });
        return true;
    }

    if matches_action("close-tab") {
        let app_h = app.clone();
        let w = win.to_string();
        tauri::async_runtime::spawn_blocking(move || {
            let _ = change_tab(&app_h, &w, TabAction::Close { id: active_tab });
        });
        return true;
    }

    if matches_action("open-history") {
        let app_h = app.clone();
        let w = win.to_string();
        tauri::async_runtime::spawn(async move {
            let shell_state = app_h.state::<ShellState>();
            let _ = open_internal_singleton_tab(&app_h, &shell_state, &w, ShellPage::History);
        });
        return true;
    }

    if matches_action("open-downloads") {
        let app_h = app.clone();
        let w = win.to_string();
        tauri::async_runtime::spawn(async move {
            let shell_state = app_h.state::<ShellState>();
            let _ = open_internal_singleton_tab(&app_h, &shell_state, &w, ShellPage::Downloads);
        });
        return true;
    }

    if matches_action("open-settings") {
        let app_h = app.clone();
        let w = win.to_string();
        tauri::async_runtime::spawn(async move {
            let shell_state = app_h.state::<ShellState>();
            let _ = open_internal_singleton_tab(&app_h, &shell_state, &w, ShellPage::Settings);
        });
        return true;
    }

    if matches_action("zoom-in")
        || (!prefs.is_shortcut_custom("zoom-in") && ctrl_held && !alt_held && key_str == "equal")
    {
        if !should_capture_zoom_shortcut_natively(
            active_is_internal,
            active_is_pdf,
            false,
            false,
            prefs.is_shortcut_custom("zoom-in"),
        ) {
            return false;
        }
        let app_h = app.clone();
        let w = win.to_string();
        tauri::async_runtime::spawn(async move {
            let shell_state = app_h.state::<ShellState>();
            if window_has_active_pdf(&shell_state, &w) {
                emit_pdf_zoom_event(
                    &app_h,
                    &w,
                    PdfZoomEvent::Step {
                        action: ZoomAction::In,
                        x: None,
                        y: None,
                    },
                );
            } else {
                let _ = apply_tab_zoom(&app_h, &shell_state, &w, ZoomAction::In);
            }
        });
        return true;
    }

    if matches_action("zoom-out") {
        if !should_capture_zoom_shortcut_natively(
            active_is_internal,
            active_is_pdf,
            false,
            false,
            prefs.is_shortcut_custom("zoom-out"),
        ) {
            return false;
        }
        let app_h = app.clone();
        let w = win.to_string();
        tauri::async_runtime::spawn(async move {
            let shell_state = app_h.state::<ShellState>();
            if window_has_active_pdf(&shell_state, &w) {
                emit_pdf_zoom_event(
                    &app_h,
                    &w,
                    PdfZoomEvent::Step {
                        action: ZoomAction::Out,
                        x: None,
                        y: None,
                    },
                );
            } else {
                let _ = apply_tab_zoom(&app_h, &shell_state, &w, ZoomAction::Out);
            }
        });
        return true;
    }

    if matches_action("zoom-reset") {
        if !should_capture_zoom_shortcut_natively(
            active_is_internal,
            active_is_pdf,
            false,
            false,
            prefs.is_shortcut_custom("zoom-reset"),
        ) {
            return false;
        }
        let app_h = app.clone();
        let w = win.to_string();
        tauri::async_runtime::spawn(async move {
            let shell_state = app_h.state::<ShellState>();
            if window_has_active_pdf(&shell_state, &w) {
                emit_pdf_zoom_event(
                    &app_h,
                    &w,
                    PdfZoomEvent::Step {
                        action: ZoomAction::Reset,
                        x: None,
                        y: None,
                    },
                );
            } else {
                let _ = apply_tab_zoom(&app_h, &shell_state, &w, ZoomAction::Reset);
            }
        });
        return true;
    }

    if matches_action("web-inspector")
        || (!prefs.is_shortcut_custom("web-inspector")
            && ctrl_held
            && shift_held
            && !alt_held
            && key_str == "i")
    {
        let app_h = app.clone();
        let w = win.to_string();
        tauri::async_runtime::spawn(async move {
            let shell_state = app_h.state::<ShellState>();
            let _ = toggle_or_open_inspector(&app_h, &shell_state, &w, true);
        });
        return true;
    }

    if matches_action("find-in-page") && !active_is_internal {
        let app_h = app.clone();
        let w = win.to_string();
        tauri::async_runtime::spawn(async move {
            let shell_state = app_h.state::<ShellState>();
            let _ = apply_find_in_page(&app_h, &shell_state, &w, FindAction::Open);
        });
        return true;
    }

    if key_str == "F3" && find_visible && !ctrl_held && !alt_held {
        let app_h = app.clone();
        let w = win.to_string();
        let action = if shift_held {
            FindAction::Previous
        } else {
            FindAction::Next
        };
        tauri::async_runtime::spawn(async move {
            let shell_state = app_h.state::<ShellState>();
            let _ = apply_find_in_page(&app_h, &shell_state, &w, action);
        });
        return true;
    }

    if key_str == "Escape" && !ctrl_held && !alt_held && !shift_held && !super_held {
        let shell_has_focus = cfg!(target_os = "macos") && suggestions_open;
        let decision = decide_escape_action(
            qr_open,
            find_visible,
            active_overlay,
            dismissable_tools,
            suggestions_open,
            shell_has_focus,
        );
        if suggestions_open
            && (!shell_has_focus || decision == EscapeAction::PropagateToFocusedWidget)
        {
            let mut browser = state.browser.lock().expect("shell state lock poisoned");
            if let Some(inner) = browser.windows.get_mut(win) {
                inner.suggestions_open = false;
            }
        }
        match decision {
            EscapeAction::CloseQrDialog => {
                let app_h = app.clone();
                let w = win.to_string();
                tauri::async_runtime::spawn(async move {
                    let shell_state = app_h.state::<ShellState>();
                    let _ = sync_shell_after_mutation(&app_h, &shell_state, &w, |inner| {
                        inner.qr_dialog_requested = None;
                        inner.pending_qr_png = None;
                    });
                });
                return true;
            }
            EscapeAction::CloseFindInPage => {
                let app_h = app.clone();
                let w = win.to_string();
                tauri::async_runtime::spawn(async move {
                    let shell_state = app_h.state::<ShellState>();
                    let _ = apply_find_in_page(&app_h, &shell_state, &w, FindAction::Close);
                });
                return true;
            }
            EscapeAction::DismissOverlayOrTools => {
                let app_h = app.clone();
                let w = win.to_string();
                tauri::async_runtime::spawn(async move {
                    let shell_state = app_h.state::<ShellState>();
                    let _ = dismiss_active_overlay_or_tools(&app_h, &shell_state, &w);
                });
                return true;
            }
            EscapeAction::PropagateToFocusedWidget => return false,
        }
    }

    false
}

#[cfg(target_os = "linux")]
fn enforce_chrome_z_order(win: &str) {
    CONTENT_LAYERS.with(|cell| {
        if let Ok(borrow) = cell.try_borrow()
            && let Some(layer) = borrow.get(win)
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
fn sync_content_host(app: &AppHandle, win: &str, show_content: bool, viewport: ViewportMetrics) {
    let vw = viewport.width.round().max(1.0) as i32;
    let vh = viewport.height.round().max(1.0) as i32;
    let win_label = win.to_string();
    let _ = app.run_on_main_thread(move || {
        let handles = CONTENT_LAYERS.with(|cell| {
            cell.borrow()
                .get(&win_label)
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
        enforce_chrome_z_order(&win_label);
    });
}

#[cfg(not(target_os = "linux"))]
fn sync_content_host(
    _app: &AppHandle,
    _win: &str,
    _show_content: bool,
    _viewport: ViewportMetrics,
) {
}

#[cfg(target_os = "linux")]
fn init_linux_shell_layers(
    app: &AppHandle,
    win: &str,
    topbar: &Webview,
    viewport: ViewportMetrics,
) {
    let app_for_realize = app.clone();
    let win_label = win.to_string();
    let vw = viewport.width.round().max(1.0) as i32;
    let vh = viewport.height.round().max(1.0) as i32;

    let _ = topbar.with_webview(move |platform| {
        use gtk::prelude::{
            Cast, ContainerExt, CssProviderExt, EventBoxExt, FixedExt, ScrolledWindowExt,
            StyleContextExt, ViewportExt, WidgetExt, WidgetExtManual,
        };
        use webkit2gtk::{
            CacheModel, HardwareAccelerationPolicy, SettingsExt, WebContextExt, WebViewExt,
        };

        let topbar_wv = platform.inner();

        // Keep the trusted shell renderer lean while matching the content WebViews' GPU
        // compositing path so GTK3 never mixes CPU Cairo overlay paints over GPU DMABUF frames.
        if let Some(ctx) = topbar_wv.context() {
            ctx.set_cache_model(CacheModel::DocumentViewer);
        }
        if let Some(settings) = WebViewExt::settings(&topbar_wv) {
            settings.set_hardware_acceleration_policy(HardwareAccelerationPolicy::Always);
            settings.set_enable_page_cache(false);
            settings.set_enable_webgl(false);
            settings.set_enable_webaudio(false);
            settings.set_enable_media(false);
            settings.set_enable_media_stream(false);
            settings.set_enable_webrtc(false);
            settings.set_enable_dns_prefetching(false);
            settings.set_enable_developer_extras(false);
            settings.set_javascript_can_access_clipboard(true);
        }

        // Permanently lock the trusted shell chrome at 1.0x zoom & 1.0x magnification so
        // touchpad pinch-zoom (`GtkGestureZoom`) or Ctrl+scroll can never scale the toolbar/tabs.
        {
            use glib::object::ObjectExt;

            topbar_wv.set_zoom_level(1.0);
            topbar_wv.connect_zoom_level_notify(|view| {
                if (view.zoom_level() - 1.0).abs() > 0.001 {
                    view.set_zoom_level(1.0);
                }
            });
            if topbar_wv.find_property("magnification").is_some() {
                topbar_wv.set_property("magnification", 1.0_f64);
                topbar_wv.connect_notify_local(Some("magnification"), |view, _| {
                    let mag: f64 = view.property("magnification");
                    if (mag - 1.0).abs() > 0.001 {
                        view.set_property("magnification", 1.0_f64);
                    }
                });
            }

            topbar_wv.add_events(gdk::EventMask::TOUCHPAD_GESTURE_MASK);

            let app_for_scroll = app_for_realize.clone();
            let win_for_scroll = win_label.clone();
            let zoom_acc = RefCell::new(SmoothZoomAccumulator::default());
            let last_pinch_emit = RefCell::new(Option::<Instant>::None);
            topbar_wv.connect_event(move |_, ev| {
                if ev.event_type() == gdk::EventType::TouchpadPinch {
                    if let Some(pinch) = ev.downcast_ref::<gdk::EventTouchpadPinch>()
                        && pinch.n_fingers() <= 2
                    {
                        let shell_state = app_for_scroll.state::<ShellState>();
                        if window_has_active_pdf(&shell_state, &win_for_scroll) {
                            let phase_raw =
                                pinch.as_ref().phase as gdk::ffi::GdkTouchpadGesturePhase;
                            let phase = match phase_raw {
                                gdk::ffi::GDK_TOUCHPAD_GESTURE_PHASE_BEGIN => Some("begin"),
                                gdk::ffi::GDK_TOUCHPAD_GESTURE_PHASE_UPDATE => Some("update"),
                                gdk::ffi::GDK_TOUCHPAD_GESTURE_PHASE_END => Some("end"),
                                gdk::ffi::GDK_TOUCHPAD_GESTURE_PHASE_CANCEL => Some("cancel"),
                                _ => None,
                            };
                            if let Some(phase) = phase {
                                let now = Instant::now();
                                let should_emit = if phase == "update" {
                                    let prev = *last_pinch_emit.borrow();
                                    prev.is_none_or(|t| {
                                        now.saturating_duration_since(t)
                                            >= Duration::from_millis(16)
                                    })
                                } else {
                                    true
                                };
                                if should_emit {
                                    *last_pinch_emit.borrow_mut() =
                                        if phase == "update" || phase == "begin" {
                                            Some(now)
                                        } else {
                                            None
                                        };
                                    let (x, y) = pinch.position();
                                    emit_pdf_zoom_event(
                                        &app_for_scroll,
                                        &win_for_scroll,
                                        PdfZoomEvent::Pinch {
                                            phase,
                                            scale: pinch.scale(),
                                            x,
                                            y,
                                        },
                                    );
                                }
                            }
                        }
                    }
                    return glib::Propagation::Stop;
                }
                if ev.event_type() == gdk::EventType::Scroll
                    && let Some(scroll) = ev.downcast_ref::<gdk::EventScroll>()
                    && scroll.state().contains(gdk::ModifierType::CONTROL_MASK)
                {
                    let shell_state = app_for_scroll.state::<ShellState>();
                    if window_has_active_pdf(&shell_state, &win_for_scroll) {
                        let (x, y) = scroll.position();
                        match scroll.direction() {
                            gdk::ScrollDirection::Up => {
                                emit_pdf_zoom_event(
                                    &app_for_scroll,
                                    &win_for_scroll,
                                    PdfZoomEvent::Step {
                                        action: ZoomAction::In,
                                        x: Some(x),
                                        y: Some(y),
                                    },
                                );
                            }
                            gdk::ScrollDirection::Down => {
                                emit_pdf_zoom_event(
                                    &app_for_scroll,
                                    &win_for_scroll,
                                    PdfZoomEvent::Step {
                                        action: ZoomAction::Out,
                                        x: Some(x),
                                        y: Some(y),
                                    },
                                );
                            }
                            gdk::ScrollDirection::Smooth => {
                                let (_, dy) = scroll.delta();
                                if !scroll.is_stop() && dy.is_finite() && dy.abs() >= 0.001 {
                                    emit_pdf_zoom_event(
                                        &app_for_scroll,
                                        &win_for_scroll,
                                        PdfZoomEvent::Wheel {
                                            delta_y: dy * 53.0,
                                            x,
                                            y,
                                        },
                                    );
                                }
                            }
                            _ => {}
                        }
                        return glib::Propagation::Stop;
                    }
                    if let Some(action) =
                        handle_ctrl_scroll_zoom(scroll, &mut zoom_acc.borrow_mut(), Instant::now())
                    {
                        let _ =
                            apply_tab_zoom(&app_for_scroll, &shell_state, &win_for_scroll, action);
                    }
                    return glib::Propagation::Stop;
                }
                glib::Propagation::Proceed
            });

            // Shell context menu: treat Quick Site / chrome links as real links (never images),
            // suppress stray image menus on UI icons, and keep the address bar QR action.
            let app_for_ctx = app_for_realize.clone();
            let win_for_ctx = win_label.clone();
            topbar_wv.connect_context_menu(move |_view, menu, _event, hit_test| {
                use webkit2gtk::{ContextMenuExt, HitTestResultExt};

                if hit_test.context_is_link()
                    && let Some(parsed_url) = hit_test
                        .link_uri()
                        .and_then(|raw_uri| Url::parse(raw_uri.as_str()).ok())
                        .filter(is_allowed_content_navigation)
                {
                    menu.remove_all();

                    let app_tab = app_for_ctx.clone();
                    let win_tab = win_for_ctx.clone();
                    let url_tab = parsed_url.clone();

                    let app_win = app_for_ctx.clone();
                    let win_source = win_for_ctx.clone();
                    let url_win = parsed_url.clone();

                    let app_private = app_for_ctx.clone();
                    let win_private = win_for_ctx.clone();
                    let url_private = parsed_url.clone();

                    let url_copy = parsed_url.to_string();

                    let app_qr = app_for_ctx.clone();
                    let win_qr = win_for_ctx.clone();
                    let url_qr = parsed_url.clone();

                    let url_copy_qr = parsed_url;

                    prepend_link_context_menu_items(
                        menu,
                        LinkMenuCallbacks {
                            open_in_new_tab: Box::new(move || {
                                let app_h = app_tab.clone();
                                let win_h = win_tab.clone();
                                let url_h = url_tab.clone();
                                glib::idle_add_local_once(move || {
                                    let state = app_h.state::<ShellState>();
                                    let _ = open_url_in_background_tab(
                                        &app_h, &state, &win_h, url_h, true,
                                    );
                                });
                            }),
                            open_in_new_window: Box::new(move || {
                                let app_h = app_win.clone();
                                let source = win_source.clone();
                                let url_h = url_win.clone();
                                glib::idle_add_local_once(move || {
                                    let _ = open_link_in_window(&app_h, &source, url_h, false);
                                });
                            }),
                            open_in_private_window: Box::new(move || {
                                let app_h = app_private.clone();
                                let source = win_private.clone();
                                let url_h = url_private.clone();
                                glib::idle_add_local_once(move || {
                                    let _ = open_link_in_window(&app_h, &source, url_h, true);
                                });
                            }),
                            copy_link_address: Box::new(move || {
                                let clipboard = gtk::Clipboard::get(&gdk::SELECTION_CLIPBOARD);
                                clipboard.set_text(&url_copy);
                                clipboard.store();
                            }),
                            create_qr: Box::new(move || {
                                let app_h = app_qr.clone();
                                let win_h = win_qr.clone();
                                let url_h = url_qr.clone();
                                glib::idle_add_local_once(move || {
                                    let state = app_h.state::<ShellState>();
                                    let active_tab = state
                                        .snapshot_for(&win_h)
                                        .map(|s| s.active_tab)
                                        .unwrap_or(0);
                                    let _ = open_qr_dialog_for_link(
                                        &app_h, &state, &win_h, active_tab, &url_h,
                                    );
                                });
                            }),
                            copy_link_qr: Box::new(move || {
                                let url_h = url_copy_qr.clone();
                                glib::idle_add_local_once(move || {
                                    if let Ok(generated) = generate_qr_for_url(&url_h) {
                                        let _ = copy_qr_png_to_clipboard(&generated.png_bytes);
                                    }
                                });
                            }),
                        },
                    );
                    return false;
                }

                if !hit_test.context_is_editable() {
                    return hit_test.context_is_image();
                }
                if menu.n_items() > 0 {
                    menu.append(&webkit2gtk::ContextMenuItem::new_separator());
                }
                let action = gio::SimpleAction::new("nimble-address-pastable-qr", None);
                let app_h = app_for_ctx.clone();
                let win_h = win_for_ctx.clone();
                action.connect_activate(move |_, _| {
                    let topbar_label = topbar_label_for_window(&win_h);
                    let _ = app_h.emit_to(
                        &topbar_label,
                        SHELL_FOCUS_EVENT,
                        FocusDirective {
                            target: "copy-address-qr".to_string(),
                        },
                    );
                });
                let item = webkit2gtk::ContextMenuItem::from_gaction(
                    &action,
                    "Turn link into pastable QR",
                    None,
                );
                menu.append(&item);
                false
            });
        }

        let Some(root_fixed) = topbar_wv
            .parent()
            .and_then(|p| p.downcast::<gtk::Fixed>().ok())
        else {
            return;
        };

        let content_host = gtk::EventBox::new();
        content_host.set_visible_window(true);
        content_host.set_above_child(false);
        content_host.set_size_request(vw, vh);
        // Prevent `gtk_widget_show_all()` (called by Tauri/tao `window.show()`) from blindly
        // re-showing hidden background tabs, `inspector_dock`, or `stage_scroller` on top of
        // the active tab.
        content_host.set_no_show_all(true);

        let provider = gtk::CssProvider::new();
        let _ = provider.load_from_data(b"eventbox { background-color: #1f1f23; }");
        content_host
            .style_context()
            .add_provider(&provider, gtk::STYLE_PROVIDER_PRIORITY_APPLICATION);

        let content_fixed = gtk::Fixed::new();
        content_fixed.set_size_request(vw, vh);
        content_fixed.set_no_show_all(true);
        content_host.add(&content_fixed);

        let inspector_dock = gtk::Box::new(gtk::Orientation::Vertical, 0);
        inspector_dock.set_size_request(1, 1);
        inspector_dock.set_no_show_all(true);
        let dock_css = gtk::CssProvider::new();
        let _ = dock_css.load_from_data(b"box { background-color: #1f1f23; }");
        inspector_dock
            .style_context()
            .add_provider(&dock_css, gtk::STYLE_PROVIDER_PRIORITY_APPLICATION);
        content_fixed.put(&inspector_dock, 0, 0);
        inspector_dock.hide();

        let scroller = gtk::ScrolledWindow::new(gtk::Adjustment::NONE, gtk::Adjustment::NONE);
        scroller.set_policy(gtk::PolicyType::Automatic, gtk::PolicyType::Automatic);
        scroller.set_overlay_scrolling(false);
        scroller.set_size_request(1, 1);
        scroller.set_no_show_all(true);

        let stage_viewport = gtk::Viewport::new(gtk::Adjustment::NONE, gtk::Adjustment::NONE);
        stage_viewport.set_shadow_type(gtk::ShadowType::None);
        let stage_css = gtk::CssProvider::new();
        let _ = stage_css.load_from_data(b"viewport { background-color: #16161a; }");
        stage_viewport
            .style_context()
            .add_provider(&stage_css, gtk::STYLE_PROVIDER_PRIORITY_APPLICATION);

        let frame_fixed = gtk::Fixed::new();
        stage_viewport.add(&frame_fixed);
        scroller.add(&stage_viewport);
        content_fixed.put(&scroller, 0, 0);
        scroller.hide();

        {
            let w = win_label.clone();
            stage_viewport.connect_size_allocate(move |_, alloc| {
                recenter_linux_responsive_stage(&w, alloc.width());
            });
        }

        root_fixed.put(&content_host, 0, 0);

        root_fixed.remove(&topbar_wv);
        topbar_wv.set_size_request(vw, vh);
        root_fixed.put(&topbar_wv, 0, 0);

        content_fixed.show();
        content_host.hide();

        {
            let w = win_label.clone();
            inspector_dock.connect_map(move |_| enforce_chrome_z_order(&w));
        }
        {
            let w = win_label.clone();
            scroller.connect_map(move |_| enforce_chrome_z_order(&w));
        }

        {
            let w = win_label.clone();
            content_host.connect_realize(move |_| enforce_chrome_z_order(&w));
        }
        {
            let w = win_label.clone();
            content_host.connect_map(move |_| enforce_chrome_z_order(&w));
        }

        {
            let app_h = app_for_realize.clone();
            let w = win_label.clone();
            topbar_wv.connect_realize(move |_| {
                enforce_chrome_z_order(&w);
                sync_chrome_input_from_state(&app_h, &w);
            });
        }
        {
            use gtk::prelude::Cast;
            let app_h = app_for_realize.clone();
            tab_drag::linux::attach_topbar_dnd(&app_h, &win_label, topbar_wv.upcast_ref());
        }
        {
            let app_h = app_for_realize;
            let w = win_label.clone();
            topbar_wv.connect_map(move |_| {
                enforce_chrome_z_order(&w);
                sync_chrome_input_from_state(&app_h, &w);
            });
        }

        CONTENT_LAYERS.with(|cell| {
            cell.borrow_mut().insert(
                win_label,
                ContentLayer {
                    root_fixed,
                    content_host,
                    content_fixed,
                    last_host_size: Some((vw, vh)),
                    inspector_dock,
                    inspector_dock_rect: None,
                    inspector_dock_tab: None,
                    responsive_stage: ResponsiveStage {
                        scroller,
                        viewport: stage_viewport,
                        frame_fixed,
                        hosted_tab: None,
                        last_stage_rect: None,
                        last_viewport_size: None,
                        last_offset_x: 0,
                        saved_page_zoom: None,
                    },
                    topbar: topbar_wv,
                    content_views: HashMap::new(),
                    content_bounds: HashMap::new(),
                },
            );
        });
    });
}

#[allow(dead_code)]
#[cfg(target_os = "linux")]
fn reparent_content_into_layer(
    win: &str,
    id: u64,
    content: &Webview,
    bounds: LogicalRect,
    show_now: bool,
) {
    let x = bounds.x.round() as i32;
    let y = bounds.y.round() as i32;
    let w = bounds.width.round().max(1.0) as i32;
    let h = bounds.height.round().max(1.0) as i32;
    let win_label = win.to_string();

    let _ = content.with_webview(move |platform| {
        use gtk::prelude::{ContainerExt, FixedExt, WidgetExt};

        let wv = platform.inner();
        let handles = CONTENT_LAYERS.with(|cell| {
            let mut borrow = cell.borrow_mut();
            let layer = borrow.get_mut(&win_label)?;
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
        {
            let wl = win_label.clone();
            wv.connect_map(move |_| enforce_chrome_z_order(&wl));
        }
        enforce_chrome_z_order(&win_label);
    });
}

#[cfg(target_os = "linux")]
fn recenter_linux_responsive_stage(win: &str, avail_width: i32) {
    use gtk::prelude::FixedExt;
    let move_job = CONTENT_LAYERS.with(|cell| {
        let Ok(mut borrow) = cell.try_borrow_mut() else {
            return None;
        };
        let layer = borrow.get_mut(win)?;
        let tab_id = layer.responsive_stage.hosted_tab?;
        let (rw, _) = layer.responsive_stage.last_viewport_size?;
        let offset_x = ((avail_width - rw) / 2).max(0);
        if offset_x == layer.responsive_stage.last_offset_x {
            return None;
        }
        layer.responsive_stage.last_offset_x = offset_x;
        let wv = layer.content_views.get(&tab_id)?.clone();
        Some((layer.responsive_stage.frame_fixed.clone(), wv, offset_x))
    });
    if let Some((frame_fixed, wv, offset_x)) = move_job {
        frame_fixed.move_(&wv, offset_x, 0);
    }
}

#[cfg(target_os = "linux")]
fn run_on_gtk_main_now(app: &AppHandle, f: impl FnOnce() + Send + 'static) {
    if glib::MainContext::default().is_owner() {
        f();
    } else {
        let _ = app.run_on_main_thread(f);
    }
}

#[cfg(target_os = "linux")]
fn sync_linux_content_views(app: &AppHandle, win: &str, snapshot: &ShellSnapshot, focus: bool) {
    let visible = snapshot.visible_web_tabs();
    let viewport = snapshot.viewport;
    let active = snapshot.active_tab;
    let inspector = snapshot.inspector.clone();
    let win = win.to_string();
    run_on_gtk_main_now(app, move || {
        use gtk::prelude::{AdjustmentExt, ContainerExt, FixedExt, ScrolledWindowExt, WidgetExt};
        use webkit2gtk::WebViewExt;

        let responsive_target = inspector.as_ref().and_then(|insp| {
            insp.responsive
                .map(|size| (insp.tab_id, insp.stage_rect, size))
        });
        let dock_target = inspector
            .as_ref()
            .and_then(|insp| insp.dock_rect.map(|rect| (insp.tab_id, rect)));
        let width = viewport.width.round().max(1.0) as i32;
        let height = viewport.height.round().max(1.0) as i32;

        let Some((
            host,
            fixed,
            host_size_changed,
            topbar,
            inspector_dock,
            dock_changed,
            dock_show,
            stage_scroller,
            stage_viewport,
            stage_frame,
            prev_hosted_wv,
            next_hosted_wv,
            stage_rect_changed,
            stage_size_changed,
            stage_offset_x,
            views,
        )) = CONTENT_LAYERS.with(|cell| {
            let mut layers = cell.borrow_mut();
            let layer = layers.get_mut(&win)?;

            let prev_hosted_id = layer.responsive_stage.hosted_tab;
            let next_hosted_id = responsive_target
                .map(|(id, _, _)| id)
                .filter(|id| layer.content_views.contains_key(id));

            let prev_hosted_wv = if prev_hosted_id != next_hosted_id {
                if let Some(old_id) = prev_hosted_id {
                    layer.content_bounds.remove(&old_id);
                    layer.responsive_stage.hosted_tab = None;
                    layer.responsive_stage.last_viewport_size = None;
                    layer.responsive_stage.last_offset_x = 0;
                    let previous_zoom = layer.responsive_stage.saved_page_zoom.take();
                    layer
                        .content_views
                        .get(&old_id)
                        .cloned()
                        .map(|wv| (wv, previous_zoom))
                } else {
                    None
                }
            } else {
                None
            };

            let next_hosted_wv = if let Some(resp_id) = next_hosted_id {
                let newly_hosted = layer.responsive_stage.hosted_tab != Some(resp_id);
                layer.responsive_stage.hosted_tab = Some(resp_id);
                layer.content_bounds.remove(&resp_id);
                let view = layer.content_views.get(&resp_id).cloned();
                if newly_hosted {
                    layer.responsive_stage.saved_page_zoom =
                        view.as_ref().map(WebViewExt::zoom_level);
                }
                view.map(|wv| (wv, newly_hosted))
            } else {
                layer.responsive_stage.hosted_tab = None;
                layer.responsive_stage.last_stage_rect = None;
                layer.responsive_stage.last_viewport_size = None;
                layer.responsive_stage.last_offset_x = 0;
                None
            };

            let (stage_rect_changed, stage_size_changed, stage_offset_x) =
                if let Some((_, stage_rect, resp_size)) = responsive_target
                    && next_hosted_id.is_some()
                {
                    let rw = resp_size.width.round().max(1.0) as i32;
                    let rh = resp_size.height.round().max(1.0) as i32;
                    let r_changed = layer.responsive_stage.last_stage_rect != Some(stage_rect);
                    let s_changed = layer.responsive_stage.last_viewport_size != Some((rw, rh));
                    layer.responsive_stage.last_stage_rect = Some(stage_rect);
                    layer.responsive_stage.last_viewport_size = Some((rw, rh));
                    let avail_w = layer
                        .responsive_stage
                        .viewport
                        .allocated_width()
                        .max(stage_rect.width.round() as i32);
                    let offset_x = ((avail_w - rw) / 2).max(0);
                    layer.responsive_stage.last_offset_x = offset_x;
                    (
                        r_changed.then_some(stage_rect),
                        s_changed.then_some((rw, rh)),
                        offset_x,
                    )
                } else {
                    (None, None, 0)
                };

            let (dock_changed, dock_show) = if let Some((insp_tab_id, dock_rect)) = dock_target {
                let changed = layer.inspector_dock_rect != Some(dock_rect);
                layer.inspector_dock_rect = Some(dock_rect);
                let show = layer.inspector_dock_tab == Some(insp_tab_id)
                    && !layer.inspector_dock.children().is_empty();
                (changed.then_some(dock_rect), show)
            } else {
                layer.inspector_dock_rect = None;
                (None, false)
            };

            let host_size_changed = layer.last_host_size != Some((width, height))
                || (layer.content_host.is_mapped()
                    && (layer.content_host.allocated_width() != width
                        || layer.content_host.allocated_height() != height));
            if host_size_changed {
                layer.last_host_size = Some((width, height));
            }

            let hosted_id = layer.responsive_stage.hosted_tab;
            let views: Vec<_> = layer
                .content_views
                .iter()
                .map(|(&id, view)| {
                    if hosted_id == Some(id) {
                        return (id, view.clone(), None, false, true);
                    }
                    let rect = visible
                        .iter()
                        .find(|(visible_id, _)| *visible_id == id)
                        .map(|(_, rect)| *rect);
                    let changed = rect
                        .is_some_and(|rect| layer.content_bounds.insert(id, rect) != Some(rect));
                    (id, view.clone(), rect, changed, false)
                })
                .collect();

            Some((
                layer.content_host.clone(),
                layer.content_fixed.clone(),
                host_size_changed,
                layer.topbar.clone(),
                layer.inspector_dock.clone(),
                dock_changed,
                dock_show,
                layer.responsive_stage.scroller.clone(),
                layer.responsive_stage.viewport.clone(),
                layer.responsive_stage.frame_fixed.clone(),
                prev_hosted_wv,
                next_hosted_wv,
                stage_rect_changed,
                stage_size_changed,
                stage_offset_x,
                views,
            ))
        })
        else {
            return;
        };

        if host_size_changed {
            host.set_size_request(width, height);
            fixed.set_size_request(width, height);
        }
        let want_host_visible = !visible.is_empty() || dock_show;
        let host_visibility_changed = host.is_visible() != want_host_visible;
        if host_visibility_changed {
            host.set_visible(want_host_visible);
        }

        // Reparent any WebView leaving the responsive stage back into `content_fixed`.
        if let Some((old_wv, zoom)) = prev_hosted_wv {
            if old_wv.parent().is_some_and(|p| p == stage_frame) {
                stage_frame.remove(&old_wv);
            }
            if old_wv.parent().is_none() {
                fixed.put(&old_wv, 0, 0);
            }
            if let Some(zoom) = zoom {
                old_wv.set_zoom_level(zoom);
            }
        }

        // Host the responsive target WebView inside the 1:1 scrollable stage when active.
        if let Some((resp_wv, newly_hosted)) = next_hosted_wv {
            if newly_hosted {
                if let Some(parent) = resp_wv.parent()
                    && let Ok(container) = glib::object::Cast::downcast::<gtk::Container>(parent)
                {
                    container.remove(&resp_wv);
                }
                stage_frame.put(&resp_wv, stage_offset_x, 0);
                // One allocated logical pixel corresponds to one CSS pixel in the test viewport.
                resp_wv.set_zoom_level(1.0);
                stage_scroller.hadjustment().set_value(0.0);
                stage_scroller.vadjustment().set_value(0.0);
            }
            if let Some(rect) = stage_rect_changed {
                stage_scroller.set_size_request(
                    rect.width.round().max(1.0) as i32,
                    rect.height.round().max(1.0) as i32,
                );
                fixed.move_(
                    &stage_scroller,
                    rect.x.round() as i32,
                    rect.y.round() as i32,
                );
                stage_scroller.queue_resize();
            }
            if let Some((rw, rh)) = stage_size_changed {
                resp_wv.set_size_request(rw, rh);
                stage_frame.set_size_request(rw, rh);
                stage_frame.move_(&resp_wv, stage_offset_x, 0);
                resp_wv.queue_resize();
                stage_frame.queue_resize();
                stage_scroller.queue_resize();
            }
            stage_viewport.show();
            stage_frame.show();
            if !resp_wv.is_visible() {
                resp_wv.show();
            }
            if !stage_scroller.is_visible() {
                stage_scroller.show();
            }
        } else if stage_scroller.is_visible() {
            stage_scroller.hide();
        }

        let mut focus_view = topbar;
        let mut any_newly_shown = false;
        let mut hidden_views = Vec::new();

        // Pass 1: show, resize (if needed), and raise visible views BEFORE touching inactive views
        // so switching tabs never exposes an empty background frame.
        for (id, view, rect, changed, in_responsive) in views {
            if in_responsive {
                if id == active {
                    focus_view = view;
                }
                continue;
            }
            if let Some(rect) = rect {
                let target_w = rect.width.round().max(1.0) as i32;
                let target_h = rect.height.round().max(1.0) as i32;
                let (req_w, req_h) = view.size_request();
                let alloc_mismatch = view.is_mapped()
                    && (view.allocated_width() != target_w || view.allocated_height() != target_h);
                let needs_bounds =
                    changed || req_w != target_w || req_h != target_h || alloc_mismatch;
                let was_visible = view.is_visible();
                view.set_can_focus(true);
                if needs_bounds {
                    view.set_size_request(target_w, target_h);
                    fixed.move_(&view, rect.x.round() as i32, rect.y.round() as i32);
                    view.queue_resize();
                }
                if !was_visible {
                    view.show();
                    any_newly_shown = true;
                }
                if id == active {
                    if let Some(gdk_win) = view.window() {
                        gdk_win.raise();
                    }
                    focus_view = view;
                }
            } else {
                hidden_views.push((id, view));
            }
        }

        // Pass 2: always hide non-active background webviews so WebKitGTK transitions them to
        // `visibilityState = "hidden"`, pausing background rAF/animations and releasing off-screen
        // GPU backing tiles (drastically reducing background CPU & RAM while keeping tabs live).
        for (_id, view) in hidden_views {
            view.set_can_focus(false);
            if view.is_visible() {
                view.hide();
            }
        }

        if let Some(rect) = dock_changed {
            inspector_dock.set_size_request(
                rect.width.round().max(1.0) as i32,
                rect.height.round().max(1.0) as i32,
            );
            fixed.move_(
                &inspector_dock,
                rect.x.round() as i32,
                rect.y.round() as i32,
            );
            inspector_dock.queue_resize();
        }
        if dock_show {
            if !inspector_dock.is_visible() {
                inspector_dock.show();
                any_newly_shown = true;
            }
        } else if inspector_dock.is_visible() {
            inspector_dock.hide();
        }

        if host_visibility_changed || any_newly_shown || dock_show {
            enforce_chrome_z_order(&win);
        }
        if focus {
            focus_view.grab_focus();
        }
    });
}

#[cfg(target_os = "linux")]
fn clear_linux_inspector_dock(win: &str, tab_id: Option<u64>) {
    use gtk::prelude::{ContainerExt, WidgetExt};
    let dock = CONTENT_LAYERS.with(|cell| {
        let mut borrow = cell.borrow_mut();
        let layer = borrow.get_mut(win)?;
        if let Some(expected) = tab_id
            && layer.inspector_dock_tab != Some(expected)
        {
            return None;
        }
        layer.inspector_dock_tab = None;
        layer.inspector_dock_rect = None;
        Some(layer.inspector_dock.clone())
    });
    if let Some(dock) = dock {
        for child in dock.children() {
            dock.remove(&child);
        }
        dock.hide();
    }
}

#[cfg(target_os = "linux")]
fn dock_linux_inspector_widget(
    app: &AppHandle,
    win: &str,
    tab_id: u64,
    iwv: &webkit2gtk::WebViewBase,
    dock_rect: LogicalRect,
) -> bool {
    use gtk::prelude::{BoxExt, Cast, ContainerExt, FixedExt, ObjectType, WidgetExt};

    let handles = CONTENT_LAYERS.with(|cell| {
        let mut borrow = cell.borrow_mut();
        let layer = borrow.get_mut(win)?;
        layer.inspector_dock_tab = Some(tab_id);
        layer.inspector_dock_rect = Some(dock_rect);
        Some((
            layer.content_host.clone(),
            layer.content_fixed.clone(),
            layer.inspector_dock.clone(),
        ))
    });
    let Some((content_host, content_fixed, inspector_dock)) = handles else {
        return false;
    };

    for child in inspector_dock.children() {
        if child != *iwv.upcast_ref::<gtk::Widget>() {
            inspector_dock.remove(&child);
        }
    }
    if let Some(parent) = iwv.parent()
        && parent != inspector_dock
        && let Ok(container) = parent.downcast::<gtk::Container>()
    {
        container.remove(iwv);
    }
    if iwv.parent().is_none() {
        inspector_dock.pack_start(iwv, true, true, 0);
    }

    let ptr_key = iwv.as_ptr() as usize;
    let should_hook = INSPECTOR_VIEW_HOOKED.with(|cell| cell.borrow_mut().insert(ptr_key));
    if should_hook {
        let wl = win.to_string();
        iwv.connect_map(move |_| enforce_chrome_z_order(&wl));

        let app_for_click = app.clone();
        let w_for_click = win.to_string();
        iwv.connect_button_press_event(move |_, _| {
            let should_dismiss = app_for_click
                .state::<ShellState>()
                .snapshot_for(&w_for_click)
                .is_some_and(|snap| snap.tools_visible || snap.active_overlay.is_some());
            if should_dismiss {
                let state = app_for_click.state::<ShellState>();
                dismiss_tools_and_overlays(&app_for_click, &state, &w_for_click);
            }
            glib::Propagation::Proceed
        });
    }

    inspector_dock.set_size_request(
        dock_rect.width.round().max(1.0) as i32,
        dock_rect.height.round().max(1.0) as i32,
    );
    content_fixed.move_(
        &inspector_dock,
        dock_rect.x.round() as i32,
        dock_rect.y.round() as i32,
    );
    content_host.show();
    iwv.show();
    inspector_dock.show();
    inspector_dock.queue_resize();
    enforce_chrome_z_order(win);
    true
}

#[cfg(target_os = "linux")]
fn close_linux_inspector(app: &AppHandle, win: &str, tab_id: u64) {
    let win_label = win.to_string();
    let _ = app.run_on_main_thread(move || {
        use webkit2gtk::{WebInspectorExt, WebViewExt};
        INSPECTOR_DETACHING_TABS.with(|cell| {
            cell.borrow_mut().remove(&tab_id);
        });
        INSPECTOR_FORCE_DETACH_TABS.with(|cell| {
            cell.borrow_mut().remove(&tab_id);
        });
        clear_linux_inspector_dock(&win_label, Some(tab_id));
        let wv = CONTENT_LAYERS.with(|cell| {
            cell.borrow()
                .get(&win_label)
                .and_then(|layer| layer.content_views.get(&tab_id).cloned())
        });
        if let Some(wv) = wv
            && let Some(inspector) = wv.inspector()
        {
            let is_open = INSPECTOR_OPEN_TABS.with(|cell| cell.borrow().contains(&tab_id))
                || inspector.is_attached();
            INSPECTOR_OPEN_TABS.with(|cell| {
                cell.borrow_mut().remove(&tab_id);
            });
            if is_open {
                inspector.close();
            }
        }
    });
}

#[cfg(not(target_os = "linux"))]
fn close_linux_inspector(app: &AppHandle, _win: &str, tab_id: u64) {
    if let Some(view) = app.get_webview(&content_label(tab_id)) {
        view.close_devtools();
    }
}

#[cfg(target_os = "linux")]
fn detach_linux_inspector(app: &AppHandle, win: &str, tab_id: u64) {
    let win_label = win.to_string();
    let _ = app.run_on_main_thread(move || {
        use webkit2gtk::{WebInspectorExt, WebViewExt};
        INSPECTOR_DETACHING_TABS.with(|cell| {
            cell.borrow_mut().insert(tab_id);
        });
        INSPECTOR_FORCE_DETACH_TABS.with(|cell| {
            cell.borrow_mut().insert(tab_id);
        });
        clear_linux_inspector_dock(&win_label, Some(tab_id));
        let wv = CONTENT_LAYERS.with(|cell| {
            cell.borrow()
                .get(&win_label)
                .and_then(|layer| layer.content_views.get(&tab_id).cloned())
        });
        if let Some(wv) = wv
            && let Some(inspector) = wv.inspector()
            && inspector.is_attached()
        {
            inspector.detach();
        }
    });
}

#[cfg(not(target_os = "linux"))]
fn detach_linux_inspector(_app: &AppHandle, _win: &str, _tab_id: u64) {}

#[cfg(target_os = "linux")]
fn remove_linux_content_tab(app: &AppHandle, win: &str, id: u64, destroy_widget: bool) {
    let win_label = win.to_string();
    let _ = app.run_on_main_thread(move || {
        use gtk::prelude::{ContainerExt, WidgetExt};
        use webkit2gtk::{WebInspectorExt, WebViewExt};

        BYPASS_RELOAD_ON_COMMIT.with(|cell| {
            cell.borrow_mut().remove(&id);
        });
        LAST_SPELL_CONTEXT.with(|cell| {
            cell.borrow_mut().remove(&(win_label.clone(), id));
        });
        INSPECTOR_OPEN_TABS.with(|cell| {
            cell.borrow_mut().remove(&id);
        });
        INSPECTOR_HOOKED_TABS.with(|cell| {
            cell.borrow_mut().remove(&id);
        });
        INSPECTOR_DETACHING_TABS.with(|cell| {
            cell.borrow_mut().remove(&id);
        });
        INSPECTOR_FORCE_DETACH_TABS.with(|cell| {
            cell.borrow_mut().remove(&id);
        });
        {
            use webkit2gtk::PermissionRequestExt;
            let stale: Vec<webkit2gtk::PermissionRequest> =
                PENDING_PERMISSION_REQUESTS.with(|cell| {
                    let mut map = cell.borrow_mut();
                    let ids: Vec<u64> = map
                        .iter()
                        .filter_map(|(&pid, entry)| {
                            (entry.win == win_label && entry.tab_id == id).then_some(pid)
                        })
                        .collect();
                    ids.into_iter()
                        .filter_map(|pid| map.remove(&pid).map(|e| e.request))
                        .collect()
                });
            for req in stale {
                req.deny();
            }
        }
        clear_linux_inspector_dock(&win_label, Some(id));
        let removed = CONTENT_LAYERS.with(|cell| {
            let mut borrow = cell.borrow_mut();
            let layer = borrow.get_mut(&win_label)?;
            layer.content_bounds.remove(&id);
            let wv = layer.content_views.remove(&id);
            let stage_cleanup = if layer.responsive_stage.hosted_tab == Some(id) {
                layer.responsive_stage.hosted_tab = None;
                layer.responsive_stage.last_stage_rect = None;
                layer.responsive_stage.last_viewport_size = None;
                layer.responsive_stage.saved_page_zoom = None;
                Some((
                    layer.responsive_stage.frame_fixed.clone(),
                    layer.responsive_stage.scroller.clone(),
                ))
            } else {
                None
            };
            Some((wv, stage_cleanup))
        });
        if let Some((wv, stage_cleanup)) = removed {
            if let Some(ref wv) = wv {
                if let Some(inspector) = wv.inspector() {
                    inspector.close();
                }
                if let Some((frame_fixed, scroller)) = stage_cleanup {
                    if wv.parent().is_some_and(|p| p == frame_fixed) {
                        frame_fixed.remove(wv);
                    }
                    scroller.hide();
                }
            }
            if destroy_widget && let Some(wv) = wv {
                remove_view_from_web_process_pool(&wv);
                use gtk::prelude::WidgetExtManual;
                unsafe {
                    wv.destroy();
                }
            } else if let Some(ref wv) = wv {
                remove_view_from_web_process_pool(wv);
            }
        }
    });
}

#[cfg(target_os = "linux")]
fn remove_linux_window_layer(app: &AppHandle, win: &str) {
    let win_label = win.to_string();
    let _ = app.run_on_main_thread(move || {
        let removed_views: Vec<webkit2gtk::WebView> = CONTENT_LAYERS.with(|cell| {
            cell.borrow_mut()
                .remove(&win_label)
                .map(|layer| layer.content_views.into_values().collect())
                .unwrap_or_default()
        });
        for wv in &removed_views {
            remove_view_from_web_process_pool(wv);
        }
        LAST_SPELL_CONTEXT.with(|cell| {
            cell.borrow_mut().retain(|(w, _), _| w != &win_label);
        });
        tab_drag::linux::detach_window(&win_label);
    });
}

#[cfg(target_os = "linux")]
pub(crate) fn with_linux_content_tab(
    app: &AppHandle,
    win: &str,
    id: u64,
    f: impl FnOnce(webkit2gtk::WebView) + Send + 'static,
) {
    let win_label = win.to_string();
    let _ = app.run_on_main_thread(move || {
        let wv = CONTENT_LAYERS.with(|cell| {
            cell.borrow()
                .get(&win_label)
                .and_then(|layer| layer.content_views.get(&id).cloned())
        });
        if let Some(wv) = wv {
            f(wv);
        }
    });
}

fn apply_all_bounds(app: &AppHandle, win: &str, snapshot: &ShellSnapshot) {
    #[cfg(target_os = "linux")]
    {
        sync_linux_content_views(app, win, snapshot, false);
        apply_chrome_bounds(app, win, snapshot);
    }
    #[cfg(not(target_os = "linux"))]
    {
        let _ = snapshot;
        sync_non_linux_layers(app, win);
    }
}

fn apply_chrome_bounds(app: &AppHandle, win: &str, snapshot: &ShellSnapshot) {
    let chrome_surface = chrome_surface_bounds(snapshot);
    let topbar_label = topbar_label_for_window(win);
    let _ = apply_webview_bounds(app, &topbar_label, chrome_surface);
    sync_chrome_input_from_state(app, win);
}

fn update_shell_viewport_and_fullscreen(
    app: &AppHandle,
    win: &str,
    metrics: Option<ViewportMetrics>,
    fullscreen: Option<bool>,
) {
    let state = app.state::<ShellState>();
    let (updated, unchanged_snapshot) = {
        let mut browser = state.browser.lock().expect("shell state lock poisoned");
        let Some(inner) = browser.windows.get_mut(win) else {
            return;
        };
        let viewport_changed = metrics.is_some_and(|m| inner.snapshot.viewport != m);
        let fs_changed = fullscreen.is_some_and(|fs| inner.snapshot.fullscreen != fs);
        if !viewport_changed && !fs_changed {
            (None, Some(inner.snapshot.clone()))
        } else {
            if let Some(m) = metrics {
                inner.snapshot.viewport = m;
            }
            if let Some(fs) = fullscreen {
                inner.snapshot.fullscreen = fs;
                if fs {
                    inner.tools_requested = false;
                    inner.snapshot.active_overlay = None;
                }
            }
            (
                recompute_window_in_browser(&mut browser, win, &state.home_url),
                None,
            )
        }
    };
    if let Some((snapshot, plan)) = updated {
        if let Some(tab_id) = plan.close_inspector_tab {
            close_linux_inspector(app, win, tab_id);
        }
        if let Some(tab_id) = plan.detach_inspector_tab {
            detach_linux_inspector(app, win, tab_id);
        }
        apply_all_bounds(app, win, &snapshot);
        emit_shell_state(app, win, &snapshot);
        #[cfg(target_os = "linux")]
        backdrop::notify_state_changed(app, win);
    } else if let Some(snapshot) = unchanged_snapshot {
        #[cfg(target_os = "linux")]
        ensure_linux_content_bounds_synced(app, win, &snapshot);
        #[cfg(not(target_os = "linux"))]
        let _ = snapshot;
    }
}

fn update_shell_viewport(app: &AppHandle, win: &str, metrics: ViewportMetrics) {
    update_shell_viewport_and_fullscreen(app, win, Some(metrics), None);
}

#[cfg(target_os = "linux")]
fn ensure_linux_content_bounds_synced(app: &AppHandle, win: &str, snapshot: &ShellSnapshot) {
    let visible = snapshot.visible_web_tabs();
    if visible.is_empty() {
        return;
    }
    let viewport = snapshot.viewport;
    let needs_sync = CONTENT_LAYERS.with(|cell| {
        use gtk::prelude::WidgetExt;
        let Ok(layers) = cell.try_borrow() else {
            return false;
        };
        let Some(layer) = layers.get(win) else {
            return false;
        };
        let vw = viewport.width.round().max(1.0) as i32;
        let vh = viewport.height.round().max(1.0) as i32;
        if layer.last_host_size != Some((vw, vh)) {
            return true;
        }
        visible.iter().any(|(id, rect)| {
            let Some(view) = layer.content_views.get(id) else {
                return false;
            };
            let target_w = rect.width.round().max(1.0) as i32;
            let target_h = rect.height.round().max(1.0) as i32;
            let (req_w, req_h) = view.size_request();
            layer.content_bounds.get(id) != Some(rect)
                || req_w != target_w
                || req_h != target_h
                || (view.is_mapped()
                    && (view.allocated_width() != target_w || view.allocated_height() != target_h))
        })
    });
    if needs_sync {
        sync_linux_content_views(app, win, snapshot, false);
    }
}

#[cfg(target_os = "linux")]
fn observe_linux_window_allocation(app: &AppHandle, win: &str, window: &tauri::Window) {
    use gtk::prelude::WidgetExt;
    use std::cell::Cell;

    let Ok(gtk_window) = window.gtk_window() else {
        return;
    };
    let app = app.clone();
    let win = win.to_string();
    let pending_viewport = Rc::new(Cell::new(None::<ViewportMetrics>));
    let pending_fullscreen = Rc::new(Cell::new(None::<bool>));
    let flush_scheduled = Rc::new(Cell::new(false));
    let schedule_flush = {
        let app = app.clone();
        let win = win.clone();
        let pending_viewport = Rc::clone(&pending_viewport);
        let pending_fullscreen = Rc::clone(&pending_fullscreen);
        let flush_scheduled = Rc::clone(&flush_scheduled);
        move || {
            if flush_scheduled.replace(true) {
                return;
            }
            let app = app.clone();
            let win = win.clone();
            let pending_viewport = Rc::clone(&pending_viewport);
            let pending_fullscreen = Rc::clone(&pending_fullscreen);
            let flush_scheduled = Rc::clone(&flush_scheduled);
            glib::idle_add_local_once(move || {
                flush_scheduled.set(false);
                let vp = pending_viewport.take();
                let fs = pending_fullscreen.take();
                if vp.is_some() || fs.is_some() {
                    update_shell_viewport_and_fullscreen(&app, &win, vp, fs);
                }
            });
        }
    };
    let queue_viewport = {
        let pending_viewport = Rc::clone(&pending_viewport);
        let schedule_flush = schedule_flush.clone();
        move |width: i32, height: i32, scale: i32| {
            if width <= 1 || height <= 1 {
                return;
            }
            let viewport = ViewportMetrics {
                width: f64::from(width),
                height: f64::from(height),
                scale_factor: f64::from(scale.max(1)),
            };
            pending_viewport.set(Some(viewport));
            schedule_flush();
        }
    };
    let on_scale = queue_viewport.clone();
    let on_map = queue_viewport.clone();
    // GTK configure events can describe a child surface, such as a WebKit form validation
    // tooltip. Only the toplevel widget's allocation describes the browser viewport.
    gtk_window.connect_size_allocate(move |widget, allocation| {
        queue_viewport(
            allocation.width(),
            allocation.height(),
            widget.scale_factor(),
        );
    });
    gtk_window.connect_scale_factor_notify(move |widget| {
        on_scale(
            widget.allocated_width(),
            widget.allocated_height(),
            widget.scale_factor(),
        );
    });
    gtk_window.connect_map(move |widget| {
        on_map(
            widget.allocated_width(),
            widget.allocated_height(),
            widget.scale_factor(),
        );
    });

    gtk_window.connect_window_state_event(move |widget, event| {
        if event.changed_mask().contains(gdk::WindowState::FULLSCREEN) {
            let is_fs = event
                .new_window_state()
                .contains(gdk::WindowState::FULLSCREEN);
            let w = widget.allocated_width();
            let h = widget.allocated_height();
            if w > 1 && h > 1 {
                pending_viewport.set(Some(ViewportMetrics {
                    width: f64::from(w),
                    height: f64::from(h),
                    scale_factor: f64::from(widget.scale_factor().max(1)),
                }));
            }
            pending_fullscreen.set(Some(is_fs));
            schedule_flush();
        }
        glib::Propagation::Proceed
    });
}

#[derive(Default)]
struct SurfaceSyncPlan {
    chrome_bounds_changed: bool,
    content_bounds_changed: bool,
    input_region_changed: bool,
    backdrop_relevant_changed: bool,
    close_inspector_tab: Option<u64>,
    detach_inspector_tab: Option<u64>,
}

#[allow(clippy::too_many_arguments)]
fn recompute_layout_and_visibility(
    inner: &mut ShellInner,
    workspace_store: &mut WorkspaceStore,
    quick_sites_store: &QuickSiteStore,
    pinned_projects: &PinnedProjectStore,
    downloads: &DownloadStore,
    history: &HistoryStore,
    preferences: &UserPreferences,
    wallpapers: &WallpaperStore,
    shields: &ShieldsStore,
    site_permissions: &SitePermissionsStore,
    home_url: &str,
) -> SurfaceSyncPlan {
    let active_overlay = inner.snapshot.active_overlay;
    let sidebar_open = active_overlay == Some(ActiveOverlay::Sidebar);
    let active_popup = active_overlay.filter(|o| o.is_toolbar_popup());
    let layout = inner.snapshot.browser_layout;
    let app_mode = inner.snapshot.app_mode;
    let is_docked = layout.is_docked() && !app_mode;
    let tab_count = inner.snapshot.tabs.len();
    let vw = inner.snapshot.viewport.width;
    let vh = inner.snapshot.viewport.height;
    let fullscreen = inner.snapshot.fullscreen;
    let tools_visible =
        (is_docked && !fullscreen) || inner.tools_requested || active_overlay.is_some();
    let next_topbar = compute_topbar_rect_for_layout(
        vw,
        vh,
        layout,
        preferences.vertical_tabs,
        tab_count,
        tools_visible,
        app_mode,
    );
    let mut base_content = tab_layout::content_rect_for_layout(
        vw,
        vh,
        layout,
        preferences.vertical_tabs,
        tab_count,
        fullscreen,
        app_mode,
    );
    let effective_banner_height = if fullscreen {
        0.0
    } else {
        inner.banner_height.clamp(0.0, 120.0)
    };
    if effective_banner_height > 0.0 {
        let next_y = (base_content.y + effective_banner_height).min((vh - 1.0).max(0.0));
        let delta = (next_y - base_content.y).max(0.0);
        base_content.y = next_y;
        base_content.height = (base_content.height - delta).max(1.0);
    }
    inner.snapshot.banner_height = effective_banner_height;
    let target_panel_top = layout::panel_top_for_layout(
        layout,
        preferences.vertical_tabs,
        tab_count,
        fullscreen,
        app_mode,
    ) + effective_banner_height;
    let y_shift = 128.0 - target_panel_top;
    let place_above_content = |rect: LogicalRect| LogicalRect {
        x: base_content.x + rect.x,
        y: (rect.y - y_shift).max(0.0),
        ..rect
    };
    let next_sidebar = place_above_content(compute_sidebar_rect(base_content.width, vh));
    let next_popup = match active_popup {
        Some(popup_kind) => {
            place_above_content(compute_popup_rect(base_content.width, vh, popup_kind))
        }
        None => inner.snapshot.popup_rect,
    };

    let prev_chrome_surface = chrome_surface_bounds(&inner.snapshot);
    let prev_inspector = inner.snapshot.inspector.clone();
    let orientation_changed = inner.snapshot.preferences.vertical_tabs != preferences.vertical_tabs;
    let next_active_page = tab_page_for(inner, inner.snapshot.active_tab);
    let next_is_new_tab = matches!(next_active_page, ShellPage::NewTab);
    let prev_is_internal = inner.snapshot.active_page.is_internal();
    let next_is_internal = next_active_page.is_internal();

    let visible_split = inner.snapshot.visible_split();
    let mut close_inspector_tab = None;
    let mut detach_inspector_tab = None;
    let (next_content, next_inspector) = if let Some(mut insp) = inner.inspector_state {
        let target_still_active_web = insp.tab_id == inner.snapshot.active_tab
            && !next_is_internal
            && inner.snapshot.tabs.iter().any(|t| t.id == insp.tab_id);
        if !target_still_active_web {
            inner.inspector_state = None;
            close_inspector_tab = Some(insp.tab_id);
            (base_content, None)
        } else {
            let layout = compute_inspector_layout(
                base_content,
                insp,
                preferences.inspector_dock_width,
                visible_split,
            );
            if layout.forced_detach {
                insp.docked = false;
                inner.inspector_state = Some(insp);
                detach_inspector_tab = Some(insp.tab_id);
            }
            (layout.content_rect, Some(layout.snapshot))
        }
    } else {
        (base_content, None)
    };

    let inspector_changed = prev_inspector != next_inspector;
    let content_bounds_changed = inner.snapshot.content_rect != next_content || inspector_changed;

    let prev_tools = inner.snapshot.tools_visible;
    let prev_sidebar_surface = inner.snapshot.sidebar_surface_visible;
    let prev_popup_surface = inner.snapshot.popup_surface_visible;
    let prev_find_visible = inner.snapshot.find_in_page.visible;
    let prev_qr_visible = inner.snapshot.qr_dialog.is_some();
    let prev_active_unloaded = inner
        .snapshot
        .tabs
        .iter()
        .any(|t| t.id == inner.snapshot.active_tab && t.is_unloaded);
    let next_qr_dialog = inner.qr_dialog_requested.clone();
    let next_qr_visible = next_qr_dialog.is_some();
    if !next_qr_visible {
        inner.pending_qr_png = None;
    }

    let next_find_visible = inner.find_requested && !next_is_internal;
    if !next_find_visible {
        inner.find_requested = false;
        inner.snapshot.find_in_page = FindInPageState::default();
    } else {
        inner.snapshot.find_in_page.visible = true;
    }
    if !tools_visible || active_overlay.is_some() || next_find_visible || next_qr_visible {
        inner.suggestions_open = false;
    }

    inner.wallpaper_state.observe_active_page(
        inner.snapshot.active_tab,
        next_is_new_tab,
        wallpapers.mode(),
    );

    inner.snapshot.revision += 1;
    inner.snapshot.tools_visible = tools_visible;
    if tools_visible {
        inner.snapshot.tools_surface_visible = true;
    }
    inner.snapshot.is_new_tab = next_is_new_tab;
    inner.snapshot.active_page = next_active_page;
    inner.snapshot.qr_dialog = next_qr_dialog;

    for tab in &mut inner.snapshot.tabs {
        let page = if let Some(explicit) = inner.tab_pages.get(&tab.id) {
            explicit.clone()
        } else if inner.navigated_tabs.contains(&tab.id) {
            ShellPage::Web
        } else {
            ShellPage::NewTab
        };
        tab.page_kind = page.kind_str().to_string();
        tab.favicon_data_url = inner.tab_favicons.get(&tab.id).cloned();
        tab.is_unloaded = inner.pending_restore_urls.contains_key(&tab.id);
        if page.is_internal() {
            tab.committed_url = None;
        }
        tab.site_muted = tab
            .committed_url
            .as_deref()
            .and_then(site_origin)
            .is_some_and(|origin| preferences.muted_origins.contains(&origin));
        match page {
            ShellPage::NewTab => {
                tab.title = "New tab".to_string();
                tab.url.clear();
                tab.is_loading = false;
            }
            ShellPage::Downloads => {
                tab.title = "Downloads".to_string();
                tab.url = "nimble://downloads".to_string();
                tab.is_loading = false;
            }
            ShellPage::History => {
                tab.title = "History".to_string();
                tab.url = "nimble://history".to_string();
                tab.is_loading = false;
            }
            ShellPage::Settings => {
                tab.title = "Settings".to_string();
                tab.url = "nimble://settings".to_string();
                tab.is_loading = false;
            }
            ShellPage::PrivacyPolicy => {
                tab.title = "Privacy Policy".to_string();
                tab.url = "nimble://privacy-policy".to_string();
                tab.is_loading = false;
            }
            ShellPage::LegalTerms => {
                tab.title = "Legal Terms".to_string();
                tab.url = "nimble://legal-terms".to_string();
                tab.is_loading = false;
            }
            ShellPage::PdfViewer { filename, path, .. } => {
                tab.title = filename;
                tab.url = path;
                tab.is_loading = false;
            }
            ShellPage::Web => {
                let navigation = if tab.id == inner.snapshot.active_tab {
                    Some(&inner.snapshot.navigation)
                } else {
                    inner.background_navigation.get(&tab.id)
                };
                if let Some(navigation) = navigation {
                    tab.url = navigation.url.clone();
                    tab.is_loading = !tab.is_unloaded && navigation.is_loading;
                    tab.title = if is_home_url(home_url, &navigation.url) {
                        "New tab".to_string()
                    } else if navigation.title.is_empty() {
                        fallback_title_for_url(&navigation.url)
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
    inner.snapshot.inspector = next_inspector;
    inner.snapshot.sidebar_rect = next_sidebar;
    inner.snapshot.popup_rect = next_popup;
    inner.snapshot.navigation.search_provider = preferences.search_provider;
    for bg_nav in inner.background_navigation.values_mut() {
        bg_nav.search_provider = preferences.search_provider;
    }
    inner.snapshot.active_zoom_percent = inner
        .tab_zooms
        .get(&inner.snapshot.active_tab)
        .copied()
        .unwrap_or(DEFAULT_ZOOM_PERCENT);
    inner.snapshot.preferences = preferences.clone();
    let needs_downloads = matches!(inner.snapshot.active_page, ShellPage::Downloads)
        || active_popup == Some(ActiveOverlay::Downloads);
    if needs_downloads {
        inner.snapshot.downloads = downloads.items();
    } else {
        inner.snapshot.downloads.clear();
    }
    inner.snapshot.has_active_download = downloads.has_active();
    inner.snapshot.aggregate_download_progress = downloads.aggregate_progress();
    inner.snapshot.can_reopen_closed_tab = !inner.closed_tabs.is_empty();
    inner.snapshot.closed_tabs = inner
        .closed_tabs
        .recent()
        .into_iter()
        .take(15)
        .map(|entry| ClosedTabSummary {
            title: entry.tab.title.clone(),
            url: entry.tab.url.clone(),
            page_kind: entry.tab.page_kind.clone(),
            favicon_data_url: entry.tab.favicon_data_url.clone(),
            closed_at_ms: entry.closed_at_ms,
        })
        .collect();
    if inner.private_session_id.is_none() {
        if inner.sync_with_workspace {
            let live_session = build_persisted_session(inner);
            workspace_store.sync_live_tabs(live_session.tabs, live_session.active_index);
        }
        inner.snapshot.workspaces = workspace_store.summaries();
        inner.snapshot.active_workspace_id = workspace_store.active_workspace_id.clone();
        if matches!(inner.snapshot.active_page, ShellPage::History) {
            inner.snapshot.history = history.entries();
        } else {
            inner.snapshot.history.clear();
        }
        if sidebar_open {
            inner.snapshot.quick_sites = quick_sites_store.top_sites();
        } else {
            inner.snapshot.quick_sites.clear();
        }
        inner.snapshot.pinned_projects = pinned_projects.list();
    } else {
        inner.snapshot.workspaces.clear();
        inner.snapshot.active_workspace_id = None;
        inner.snapshot.history.clear();
        inner.snapshot.quick_sites.clear();
        inner.snapshot.pinned_projects.clear();
    }
    inner.snapshot.wallpaper_count = wallpapers.defaults_count();
    inner.snapshot.wallpaper = inner.wallpaper_state.snapshot(wallpapers);
    let active_host = if matches!(inner.snapshot.active_page, ShellPage::Web) {
        host_from_url(&inner.snapshot.navigation.url)
    } else {
        None
    };
    let active_tab_stats = inner.tab_shields.get(&inner.snapshot.active_tab);
    inner.snapshot.shields = shields.snapshot_for(active_host.as_deref(), active_tab_stats);
    inner.snapshot.site_permissions = if inner.private_session_id.is_none()
        && matches!(inner.snapshot.active_page, ShellPage::Settings)
    {
        site_permissions.entries()
    } else {
        Vec::new()
    };
    let active_tab_ids: HashSet<u64> = inner.snapshot.tabs.iter().map(|t| t.id).collect();
    inner
        .pending_permission_prompts
        .retain(|p| active_tab_ids.contains(&p.tab_id));
    if inner
        .pending_save_password_prompt
        .as_ref()
        .is_some_and(|p| !active_tab_ids.contains(&p.tab_id))
    {
        inner.pending_save_password_prompt = None;
    }
    let prev_prompt_visible = inner.snapshot.permission_prompt.is_some();
    inner.snapshot.permission_prompt = if matches!(inner.snapshot.active_page, ShellPage::Web) {
        inner
            .pending_permission_prompts
            .iter()
            .find(|p| p.tab_id == inner.snapshot.active_tab)
            .cloned()
    } else {
        None
    };
    let prev_save_pw_visible = inner.snapshot.save_password_prompt.is_some();
    inner.snapshot.save_password_prompt = if matches!(inner.snapshot.active_page, ShellPage::Web)
        && inner.private_session_id.is_none()
    {
        inner
            .pending_save_password_prompt
            .as_ref()
            .filter(|p| p.tab_id == inner.snapshot.active_tab)
            .cloned()
    } else {
        None
    };

    let prev_close_prompt_visible = inner.snapshot.close_window_prompt.is_some();
    inner.snapshot.close_window_prompt = inner.pending_close_prompt.clone();

    if sidebar_open {
        inner.snapshot.sidebar_surface_visible = true;
    }
    if active_popup.is_some() {
        inner.snapshot.popup_surface_visible = true;
    }

    let next_chrome_surface = chrome_surface_bounds(&inner.snapshot);
    let chrome_bounds_changed = prev_chrome_surface != next_chrome_surface;
    let next_qr_visible = inner.snapshot.qr_dialog.is_some();
    let next_prompt_visible = inner.snapshot.permission_prompt.is_some();
    let next_save_pw_visible = inner.snapshot.save_password_prompt.is_some();
    let next_close_prompt_visible = inner.snapshot.close_window_prompt.is_some();
    let next_active_unloaded = inner
        .snapshot
        .tabs
        .iter()
        .any(|t| t.id == inner.snapshot.active_tab && t.is_unloaded);

    let input_region_changed = prev_tools != tools_visible
        || prev_is_internal != next_is_internal
        || prev_active_unloaded != next_active_unloaded
        || prev_sidebar_surface != inner.snapshot.sidebar_surface_visible
        || prev_popup_surface != inner.snapshot.popup_surface_visible
        || prev_find_visible != inner.snapshot.find_in_page.visible
        || prev_qr_visible != next_qr_visible
        || prev_prompt_visible != next_prompt_visible
        || prev_save_pw_visible != next_save_pw_visible
        || prev_close_prompt_visible != next_close_prompt_visible
        || chrome_bounds_changed
        || content_bounds_changed
        || orientation_changed
        || inspector_changed;

    let backdrop_relevant_changed = prev_tools != tools_visible
        || prev_is_internal != next_is_internal
        || prev_sidebar_surface != inner.snapshot.sidebar_surface_visible
        || prev_popup_surface != inner.snapshot.popup_surface_visible
        || prev_find_visible != inner.snapshot.find_in_page.visible
        || prev_qr_visible != next_qr_visible
        || content_bounds_changed;

    SurfaceSyncPlan {
        chrome_bounds_changed,
        content_bounds_changed,
        input_region_changed,
        backdrop_relevant_changed,
        close_inspector_tab,
        detach_inspector_tab,
    }
}

fn recompute_window_in_browser(
    browser: &mut BrowserState,
    win: &str,
    home_url: &str,
) -> Option<(ShellSnapshot, SurfaceSyncPlan)> {
    let BrowserState {
        workspace_store,
        quick_sites_store,
        pinned_projects,
        downloads,
        history,
        preferences,
        wallpapers,
        shields,
        site_permissions,
        passwords,
        private_session,
        windows,
        ..
    } = browser;
    let inner = windows.get_mut(win)?;
    let (downloads, preferences, wallpapers, site_permissions) =
        if let Some(id) = inner.private_session_id {
            let private = private_session
                .as_ref()
                .filter(|session| session.id == id)?;
            inner.snapshot.block_third_party_cookies = private.block_third_party_cookies;
            (
                &private.downloads,
                &private.preferences,
                &private.wallpapers,
                &private.site_permissions,
            )
        } else {
            (&*downloads, &*preferences, &*wallpapers, &*site_permissions)
        };
    inner.snapshot.has_saved_login_for_active_site = if inner.private_session_id.is_none()
        && matches!(inner.snapshot.active_page, ShellPage::Web)
    {
        site_origin(&inner.snapshot.navigation.url)
            .is_some_and(|origin| !passwords.matching_for_origin(&origin).is_empty())
    } else {
        false
    };
    let plan = recompute_layout_and_visibility(
        inner,
        workspace_store,
        quick_sites_store,
        pinned_projects,
        downloads,
        history,
        preferences,
        wallpapers,
        shields,
        site_permissions,
        home_url,
    );
    Some((inner.snapshot.clone(), plan))
}

fn execute_surface_plan(
    app: &AppHandle,
    win: &str,
    snapshot: &ShellSnapshot,
    plan: SurfaceSyncPlan,
) {
    if let Some(tab_id) = plan.close_inspector_tab {
        close_linux_inspector(app, win, tab_id);
    }
    if let Some(tab_id) = plan.detach_inspector_tab {
        detach_linux_inspector(app, win, tab_id);
    }
    #[cfg(target_os = "linux")]
    {
        if plan.content_bounds_changed || plan.input_region_changed {
            sync_linux_content_views(app, win, snapshot, false);
        }
        if plan.chrome_bounds_changed {
            let chrome_surface = chrome_surface_bounds(snapshot);
            let topbar_label = topbar_label_for_window(win);
            let _ = apply_webview_bounds(app, &topbar_label, chrome_surface);
        }
        if plan.input_region_changed {
            sync_chrome_input_from_state(app, win);
        }
        if plan.backdrop_relevant_changed {
            backdrop::notify_state_changed(app, win);
        }
    }
    #[cfg(not(target_os = "linux"))]
    {
        if plan.content_bounds_changed || plan.chrome_bounds_changed || plan.input_region_changed {
            schedule_non_linux_layers(app, win);
        }
    }
}

fn sync_shell_after_mutation(
    app: &AppHandle,
    state: &ShellState,
    win: &str,
    mutator: impl FnOnce(&mut ShellInner),
) -> Option<ShellSnapshot> {
    let (snapshot, plan) = {
        let mut browser = state.browser.lock().expect("shell state lock poisoned");
        let inner = browser.windows.get_mut(win)?;
        mutator(inner);
        recompute_window_in_browser(&mut browser, win, &state.home_url)?
    };

    execute_surface_plan(app, win, &snapshot, plan);
    emit_shell_state(app, win, &snapshot);
    Some(snapshot)
}

fn sync_shared_mutation_and_broadcast(
    app: &AppHandle,
    state: &ShellState,
    primary_win: &str,
    mutator: impl FnOnce(&mut BrowserState),
) -> Option<ShellSnapshot> {
    let updates: Vec<(String, ShellSnapshot, SurfaceSyncPlan)> = {
        let mut browser = state.browser.lock().expect("shell state lock poisoned");
        mutator(&mut browser);
        let labels: Vec<String> = browser.windows.keys().cloned().collect();
        let mut out = Vec::with_capacity(labels.len());
        for label in labels {
            if let Some((snap, plan)) =
                recompute_window_in_browser(&mut browser, &label, &state.home_url)
            {
                out.push((label, snap, plan));
            }
        }
        out
    };

    let mut primary_snapshot = None;
    for (label, snap, plan) in updates {
        execute_surface_plan(app, &label, &snap, plan);
        emit_shell_state(app, &label, &snap);
        if label == primary_win {
            primary_snapshot = Some(snap);
        }
    }
    primary_snapshot
}

fn apply_overlay_selection(
    app: &AppHandle,
    state: &ShellState,
    win: &str,
    next_overlay: Option<ActiveOverlay>,
    focus_opened_overlay: bool,
) -> Option<ShellSnapshot> {
    let snapshot = sync_shell_after_mutation(app, state, win, |inner| {
        inner.snapshot.active_overlay = next_overlay;
    })?;

    if focus_opened_overlay {
        let topbar_label = topbar_label_for_window(win);
        if let Some(topbar) = app.get_webview(&topbar_label) {
            let _ = topbar.set_focus();
        }
        match next_overlay {
            Some(ActiveOverlay::Sidebar) => {
                let _ = app.emit_to(
                    &topbar_label,
                    SHELL_FOCUS_EVENT,
                    FocusDirective {
                        target: "sidebar-drawer".to_string(),
                    },
                );
            }
            Some(popup_kind) if popup_kind.is_toolbar_popup() => {
                let _ = app.emit_to(
                    &topbar_label,
                    SHELL_FOCUS_EVENT,
                    FocusDirective {
                        target: "popup-panel".to_string(),
                    },
                );
            }
            _ => {}
        }
    }

    Some(snapshot)
}

/// Reveals the floating browser controls (and opens the Downloads overlay when requested or when
/// no other overlay is currently active) for a download lifecycle event (start or completion).
/// Users can still dismiss the controls mid-download; progress ticks never re-open them.
fn reveal_browser_controls_for_download(inner: &mut ShellInner, force_downloads_overlay: bool) {
    inner.tools_requested = true;
    if force_downloads_overlay || inner.snapshot.active_overlay.is_none() {
        inner.snapshot.active_overlay = Some(ActiveOverlay::Downloads);
    }
}

fn dismiss_tools_and_overlays(
    app: &AppHandle,
    state: &ShellState,
    win: &str,
) -> Option<ShellSnapshot> {
    let snapshot = sync_shell_after_mutation(app, state, win, |inner| {
        inner.snapshot.active_overlay = None;
        inner.tools_requested = false;
        inner.suggestions_open = false;
    })?;
    if !snapshot.active_page.is_internal() {
        focus_content_tab(app, win, snapshot.active_tab);
    }
    Some(snapshot)
}

fn dismiss_active_overlay_or_tools(
    app: &AppHandle,
    state: &ShellState,
    win: &str,
) -> Option<ShellSnapshot> {
    if let Some(active) = state.snapshot_for(win).and_then(|s| s.active_overlay) {
        let snapshot = apply_overlay_selection(app, state, win, None, false)?;
        let topbar_label = topbar_label_for_window(win);
        if snapshot.tools_visible {
            if let Some(topbar) = app.get_webview(&topbar_label) {
                let _ = topbar.set_focus();
            }
            let _ = app.emit_to(
                &topbar_label,
                SHELL_FOCUS_EVENT,
                FocusDirective {
                    target: active.trigger_focus_target().to_string(),
                },
            );
        } else if !snapshot.active_page.is_internal() {
            focus_content_tab(app, win, snapshot.active_tab);
        }
        return Some(snapshot);
    }

    dismiss_tools_and_overlays(app, state, win)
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
fn attach_webkit_downloads(
    app: &AppHandle,
    context: &webkit2gtk::WebContext,
    profile: Option<u64>,
) {
    use gtk::prelude::{FileChooserExt, NativeDialogExt};
    use webkit2gtk::{DownloadExt, URIRequestExt, URIResponseExt, WebContextExt};

    // wry installs a default download-started handler that auto-saves into ~/Downloads
    // and consumes WebKitDownload::decide-destination before custom handlers can run.
    // Disconnect wry's default handler on this content WebContext so Nimble owns the
    // native Save chooser, live progress, cancellation, and download history.
    if profile.is_none() {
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

            // Intercept inline web PDF responses so they preview seamlessly inside Nimble's built-in
            // PDF viewer (like Chrome/Firefox) rather than forcing a Save dialog.
            let inline_pdf_target = dl.web_view().and_then(|wv| {
                use glib::object::ObjectType;
                let ptr = wv.as_ptr() as usize;
                PENDING_INLINE_PDF_PREVIEWS.with(|map| map.borrow_mut().remove(&ptr))
            });
            if let Some((pdf_win, pdf_tab_id, _pdf_url)) = inline_pdf_target {
                let state = app_for_decide.state::<ShellState>();
                let cache_dir = state.profile_dir.join("pdf-cache");
                let _ = fs::create_dir_all(&cache_dir);
                let safe_name = sanitize_pdf_cache_filename(suggested_filename, &source_url);
                let cache_path =
                    cache_dir.join(format!("preview-{}-{safe_name}", downloads::now_epoch_ms()));
                let cache_path_str = cache_path.to_string_lossy().to_string();
                dl.set_allow_overwrite(true);
                dl.set_destination(&cache_path_str);

                let app_done = app_for_decide.clone();
                let win_done = pdf_win.clone();
                let path_done = cache_path.clone();
                let name_done = safe_name.clone();
                dl.connect_finished(move |_| {
                    let state = app_done.state::<ShellState>();
                    let _ = open_inline_pdf_in_existing_tab(
                        &app_done, &state, &win_done, pdf_tab_id, &path_done, &name_done,
                    );
                });

                let path_fail = cache_path;
                dl.connect_failed(move |_, _| {
                    let _ = fs::remove_file(&path_fail);
                });
                return true;
            }

            let total_bytes = dl
                .response()
                .map(|resp| resp.content_length())
                .filter(|&len| len > 0);

            let Some(target_win) = download_window(&app_for_decide, profile, dl) else {
                dl.cancel();
                return true;
            };
            let state = app_for_decide.state::<ShellState>();
            let (dl_behavior, preferred_dir, initial_active_destinations) = {
                let browser = state.browser.lock().expect("shell state lock poisoned");
                let preferences = browser.preferences_for(&target_win);
                (
                    preferences.download_behavior,
                    preferences.resolved_download_dir(default_downloads_dir()),
                    browser.active_download_destinations(),
                )
            };

            let (destination_str, download_id) = if dl_behavior == DownloadBehavior::AutoSave
                && let Some(dir) = preferred_dir.clone()
            {
                let mut browser = state.browser.lock().expect("shell state lock poisoned");
                let active_destinations = browser.active_download_destinations();
                let path =
                    unique_download_path_excluding(&dir, suggested_filename, &active_destinations);
                let display_name = path
                    .file_name()
                    .and_then(|n| n.to_str())
                    .unwrap_or(suggested_filename)
                    .to_string();
                let destination_str = path.to_string_lossy().to_string();
                let id =
                    browser.edit_downloads(profile, Some(&state.downloads_path), |downloads| {
                        downloads.start_download(
                            display_name,
                            source_url,
                            Some(destination_str.clone()),
                            total_bytes,
                        )
                    });
                if let Some(inner) = browser.windows.get_mut(&target_win) {
                    reveal_browser_controls_for_download(inner, true);
                }
                (destination_str, id)
            } else {
                let parent_win = app_for_decide
                    .get_window(&target_win)
                    .and_then(|w| w.gtk_window().ok());

                let initial_name = preferred_dir
                    .as_deref()
                    .map(|dir| {
                        unique_download_path_excluding(
                            dir,
                            suggested_filename,
                            &initial_active_destinations,
                        )
                    })
                    .and_then(|path| {
                        path.file_name()
                            .and_then(|name| name.to_str())
                            .map(str::to_string)
                    })
                    .unwrap_or_else(|| suggested_filename.to_string());

                let chooser = gtk::FileChooserNative::new(
                    Some("Save File — Nimble"),
                    parent_win.as_ref(),
                    gtk::FileChooserAction::Save,
                    Some("Save"),
                    Some("Cancel"),
                );
                chooser.set_do_overwrite_confirmation(true);
                if let Some(dir) = preferred_dir {
                    let _ = chooser.set_current_folder(dir);
                }
                chooser.set_current_name(&initial_name);

                let response = chooser.run();
                let picked = if response == gtk::ResponseType::Accept {
                    chooser.filename()
                } else {
                    None
                };
                chooser.destroy();

                let Some(picked_path) = picked else {
                    dl.cancel();
                    sync_shared_mutation_and_broadcast(
                        &app_for_decide,
                        &state,
                        &target_win,
                        |browser| {
                            browser.edit_downloads(
                                profile,
                                Some(&state.downloads_path),
                                |downloads| {
                                    downloads.record_cancelled_before_save(
                                        suggested_filename.to_string(),
                                        source_url,
                                    );
                                },
                            );
                            if let Some(inner) = browser.windows.get_mut(&target_win) {
                                inner.snapshot.active_overlay = Some(ActiveOverlay::Downloads);
                            }
                        },
                    );
                    return true;
                };

                let mut browser = state.browser.lock().expect("shell state lock poisoned");
                let active_destinations = browser.active_download_destinations();
                let final_path = if active_destinations.contains(&picked_path)
                    && let Some(parent) = picked_path.parent()
                {
                    let name = picked_path
                        .file_name()
                        .and_then(|n| n.to_str())
                        .unwrap_or(suggested_filename);
                    unique_download_path_excluding(parent, name, &active_destinations)
                } else {
                    picked_path
                };
                let display_name = final_path
                    .file_name()
                    .and_then(|n| n.to_str())
                    .unwrap_or(suggested_filename)
                    .to_string();
                let destination_str = final_path.to_string_lossy().to_string();
                let id =
                    browser.edit_downloads(profile, Some(&state.downloads_path), |downloads| {
                        downloads.start_download(
                            display_name,
                            source_url,
                            Some(destination_str.clone()),
                            total_bytes,
                        )
                    });
                if let Some(inner) = browser.windows.get_mut(&target_win) {
                    reveal_browser_controls_for_download(inner, true);
                }
                (destination_str, id)
            };

            let Some(download_id) = download_id else {
                dl.cancel();
                return true;
            };

            dl.set_allow_overwrite(true);
            dl.set_destination(&destination_str);

            ACTIVE_DOWNLOADS.with(|map| {
                map.borrow_mut().insert((profile, download_id), dl.clone());
            });

            sync_shared_mutation_and_broadcast(&app_for_decide, &state, &target_win, |_| {});

            let received_acc = Rc::new(RefCell::new(0u64));
            let last_emit = Rc::new(RefCell::new(Instant::now() - Duration::from_millis(200)));
            {
                let app_h = app_for_decide.clone();
                let win_h = target_win.clone();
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
                    sync_shared_mutation_and_broadcast(&app_h, &state, &win_h, |browser| {
                        browser.edit_downloads(profile, None, |downloads| {
                            downloads.update_progress(download_id, *total_received, total_len, est);
                        });
                    });
                });
            }

            {
                let app_h = app_for_decide.clone();
                let win_h = target_win.clone();
                dl.connect_failed(move |_d, err| {
                    ACTIVE_DOWNLOADS.with(|map| {
                        map.borrow_mut().remove(&(profile, download_id));
                    });
                    let state = app_h.state::<ShellState>();
                    let is_cancelled = err.matches(webkit2gtk::DownloadError::CancelledByUser);
                    sync_shared_mutation_and_broadcast(&app_h, &state, &win_h, |browser| {
                        browser.edit_downloads(profile, Some(&state.downloads_path), |downloads| {
                            if is_cancelled {
                                downloads.mark_cancelled(download_id);
                            } else {
                                downloads.mark_failed(download_id, err.message().to_string());
                            }
                        });
                    });
                });
            }

            {
                let app_h = app_for_decide.clone();
                let win_h = target_win;
                dl.connect_finished(move |_d| {
                    ACTIVE_DOWNLOADS.with(|map| {
                        map.borrow_mut().remove(&(profile, download_id));
                    });
                    let state = app_h.state::<ShellState>();
                    sync_shared_mutation_and_broadcast(&app_h, &state, &win_h, |browser| {
                        let completed = browser
                            .edit_downloads(profile, Some(&state.downloads_path), |downloads| {
                                downloads.mark_completed(download_id)
                            })
                            .unwrap_or(false);
                        if completed && let Some(inner) = browser.windows.get_mut(&win_h) {
                            reveal_browser_controls_for_download(inner, false);
                        }
                    });
                });
            }

            true
        });
    });
}

/// Returns the target maximum number of shared content `WebKitWebProcess` buckets per
/// profile on Linux, scaled to host RAM so Nimble avoids spawning a fresh Mesa/EGL/Skia/JSC
/// process for every tab while preserving multi-core responsiveness and fault isolation.
#[cfg_attr(not(target_os = "linux"), allow(dead_code))]
fn linux_web_process_pool_limit(total_ram_mib: u64) -> usize {
    if total_ram_mib >= 24 * 1024 {
        4
    } else if total_ram_mib >= 10 * 1024 {
        3
    } else {
        2
    }
}

/// Returns `(limit_mib, conservative_threshold, strict_threshold, poll_interval_secs)` for a
/// single `WebKitWebProcess`. Remember `WebKitMemoryPressureSettings::memory_limit` is applied
/// per-process (not browser-wide), and `kill_threshold` stays `0.0` so heavy apps are trimmed
/// cleanly via GC and cache eviction without ever being terminated.
#[cfg_attr(not(target_os = "linux"), allow(dead_code))]
fn web_process_memory_pressure_budget(total_ram_mib: u64) -> (u32, f64, f64, f64) {
    if total_ram_mib >= 16 * 1024 {
        (1024, 0.55, 0.85, 10.0)
    } else if total_ram_mib >= 10 * 1024 {
        (768, 0.50, 0.80, 10.0)
    } else {
        // Start reclaiming decoded resources at 224 MiB on small machines.
        // Keep the existing poll interval and never kill a renderer for this.
        (448, 0.50, 0.80, 8.0)
    }
}

#[cfg(target_os = "linux")]
fn host_total_ram_mib() -> u64 {
    let bytes = task_manager::read_system_total_memory_bytes();
    if bytes > 0 {
        bytes / (1024 * 1024)
    } else {
        8 * 1024
    }
}

#[cfg(target_os = "linux")]
fn prune_profile_pool_buckets(buckets: &mut Vec<WebProcessBucket>) {
    for bucket in buckets.iter_mut() {
        bucket.views.retain(|w| w.upgrade().is_some());
    }
    buckets.retain(|bucket| !bucket.views.is_empty());
}

#[cfg(target_os = "linux")]
fn renderer_load(tabs: usize, busy: bool) -> (usize, bool) {
    // Count loading or audible work as one extra tab. Break ties in favor of
    // the quiet renderer without moving existing pages or growing the pool.
    (tabs + usize::from(busy), busy)
}

#[cfg(target_os = "linux")]
fn acquire_pooled_anchor_view(profile: Option<u64>) -> Option<(usize, webkit2gtk::WebView)> {
    use webkit2gtk::WebViewExt;
    let limit = linux_web_process_pool_limit(host_total_ram_mib());
    WEB_PROCESS_POOL.with(|cell| {
        let mut pool = cell.borrow_mut();
        let buckets = pool.entry(profile).or_default();
        prune_profile_pool_buckets(buckets);
        if buckets.len() < limit {
            return None;
        }
        buckets
            .iter()
            .enumerate()
            .min_by_key(|(_, bucket)| {
                let busy = bucket
                    .views
                    .iter()
                    .filter_map(|w| w.upgrade())
                    .any(|view| view.is_playing_audio() || view.is_loading());
                renderer_load(bucket.views.len(), busy)
            })
            .and_then(|(idx, b)| {
                b.views
                    .iter()
                    .find_map(|w| w.upgrade())
                    .map(|anchor| (idx, anchor))
            })
    })
}

#[cfg(target_os = "linux")]
fn register_pooled_view(profile: Option<u64>, slot_idx: Option<usize>, view: &webkit2gtk::WebView) {
    use glib::object::ObjectExt;
    let weak = view.downgrade();
    WEB_PROCESS_POOL.with(|cell| {
        let mut pool = cell.borrow_mut();
        let buckets = pool.entry(profile).or_default();
        if let Some(idx) = slot_idx
            && let Some(bucket) = buckets.get_mut(idx)
        {
            bucket.views.push(weak);
            return;
        }
        buckets.push(WebProcessBucket {
            views: vec![weak],
            last_trim: None,
        });
    });
}

#[cfg(target_os = "linux")]
fn register_related_child_view(opener: &webkit2gtk::WebView, child: &webkit2gtk::WebView) {
    use glib::object::{ObjectExt, ObjectType};
    let opener_ptr = opener.as_ptr() as usize;
    let weak_child = child.downgrade();
    WEB_PROCESS_POOL.with(|cell| {
        let mut pool = cell.borrow_mut();
        for buckets in pool.values_mut() {
            for bucket in buckets.iter_mut() {
                if bucket.views.iter().any(|w| {
                    w.upgrade()
                        .is_some_and(|v| v.as_ptr() as usize == opener_ptr)
                }) {
                    bucket.views.push(weak_child);
                    return;
                }
            }
        }
    });
}

#[cfg(target_os = "linux")]
fn remove_view_from_web_process_pool(view: &webkit2gtk::WebView) {
    use glib::object::{ObjectExt, ObjectType};
    use gtk::prelude::WidgetExt;
    use webkit2gtk::WebViewExt;
    let ptr = view.as_ptr() as usize;
    let remaining_quiet = WEB_PROCESS_POOL.with(|cell| {
        let mut pool = cell.borrow_mut();
        let mut candidate = None;
        for buckets in pool.values_mut() {
            for bucket in buckets.iter_mut() {
                let before = bucket.views.len();
                bucket
                    .views
                    .retain(|w| w.upgrade().is_some_and(|v| v.as_ptr() as usize != ptr));
                if bucket.views.len() < before && !bucket.views.is_empty() && candidate.is_none() {
                    let live: Vec<_> = bucket.views.iter().filter_map(|w| w.upgrade()).collect();
                    let busy = live.iter().any(|peer| {
                        peer.is_mapped() || peer.is_playing_audio() || peer.is_loading()
                    });
                    if !busy {
                        candidate = live.first().map(|v| v.downgrade());
                    }
                }
            }
            buckets.retain(|b| !b.views.is_empty());
        }
        candidate
    });
    if let Some(weak) = remaining_quiet {
        glib::timeout_add_local_once(Duration::from_secs(8), move || {
            if let Some(view) = weak.upgrade()
                && claim_idle_trim(&view)
            {
                send_idle_trim_message(&view);
            }
        });
    }
}

#[cfg(target_os = "linux")]
pub(crate) fn clear_web_process_pool_for_profile(profile: Option<u64>) {
    WEB_PROCESS_POOL.with(|cell| {
        cell.borrow_mut().remove(&profile);
    });
}

#[cfg(target_os = "linux")]
fn build_memory_pressure_settings() -> webkit2gtk::MemoryPressureSettings {
    let mut mps = webkit2gtk::MemoryPressureSettings::new();
    let (limit_mib, conservative, strict, poll_secs) =
        web_process_memory_pressure_budget(host_total_ram_mib());
    mps.set_memory_limit(limit_mib);
    // Raise strict threshold before conservative threshold so conservative < strict holds.
    mps.set_strict_threshold(strict);
    mps.set_conservative_threshold(conservative);
    mps.set_kill_threshold(0.0);
    mps.set_poll_interval(poll_secs);
    mps
}

#[cfg_attr(not(target_os = "linux"), allow(dead_code))]
fn network_memory_pressure_limit_mib(total_ram_mib: u64) -> u32 {
    if total_ram_mib >= 10 * 1024 { 192 } else { 128 }
}

#[cfg(target_os = "linux")]
fn build_network_memory_pressure_settings() -> webkit2gtk::MemoryPressureSettings {
    let mut mps = webkit2gtk::MemoryPressureSettings::new();
    mps.set_memory_limit(network_memory_pressure_limit_mib(host_total_ram_mib()));
    mps.set_strict_threshold(0.80);
    mps.set_conservative_threshold(0.50);
    mps.set_kill_threshold(0.0);
    mps.set_poll_interval(15.0);
    mps
}

#[cfg(target_os = "linux")]
fn configure_content_web_context(app: &AppHandle, wv: &webkit2gtk::WebView) {
    use glib::object::ObjectType;
    use webkit2gtk::{
        CacheModel, CookieAcceptPolicy, CookieManagerExt, CookiePersistentStorage, WebContextExt,
        WebViewExt, WebsiteDataManager, WebsiteDataManagerExt,
    };

    static NETWORK_PRESSURE_CONFIGURED: std::sync::Once = std::sync::Once::new();
    NETWORK_PRESSURE_CONFIGURED.call_once(|| {
        let mut mps = build_network_memory_pressure_settings();
        WebsiteDataManager::set_memory_pressure_settings(&mut mps);
    });

    let Some(ctx) = wv.context() else {
        return;
    };
    if ctx.is_ephemeral() {
        return;
    }
    let ctx_ptr = ctx.as_ptr() as usize;
    let first_time = CONFIGURED_CONTEXTS.with(|set| set.borrow_mut().insert(ctx_ptr));
    if !first_time {
        return;
    }

    // Use DocumentBrowser cache model to balance fast subresource reuse with bounded per-process
    // decoded-resource memory (avoiding WebBrowser's oversized dead-resource cache).
    ctx.set_cache_model(CacheModel::DocumentBrowser);

    // Enable WebKitGTK's persistent favicon database so tabs receive native site favicons.
    let state = app.state::<ShellState>();
    let favicons_dir = state.profile_dir.join("favicons");
    let _ = fs::create_dir_all(&favicons_dir);
    ctx.set_favicon_database_directory(Some(&favicons_dir.to_string_lossy()));

    // Enable shared persistent login session & cross-site OAuth login awareness
    // (e.g. "Continue with Facebook" / Google / GitHub across tabs and popups).
    if let Some(data_mgr) = ctx.website_data_manager() {
        data_mgr.set_itp_enabled(false);
        if let Some(cookie_mgr) = data_mgr.cookie_manager() {
            let sqlite_path = state.profile_dir.join("cookies.sqlite");
            cookie_mgr.set_persistent_storage(
                &sqlite_path.to_string_lossy(),
                CookiePersistentStorage::Sqlite,
            );
            cookie_mgr.set_accept_policy(CookieAcceptPolicy::Always);
        }
    }

    attach_webkit_downloads(app, &ctx, None);
}

#[cfg(target_os = "linux")]
fn cairo_surface_to_png_data_url(surface: &gtk::cairo::Surface) -> Option<String> {
    use base64::Engine;
    use gtk::cairo::{Context, Filter, Format, ImageSurface};

    let (target_w, target_h, img_opt) = if let Ok(img) = ImageSurface::try_from(surface.clone()) {
        let sw = img.width();
        let sh = img.height();
        if sw <= 0 || sh <= 0 {
            return None;
        }
        let max_dim = sw.max(sh).clamp(16, 64);
        (max_dim, max_dim, Some((img, f64::from(sw), f64::from(sh))))
    } else {
        (64, 64, None)
    };

    let mut target = ImageSurface::create(Format::ARgb32, target_w, target_h).ok()?;
    let ctx = Context::new(&target).ok()?;

    if let Some((img, sw, sh)) = img_opt {
        let scale = (f64::from(target_w) / sw).min(f64::from(target_h) / sh);
        let dx = (f64::from(target_w) - sw * scale) * 0.5;
        let dy = (f64::from(target_h) - sh * scale) * 0.5;
        ctx.translate(dx, dy);
        ctx.scale(scale, scale);
        ctx.set_source_surface(&img, 0.0, 0.0).ok()?;
        ctx.source().set_filter(Filter::Best);
    } else {
        ctx.set_source_surface(surface, 0.0, 0.0).ok()?;
    }
    ctx.paint().ok()?;
    drop(ctx);

    // Encode directly in-process via `image`'s PNG encoder instead of gdk-pixbuf
    // `save_to_bufferv`, avoiding external glycin/bwrap image-loader helper processes.
    use image::ImageEncoder;
    let w = target_w as usize;
    let h = target_h as usize;
    let stride = target.stride() as usize;
    let data = target.data().ok()?;
    let mut rgba = Vec::with_capacity(w * h * 4);
    for y in 0..h {
        let row = &data[y * stride..y * stride + w * 4];
        for px in row.as_chunks::<4>().0 {
            let pixel = u32::from_ne_bytes([px[0], px[1], px[2], px[3]]);
            let [a, r_pre, g_pre, b_pre] = pixel.to_be_bytes();
            let (r, g, b) = if a == 0 {
                (0, 0, 0)
            } else if a == 255 {
                (r_pre, g_pre, b_pre)
            } else {
                let af = u32::from(a);
                (
                    ((u32::from(r_pre) * 255 + af / 2) / af).min(255) as u8,
                    ((u32::from(g_pre) * 255 + af / 2) / af).min(255) as u8,
                    ((u32::from(b_pre) * 255 + af / 2) / af).min(255) as u8,
                )
            };
            rgba.extend_from_slice(&[r, g, b, a]);
        }
    }
    let mut png = Vec::with_capacity(4096);
    image::codecs::png::PngEncoder::new(&mut png)
        .write_image(
            &rgba,
            target_w as u32,
            target_h as u32,
            image::ExtendedColorType::Rgba8,
        )
        .ok()?;
    if png.is_empty() || png.len() > 96 * 1024 {
        return None;
    }
    Some(format!(
        "data:image/png;base64,{}",
        base64::engine::general_purpose::STANDARD.encode(png)
    ))
}

fn is_safe_svg_icon(bytes: &[u8]) -> bool {
    if bytes.is_empty() || bytes.len() > 80 * 1024 {
        return false;
    }
    let Ok(text) = std::str::from_utf8(bytes) else {
        return false;
    };
    let lower = text.to_ascii_lowercase();
    let trimmed = lower.trim_start_matches('\u{feff}').trim_start();
    let has_svg =
        trimmed.starts_with("<svg") || (trimmed.starts_with("<?xml") && lower.contains("<svg"));
    if !has_svg || !lower.contains("</svg>") {
        return false;
    }
    !lower.contains("<script")
        && !lower.contains("javascript:")
        && !lower.contains("<foreignobject")
        && !lower.contains("onload=")
        && !lower.contains("onerror=")
        && !lower.contains("onclick=")
}

/// Decodes raster icon bytes, selecting the highest-resolution frame when given a multi-size `.ico`.
fn decode_best_icon_image(bytes: &[u8]) -> Option<image::DynamicImage> {
    if bytes.len() >= 22 && bytes[0] == 0 && bytes[1] == 0 && bytes[2] == 1 && bytes[3] == 0 {
        let count = u16::from_le_bytes([bytes[4], bytes[5]]) as usize;
        if count > 0 && count <= 64 && bytes.len() >= 6 + count * 16 {
            let mut entries: Vec<(u32, u16, usize, usize, &[u8])> = Vec::with_capacity(count);
            for i in 0..count {
                let dir = &bytes[6 + i * 16..6 + (i + 1) * 16];
                let w = if dir[0] == 0 {
                    256u32
                } else {
                    u32::from(dir[0])
                };
                let h = if dir[1] == 0 {
                    256u32
                } else {
                    u32::from(dir[1])
                };
                let bpp = u16::from_le_bytes([dir[6], dir[7]]);
                let size = u32::from_le_bytes([dir[8], dir[9], dir[10], dir[11]]) as usize;
                let offset = u32::from_le_bytes([dir[12], dir[13], dir[14], dir[15]]) as usize;
                if size > 0
                    && offset
                        .checked_add(size)
                        .is_some_and(|end| end <= bytes.len())
                {
                    entries.push((w.max(h), bpp, size, offset, dir));
                }
            }
            entries.sort_by(|a, b| {
                b.0.cmp(&a.0)
                    .then_with(|| b.1.cmp(&a.1))
                    .then_with(|| b.2.cmp(&a.2))
            });
            for (_, _, size, offset, dir) in entries {
                let slice = &bytes[offset..offset + size];
                if slice.starts_with(b"\x89PNG\r\n\x1a\n") {
                    if let Ok(img) = image::load_from_memory(slice) {
                        return Some(img);
                    }
                } else {
                    let mut single_ico = Vec::with_capacity(22 + size);
                    single_ico.extend_from_slice(&[0, 0, 1, 0, 1, 0]);
                    single_ico.extend_from_slice(&dir[0..12]);
                    single_ico.extend_from_slice(&22u32.to_le_bytes());
                    single_ico.extend_from_slice(slice);
                    if let Ok(img) = image::load_from_memory(&single_ico) {
                        return Some(img);
                    }
                }
            }
        }
    }
    image::load_from_memory(bytes).ok()
}

fn encode_fetched_icon_bytes(bytes: &[u8]) -> Option<(String, u32)> {
    use base64::Engine;
    use image::codecs::png::PngEncoder;
    use image::imageops::FilterType;
    use image::{ExtendedColorType, GenericImageView, ImageEncoder};

    if is_safe_svg_icon(bytes) {
        let data_url = format!(
            "data:image/svg+xml;base64,{}",
            base64::engine::general_purpose::STANDARD.encode(bytes)
        );
        if crate::quick_sites::is_valid_favicon_data_url(&data_url) {
            return Some((data_url, 512));
        }
    }

    let decoded = decode_best_icon_image(bytes)?;
    let (orig_w, orig_h) = decoded.dimensions();
    if orig_w == 0 || orig_h == 0 {
        return None;
    }
    let quality_px = orig_w.max(orig_h);
    let resized = if orig_w > 128 || orig_h > 128 {
        decoded.resize(128, 128, FilterType::Lanczos3)
    } else {
        decoded
    };
    let rgba = resized.to_rgba8();
    let (w, h) = rgba.dimensions();
    let mut png_bytes = Vec::new();
    PngEncoder::new(&mut png_bytes)
        .write_image(&rgba, w, h, ExtendedColorType::Rgba8)
        .ok()?;
    let data_url = format!(
        "data:image/png;base64,{}",
        base64::engine::general_purpose::STANDARD.encode(&png_bytes)
    );
    if !crate::quick_sites::is_valid_favicon_data_url(&data_url) {
        return None;
    }
    Some((data_url, quality_px))
}

fn fetch_icon_url_bytes(url: &str) -> Option<Vec<u8>> {
    let parsed = Url::parse(url).ok()?;
    if !is_http_or_https_url(&parsed) {
        return None;
    }
    let bytes = platform::http_get_bytes(parsed.as_str(), 524_288, 6).ok()?;
    if bytes.is_empty() {
        return None;
    }
    Some(bytes)
}

type FaviconFetchCache = Mutex<HashMap<String, (Instant, Option<String>)>>;

fn high_res_favicon_cache() -> &'static FaviconFetchCache {
    static CACHE: OnceLock<FaviconFetchCache> = OnceLock::new();
    CACHE.get_or_init(|| Mutex::new(HashMap::new()))
}

fn fetch_high_res_site_icon_data_url(
    origin: &str,
    page_url: &str,
    dom_candidates: &[String],
) -> Option<String> {
    const FAVICON_CACHE_TTL: Duration = Duration::from_secs(30 * 60);
    const FAVICON_CACHE_MAX_ENTRIES: usize = 128;

    let cache_key = if dom_candidates.is_empty() && !origin.is_empty() {
        Some(origin.to_string())
    } else {
        None
    };
    if let Some(ref key) = cache_key
        && let Ok(cache) = high_res_favicon_cache().lock()
        && let Some((ts, cached)) = cache.get(key)
        && ts.elapsed() < FAVICON_CACHE_TTL
    {
        return cached.clone();
    }

    let mut candidates: Vec<String> = Vec::new();
    for c in dom_candidates {
        if !candidates.contains(c) {
            candidates.push(c.clone());
        }
    }
    if let Ok(parsed) = Url::parse(page_url).or_else(|_| Url::parse(origin))
        && let Some(host) = parsed.host_str()
    {
        let root = if let Some(port) = parsed.port() {
            format!("{}://{}:{port}", parsed.scheme(), host)
        } else {
            format!("{}://{}", parsed.scheme(), host)
        };
        let touch = format!("{root}/apple-touch-icon.png");
        if !candidates.contains(&touch) {
            candidates.push(touch);
        }
        let touch_pre = format!("{root}/apple-touch-icon-precomposed.png");
        if !candidates.contains(&touch_pre) {
            candidates.push(touch_pre);
        }
        if !crate::navigation::is_loopback_url(&parsed) {
            if let Ok(mut gstatic_v2) = Url::parse("https://t3.gstatic.com/faviconV2") {
                gstatic_v2
                    .query_pairs_mut()
                    .append_pair("client", "SOCIAL")
                    .append_pair("type", "FAVICON")
                    .append_pair("fallback_opts", "TYPE,SIZE,URL")
                    .append_pair("url", &root)
                    .append_pair("size", "128");
                let v2_url = gstatic_v2.to_string();
                if !candidates.contains(&v2_url) {
                    candidates.push(v2_url);
                }
            }
            let s2 = format!("https://www.google.com/s2/favicons?domain={host}&sz=128");
            if !candidates.contains(&s2) {
                candidates.push(s2);
            }
        }
    }

    const IDEAL_HIGH_RES_ICON_PX: u32 = 128;
    let mut best: Option<(String, u32)> = None;
    let mut resolved: Option<String> = None;
    for candidate in candidates.into_iter().take(8) {
        let Some(bytes) = fetch_icon_url_bytes(&candidate) else {
            continue;
        };
        let Some((data_url, px)) = encode_fetched_icon_bytes(&bytes) else {
            continue;
        };
        if px >= IDEAL_HIGH_RES_ICON_PX {
            resolved = Some(data_url);
            break;
        }
        if best.as_ref().is_none_or(|(_, best_px)| px > *best_px) {
            best = Some((data_url, px));
        }
    }
    if resolved.is_none() {
        resolved = best.filter(|(_, px)| *px >= 32).map(|(url, _)| url);
    }

    if let Some(key) = cache_key
        && let Ok(mut cache) = high_res_favicon_cache().lock()
    {
        if cache.len() >= FAVICON_CACHE_MAX_ENTRIES {
            let now = Instant::now();
            cache.retain(|_, (ts, _)| now.saturating_duration_since(*ts) < FAVICON_CACHE_TTL);
            if cache.len() >= FAVICON_CACHE_MAX_ENTRIES
                && let Some(oldest_key) = cache
                    .iter()
                    .min_by_key(|(_, (ts, _))| *ts)
                    .map(|(k, _)| k.clone())
            {
                cache.remove(&oldest_key);
            }
        }
        cache.insert(key, (Instant::now(), resolved.clone()));
    }
    resolved
}

fn quick_site_upgrade_attempted_origins() -> &'static Mutex<HashSet<(String, bool)>> {
    static ATTEMPTED: std::sync::OnceLock<Mutex<HashSet<(String, bool)>>> =
        std::sync::OnceLock::new();
    ATTEMPTED.get_or_init(|| Mutex::new(HashSet::new()))
}

fn schedule_quick_site_icon_upgrades(app: AppHandle, targets: Vec<(String, String, Vec<String>)>) {
    let mut to_fetch = Vec::new();
    {
        let mut attempted = quick_site_upgrade_attempted_origins()
            .lock()
            .expect("quick site upgrade lock poisoned");
        for target in targets {
            let has_dom = !target.2.is_empty();
            if attempted.insert((target.0.clone(), has_dom)) {
                to_fetch.push(target);
            }
        }
    }
    if to_fetch.is_empty() {
        return;
    }

    std::thread::spawn(move || {
        for (origin, page_url, dom_candidates) in to_fetch {
            let Some(data_url) =
                fetch_high_res_site_icon_data_url(&origin, &page_url, &dom_candidates)
            else {
                continue;
            };
            let state = app.state::<ShellState>();
            let mut snapshots_to_emit = Vec::new();
            let mut quick_sites_to_save = None;
            {
                let mut browser = state.browser.lock().expect("shell state lock poisoned");
                if browser
                    .quick_sites_store
                    .update_favicon_for_origin(&origin, &data_url)
                {
                    quick_sites_to_save = Some(browser.quick_sites_store.clone());
                    let top = browser.quick_sites_store.top_sites();
                    for (win_label, inner) in &mut browser.windows {
                        if inner.private_session_id.is_none() {
                            inner.snapshot.quick_sites = top.clone();
                            snapshots_to_emit.push((win_label.clone(), inner.snapshot.clone()));
                        }
                    }
                }
            }
            if let Some(store) = quick_sites_to_save {
                let _ = store.save_to_path(&state.quick_sites_path);
            }
            for (win_label, snap) in snapshots_to_emit {
                emit_shell_state(&app, &win_label, &snap);
            }
        }
    });
}

#[cfg(target_os = "linux")]
#[derive(Debug, Clone, Default)]
struct SpellContextTarget {
    word: String,
    editable: bool,
    selection: String,
}

#[cfg(target_os = "linux")]
thread_local! {
    static LAST_SPELL_CONTEXT: RefCell<HashMap<(String, u64), SpellContextTarget>> =
        RefCell::new(HashMap::new());
}

#[cfg(target_os = "linux")]
fn nimble_spell_and_a11y_user_script(
    spellcheck_enabled: bool,
    default_font_family: &str,
) -> webkit2gtk::UserScript {
    let font_json =
        serde_json::to_string(default_font_family.trim()).unwrap_or_else(|_| "\"\"".to_string());
    let enabled_js = if spellcheck_enabled { "true" } else { "false" };
    let source = format!(
        r#"(function() {{
  var INITIAL_SPELL_ENABLED = {enabled_js};
  var INITIAL_FONT_FAMILY = {font_json};

  function applyFontFamily(family) {{
    try {{
      var existing = document.getElementById("__nimble-a11y-font");
      var clean = (family || "").trim();
      if (!clean) {{
        if (existing) existing.remove();
        return;
      }}
      if (!existing) {{
        existing = document.createElement("style");
        existing.id = "__nimble-a11y-font";
        (document.head || document.documentElement).appendChild(existing);
      }}
      var isGeneric = /^(sans-serif|serif|monospace)$/i.test(clean);
      var cssFont = isGeneric ? clean : ('"' + clean.replace(/"/g, '\\"') + '", sans-serif');
      var extraMono = /^monospace$/i.test(clean) ? ", code, pre, kbd, samp" : "";
      existing.textContent =
        "html, body, p, li, article, main, section, blockquote, td, th, label, input, textarea, button, select" +
        extraMono +
        " {{ font-family: " + cssFont + " !important; }}";
    }} catch (_) {{}}
  }}
  window.__nimbleApplyFontFamily = applyFontFamily;
  applyFontFamily(INITIAL_FONT_FAMILY);

  if (window.__nimbleSpellHooked) {{
    if (typeof window.__nimbleSetSpellcheck === "function") {{
      window.__nimbleSetSpellcheck(INITIAL_SPELL_ENABLED);
    }}
    return;
  }}
  window.__nimbleSpellHooked = true;
  window.__nimbleSpellEnabled = INITIAL_SPELL_ENABLED;
  window.__nimbleSpellTarget = null;

  var checkSeq = 0;
  var activeCheckEl = null;
  var debounceTimer = null;
  var mirrorEl = null;

  function ensureSpellStyle() {{
    if (document.getElementById("__nimble-spell-style")) return;
    var st = document.createElement("style");
    st.id = "__nimble-spell-style";
    var waveSvg = "data:image/svg+xml,%3Csvg xmlns='http://www.w3.org/2000/svg' width='6' height='3' viewBox='0 0 6 3'%3E%3Cpath d='M0 2.2 Q 1.5 0.2 3 2.2 T 6 2.2' fill='none' stroke='%23ef4444' stroke-width='1.15' stroke-linecap='round'/%3E%3C/svg%3E";
    st.textContent =
      "::highlight(nimble-spelling) {{ text-decoration: underline wavy #ef4444; text-decoration-thickness: 1.4px; text-underline-offset: 1px; text-decoration-skip-ink: none; }}\n" +
      ".__nimble-spell-mirror {{ position: fixed; pointer-events: none; z-index: 2147483640; overflow: hidden; color: transparent !important; background: transparent !important; border-color: transparent !important; box-sizing: border-box; margin: 0 !important; }}\n" +
      ".__nimble-spell-mirror .__nimble-spell-inner {{ display: inline-block; min-width: 100%; color: transparent !important; will-change: transform; }}\n" +
      ".__nimble-spell-mirror .__nimble-bad {{ color: transparent !important; text-decoration: none !important; background-image: url(\"" + waveSvg + "\"); background-repeat: repeat-x; background-position: 0 100%; background-size: 6px 3px; padding-bottom: 1px; }}";
    (document.head || document.documentElement).appendChild(st);
  }}
  ensureSpellStyle();

  function clearVisualSpellHighlights() {{
    try {{
      if (window.CSS && CSS.highlights) CSS.highlights.delete("nimble-spelling");
    }} catch (_) {{}}
    if (mirrorEl && mirrorEl.parentNode) {{
      mirrorEl.parentNode.removeChild(mirrorEl);
    }}
    mirrorEl = null;
  }}

  function isEditableField(el) {{
    if (!el || el.nodeType !== 1) return false;
    if (el.getAttribute && el.getAttribute("spellcheck") === "false") return false;
    if (el.tagName === "TEXTAREA") return !el.readOnly && !el.disabled;
    if (el.tagName === "INPUT") {{
      var t = (el.type || "text").toLowerCase();
      return !el.readOnly && !el.disabled && (t === "text" || t === "search" || t === "email" || t === "");
    }}
    return Boolean(el.isContentEditable);
  }}

  function postSpell(payload) {{
    try {{
      if (window.webkit && window.webkit.messageHandlers && window.webkit.messageHandlers.nimbleSpell) {{
        window.webkit.messageHandlers.nimbleSpell.postMessage(JSON.stringify(payload));
      }}
    }} catch (_) {{}}
  }}

  function escapeHtml(s) {{
    return s.replace(/&/g, "&amp;").replace(/</g, "&lt;").replace(/>/g, "&gt;");
  }}

  function syncMirrorPosition() {{
    if (!mirrorEl || !activeCheckEl || document.activeElement !== activeCheckEl) return;
    var rect = activeCheckEl.getBoundingClientRect();
    if (rect.width < 10 || rect.height < 10) {{
      mirrorEl.style.visibility = "hidden";
      return;
    }}
    var cs = window.getComputedStyle(activeCheckEl);
    var isTextarea = activeCheckEl.tagName === "TEXTAREA";
    var bl = parseFloat(cs.borderLeftWidth) || 0;
    var br = parseFloat(cs.borderRightWidth) || 0;
    var bt = parseFloat(cs.borderTopWidth) || 0;
    var bb = parseFloat(cs.borderBottomWidth) || 0;
    mirrorEl.style.visibility = "visible";
    mirrorEl.style.left = rect.left + "px";
    mirrorEl.style.top = rect.top + "px";
    mirrorEl.style.width = (isTextarea ? (activeCheckEl.clientWidth + bl + br) : rect.width) + "px";
    mirrorEl.style.height = (isTextarea ? (activeCheckEl.clientHeight + bt + bb) : rect.height) + "px";
    if (isTextarea) {{
      mirrorEl.scrollTop = activeCheckEl.scrollTop;
      mirrorEl.scrollLeft = activeCheckEl.scrollLeft;
    }} else {{
      var inner = mirrorEl.firstElementChild;
      if (inner) {{
        inner.style.transform = "translate3d(" + (-activeCheckEl.scrollLeft) + "px, 0, 0)";
      }}
    }}
  }}

  function renderInputMirror(el, badSet) {{
    if (!badSet.size || !document.body || document.activeElement !== el) {{
      if (mirrorEl && mirrorEl.parentNode) mirrorEl.parentNode.removeChild(mirrorEl);
      mirrorEl = null;
      return;
    }}
    var rect = el.getBoundingClientRect();
    if (rect.width < 10 || rect.height < 10) return;
    var cs = window.getComputedStyle(el);
    var isTextarea = el.tagName === "TEXTAREA";
    if (!mirrorEl) {{
      mirrorEl = document.createElement("div");
      mirrorEl.className = "__nimble-spell-mirror";
      document.body.appendChild(mirrorEl);
    }}
    var s = mirrorEl.style;
    var bl = parseFloat(cs.borderLeftWidth) || 0;
    var br = parseFloat(cs.borderRightWidth) || 0;
    var bt = parseFloat(cs.borderTopWidth) || 0;
    var bb = parseFloat(cs.borderBottomWidth) || 0;
    s.left = rect.left + "px";
    s.top = rect.top + "px";
    s.width = (isTextarea ? (el.clientWidth + bl + br) : rect.width) + "px";
    s.height = (isTextarea ? (el.clientHeight + bt + bb) : rect.height) + "px";
    s.fontFamily = cs.fontFamily;
    s.fontSize = cs.fontSize;
    s.fontWeight = cs.fontWeight;
    s.fontStyle = cs.fontStyle;
    s.fontVariant = cs.fontVariant;
    s.fontStretch = cs.fontStretch;
    s.letterSpacing = cs.letterSpacing;
    s.wordSpacing = cs.wordSpacing;
    s.tabSize = cs.tabSize;
    s.textTransform = cs.textTransform;
    s.textAlign = cs.textAlign;
    s.textIndent = cs.textIndent;
    s.direction = cs.direction;
    s.paddingTop = cs.paddingTop;
    s.paddingRight = cs.paddingRight;
    s.paddingBottom = cs.paddingBottom;
    s.paddingLeft = cs.paddingLeft;
    s.borderTopWidth = cs.borderTopWidth;
    s.borderRightWidth = cs.borderRightWidth;
    s.borderBottomWidth = cs.borderBottomWidth;
    s.borderLeftWidth = cs.borderLeftWidth;
    s.borderStyle = "solid";
    if (isTextarea) {{
      s.display = "block";
      s.alignItems = "";
      s.lineHeight = cs.lineHeight;
      s.whiteSpace = "pre-wrap";
      s.wordWrap = "break-word";
      s.overflowWrap = cs.overflowWrap || "break-word";
      s.wordBreak = cs.wordBreak;
    }} else {{
      s.display = "flex";
      s.alignItems = "center";
      s.lineHeight = "normal";
      s.whiteSpace = "pre";
      s.wordWrap = "normal";
      s.overflowWrap = "normal";
      s.wordBreak = "normal";
    }}

    var val = el.value || "";
    var html = "";
    var last = 0;
    var re = /[A-Za-z][A-Za-z']{{1,31}}/g;
    var m;
    while ((m = re.exec(val)) !== null) {{
      html += escapeHtml(val.slice(last, m.index));
      var w = m[0];
      if (badSet.has(w)) {{
        html += '<span class="__nimble-bad">' + escapeHtml(w) + "</span>";
      }} else {{
        html += escapeHtml(w);
      }}
      last = m.index + w.length;
    }}
    html += escapeHtml(val.slice(last));
    if (isTextarea) {{
      html += "\n";
      mirrorEl.innerHTML = html;
      mirrorEl.scrollTop = el.scrollTop;
      mirrorEl.scrollLeft = el.scrollLeft;
    }} else {{
      mirrorEl.innerHTML = '<span class="__nimble-spell-inner">' + html + "</span>";
      var inner = mirrorEl.firstElementChild;
      if (inner) {{
        inner.style.transform = "translate3d(" + (-el.scrollLeft) + "px, 0, 0)";
      }}
    }}
  }}

  function applyHighlightsToEditable(el, badWords) {{
    clearVisualSpellHighlights();
    if (!window.__nimbleSpellEnabled || !el || !badWords || !badWords.length) return;
    var badSet = new Set(badWords);
    if (el.tagName === "INPUT" || el.tagName === "TEXTAREA") {{
      renderInputMirror(el, badSet);
      return;
    }}
    if (!el.isContentEditable || !window.CSS || !CSS.highlights || typeof Highlight === "undefined") return;
    try {{
      var ranges = [];
      var walker = document.createTreeWalker(el, NodeFilter.SHOW_TEXT);
      var node;
      while ((node = walker.nextNode())) {{
        var txt = node.nodeValue || "";
        var re = /[A-Za-z][A-Za-z']{{1,31}}/g;
        var m;
        while ((m = re.exec(txt)) !== null) {{
          if (badSet.has(m[0])) {{
            var r = document.createRange();
            r.setStart(node, m.index);
            r.setEnd(node, m.index + m[0].length);
            ranges.push(r);
          }}
        }}
      }}
      if (ranges.length) {{
        CSS.highlights.set("nimble-spelling", new Highlight(...ranges));
      }}
    }} catch (_) {{}}
  }}

  window.__nimbleSpellApply = function(seq, badWords) {{
    if (seq !== checkSeq || !window.__nimbleSpellEnabled) return;
    applyHighlightsToEditable(activeCheckEl, badWords);
  }};

  function scheduleSpellCheck(el) {{
    if (!window.__nimbleSpellEnabled) {{
      clearVisualSpellHighlights();
      return;
    }}
    if (!isEditableField(el)) return;
    activeCheckEl = el;
    clearTimeout(debounceTimer);
    debounceTimer = setTimeout(function() {{
      if (!window.__nimbleSpellEnabled || !activeCheckEl) return;
      var text = (activeCheckEl.tagName === "INPUT" || activeCheckEl.tagName === "TEXTAREA")
        ? (activeCheckEl.value || "")
        : (activeCheckEl.innerText || "");
      var matches = text.match(/[A-Za-z][A-Za-z']{{1,31}}/g) || [];
      if (!matches.length) {{
        clearVisualSpellHighlights();
        return;
      }}
      var unique = Array.from(new Set(matches)).slice(0, 180);
      var seq = ++checkSeq;
      postSpell({{ kind: "check", seq: seq, words: unique }});
    }}, 220);
  }}

  window.__nimbleSetSpellcheck = function(enabled) {{
    window.__nimbleSpellEnabled = Boolean(enabled);
    if (!window.__nimbleSpellEnabled) {{
      clearVisualSpellHighlights();
    }} else if (document.activeElement && isEditableField(document.activeElement)) {{
      scheduleSpellCheck(document.activeElement);
    }}
  }};

  function expandWordBounds(text, offset) {{
    var isWordChar = function(ch) {{ return /[A-Za-z']/.test(ch); }};
    var start = Math.max(0, Math.min(offset, text.length));
    if (start > 0 && (start === text.length || !isWordChar(text[start])) && isWordChar(text[start - 1])) {{
      start -= 1;
    }}
    if (start >= text.length || !isWordChar(text[start])) return null;
    var end = start;
    while (start > 0 && isWordChar(text[start - 1])) start -= 1;
    while (end < text.length && isWordChar(text[end])) end += 1;
    var word = text.slice(start, end).replace(/^'+|'+$/g, "");
    if (word.length < 2) return null;
    return {{ start: start, end: end, word: word }};
  }}

  function extractSingleWord(str) {{
    var cleaned = (str || "").trim().replace(/^[^A-Za-z']+|[^A-Za-z']+$/g, "");
    return /^[A-Za-z][A-Za-z']{{1,31}}$/.test(cleaned) ? cleaned : "";
  }}

  function captureContextTarget(ev) {{
    try {{
      var el = (ev && ev.target && ev.target.nodeType === 1) ? ev.target : document.activeElement;
      if (el && (el.tagName === "INPUT" || el.tagName === "TEXTAREA")) {{
        var val = el.value || "";
        var s = typeof el.selectionStart === "number" ? el.selectionStart : 0;
        var e = typeof el.selectionEnd === "number" ? el.selectionEnd : s;
        var editable = isEditableField(el);
        var selected = e > s ? val.slice(s, e) : "";
        var single = extractSingleWord(selected);
        if (single) {{
          var trimmedStart = s + selected.indexOf(single);
          window.__nimbleSpellTarget = {{ el: el, isInput: true, start: trimmedStart, end: trimmedStart + single.length, word: single, editable: editable }};
          postSpell({{ kind: "context", word: single, editable: editable, selection: selected.trim() }});
          return;
        }}
        if (!selected && editable) {{
          var bounds = expandWordBounds(val, s);
          if (bounds) {{
            window.__nimbleSpellTarget = {{ el: el, isInput: true, start: bounds.start, end: bounds.end, word: bounds.word, editable: true }};
            postSpell({{ kind: "context", word: bounds.word, editable: true, selection: "" }});
            return;
          }}
        }}
        window.__nimbleSpellTarget = null;
        postSpell({{ kind: "context", word: "", editable: editable, selection: selected.trim() }});
        return;
      }}

      var sel = window.getSelection ? window.getSelection() : null;
      var selText = sel ? String(sel).trim() : "";
      if (sel && sel.rangeCount > 0 && selText) {{
        var r = sel.getRangeAt(0).cloneRange();
        var hostEl = r.commonAncestorContainer.nodeType === 1 ? r.commonAncestorContainer : r.commonAncestorContainer.parentElement;
        var editable = Boolean(hostEl && hostEl.isContentEditable);
        var single = extractSingleWord(selText);
        window.__nimbleSpellTarget = single ? {{ el: hostEl, isInput: false, range: r, word: single, editable: editable }} : null;
        postSpell({{ kind: "context", word: single, editable: editable, selection: selText }});
        return;
      }}

      if (ev && typeof ev.clientX === "number" && document.caretRangeFromPoint) {{
        var cr = document.caretRangeFromPoint(ev.clientX, ev.clientY);
        if (cr && cr.startContainer && cr.startContainer.nodeType === 3) {{
          var txt = cr.startContainer.nodeValue || "";
          var bounds = expandWordBounds(txt, cr.startOffset);
          if (bounds) {{
            var host = cr.startContainer.parentElement;
            var editable = Boolean(host && host.isContentEditable);
            var wr = document.createRange();
            wr.setStart(cr.startContainer, bounds.start);
            wr.setEnd(cr.startContainer, bounds.end);
            window.__nimbleSpellTarget = {{ el: host, isInput: false, range: wr, word: bounds.word, editable: editable }};
            postSpell({{ kind: "context", word: bounds.word, editable: editable, selection: "" }});
            return;
          }}
        }}
      }}

      window.__nimbleSpellTarget = null;
      postSpell({{ kind: "context", word: "", editable: false, selection: "" }});
    }} catch (_) {{}}
  }}

  window.__nimbleSpellReplace = function(replacement) {{
    var target = window.__nimbleSpellTarget;
    if (!target || !target.editable || !replacement) return false;
    try {{
      if (target.isInput && target.el) {{
        var el = target.el;
        el.focus();
        el.setRangeText(replacement, target.start, target.end, "end");
        el.dispatchEvent(new Event("input", {{ bubbles: true }}));
        el.dispatchEvent(new Event("change", {{ bubbles: true }}));
        scheduleSpellCheck(el);
        return true;
      }}
      if (target.range) {{
        var sel = window.getSelection();
        if (sel) {{
          sel.removeAllRanges();
          sel.addRange(target.range);
        }}
        if (!document.execCommand("insertText", false, replacement)) {{
          target.range.deleteContents();
          target.range.insertNode(document.createTextNode(replacement));
        }}
        if (target.el) {{
          target.el.dispatchEvent(new Event("input", {{ bubbles: true }}));
          scheduleSpellCheck(target.el);
        }}
        return true;
      }}
    }} catch (_) {{}}
    return false;
  }};

  document.addEventListener("input", function(ev) {{ scheduleSpellCheck(ev.target); }}, true);
  document.addEventListener("focusin", function(ev) {{ scheduleSpellCheck(ev.target); }}, true);
  document.addEventListener("focusout", function() {{
    if (mirrorEl && mirrorEl.parentNode) mirrorEl.parentNode.removeChild(mirrorEl);
    mirrorEl = null;
  }}, true);
  document.addEventListener("scroll", function() {{
    syncMirrorPosition();
  }}, {{ passive: true, capture: true }});
  window.addEventListener("resize", function() {{
    syncMirrorPosition();
  }}, {{ passive: true }});
  document.addEventListener("mousedown", function(ev) {{
    if (ev.button === 2) captureContextTarget(ev);
  }}, true);
  document.addEventListener("contextmenu", function(ev) {{
    captureContextTarget(ev);
  }}, true);
  var selTimer = 0;
  document.addEventListener("selectionchange", function() {{
    var sel = window.getSelection && window.getSelection();
    if ((!sel || sel.isCollapsed) && !isEditableField(document.activeElement)) return;
    clearTimeout(selTimer);
    selTimer = setTimeout(function() {{ captureContextTarget(null); }}, 160);
  }}, true);
}})();"#,
    );
    webkit2gtk::UserScript::new(
        &source,
        webkit2gtk::UserContentInjectedFrames::TopFrame,
        webkit2gtk::UserScriptInjectionTime::End,
        &[],
        &[],
    )
}

#[cfg(target_os = "linux")]
fn attach_spellcheck_handler_to_manager(
    app: &AppHandle,
    win: &str,
    tab_id: u64,
    manager: &webkit2gtk::UserContentManager,
    prefs: &UserPreferences,
) {
    use webkit2gtk::{UserContentManagerExt, WebViewExt};

    manager.add_script(&nimble_spell_and_a11y_user_script(
        prefs.spellcheck_enabled,
        &prefs.default_font_family,
    ));

    if !manager.register_script_message_handler("nimbleSpell") {
        return;
    }

    let app_spell = app.clone();
    let win_spell = win.to_string();
    manager.connect_script_message_received(Some("nimbleSpell"), move |_mgr, js_result| {
        let Some(val) = js_result.js_value() else {
            return;
        };
        let raw = val.to_string();
        #[derive(Deserialize)]
        #[serde(tag = "kind", rename_all = "kebab-case")]
        enum SpellMsg {
            Context {
                word: String,
                editable: bool,
                selection: String,
            },
            Check {
                seq: u64,
                words: Vec<String>,
            },
        }
        let Ok(msg) = serde_json::from_str::<SpellMsg>(&raw) else {
            return;
        };
        match msg {
            SpellMsg::Context {
                word,
                editable,
                selection,
            } => {
                LAST_SPELL_CONTEXT.with(|cell| {
                    cell.borrow_mut().insert(
                        (win_spell.clone(), tab_id),
                        SpellContextTarget {
                            word,
                            editable,
                            selection,
                        },
                    );
                });
            }
            SpellMsg::Check { seq, words } => {
                let bad = spellcheck::find_misspelled(&words);
                let bad_json = serde_json::to_string(&bad).unwrap_or_else(|_| "[]".to_string());
                let js = format!(
                    "window.__nimbleSpellApply && window.__nimbleSpellApply({seq}, {bad_json});"
                );
                CONTENT_LAYERS.with(|cell| {
                    if let Some(wv) = cell
                        .borrow()
                        .get(&win_spell)
                        .and_then(|layer| layer.content_views.get(&tab_id))
                    {
                        wv.evaluate_javascript(&js, None, None, None::<&gio::Cancellable>, |_| {});
                    }
                });
                let _ = &app_spell;
            }
        }
    });
}

#[cfg(target_os = "linux")]
fn apply_preferences_to_webview(wv: &webkit2gtk::WebView, prefs: &UserPreferences) {
    use webkit2gtk::{SettingsExt, WebContextExt, WebViewExt};

    if let Some(settings) = WebViewExt::settings(wv) {
        let trimmed = prefs.default_font_family.trim();
        let font_family = if trimmed.is_empty() {
            "sans-serif"
        } else {
            trimmed
        };
        settings.set_default_font_family(font_family);
        if trimmed.is_empty() {
            settings.set_sans_serif_font_family("sans-serif");
            settings.set_serif_font_family("serif");
            settings.set_monospace_font_family("monospace");
        } else if trimmed.eq_ignore_ascii_case("serif") {
            settings.set_sans_serif_font_family("serif");
            settings.set_serif_font_family("serif");
            settings.set_monospace_font_family("monospace");
        } else if trimmed.eq_ignore_ascii_case("monospace") {
            settings.set_sans_serif_font_family("monospace");
            settings.set_serif_font_family("monospace");
            settings.set_monospace_font_family("monospace");
        } else {
            settings.set_sans_serif_font_family(trimmed);
            settings.set_serif_font_family(trimmed);
            settings.set_monospace_font_family("monospace");
        }
        settings.set_default_font_size(prefs.default_font_size.clamp(10, 32));
        settings.set_minimum_font_size(prefs.minimum_font_size.min(24));
        settings.set_enable_caret_browsing(prefs.caret_browsing);
    }
    if let Some(ctx) = wv.context() {
        let spellcheck_ready = system_integration::is_spellcheck_runtime_available();
        if prefs.spellcheck_enabled && spellcheck_ready {
            ctx.set_spell_checking_enabled(true);
            let langs: Vec<&str> = prefs
                .spellcheck_languages
                .iter()
                .map(String::as_str)
                .collect();
            if !langs.is_empty() {
                ctx.set_spell_checking_languages(&langs);
            }
        } else if ctx.is_spell_checking_enabled() {
            ctx.set_spell_checking_enabled(false);
        }
    }
    let font_json = serde_json::to_string(prefs.default_font_family.trim())
        .unwrap_or_else(|_| "\"\"".to_string());
    let spell_js = if prefs.spellcheck_enabled {
        "true"
    } else {
        "false"
    };
    let live_js = format!(
        "if (window.__nimbleApplyFontFamily) window.__nimbleApplyFontFamily({font_json});\nif (window.__nimbleSetSpellcheck) window.__nimbleSetSpellcheck({spell_js});"
    );
    wv.evaluate_javascript(&live_js, None, None, None::<&gio::Cancellable>, |_| {});
}

#[cfg(target_os = "linux")]
fn apply_preferences_to_open_webviews(app: &AppHandle, prefs: &UserPreferences) {
    let prefs_clone = prefs.clone();
    let _ = app.run_on_main_thread(move || {
        CONTENT_LAYERS.with(|cell| {
            let layers = cell.borrow();
            for layer in layers.values() {
                for wv in layer.content_views.values() {
                    apply_preferences_to_webview(wv, &prefs_clone);
                }
            }
        });
    });
}

#[cfg(target_os = "linux")]
const LINUX_CHROME_USER_AGENT: &str = "Mozilla/5.0 (X11; Linux x86_64) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/134.0.0.0 Safari/537.36";

#[cfg(target_os = "linux")]
const LINUX_SAFARI_USER_AGENT: &str = "Mozilla/5.0 (X11; Linux x86_64) AppleWebKit/605.1.15 (KHTML, like Gecko) Version/18.0 Safari/605.1.15";

#[cfg(target_os = "linux")]
const MACOS_SAFARI_USER_AGENT: &str = "Mozilla/5.0 (Macintosh; Intel Mac OS X 10_15_7) AppleWebKit/605.1.15 (KHTML, like Gecko) Version/18.3 Safari/605.1.15";

#[cfg_attr(not(target_os = "linux"), allow(dead_code))]
fn host_matches_domain(host: &str, domain: &str) -> bool {
    host == domain
        || (host.len() > domain.len()
            && host.ends_with(domain)
            && host.as_bytes()[host.len() - domain.len() - 1] == b'.')
}

/// Returns `true` for WebRTC video-conferencing / meeting platforms that select incompatible
/// Blink-only WebRTC pipelines (`createEncodedStreams`, `MediaStreamTrackProcessor`, Chrome SDP)
/// under a Chrome User-Agent or reject `Safari on Linux`, and instead require a macOS Safari
/// WebKit identity to run their native WebKit WebRTC stack (`RTCRtpScriptTransform`).
#[cfg_attr(not(target_os = "linux"), allow(dead_code))]
fn is_meeting_platform_host(host: &str) -> bool {
    let h = host.to_ascii_lowercase();
    h == "meet.google.com"
        || host_matches_domain(&h, "teams.microsoft.com")
        || host_matches_domain(&h, "teams.live.com")
        || host_matches_domain(&h, "teams.cloud.microsoft")
        || host_matches_domain(&h, "zoom.us")
        || h == "meet.jit.si"
        || host_matches_domain(&h, "8x8.vc")
        || host_matches_domain(&h, "webex.com")
        || host_matches_domain(&h, "whereby.com")
        || host_matches_domain(&h, "gather.town")
}

/// Returns `true` for background/embedded auth, widget, or CDN iframes whose navigation policy
/// callback must never overwrite the parent tab's top-level User-Agent or Shields configuration.
#[cfg(target_os = "linux")]
fn is_embedded_helper_iframe_url(raw_url: &str) -> bool {
    let Ok(parsed) = Url::parse(raw_url.trim()) else {
        return false;
    };
    let Some(host) = parsed.host_str() else {
        return false;
    };
    let h = host.to_ascii_lowercase();
    let p = parsed.path().to_ascii_lowercase();
    if (h == "accounts.google.com" || h == "accounts.youtube.com")
        && (p.starts_with("/gsi/")
            || p.contains("/rotatecookiespage")
            || p.contains("/checkcookie")
            || p.contains("/listaccounts")
            || p.contains("/iframe"))
    {
        return true;
    }
    matches!(
        h.as_str(),
        "ogs.google.com" | "contacts.google.com" | "clients6.google.com"
    ) || host_matches_domain(&h, "clients6.google.com")
        || host_matches_domain(&h, "gstatic.com")
        || host_matches_domain(&h, "cdn.office.net")
        || host_matches_domain(&h, "static.microsoft")
}

/// Returns the Linux WebKitGTK User-Agent for `raw_url`.
///
/// Modern web apps (Facebook/Messenger E2EE chat videos & calling, Telegram Web K/A WebM/AV1,
/// Vimeo MSE, etc.) disable MSE/WebM/video playback or reject the unsupported `Safari on Linux`
/// combination when they see `Version/18.0 Safari/605.1.15`, whereas they enable full MSE/media
/// support under a standard Linux Chrome User-Agent. Use the WebKit identity for sign-in,
/// YouTube's web player, and WebRTC meeting platforms (Google Meet, Microsoft Teams, Zoom Web,
/// Jitsi, Webex, Whereby, Gather) so they select their WebKit-compatible media/WebRTC paths.
#[cfg(target_os = "linux")]
fn linux_user_agent_for_url(raw_url: &str) -> &'static str {
    let Ok(parsed) = Url::parse(raw_url.trim()) else {
        return LINUX_CHROME_USER_AGENT;
    };
    if !matches!(parsed.scheme(), "http" | "https") {
        return LINUX_CHROME_USER_AGENT;
    }
    let Some(host) = parsed.host_str() else {
        return LINUX_CHROME_USER_AGENT;
    };
    let host_lower = host.to_ascii_lowercase();
    let path_lower = parsed.path().to_ascii_lowercase();

    if is_meeting_platform_host(&host_lower) {
        return MACOS_SAFARI_USER_AGENT;
    }

    let is_google_auth =
        host_lower == "accounts.google.com" || host_lower == "accounts.youtube.com";
    let is_embedded_google_widget = path_lower.starts_with("/gsi/")
        || path_lower.contains("/rotatecookiespage")
        || path_lower.contains("/iframe");
    if is_youtube_player_host(&host_lower)
        || (is_google_auth && !is_embedded_google_widget)
        || host_lower == "appleid.apple.com"
        || host_lower == "idmsa.apple.com"
        || host_lower == "icloud.com"
        || host_lower.ends_with(".icloud.com")
    {
        return LINUX_SAFARI_USER_AGENT;
    }
    LINUX_CHROME_USER_AGENT
}

#[cfg(target_os = "linux")]
fn is_youtube_player_host(host: &str) -> bool {
    matches!(host, "youtube.com" | "www.youtube.com" | "m.youtube.com")
}

#[cfg_attr(target_os = "macos", allow(dead_code))]
fn can_trim_renderer(last: Option<Instant>, now: Instant, busy: bool) -> bool {
    !busy && last.is_none_or(|at| now.saturating_duration_since(at) >= Duration::from_secs(60))
}

#[cfg_attr(target_os = "linux", allow(dead_code))]
fn all_windows_offscreen(offscreen_states: &[bool]) -> bool {
    !offscreen_states.is_empty() && offscreen_states.iter().all(|offscreen| *offscreen)
}

#[cfg(target_os = "linux")]
fn send_idle_trim_message(view: &webkit2gtk::WebView) {
    use webkit2gtk::WebViewExt;
    view.send_message_to_page(
        &webkit2gtk::UserMessage::new("nimble-idle-trim", None),
        None::<&gio::Cancellable>,
        |_| {},
    );
}

#[cfg(target_os = "linux")]
pub(crate) fn trim_host_allocator() {
    #[cfg(target_env = "gnu")]
    {
        unsafe extern "C" {
            fn malloc_trim(pad: usize) -> std::ffi::c_int;
        }
        // SAFETY: `malloc_trim(0)` is a thread-safe glibc hint that returns free
        // top-of-heap pages to the OS without invalidating live allocations.
        unsafe {
            let _ = malloc_trim(0);
        }
    }
}

#[cfg(target_os = "windows")]
pub(crate) fn trim_host_allocator() {
    #[link(name = "kernel32")]
    unsafe extern "system" {
        fn GetCurrentProcess() -> *mut std::ffi::c_void;
        fn SetProcessWorkingSetSize(
            h_process: *mut std::ffi::c_void,
            dw_minimum_working_set_size: usize,
            dw_maximum_working_set_size: usize,
        ) -> i32;
    }
    // SAFETY: Passing `usize::MAX` (`(SIZE_T)-1`) for both bounds is the documented
    // Win32 call to trim unused pages from the current process's working set safely.
    unsafe {
        let _ = SetProcessWorkingSetSize(GetCurrentProcess(), usize::MAX, usize::MAX);
    }
}

#[cfg(target_os = "macos")]
pub(crate) fn trim_host_allocator() {
    unsafe extern "C" {
        fn malloc_zone_pressure_relief(zone: *mut std::ffi::c_void, goal: usize) -> usize;
    }
    // SAFETY: Passing a null zone and goal 0 is the documented Darwin `<malloc/malloc.h>`
    // call to purge unused pages across all malloc zones without invalidating allocations.
    unsafe {
        let _ = malloc_zone_pressure_relief(std::ptr::null_mut(), 0);
    }
}

#[cfg(not(any(target_os = "linux", target_os = "windows", target_os = "macos")))]
pub(crate) fn trim_host_allocator() {}

#[cfg(target_os = "windows")]
#[derive(Default)]
struct WindowsTabTrimEntry {
    generation: u64,
    pending_until: Option<Instant>,
    last_trim: Option<Instant>,
    is_low: bool,
}

#[cfg(target_os = "windows")]
#[derive(Default)]
struct WindowsMemoryTrimTracker {
    tabs: HashMap<u64, WindowsTabTrimEntry>,
    last_topbar_trim: Option<Instant>,
    topbar_low: bool,
}

#[cfg(target_os = "windows")]
fn windows_memory_trim_tracker() -> &'static Mutex<WindowsMemoryTrimTracker> {
    static TRACKER: OnceLock<Mutex<WindowsMemoryTrimTracker>> = OnceLock::new();
    TRACKER.get_or_init(|| Mutex::new(WindowsMemoryTrimTracker::default()))
}

#[cfg(target_os = "windows")]
fn remove_windows_tab_trim_entry(tab_id: u64) {
    if let Ok(mut tracker) = windows_memory_trim_tracker().lock() {
        tracker.tabs.remove(&tab_id);
    }
}

#[cfg(target_os = "windows")]
fn mark_windows_tab_visible(tab_id: u64, view: &Webview) {
    let was_low = {
        let mut tracker = windows_memory_trim_tracker()
            .lock()
            .expect("windows trim tracker lock poisoned");
        let entry = tracker.tabs.entry(tab_id).or_default();
        entry.generation = entry.generation.wrapping_add(1);
        entry.pending_until = None;
        let prev = entry.is_low;
        entry.is_low = false;
        prev
    };
    if was_low {
        platform::webview::windows::set_memory_usage_low(view, false);
    }
}

#[cfg(target_os = "windows")]
fn schedule_windows_tab_idle_trim(app: &AppHandle, win: &str, tab_id: u64) {
    let deadline = Instant::now() + Duration::from_secs(8);
    let spawn_gen = {
        let mut tracker = windows_memory_trim_tracker()
            .lock()
            .expect("windows trim tracker lock poisoned");
        let entry = tracker.tabs.entry(tab_id).or_default();
        if entry.is_low {
            entry.pending_until = None;
            return;
        }
        let already_waiting = entry.pending_until.is_some();
        entry.pending_until = Some(deadline);
        if already_waiting {
            return;
        }
        entry.generation = entry.generation.wrapping_add(1);
        entry.generation
    };

    let app_h = app.clone();
    let win_l = win.to_string();
    tauri::async_runtime::spawn_blocking(move || {
        loop {
            let sleep_for = {
                let mut tracker = windows_memory_trim_tracker()
                    .lock()
                    .expect("windows trim tracker lock poisoned");
                let Some(entry) = tracker.tabs.get_mut(&tab_id) else {
                    return;
                };
                if entry.generation != spawn_gen || entry.is_low {
                    return;
                }
                let Some(until) = entry.pending_until else {
                    return;
                };
                let now = Instant::now();
                if now >= until {
                    entry.pending_until = None;
                    None
                } else {
                    Some(until.saturating_duration_since(now))
                }
            };
            if let Some(dur) = sleep_for {
                std::thread::sleep(dur);
                continue;
            }
            break;
        }

        let is_quiet_hidden = {
            let state = app_h.state::<ShellState>();
            let browser = state.browser.lock().expect("shell state lock poisoned");
            browser.windows.get(&win_l).is_some_and(|inner| {
                let visible = inner.snapshot.active_tab == tab_id
                    || inner
                        .snapshot
                        .visible_split()
                        .is_some_and(|pair| pair.contains(tab_id));
                if visible
                    || !inner.navigated_tabs.contains(&tab_id)
                    || inner.pending_restore_urls.contains_key(&tab_id)
                {
                    return false;
                }
                let loading = inner
                    .background_navigation
                    .get(&tab_id)
                    .is_some_and(|nav| nav.is_loading);
                !loading
            })
        };
        if !is_quiet_hidden {
            return;
        }
        let Some(view) = app_h.get_webview(&content_label(tab_id)) else {
            return;
        };
        if platform::webview::windows::is_playing_audio(&view) {
            return;
        }
        let should_trim = {
            let mut tracker = windows_memory_trim_tracker()
                .lock()
                .expect("windows trim tracker lock poisoned");
            let Some(entry) = tracker.tabs.get_mut(&tab_id) else {
                return;
            };
            let now = Instant::now();
            if entry.generation != spawn_gen
                || entry.is_low
                || !can_trim_renderer(entry.last_trim, now, false)
            {
                false
            } else {
                entry.last_trim = Some(now);
                entry.is_low = true;
                true
            }
        };
        if should_trim {
            platform::webview::windows::set_memory_usage_low(&view, true);
        }
    });
}

#[cfg(target_os = "windows")]
fn trim_idle_windows_views(app: &AppHandle, state: &ShellState, include_visible_and_topbar: bool) {
    let start_offscreen_gen = NON_LINUX_OFFSCREEN_GEN.load(std::sync::atomic::Ordering::Acquire);
    let (candidates, topbar_labels): (Vec<u64>, Vec<String>) = {
        let browser = state.browser.lock().expect("shell state lock poisoned");
        let mut tabs = Vec::new();
        let mut topbars = Vec::new();
        for (win_label, inner) in &browser.windows {
            if include_visible_and_topbar {
                topbars.push(topbar_label_for_window(win_label));
            }
            for tab in &inner.snapshot.tabs {
                let id = tab.id;
                if !inner.navigated_tabs.contains(&id)
                    || inner.pending_restore_urls.contains_key(&id)
                    || !matches!(inner.tab_pages.get(&id), Some(ShellPage::Web))
                {
                    continue;
                }
                let is_visible = inner.snapshot.active_tab == id
                    || inner
                        .snapshot
                        .visible_split()
                        .is_some_and(|pair| pair.contains(id));
                if !include_visible_and_topbar && is_visible {
                    continue;
                }
                let is_loading = if inner.snapshot.active_tab == id {
                    inner.snapshot.navigation.is_loading
                } else {
                    inner
                        .background_navigation
                        .get(&id)
                        .is_some_and(|nav| nav.is_loading)
                };
                if !is_loading {
                    tabs.push(id);
                }
            }
        }
        (tabs, topbars)
    };

    for tab_id in candidates {
        if include_visible_and_topbar
            && NON_LINUX_OFFSCREEN_GEN.load(std::sync::atomic::Ordering::Acquire)
                != start_offscreen_gen
        {
            return;
        }
        let eligible = {
            let tracker = windows_memory_trim_tracker()
                .lock()
                .expect("windows trim tracker lock poisoned");
            let now = Instant::now();
            tracker
                .tabs
                .get(&tab_id)
                .is_none_or(|e| !e.is_low && can_trim_renderer(e.last_trim, now, false))
        };
        if !eligible {
            continue;
        }
        let Some(view) = app.get_webview(&content_label(tab_id)) else {
            continue;
        };
        if platform::webview::windows::is_playing_audio(&view) {
            continue;
        }
        if include_visible_and_topbar
            && NON_LINUX_OFFSCREEN_GEN.load(std::sync::atomic::Ordering::Acquire)
                != start_offscreen_gen
        {
            return;
        }
        let claimed = {
            let mut tracker = windows_memory_trim_tracker()
                .lock()
                .expect("windows trim tracker lock poisoned");
            let entry = tracker.tabs.entry(tab_id).or_default();
            let now = Instant::now();
            if !entry.is_low && can_trim_renderer(entry.last_trim, now, false) {
                entry.last_trim = Some(now);
                entry.is_low = true;
                entry.pending_until = None;
                true
            } else {
                false
            }
        };
        if claimed {
            platform::webview::windows::set_memory_usage_low(&view, true);
        }
    }

    if include_visible_and_topbar {
        if NON_LINUX_OFFSCREEN_GEN.load(std::sync::atomic::Ordering::Acquire) != start_offscreen_gen
        {
            return;
        }
        let allow_topbar = {
            let mut tracker = windows_memory_trim_tracker()
                .lock()
                .expect("windows trim tracker lock poisoned");
            let now = Instant::now();
            if !tracker.topbar_low && can_trim_renderer(tracker.last_topbar_trim, now, false) {
                tracker.last_topbar_trim = Some(now);
                tracker.topbar_low = true;
                true
            } else {
                false
            }
        };
        if allow_topbar {
            for label in topbar_labels {
                if let Some(topbar) = app.get_webview(&label) {
                    platform::webview::windows::set_memory_usage_low(&topbar, true);
                }
            }
        }
    }
}

#[cfg(target_os = "windows")]
fn restore_windows_visible_memory_targets(app: &AppHandle, state: &ShellState) {
    let restore_topbar = {
        let mut tracker = windows_memory_trim_tracker()
            .lock()
            .expect("windows trim tracker lock poisoned");
        let prev = tracker.topbar_low;
        tracker.topbar_low = false;
        prev
    };
    let (visible_tabs, topbars): (Vec<u64>, Vec<String>) = {
        let browser = state.browser.lock().expect("shell state lock poisoned");
        let mut tabs = Vec::new();
        let mut bars = Vec::new();
        for (win_label, inner) in &browser.windows {
            if restore_topbar {
                bars.push(topbar_label_for_window(win_label));
            }
            for (tab_id, _) in inner.snapshot.visible_web_tabs() {
                tabs.push(tab_id);
            }
        }
        (tabs, bars)
    };
    for label in topbars {
        if let Some(topbar) = app.get_webview(&label) {
            platform::webview::windows::set_memory_usage_low(&topbar, false);
        }
    }
    for tab_id in visible_tabs {
        if let Some(view) = app.get_webview(&content_label(tab_id)) {
            mark_windows_tab_visible(tab_id, &view);
        }
    }
}

#[cfg(not(target_os = "linux"))]
static NON_LINUX_OFFSCREEN_GEN: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);

#[cfg(not(target_os = "linux"))]
fn non_linux_windows_all_offscreen(app: &AppHandle) -> bool {
    let labels = app.state::<ShellState>().open_window_labels();
    let mut states = Vec::with_capacity(labels.len());
    for label in labels {
        let Some(window) = app.get_window(&label) else {
            continue;
        };
        let minimized = window.is_minimized().unwrap_or(false);
        let hidden = !window.is_visible().unwrap_or(true);
        #[cfg(target_os = "macos")]
        let occluded = platform::webview::macos::is_window_occluded(app, &label);
        #[cfg(not(target_os = "macos"))]
        let occluded = false;
        states.push(minimized || hidden || occluded);
    }
    all_windows_offscreen(&states)
}

#[cfg(not(target_os = "linux"))]
fn resume_non_linux_visibility(app: &AppHandle) {
    NON_LINUX_OFFSCREEN_GEN.fetch_add(1, std::sync::atomic::Ordering::AcqRel);
    #[cfg(target_os = "windows")]
    {
        let state = app.state::<ShellState>();
        restore_windows_visible_memory_targets(app, &state);
    }
    #[cfg(not(target_os = "windows"))]
    let _ = app;
}

#[cfg(not(target_os = "linux"))]
fn schedule_non_linux_visibility_check(app: &AppHandle) {
    let generation = NON_LINUX_OFFSCREEN_GEN.fetch_add(1, std::sync::atomic::Ordering::AcqRel) + 1;
    let app_h = app.clone();
    tauri::async_runtime::spawn_blocking(move || {
        // Mirror Linux's workspace_visibility.rs: ignore brief peeks/minimizes (750ms),
        // then wait 4s before reclaiming idle renderer and host memory.
        std::thread::sleep(Duration::from_millis(750));
        if NON_LINUX_OFFSCREEN_GEN.load(std::sync::atomic::Ordering::Acquire) != generation {
            return;
        }
        if !non_linux_windows_all_offscreen(&app_h) {
            return;
        }
        std::thread::sleep(Duration::from_secs(4));
        if NON_LINUX_OFFSCREEN_GEN.load(std::sync::atomic::Ordering::Acquire) != generation {
            return;
        }
        if !non_linux_windows_all_offscreen(&app_h) {
            return;
        }
        #[cfg(target_os = "windows")]
        {
            let state = app_h.state::<ShellState>();
            trim_idle_windows_views(&app_h, &state, true);
        }
        trim_host_allocator();
    });
}

#[cfg(target_os = "linux")]
pub(crate) fn trim_idle_renderers(include_topbar: bool) {
    use gtk::prelude::WidgetExt;
    use webkit2gtk::WebViewExt;

    if backdrop::is_gesture_active() {
        return;
    }

    let targets: Vec<webkit2gtk::WebView> = WEB_PROCESS_POOL.with(|cell| {
        let mut pool = cell.borrow_mut();
        let now = Instant::now();
        let mut to_trim = Vec::new();
        for buckets in pool.values_mut() {
            prune_profile_pool_buckets(buckets);
            for bucket in buckets.iter_mut() {
                let live: Vec<_> = bucket.views.iter().filter_map(|w| w.upgrade()).collect();
                let busy = live
                    .iter()
                    .any(|peer| peer.is_mapped() || peer.is_playing_audio() || peer.is_loading());
                if can_trim_renderer(bucket.last_trim, now, busy)
                    && let Some(first) = live.into_iter().next()
                {
                    bucket.last_trim = Some(now);
                    to_trim.push(first);
                }
            }
        }
        to_trim
    });
    for view in targets {
        send_idle_trim_message(&view);
    }

    if include_topbar {
        thread_local! {
            static LAST_TOPBAR_TRIM: std::cell::Cell<Option<Instant>> =
                const { std::cell::Cell::new(None) };
        }
        let now = Instant::now();
        let allow_topbar = LAST_TOPBAR_TRIM.with(|cell| {
            if can_trim_renderer(cell.get(), now, false) {
                cell.set(Some(now));
                true
            } else {
                false
            }
        });
        if allow_topbar {
            let topbars: Vec<webkit2gtk::WebView> = CONTENT_LAYERS.with(|cell| {
                cell.borrow()
                    .values()
                    .map(|layer| layer.topbar.clone())
                    .collect()
            });
            for topbar in topbars {
                send_idle_trim_message(&topbar);
            }
        }
    }
}

// A WebKit heap can back multiple tabs. Reclaim only when the whole renderer
// is quiet, at most once per minute even if several tabs were hidden together.
#[cfg(target_os = "linux")]
fn claim_idle_trim(view: &webkit2gtk::WebView) -> bool {
    use gtk::prelude::WidgetExt;
    use webkit2gtk::WebViewExt;
    WEB_PROCESS_POOL.with(|cell| {
        let mut pool = cell.borrow_mut();
        let Some(bucket) = pool.values_mut().flatten().find(|bucket| {
            bucket
                .views
                .iter()
                .any(|w| w.upgrade().as_ref() == Some(view))
        }) else {
            return false;
        };
        let busy = bucket
            .views
            .iter()
            .filter_map(|w| w.upgrade())
            .any(|peer| peer.is_mapped() || peer.is_playing_audio() || peer.is_loading());
        let now = Instant::now();
        if !can_trim_renderer(bucket.last_trim, now, busy) {
            return false;
        }
        bucket.last_trim = Some(now);
        true
    })
}

#[cfg(target_os = "linux")]
fn attach_idle_trim(view: &webkit2gtk::WebView) {
    use gtk::prelude::{ObjectExt, WidgetExt};
    use std::cell::Cell;
    use std::rc::Rc;
    use webkit2gtk::{LoadEvent, WebViewExt};

    let pending = Rc::new(Cell::new(None::<glib::SourceId>));
    let schedule = {
        let pending = pending.clone();
        move |view: &webkit2gtk::WebView| {
            if let Some(id) = pending.take() {
                id.remove();
            }
            if view.is_mapped() || view.is_playing_audio() || view.is_loading() {
                return;
            }
            let weak = view.downgrade();
            let source = pending.clone();
            pending.set(Some(glib::timeout_add_local_once(
                Duration::from_secs(8),
                move || {
                    source.take();
                    let Some(view) = weak.upgrade() else { return };
                    if !claim_idle_trim(&view) {
                        return;
                    }
                    send_idle_trim_message(&view);
                },
            )));
        }
    };

    let cancel_on_map = pending.clone();
    view.connect_map(move |_| {
        if let Some(id) = cancel_on_map.take() {
            id.remove();
        }
    });
    let cancel_on_destroy = pending.clone();
    view.connect_destroy(move |_| {
        if let Some(id) = cancel_on_destroy.take() {
            id.remove();
        }
    });

    let schedule_unmap = schedule.clone();
    view.connect_unmap(move |view| {
        schedule_unmap(view);
    });
    let schedule_load = schedule.clone();
    view.connect_load_changed(move |view, event| {
        if event == LoadEvent::Finished {
            schedule_load(view);
        }
    });
    view.connect_notify_local(Some("is-playing-audio"), move |view, _| {
        if !view.is_playing_audio() {
            schedule(view);
        }
    });
}

#[cfg(target_os = "linux")]
fn sync_webview_user_agent_for_url(wv: &webkit2gtk::WebView, raw_url: &str) {
    use webkit2gtk::{SettingsExt, WebViewExt};

    if !(raw_url.starts_with("http://") || raw_url.starts_with("https://")) {
        return;
    }
    // Never let embedded Google/Microsoft helper iframes flip the parent tab's UA.
    if is_embedded_helper_iframe_url(raw_url) {
        return;
    }
    let target_ua = linux_user_agent_for_url(raw_url);
    if let Some(settings) = WebViewExt::settings(wv)
        && settings.user_agent().as_deref() != Some(target_ua)
    {
        settings.set_user_agent(Some(target_ua));
    }
}

#[cfg(target_os = "linux")]
fn enable_webkit_features_by_id(settings: &webkit2gtk::Settings, feature_ids: &[&str]) -> usize {
    use glib::translate::ToGlibPtr;
    use std::ffi::{CStr, c_char, c_int, c_void};

    type GetAllFeaturesFn = unsafe extern "C" fn() -> *mut c_void;
    type FeatureListLenFn = unsafe extern "C" fn(*mut c_void) -> usize;
    type FeatureListGetFn = unsafe extern "C" fn(*mut c_void, usize) -> *mut c_void;
    type FeatureListUnrefFn = unsafe extern "C" fn(*mut c_void);
    type FeatureGetIdFn = unsafe extern "C" fn(*mut c_void) -> *const c_char;
    type SetFeatureEnabledFn =
        unsafe extern "C" fn(*mut webkit2gtk::ffi::WebKitSettings, *mut c_void, c_int);

    unsafe extern "C" {
        fn dlsym(handle: *mut c_void, symbol: *const c_char) -> *mut c_void;
    }

    // RTLD_DEFAULT is NULL on glibc Linux.
    unsafe {
        let get_all = dlsym(
            std::ptr::null_mut(),
            c"webkit_settings_get_all_features".as_ptr(),
        );
        let list_len = dlsym(
            std::ptr::null_mut(),
            c"webkit_feature_list_get_length".as_ptr(),
        );
        let list_get = dlsym(std::ptr::null_mut(), c"webkit_feature_list_get".as_ptr());
        let list_unref = dlsym(std::ptr::null_mut(), c"webkit_feature_list_unref".as_ptr());
        let feat_id = dlsym(
            std::ptr::null_mut(),
            c"webkit_feature_get_identifier".as_ptr(),
        );
        let set_enabled = dlsym(
            std::ptr::null_mut(),
            c"webkit_settings_set_feature_enabled".as_ptr(),
        );
        if get_all.is_null()
            || list_len.is_null()
            || list_get.is_null()
            || list_unref.is_null()
            || feat_id.is_null()
            || set_enabled.is_null()
        {
            return 0;
        }

        let get_all: GetAllFeaturesFn = std::mem::transmute(get_all);
        let list_len: FeatureListLenFn = std::mem::transmute(list_len);
        let list_get: FeatureListGetFn = std::mem::transmute(list_get);
        let list_unref: FeatureListUnrefFn = std::mem::transmute(list_unref);
        let feat_id: FeatureGetIdFn = std::mem::transmute(feat_id);
        let set_enabled: SetFeatureEnabledFn = std::mem::transmute(set_enabled);

        let list = get_all();
        if list.is_null() {
            return 0;
        }
        let mut enabled_count = 0usize;
        let len = list_len(list);
        for idx in 0..len {
            let feature = list_get(list, idx);
            if feature.is_null() {
                continue;
            }
            let id_ptr = feat_id(feature);
            if id_ptr.is_null() {
                continue;
            }
            if let Ok(id_str) = CStr::from_ptr(id_ptr).to_str()
                && feature_ids.contains(&id_str)
            {
                set_enabled(settings.to_glib_none().0, feature, 1);
                enabled_count += 1;
                if enabled_count == feature_ids.len() {
                    break;
                }
            }
        }
        list_unref(list);
        enabled_count
    }
}

// Keep OPFS (`FileSystem` / `FileSystemWritableStream` / `AccessHandle`) disabled on WebKitGTK:
// WebKitGTK 2.54.x's storage backend does not implement `FileSystemSyncAccessHandle` (throwing
// `NotSupportedError: Backend does not support this operation` in Workers), so exposing
// `navigator.storage.getDirectory()` tricks E2EE apps like Facebook Messenger into taking their
// OPFS path instead of their working IndexedDB path and breaks video uploads/blob loading.
// Enable WebRTC conferencing features (`RTCEncodedStreamsQuirk`, `MediaStreamTrackProcessing`,
// `ExposeSpeakers`, `ExposeSpeakersWithoutMicrophone`, `WebRTCSFrameTransform`,
// `WebRTCRemoteVideoFrame`) so Google Meet, MS Teams, Zoom Web, Jitsi, and Webex calls work.
#[cfg(target_os = "linux")]
const LINUX_CONTENT_WEBKIT_FEATURES: &[&str] = &[
    "SourceBufferChangeType",
    "StorageAPI",
    "StorageAPIEstimate",
    "HiddenPageDOMTimerThrottlingAutoIncreases",
    "RTCEncodedStreamsQuirk",
    "ExposeSpeakers",
    "ExposeSpeakersWithoutMicrophone",
    "WebRTCSFrameTransform",
    "WebRTCRemoteVideoFrame",
];

#[cfg(target_os = "linux")]
fn apply_content_webview_settings(settings: &webkit2gtk::Settings) {
    use webkit2gtk::{HardwareAccelerationPolicy, SettingsExt};

    // Explicitly enable persistent HTML5 storage (localStorage, IndexedDB, WebSQL)
    // so web apps and QR/OAuth logins behave identically to Chrome/Brave across restarts.
    settings.set_enable_html5_local_storage(true);
    settings.set_enable_html5_database(true);
    // Keep GPU compositing permanently active (matching Chromium/Brave) so scrolling does
    // not fall back to CPU repainting or stagger when media/3D layers enter the viewport.
    settings.set_hardware_acceleration_policy(HardwareAccelerationPolicy::Always);
    settings.set_enable_webgl(true);
    // Explicitly enable full HTML5 media, MediaSource, MediaCapabilities, WebRTC, WebAudio,
    // inline playback, EME, SourceBuffer.changeType(), and StorageAPI (`navigator.storage.estimate`)
    // so Facebook/Messenger chat video, Telegram Web, YouTube, and Vimeo work smoothly.
    settings.set_enable_media(true);
    settings.set_enable_mediasource(true);
    settings.set_enable_media_capabilities(true);
    settings.set_enable_media_stream(true);
    settings.set_enable_webrtc(true);
    settings.set_enable_encrypted_media(true);
    settings.set_enable_webaudio(true);
    settings.set_media_playback_allows_inline(true);
    let _ = enable_webkit_features_by_id(settings, LINUX_CONTENT_WEBKIT_FEATURES);
    // Let WebKit restore eligible history entries. Keep the DocumentBrowser cache
    // model and per-process memory pressure limits instead of retaining views ourselves.
    settings.set_enable_page_cache(true);
    settings.set_enable_smooth_scrolling(true);
    settings.set_enable_site_specific_quirks(true);
    // Enable Web Inspector in both dev and personal release builds for local development workflows.
    settings.set_enable_developer_extras(true);
    settings.set_javascript_can_access_clipboard(true);
    // Required so async OAuth flows (e.g. `await fetch()` -> `window.open()` for Facebook/Google login)
    // are not silently dropped after the initial click gesture expires.
    settings.set_javascript_can_open_windows_automatically(true);
    settings.set_allow_modal_dialogs(true);

    // Default to a standard Linux Chrome User-Agent so sites like Facebook/Messenger chat,
    // Telegram Web, and Vimeo do not reject the synthetic `Safari on Linux` combination or
    // disable MSE/WebM/video playback (`sync_webview_user_agent_for_url` switches to WebKit
    // Safari UA for YouTube and Google Accounts / Apple ID sign-in pages).
    settings.set_user_agent(Some(LINUX_CHROME_USER_AGENT));
}

#[cfg(target_os = "linux")]
fn configure_content_webview_settings(wv: &webkit2gtk::WebView) {
    use webkit2gtk::WebViewExt;

    if let Some(settings) = WebViewExt::settings(wv) {
        apply_content_webview_settings(&settings);
        if let Some(uri) = wv.uri() {
            sync_webview_user_agent_for_url(wv, uri.as_str());
        }
    }
}

#[cfg(target_os = "linux")]
fn shields_config_for_url(
    state: &ShellState,
    raw_url: &str,
) -> (PathBuf, String, SiteShieldsConfig) {
    let host = host_from_url(raw_url);
    let browser = state.browser.lock().expect("shell state lock poisoned");
    let config = browser.shields.effective_for_host(host.as_deref());
    let custom = browser.shields.custom_rules.clone();
    (state.content_filters_dir.clone(), custom, config)
}

#[cfg(target_os = "linux")]
fn record_tab_shields_block(app: &AppHandle, win: &str, id: u64, domain: &str) {
    thread_local! {
        static SHIELDS_EMIT_PENDING: RefCell<HashSet<String>> = RefCell::new(HashSet::new());
    }

    let state = app.state::<ShellState>();
    let should_emit = {
        let mut browser = state.browser.lock().expect("shell state lock poisoned");
        let is_regular = browser.profile_for(win) == Ok(None);
        let Some(inner) = browser.windows.get_mut(win) else {
            return;
        };
        if !inner.snapshot.tabs.iter().any(|tab| tab.id == id) {
            return;
        }
        inner.tab_shields.entry(id).or_default().record(domain);
        let is_active = inner.snapshot.active_tab == id;
        if is_regular {
            browser.shields.total_blocked = browser.shields.total_blocked.saturating_add(1);
        }
        is_active
    };

    if !should_emit {
        return;
    }

    let app_h = app.clone();
    let win_label = win.to_string();
    let _ = app.run_on_main_thread(move || {
        let inserted = SHIELDS_EMIT_PENDING.with(|set| set.borrow_mut().insert(win_label.clone()));
        if !inserted {
            return;
        }
        let app_inner = app_h.clone();
        let win_inner = win_label.clone();
        glib::timeout_add_local_once(Duration::from_millis(160), move || {
            SHIELDS_EMIT_PENDING.with(|set| {
                set.borrow_mut().remove(&win_inner);
            });
            let state = app_inner.state::<ShellState>();
            let snapshot = {
                let mut browser = state.browser.lock().expect("shell state lock poisoned");
                recompute_window_in_browser(&mut browser, &win_inner, &state.home_url)
                    .map(|(snap, _)| snap)
            };
            if let Some(snap) = snapshot {
                emit_shell_state(&app_inner, &win_inner, &snap);
            }
        });
    });
}

#[cfg(target_os = "linux")]
fn nimble_auth_user_script() -> webkit2gtk::UserScript {
    webkit2gtk::UserScript::new(
        r#"(function() {
  if (window.__nimbleAuthHooked) return;
  window.__nimbleAuthHooked = true;
  var lastKey = "";
  var lastTs = 0;
  var STORAGE_KEY = "__nimbleLastLoginIdentity";

  function isEmailStr(v) {
    return /^[^\s@]+@[^\s@]+\.[^\s@]+$/.test(v);
  }
  function isVisibleInput(el) {
    if (!el || el.disabled) return false;
    var t = (el.type || "text").toLowerCase();
    return t !== "hidden" && t !== "submit" && t !== "button" && t !== "checkbox" && t !== "radio" && t !== "password" && t !== "search";
  }
  function rememberIdentity(username, email) {
    try {
      if (username || email) {
        sessionStorage.setItem(STORAGE_KEY, JSON.stringify({ username: username || "", email: email || "" }));
      }
    } catch (_) {}
  }
  function loadRememberedIdentity() {
    try {
      var raw = sessionStorage.getItem(STORAGE_KEY);
      if (raw) return JSON.parse(raw);
    } catch (_) {}
    return { username: "", email: "" };
  }
  function collectIdentity(scope, pwInput) {
    var root = scope || document;
    var username = "";
    var email = "";

    var emailEl = root.querySelector('input[type="email"], input[autocomplete="email"], input[name*="email" i], input[id*="email" i], input[name*="mail" i]');
    if (emailEl && isVisibleInput(emailEl) && emailEl.value && emailEl.value.trim()) {
      email = emailEl.value.trim();
    }

    var userEl = root.querySelector('input[autocomplete="username"], input[name*="user" i], input[name*="login" i], input[id*="user" i], input[id*="login" i]');
    if (userEl && userEl !== pwInput && isVisibleInput(userEl) && userEl.value && userEl.value.trim()) {
      var uv = userEl.value.trim();
      if (isEmailStr(uv) && !email) {
        email = uv;
      } else {
        username = uv;
      }
    }

    if (!username && !email) {
      var inputs = root.querySelectorAll("input");
      for (var i = 0; i < inputs.length; i++) {
        var el = inputs[i];
        if (el !== pwInput && isVisibleInput(el) && el.value && el.value.trim()) {
          var v = el.value.trim();
          if (isEmailStr(v)) {
            if (!email) email = v;
          } else if (!username) {
            username = v;
          }
        }
      }
    }

    if (!username && !email && root !== document) {
      return collectIdentity(document, pwInput);
    }
    if (!username && !email) {
      var saved = loadRememberedIdentity();
      username = saved.username || "";
      email = saved.email || "";
    }
    if (!username && email) {
      username = email;
    }
    return { username: username, email: email };
  }

  document.addEventListener("change", function(ev) {
    var t = ev.target;
    if (!t || t.tagName !== "INPUT" || !isVisibleInput(t) || !t.value) return;
    var v = t.value.trim();
    if (!v || v.length > 160) return;
    var hint = ((t.type || "") + " " + (t.name || "") + " " + (t.id || "") + " " + (t.autocomplete || "")).toLowerCase();
    if (isEmailStr(v) || hint.indexOf("mail") !== -1) {
      var prev = loadRememberedIdentity();
      rememberIdentity(prev.username, v);
    } else if (hint.indexOf("user") !== -1 || hint.indexOf("login") !== -1 || hint.indexOf("account") !== -1) {
      var prev2 = loadRememberedIdentity();
      rememberIdentity(v, prev2.email);
    }
  }, true);

  function report(scope, pwInput) {
    try {
      if (!pwInput || !pwInput.value) return;
      var id = collectIdentity(scope, pwInput);
      if (!id.username && !id.email) return;
      rememberIdentity(id.username, id.email);
      var key = id.username + "\0" + id.email + "\0" + pwInput.value;
      var now = Date.now();
      if (key === lastKey && now - lastTs < 2500) return;
      lastKey = key;
      lastTs = now;
      if (window.webkit && window.webkit.messageHandlers && window.webkit.messageHandlers.nimbleAuth) {
        window.webkit.messageHandlers.nimbleAuth.postMessage(JSON.stringify({
          username: id.username,
          email: id.email,
          password: pwInput.value,
          url: window.location.href || "",
          siteName: ""
        }));
      }
    } catch (_) {}
  }
  document.addEventListener("submit", function(ev) {
    var form = ev.target;
    if (!form || !form.querySelector) return;
    report(form, form.querySelector('input[type="password"]'));
  }, true);
  document.addEventListener("keydown", function(ev) {
    if (ev.key !== "Enter") return;
    var t = ev.target;
    if (t && t.tagName === "INPUT" && t.type === "password" && t.value) {
      report(t.form || document, t);
    }
  }, true);
  document.addEventListener("click", function(ev) {
    var btn = ev.target && ev.target.closest ? ev.target.closest('button, input[type="submit"]') : null;
    if (!btn) return;
    var scope = btn.form || document;
    var pw = scope.querySelector('input[type="password"]');
    if (pw && pw.value) report(scope, pw);
  }, true);
})();"#,
        webkit2gtk::UserContentInjectedFrames::TopFrame,
        webkit2gtk::UserScriptInjectionTime::End,
        &[],
        &[],
    )
}

#[cfg(target_os = "linux")]
fn nimble_zoom_user_script() -> webkit2gtk::UserScript {
    webkit2gtk::UserScript::new(
        r#"(function() {
  if (window.__nimbleZoomBridgeInstalled) return;
  window.__nimbleZoomBridgeInstalled = true;

  function postZoom(kind) {
    try {
      var h = window.webkit && window.webkit.messageHandlers && window.webkit.messageHandlers.nimbleZoom;
      if (h) h.postMessage(kind);
    } catch (_) {}
  }

  var wheelAcc = 0;
  var wheelLastAt = 0;

  function onWheel(ev) {
    if (!ev.ctrlKey || ev.altKey || ev.metaKey || ev.defaultPrevented) return;
    var dy = ev.deltaY;
    if (!Number.isFinite(dy) || dy === 0) return;
    if (ev.deltaMode === 1) dy *= 40;
    else if (ev.deltaMode === 2) dy *= 120;
    Promise.resolve().then(function() {
      if (ev.defaultPrevented) return;
      var now = performance.now();
      if (now - wheelLastAt > 240) wheelAcc = 0;
      wheelLastAt = now;
      wheelAcc += dy;
      var threshold = 28;
      if (wheelAcc <= -threshold) {
        wheelAcc = 0;
        postZoom("in");
      } else if (wheelAcc >= threshold) {
        wheelAcc = 0;
        postZoom("out");
      }
    });
  }

  function onKeyDown(ev) {
    if (!ev.ctrlKey || ev.altKey || ev.metaKey || ev.defaultPrevented) return;
    var kind = null;
    if (ev.key === "+" || ev.key === "=" || ev.code === "Equal" || ev.code === "NumpadAdd") {
      kind = "in";
    } else if (ev.key === "-" || ev.key === "_" || ev.code === "Minus" || ev.code === "NumpadSubtract") {
      kind = "out";
    } else if (ev.key === "0" || ev.code === "Digit0" || ev.code === "Numpad0") {
      kind = "reset";
    }
    if (!kind) return;
    Promise.resolve().then(function() {
      if (ev.defaultPrevented) return;
      postZoom(kind);
    });
  }

  function attachLate() {
    window.removeEventListener("wheel", onWheel, false);
    window.removeEventListener("keydown", onKeyDown, false);
    window.addEventListener("wheel", onWheel, { capture: false, passive: true });
    window.addEventListener("keydown", onKeyDown, false);
  }

  attachLate();
  if (document.readyState === "loading") {
    document.addEventListener("DOMContentLoaded", attachLate, { once: true });
  }
  window.addEventListener("load", attachLate, { once: true });
})();"#,
        webkit2gtk::UserContentInjectedFrames::AllFrames,
        webkit2gtk::UserScriptInjectionTime::End,
        &[],
        &[],
    )
}

#[cfg(target_os = "linux")]
fn attach_zoom_handler_to_manager(
    app: &AppHandle,
    win: &str,
    manager: &webkit2gtk::UserContentManager,
) {
    use webkit2gtk::UserContentManagerExt;

    manager.add_script(&nimble_zoom_user_script());
    manager.add_script(&wheel::script());
    if !manager.register_script_message_handler("nimbleZoom") {
        return;
    }

    let app_zoom = app.clone();
    let win_zoom = win.to_string();
    manager.connect_script_message_received(Some("nimbleZoom"), move |_mgr, js_result| {
        let Some(val) = js_result.js_value() else {
            return;
        };
        let action = match val.to_string().trim() {
            "in" => ZoomAction::In,
            "out" => ZoomAction::Out,
            "reset" => ZoomAction::Reset,
            _ => return,
        };
        let state = app_zoom.state::<ShellState>();
        let _ = apply_tab_zoom(&app_zoom, &state, &win_zoom, action);
    });
}

#[cfg(target_os = "linux")]
const NIMBLE_WEBRTC_COMPAT_SCRIPT_SOURCE: &str = r#"(function() {
  if (window.__nimbleWebRtcCompatInstalled) return;
  window.__nimbleWebRtcCompatInstalled = true;

  var ssrcCounter = 100100100;
  function nextSsrc() {
    ssrcCounter += 17;
    return String(ssrcCounter);
  }

  function encodeNbl1(val) {
    if (!val || (!/[^A-Za-z0-9+/]/.test(val) && val.indexOf("NBL1/") !== 0)) {
      return val;
    }
    var out = "NBL1/";
    for (var i = 0; i < val.length; i++) {
      var ch = val.charAt(i);
      if (/[A-Za-z0-9+]/.test(ch)) {
        out += ch;
      } else {
        var hex = val.charCodeAt(i).toString(16).toUpperCase();
        out += "/" + (hex.length < 2 ? "0" + hex : hex);
      }
    }
    return out;
  }

  function decodeNbl1(val) {
    if (!val || val.indexOf("NBL1/") !== 0) return val;
    var body = val.slice(5);
    var out = "";
    for (var i = 0; i < body.length; i++) {
      if (
        body.charAt(i) === "/" &&
        i + 2 < body.length &&
        /^[0-9A-Fa-f]{2}$/.test(body.slice(i + 1, i + 3))
      ) {
        out += String.fromCharCode(parseInt(body.slice(i + 1, i + 3), 16));
        i += 2;
      } else {
        out += body.charAt(i);
      }
    }
    return out;
  }

  function patchOfferSdp(sdp) {
    if (!sdp || typeof sdp !== "string") return sdp;
    var sections = sdp.split(/(?=^m=)/m);
    if (sections.length < 2) return sdp;
    var changed = false;
    var out = [sections[0]];
    for (var i = 1; i < sections.length; i++) {
      var sec = sections[i];
      var isVideo = sec.indexOf("m=video ") === 0;
      var isAudio = sec.indexOf("m=audio ") === 0;
      var isSending = /^a=(sendonly|sendrecv)\r?$/m.test(sec);
      if ((isVideo || isAudio) && isSending && !/^a=ssrc:/m.test(sec)) {
        changed = true;
        var streamId = "nimble-stream-" + i;
        var trackId = "nimble-track-" + i;
        var msidMatch = sec.match(/^a=msid:([^\r\n]+)\r?$/m);
        if (msidMatch) {
          var parts = msidMatch[1].trim().split(/\s+/);
          if (parts.length >= 2) {
            streamId = parts[0];
            trackId = parts[1];
          } else if (parts.length === 1 && parts[0]) {
            streamId = parts[0];
            trackId = parts[0] + "-t";
            sec = sec.replace(
              /^a=msid:[^\r\n]+/m,
              "a=msid:" + streamId + " " + trackId
            );
          }
        }
        var cname = "nimble-cname";
        var s1 = nextSsrc();
        var extra = [];
        if (isVideo && /^a=rtpmap:\d+ rtx\//mi.test(sec)) {
          var s2 = nextSsrc();
          extra.push("a=ssrc-group:FID " + s1 + " " + s2);
          extra.push("a=ssrc:" + s1 + " cname:" + cname);
          extra.push("a=ssrc:" + s1 + " msid:" + streamId + " " + trackId);
          extra.push("a=ssrc:" + s2 + " cname:" + cname);
          extra.push("a=ssrc:" + s2 + " msid:" + streamId + " " + trackId);
        } else {
          extra.push("a=ssrc:" + s1 + " cname:" + cname);
          extra.push("a=ssrc:" + s1 + " msid:" + streamId + " " + trackId);
        }
        var nl = sec.indexOf("\r\n") !== -1 ? "\r\n" : "\n";
        if (sec.charAt(sec.length - 1) !== "\n") sec += nl;
        sec += extra.join(nl) + nl;
      }
      out.push(sec);
    }
    return changed ? out.join("") : sdp;
  }

  function encodeRemoteSdp(sdp) {
    if (!sdp || typeof sdp !== "string") return sdp;
    var nl = sdp.indexOf("\r\n") !== -1 ? "\r\n" : "\n";
    var patched = sdp
      .replace(/^(a=ice-ufrag:)([^\r\n]+)/gm, function(_, p, v) {
        return p + encodeNbl1(v);
      })
      .replace(/^(a=ice-pwd:)([^\r\n]+)/gm, function(_, p, v) {
        return p + encodeNbl1(v);
      })
      .replace(/^(a=candidate:[^\r\n]*\bufrag )([^\s\r\n]+)/gm, function(_, p, v) {
        return p + encodeNbl1(v);
      });

    var sections = patched.split(/(?=^m=)/m);
    if (sections.length > 2) {
      var firstUfrag = null;
      var firstPwd = null;
      var firstFp = null;
      var firstSetup = null;
      for (var i = 1; i < sections.length; i++) {
        var m;
        if (!firstUfrag && (m = sections[i].match(/^a=ice-ufrag:([^\r\n]+)/m))) firstUfrag = m[1];
        if (!firstPwd && (m = sections[i].match(/^a=ice-pwd:([^\r\n]+)/m))) firstPwd = m[1];
        if (!firstFp && (m = sections[i].match(/^a=fingerprint:([^\r\n]+)/m))) firstFp = m[1];
        if (!firstSetup && (m = sections[i].match(/^a=setup:([^\r\n]+)/m))) firstSetup = m[1];
      }
      var out = [sections[0]];
      for (var j = 1; j < sections.length; j++) {
        var sec = sections[j];
        var add = [];
        if (firstUfrag && !/^a=ice-ufrag:/m.test(sec)) add.push("a=ice-ufrag:" + firstUfrag);
        if (firstPwd && !/^a=ice-pwd:/m.test(sec)) add.push("a=ice-pwd:" + firstPwd);
        if (firstFp && !/^a=fingerprint:/m.test(sec)) add.push("a=fingerprint:" + firstFp);
        if (firstSetup && !/^a=setup:/m.test(sec)) add.push("a=setup:" + firstSetup);
        if (add.length > 0) {
          if (sec.charAt(sec.length - 1) !== "\n") sec += nl;
          sec += add.join(nl) + nl;
        }
        out.push(sec);
      }
      patched = out.join("");
    }
    return patched;
  }

  function decodeRemoteSdp(sdp) {
    if (!sdp || typeof sdp !== "string" || sdp.indexOf("NBL1/") === -1) return sdp;
    return sdp
      .replace(/^(a=ice-ufrag:)(NBL1\/[^\r\n]+)/gm, function(_, p, v) {
        return p + decodeNbl1(v);
      })
      .replace(/^(a=ice-pwd:)(NBL1\/[^\r\n]+)/gm, function(_, p, v) {
        return p + decodeNbl1(v);
      })
      .replace(/^(a=candidate:[^\r\n]*\bufrag )(NBL1\/[^\s\r\n]+)/gm, function(_, p, v) {
        return p + decodeNbl1(v);
      });
  }

  var PC = window.RTCPeerConnection;
  if (PC && PC.prototype) {
    var origCreateOffer = PC.prototype.createOffer;
    if (typeof origCreateOffer === "function") {
      PC.prototype.createOffer = function() {
        var self = this;
        var args = arguments;
        return Promise.resolve(origCreateOffer.apply(self, args)).then(function(res) {
          if (res && typeof res.sdp === "string") {
            var patched = patchOfferSdp(res.sdp);
            if (patched !== res.sdp) {
              return { type: res.type, sdp: patched };
            }
          }
          return res;
        });
      };
    }

    var origSetRemoteDescription = PC.prototype.setRemoteDescription;
    if (typeof origSetRemoteDescription === "function") {
      PC.prototype.setRemoteDescription = function(desc) {
        var arg = desc;
        if (desc && typeof desc.sdp === "string") {
          var encoded = encodeRemoteSdp(desc.sdp);
          if (encoded !== desc.sdp) {
            arg = { type: desc.type, sdp: encoded };
          }
        }
        var rest = Array.prototype.slice.call(arguments, 1);
        rest.unshift(arg);
        return origSetRemoteDescription.apply(this, rest);
      };
    }

    var remoteProps = [
      "remoteDescription",
      "currentRemoteDescription",
      "pendingRemoteDescription"
    ];
    for (var rp = 0; rp < remoteProps.length; rp++) {
      (function(prop) {
        var descriptor = Object.getOwnPropertyDescriptor(PC.prototype, prop);
        if (!descriptor || typeof descriptor.get !== "function") return;
        Object.defineProperty(PC.prototype, prop, {
          configurable: true,
          enumerable: descriptor.enumerable,
          get: function() {
            var val = descriptor.get.call(this);
            if (val && typeof val.sdp === "string" && val.sdp.indexOf("NBL1/") !== -1) {
              var decoded = decodeRemoteSdp(val.sdp);
              try {
                return new RTCSessionDescription({ type: val.type, sdp: decoded });
              } catch (_) {
                return { type: val.type, sdp: decoded };
              }
            }
            return val;
          }
        });
      })(remoteProps[rp]);
    }

    var origAddIceCandidate = PC.prototype.addIceCandidate;
    if (typeof origAddIceCandidate === "function") {
      PC.prototype.addIceCandidate = function(cand) {
        if (cand && typeof cand.candidate === "string" && /\bssltcp\b/i.test(cand.candidate)) {
          return Promise.resolve();
        }
        var arg = cand;
        if (cand && typeof cand === "object" && typeof cand.candidate === "string") {
          var patchedCand = cand.candidate.replace(
            /(\bufrag )([^\s\r\n]+)/g,
            function(_, p, v) {
              return p + encodeNbl1(v);
            }
          );
          var patchedUfrag =
            typeof cand.usernameFragment === "string"
              ? encodeNbl1(cand.usernameFragment)
              : cand.usernameFragment;
          if (patchedCand !== cand.candidate || patchedUfrag !== cand.usernameFragment) {
            arg = {
              candidate: patchedCand,
              sdpMid: cand.sdpMid,
              sdpMLineIndex: cand.sdpMLineIndex,
              usernameFragment: patchedUfrag
            };
          }
        }
        var rest = Array.prototype.slice.call(arguments, 1);
        rest.unshift(arg);
        return origAddIceCandidate.apply(this, rest);
      };
    }
  }

  function extractExactDeviceId(trackConstraints) {
    if (!trackConstraints || typeof trackConstraints !== "object") return null;
    var d = trackConstraints.deviceId;
    if (typeof d === "string" && d) return d;
    if (d && typeof d === "object") {
      if (typeof d.exact === "string" && d.exact) return d.exact;
      if (Array.isArray(d.exact) && d.exact.length === 1 && typeof d.exact[0] === "string") {
        return d.exact[0];
      }
    }
    return null;
  }

  function dropDeviceId(trackConstraints) {
    if (!trackConstraints || typeof trackConstraints !== "object") return trackConstraints;
    var clone = {};
    var keys = Object.keys(trackConstraints);
    for (var i = 0; i < keys.length; i++) {
      if (keys[i] !== "deviceId") clone[keys[i]] = trackConstraints[keys[i]];
    }
    return Object.keys(clone).length > 0 ? clone : true;
  }

  if (
    window.MediaDevices &&
    MediaDevices.prototype &&
    typeof MediaDevices.prototype.getUserMedia === "function"
  ) {
    var origGetUserMedia = MediaDevices.prototype.getUserMedia;
    MediaDevices.prototype.getUserMedia = function(constraints) {
      var self = this;
      return origGetUserMedia.apply(self, arguments).catch(function(err) {
        var name = err && err.name;
        if (
          (name !== "OverconstrainedError" && name !== "NotFoundError") ||
          !constraints ||
          typeof constraints !== "object" ||
          typeof self.enumerateDevices !== "function"
        ) {
          throw err;
        }
        var videoId = extractExactDeviceId(constraints.video);
        var audioId = extractExactDeviceId(constraints.audio);
        if (!videoId && !audioId) {
          throw err;
        }
        return self.enumerateDevices().then(function(devices) {
          var hasVideo = !videoId;
          var hasAudio = !audioId;
          for (var i = 0; i < devices.length; i++) {
            if (videoId && devices[i].kind === "videoinput" && devices[i].deviceId === videoId) {
              hasVideo = true;
            }
            if (audioId && devices[i].kind === "audioinput" && devices[i].deviceId === audioId) {
              hasAudio = true;
            }
          }
          if (hasVideo && hasAudio) {
            throw err;
          }
          var retry = {};
          var keys = Object.keys(constraints);
          for (var k = 0; k < keys.length; k++) {
            retry[keys[k]] = constraints[keys[k]];
          }
          if (!hasVideo && constraints.video) retry.video = dropDeviceId(constraints.video);
          if (!hasAudio && constraints.audio) retry.audio = dropDeviceId(constraints.audio);
          return origGetUserMedia.call(self, retry);
        });
      });
    };
  }
})();"#;

#[cfg(target_os = "linux")]
fn nimble_webrtc_compat_user_script() -> webkit2gtk::UserScript {
    webkit2gtk::UserScript::new(
        NIMBLE_WEBRTC_COMPAT_SCRIPT_SOURCE,
        webkit2gtk::UserContentInjectedFrames::AllFrames,
        webkit2gtk::UserScriptInjectionTime::Start,
        &[],
        &[],
    )
}

#[cfg(target_os = "linux")]
fn nimble_file_drop_bridge_user_script() -> webkit2gtk::UserScript {
    webkit2gtk::UserScript::new(
        r#"(function() {
  if (window.__nimbleFileDropBridgeInstalled) return;
  window.__nimbleFileDropBridgeInstalled = true;
  window.__nimbleNativeDropHadFilesAt = 0;

  // On GTK3 + Wayland, WebKitGTK 2.54 can deliver a native `drop` event whose
  // `dataTransfer.files` is empty even though `text/uri-list` was received from the OS.
  // Suppress that empty native drop so Nimble's native file-drop bridge can deliver a
  // genuine `DragEvent('drop')` populated with real `File` objects.
  window.addEventListener("drop", function(ev) {
    if (!ev.isTrusted) return;
    var dt = ev.dataTransfer;
    if (dt && dt.files && dt.files.length > 0) {
      window.__nimbleNativeDropHadFilesAt = Date.now();
      return;
    }
    var types = dt && dt.types ? Array.from(dt.types) : [];
    if (types.indexOf("text/uri-list") !== -1 || types.indexOf("Files") !== -1) {
      ev.preventDefault();
      ev.stopImmediatePropagation();
    }
  }, true);

  window.__nimbleDeliverDroppedFiles = function(clientX, clientY, payload) {
    try {
      if (Date.now() - (window.__nimbleNativeDropHadFilesAt || 0) < 1500) {
        return "native-handled";
      }
      if (!Array.isArray(payload) || payload.length === 0) {
        return "empty";
      }
      var dt = new DataTransfer();
      for (var i = 0; i < payload.length; i++) {
        var item = payload[i];
        var bin = atob(item.b64 || "");
        var bytes = new Uint8Array(bin.length);
        for (var j = 0; j < bin.length; j++) {
          bytes[j] = bin.charCodeAt(j);
        }
        var file = new File([bytes], item.name || "file", {
          type: item.type || "application/octet-stream",
          lastModified: Number(item.lastModified) || Date.now()
        });
        dt.items.add(file);
      }
      var x = Number.isFinite(clientX) ? clientX : Math.round(window.innerWidth / 2);
      var y = Number.isFinite(clientY) ? clientY : Math.round(window.innerHeight / 2);
      var target = document.elementFromPoint(x, y) || document.body || document.documentElement;
      while (target && target.shadowRoot && typeof target.shadowRoot.elementFromPoint === "function") {
        var deep = target.shadowRoot.elementFromPoint(x, y);
        if (!deep || deep === target) break;
        target = deep;
      }
      if (target && target.tagName === "INPUT" && (target.type || "").toLowerCase() === "file") {
        target.files = dt.files;
        target.dispatchEvent(new Event("input", { bubbles: true, composed: true }));
        target.dispatchEvent(new Event("change", { bubbles: true, composed: true }));
        return "handled";
      }
      var dropEv = new DragEvent("drop", {
        bubbles: true,
        cancelable: true,
        composed: true,
        clientX: x,
        clientY: y,
        dataTransfer: dt
      });
      target.dispatchEvent(dropEv);
      return dropEv.defaultPrevented ? "handled" : "unhandled";
    } catch (_) {
      return "error";
    }
  };
})();"#,
        webkit2gtk::UserContentInjectedFrames::TopFrame,
        webkit2gtk::UserScriptInjectionTime::Start,
        &[],
        &[],
    )
}

#[cfg(target_os = "linux")]
fn create_tab_user_content_manager(
    app: &AppHandle,
    win: &str,
    id: u64,
    initial_url: &str,
) -> webkit2gtk::UserContentManager {
    use webkit2gtk::UserContentManagerExt;

    let manager = webkit2gtk::UserContentManager::new();
    let state = app.state::<ShellState>();
    let (store_dir, custom_rules, config) = shields_config_for_url(&state, initial_url);
    shields::linux::apply_site_config_to_manager(&store_dir, &custom_rules, &manager, &config);

    let (is_private_win, prefs) = {
        let browser = state.browser.lock().expect("shell state lock poisoned");
        (
            browser.profile_for(win).ok().flatten().is_some(),
            browser.preferences_for(win).clone(),
        )
    };

    attach_spellcheck_handler_to_manager(app, win, id, &manager, &prefs);
    attach_zoom_handler_to_manager(app, win, &manager);
    manager.add_script(&nimble_file_drop_bridge_user_script());
    manager.add_script(&nimble_webrtc_compat_user_script());

    if !is_private_win && manager.register_script_message_handler("nimbleAuth") {
        let auth_script = nimble_auth_user_script();
        manager.add_script(&auth_script);

        let app_auth = app.clone();
        let win_auth = win.to_string();
        manager.connect_script_message_received(Some("nimbleAuth"), move |_mgr, js_result| {
            let Some(val) = js_result.js_value() else {
                return;
            };
            let raw = val.to_string();
            #[derive(Deserialize)]
            #[serde(rename_all = "camelCase")]
            struct CapturedCred {
                #[serde(default)]
                username: String,
                #[serde(default)]
                email: String,
                password: String,
                #[serde(default)]
                url: String,
                #[serde(default)]
                site_name: String,
            }
            let Ok(cred) = serde_json::from_str::<CapturedCred>(&raw) else {
                return;
            };
            let state = app_auth.state::<ShellState>();
            let prompt_opt: Option<PendingSavePasswordPrompt> = {
                let browser = state.browser.lock().expect("shell state lock poisoned");
                if browser.profile_for(&win_auth).ok().flatten().is_some() {
                    None
                } else {
                    let page_url = if !cred.url.trim().is_empty() {
                        cred.url.clone()
                    } else {
                        browser
                            .windows
                            .get(&win_auth)
                            .filter(|inner| inner.snapshot.active_tab == id)
                            .map(|inner| inner.snapshot.navigation.url.clone())
                            .unwrap_or_default()
                    };
                    if let Some(origin) = site_origin(&page_url)
                        && !browser.passwords.is_never_save(&origin)
                        && !browser.passwords.has_exact_credential(
                            &origin,
                            &cred.username,
                            &cred.email,
                            &cred.password,
                        )
                    {
                        let is_update = browser.passwords.has_username_for_origin(
                            &origin,
                            &cred.username,
                            &cred.email,
                        );
                        let site_name = passwords::format_site_name(
                            &origin,
                            (!cred.site_name.trim().is_empty()).then_some(cred.site_name.as_str()),
                        );
                        Some(PendingSavePasswordPrompt {
                            tab_id: id,
                            site_name,
                            url: page_url,
                            origin,
                            username: cred.username,
                            email: cred.email,
                            password: cred.password,
                            is_update,
                        })
                    } else {
                        None
                    }
                }
            };
            if let Some(prompt) = prompt_opt {
                let _ = sync_shell_after_mutation(&app_auth, &state, &win_auth, |inner| {
                    inner.pending_save_password_prompt = Some(prompt);
                    inner.tools_requested = true;
                    inner.snapshot.active_overlay = None;
                });
            }
        });
    }

    if manager.register_script_message_handler("nimbleShields") {
        let app_h = app.clone();
        let win_label = win.to_string();
        manager.connect_script_message_received(Some("nimbleShields"), move |_mgr, js_result| {
            if let Some(val) = js_result.js_value() {
                let raw = val.to_string();
                let clean = raw.trim();
                if let Some(url) = clean.strip_prefix("url:") {
                    let state = app_h.state::<ShellState>();
                    let level = {
                        let browser = state.browser.lock().expect("shell state lock poisoned");
                        let top_url = browser
                            .windows
                            .get(&win_label)
                            .map(|inner| {
                                if inner.snapshot.active_tab == id {
                                    inner.snapshot.navigation.url.clone()
                                } else {
                                    inner
                                        .background_navigation
                                        .get(&id)
                                        .map(|n| n.url.clone())
                                        .unwrap_or_default()
                                }
                            })
                            .unwrap_or_default();
                        let host = host_from_url(&top_url);
                        let cfg = browser.shields.effective_for_host(host.as_deref());
                        if cfg.enabled {
                            cfg.level
                        } else {
                            shields::BlockingLevel::Off
                        }
                    };
                    if let Some(domain) = shields::linux::match_blocked_resource(url, level) {
                        record_tab_shields_block(&app_h, &win_label, id, &domain);
                    }
                } else if let Some(domain) = clean.strip_prefix("domain:") {
                    if !domain.is_empty() && domain.len() <= 128 {
                        record_tab_shields_block(&app_h, &win_label, id, domain);
                    }
                } else if !clean.is_empty() && clean.len() <= 128 {
                    record_tab_shields_block(&app_h, &win_label, id, clean);
                }
            }
        });
    }
    manager
}

#[cfg(target_os = "linux")]
fn sync_webview_shields_for_url(app: &AppHandle, view: &webkit2gtk::WebView, url: &str) {
    use webkit2gtk::{UserContentManagerExt, WebContextExt, WebViewExt};

    let Some(manager) = view.user_content_manager() else {
        return;
    };
    let state = app.state::<ShellState>();
    let (store_dir, custom_rules, config) = shields_config_for_url(&state, url);
    let changed =
        shields::linux::apply_site_config_to_manager(&store_dir, &custom_rules, &manager, &config);
    if changed {
        if !view.context().is_some_and(|c| c.is_ephemeral()) {
            manager.add_script(&nimble_auth_user_script());
        }
        let prefs = {
            let browser = state.browser.lock().expect("shell state lock poisoned");
            browser.preferences.clone()
        };
        manager.add_script(&nimble_spell_and_a11y_user_script(
            prefs.spellcheck_enabled,
            &prefs.default_font_family,
        ));
        manager.add_script(&nimble_zoom_user_script());
        manager.add_script(&wheel::script());
        manager.add_script(&nimble_file_drop_bridge_user_script());
        manager.add_script(&nimble_webrtc_compat_user_script());
    }
}

#[cfg(target_os = "linux")]
fn has_linux_content_tab(app: &AppHandle, win: &str, id: u64) -> bool {
    let win_label = win.to_string();
    run_on_gtk_main_sync(app, move || {
        let present = CONTENT_LAYERS.with(|cell| {
            cell.borrow()
                .get(&win_label)
                .is_some_and(|layer| layer.content_views.contains_key(&id))
        });
        Ok(present)
    })
    .unwrap_or(false)
}

#[cfg(target_os = "linux")]
fn record_active_tab_shields_block(app: &AppHandle, win: &str, domain: &str) {
    let active_tab = app
        .state::<ShellState>()
        .snapshot_for(win)
        .map(|s| s.active_tab);
    if let Some(tab_id) = active_tab {
        record_tab_shields_block(app, win, tab_id, domain);
    }
}

#[cfg(target_os = "linux")]
struct PendingPermissionHandle {
    win: String,
    tab_id: u64,
    request: webkit2gtk::PermissionRequest,
}

static NEXT_PERMISSION_PROMPT_ID: std::sync::atomic::AtomicU64 =
    std::sync::atomic::AtomicU64::new(1);

#[cfg(target_os = "linux")]
thread_local! {
    static PENDING_PERMISSION_REQUESTS: RefCell<HashMap<u64, PendingPermissionHandle>> =
        RefCell::new(HashMap::new());
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum SitePermissionOutcome {
    Allow,
    Deny,
    Prompt(PendingPermissionPrompt),
}

fn site_permissions_for_window_url(
    state: &ShellState,
    win: &str,
    raw_url: &str,
) -> (Option<String>, SitePermissions) {
    let host = host_from_url(raw_url);
    let browser = state.browser.lock().expect("shell state lock poisoned");
    let profile = browser.profile_for(win).ok().flatten();
    let perms = browser
        .site_permissions_for(profile)
        .map(|store| store.for_host(host.as_deref()))
        .unwrap_or_default();
    (host, perms)
}

fn record_requested_site_permissions(
    state: &ShellState,
    win: &str,
    host: &str,
    requested: &[SitePermissionKind],
) {
    let mut browser = state.browser.lock().expect("shell state lock poisoned");
    if let Some(inner) = browser.windows.get_mut(win) {
        let entry = inner
            .requested_site_permissions
            .entry(host.to_string())
            .or_default();
        for kind in requested {
            if !entry.contains(kind) {
                entry.push(*kind);
            }
        }
    }
}

/// Evaluates a website permission request against Nimble's `SitePermissionsStore` across
/// Linux, Windows, and macOS, recording the requested permission kinds for Site Info and
/// returning whether the native WebView should immediately allow, deny, or defer and prompt.
pub(crate) fn decide_site_permission_request(
    app: &AppHandle,
    win: &str,
    tab_id: u64,
    raw_url: &str,
    requested: Vec<SitePermissionKind>,
) -> SitePermissionOutcome {
    let state = app.state::<ShellState>();
    let (host_opt, perms) = site_permissions_for_window_url(&state, win, raw_url);
    let Some(host) = host_opt else {
        return SitePermissionOutcome::Deny;
    };
    record_requested_site_permissions(&state, win, &host, &requested);
    if requested
        .iter()
        .any(|kind| perms.get(*kind) == PermissionState::Block)
    {
        return SitePermissionOutcome::Deny;
    }
    if requested
        .iter()
        .all(|kind| perms.get(*kind) == PermissionState::Allow)
    {
        return SitePermissionOutcome::Allow;
    }
    let prompt_id = NEXT_PERMISSION_PROMPT_ID.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    SitePermissionOutcome::Prompt(PendingPermissionPrompt {
        id: prompt_id,
        tab_id,
        host,
        permissions: requested,
    })
}

#[cfg(not(target_os = "linux"))]
pub(crate) fn enqueue_pending_permission_prompt(
    app: &AppHandle,
    win: &str,
    prompt: PendingPermissionPrompt,
) {
    let state = app.state::<ShellState>();
    let tab_exists = {
        let browser = state.browser.lock().expect("shell state lock poisoned");
        browser
            .windows
            .get(win)
            .is_some_and(|inner| inner.snapshot.tabs.iter().any(|t| t.id == prompt.tab_id))
    };
    if !tab_exists {
        return;
    }
    let _ = sync_shell_after_mutation(app, &state, win, |inner| {
        if inner.snapshot.tabs.iter().any(|t| t.id == prompt.tab_id)
            && !inner
                .pending_permission_prompts
                .iter()
                .any(|p| p.id == prompt.id)
        {
            inner.pending_permission_prompts.push(prompt);
        }
    });
}

#[cfg(target_os = "windows")]
pub(crate) fn should_block_site_autoplay(app: &AppHandle, win: &str, raw_url: &str) -> bool {
    let state = app.state::<ShellState>();
    let (host_opt, perms) = site_permissions_for_window_url(&state, win, raw_url);
    if perms.autoplay == PermissionState::Block {
        if let Some(host) = host_opt {
            record_requested_site_permissions(&state, win, &host, &[SitePermissionKind::Autoplay]);
        }
        return true;
    }
    false
}

#[cfg(target_os = "windows")]
fn clear_windows_profile_permission_overrides(
    app: &AppHandle,
    win: &str,
    host: &str,
    kind: Option<SitePermissionKind>,
) {
    let tab_ids: Vec<u64> = {
        let state = app.state::<ShellState>();
        let browser = state.browser.lock().expect("shell state lock poisoned");
        browser
            .windows
            .get(win)
            .map(|inner| {
                let mut ids = vec![inner.snapshot.active_tab];
                for tab in &inner.snapshot.tabs {
                    if !ids.contains(&tab.id) {
                        ids.push(tab.id);
                    }
                }
                ids
            })
            .unwrap_or_default()
    };
    for tab_id in tab_ids {
        if let Some(view) = app.get_webview(&content_label(tab_id)) {
            platform::webview::windows::clear_profile_permission_overrides(&view, host, kind);
            break;
        }
    }
}

#[cfg(target_os = "linux")]
fn tab_id_for_webview(win: &str, target: &webkit2gtk::WebView) -> Option<u64> {
    CONTENT_LAYERS.with(|cell| {
        let layers = cell.borrow();
        let layer = layers.get(win)?;
        layer
            .content_views
            .iter()
            .find_map(|(&tab_id, view)| (view == target).then_some(tab_id))
    })
}

fn clear_pending_permission_prompts_for_tab(app: &AppHandle, win: &str, tab_id: u64) {
    #[cfg(target_os = "linux")]
    {
        let win_owned = win.to_string();
        let _ = run_on_gtk_main_sync(app, move || {
            use webkit2gtk::PermissionRequestExt;

            let removed_requests: Vec<webkit2gtk::PermissionRequest> = PENDING_PERMISSION_REQUESTS
                .with(|cell| {
                    let mut map = cell.borrow_mut();
                    let ids: Vec<u64> = map
                        .iter()
                        .filter_map(|(&id, entry)| {
                            (entry.win == win_owned && entry.tab_id == tab_id).then_some(id)
                        })
                        .collect();
                    ids.into_iter()
                        .filter_map(|id| map.remove(&id).map(|e| e.request))
                        .collect()
                });
            for req in removed_requests {
                req.deny();
            }
            Ok(())
        });
    }
    #[cfg(target_os = "windows")]
    platform::webview::windows::clear_pending_permissions_for_tab(app, tab_id);
    #[cfg(target_os = "macos")]
    platform::webview::macos::clear_pending_permissions_for_tab(app, tab_id);

    let state = app.state::<ShellState>();
    let had_any = {
        let browser = state.browser.lock().expect("shell state lock poisoned");
        browser.windows.get(win).is_some_and(|inner| {
            inner
                .pending_permission_prompts
                .iter()
                .any(|p| p.tab_id == tab_id)
        })
    };
    if had_any {
        let _ = sync_shell_after_mutation(app, &state, win, |inner| {
            inner
                .pending_permission_prompts
                .retain(|p| p.tab_id != tab_id);
        });
    }
}

#[cfg(target_os = "linux")]
fn user_media_request_is_for_display_device(req: &webkit2gtk::UserMediaPermissionRequest) -> bool {
    use glib::translate::ToGlibPtr;
    use std::ffi::{c_char, c_int, c_void};

    type IsForDisplayDeviceFn =
        unsafe extern "C" fn(*mut webkit2gtk::ffi::WebKitUserMediaPermissionRequest) -> c_int;

    unsafe extern "C" {
        fn dlsym(handle: *mut c_void, symbol: *const c_char) -> *mut c_void;
    }

    unsafe {
        let sym = dlsym(
            std::ptr::null_mut(),
            c"webkit_user_media_permission_is_for_display_device".as_ptr(),
        );
        if sym.is_null() {
            return false;
        }
        let f: IsForDisplayDeviceFn = std::mem::transmute(sym);
        let ptr: *mut webkit2gtk::ffi::WebKitUserMediaPermissionRequest = req.to_glib_none().0;
        f(ptr) != 0
    }
}

#[cfg(target_os = "linux")]
fn attach_webkit_policy_and_new_window(
    app: &AppHandle,
    win: &str,
    wv: &webkit2gtk::WebView,
    enforce_navigation_scheme: bool,
) {
    use glib::object::ObjectExt;
    use gtk::prelude::{Cast, WidgetExt};
    use std::cell::Cell;
    use webkit2gtk::{
        AutoplayPolicy, DeviceInfoPermissionRequest, GeolocationPermissionRequest,
        MediaKeySystemPermissionRequest, NavigationPolicyDecision, NavigationPolicyDecisionExt,
        NotificationPermissionRequest, PermissionRequestExt, PolicyDecisionExt, PolicyDecisionType,
        ResponsePolicyDecision, ResponsePolicyDecisionExt, URIRequestExt, URIResponseExt,
        UserMediaPermissionRequest, UserMediaPermissionRequestExt, WebViewExt,
        WebsiteDataAccessPermissionRequest, WebsitePolicies, WindowPropertiesExt,
    };

    // Enforce per-site permissions for camera, microphone, geolocation, and notifications,
    // while keeping background device-enumeration probes denied unless camera/mic is granted
    // (preventing PipeWire/xdg-desktop-portal camera hangs on ordinary page loads).
    {
        let app_for_perm = app.clone();
        let win_for_perm = win.to_string();
        wv.connect_permission_request(move |view, request| {
            let current_url = view.uri().map(|u| u.to_string()).unwrap_or_default();
            let state = app_for_perm.state::<ShellState>();
            let (_, perms) = site_permissions_for_window_url(&state, &win_for_perm, &current_url);

            if request.type_().name() == "WebKitClipboardPermissionRequest" {
                request.allow();
                return true;
            }

            // EME/DRM is explicitly enabled in WebKitSettings; allow key-system negotiation.
            if request.is::<MediaKeySystemPermissionRequest>() {
                request.allow();
                return true;
            }

            // Allow Storage Access API requests (used by Microsoft Teams, Google Workspace, and
            // embedded OAuth/meeting frames) since ITP is disabled for normal sessions.
            if request.is::<WebsiteDataAccessPermissionRequest>() {
                request.allow();
                return true;
            }

            if request.is::<DeviceInfoPermissionRequest>() {
                if perms.camera == PermissionState::Allow
                    || perms.microphone == PermissionState::Allow
                {
                    request.allow();
                } else {
                    request.deny();
                }
                return true;
            }

            let requested: Vec<SitePermissionKind> =
                if let Some(media_req) = request.dynamic_cast_ref::<UserMediaPermissionRequest>() {
                    let is_display = user_media_request_is_for_display_device(media_req);
                    let mut kinds = Vec::new();
                    if media_req.is_for_video_device() && !is_display {
                        kinds.push(SitePermissionKind::Camera);
                    }
                    if media_req.is_for_audio_device() {
                        kinds.push(SitePermissionKind::Microphone);
                    }
                    // Screen sharing (`getDisplayMedia`) delegates directly to the OS
                    // xdg-desktop-portal picker rather than reusing Camera permission.
                    if is_display && kinds.is_empty() {
                        request.allow();
                        return true;
                    }
                    if kinds.is_empty() {
                        kinds.push(SitePermissionKind::Camera);
                        kinds.push(SitePermissionKind::Microphone);
                    }
                    kinds
                } else if request.is::<GeolocationPermissionRequest>() {
                    vec![SitePermissionKind::Location]
                } else if request.is::<NotificationPermissionRequest>() {
                    vec![SitePermissionKind::Notifications]
                } else {
                    return false;
                };

            let tab_id = tab_id_for_webview(&win_for_perm, view)
                .or_else(|| state.snapshot_for(&win_for_perm).map(|s| s.active_tab))
                .unwrap_or(0);
            match decide_site_permission_request(
                &app_for_perm,
                &win_for_perm,
                tab_id,
                &current_url,
                requested,
            ) {
                SitePermissionOutcome::Allow => {
                    request.allow();
                }
                SitePermissionOutcome::Deny => {
                    request.deny();
                }
                SitePermissionOutcome::Prompt(prompt) => {
                    let prompt_id = prompt.id;
                    PENDING_PERMISSION_REQUESTS.with(|cell| {
                        cell.borrow_mut().insert(
                            prompt_id,
                            PendingPermissionHandle {
                                win: win_for_perm.clone(),
                                tab_id,
                                request: request.clone(),
                            },
                        );
                    });
                    let _ =
                        sync_shell_after_mutation(&app_for_perm, &state, &win_for_perm, |inner| {
                            inner.pending_permission_prompts.push(prompt);
                        });
                }
            }
            true
        });
    }

    // Keep WebKit's visual pinch zoom separate from Nimble's stepped page zoom, while
    // pre-warming WebKit's gesture geometry collector on BEGIN and coalescing high-frequency
    // touchpad updates onto display vsync so heavy sites (GitHub, Pinterest) zoom smoothly.
    {
        use gtk::prelude::WidgetExtManual;
        use std::rc::Rc;

        wv.add_events(gdk::EventMask::TOUCHPAD_GESTURE_MASK);
        wheel::attach(wv);
        attach_idle_trim(wv);

        #[derive(Default)]
        struct LinuxPinchState {
            filter: SmoothPinchFilter,
            last_template: Option<gdk::EventTouchpadPinch>,
            tick_id: Option<gtk::TickCallbackId>,
            prewarmed: bool,
        }

        let win_for_scroll = win.to_string();
        let win_for_mag = win.to_string();
        let pinch_state = Rc::new(RefCell::new(LinuxPinchState::default()));
        let dispatching_synth = Rc::new(Cell::new(false));

        if wv.find_property("magnification").is_some() {
            wv.connect_notify_local(Some("magnification"), move |_, _| {
                backdrop::defer_during_gesture(&win_for_mag);
            });
        }

        let pinch_for_event = Rc::clone(&pinch_state);
        let synth_for_event = Rc::clone(&dispatching_synth);
        wv.connect_event(move |widget, ev| {
            if synth_for_event.get() {
                return glib::Propagation::Proceed;
            }
            if ev.event_type() == gdk::EventType::TouchpadPinch {
                let Some(pinch) = ev.downcast_ref::<gdk::EventTouchpadPinch>() else {
                    return glib::Propagation::Proceed;
                };
                // Ignore 3+ finger pinch gestures (e.g. Hyprland/GNOME overview gestures).
                if pinch.n_fingers() > 2 {
                    return glib::Propagation::Stop;
                }
                backdrop::defer_during_gesture(&win_for_scroll);

                let phase_raw = pinch.as_ref().phase as gdk::ffi::GdkTouchpadGesturePhase;
                match phase_raw {
                    gdk::ffi::GDK_TOUCHPAD_GESTURE_PHASE_BEGIN => {
                        {
                            let mut st = pinch_for_event.borrow_mut();
                            if let Some(prev_tick) = st.tick_id.take() {
                                prev_tick.remove();
                            }
                            st.filter.begin();
                            st.last_template = Some(pinch.clone());
                            st.prewarmed = false;

                            let st_tick = Rc::clone(&pinch_for_event);
                            let synth_tick = Rc::clone(&synth_for_event);
                            let win_tick = win_for_scroll.clone();
                            let tick_id = widget.add_tick_callback(move |_, _| {
                                let next_event = {
                                    let mut inner = st_tick.borrow_mut();
                                    if !inner.filter.active {
                                        inner.tick_id = None;
                                        return glib::ControlFlow::Break;
                                    }
                                    inner.filter.tick().and_then(|sc| {
                                        inner.last_template.clone().map(|tpl| (tpl, sc))
                                    })
                                };
                                if let Some((tpl, sc)) = next_event {
                                    backdrop::defer_during_gesture(&win_tick);
                                    dispatch_synthetic_pinch(
                                        &tpl,
                                        gdk::ffi::GDK_TOUCHPAD_GESTURE_PHASE_UPDATE,
                                        sc,
                                        &synth_tick,
                                    );
                                }
                                glib::ControlFlow::Continue
                            });
                            st.tick_id = Some(tick_id);
                        }

                        // Pre-warm WebKitGTK's ViewGestureController immediately after BEGIN so
                        // CollectGeometryForMagnificationGesture starts before fingers move far.
                        let st_warm = Rc::clone(&pinch_for_event);
                        let synth_warm = Rc::clone(&synth_for_event);
                        glib::idle_add_local_once(move || {
                            let tpl = {
                                let mut st = st_warm.borrow_mut();
                                if !st.filter.active || st.prewarmed {
                                    return;
                                }
                                st.prewarmed = true;
                                st.last_template.clone()
                            };
                            if let Some(tpl) = tpl {
                                dispatch_synthetic_pinch(
                                    &tpl,
                                    gdk::ffi::GDK_TOUCHPAD_GESTURE_PHASE_UPDATE,
                                    PINCH_PREWARM_SCALE,
                                    &synth_warm,
                                );
                            }
                        });
                        return glib::Propagation::Proceed;
                    }
                    gdk::ffi::GDK_TOUCHPAD_GESTURE_PHASE_UPDATE => {
                        let mut st = pinch_for_event.borrow_mut();
                        if !st.filter.active {
                            return glib::Propagation::Proceed;
                        }
                        st.last_template = Some(pinch.clone());
                        st.filter.feed_update(pinch.scale());
                        return glib::Propagation::Stop;
                    }
                    gdk::ffi::GDK_TOUCHPAD_GESTURE_PHASE_END
                    | gdk::ffi::GDK_TOUCHPAD_GESTURE_PHASE_CANCEL => {
                        let cancelled = phase_raw == gdk::ffi::GDK_TOUCHPAD_GESTURE_PHASE_CANCEL;
                        let (flush_scale, final_scale, tpl) = {
                            let mut st = pinch_for_event.borrow_mut();
                            if let Some(tick_id) = st.tick_id.take() {
                                tick_id.remove();
                            }
                            if !st.filter.active {
                                return glib::Propagation::Proceed;
                            }
                            let flush = st.filter.finish(cancelled);
                            let settled = st.filter.current_scale();
                            let tpl = st.last_template.take().unwrap_or_else(|| pinch.clone());
                            (flush, settled, tpl)
                        };
                        if let Some(sc) = flush_scale {
                            dispatch_synthetic_pinch(
                                &tpl,
                                gdk::ffi::GDK_TOUCHPAD_GESTURE_PHASE_UPDATE,
                                sc,
                                &synth_for_event,
                            );
                        }
                        // Dispatch END/CANCEL with the settled scale instead of Wayland's 1.0.
                        dispatch_synthetic_pinch(&tpl, phase_raw, final_scale, &synth_for_event);
                        return glib::Propagation::Stop;
                    }
                    _ => return glib::Propagation::Proceed,
                }
            }
            if ev.event_type() == gdk::EventType::Scroll {
                // Defer expensive glass readback for wheel and touchpad scrolls too.
                backdrop::defer_during_gesture(&win_for_scroll);
            }
            glib::Propagation::Proceed
        });
    }

    let app_for_policy = app.clone();
    let win_for_policy = win.to_string();
    wv.connect_decide_policy(move |view, decision, decision_type| {
        if decision_type == PolicyDecisionType::NavigationAction
            && let Some(nav_decision) = decision.dynamic_cast_ref::<NavigationPolicyDecision>()
            && let Some(mut action) = nav_decision.navigation_action()
            && let Some(uri) = action.request().and_then(|r| r.uri())
        {
            // Hand off external desktop/app protocol URIs (`codex://`, `antigravity://`,
            // `cursor://`, `vscode://`, `claude-cli://`, `figma://`, `notion://`, `mailto:`,
            // `tel:`, etc.) to the OS handler on clicks, form submits, or OAuth redirects.
            if matches!(
                action.navigation_type(),
                webkit2gtk::NavigationType::LinkClicked
                    | webkit2gtk::NavigationType::FormSubmitted
                    | webkit2gtk::NavigationType::Other
            ) && let Ok(parsed) = Url::parse(uri.as_str())
                && is_allowed_external_app_uri(&parsed)
            {
                let _ = handoff_external_app_uri(parsed.as_str());
                decision.ignore();
                return true;
            }

            if let Ok(parsed) = Url::parse(uri.as_str())
                && parsed.scheme() == "file"
            {
                use glib::object::ObjectType;
                let view_ptr = view.as_ptr() as usize;
                if let Some(dropped_paths) = take_pending_local_file_drop(view_ptr, &parsed) {
                    let app_drop = app_for_policy.clone();
                    let win_drop = win_for_policy.clone();
                    glib::idle_add_local_once(move || {
                        let _ = open_dropped_local_files(&app_drop, &win_drop, dropped_paths);
                    });
                    decision.ignore();
                    return true;
                }
            }

            let allowed_nav = if let Ok(parsed) = Url::parse(uri.as_str())
                && is_allowed_local_file_url(&parsed)
            {
                use glib::object::ObjectType;
                let view_ptr = view.as_ptr() as usize;
                let was_user_initiated = PENDING_USER_LOCAL_HTML_LOAD.with(|map| {
                    let mut map = map.borrow_mut();
                    if map
                        .get(&view_ptr)
                        .is_some_and(|pending| pending == uri.as_str())
                    {
                        map.remove(&view_ptr);
                        true
                    } else {
                        false
                    }
                });
                let cur = view.uri().map(|u| u.to_string()).unwrap_or_default();
                let permitted = was_user_initiated
                    || action.navigation_type() == webkit2gtk::NavigationType::BackForward
                    || cur.is_empty()
                    || cur == "about:blank"
                    || cur.starts_with("file://");
                if permitted
                    && let Ok(local_path) = parsed.to_file_path()
                    && is_pdf_path(&local_path)
                {
                    let app_pdf = app_for_policy.clone();
                    let win_pdf = win_for_policy.clone();
                    glib::idle_add_local_once(move || {
                        let state = app_pdf.state::<ShellState>();
                        let _ = open_pdf_in_tab(&app_pdf, &state, &win_pdf, &local_path);
                    });
                    decision.ignore();
                    return true;
                }
                permitted
            } else {
                is_allowed_content_subresource_url(uri.as_str())
            };
            if enforce_navigation_scheme && !allowed_nav {
                decision.ignore();
                return true;
            }
            let current_url = view.uri().map(|u| u.to_string());
            if !uri.starts_with("file://")
                && let Some(ref cur) = current_url
                && !cur.is_empty()
                && cur != "about:blank"
            {
                let state = app_for_policy.state::<ShellState>();
                let (_, _, cur_cfg) = shields_config_for_url(&state, cur);
                if cur_cfg.enabled && cur_cfg.level != shields::BlockingLevel::Off {
                    if let Some(domain) =
                        shields::linux::match_blocked_resource(uri.as_str(), cur_cfg.level)
                    {
                        decision.ignore();
                        record_active_tab_shields_block(&app_for_policy, &win_for_policy, &domain);
                        return true;
                    }
                    if shields::is_ad_redirect_url(uri.as_str(), Some(cur.as_str())) {
                        let domain =
                            host_from_url(uri.as_str()).unwrap_or_else(|| "redirect".into());
                        decision.ignore();
                        record_active_tab_shields_block(&app_for_policy, &win_for_policy, &domain);
                        return true;
                    }
                }
            }
            // Keep per-site Shields filters and User-Agent synchronized before top-level documents
            // load, without letting background/helper iframes clobber a meeting tab's Safari UA.
            let is_embedded_iframe = is_embedded_helper_iframe_url(uri.as_str())
                || (action.navigation_type() == webkit2gtk::NavigationType::Other
                    && !action.is_user_gesture()
                    && !action.is_redirect()
                    && !view.is_loading()
                    && current_url
                        .as_deref()
                        .and_then(host_from_url)
                        .is_some_and(|cur_h| {
                            is_meeting_platform_host(&cur_h)
                                && host_from_url(uri.as_str()).is_some_and(|next_h| {
                                    next_h != cur_h
                                        && !shields::is_oauth_or_identity_url(uri.as_str())
                                })
                        }));
            if !is_embedded_iframe {
                sync_webview_shields_for_url(&app_for_policy, view, uri.as_str());
                sync_webview_user_agent_for_url(view, uri.as_str());
            }

            // Apply per-site Autoplay policy natively via WebKitWebsitePolicies.
            // Allow audio playback on meeting platforms and sites with granted camera/mic so
            // remote participant audio tracks are never muted or rejected by autoplay gating.
            if uri.starts_with("http://") || uri.starts_with("https://") {
                let state = app_for_policy.state::<ShellState>();
                let (host_opt, perms) =
                    site_permissions_for_window_url(&state, &win_for_policy, uri.as_str());
                let is_conferencing = host_opt.as_deref().is_some_and(is_meeting_platform_host)
                    || perms.camera == PermissionState::Allow
                    || perms.microphone == PermissionState::Allow;
                let autoplay = match perms.autoplay {
                    PermissionState::Allow => AutoplayPolicy::Allow,
                    PermissionState::Block => AutoplayPolicy::Deny,
                    PermissionState::Ask if is_conferencing => AutoplayPolicy::Allow,
                    PermissionState::Ask => AutoplayPolicy::AllowWithoutSound,
                };
                let policies = WebsitePolicies::builder().autoplay(autoplay).build();
                decision.use_with_policies(&policies);
                return true;
            }
        }

        if decision_type == PolicyDecisionType::Response
            && let Some(resp_decision) = decision.dynamic_cast_ref::<ResponsePolicyDecision>()
        {
            let response = resp_decision.response();
            let resp_uri = response
                .as_ref()
                .and_then(|r| r.uri())
                .map(|u| u.to_string())
                .unwrap_or_default();
            let mime = response
                .as_ref()
                .and_then(|r| r.mime_type())
                .map(|m| m.to_ascii_lowercase());
            let is_pdf = mime.as_deref() == Some("application/pdf");
            // Inspect actual Content-Disposition header rather than `suggested_filename()`,
            // because WebKitGTK populates `suggested_filename()` for `inline; filename="..."` too.
            let is_attachment = response
                .as_ref()
                .and_then(|r| r.http_headers())
                .and_then(|headers| headers.content_disposition())
                .is_some_and(|(disp, _)| disp.eq_ignore_ascii_case("attachment"));
            let is_file_uri = resp_uri.starts_with("file://");

            if is_file_uri {
                if let Ok(parsed) = Url::parse(&resp_uri)
                    && let Ok(local_path) = parsed.to_file_path()
                {
                    if is_pdf || is_pdf_path(&local_path) {
                        let app_pdf = app_for_policy.clone();
                        let win_pdf = win_for_policy.clone();
                        glib::idle_add_local_once(move || {
                            let state = app_pdf.state::<ShellState>();
                            let _ = open_pdf_in_tab(&app_pdf, &state, &win_pdf, &local_path);
                        });
                        decision.ignore();
                        return true;
                    }
                    if !resp_decision.is_mime_type_supported()
                        && is_local_plain_text_or_code_path(&local_path)
                        && let Ok(bytes) = fs::read(&local_path)
                    {
                        const MAX_INLINE_TEXT_BYTES: usize = 2 * 1024 * 1024;
                        let truncated = bytes.len() > MAX_INLINE_TEXT_BYTES;
                        let slice = if truncated {
                            &bytes[..MAX_INLINE_TEXT_BYTES]
                        } else {
                            &bytes
                        };
                        let text = String::from_utf8_lossy(slice);
                        let filename = local_path
                            .file_name()
                            .and_then(|n| n.to_str())
                            .unwrap_or("file");
                        let html = render_local_text_file_html(filename, &text, truncated);
                        decision.ignore();
                        view.load_html(&html, Some(&resp_uri));
                        return true;
                    }
                }
                return false;
            }

            if is_attachment {
                decision.download();
                return true;
            }

            // Inline web PDFs open directly in Nimble's built-in PDF viewer (like Chrome/Firefox).
            if is_pdf {
                use glib::object::ObjectType;
                let view_ptr = view.as_ptr() as usize;
                let tab_id_opt = CONTENT_LAYERS.with(|cell| {
                    cell.borrow().get(&win_for_policy).and_then(|layer| {
                        layer.content_views.iter().find_map(|(&tid, candidate)| {
                            (candidate.as_ptr() as usize == view_ptr).then_some(tid)
                        })
                    })
                });
                if let Some(tab_id) = tab_id_opt {
                    PENDING_INLINE_PDF_PREVIEWS.with(|map| {
                        map.borrow_mut()
                            .insert(view_ptr, (win_for_policy.clone(), tab_id, resp_uri.clone()));
                    });
                }
                decision.download();
                return true;
            }

            if !resp_decision.is_mime_type_supported() {
                decision.download();
                return true;
            }
        }
        false
    });

    let app_for_create = app.clone();
    let win_for_create = win.to_string();
    wv.connect_create(move |opener_wv, action| {
        let initial_url = action
            .request()
            .and_then(|req| req.uri())
            .map(|u| u.to_string())
            .unwrap_or_default();
        let opener_url = opener_wv.uri().map(|u| u.to_string());
        let is_link_click = action.navigation_type() == webkit2gtk::NavigationType::LinkClicked;
        let is_user_gesture = action.is_user_gesture();

        if let Ok(parsed) = Url::parse(&initial_url)
            && is_allowed_external_app_uri(&parsed)
        {
            let _ = handoff_external_app_uri(parsed.as_str());
            return None;
        }

        let allowed_popup = if let Ok(parsed) = Url::parse(&initial_url)
            && is_allowed_local_file_url(&parsed)
        {
            opener_url
                .as_deref()
                .is_some_and(|u| u.starts_with("file://"))
        } else {
            is_allowed_content_subresource_url(&initial_url)
        };
        if !allowed_popup {
            return None;
        }

        let (opener_config, popups_perm) = {
            let state = app_for_create.state::<ShellState>();
            let opener_str = opener_url.as_deref().unwrap_or("");
            let (_, _, cfg) = shields_config_for_url(&state, opener_str);
            let (_, perms) = site_permissions_for_window_url(&state, &win_for_create, opener_str);
            (cfg, perms.popups)
        };
        if popups_perm == PermissionState::Block && !is_link_click {
            return None;
        }
        if popups_perm != PermissionState::Allow
            && let Some(blocked_domain) = shields::linux::evaluate_popup_request(
                &initial_url,
                opener_url.as_deref(),
                is_link_click,
                is_user_gesture,
                &opener_config,
            )
        {
            record_active_tab_shields_block(&app_for_create, &win_for_create, &blocked_domain);
            return None;
        }

        let child_ucm = webkit2gtk::UserContentManager::new();
        {
            let state = app_for_create.state::<ShellState>();
            let (store_dir, custom_rules, config) = shields_config_for_url(&state, &initial_url);
            shields::linux::apply_site_config_to_manager(
                &store_dir,
                &custom_rules,
                &child_ucm,
                &config,
            );
        }
        attach_zoom_handler_to_manager(&app_for_create, &win_for_create, &child_ucm);
        {
            use webkit2gtk::UserContentManagerExt;
            child_ucm.add_script(&nimble_file_drop_bridge_user_script());
            child_ucm.add_script(&nimble_webrtc_compat_user_script());
        }
        let child_wv = webkit2gtk::WebView::builder()
            .related_view(opener_wv)
            .user_content_manager(&child_ucm)
            .build();
        register_related_child_view(opener_wv, &child_wv);
        configure_content_webview_settings(&child_wv);
        sync_webview_user_agent_for_url(&child_wv, &initial_url);

        // Guard redirect chains inside newly spawned popups (e.g. `window.open("about:blank")`
        // followed by a JS redirect into an ad/affiliate popunder such as Shopee) before showing.
        let blocked_child = Rc::new(Cell::new(false));
        if popups_perm != PermissionState::Allow {
            let blocked_flag = Rc::clone(&blocked_child);
            let app_for_child_nav = app_for_create.clone();
            let win_for_child_nav = win_for_create.clone();
            let opener_url_for_nav = opener_url.clone();
            let opener_cfg_for_nav = opener_config.clone();
            child_wv.connect_decide_policy(move |view, decision, decision_type| {
                if decision_type == PolicyDecisionType::NavigationAction
                    && let Some(nav_decision) =
                        decision.dynamic_cast_ref::<NavigationPolicyDecision>()
                    && let Some(nav_action) = nav_decision.navigation_action()
                    && let Some(uri) = nav_action.request().and_then(|r| r.uri())
                    && let Some(blocked_domain) = shields::linux::evaluate_child_popup_navigation(
                        uri.as_str(),
                        opener_url_for_nav.as_deref(),
                        is_link_click,
                        &opener_cfg_for_nav,
                    )
                {
                    blocked_flag.set(true);
                    decision.ignore();
                    view.stop_loading();
                    record_active_tab_shields_block(
                        &app_for_child_nav,
                        &win_for_child_nav,
                        &blocked_domain,
                    );
                    return true;
                }
                false
            });
        }

        attach_webkit_policy_and_new_window(&app_for_create, &win_for_create, &child_wv, true);

        let app_for_show = app_for_create.clone();
        let win_for_show = win_for_create.clone();
        let shown = Rc::new(RefCell::new(false));
        let url_hint = initial_url.clone();
        let blocked_for_show = Rc::clone(&blocked_child);
        let opener_url_for_show = opener_url;
        let opener_cfg_for_show = opener_config;
        child_wv.connect_ready_to_show(move |view| {
            if *shown.borrow() || blocked_for_show.get() {
                return;
            }
            let live_url = view
                .uri()
                .map(|u| u.to_string())
                .filter(|u| !u.is_empty())
                .unwrap_or_else(|| url_hint.clone());
            if popups_perm != PermissionState::Allow
                && let Some(blocked_domain) = shields::linux::evaluate_child_popup_navigation(
                    &live_url,
                    opener_url_for_show.as_deref(),
                    is_link_click,
                    &opener_cfg_for_show,
                )
            {
                blocked_for_show.set(true);
                view.stop_loading();
                record_active_tab_shields_block(&app_for_show, &win_for_show, &blocked_domain);
                return;
            }
            *shown.borrow_mut() = true;
            let props = view.window_properties();
            let geom = props.as_ref().map(|p| p.geometry());
            let Some(snapshot) = app_for_show
                .state::<ShellState>()
                .snapshot_for(&win_for_show)
            else {
                return;
            };
            let viewport = snapshot.viewport;
            let hints = PopupWindowHints {
                width: geom.as_ref().map_or(0, |g| g.width()),
                height: geom.as_ref().map_or(0, |g| g.height()),
                parent_width: viewport.width.round() as i32,
                parent_height: viewport.height.round() as i32,
                toolbar_visible: props.as_ref().is_none_or(|p| p.is_toolbar_visible()),
                menubar_visible: props.as_ref().is_none_or(|p| p.is_menubar_visible()),
                locationbar_visible: props.as_ref().is_none_or(|p| p.is_locationbar_visible()),
                is_link_click,
            };

            if should_open_as_popup_window(&live_url, hints) {
                let (w, h) = match geom {
                    Some(g) if g.width() > 100 && g.height() > 100 && g.width() <= 920 => {
                        (g.width().clamp(420, 920), g.height().clamp(520, 820))
                    }
                    _ => (560, 700),
                };
                open_related_popup_window(&app_for_show, &win_for_show, view, &live_url, w, h);
            } else {
                open_related_tab(&app_for_show, &win_for_show, view, &live_url);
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
    win: &str,
    popup_wv: &webkit2gtk::WebView,
    initial_url: &str,
    width: i32,
    height: i32,
) {
    use glib::object::ObjectExt;
    use gtk::prelude::{
        BoxExt, ContainerExt, CssProviderExt, GtkWindowExt, LabelExt, StyleContextExt, WidgetExt,
    };
    use webkit2gtk::WebViewExt;

    let private = app
        .state::<ShellState>()
        .profile_for(win)
        .ok()
        .flatten()
        .is_some();
    let popup_win = gtk::Window::new(gtk::WindowType::Toplevel);
    popup_win.set_title(&private_window_title(
        "Sign in — Nimble".to_string(),
        private,
    ));
    popup_win.set_default_size(width, height);
    popup_win.set_position(gtk::WindowPosition::CenterOnParent);
    popup_win.set_type_hint(gdk::WindowTypeHint::Dialog);

    if let Some(parent_win) = app.get_window(win).and_then(|w| w.gtk_window().ok()) {
        popup_win.set_transient_for(Some(&parent_win));
        if private {
            popup_win.set_destroy_with_parent(true);
        }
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
        let win_ref = popup_win.downgrade();
        popup_wv.connect_uri_notify(move |view| {
            if let Some(uri) = view.uri() {
                let text = format_popup_origin(uri.as_str());
                label_ref.set_text(&text);
                if view.title().is_none_or(|t| t.is_empty())
                    && let Some(window) = win_ref.upgrade()
                {
                    window.set_title(&private_window_title(format!("{text} — Nimble"), private));
                }
            }
        });
    }

    {
        let win_ref = popup_win.downgrade();
        popup_wv.connect_title_notify(move |view| {
            if let Some(title) = view.title()
                && !title.trim().is_empty()
                && let Some(window) = win_ref.upgrade()
            {
                window.set_title(&private_window_title(
                    format!("{} — Nimble", title.trim()),
                    private,
                ));
            }
        });
    }

    {
        let win_ref = popup_win.downgrade();
        popup_wv.connect_close(move |_| {
            if let Some(window) = win_ref.upgrade() {
                window.close();
            }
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
fn place_native_content_view(
    win: &str,
    id: u64,
    view: &webkit2gtk::WebView,
    bounds: LogicalRect,
) -> Result<(), String> {
    use gtk::prelude::{FixedExt, WidgetExt};

    let x = bounds.x.round() as i32;
    let y = bounds.y.round() as i32;
    let w = bounds.width.round().max(1.0) as i32;
    let h = bounds.height.round().max(1.0) as i32;

    let handles = CONTENT_LAYERS.with(|cell| {
        let mut borrow = cell.borrow_mut();
        let layer = borrow.get_mut(win)?;
        layer.content_views.insert(id, view.clone());
        layer.content_bounds.insert(id, bounds);
        Some(layer.content_fixed.clone())
    });
    let content_fixed = handles.ok_or("native content layer is unavailable")?;
    {
        view.set_no_show_all(true);
        view.hide();
        view.set_size_request(w, h);
        content_fixed.put(view, x, y);
        let wl = win.to_string();
        view.connect_map(move |_| enforce_chrome_z_order(&wl));
    }

    Ok(())
}

#[cfg(target_os = "linux")]
fn open_related_tab(app: &AppHandle, win: &str, child_wv: &webkit2gtk::WebView, initial_url: &str) {
    use webkit2gtk::WebViewExt;

    let state = app.state::<ShellState>();
    let Some((tab_id, bounds)) = ({
        let mut browser = state.browser.lock().expect("shell state lock poisoned");
        let id = browser.next_tab_id;
        browser.next_tab_id += 1;
        browser.windows.get_mut(win).map(|inner| {
            let mut nav = new_tab_navigation();
            nav.url = initial_url.to_string();
            nav.title = initial_url.to_string();
            nav.is_loading = true;
            nav.load_progress = 0.1;
            nav.security = classify_url_security(initial_url);
            inner.background_navigation.insert(id, nav);
            inner.navigated_tabs.insert(id);
            inner.tab_pages.insert(id, ShellPage::Web);
            inner.tab_last_active.insert(id, Instant::now());
            let insert_idx =
                next_tab_insert_index_after_active(&inner.snapshot.tabs, inner.snapshot.active_tab);
            inner.snapshot.tabs.insert(
                insert_idx,
                TabSummary {
                    pinned: false,
                    muted: false,
                    site_muted: false,
                    committed_url: None,
                    id,
                    title: if initial_url.is_empty() {
                        "New tab".to_string()
                    } else {
                        initial_url.to_string()
                    },
                    url: initial_url.to_string(),
                    page_kind: "web".to_string(),
                    favicon_data_url: None,
                    is_loading: true,
                    is_unloaded: false,
                },
            );
            (id, inner.snapshot.content_rect)
        })
    }) else {
        return;
    };

    if place_native_content_view(win, tab_id, child_wv, bounds).is_err() {
        return;
    }

    let prefs = {
        let browser = state.browser.lock().expect("shell state lock poisoned");
        browser.preferences_for(win).clone()
    };
    if let Some(child_ucm) = child_wv.user_content_manager() {
        attach_spellcheck_handler_to_manager(app, win, tab_id, &child_ucm, &prefs);
    }
    apply_preferences_to_webview(child_wv, &prefs);

    attach_webkit_content_signals_on_view(app, win, child_wv, tab_id, false);
    backdrop::attach_webkit(app, win, child_wv, tab_id);

    {
        let app_for_close = app.clone();
        let win_for_close = win.to_string();
        child_wv.connect_close(move |_| {
            let _ = change_tab(
                &app_for_close,
                &win_for_close,
                TabAction::Close { id: tab_id },
            );
        });
    }

    let _ = activate_tab(app, &state, win, tab_id);
}

#[cfg(target_os = "linux")]
pub const LINK_CONTEXT_MENU_LABELS: [&str; 6] = [
    "Open link in new tab",
    "Open link in new window",
    "Open in private window",
    "Copy link address",
    "Create QR for this link",
    "Copy link as QR image",
];

#[cfg(target_os = "linux")]
pub struct LinkMenuCallbacks {
    pub open_in_new_tab: Box<dyn Fn() + 'static>,
    pub open_in_new_window: Box<dyn Fn() + 'static>,
    pub open_in_private_window: Box<dyn Fn() + 'static>,
    pub copy_link_address: Box<dyn Fn() + 'static>,
    pub create_qr: Box<dyn Fn() + 'static>,
    pub copy_link_qr: Box<dyn Fn() + 'static>,
}

#[cfg(target_os = "linux")]
pub struct PageMenuCallbacks {
    pub save_page_as: Box<dyn Fn() + 'static>,
    pub create_page_qr: Box<dyn Fn() + 'static>,
    pub copy_page_qr: Box<dyn Fn() + 'static>,
    pub translate_selection: Option<(String, Box<dyn Fn() + 'static>)>,
}

#[cfg(target_os = "linux")]
fn normalize_context_menu_separators(menu: &webkit2gtk::ContextMenu) {
    use webkit2gtk::{ContextMenuExt, ContextMenuItemExt};

    let items = menu.items();
    let mut prev_was_sep = true;
    for item in &items {
        if item.is_separator() {
            if prev_was_sep {
                menu.remove(item);
            } else {
                prev_was_sep = true;
            }
        } else {
            prev_was_sep = false;
        }
    }
    while let Some(last) = menu.items().last() {
        if last.is_separator() {
            menu.remove(last);
        } else {
            break;
        }
    }
}

#[cfg(target_os = "linux")]
pub fn populate_webkit_context_menu(
    menu: &webkit2gtk::ContextMenu,
    is_link: bool,
    link_url: Option<&Url>,
    callbacks: Option<LinkMenuCallbacks>,
) {
    populate_webkit_context_menu_with_page(menu, is_link, link_url, callbacks, None);
}

#[cfg(target_os = "linux")]
fn prepend_link_context_menu_items(menu: &webkit2gtk::ContextMenu, cbs: LinkMenuCallbacks) {
    use webkit2gtk::{ContextMenuExt, ContextMenuItem};

    let LinkMenuCallbacks {
        open_in_new_tab,
        open_in_new_window,
        open_in_private_window,
        copy_link_address,
        create_qr,
        copy_link_qr,
    } = cbs;

    let open_tab_action = gio::SimpleAction::new("nimble-open-link-new-tab", None);
    open_tab_action.connect_activate(move |_, _| {
        open_in_new_tab();
    });
    let open_tab_item =
        ContextMenuItem::from_gaction(&open_tab_action, LINK_CONTEXT_MENU_LABELS[0], None);

    let open_win_action = gio::SimpleAction::new("nimble-open-link-new-window", None);
    open_win_action.connect_activate(move |_, _| {
        open_in_new_window();
    });
    let open_win_item =
        ContextMenuItem::from_gaction(&open_win_action, LINK_CONTEXT_MENU_LABELS[1], None);

    let open_private_action = gio::SimpleAction::new("nimble-open-link-private-window", None);
    open_private_action.connect_activate(move |_, _| open_in_private_window());
    let open_private_item =
        ContextMenuItem::from_gaction(&open_private_action, LINK_CONTEXT_MENU_LABELS[2], None);

    let copy_link_action = gio::SimpleAction::new("nimble-copy-link-address", None);
    copy_link_action.connect_activate(move |_, _| {
        copy_link_address();
    });
    let copy_link_item =
        ContextMenuItem::from_gaction(&copy_link_action, LINK_CONTEXT_MENU_LABELS[3], None);

    let create_qr_action = gio::SimpleAction::new("nimble-create-link-qr", None);
    create_qr_action.connect_activate(move |_, _| {
        create_qr();
    });
    let create_qr_item =
        ContextMenuItem::from_gaction(&create_qr_action, LINK_CONTEXT_MENU_LABELS[4], None);

    let copy_qr_action = gio::SimpleAction::new("nimble-copy-link-qr", None);
    copy_qr_action.connect_activate(move |_, _| {
        copy_link_qr();
    });
    let copy_qr_item =
        ContextMenuItem::from_gaction(&copy_qr_action, LINK_CONTEXT_MENU_LABELS[5], None);

    menu.prepend(&copy_qr_item);
    menu.prepend(&create_qr_item);
    menu.prepend(&copy_link_item);
    menu.prepend(&open_private_item);
    menu.prepend(&open_win_item);
    menu.prepend(&open_tab_item);
}

#[cfg(target_os = "linux")]
pub fn populate_webkit_context_menu_with_page(
    menu: &webkit2gtk::ContextMenu,
    is_link: bool,
    link_url: Option<&Url>,
    callbacks: Option<LinkMenuCallbacks>,
    page_callbacks: Option<PageMenuCallbacks>,
) {
    use webkit2gtk::{ContextMenuAction, ContextMenuExt, ContextMenuItem, ContextMenuItemExt};

    let existing_items = menu.items();
    let has_inspect = existing_items
        .iter()
        .any(|item| item.stock_action() == ContextMenuAction::InspectElement);

    if is_link
        && let Some(parsed_url) = link_url
        && is_allowed_content_navigation(parsed_url)
        && let Some(cbs) = callbacks
    {
        for item in &existing_items {
            if matches!(
                item.stock_action(),
                ContextMenuAction::OpenLink
                    | ContextMenuAction::OpenLinkInNewWindow
                    | ContextMenuAction::CopyLinkToClipboard
            ) {
                menu.remove(item);
            }
        }

        // Remove any leading separators before inserting our link group at the top.
        while let Some(first) = menu.items().first() {
            if first.is_separator() {
                menu.remove(first);
            } else {
                break;
            }
        }

        if menu.n_items() > 0 {
            menu.prepend(&ContextMenuItem::new_separator());
        }

        prepend_link_context_menu_items(menu, cbs);
    } else if !is_link && let Some(page_cbs) = page_callbacks {
        let PageMenuCallbacks {
            save_page_as,
            create_page_qr,
            copy_page_qr,
            translate_selection,
        } = page_cbs;

        if let Some((translate_label, translate_cb)) = translate_selection {
            let translate_action = gio::SimpleAction::new("nimble-translate-selection", None);
            translate_action.connect_activate(move |_, _| {
                translate_cb();
            });
            let translate_item =
                ContextMenuItem::from_gaction(&translate_action, &translate_label, None);
            // Insert right after the Copy / Copy Link with Highlight selection group if present.
            let items_now = menu.items();
            let copy_pos = items_now
                .iter()
                .position(|item| item.stock_action() == ContextMenuAction::Copy);
            if let Some(idx) = copy_pos {
                let mut insert_at = idx + 1;
                while insert_at < items_now.len() && !items_now[insert_at].is_separator() {
                    let action = items_now[insert_at].stock_action();
                    if action == ContextMenuAction::InspectElement {
                        break;
                    }
                    insert_at += 1;
                }
                menu.insert(&translate_item, insert_at as i32);
            } else {
                menu.prepend(&translate_item);
            }
        }

        if menu.n_items() > 0 {
            menu.append(&ContextMenuItem::new_separator());
        }

        let save_action = gio::SimpleAction::new("nimble-save-page-as", None);
        save_action.connect_activate(move |_, _| {
            save_page_as();
        });
        menu.append(&ContextMenuItem::from_gaction(
            &save_action,
            "Save page as…",
            None,
        ));

        let page_qr_action = gio::SimpleAction::new("nimble-create-page-qr", None);
        page_qr_action.connect_activate(move |_, _| {
            create_page_qr();
        });
        menu.append(&ContextMenuItem::from_gaction(
            &page_qr_action,
            "Create QR for this page",
            None,
        ));

        let copy_page_qr_action = gio::SimpleAction::new("nimble-copy-page-qr", None);
        copy_page_qr_action.connect_activate(move |_, _| {
            copy_page_qr();
        });
        menu.append(&ContextMenuItem::from_gaction(
            &copy_page_qr_action,
            "Turn link into pastable QR",
            None,
        ));
    }

    if !has_inspect {
        if menu.n_items() > 0 {
            menu.append(&ContextMenuItem::new_separator());
        }
        menu.append(&ContextMenuItem::from_stock_action(
            ContextMenuAction::InspectElement,
        ));
    }

    normalize_context_menu_separators(menu);
}

#[cfg(target_os = "linux")]
fn handle_inspector_open_or_attach(
    app: &AppHandle,
    win: &str,
    tab_id: u64,
    inspector: &webkit2gtk::WebInspector,
    allow_dock: bool,
) -> bool {
    use webkit2gtk::WebInspectorExt;

    let state = app.state::<ShellState>();
    // Close any different tab's inspector first if a spontaneous Inspect Element targeted another tab.
    let previous_other_tab = {
        let browser = state.browser.lock().expect("shell state lock poisoned");
        let Some(inner) = browser.windows.get(win) else {
            return false;
        };
        if inner.snapshot.active_tab != tab_id || inner.snapshot.active_page.is_internal() {
            return false;
        }
        inner
            .inspector_state
            .map(|s| s.tab_id)
            .filter(|&other| other != tab_id)
    };
    if let Some(other) = previous_other_tab {
        close_linux_inspector(app, win, other);
    }

    INSPECTOR_OPEN_TABS.with(|cell| {
        cell.borrow_mut().insert(tab_id);
    });

    let iwv = inspector.web_view();
    let want_dock = allow_dock && iwv.is_some();

    let (snapshot, plan) = {
        let mut browser = state.browser.lock().expect("shell state lock poisoned");
        let vertical_tabs = browser.preferences_for(win).vertical_tabs;
        let Some(inner) = browser.windows.get_mut(win) else {
            return false;
        };
        if inner.snapshot.active_tab != tab_id || inner.snapshot.active_page.is_internal() {
            return false;
        }
        let existing_responsive = inner
            .inspector_state
            .filter(|s| s.tab_id == tab_id)
            .and_then(|s| s.responsive);
        let base_content = tab_layout::content_rect_for_layout(
            inner.snapshot.viewport.width,
            inner.snapshot.viewport.height,
            inner.snapshot.browser_layout,
            vertical_tabs,
            inner.snapshot.tabs.len(),
            inner.snapshot.fullscreen,
            inner.snapshot.app_mode,
        );
        let can_dock = want_dock
            && can_dock_in_content(base_content, inner.snapshot.visible_split().is_some());
        inner.inspector_state = Some(InspectorWindowState {
            tab_id,
            docked: can_dock,
            responsive: existing_responsive,
        });
        let Some(result) = recompute_window_in_browser(&mut browser, win, &state.home_url) else {
            return false;
        };
        result
    };

    let mut docked_ok = false;
    if let Some(insp_snap) = snapshot.inspector.as_ref()
        && insp_snap.docked
        && let Some(dock_rect) = insp_snap.dock_rect
        && let Some(ref iwv) = iwv
    {
        docked_ok = dock_linux_inspector_widget(app, win, tab_id, iwv, dock_rect);
    }

    let final_snapshot =
        if !docked_ok && snapshot.inspector.as_ref().is_some_and(|insp| insp.docked) {
            clear_linux_inspector_dock(win, Some(tab_id));
            sync_shell_after_mutation(app, &state, win, |inner| {
                if let Some(ref mut insp) = inner.inspector_state
                    && insp.tab_id == tab_id
                {
                    insp.docked = false;
                }
            })
            .unwrap_or(snapshot)
        } else {
            execute_surface_plan(app, win, &snapshot, plan);
            emit_shell_state(app, win, &snapshot);
            snapshot
        };

    if allow_dock && !docked_ok {
        INSPECTOR_FORCE_DETACH_TABS.with(|cell| {
            cell.borrow_mut().insert(tab_id);
        });
    } else if docked_ok {
        INSPECTOR_DETACHING_TABS.with(|cell| {
            cell.borrow_mut().remove(&tab_id);
        });
        INSPECTOR_FORCE_DETACH_TABS.with(|cell| {
            cell.borrow_mut().remove(&tab_id);
        });
    }

    final_snapshot
        .inspector
        .as_ref()
        .is_some_and(|insp| insp.docked)
        && docked_ok
}

#[cfg(target_os = "linux")]
fn attach_webkit_inspector_signals(
    app: &AppHandle,
    win: &str,
    tab_id: u64,
    inspector: &webkit2gtk::WebInspector,
) {
    use gtk::prelude::WidgetExt;
    use webkit2gtk::WebInspectorExt;

    {
        let app_h = app.clone();
        let win_h = win.to_string();
        inspector.connect_attach(move |insp| {
            let force_detach =
                INSPECTOR_FORCE_DETACH_TABS.with(|cell| cell.borrow_mut().remove(&tab_id));
            if force_detach {
                handle_inspector_open_or_attach(&app_h, &win_h, tab_id, insp, false);
                return false;
            }
            handle_inspector_open_or_attach(&app_h, &win_h, tab_id, insp, true)
        });
    }

    {
        let app_h = app.clone();
        let win_h = win.to_string();
        inspector.connect_open_window(move |insp| {
            let detaching = INSPECTOR_DETACHING_TABS.with(|cell| cell.borrow_mut().remove(&tab_id));
            let force_detach =
                INSPECTOR_FORCE_DETACH_TABS.with(|cell| cell.borrow_mut().remove(&tab_id));
            if detaching || force_detach {
                handle_inspector_open_or_attach(&app_h, &win_h, tab_id, insp, false);
                return false;
            }
            handle_inspector_open_or_attach(&app_h, &win_h, tab_id, insp, true)
        });
    }

    {
        let app_h = app.clone();
        let win_h = win.to_string();
        inspector.connect_detach(move |insp| {
            clear_linux_inspector_dock(&win_h, Some(tab_id));
            // When WebKit detaches into a standalone window (user clicked Undock or Nimble forced
            // detach), `is_attached()` is already false; during `inspector.close()` it stays true
            // and `closed` fires immediately after.
            if !insp.is_attached() {
                INSPECTOR_DETACHING_TABS.with(|cell| {
                    cell.borrow_mut().insert(tab_id);
                });
                let state = app_h.state::<ShellState>();
                let _ = sync_shell_after_mutation(&app_h, &state, &win_h, |inner| {
                    if let Some(ref mut current) = inner.inspector_state
                        && current.tab_id == tab_id
                    {
                        current.docked = false;
                    }
                });
            }
            false
        });
    }

    {
        let app_h = app.clone();
        let win_h = win.to_string();
        inspector.connect_closed(move |_| {
            INSPECTOR_OPEN_TABS.with(|cell| {
                cell.borrow_mut().remove(&tab_id);
            });
            INSPECTOR_DETACHING_TABS.with(|cell| {
                cell.borrow_mut().remove(&tab_id);
            });
            INSPECTOR_FORCE_DETACH_TABS.with(|cell| {
                cell.borrow_mut().remove(&tab_id);
            });
            clear_linux_inspector_dock(&win_h, Some(tab_id));
            let state = app_h.state::<ShellState>();
            let should_clear = state
                .browser
                .lock()
                .expect("shell state lock poisoned")
                .windows
                .get(&win_h)
                .is_some_and(|inner| {
                    inner
                        .inspector_state
                        .is_some_and(|current| current.tab_id == tab_id)
                });
            if should_clear {
                let _ = sync_shell_after_mutation(&app_h, &state, &win_h, |inner| {
                    if inner
                        .inspector_state
                        .is_some_and(|current| current.tab_id == tab_id)
                    {
                        inner.inspector_state = None;
                    }
                });
            }
        });
    }

    {
        let app_h = app.clone();
        let win_h = win.to_string();
        inspector.connect_bring_to_front(move |insp| {
            let is_docked = CONTENT_LAYERS.with(|cell| {
                cell.borrow()
                    .get(&win_h)
                    .is_some_and(|layer| layer.inspector_dock_tab == Some(tab_id))
            });
            if is_docked {
                if let Some(window) = app_h.get_window(&win_h) {
                    let _ = window.set_focus();
                }
                if let Some(iwv) = insp.web_view() {
                    iwv.grab_focus();
                }
                return true;
            }
            false
        });
    }
}

#[cfg(target_os = "linux")]
fn attach_webkit_interactions(app: &AppHandle, win: &str, tab_id: u64, wv: &webkit2gtk::WebView) {
    use gtk::prelude::{FileChooserExt, NativeDialogExt};
    use webkit2gtk::{FileChooserRequestExt, FindControllerExt, HitTestResultExt, WebViewExt};

    // 1. Track Web Inspector right-dock / native-detach / closed lifecycle so F12, Ctrl+Shift+I,
    //    toolbar actions, and native Inspect Element all share one authoritative state machine.
    if let Some(inspector) = wv.inspector() {
        let should_hook = INSPECTOR_HOOKED_TABS.with(|cell| cell.borrow_mut().insert(tab_id));
        if should_hook {
            attach_webkit_inspector_signals(app, win, tab_id, &inspector);
        }
    }

    // 2. Native GTK link context menu: exact 5 top link actions, preserving image, edit, and Inspect items.
    {
        let app_for_menu = app.clone();
        let win_for_menu = win.to_string();
        wv.connect_context_menu(move |view, menu, _event, hit_test| {
            use webkit2gtk::{ContextMenuAction, ContextMenuExt, ContextMenuItem, ContextMenuItemExt};
            let is_link = hit_test.context_is_link();
            let spell_ctx = LAST_SPELL_CONTEXT.with(|cell| {
                cell.borrow()
                    .get(&(win_for_menu.clone(), tab_id))
                    .cloned()
                    .unwrap_or_default()
            });
            let has_selection = hit_test.context_is_selection()
                || !spell_ctx.selection.trim().is_empty()
                || menu
                    .items()
                    .iter()
                    .any(|item| item.stock_action() == ContextMenuAction::Copy);
            let parsed_link = if is_link {
                hit_test
                    .link_uri()
                    .and_then(|raw_uri| Url::parse(raw_uri.as_str()).ok())
                    .filter(is_allowed_content_navigation)
            } else {
                None
            };

            let callbacks = parsed_link.as_ref().map(|parsed_url| {
                let app_tab = app_for_menu.clone();
                let win_tab = win_for_menu.clone();
                let url_tab = parsed_url.clone();

                let app_win = app_for_menu.clone();
                let url_win = parsed_url.clone();
                let win_source = win_for_menu.clone();

                let app_private = app_for_menu.clone();
                let win_private = win_for_menu.clone();
                let url_private = parsed_url.clone();

                let url_copy = parsed_url.to_string();

                let app_qr = app_for_menu.clone();
                let win_qr = win_for_menu.clone();
                let url_qr = parsed_url.clone();

                let url_copy_qr = parsed_url.clone();

                LinkMenuCallbacks {
                    open_in_new_tab: Box::new(move || {
                        let app_h = app_tab.clone();
                        let win_h = win_tab.clone();
                        let url_h = url_tab.clone();
                        glib::idle_add_local_once(move || {
                            let state = app_h.state::<ShellState>();
                            let _ =
                                open_url_in_background_tab(&app_h, &state, &win_h, url_h, true);
                        });
                    }),
                    open_in_new_window: Box::new(move || {
                        let app_h = app_win.clone();
                        let url_h = url_win.clone();
                        let source = win_source.clone();
                        glib::idle_add_local_once(move || {
                            let _ = open_link_in_window(&app_h, &source, url_h, false);
                        });
                    }),
                    open_in_private_window: Box::new(move || {
                        let app = app_private.clone();
                        let source = win_private.clone();
                        let url = url_private.clone();
                        glib::idle_add_local_once(move || {
                            let _ = open_link_in_window(&app, &source, url, true);
                        });
                    }),
                    copy_link_address: Box::new(move || {
                        let clipboard = gtk::Clipboard::get(&gdk::SELECTION_CLIPBOARD);
                        clipboard.set_text(&url_copy);
                        clipboard.store();
                    }),
                    create_qr: Box::new(move || {
                        let app_h = app_qr.clone();
                        let win_h = win_qr.clone();
                        let url_h = url_qr.clone();
                        glib::idle_add_local_once(move || {
                            let state = app_h.state::<ShellState>();
                            let _ = open_qr_dialog_for_link(&app_h, &state, &win_h, tab_id, &url_h);
                        });
                    }),
                    copy_link_qr: Box::new(move || {
                        let url_h = url_copy_qr.clone();
                        glib::idle_add_local_once(move || {
                            if let Ok(generated) = generate_qr_for_url(&url_h) {
                                let _ = copy_qr_png_to_clipboard(&generated.png_bytes);
                            }
                        });
                    }),
                }
            });

            let translate_selection: Option<(String, Box<dyn Fn() + 'static>)> = if has_selection {
                let preferred_lang = {
                    let state = app_for_menu.state::<ShellState>();
                    let browser = state.browser.lock().expect("shell state lock poisoned");
                    browser
                        .preferences_for(&win_for_menu)
                        .translate_language
                        .clone()
                };
                let label = format!(
                    "Translate to {}",
                    crate::preferences::translate_language_label(&preferred_lang)
                );
                let view_tr = view.clone();
                let app_tr = app_for_menu.clone();
                let win_tr = win_for_menu.clone();
                Some((
                    label,
                    Box::new(move || {
                        let js = r#"(function(){
  var el = document.activeElement;
  if (el && (el.tagName === "INPUT" || el.tagName === "TEXTAREA") && typeof el.selectionStart === "number" && el.selectionEnd > el.selectionStart) {
    return el.value.slice(el.selectionStart, el.selectionEnd).trim();
  }
  return String(window.getSelection() || "").trim();
})();"#;
                        let app_cb = app_tr.clone();
                        let win_cb = win_tr.clone();
                        view_tr.evaluate_javascript(
                            js,
                            None,
                            None,
                            None::<&gio::Cancellable>,
                            move |res| {
                                let Ok(val) = res else {
                                    return;
                                };
                                let selected = val.to_string().trim().to_string();
                                if selected.is_empty() {
                                    return;
                                }
                                let topbar_label = topbar_label_for_window(&win_cb);
                                if let Some(topbar) = app_cb.get_webview(&topbar_label) {
                                    let _ = topbar.set_focus();
                                }
                                let _ = app_cb.emit_to(
                                    &topbar_label,
                                    SHELL_TRANSLATE_SELECTION_EVENT,
                                    TranslateSelectionEvent { text: selected },
                                );
                            },
                        );
                    }),
                ))
            } else {
                None
            };

            let page_callbacks = if !is_link {
                let app_save = app_for_menu.clone();
                let win_save = win_for_menu.clone();
                let app_page_qr = app_for_menu.clone();
                let win_page_qr = win_for_menu.clone();
                let app_copy_page_qr = app_for_menu.clone();
                let win_copy_page_qr = win_for_menu.clone();
                Some(PageMenuCallbacks {
                    save_page_as: Box::new(move || {
                        let topbar_label = topbar_label_for_window(&win_save);
                        let _ = app_save.emit_to(
                            &topbar_label,
                            SHELL_FOCUS_EVENT,
                            FocusDirective {
                                target: "save-page-as".to_string(),
                            },
                        );
                    }),
                    create_page_qr: Box::new(move || {
                        let app_h = app_page_qr.clone();
                        let win_h = win_page_qr.clone();
                        glib::idle_add_local_once(move || {
                            let state = app_h.state::<ShellState>();
                            let _ = open_page_qr_dialog_internal(&app_h, &state, &win_h);
                        });
                    }),
                    copy_page_qr: Box::new(move || {
                        let topbar_label = topbar_label_for_window(&win_copy_page_qr);
                        let _ = app_copy_page_qr.emit_to(
                            &topbar_label,
                            SHELL_FOCUS_EVENT,
                            FocusDirective {
                                target: "copy-page-qr".to_string(),
                            },
                        );
                    }),
                    translate_selection,
                })
            } else {
                if let Some((translate_label, translate_cb)) = translate_selection {
                    use webkit2gtk::ContextMenuItem;
                    let translate_action =
                        gio::SimpleAction::new("nimble-translate-selection", None);
                    translate_action.connect_activate(move |_, _| {
                        translate_cb();
                    });
                    let translate_item =
                        ContextMenuItem::from_gaction(&translate_action, &translate_label, None);
                    menu.append(&translate_item);
                }
                None
            };

            populate_webkit_context_menu_with_page(
                menu,
                is_link,
                parsed_link.as_ref(),
                callbacks,
                page_callbacks,
            );

            // Place auto-detected spellcheck corrections at the very top of the context menu.
            let spellcheck_on = {
                let state = app_for_menu.state::<ShellState>();
                let browser = state.browser.lock().expect("shell state lock poisoned");
                browser.preferences_for(&win_for_menu).spellcheck_enabled
            };
            if spellcheck_on && !spell_ctx.word.is_empty() {
                let suggestions = spellcheck::suggest(&spell_ctx.word, 3);
                if !suggestions.is_empty() {
                    if menu.n_items() > 0 {
                        menu.prepend(&ContextMenuItem::new_separator());
                    }
                    for (idx, suggestion) in suggestions.into_iter().enumerate().rev() {
                        let action_name = format!("nimble-spell-fix-{idx}");
                        let action = gio::SimpleAction::new(&action_name, None);
                        let is_editable = spell_ctx.editable;
                        let view_sp = view.clone();
                        let fix_word = suggestion.clone();
                        action.connect_activate(move |_, _| {
                            if is_editable {
                                let arg = serde_json::to_string(&fix_word)
                                    .unwrap_or_else(|_| "\"\"".to_string());
                                let js = format!(
                                    "window.__nimbleSpellReplace && window.__nimbleSpellReplace({arg});"
                                );
                                view_sp.evaluate_javascript(
                                    &js,
                                    None,
                                    None,
                                    None::<&gio::Cancellable>,
                                    |_| {},
                                );
                            } else {
                                let clipboard = gtk::Clipboard::get(&gdk::SELECTION_CLIPBOARD);
                                clipboard.set_text(&fix_word);
                                clipboard.store();
                            }
                        });
                        let label = if is_editable {
                            suggestion
                        } else {
                            format!("Spelling: {suggestion} (Copy)")
                        };
                        let item = ContextMenuItem::from_gaction(&action, &label, None);
                        menu.prepend(&item);
                    }
                }
            }
            false
        });
    }

    // 3. File-picker uploads (<input type="file"> single & multiple with MIME filters).
    {
        let app_for_upload = app.clone();
        let win_for_upload = win.to_string();
        wv.connect_run_file_chooser(move |_view, request| {
            let parent_gtk_window = app_for_upload
                .get_window(&win_for_upload)
                .and_then(|w| w.gtk_window().ok());
            let title = if request.selects_multiple() {
                "Choose files to upload"
            } else {
                "Choose file to upload"
            };
            let chooser = gtk::FileChooserNative::new(
                Some(title),
                parent_gtk_window.as_ref(),
                gtk::FileChooserAction::Open,
                Some("Open"),
                Some("Cancel"),
            );
            chooser.set_select_multiple(request.selects_multiple());
            if let Some(filter) = request.mime_types_filter() {
                // WebKitGTK's generated GtkFileFilter has a NULL name; xdg-desktop-portal
                // displays unnamed filters as "[Invalid UTF-8]" and can fail to match files.
                if filter.name().is_none_or(|name| name.trim().is_empty()) {
                    filter.set_name(Some("Accepted files"));
                }
                chooser.add_filter(filter);
                let all_files = gtk::FileFilter::new();
                all_files.set_name(Some("All files"));
                all_files.add_pattern("*");
                chooser.add_filter(all_files);
            }

            // Use async `show()` + `connect_response` (WebKitGTK's documented pattern) instead of
            // blocking inside a nested `chooser.run()` main loop, which can race with portal
            // responses and WebKit IPC.
            let request_slot = Rc::new(RefCell::new(Some(request.clone())));
            let chooser_slot: Rc<RefCell<Option<gtk::FileChooserNative>>> =
                Rc::new(RefCell::new(Some(chooser.clone())));
            let request_for_resp = Rc::clone(&request_slot);
            let chooser_for_resp = Rc::clone(&chooser_slot);
            chooser.connect_response(move |dialog, response| {
                use gio::prelude::FileExt;

                let Some(req) = request_for_resp.borrow_mut().take() else {
                    return;
                };
                if response == gtk::ResponseType::Accept {
                    let mut paths: Vec<String> = dialog
                        .filenames()
                        .into_iter()
                        .filter_map(|p| p.to_str().map(str::to_string))
                        .collect();
                    if paths.is_empty() {
                        paths = dialog
                            .files()
                            .into_iter()
                            .filter_map(|f| f.path().and_then(|p| p.to_str().map(str::to_string)))
                            .collect();
                    }
                    if paths.is_empty() {
                        req.cancel();
                    } else {
                        let refs: Vec<&str> = paths.iter().map(String::as_str).collect();
                        req.select_files(&refs);
                    }
                } else {
                    req.cancel();
                }
                dialog.destroy();
                chooser_for_resp.borrow_mut().take();
            });
            chooser.show();
            true
        });
    }

    // 4. Find-in-Page match counter signals.
    if let Some(find_controller) = wv.find_controller() {
        {
            let app_h = app.clone();
            let w = win.to_string();
            find_controller.connect_counted_matches(move |_fc, count| {
                let state = app_h.state::<ShellState>();
                let clamped_count = if count == u32::MAX { 1000 } else { count };
                sync_shell_after_mutation(&app_h, &state, &w, |inner| {
                    if inner.snapshot.active_tab != tab_id || !inner.snapshot.find_in_page.visible {
                        return;
                    }
                    inner.snapshot.find_in_page.match_count = clamped_count;
                    if clamped_count == 0 {
                        inner.snapshot.find_in_page.active_match = 0;
                        inner.snapshot.find_in_page.failed =
                            !inner.snapshot.find_in_page.query.is_empty();
                    } else {
                        if inner.snapshot.find_in_page.active_match == 0
                            || inner.snapshot.find_in_page.active_match > clamped_count
                        {
                            inner.snapshot.find_in_page.active_match = 1;
                        }
                        inner.snapshot.find_in_page.failed = false;
                    }
                });
            });
        }
        {
            let app_h = app.clone();
            let w = win.to_string();
            find_controller.connect_found_text(move |_fc, count| {
                let state = app_h.state::<ShellState>();
                let reported = if count == u32::MAX { 1000 } else { count };
                sync_shell_after_mutation(&app_h, &state, &w, |inner| {
                    if inner.snapshot.active_tab != tab_id || !inner.snapshot.find_in_page.visible {
                        return;
                    }
                    if reported > 0 {
                        inner.snapshot.find_in_page.match_count = reported;
                        if inner.snapshot.find_in_page.active_match == 0
                            || inner.snapshot.find_in_page.active_match > reported
                        {
                            inner.snapshot.find_in_page.active_match = 1;
                        }
                    } else if inner.snapshot.find_in_page.active_match == 0 {
                        inner.snapshot.find_in_page.active_match = 1;
                    }
                    inner.snapshot.find_in_page.failed = false;
                });
            });
        }
        {
            let app_h = app.clone();
            let w = win.to_string();
            find_controller.connect_failed_to_find_text(move |_fc| {
                let state = app_h.state::<ShellState>();
                sync_shell_after_mutation(&app_h, &state, &w, |inner| {
                    if inner.snapshot.active_tab != tab_id || !inner.snapshot.find_in_page.visible {
                        return;
                    }
                    inner.snapshot.find_in_page.match_count = 0;
                    inner.snapshot.find_in_page.active_match = 0;
                    inner.snapshot.find_in_page.failed =
                        !inner.snapshot.find_in_page.query.is_empty();
                });
            });
        }
    }
}

#[allow(dead_code)]
#[cfg(target_os = "linux")]
fn attach_webkit_navigation_signals(app: &AppHandle, win: &str, content: &Webview, id: u64) {
    let app_handle = app.clone();
    let win_label = win.to_string();
    let _ = content.with_webview(move |platform_wv| {
        let wv = platform_wv.inner();
        attach_webkit_content_signals_on_view(&app_handle, &win_label, &wv, id, true);
    });
}

#[cfg(target_os = "linux")]
fn attach_webkit_content_signals_on_view(
    app: &AppHandle,
    win: &str,
    wv: &webkit2gtk::WebView,
    id: u64,
    attach_policy_and_popup: bool,
) {
    use gtk::prelude::WidgetExt;
    use webkit2gtk::{LoadEvent, NetworkError, WebContextExt, WebViewExt};

    #[derive(Default)]
    struct ErrorTrack {
        active: Option<(String, ConnectionSecurity, String)>,
        expecting_alternate_start: bool,
    }

    let app_handle = app.clone();
    let win_label = win.to_string();
    let error_track = Rc::new(RefCell::new(ErrorTrack::default()));

    configure_content_web_context(&app_handle, wv);
    configure_content_webview_settings(wv);
    {
        let state = app_handle.state::<ShellState>();
        let prefs = state
            .browser
            .lock()
            .expect("shell state lock poisoned")
            .preferences_for(&win_label)
            .clone();
        apply_preferences_to_webview(wv, &prefs);
    }
    if attach_policy_and_popup {
        let ephemeral = wv.context().is_some_and(|context| context.is_ephemeral());
        attach_webkit_policy_and_new_window(&app_handle, &win_label, wv, ephemeral);
    }
    attach_webkit_interactions(&app_handle, &win_label, id, wv);
    tab_drag::linux::attach_content_dnd(&app_handle, &win_label, wv);

    // Outside click on website dismisses browser controls and any open overlay cleanly.
    {
        let app_h = app_handle.clone();
        let w = win_label.clone();
        wv.connect_button_press_event(move |_view, _event| {
            select_clicked_split_pane(&app_h, &w, id);
            let should_dismiss = {
                let state = app_h.state::<ShellState>();
                state.snapshot_for(&w).is_some_and(|snap| {
                    has_dismissable_floating_tools(&snap) || snap.active_overlay.is_some()
                })
            };
            if should_dismiss {
                let state = app_h.state::<ShellState>();
                dismiss_tools_and_overlays(&app_h, &state, &w);
            }
            glib::Propagation::Proceed
        });
    }

    {
        let app_h = app_handle.clone();
        let w = win_label.clone();
        wv.connect_focus_in_event(move |_, _| {
            select_clicked_split_pane(&app_h, &w, id);
            glib::Propagation::Proceed
        });
    }

    {
        let app_h = app_handle.clone();
        let w = win_label.clone();
        let track = Rc::clone(&error_track);
        wv.connect_load_failed_with_tls_errors(move |view, failing_uri, _cert, flags| {
            BYPASS_RELOAD_ON_COMMIT.with(|cell| {
                cell.borrow_mut().remove(&id);
            });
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

            update_tab_navigation(&app_h, &w, id, |navigation| {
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
        let w = win_label.clone();
        let track = Rc::clone(&error_track);
        wv.connect_load_failed(move |view, _event, failing_uri, error| {
            if error.matches(NetworkError::Cancelled)
                || error.matches(webkit2gtk::PolicyError::FrameLoadInterruptedByPolicyChange)
            {
                return false;
            }
            BYPASS_RELOAD_ON_COMMIT.with(|cell| {
                cell.borrow_mut().remove(&id);
            });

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

            update_tab_navigation(&app_h, &w, id, |navigation| {
                navigation.url = failing_uri.to_string();
                navigation.title = "Unable to Load Page".to_string();
                navigation.is_loading = false;
                navigation.load_progress = 0.0;
                navigation.can_go_back = view.can_go_back();
                navigation.can_go_forward = view.can_go_forward();
                navigation.security = ConnectionSecurity::LoadError;
                navigation.error_summary = Some(detail.clone());
            });

            let (extra_hosts, dark_theme): (Vec<String>, bool) = {
                let state = app_h.state::<ShellState>();
                let browser = state.browser.lock().expect("shell state lock poisoned");
                let mut hosts = Vec::new();
                for entry in browser.history.entries().iter().take(120) {
                    if let Some(h) = host_from_url(&entry.url) {
                        hosts.push(h);
                    }
                }
                for site in &browser.quick_sites_store.sites {
                    if let Some(h) = host_from_url(&site.url) {
                        hosts.push(h);
                    }
                }
                let is_private = browser
                    .windows
                    .get(&w)
                    .is_some_and(|win| win.snapshot.private_mode);
                let is_dark = matches!(
                    effective_window_appearance(browser.preferences.appearance, is_private),
                    AppearanceMode::Dark
                );
                (hosts, is_dark)
            };
            let html =
                render_load_error_html_with_hosts(failing_uri, &detail, &extra_hosts, dark_theme);
            view.load_alternate_html(&html, failing_uri, None);
            true
        });
    }

    {
        let app_h = app_handle.clone();
        let w = win_label.clone();
        let track = Rc::clone(&error_track);
        wv.connect_load_changed(move |view, event| {
            let uri = view.uri().map(|u| u.to_string()).unwrap_or_default();
            let title = view.title().map(|t| t.to_string()).unwrap_or_default();

            if matches!(event, LoadEvent::Started | LoadEvent::Redirected)
                && (uri.starts_with("http://") || uri.starts_with("https://"))
            {
                sync_webview_user_agent_for_url(view, &uri);
            }

            if event == LoadEvent::Started {
                clear_pending_permission_prompts_for_tab(&app_h, &w, id);
                let mut t = track.borrow_mut();
                if t.expecting_alternate_start {
                    t.expecting_alternate_start = false;
                } else {
                    t.active = None;
                }
            }

            let active_err = track.borrow().active.clone();
            let matching_err = active_err.filter(|(err_uri, _, _)| err_uri == &uri);
            if event == LoadEvent::Committed && matching_err.is_none() {
                record_committed_url(&app_h, &w, id, &uri, view);
                {
                    let state = app_h.state::<ShellState>();
                    let mut browser = state.browser.lock().expect("shell state lock poisoned");
                    if let Some(inner) = browser.windows.get_mut(&w)
                        && let Some(stats) = inner.tab_shields.get_mut(&id)
                    {
                        stats.reset();
                    }
                }
                sync_webview_shields_for_url(&app_h, view, &uri);
            }

            if event == LoadEvent::Committed
                && matching_err.is_none()
                && BYPASS_RELOAD_ON_COMMIT.with(|cell| cell.borrow_mut().remove(&id))
            {
                let view_for_bypass = view.clone();
                glib::idle_add_local_once(move || {
                    view_for_bypass.reload_bypass_cache();
                });
            }

            update_tab_navigation(&app_h, &w, id, |navigation| {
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

            if event == LoadEvent::Finished
                && (uri.starts_with("http://") || uri.starts_with("https://"))
            {
                let needs_upgrade = {
                    let state = app_h.state::<ShellState>();
                    let browser = state.browser.lock().expect("shell state lock poisoned");
                    let is_private = browser
                        .windows
                        .get(&w)
                        .and_then(|inner| inner.private_session_id)
                        .is_some();
                    if is_private {
                        None
                    } else {
                        browser.quick_sites_store.needs_high_res_icon(&uri)
                    }
                };
                if let Some((origin, root_url)) = needs_upgrade {
                    let already_tried = quick_site_upgrade_attempted_origins()
                        .lock()
                        .expect("quick site upgrade lock poisoned")
                        .contains(&(origin.clone(), true));
                    if !already_tried {
                        let js = r#"(function(){
  try {
    var links = Array.from(document.querySelectorAll('link[rel]'));
    var scored = [];
    for (var i = 0; i < links.length; i++) {
      var rel = (links[i].getAttribute('rel') || '').toLowerCase();
      if (!rel.includes('icon') || rel.includes('mask-icon')) continue;
      var href = links[i].href;
      if (!href || (!href.startsWith('http://') && !href.startsWith('https://'))) continue;
      var type = (links[i].getAttribute('type') || '').toLowerCase();
      var sizes = (links[i].getAttribute('sizes') || '').toLowerCase();
      var score = 0;
      if (type.includes('svg') || href.toLowerCase().endsWith('.svg')) score = 500;
      else if (rel.includes('apple-touch-icon')) score = 200;
      else score = 10;
      var m = sizes.match(/(\d+)\s*x\s*(\d+)/);
      if (m) score += Math.max(parseInt(m[1], 10) || 0, parseInt(m[2], 10) || 0);
      scored.push({ href: href, score: score });
    }
    scored.sort(function(a, b){ return b.score - a.score; });
    return JSON.stringify(scored.slice(0, 5).map(function(x){ return x.href; }));
  } catch (e) { return '[]'; }
})();"#;
                        let app_icon = app_h.clone();
                        view.evaluate_javascript(
                            js,
                            None,
                            None,
                            None::<&gio::Cancellable>,
                            move |res| {
                                let candidates: Vec<String> = res
                                    .ok()
                                    .and_then(|val| {
                                        serde_json::from_str::<Vec<String>>(&val.to_string()).ok()
                                    })
                                    .unwrap_or_default();
                                schedule_quick_site_icon_upgrades(
                                    app_icon,
                                    vec![(origin, root_url, candidates)],
                                );
                            },
                        );
                    }
                }
            }
        });
    }

    {
        let app_h = app_handle.clone();
        let w = win_label.clone();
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

            if !view.is_loading() {
                let old = app_h
                    .state::<ShellState>()
                    .snapshot_for(&w)
                    .and_then(|snap| {
                        snap.tabs
                            .into_iter()
                            .find(|tab| tab.id == id)?
                            .committed_url
                    });
                if old
                    .as_deref()
                    .and_then(site_origin)
                    .is_some_and(|origin| site_origin(&uri) == Some(origin))
                {
                    record_committed_url(&app_h, &w, id, &uri, view);
                }
            }
            update_tab_navigation(&app_h, &w, id, |navigation| {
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
        let w = win_label.clone();
        wv.connect_title_notify(move |view| {
            let title = view.title().map(|t| t.to_string()).unwrap_or_default();
            if title.is_empty() {
                return;
            }
            update_tab_navigation(&app_h, &w, id, |navigation| {
                navigation.title = title;
            });
        });
    }

    {
        let app_h = app_handle.clone();
        let w = win_label.clone();
        wv.connect_favicon_notify(move |view| {
            let data_url = view
                .favicon()
                .and_then(|surface| cairo_surface_to_png_data_url(&surface));
            update_tab_favicon(&app_h, &w, id, data_url);
        });
    }

    {
        use webkit2gtk::{URIRequestExt, WebResourceExt};
        let app_h = app_handle.clone();
        let w = win_label.clone();
        wv.connect_resource_load_started(move |view, resource, request| {
            let Some(req_uri) = request.uri().map(|u| u.to_string()) else {
                return;
            };
            if !(req_uri.starts_with("https://") || req_uri.starts_with("http://")) {
                return;
            }
            // Fast-path: only attach a GObject `failed` signal handler when the URL can
            // actually match a Shields block rule. Avoids hundreds of allocations/closures
            // per page load on heavy apps like Figma and trythocci.app.
            if shields::linux::match_blocked_resource(&req_uri, shields::BlockingLevel::Strict)
                .is_none()
            {
                return;
            }
            let top_uri = view.uri().map(|u| u.to_string()).unwrap_or_default();
            if req_uri == top_uri {
                return;
            }
            let app_r = app_h.clone();
            let win_r = w.clone();
            resource.connect_failed(move |_res, _err| {
                let state = app_r.state::<ShellState>();
                let level = {
                    let host = host_from_url(&top_uri);
                    let browser = state.browser.lock().expect("shell state lock poisoned");
                    let cfg = browser.shields.effective_for_host(host.as_deref());
                    if cfg.enabled {
                        cfg.level
                    } else {
                        shields::BlockingLevel::Off
                    }
                };
                if let Some(domain) = shields::linux::match_blocked_resource(&req_uri, level) {
                    record_tab_shields_block(&app_r, &win_r, id, &domain);
                }
            });
        });
    }

    {
        let app_h = app_handle.clone();
        let w = win_label.clone();
        let last_emitted = Rc::new(std::cell::Cell::new((
            false,
            -1.0_f64,
            Instant::now() - Duration::from_secs(1),
        )));
        wv.connect_estimated_load_progress_notify(move |view| {
            let progress = view.estimated_load_progress().clamp(0.0, 1.0);
            let is_loading = view.is_loading();
            let (prev_loading, prev_progress, prev_at) = last_emitted.get();
            let meaningful_step = (progress - prev_progress).abs() >= 0.08
                && prev_at.elapsed() >= Duration::from_millis(140);
            if is_loading == prev_loading && progress < 0.99 && !meaningful_step {
                return;
            }
            last_emitted.set((is_loading, progress, Instant::now()));
            update_tab_navigation(&app_h, &w, id, |navigation| {
                navigation.is_loading = is_loading;
                navigation.load_progress = progress;
            });
        });
    }

    {
        let app_h = app_handle;
        let w = win_label;
        let last_crash = Rc::new(std::cell::Cell::new(None::<Instant>));
        wv.connect_web_process_terminated(move |view, _reason| {
            remove_view_from_web_process_pool(view);
            let state = app_h.state::<ShellState>();
            let (is_visible, url_opt) = {
                let browser = state.browser.lock().expect("shell state lock poisoned");
                let Some(inner) = browser.windows.get(&w) else {
                    return;
                };
                if !inner.snapshot.tabs.iter().any(|t| t.id == id) {
                    return;
                }
                let visible = inner.snapshot.active_tab == id
                    || inner
                        .snapshot
                        .visible_split()
                        .is_some_and(|pair| pair.contains(id));
                let raw_url = inner
                    .background_navigation
                    .get(&id)
                    .map(|nav| nav.url.clone())
                    .filter(|u| !u.is_empty())
                    .or_else(|| view.uri().map(|u| u.to_string()));
                let parsed = raw_url
                    .as_deref()
                    .and_then(|u| Url::parse(u).ok())
                    .filter(is_allowed_content_navigation);
                (visible, parsed)
            };

            let Some(url) = url_opt else {
                return;
            };

            if !is_visible {
                // Background tab crashed: cleanly retire the dead WebView and mark the tab
                // for automatic reload on next activation instead of leaving a dead blank page.
                backdrop::detach(&app_h, &w, id);
                remove_linux_content_tab(&app_h, &w, id, true);
                sync_shell_after_mutation(&app_h, &state, &w, |inner| {
                    if inner.snapshot.active_tab == id
                        || !inner.snapshot.tabs.iter().any(|t| t.id == id)
                    {
                        return;
                    }
                    inner.navigated_tabs.remove(&id);
                    inner.pending_restore_urls.insert(id, url);
                    if let Some(nav) = inner.background_navigation.get_mut(&id) {
                        nav.is_loading = false;
                        nav.load_progress = 0.0;
                    }
                });
                return;
            }

            // Active tab crashed: automatically recover once; if it crashes again within 15s,
            // show a clean error page instead of an infinite reload loop.
            let now = Instant::now();
            let recent_crash = last_crash
                .get()
                .is_some_and(|prev| now.saturating_duration_since(prev) < Duration::from_secs(15));
            last_crash.set(Some(now));
            if recent_crash {
                let dark_theme = {
                    let browser = state.browser.lock().expect("shell state lock poisoned");
                    let is_private = browser
                        .windows
                        .get(&w)
                        .is_some_and(|win| win.snapshot.private_mode);
                    matches!(
                        effective_window_appearance(browser.preferences.appearance, is_private),
                        AppearanceMode::Dark
                    )
                };
                let html = render_load_error_html_with_hosts(
                    url.as_str(),
                    "This page's renderer process exited unexpectedly.",
                    &[],
                    dark_theme,
                );
                view.load_alternate_html(&html, url.as_str(), None);
            } else {
                let view_for_reload = view.clone();
                let uri = url.to_string();
                glib::idle_add_local_once(move || {
                    load_uri_allowing_local_html(&view_for_reload, &uri);
                });
            }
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
    win: &str,
    id: u64,
    url: Url,
    profile: &std::path::Path,
    bounds: LogicalRect,
    show_now: bool,
) -> Result<(), String> {
    create_content_with_session(app, win, id, url, profile, bounds, show_now, None)
}

#[allow(clippy::too_many_arguments)]
fn create_content_with_session(
    app: &AppHandle,
    win: &str,
    id: u64,
    url: Url,
    profile: &std::path::Path,
    bounds: LogicalRect,
    show_now: bool,
    session: Option<Vec<u8>>,
) -> Result<(), String> {
    #[cfg(target_os = "linux")]
    {
        let state = app.state::<ShellState>();
        let (private_id, restore_session_cookies, block_3p_cookies) = {
            let browser = state.browser.lock().expect("shell state lock poisoned");
            let private_id = browser.profile_for(win)?;
            let restore_session_cookies =
                browser.preferences.startup == StartupPreference::RestoreSession;
            let block_3p_cookies = browser.shields.defaults.block_third_party_cookies;
            (private_id, restore_session_cookies, block_3p_cookies)
        };
        let handle = app.clone();
        let win = win.to_string();
        let profile_dir = profile.to_path_buf();
        run_on_gtk_main_sync(app, move || {
            use gtk::prelude::WidgetExt;
            use webkit2gtk::{
                BackForwardListExt, BackForwardListItemExt, WebViewExt, WebViewSessionState,
            };

            let context = if let Some(pid) = private_id {
                private::context(&handle, pid)?
            } else {
                storage::linux::regular_context(
                    &handle,
                    &profile_dir,
                    restore_session_cookies,
                    block_3p_cookies,
                )
            };
            let ucm = create_tab_user_content_manager(&handle, &win, id, url.as_str());
            let view = if let Some((slot_idx, anchor)) = acquire_pooled_anchor_view(private_id) {
                let v = webkit2gtk::WebView::builder()
                    .related_view(&anchor)
                    .user_content_manager(&ucm)
                    .build();
                register_pooled_view(private_id, Some(slot_idx), &v);
                v
            } else {
                let v = webkit2gtk::WebView::builder()
                    .web_context(&context)
                    .user_content_manager(&ucm)
                    .build();
                register_pooled_view(private_id, None, &v);
                v
            };
            // Preserve W3C default white document canvas on content WebViews (never override to
            // dark theme, which breaks sites like Pinterest that rely on default white canvas).
            // Only re-sync shell viewport if a concurrent WM configure actually changed dimensions.
            if let Some(win_handle) = handle.get_window(&win)
                && let Ok(gtk_win) = win_handle.gtk_window()
            {
                let alloc_w = gtk_win.allocated_width();
                let alloc_h = gtk_win.allocated_height();
                if alloc_w > 1 && alloc_h > 1 {
                    let measured = ViewportMetrics {
                        width: f64::from(alloc_w),
                        height: f64::from(alloc_h),
                        scale_factor: f64::from(gtk_win.scale_factor().max(1)),
                    };
                    let viewport_changed = handle
                        .state::<ShellState>()
                        .snapshot_for(&win)
                        .is_none_or(|snap| snap.viewport != measured);
                    if viewport_changed {
                        update_shell_viewport(&handle, &win, measured);
                    }
                }
            }
            let fresh_bounds = handle
                .state::<ShellState>()
                .snapshot_for(&win)
                .map(|snap| snap.tab_bounds(id))
                .unwrap_or(bounds);
            // Configure settings, policies, signals, and URL-aware UA BEFORE the first request fires.
            place_native_content_view(&win, id, &view, fresh_bounds)?;
            attach_webkit_content_signals_on_view(&handle, &win, &view, id, true);
            sync_webview_user_agent_for_url(&view, url.as_str());
            apply_tab_mute(&handle, &win, id, Some(url.as_str()));
            backdrop::attach_webkit(&handle, &win, &view, id);

            if show_now {
                view.show();
            }
            if let Some(session) = session {
                let session = WebViewSessionState::new(&glib::Bytes::from_owned(session));
                view.restore_session_state(&session);
                if let Some(item) = view
                    .back_forward_list()
                    .and_then(|list| list.current_item())
                {
                    if let Some(item_uri) = item.uri() {
                        sync_webview_user_agent_for_url(&view, item_uri.as_str());
                    }
                    view.go_to_back_forward_list_item(&item);
                    return Ok(());
                }
            }
            load_uri_allowing_local_html(&view, url.as_str());
            Ok(())
        })
    }

    #[cfg(not(target_os = "linux"))]
    {
        use tauri::webview::{DownloadEvent, NewWindowResponse, PageLoadEvent};

        let window = app.get_window(win).ok_or("window is unavailable")?;
        let private_mode = {
            let state = app.state::<ShellState>();
            state.profile_for(win).ok().flatten().is_some()
        };
        let initial_url = if session.is_some() {
            Url::parse("about:blank").expect("valid blank URL")
        } else {
            url.clone()
        };

        let app_load = app.clone();
        let win_load = win.to_string();
        let app_title = app.clone();
        let win_title = win.to_string();
        let app_new_win = app.clone();
        let win_new_win = win.to_string();
        let app_dl = app.clone();
        let win_dl = win.to_string();
        let active_dl_map: std::sync::Arc<Mutex<HashMap<String, (u64, PathBuf)>>> =
            std::sync::Arc::new(Mutex::new(HashMap::new()));

        let app_nav = app.clone();
        let win_nav = win.to_string();
        let initial_file_url = (initial_url.scheme() == "file").then(|| initial_url.clone());
        #[allow(unused_mut)]
        let mut builder = WebviewBuilder::new(content_label(id), WebviewUrl::External(initial_url))
            .data_directory(profile.to_path_buf())
            .incognito(private_mode)
            .devtools(true)
            .enable_clipboard_access()
            .disable_drag_drop_handler()
            .zoom_hotkeys_enabled(true)
            .focused(false);
        #[cfg(target_os = "windows")]
        {
            builder = builder
                .user_agent(platform::webview::windows::clean_user_agent())
                .initialization_script(platform::webview::WINDOWS_STRIP_EDGE_BRAND_JS);
        }
        builder = builder
            .on_navigation(move |target_url| {
                if target_url.scheme() == "file"
                    && let Ok(local_path) = target_url.to_file_path()
                {
                    let (committed, intended) = {
                        let state = app_nav.state::<ShellState>();
                        let browser = state.browser.lock().expect("shell state lock poisoned");
                        browser
                            .windows
                            .get(&win_nav)
                            .map(|inner| {
                                let committed = inner
                                    .snapshot
                                    .tabs
                                    .iter()
                                    .find(|t| t.id == id)
                                    .and_then(|tab| tab.committed_url.clone());
                                let intended = if inner.snapshot.active_tab == id {
                                    Some(inner.snapshot.navigation.url.clone())
                                } else {
                                    inner.background_navigation.get(&id).map(|n| n.url.clone())
                                };
                                (committed, intended)
                            })
                            .unwrap_or((None, None))
                    };
                    if should_intercept_dropped_file_navigation(
                        target_url,
                        initial_file_url.as_ref(),
                        committed.as_deref(),
                        intended.as_deref(),
                    ) {
                        let app_h = app_nav.clone();
                        let win_l = win_nav.clone();
                        tauri::async_runtime::spawn_blocking(move || {
                            let _ = open_dropped_local_files(&app_h, &win_l, vec![local_path]);
                        });
                        return false;
                    }
                }
                if is_allowed_external_app_uri(target_url) {
                    let _ = handoff_external_app_uri(target_url.as_str());
                    return false;
                }
                #[cfg(target_os = "windows")]
                if matches!(target_url.scheme(), "http" | "https") {
                    let level =
                        sync_windows_tab_shields_fast_state(&app_nav, id, target_url.as_str());
                    let app_s = app_nav.clone();
                    let label = content_label(id);
                    tauri::async_runtime::spawn(async move {
                        if let Some(view) = app_s.get_webview(&label) {
                            platform::webview::windows::sync_shields_script(&view, &label, level);
                        }
                    });
                }
                is_allowed_content_navigation(target_url)
            })
            .on_page_load(move |webview, payload| {
                let page_url = payload.url().clone();
                let url_str = page_url.to_string();
                let app_h = app_load.clone();
                let win_l = win_load.clone();
                match payload.event() {
                    PageLoadEvent::Started => {
                        let url_copy = url_str.clone();
                        tauri::async_runtime::spawn(async move {
                            clear_pending_permission_prompts_for_tab(&app_h, &win_l, id);
                            {
                                let state = app_h.state::<ShellState>();
                                let mut browser =
                                    state.browser.lock().expect("shell state lock poisoned");
                                if let Some(inner) = browser.windows.get_mut(&win_l)
                                    && let Some(stats) = inner.tab_shields.get_mut(&id)
                                {
                                    stats.reset();
                                }
                            }
                            update_tab_navigation(&app_h, &win_l, id, |nav| {
                                nav.url = url_copy.clone();
                                nav.is_loading = true;
                                nav.load_progress = 0.25;
                                nav.security = classify_url_security(&url_copy);
                                nav.error_summary = None;
                            });
                        });
                    }
                    PageLoadEvent::Finished => {
                        #[cfg(target_os = "windows")]
                        platform::webview::windows::sync_back_forward_state(
                            &app_load, &win_load, id, &webview,
                        );
                        #[cfg(target_os = "macos")]
                        platform::webview::macos::sync_back_forward_state(
                            &app_load, &win_load, id, &webview,
                        );
                        let url_copy = url_str.clone();
                        tauri::async_runtime::spawn(async move {
                            {
                                let state = app_h.state::<ShellState>();
                                let mut browser =
                                    state.browser.lock().expect("shell state lock poisoned");
                                if let Some(inner) = browser.windows.get_mut(&win_l)
                                    && let Some(tab) =
                                        inner.snapshot.tabs.iter_mut().find(|t| t.id == id)
                                {
                                    tab.committed_url = Some(url_copy.clone());
                                }
                            }
                            update_tab_navigation(&app_h, &win_l, id, |nav| {
                                nav.url = url_copy.clone();
                                nav.is_loading = false;
                                nav.load_progress = 1.0;
                                nav.security = classify_url_security(&url_copy);
                                nav.error_summary = None;
                            });
                            #[cfg(target_os = "windows")]
                            {
                                let is_hidden = {
                                    let state = app_h.state::<ShellState>();
                                    let browser =
                                        state.browser.lock().expect("shell state lock poisoned");
                                    browser.windows.get(&win_l).is_some_and(|inner| {
                                        inner.snapshot.active_tab != id
                                            && !inner
                                                .snapshot
                                                .visible_split()
                                                .is_some_and(|pair| pair.contains(id))
                                    })
                                };
                                if is_hidden {
                                    schedule_windows_tab_idle_trim(&app_h, &win_l, id);
                                }
                            }
                            if matches!(page_url.scheme(), "http" | "https") {
                                let origin = page_url.origin().ascii_serialization();
                                let page_url_s = page_url.to_string();
                                let app_fav = app_h.clone();
                                let win_fav = win_l.clone();
                                static ORIGIN_FAVICON_CACHE: OnceLock<
                                    Mutex<HashMap<String, Option<String>>>,
                                > = OnceLock::new();
                                let cache =
                                    ORIGIN_FAVICON_CACHE.get_or_init(|| Mutex::new(HashMap::new()));
                                let cached =
                                    cache.lock().ok().and_then(|map| map.get(&origin).cloned());
                                if let Some(hit) = cached {
                                    if let Some(data_url) = hit {
                                        update_tab_favicon(&app_fav, &win_fav, id, Some(data_url));
                                    }
                                } else {
                                    tauri::async_runtime::spawn_blocking(move || {
                                        let fetched = fetch_high_res_site_icon_data_url(
                                            &origin,
                                            &page_url_s,
                                            &[],
                                        );
                                        if let Ok(mut map) = cache.lock() {
                                            if map.len() >= 256 {
                                                map.clear();
                                            }
                                            map.insert(origin, fetched.clone());
                                        }
                                        if let Some(data_url) = fetched {
                                            update_tab_favicon(
                                                &app_fav,
                                                &win_fav,
                                                id,
                                                Some(data_url),
                                            );
                                        }
                                    });
                                }
                            }
                        });
                    }
                }
            })
            .on_document_title_changed(move |_webview, title| {
                let trimmed = title.trim().to_string();
                let app_h = app_title.clone();
                let win_l = win_title.clone();
                tauri::async_runtime::spawn(async move {
                    update_tab_navigation(&app_h, &win_l, id, |nav| {
                        nav.title = trimmed;
                    });
                });
            })
            .on_new_window(move |target_url, features| {
                let raw_url = target_url.as_str();
                let is_blank = raw_url.eq_ignore_ascii_case("about:blank");
                if !is_blank && is_allowed_external_app_uri(&target_url) {
                    let _ = handoff_external_app_uri(target_url.as_str());
                    return NewWindowResponse::Deny;
                }
                if !is_blank && !is_allowed_content_navigation(&target_url) {
                    return NewWindowResponse::Deny;
                }
                let (opener_url, opener_host, shields_enabled, popups_perm, parent_w, parent_h) = {
                    let state = app_new_win.state::<ShellState>();
                    let (opener, pw, ph, shields_on) = {
                        let browser = state.browser.lock().expect("shell state lock poisoned");
                        let (opener, pw, ph) = browser
                            .windows
                            .get(&win_new_win)
                            .map(|inner| {
                                let u = if inner.snapshot.active_tab == id {
                                    inner.snapshot.navigation.url.clone()
                                } else {
                                    inner
                                        .background_navigation
                                        .get(&id)
                                        .map(|n| n.url.clone())
                                        .unwrap_or_default()
                                };
                                (
                                    u,
                                    inner.snapshot.viewport.width.round() as i32,
                                    inner.snapshot.viewport.height.round() as i32,
                                )
                            })
                            .unwrap_or((String::new(), 0, 0));
                        let host = host_from_url(&opener);
                        let cfg = browser.shields.effective_for_host(host.as_deref());
                        (
                            opener,
                            pw,
                            ph,
                            cfg.enabled && cfg.level != shields::BlockingLevel::Off,
                        )
                    };
                    let (host_opt, perms) =
                        site_permissions_for_window_url(&state, &win_new_win, &opener);
                    (opener, host_opt, shields_on, perms.popups, pw, ph)
                };
                if popups_perm != PermissionState::Allow && shields_enabled && !is_blank {
                    let opener_opt = (!opener_url.is_empty()).then_some(opener_url.as_str());
                    if shields::is_ad_redirect_url(raw_url, opener_opt) {
                        #[cfg(target_os = "windows")]
                        {
                            let app_b = app_new_win.clone();
                            let win_b = win_new_win.clone();
                            let dom = host_from_url(raw_url).unwrap_or_else(|| "popup".to_string());
                            tauri::async_runtime::spawn(async move {
                                record_non_linux_tab_shields_block(&app_b, &win_b, id, &dom);
                            });
                        }
                        return NewWindowResponse::Deny;
                    }
                }

                let size = features.size();
                let hints = security::PopupWindowHints {
                    width: size.map(|s| s.width.round() as i32).unwrap_or(0),
                    height: size.map(|s| s.height.round() as i32).unwrap_or(0),
                    parent_width: parent_w,
                    parent_height: parent_h,
                    toolbar_visible: false,
                    menubar_visible: false,
                    locationbar_visible: false,
                    is_link_click: false,
                };
                let is_popup_window =
                    is_blank || security::should_open_as_popup_window(raw_url, hints);
                if is_popup_window && popups_perm == PermissionState::Block {
                    if let Some(host) = opener_host {
                        let state = app_new_win.state::<ShellState>();
                        record_requested_site_permissions(
                            &state,
                            &win_new_win,
                            &host,
                            &[SitePermissionKind::Popups],
                        );
                    }
                    return NewWindowResponse::Deny;
                }
                // Preserve `window.opener` and WebView2/WKWebView profile/cookies for OAuth,
                // sign-in, payment, and compact JS popups (e.g. Google Meet/Teams/Claude OAuth)
                // so auth completes and auto-closes cleanly instead of opening a blank tab.
                if is_popup_window {
                    return NewWindowResponse::Allow;
                }

                let app_h = app_new_win.clone();
                let win_l = win_new_win.clone();
                tauri::async_runtime::spawn_blocking(move || {
                    let state = app_h.state::<ShellState>();
                    if let Ok(new_tab_id) =
                        open_url_in_background_tab(&app_h, &state, &win_l, target_url, true)
                    {
                        let _ = activate_tab(&app_h, &state, &win_l, new_tab_id);
                    }
                });
                NewWindowResponse::Deny
            })
            .on_download(move |_webview, event| match event {
                DownloadEvent::Requested { url, destination } => {
                    let state = app_dl.state::<ShellState>();
                    let Ok(profile_id) = state.profile_for(&win_dl) else {
                        return false;
                    };
                    let raw_name = destination
                        .file_name()
                        .and_then(|n| n.to_str())
                        .filter(|n| !n.is_empty())
                        .map(str::to_string)
                        .unwrap_or_else(|| {
                            url.path_segments()
                                .and_then(|mut segs| segs.next_back())
                                .filter(|s| !s.is_empty())
                                .unwrap_or("download")
                                .to_string()
                        });
                    let base_dir = {
                        let browser = state.browser.lock().expect("shell state lock poisoned");
                        browser
                            .preferences_for(&win_dl)
                            .resolved_download_dir(default_downloads_dir())
                    }
                    .or_else(default_downloads_dir)
                    .unwrap_or_else(std::env::temp_dir);
                    let _ = fs::create_dir_all(&base_dir);
                    let mut candidate = base_dir.join(&raw_name);
                    if candidate.exists() {
                        let stem = candidate
                            .file_stem()
                            .and_then(|s| s.to_str())
                            .unwrap_or("download")
                            .to_string();
                        let ext = candidate
                            .extension()
                            .and_then(|e| e.to_str())
                            .map(|e| format!(".{e}"))
                            .unwrap_or_default();
                        for idx in 1..1000u32 {
                            let next = base_dir.join(format!("{stem} ({idx}){ext}"));
                            if !next.exists() {
                                candidate = next;
                                break;
                            }
                        }
                    }
                    *destination = candidate.clone();
                    let dest_str = candidate.to_string_lossy().to_string();
                    let url_str = url.to_string();
                    let filename = candidate
                        .file_name()
                        .and_then(|n| n.to_str())
                        .unwrap_or("download")
                        .to_string();
                    let dl_id = {
                        let mut browser = state.browser.lock().expect("shell state lock poisoned");
                        browser.edit_downloads(profile_id, Some(&state.downloads_path), |store| {
                            store.start_download(filename, url_str.clone(), Some(dest_str), None)
                        })
                    };
                    if let Some(dl_id) = dl_id
                        && let Ok(mut map) = active_dl_map.lock()
                    {
                        map.insert(url_str, (dl_id, candidate));
                    }
                    let app_h = app_dl.clone();
                    let win_l = win_dl.clone();
                    let reveal_controls = dl_id.is_some();
                    tauri::async_runtime::spawn(async move {
                        let st = app_h.state::<ShellState>();
                        let _ =
                            sync_shared_mutation_and_broadcast(&app_h, &st, &win_l, |browser| {
                                if reveal_controls
                                    && let Some(inner) = browser.windows.get_mut(&win_l)
                                {
                                    reveal_browser_controls_for_download(inner, true);
                                }
                            });
                    });
                    true
                }
                DownloadEvent::Finished { url, path, success } => {
                    let url_str = url.to_string();
                    let tracked = active_dl_map
                        .lock()
                        .ok()
                        .and_then(|mut map| map.remove(&url_str));
                    if let Some((dl_id, tracked_path)) = tracked {
                        let app_h = app_dl.clone();
                        let win_l = win_dl.clone();
                        let final_path = path.unwrap_or(tracked_path);
                        tauri::async_runtime::spawn(async move {
                            let st = app_h.state::<ShellState>();
                            if let Ok(profile_id) = st.profile_for(&win_l) {
                                let _ = sync_shared_mutation_and_broadcast(
                                    &app_h,
                                    &st,
                                    &win_l,
                                    |browser| {
                                        let completed = browser
                                            .edit_downloads(
                                                profile_id,
                                                Some(&st.downloads_path),
                                                |store| {
                                                    if success {
                                                        let transitioned =
                                                            store.mark_completed(dl_id);
                                                        store.set_file_exists(
                                                            dl_id,
                                                            final_path.is_file(),
                                                        );
                                                        transitioned
                                                    } else {
                                                        store.mark_failed(
                                                            dl_id,
                                                            "Download failed".to_string(),
                                                        );
                                                        false
                                                    }
                                                },
                                            )
                                            .unwrap_or(false);
                                        if completed
                                            && let Some(inner) = browser.windows.get_mut(&win_l)
                                        {
                                            reveal_browser_controls_for_download(inner, false);
                                        }
                                    },
                                );
                            }
                        });
                    }
                    true
                }
                _ => true,
            });

        #[cfg(target_os = "macos")]
        {
            builder = builder
                .accept_first_mouse(true)
                .user_agent(platform::webview::MACOS_SAFARI_USER_AGENT);
        }

        let chrome_scale = {
            let state = app.state::<ShellState>();
            let browser = state.browser.lock().expect("shell state lock poisoned");
            browser
                .windows
                .get(win)
                .map(|inner| inner.chrome_scale)
                .unwrap_or(1.0)
        };
        let win_bounds = platform::webview::scale_rect_for_window(bounds, chrome_scale);
        let view = window
            .add_child(
                builder,
                LogicalPosition::new(win_bounds.x, win_bounds.y),
                LogicalSize::new(win_bounds.width, win_bounds.height),
            )
            .map_err(|error| format!("failed to create tab: {error}"))?;

        #[cfg(target_os = "windows")]
        {
            platform::webview::windows::attach_content_hooks(app, win, id, &view);
            sync_windows_tab_shields_script(app, id, url.as_str(), &view);
        }
        #[cfg(target_os = "macos")]
        {
            platform::webview::macos::configure_content_webview(app, win, id, &view);
        }

        tab_actions::apply_tab_mute(app, win, id, Some(url.as_str()));

        clear_non_linux_window_layer_cache(win);
        if !show_now {
            let _ = view.hide();
            #[cfg(target_os = "windows")]
            schedule_windows_tab_idle_trim(app, win, id);
        } else {
            sync_non_linux_layers(app, win);
            let should_focus_content =
                app.state::<ShellState>()
                    .snapshot_for(win)
                    .is_none_or(|snap| {
                        !snap.active_page.is_internal()
                            && !has_dismissable_floating_tools(&snap)
                            && snap.active_overlay.is_none()
                            && snap.tab_ui.is_none()
                    });
            if should_focus_content {
                let _ = view.set_focus();
            }
        }
        Ok(())
    }
}

/// Creating a new tab is instantaneous and allocates ZERO WebKitWebView/process until navigation.
fn create_tab_with_page(state: &ShellState, win: &str, page: ShellPage) -> Result<u64, String> {
    let mut browser = state.browser.lock().expect("shell state lock poisoned");
    let id = browser.next_tab_id;
    browser.next_tab_id += 1;
    let inner = browser
        .windows
        .get_mut(win)
        .ok_or("window is unavailable")?;
    let (title, url) = match &page {
        ShellPage::NewTab => ("New tab".to_string(), String::new()),
        ShellPage::Downloads => ("Downloads".to_string(), "nimble://downloads".to_string()),
        ShellPage::History => ("History".to_string(), "nimble://history".to_string()),
        ShellPage::Settings => ("Settings".to_string(), "nimble://settings".to_string()),
        ShellPage::PrivacyPolicy => (
            "Privacy Policy".to_string(),
            "nimble://privacy-policy".to_string(),
        ),
        ShellPage::LegalTerms => (
            "Legal Terms".to_string(),
            "nimble://legal-terms".to_string(),
        ),
        ShellPage::PdfViewer { filename, path, .. } => (filename.clone(), path.clone()),
        ShellPage::Web => ("New tab".to_string(), String::new()),
    };
    let page_kind = page.kind_str().to_string();
    let mut nav = new_tab_navigation();
    nav.title = title.clone();
    nav.url = url.clone();
    inner.background_navigation.insert(id, nav);
    inner.tab_pages.insert(id, page);
    inner.tab_last_active.insert(id, Instant::now());
    inner.snapshot.tabs.push(TabSummary {
        pinned: false,
        muted: false,
        site_muted: false,
        committed_url: None,
        id,
        title,
        url,
        page_kind,
        favicon_data_url: None,
        is_loading: false,
        is_unloaded: false,
    });
    Ok(id)
}

fn create_tab(state: &ShellState, win: &str) -> Result<u64, String> {
    create_tab_with_page(state, win, ShellPage::NewTab)
}

fn persisted_tab_from_inner(inner: &ShellInner, id: u64) -> PersistedTab {
    let page = tab_page_for(inner, id);
    let nav = if inner.snapshot.active_tab == id {
        Some(&inner.snapshot.navigation)
    } else {
        inner.background_navigation.get(&id)
    };
    let favicon_data_url = inner.tab_favicons.get(&id).cloned();
    let mut persisted = match page {
        ShellPage::NewTab => PersistedTab {
            pinned: false,
            muted: false,
            title: "New tab".to_string(),
            url: String::new(),
            page_kind: "new-tab".to_string(),
            pdf_path: None,
            favicon_data_url: None,
        },
        ShellPage::Downloads => PersistedTab {
            pinned: false,
            muted: false,
            title: "Downloads".to_string(),
            url: String::new(),
            page_kind: "downloads".to_string(),
            pdf_path: None,
            favicon_data_url: None,
        },
        ShellPage::History => PersistedTab {
            pinned: false,
            muted: false,
            title: "History".to_string(),
            url: String::new(),
            page_kind: "history".to_string(),
            pdf_path: None,
            favicon_data_url: None,
        },
        ShellPage::Settings => PersistedTab {
            pinned: false,
            muted: false,
            title: "Settings".to_string(),
            url: String::new(),
            page_kind: "settings".to_string(),
            pdf_path: None,
            favicon_data_url: None,
        },
        ShellPage::PrivacyPolicy => PersistedTab {
            pinned: false,
            muted: false,
            title: "Privacy Policy".to_string(),
            url: String::new(),
            page_kind: "privacy-policy".to_string(),
            pdf_path: None,
            favicon_data_url: None,
        },
        ShellPage::LegalTerms => PersistedTab {
            pinned: false,
            muted: false,
            title: "Legal Terms".to_string(),
            url: String::new(),
            page_kind: "legal-terms".to_string(),
            pdf_path: None,
            favicon_data_url: None,
        },
        ShellPage::PdfViewer { path, filename, .. } => PersistedTab {
            pinned: false,
            muted: false,
            title: filename,
            url: String::new(),
            page_kind: "pdf-viewer".to_string(),
            pdf_path: Some(path),
            favicon_data_url: None,
        },
        ShellPage::Web => {
            let url = inner
                .pending_restore_urls
                .get(&id)
                .map(|u| u.to_string())
                .or_else(|| nav.map(|n| n.url.clone()))
                .unwrap_or_default();
            let title = nav
                .map(|n| n.title.clone())
                .filter(|t| !t.trim().is_empty())
                .unwrap_or_else(|| {
                    inner
                        .snapshot
                        .tabs
                        .iter()
                        .find(|t| t.id == id)
                        .map(|t| t.title.clone())
                        .unwrap_or_else(|| url.clone())
                });
            PersistedTab {
                pinned: false,
                muted: false,
                title,
                url,
                page_kind: "web".to_string(),
                pdf_path: None,
                favicon_data_url,
            }
        }
    };
    if let Some(tab) = inner.snapshot.tabs.iter().find(|tab| tab.id == id) {
        persisted.pinned = tab.pinned;
        persisted.muted = tab.muted;
    }
    persisted
}

fn build_persisted_session(inner: &ShellInner) -> PersistedSession {
    let active_index = inner
        .snapshot
        .tabs
        .iter()
        .position(|tab| tab.id == inner.snapshot.active_tab)
        .unwrap_or(0);
    let tabs = inner
        .snapshot
        .tabs
        .iter()
        .map(|tab| persisted_tab_from_inner(inner, tab.id))
        .collect();
    PersistedSession::new(tabs, active_index)
}

fn persist_regular_window_session(state: &ShellState, win: &str) {
    if !state.persist_session || state.profile_for(win) != Ok(None) {
        return;
    }
    let store = {
        let mut browser = state.browser.lock().expect("shell state lock poisoned");
        let main_session = browser
            .windows
            .get(MAIN_WINDOW_LABEL)
            .filter(|inner| inner.sync_with_workspace)
            .map(build_persisted_session);
        if let Some(session) = main_session {
            browser
                .workspace_store
                .sync_live_tabs(session.tabs, session.active_index);
        }
        browser.workspace_store.clone()
    };
    let path = state.session_path.clone();
    // Write asynchronously on a single serialized background queue so tab open/close/navigation
    // never blocks the UI or IPC worker threads on disk I/O across any OS.
    static PENDING_WRITE: OnceLock<Mutex<Option<(WorkspaceStore, PathBuf)>>> = OnceLock::new();
    let slot = PENDING_WRITE.get_or_init(|| Mutex::new(None));
    let should_spawn = {
        let mut guard = slot.lock().expect("session save slot lock poisoned");
        let was_empty = guard.is_none();
        *guard = Some((store, path));
        was_empty
    };
    if should_spawn {
        tauri::async_runtime::spawn_blocking(move || {
            std::thread::sleep(Duration::from_millis(250));
            while let Some((next_store, next_path)) =
                slot.lock().expect("session save slot lock poisoned").take()
            {
                let _ = next_store.save_to_path(&next_path);
            }
        });
    }
}

fn persist_session_if_enabled(state: &ShellState) {
    if !state.persist_session {
        return;
    }
    let store = {
        let mut browser = state.browser.lock().expect("shell state lock poisoned");
        let main_session = browser
            .windows
            .get(MAIN_WINDOW_LABEL)
            .filter(|inner| inner.sync_with_workspace)
            .map(build_persisted_session);
        if let Some(session) = main_session {
            browser
                .workspace_store
                .sync_live_tabs(session.tabs, session.active_index);
        }
        browser.workspace_store.clone()
    };
    let _ = store.save_to_path(&state.session_path);
}

#[cfg(target_os = "linux")]
fn schedule_tab_selection_save(app: &AppHandle) {
    use std::cell::Cell;

    thread_local! {
        static SAVE_PENDING: Cell<bool> = const { Cell::new(false) };
    }

    let app_state = app.clone();
    run_on_gtk_main_now(app, move || {
        if SAVE_PENDING.replace(true) {
            return;
        }
        glib::timeout_add_local_once(Duration::from_millis(450), move || {
            SAVE_PENDING.set(false);
            let snapshot_to_save = {
                let state = app_state.state::<ShellState>();
                if !state.persist_session {
                    None
                } else {
                    let browser = state.browser.lock().expect("shell state lock poisoned");
                    let store = browser
                        .windows
                        .get(MAIN_WINDOW_LABEL)
                        .map(|inner| {
                            let mut store = browser.workspace_store.clone();
                            if inner.sync_with_workspace {
                                let live = build_persisted_session(inner);
                                store.sync_live_tabs(live.tabs, live.active_index);
                            }
                            store
                        })
                        .unwrap_or_else(|| browser.workspace_store.clone());
                    Some((store, state.session_path.clone()))
                }
            };
            if let Some((store, path)) = snapshot_to_save {
                std::thread::spawn(move || {
                    let _ = store.save_to_path(&path);
                });
            }
        });
    });
}

#[cfg(not(target_os = "linux"))]
fn schedule_tab_selection_save(app: &AppHandle) {
    use std::sync::atomic::{AtomicBool, Ordering};
    static SAVE_PENDING: AtomicBool = AtomicBool::new(false);
    if SAVE_PENDING.swap(true, Ordering::AcqRel) {
        return;
    }
    let app_h = app.clone();
    tauri::async_runtime::spawn_blocking(move || {
        std::thread::sleep(Duration::from_millis(450));
        SAVE_PENDING.store(false, Ordering::Release);
        let state = app_h.state::<ShellState>();
        persist_session_if_enabled(&state);
    });
}

/// Debounces `history.json` writes onto a blocking worker thread so rapid page loads and
/// dynamic SPA title updates never block the UI thread or thrash the disk.
fn schedule_history_save(app: &AppHandle) {
    use std::sync::atomic::{AtomicBool, Ordering};
    static HISTORY_SAVE_PENDING: AtomicBool = AtomicBool::new(false);
    if HISTORY_SAVE_PENDING.swap(true, Ordering::AcqRel) {
        return;
    }
    let app_h = app.clone();
    tauri::async_runtime::spawn_blocking(move || {
        std::thread::sleep(Duration::from_millis(450));
        HISTORY_SAVE_PENDING.store(false, Ordering::Release);
        let state = app_h.state::<ShellState>();
        let snapshot = {
            let browser = state.browser.lock().expect("shell state lock poisoned");
            browser.history.clone()
        };
        let _ = snapshot.save_to_path(&state.history_path);
    });
}

/// Debounces `quick_sites.json` writes onto a blocking worker thread.
fn schedule_quick_sites_save(app: &AppHandle) {
    use std::sync::atomic::{AtomicBool, Ordering};
    static QS_SAVE_PENDING: AtomicBool = AtomicBool::new(false);
    if QS_SAVE_PENDING.swap(true, Ordering::AcqRel) {
        return;
    }
    let app_h = app.clone();
    tauri::async_runtime::spawn_blocking(move || {
        std::thread::sleep(Duration::from_millis(450));
        QS_SAVE_PENDING.store(false, Ordering::Release);
        let state = app_h.state::<ShellState>();
        let snapshot = {
            let browser = state.browser.lock().expect("shell state lock poisoned");
            browser.quick_sites_store.clone()
        };
        let _ = snapshot.save_to_path(&state.quick_sites_path);
    });
}

#[cfg(not(target_os = "linux"))]
fn resolve_floating_window_size(app: &AppHandle) -> platform::webview::FloatingWindowSize {
    if let Ok(Some(monitor)) = app.primary_monitor() {
        let scale = monitor.scale_factor();
        let safe_scale = if scale.is_finite() && scale > 0.0 {
            scale
        } else {
            1.0
        };
        let work = monitor.work_area();
        let w = work.size.width as f64 / safe_scale;
        let h = work.size.height as f64 / safe_scale;
        return platform::webview::compute_floating_window_size(w, h);
    }
    platform::webview::FloatingWindowSize {
        width: INITIAL_WINDOW_WIDTH,
        height: INITIAL_WINDOW_HEIGHT,
    }
}

#[allow(clippy::too_many_arguments)]
fn collect_tabs_ready_to_sleep(
    active_tab: u64,
    tabs: &[TabSummary],
    tab_pages: &HashMap<u64, ShellPage>,
    navigated_tabs: &HashSet<u64>,
    pending_restore_urls: &HashMap<u64, Url>,
    tab_last_active: &HashMap<u64, Instant>,
    now: Instant,
    timeout: Duration,
) -> Vec<u64> {
    let live_web_count = tabs
        .iter()
        .filter(|tab| {
            navigated_tabs.contains(&tab.id)
                && !pending_restore_urls.contains_key(&tab.id)
                && matches!(tab_pages.get(&tab.id), Some(ShellPage::Web))
        })
        .count();
    let max_to_sleep = live_web_count.saturating_sub(MIN_LIVE_WEB_TABS_BEFORE_SLEEP);
    if max_to_sleep == 0 {
        return Vec::new();
    }

    let mut eligible: Vec<(u64, Instant)> = tabs
        .iter()
        .filter_map(|tab| {
            let id = tab.id;
            if id == active_tab
                || tab.pinned
                || !navigated_tabs.contains(&id)
                || pending_restore_urls.contains_key(&id)
                || !matches!(tab_pages.get(&id), Some(ShellPage::Web))
            {
                return None;
            }
            let last = tab_last_active.get(&id).copied()?;
            if now.saturating_duration_since(last) >= timeout {
                Some((id, last))
            } else {
                None
            }
        })
        .collect();

    // Sleep the oldest excess idle tabs first while keeping the most recent tabs live.
    eligible.sort_by_key(|(_, last)| *last);
    eligible
        .into_iter()
        .take(max_to_sleep)
        .map(|(id, _)| id)
        .collect()
}

#[cfg(target_os = "linux")]
fn sleep_inactive_tabs(app: &AppHandle, state: &ShellState) {
    use webkit2gtk::WebViewExt;

    let win_labels = state.open_window_labels();
    for win in win_labels {
        let candidates: Vec<(u64, Url)> = {
            let browser = state.browser.lock().expect("shell state lock poisoned");
            let prefs = browser.preferences_for(&win);
            if prefs.tab_sleep_minutes == 0 {
                continue;
            }
            let sleep_timeout = Duration::from_secs(u64::from(prefs.tab_sleep_minutes) * 60);
            let exclusions = prefs.sleep_exclusions.clone();
            let Some(inner) = browser.windows.get(&win) else {
                continue;
            };
            let ids = collect_tabs_ready_to_sleep(
                inner.snapshot.active_tab,
                &inner.snapshot.tabs,
                &inner.tab_pages,
                &inner.navigated_tabs,
                &inner.pending_restore_urls,
                &inner.tab_last_active,
                Instant::now(),
                sleep_timeout,
            );
            ids.into_iter()
                .filter(|id| {
                    let playing_audio = CONTENT_LAYERS.with(|cell| {
                        cell.borrow()
                            .get(&win)
                            .and_then(|layer| layer.content_views.get(id))
                            .is_some_and(|wv| wv.is_playing_audio())
                    });
                    !playing_audio
                        && !inner
                            .snapshot
                            .visible_split()
                            .is_some_and(|pair| pair.contains(*id))
                        && !inner.inspector_state.is_some_and(|insp| insp.tab_id == *id)
                })
                .filter_map(|id| {
                    let raw_url = inner
                        .background_navigation
                        .get(&id)
                        .map(|nav| nav.url.as_str())?;
                    let parsed = Url::parse(raw_url).ok()?;
                    if !is_allowed_content_navigation(&parsed) {
                        return None;
                    }
                    if let Some(host) = host_from_url(raw_url)
                        && exclusions.iter().any(|ex| ex == &host)
                    {
                        return None;
                    }
                    Some((id, parsed))
                })
                .collect()
        };

        if candidates.is_empty() {
            continue;
        }

        for (id, _) in &candidates {
            if let Some(view) = app.get_webview(&content_label(*id)) {
                backdrop::detach(app, &win, *id);
                remove_linux_content_tab(app, &win, *id, false);
                let _ = view.close();
            } else {
                backdrop::detach(app, &win, *id);
                remove_linux_content_tab(app, &win, *id, true);
            }
        }

        sync_shell_after_mutation(app, state, &win, |inner| {
            for (id, url) in candidates {
                if inner.snapshot.active_tab == id
                    || !inner.snapshot.tabs.iter().any(|t| t.id == id)
                {
                    continue;
                }
                inner.navigated_tabs.remove(&id);
                inner.pending_restore_urls.insert(id, url);
                if let Some(nav) = inner.background_navigation.get_mut(&id) {
                    nav.is_loading = false;
                    nav.load_progress = 0.0;
                }
            }
        });
        trim_host_allocator();
    }
}

#[cfg(not(target_os = "linux"))]
fn sleep_inactive_tabs(app: &AppHandle, state: &ShellState) {
    let win_labels = state.open_window_labels();
    for win in win_labels {
        let candidates: Vec<(u64, Url)> = {
            let browser = state.browser.lock().expect("shell state lock poisoned");
            let prefs = browser.preferences_for(&win);
            if prefs.tab_sleep_minutes == 0 {
                continue;
            }
            let sleep_timeout = Duration::from_secs(u64::from(prefs.tab_sleep_minutes) * 60);
            let exclusions = prefs.sleep_exclusions.clone();
            let Some(inner) = browser.windows.get(&win) else {
                continue;
            };
            let ids = collect_tabs_ready_to_sleep(
                inner.snapshot.active_tab,
                &inner.snapshot.tabs,
                &inner.tab_pages,
                &inner.navigated_tabs,
                &inner.pending_restore_urls,
                &inner.tab_last_active,
                Instant::now(),
                sleep_timeout,
            );
            ids.into_iter()
                .filter(|id| {
                    !inner
                        .snapshot
                        .visible_split()
                        .is_some_and(|pair| pair.contains(*id))
                        && !inner.inspector_state.is_some_and(|insp| insp.tab_id == *id)
                })
                .filter_map(|id| {
                    let raw_url = inner
                        .background_navigation
                        .get(&id)
                        .map(|nav| nav.url.as_str())?;
                    let parsed = Url::parse(raw_url).ok()?;
                    if !is_allowed_content_navigation(&parsed) {
                        return None;
                    }
                    if let Some(host) = host_from_url(raw_url)
                        && exclusions.iter().any(|ex| ex == &host)
                    {
                        return None;
                    }
                    Some((id, parsed))
                })
                .collect()
        };

        if candidates.is_empty() {
            continue;
        }

        let mut slept = Vec::new();
        for (id, url) in candidates {
            let label = content_label(id);
            if let Some(view) = app.get_webview(&label) {
                #[cfg(target_os = "windows")]
                if platform::webview::windows::is_playing_audio(&view) {
                    continue;
                }
                #[cfg(target_os = "macos")]
                if platform::webview::macos::is_playing_audio(&view) {
                    continue;
                }
                let _ = view.close();
                clear_non_linux_content_caches(app, &label);
            }
            slept.push((id, url));
        }

        if slept.is_empty() {
            continue;
        }
        clear_non_linux_window_layer_cache(&win);
        sync_shell_after_mutation(app, state, &win, |inner| {
            for (id, url) in slept {
                if inner.snapshot.active_tab == id
                    || !inner.snapshot.tabs.iter().any(|t| t.id == id)
                {
                    continue;
                }
                inner.navigated_tabs.remove(&id);
                inner.pending_restore_urls.insert(id, url);
                if let Some(nav) = inner.background_navigation.get_mut(&id) {
                    nav.is_loading = false;
                    nav.load_progress = 0.0;
                }
            }
        });
        trim_host_allocator();
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
enum TearOutAction {
    /// Move the single remaining tab of a secondary window directly into an existing browser window.
    MoveIntoExistingPeer(String),
    /// Open a brand-new regular browser window in the same process.
    OpenNewWindow,
}

fn decide_tear_out_target(
    source_win: &str,
    existing_peer: Option<&str>,
    source_tab_count: usize,
) -> Option<TearOutAction> {
    if source_tab_count > 1 {
        Some(TearOutAction::OpenNewWindow)
    } else if !is_primary_browser_window(source_win) {
        existing_peer.map(|peer| TearOutAction::MoveIntoExistingPeer(peer.to_string()))
    } else {
        None
    }
}

fn cleanup_closed_window(app: &AppHandle, state: &ShellState, win: &str) {
    if is_primary_browser_window(win) {
        persist_session_if_enabled(state);
        #[cfg(target_os = "linux")]
        storage::linux::flush_session_cookies_sync(app);
        let (prefs, shields) = {
            let browser = state.browser.lock().expect("shell state lock poisoned");
            (browser.preferences.clone(), browser.shields.clone())
        };
        let _ = prefs.save_to_path(&state.preferences_path);
        let _ = shields.save_to_path(&state.shields_path);
    }
    let (tab_ids, open_inspector_tab, ended_session, remaining_windows) = {
        let mut browser = state.browser.lock().expect("shell state lock poisoned");
        let Some(inner) = browser.windows.remove(win) else {
            return;
        };
        let ended_session = inner.private_session_id.filter(|id| {
            !browser
                .windows
                .values()
                .any(|other| other.private_session_id == Some(*id))
        });
        if ended_session.is_some() {
            browser.private_session = None;
        }
        (
            inner
                .snapshot
                .tabs
                .into_iter()
                .map(|tab| tab.id)
                .collect::<Vec<_>>(),
            inner.inspector_state.map(|inspector| inspector.tab_id),
            ended_session,
            browser.windows.len(),
        )
    };

    #[cfg(target_os = "linux")]
    let _ = remaining_windows;

    if let Some(insp_tab) = open_inspector_tab {
        close_linux_inspector(app, win, insp_tab);
    }

    for id in tab_ids {
        let label = content_label(id);
        #[cfg(not(target_os = "windows"))]
        if let Some(view) = app.get_webview(&label) {
            let _ = view.close();
        }
        #[cfg(target_os = "windows")]
        if remaining_windows > 0
            && let Some(view) = app.get_webview(&label)
        {
            let _ = view.close();
        }
        #[cfg(not(target_os = "linux"))]
        clear_non_linux_content_caches(app, &label);
    }

    #[cfg(not(target_os = "linux"))]
    clear_non_linux_window_layer_cache(win);

    #[cfg(not(target_os = "linux"))]
    if remaining_windows == 0 && app.get_webview_window(ONBOARDING_WINDOW_LABEL).is_none() {
        tauri_plugin_single_instance::destroy(app);
        app.exit(0);
        // Safety watchdog: if WebView2 COM child teardown stalls on Windows, never leave a
        // headless zombie `nimble.exe` behind that blocks relaunching the browser.
        let _ = std::thread::Builder::new()
            .name("nimble-exit-watchdog".into())
            .spawn(|| {
                std::thread::sleep(Duration::from_millis(1200));
                std::process::exit(0);
            });
    }

    #[cfg(target_os = "linux")]
    {
        backdrop::detach_window(app, win);
        remove_linux_window_layer(app, win);
        if let Some(id) = ended_session {
            let _ = app.run_on_main_thread(move || private::release_context(id));
        }
    }
}

fn attach_browser_window_chrome(
    app: &AppHandle,
    win: &str,
    window: &tauri::Window,
    initial_viewport: ViewportMetrics,
    side: Option<DetachSide>,
    show_immediately: bool,
) -> Result<Webview, String> {
    if let Some(icon) = app.default_window_icon() {
        let _ = window.set_icon(icon.clone());
    }

    if cfg!(target_os = "linux")
        && let Some(side) = side
    {
        apply_window_side_placement(window, side);
    }

    #[cfg(target_os = "linux")]
    {
        attach_window_shortcuts(app, win, window);
    }

    let topbar_label = topbar_label_for_window(win);
    #[cfg(not(target_os = "linux"))]
    let topbar_builder = {
        let profile_dir = app.state::<ShellState>().profile_dir.clone();
        #[allow(unused_mut)]
        let mut builder = WebviewBuilder::new(&topbar_label, WebviewUrl::App("index.html".into()))
            .data_directory(profile_dir)
            .transparent(true)
            .enable_clipboard_access()
            .zoom_hotkeys_enabled(false)
            .on_navigation(|url| is_allowed_shell_navigation(url, cfg!(debug_assertions)));
        #[cfg(target_os = "macos")]
        {
            builder = builder.accept_first_mouse(true);
        }
        builder
    };
    #[cfg(target_os = "linux")]
    let topbar_builder = WebviewBuilder::new(&topbar_label, WebviewUrl::App("index.html".into()))
        .transparent(true)
        .enable_clipboard_access()
        .disable_drag_drop_handler()
        .on_navigation(|url| is_allowed_shell_navigation(url, cfg!(debug_assertions)));

    #[cfg(not(target_os = "linux"))]
    let initial_chrome_scale = resolve_windows_chrome_scale(window);
    #[cfg(target_os = "linux")]
    let initial_chrome_scale = 1.0;

    let chrome_surface = {
        let state = app.state::<ShellState>();
        let raw = state
            .snapshot_for(win)
            .map(|s| chrome_surface_bounds(&s))
            .unwrap_or(LogicalRect {
                x: 0.0,
                y: 0.0,
                width: initial_viewport.width,
                height: initial_viewport.height,
            });
        #[cfg(not(target_os = "linux"))]
        {
            platform::webview::scale_rect_for_window(raw, initial_chrome_scale)
        }
        #[cfg(target_os = "linux")]
        {
            let _ = initial_chrome_scale;
            raw
        }
    };

    let topbar = window
        .add_child(
            topbar_builder,
            LogicalPosition::new(chrome_surface.x, chrome_surface.y),
            LogicalSize::new(chrome_surface.width, chrome_surface.height),
        )
        .map_err(|err| format!("failed to attach shell webview `{topbar_label}`: {err}"))?;

    #[cfg(target_os = "windows")]
    {
        if (initial_chrome_scale - 1.0).abs() > 0.0001 {
            let _ = topbar.set_zoom(initial_chrome_scale);
        }
    }

    #[cfg(not(target_os = "linux"))]
    {
        let app_drop = app.clone();
        let win_drop = win.to_string();
        let topbar_target = topbar_label.clone();
        let should_accept_drop_at = move |position: tauri::PhysicalPosition<f64>| -> bool {
            let state = app_drop.state::<ShellState>();
            let (snapshot, suggestions_open, chrome_scale) = {
                let browser = state.browser.lock().expect("shell state lock poisoned");
                let Some(inner) = browser.windows.get(&win_drop) else {
                    return true;
                };
                (
                    inner.snapshot.clone(),
                    inner.suggestions_open,
                    inner.chrome_scale,
                )
            };
            let window_scale = app_drop
                .get_window(&win_drop)
                .and_then(|w| w.scale_factor().ok())
                .filter(|s| s.is_finite() && *s > 0.0)
                .unwrap_or(snapshot.viewport.scale_factor.max(1.0));
            let safe_chrome_scale = if chrome_scale.is_finite() && chrome_scale > 0.0 {
                chrome_scale
            } else {
                1.0
            };
            let chrome_bounds = platform::webview::non_linux_chrome_bounds(
                &snapshot,
                suggestions_open,
                cfg!(target_os = "windows"),
            );
            let denom = window_scale * safe_chrome_scale;
            let css_x = position.x / denom + chrome_bounds.x;
            let css_y = position.y / denom + chrome_bounds.y;
            tab_drag::should_topbar_accept_file_drop(&snapshot, css_x, css_y)
        };
        let app_drop_ev = app.clone();
        let win_drop_ev = win.to_string();
        topbar.on_webview_event(move |event| {
            if let tauri::WebviewEvent::DragDrop(drag_event) = event {
                match drag_event {
                    tauri::DragDropEvent::Enter { position, .. }
                    | tauri::DragDropEvent::Over { position } => {
                        let accept = should_accept_drop_at(*position);
                        if !accept {
                            // If a dismissable floating toolbar is open over a live webpage
                            // (e.g. macOS/Windows floating mode), lower it immediately so the
                            // webpage's native HTML5 dropzone receives the file drop.
                            let should_dismiss = app_drop_ev
                                .state::<ShellState>()
                                .snapshot_for(&win_drop_ev)
                                .is_some_and(|snap| has_dismissable_floating_tools(&snap));
                            if should_dismiss {
                                let app_d = app_drop_ev.clone();
                                let win_d = win_drop_ev.clone();
                                tauri::async_runtime::spawn(async move {
                                    let state = app_d.state::<ShellState>();
                                    let _ = sync_shell_after_mutation(
                                        &app_d,
                                        &state,
                                        &win_d,
                                        |inner| {
                                            inner.tools_requested = false;
                                            inner.snapshot.active_overlay = None;
                                            inner.suggestions_open = false;
                                        },
                                    );
                                });
                            }
                        }
                        let _ = app_drop_ev.emit_to(
                            &topbar_target,
                            "shell:file-drop-preview",
                            tab_drag::FileDropPreviewEvent { active: accept },
                        );
                    }
                    tauri::DragDropEvent::Leave => {
                        let _ = app_drop_ev.emit_to(
                            &topbar_target,
                            "shell:file-drop-preview",
                            tab_drag::FileDropPreviewEvent { active: false },
                        );
                    }
                    tauri::DragDropEvent::Drop { paths, position } => {
                        let _ = app_drop_ev.emit_to(
                            &topbar_target,
                            "shell:file-drop-preview",
                            tab_drag::FileDropPreviewEvent { active: false },
                        );
                        if !should_accept_drop_at(*position) {
                            return;
                        }
                        let app_h = app_drop_ev.clone();
                        let win_l = win_drop_ev.clone();
                        let dropped = paths.clone();
                        tauri::async_runtime::spawn_blocking(move || {
                            let _ = open_dropped_local_files(&app_h, &win_l, dropped);
                        });
                    }
                    _ => {}
                }
            }
        });
    }

    #[cfg(target_os = "linux")]
    {
        init_linux_shell_layers(app, win, &topbar, initial_viewport);
        observe_linux_window_allocation(app, win, window);
    }

    #[cfg(not(target_os = "linux"))]
    let window_for_events = window.clone();
    let app_handle_for_events = app.clone();
    let win_for_events = win.to_string();
    window.on_window_event(move |event| {
        if let WindowEvent::CloseRequested { api, .. } = event {
            let state = app_handle_for_events.state::<ShellState>();
            let prompt_needed = {
                let mut browser = state.browser.lock().expect("shell state lock poisoned");
                if let Some(inner) = browser.windows.get_mut(&win_for_events)
                    && inner.pending_close_prompt.is_some()
                    && !inner.close_confirmed
                {
                    // A close confirmation prompt is already pending (or shell-topbar is frozen):
                    // treat a repeat desktop close request as an explicit force-close.
                    inner.pending_close_prompt = None;
                    inner.close_confirmed = true;
                }
                if let Some(inner) = browser.windows.get(&win_for_events) {
                    if inner.close_confirmed {
                        None
                    } else {
                        let tab_count = inner.snapshot.tabs.len();
                        let is_private = inner.private_session_id.is_some();
                        let has_non_empty_tab =
                            inner.snapshot.tabs.iter().any(|t| t.page_kind != "new-tab");
                        let regular_windows = browser
                            .windows
                            .values()
                            .filter(|w| w.private_session_id.is_none())
                            .count();
                        let active_downloads = if !is_private && regular_windows <= 1 {
                            browser
                                .downloads
                                .items()
                                .iter()
                                .filter(|d| d.status == downloads::DownloadStatus::InProgress)
                                .count()
                        } else if is_private {
                            browser
                                .private_session
                                .as_ref()
                                .map(|s| {
                                    s.downloads
                                        .items()
                                        .iter()
                                        .filter(|d| {
                                            d.status == downloads::DownloadStatus::InProgress
                                        })
                                        .count()
                                })
                                .unwrap_or(0)
                        } else {
                            0
                        };
                        let prefs = browser.preferences_for(&win_for_events);
                        let should_confirm = active_downloads > 0
                            || (is_private && (tab_count > 1 || has_non_empty_tab))
                            || (prefs.confirm_close_multiple_tabs && tab_count > 1);
                        if should_confirm {
                            Some(CloseWindowPrompt {
                                tab_count,
                                active_downloads,
                                is_private,
                                restores_session: !is_private
                                    && matches!(
                                        prefs.startup,
                                        preferences::StartupPreference::RestoreSession
                                    ),
                                can_disable_prompt: !is_private && active_downloads == 0,
                            })
                        } else {
                            None
                        }
                    }
                } else {
                    None
                }
            };

            if let Some(prompt) = prompt_needed {
                api.prevent_close();
                let app_h = app_handle_for_events.clone();
                let w = win_for_events.clone();
                tauri::async_runtime::spawn(async move {
                    let st = app_h.state::<ShellState>();
                    let _ = sync_shell_after_mutation(&app_h, &st, &w, |inner| {
                        inner.pending_close_prompt = Some(prompt);
                    });
                    if let Some(topbar) = app_h.get_webview(&topbar_label_for_window(&w)) {
                        let _ = topbar.set_focus();
                    }
                });
                return;
            }

            if is_primary_browser_window(&win_for_events) {
                persist_session_if_enabled(&state);
                #[cfg(target_os = "linux")]
                storage::linux::flush_session_cookies_sync(&app_handle_for_events);
                let (shields, history, quick_sites) = {
                    let browser = state.browser.lock().expect("shell state lock poisoned");
                    (
                        browser.shields.clone(),
                        browser.history.clone(),
                        browser.quick_sites_store.clone(),
                    )
                };
                let _ = shields.save_to_path(&state.shields_path);
                let _ = history.save_to_path(&state.history_path);
                let _ = quick_sites.save_to_path(&state.quick_sites_path);
            }
            #[cfg(not(target_os = "linux"))]
            {
                let is_last_window = {
                    let browser = state.browser.lock().expect("shell state lock poisoned");
                    browser.windows.len() <= 1
                };
                if is_last_window
                    && app_handle_for_events
                        .get_webview_window(ONBOARDING_WINDOW_LABEL)
                        .is_none()
                {
                    // Release the single-instance lock immediately before WebView2 teardown so
                    // relaunching Nimble right after closing NEVER gets swallowed by a dying process.
                    tauri_plugin_single_instance::destroy(&app_handle_for_events);
                }
            }
            return;
        }
        if matches!(event, WindowEvent::Destroyed) {
            let state = app_handle_for_events.state::<ShellState>();
            cleanup_closed_window(&app_handle_for_events, &state, &win_for_events);
        }
        #[cfg(not(target_os = "linux"))]
        match event {
            WindowEvent::Resized(size) => {
                if size.width == 0 || size.height == 0 {
                    // Minimized on Windows: keep the last non-zero viewport intact
                    // and evaluate offscreen memory reclamation instead of shrinking
                    // webviews to 1x1.
                    schedule_non_linux_visibility_check(&app_handle_for_events);
                    return;
                }
                resume_non_linux_visibility(&app_handle_for_events);
                let scale = window_for_events.scale_factor().unwrap_or(1.0);
                let chrome_scale = resolve_windows_chrome_scale(&window_for_events);
                let changed_scale = {
                    let state = app_handle_for_events.state::<ShellState>();
                    let mut browser = state.browser.lock().expect("shell state lock poisoned");
                    if let Some(inner) = browser.windows.get_mut(&win_for_events) {
                        let diff = (inner.chrome_scale - chrome_scale).abs() > 0.0001;
                        inner.chrome_scale = chrome_scale;
                        diff
                    } else {
                        false
                    }
                };
                if changed_scale
                    && let Some(tb) =
                        app_handle_for_events.get_webview(&topbar_label_for_window(&win_for_events))
                {
                    let _ = tb.set_zoom(chrome_scale);
                }
                update_shell_viewport(
                    &app_handle_for_events,
                    &win_for_events,
                    platform::webview::effective_shell_viewport(
                        size.width,
                        size.height,
                        scale,
                        chrome_scale,
                    ),
                );
            }
            WindowEvent::ScaleFactorChanged {
                scale_factor,
                new_inner_size,
                ..
            } => {
                let chrome_scale = {
                    #[cfg(target_os = "windows")]
                    {
                        let monitor = window_for_events
                            .current_monitor()
                            .ok()
                            .flatten()
                            .or_else(|| window_for_events.primary_monitor().ok().flatten());
                        monitor
                            .map(|mon| {
                                platform::webview::compute_windows_chrome_scale(
                                    mon.size().width,
                                    *scale_factor,
                                )
                            })
                            .unwrap_or(1.0)
                    }
                    #[cfg(not(target_os = "windows"))]
                    {
                        1.0
                    }
                };
                {
                    let state = app_handle_for_events.state::<ShellState>();
                    let mut browser = state.browser.lock().expect("shell state lock poisoned");
                    if let Some(inner) = browser.windows.get_mut(&win_for_events) {
                        inner.chrome_scale = chrome_scale;
                    }
                }
                if let Some(tb) =
                    app_handle_for_events.get_webview(&topbar_label_for_window(&win_for_events))
                {
                    let _ = tb.set_zoom(chrome_scale);
                }
                update_shell_viewport(
                    &app_handle_for_events,
                    &win_for_events,
                    platform::webview::effective_shell_viewport(
                        new_inner_size.width,
                        new_inner_size.height,
                        *scale_factor,
                        chrome_scale,
                    ),
                );
            }
            WindowEvent::Focused(focused) => {
                if *focused {
                    resume_non_linux_visibility(&app_handle_for_events);
                } else {
                    schedule_non_linux_visibility_check(&app_handle_for_events);
                }
            }
            _ => {}
        }
    });

    if let (Ok(size), Ok(scale)) = (window.inner_size(), window.scale_factor()) {
        #[cfg(not(target_os = "linux"))]
        let metrics = platform::webview::effective_shell_viewport(
            size.width,
            size.height,
            scale,
            initial_chrome_scale,
        );
        #[cfg(target_os = "linux")]
        let metrics = physical_to_logical(size.width, size.height, scale);
        let state = app.state::<ShellState>();
        let snapshot = {
            let mut browser = state.browser.lock().expect("shell state lock poisoned");
            if let Some(inner) = browser.windows.get_mut(win) {
                inner.chrome_scale = initial_chrome_scale;
                inner.snapshot.viewport = metrics;
            }
            recompute_window_in_browser(&mut browser, win, &state.home_url).map(|(snap, _)| snap)
        };
        if let Some(snapshot) = snapshot {
            apply_all_bounds(app, win, &snapshot);
        }
    }

    if show_immediately {
        window
            .show()
            .map_err(|err| format!("failed to show window `{win}`: {err}"))?;
        let _ = topbar.set_focus();
    }

    #[cfg(target_os = "linux")]
    {
        // On tiling Wayland compositors (e.g. Hyprland), the initial configure/allocation can
        // land right after `show()`. Re-check allocation after map + settle so neither the
        // chrome nor a restored startup content WebView can stay at INITIAL_WINDOW_WIDTH.
        let sync_from_gtk = |app_h: &AppHandle, win_l: &str| {
            use gtk::prelude::WidgetExt;
            if let Some(w) = app_h.get_window(win_l)
                && let Ok(gtk_win) = w.gtk_window()
            {
                let alloc_w = gtk_win.allocated_width();
                let alloc_h = gtk_win.allocated_height();
                if alloc_w > 1 && alloc_h > 1 {
                    update_shell_viewport(
                        app_h,
                        win_l,
                        ViewportMetrics {
                            width: f64::from(alloc_w),
                            height: f64::from(alloc_h),
                            scale_factor: f64::from(gtk_win.scale_factor().max(1)),
                        },
                    );
                }
            }
        };
        let app_idle = app.clone();
        let win_idle = win.to_string();
        run_on_gtk_main_now(app, move || {
            let app_t1 = app_idle.clone();
            let win_t1 = win_idle.clone();
            glib::idle_add_local_once(move || {
                sync_from_gtk(&app_t1, &win_t1);
            });
            glib::timeout_add_local_once(Duration::from_millis(120), move || {
                sync_from_gtk(&app_idle, &win_idle);
            });
        });
    }

    #[cfg(target_os = "macos")]
    platform::webview::macos::ensure_shortcut_monitor(app);

    #[cfg(target_os = "linux")]
    if let Some(side) = side
        && env::var_os("HYPRLAND_INSTANCE_SIGNATURE").is_some()
    {
        std::thread::spawn(move || {
            std::thread::sleep(Duration::from_millis(140));
            let dir = match side {
                DetachSide::Left => "l",
                DetachSide::Right => "r",
            };
            let _ = Command::new("hyprctl")
                .args(["dispatch", "movewindow", dir])
                .stdin(Stdio::null())
                .stdout(Stdio::null())
                .stderr(Stdio::null())
                .status();
        });
    }

    Ok(topbar)
}

fn open_browser_window(
    app: &AppHandle,
    state: &ShellState,
    payload: TabDragPayload,
    side: Option<DetachSide>,
    session: Option<Vec<u8>>,
    private_mode: bool,
) -> Result<String, String> {
    #[cfg(target_os = "linux")]
    if let Some(side) = side
        && env::var_os("HYPRLAND_INSTANCE_SIGNATURE").is_some()
    {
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

    let (page, target_url) = match payload.page_kind.as_str() {
        "downloads" => (ShellPage::Downloads, None),
        "history" => (ShellPage::History, None),
        "settings" => (ShellPage::Settings, None),
        "privacy-policy" => (ShellPage::PrivacyPolicy, None),
        "legal-terms" => (ShellPage::LegalTerms, None),
        "pdf-viewer" => {
            if let Some(ref path_str) = payload.pdf_path
                && Path::new(path_str).is_file()
                && is_pdf_path(Path::new(path_str))
            {
                let canonical =
                    fs::canonicalize(path_str).unwrap_or_else(|_| PathBuf::from(path_str));
                let filename = canonical
                    .file_name()
                    .and_then(|n| n.to_str())
                    .unwrap_or("Document.pdf")
                    .to_string();
                let page_count = probe_pdf_page_count(&canonical);
                (
                    ShellPage::PdfViewer {
                        path: canonical.to_string_lossy().to_string(),
                        filename,
                        page_count,
                    },
                    None,
                )
            } else {
                (ShellPage::NewTab, None)
            }
        }
        "web" => match Url::parse(&payload.url) {
            Ok(parsed) if is_allowed_content_navigation(&parsed) => (ShellPage::Web, Some(parsed)),
            _ => (ShellPage::NewTab, None),
        },
        _ => (ShellPage::NewTab, None),
    };

    let initial_viewport = if cfg!(target_os = "linux") && side.is_some() {
        ViewportMetrics {
            width: (INITIAL_WINDOW_WIDTH * 0.5).max(MIN_WINDOW_WIDTH),
            height: INITIAL_WINDOW_HEIGHT,
            scale_factor: 1.0,
        }
    } else {
        ViewportMetrics {
            width: INITIAL_WINDOW_WIDTH,
            height: INITIAL_WINDOW_HEIGHT,
            scale_factor: 1.0,
        }
    };

    let (target_win, tab_id, initial_window_title, initial_appearance) = {
        let mut browser = state.browser.lock().expect("shell state lock poisoned");
        let target_win = browser.allocate_window_label();
        let id = browser.next_tab_id;
        browser.next_tab_id += 1;

        let private_session_id = if private_mode {
            let preferences = browser.preferences.clone();
            Some(
                browser
                    .private_session
                    .get_or_insert_with(|| private::PrivateSession::new(id, preferences))
                    .id,
            )
        } else {
            None
        };
        let mut nav = new_tab_navigation();
        nav.search_provider = browser.preferences.search_provider;
        nav.title = match &page {
            ShellPage::NewTab => "New tab".to_string(),
            ShellPage::Downloads => "Downloads".to_string(),
            ShellPage::History => "History".to_string(),
            ShellPage::Settings => "Settings".to_string(),
            ShellPage::PrivacyPolicy => "Privacy Policy".to_string(),
            ShellPage::LegalTerms => "Legal Terms".to_string(),
            ShellPage::PdfViewer { filename, .. } => filename.clone(),
            ShellPage::Web => {
                if payload.title.trim().is_empty() {
                    target_url
                        .as_ref()
                        .and_then(|u| u.host_str())
                        .unwrap_or("New tab")
                        .to_string()
                } else {
                    payload.title.trim().to_string()
                }
            }
        };
        let mut navigated_tabs = HashSet::new();
        if let Some(ref parsed) = target_url {
            nav.url = parsed.to_string();
            nav.is_loading = true;
            nav.load_progress = 0.08;
            nav.security = classify_url_security(parsed.as_str());
            navigated_tabs.insert(id);
        }

        let mut tab_pages = HashMap::new();
        tab_pages.insert(id, page.clone());
        let mut tab_favicons = HashMap::new();
        if let Some(ref fav) = payload.favicon_data_url {
            tab_favicons.insert(id, fav.clone());
        }
        let mut tab_last_active = HashMap::new();
        tab_last_active.insert(id, Instant::now());

        let tab_summary = TabSummary {
            pinned: payload.pinned,
            muted: payload.muted,
            site_muted: false,
            committed_url: target_url.as_ref().map(Url::to_string),
            id,
            title: nav.title.clone(),
            url: nav.url.clone(),
            page_kind: page.kind_str().to_string(),
            favicon_data_url: payload.favicon_data_url.clone(),
            is_loading: target_url.is_some(),
            is_unloaded: false,
        };

        let win_title = match &page {
            ShellPage::NewTab => "Nimble".to_string(),
            ShellPage::Downloads => "Downloads — Nimble".to_string(),
            ShellPage::History => "History — Nimble".to_string(),
            ShellPage::Settings => "Settings — Nimble".to_string(),
            ShellPage::PrivacyPolicy => "Privacy Policy — Nimble".to_string(),
            ShellPage::LegalTerms => "Legal Terms — Nimble".to_string(),
            ShellPage::PdfViewer { filename, .. } => format!("{filename} — Nimble"),
            ShellPage::Web => {
                let t = nav.title.trim();
                if t.is_empty() || t == "New tab" {
                    "Nimble".to_string()
                } else {
                    format!("{t} — Nimble")
                }
            }
        };

        let (preferences, wallpapers) = browser
            .private_session
            .as_ref()
            .filter(|_| private_mode)
            .map_or((&browser.preferences, &browser.wallpapers), |session| {
                (&session.preferences, &session.wallpapers)
            });
        let mut wallpaper_state = WallpaperWindowState::new(&target_win);
        wallpaper_state.initialize_for_active_page(
            id,
            matches!(page, ShellPage::NewTab),
            wallpapers.mode(),
        );
        let initial_wallpaper = wallpaper_state.snapshot(wallpapers);

        let effective_layout = state.effective_browser_layout;
        let initial_docked = effective_layout.is_docked();
        let inner = ShellInner {
            private_session_id,
            tab_drop_slots: Vec::new(),
            snapshot: ShellSnapshot {
                private_mode,
                app_mode: false,
                browser_layout: effective_layout,
                fullscreen: false,
                block_third_party_cookies: false,
                split_view: None,
                inspector: None,
                tab_ui: None,
                revision: 0,
                tools_visible: initial_docked,
                tools_surface_visible: initial_docked,
                active_tab: id,
                is_new_tab: matches!(page, ShellPage::NewTab),
                active_page: page.clone(),
                tabs: vec![tab_summary],
                can_reopen_closed_tab: false,
                closed_tabs: Vec::new(),
                workspaces: Vec::new(),
                active_workspace_id: None,
                quick_sites: Vec::new(),
                pinned_projects: Vec::new(),
                active_overlay: None,
                sidebar_open: false,
                sidebar_surface_visible: false,
                active_popup: None,
                popup_surface_visible: false,
                viewport: initial_viewport,
                topbar_rect: compute_topbar_rect_for_layout(
                    initial_viewport.width,
                    initial_viewport.height,
                    effective_layout,
                    preferences.vertical_tabs,
                    1,
                    initial_docked,
                    false,
                ),
                content_rect: tab_layout::content_rect_for_layout(
                    initial_viewport.width,
                    initial_viewport.height,
                    effective_layout,
                    preferences.vertical_tabs,
                    1,
                    false,
                    false,
                ),
                sidebar_rect: compute_sidebar_rect(initial_viewport.width, initial_viewport.height),
                popup_rect: compute_popup_rect(
                    initial_viewport.width,
                    initial_viewport.height,
                    ActiveOverlay::Menu,
                ),
                navigation: nav,
                find_in_page: FindInPageState::default(),
                active_zoom_percent: DEFAULT_ZOOM_PERCENT,
                preferences: preferences.clone(),
                history: Vec::new(),
                downloads: Vec::new(),
                has_active_download: false,
                aggregate_download_progress: 0.0,
                wallpaper_count: state.wallpaper_count,
                wallpaper: initial_wallpaper,
                qr_dialog: None,
                shields: browser.shields.snapshot_for(None, None),
                site_permissions: Vec::new(),
                permission_prompt: None,
                save_password_prompt: None,
                close_window_prompt: None,
                has_saved_login_for_active_site: false,
                banner_height: 0.0,
            },
            tools_requested: false,
            find_requested: false,
            navigated_tabs,
            tab_pages,
            tab_favicons,
            tab_zooms: HashMap::new(),
            tab_shields: HashMap::new(),
            pending_restore_urls: HashMap::new(),
            tab_last_active,
            closed_tabs: ClosedTabStack::default(),
            background_navigation: HashMap::new(),
            chrome_rects: Vec::new(),
            suggestions_open: false,
            sync_with_workspace: false,
            wallpaper_state,
            qr_dialog_requested: None,
            pending_qr_png: None,
            inspector_state: None,
            pending_permission_prompts: Vec::new(),
            requested_site_permissions: HashMap::new(),
            pending_save_password_prompt: None,
            pending_close_prompt: None,
            close_confirmed: false,
            chrome_scale: 1.0,
            banner_height: 0.0,
        };
        let global_appearance = preferences.appearance;
        browser.windows.insert(target_win.clone(), inner);
        recompute_window_in_browser(&mut browser, &target_win, &state.home_url);
        (
            target_win,
            id,
            private_window_title(win_title, private_mode),
            global_appearance,
        )
    };

    let initial_bg_color = match effective_window_appearance(initial_appearance, private_mode) {
        AppearanceMode::Dark => tauri::window::Color(31, 31, 35, 255),
        AppearanceMode::Light => tauri::window::Color(232, 232, 236, 255),
    };

    #[allow(unused_mut)]
    let mut win_builder = WindowBuilder::new(app, &target_win)
        .title(initial_window_title)
        .min_inner_size(MIN_WINDOW_WIDTH, MIN_WINDOW_HEIGHT)
        .resizable(true)
        .maximizable(true)
        .minimizable(true)
        .closable(true)
        .visible(false)
        .background_color(initial_bg_color);

    #[cfg(target_os = "macos")]
    {
        win_builder = win_builder
            .decorations(true)
            .title_bar_style(tauri::TitleBarStyle::Overlay)
            .hidden_title(true);
    }
    #[cfg(not(target_os = "macos"))]
    {
        win_builder = win_builder.decorations(false);
    }

    #[cfg(target_os = "linux")]
    {
        win_builder = win_builder.inner_size(initial_viewport.width, initial_viewport.height);
    }
    #[cfg(not(target_os = "linux"))]
    {
        let floating = resolve_floating_window_size(app);
        win_builder = win_builder
            .inner_size(floating.width, floating.height)
            .shadow(true)
            .center();
    }

    let window = win_builder.build().map_err(|err| {
        cleanup_closed_window(app, state, &target_win);
        format!("failed to create browser window: {err}")
    })?;

    if let Err(err) =
        attach_browser_window_chrome(app, &target_win, &window, initial_viewport, side, true)
    {
        let _ = window.close();
        cleanup_closed_window(app, state, &target_win);
        return Err(err);
    }
    apply_appearance_to_windows(app, initial_appearance);

    if let Some(url) = target_url {
        let bounds = state
            .snapshot_for(&target_win)
            .map(|s| s.content_rect)
            .unwrap_or_else(|| {
                compute_content_rect(initial_viewport.width, initial_viewport.height)
            });
        if let Err(err) = create_content_with_session(
            app,
            &target_win,
            tab_id,
            url.clone(),
            &state.profile_dir,
            bounds,
            true,
            session,
        ) {
            let _ = window.close();
            cleanup_closed_window(app, state, &target_win);
            return Err(err);
        }
        if let Some(snapshot) = sync_shell_after_mutation(app, state, &target_win, |inner| {
            inner.pending_restore_urls.remove(&tab_id);
            inner.navigated_tabs.insert(tab_id);
            inner.tab_pages.insert(tab_id, ShellPage::Web);
            inner.snapshot.navigation.url = url.to_string();
            inner.snapshot.navigation.is_loading = true;
            inner.snapshot.navigation.load_progress = 0.08;
            inner.snapshot.navigation.security = classify_url_security(url.as_str());
        }) {
            apply_all_bounds(app, &target_win, &snapshot);
        }
    }

    let _ = window.set_focus();
    Ok(target_win)
}

fn new_window_payload(url: Option<Url>) -> TabDragPayload {
    let title = url
        .as_ref()
        .and_then(|url| url.host_str())
        .unwrap_or("New tab")
        .to_string();
    TabDragPayload {
        pinned: false,
        muted: false,
        source_pid: std::process::id(),
        source_window: MAIN_WINDOW_LABEL.to_string(),
        tab_id: 0,
        title,
        page_kind: if url.is_some() { "web" } else { "new-tab" }.to_string(),
        url: url.map(|url| url.to_string()).unwrap_or_default(),
        pdf_path: None,
        favicon_data_url: None,
    }
}

fn open_link_in_window(
    app: &AppHandle,
    source: &str,
    url: Url,
    private: bool,
) -> Result<String, String> {
    let state = app.state::<ShellState>();
    let source_profile = state.profile_for(source)?;
    if !is_allowed_content_navigation(&url) {
        return Err("unsupported URL".to_string());
    }
    open_browser_window(
        app,
        &state,
        new_window_payload(Some(url)),
        None,
        None,
        private || source_profile.is_some(),
    )
}

fn next_tab_insert_index_after_active(tabs: &[TabSummary], active_tab: u64) -> usize {
    let pinned_count = tabs.iter().take_while(|tab| tab.pinned).count();
    tabs.iter()
        .position(|tab| tab.id == active_tab)
        .map(|idx| (idx + 1).max(pinned_count))
        .unwrap_or(tabs.len())
        .min(tabs.len())
}

fn open_url_in_background_tab(
    app: &AppHandle,
    state: &ShellState,
    win: &str,
    parsed: Url,
    insert_after_active: bool,
) -> Result<u64, String> {
    if !is_allowed_content_navigation(&parsed) {
        return Err("unsupported URL".to_string());
    }

    let (tab_id, bounds) = {
        let mut browser = state.browser.lock().expect("shell state lock poisoned");
        let id = browser.next_tab_id;
        browser.next_tab_id += 1;
        let search_provider = browser.preferences_for(win).search_provider;
        let inner = browser
            .windows
            .get_mut(win)
            .ok_or_else(|| "window is unavailable".to_string())?;
        let title = parsed
            .host_str()
            .filter(|h| !h.is_empty())
            .unwrap_or(parsed.as_str())
            .to_string();
        let mut nav = new_tab_navigation();
        nav.url = parsed.to_string();
        nav.title = title.clone();
        nav.is_loading = true;
        nav.load_progress = 0.08;
        nav.security = classify_url_security(parsed.as_str());
        nav.search_provider = search_provider;

        inner.background_navigation.insert(id, nav);
        inner.navigated_tabs.insert(id);
        inner.tab_pages.insert(id, ShellPage::Web);
        inner.tab_last_active.insert(id, Instant::now());
        let summary = TabSummary {
            pinned: false,
            muted: false,
            site_muted: false,
            committed_url: None,
            id,
            title,
            url: parsed.to_string(),
            page_kind: "web".to_string(),
            favicon_data_url: None,
            is_loading: true,
            is_unloaded: false,
        };
        if insert_after_active {
            let insert_idx =
                next_tab_insert_index_after_active(&inner.snapshot.tabs, inner.snapshot.active_tab);
            inner.snapshot.tabs.insert(insert_idx, summary);
        } else {
            inner.snapshot.tabs.push(summary);
        }
        (id, inner.snapshot.content_rect)
    };

    if let Err(err) =
        create_content_view(app, win, tab_id, parsed, &state.profile_dir, bounds, false)
    {
        let mut browser = state.browser.lock().expect("shell state lock poisoned");
        if let Some(inner) = browser.windows.get_mut(win) {
            inner.snapshot.tabs.retain(|tab| tab.id != tab_id);
            inner.background_navigation.remove(&tab_id);
            inner.navigated_tabs.remove(&tab_id);
            inner.tab_pages.remove(&tab_id);
            inner.tab_last_active.remove(&tab_id);
        }
        return Err(err);
    }

    let _ = sync_shell_after_mutation(app, state, win, |_| {});
    persist_regular_window_session(state, win);
    Ok(tab_id)
}

fn reorder_tabs(tabs: &mut Vec<TabSummary>, id: u64, to_index: usize) -> bool {
    let Some(from_index) = tabs.iter().position(|tab| tab.id == id) else {
        return false;
    };
    let pinned_count = tabs.iter().take_while(|tab| tab.pinned).count();
    let clamped = if tabs[from_index].pinned {
        to_index.min(pinned_count.saturating_sub(1))
    } else {
        to_index.clamp(pinned_count, tabs.len() - 1)
    };
    if from_index == clamped {
        return false;
    }
    let tab = tabs.remove(from_index);
    tabs.insert(clamped, tab);
    true
}

fn activate_tab(
    app: &AppHandle,
    state: &ShellState,
    win: &str,
    id: u64,
) -> Result<ShellSnapshot, String> {
    activate_tab_with_emit(app, state, win, id, true)
}

fn activate_tab_with_emit(
    app: &AppHandle,
    state: &ShellState,
    win: &str,
    id: u64,
    emit_to_topbar: bool,
) -> Result<ShellSnapshot, String> {
    tab_actions::wake_other_pane(app, state, win, id)?;
    let (previous, bounds, lazy_restore_url) = {
        let mut browser = state.browser.lock().expect("shell state lock poisoned");
        let inner = browser
            .windows
            .get_mut(win)
            .ok_or("window is unavailable")?;
        if inner.snapshot.active_tab == id {
            return Ok(inner.snapshot.clone());
        }
        if !inner.background_navigation.contains_key(&id) {
            return Err("tab is unavailable".to_string());
        }
        let pending_url = inner.pending_restore_urls.get(&id).cloned();
        (
            inner.snapshot.active_tab,
            inner.snapshot.tab_bounds(id),
            pending_url,
        )
    };

    // On Linux, wake sleeping tabs asynchronously AFTER switching active tab state so the
    // tab bar highlight, spinner, and canvas respond on Frame 1 (<2ms) instead of freezing
    // while WebKit spawns a new WebProcess.
    #[cfg(target_os = "linux")]
    let async_wake_url = if let Some(restore_url) = lazy_restore_url {
        let mut browser = state.browser.lock().expect("shell state lock poisoned");
        if let Some(inner) = browser.windows.get_mut(win) {
            inner.pending_restore_urls.remove(&id);
            inner.navigated_tabs.insert(id);
            if let Some(nav) = inner.background_navigation.get_mut(&id) {
                nav.url = restore_url.to_string();
                nav.is_loading = true;
                nav.load_progress = 0.08;
                nav.security = classify_url_security(restore_url.as_str());
                nav.error_summary = None;
            }
        }
        Some(restore_url)
    } else {
        None
    };

    #[cfg(not(target_os = "linux"))]
    if let Some(restore_url) = lazy_restore_url {
        create_content_view(
            app,
            win,
            id,
            restore_url.clone(),
            &state.profile_dir,
            bounds,
            true,
        )?;
        let mut browser = state.browser.lock().expect("shell state lock poisoned");
        if let Some(inner) = browser.windows.get_mut(win) {
            inner.pending_restore_urls.remove(&id);
            inner.navigated_tabs.insert(id);
            if let Some(nav) = inner.background_navigation.get_mut(&id) {
                nav.url = restore_url.to_string();
                nav.is_loading = true;
                nav.load_progress = 0.08;
                nav.security = classify_url_security(restore_url.as_str());
                nav.error_summary = None;
            }
        }
    }

    let (snapshot, plan, was_finding) = {
        let mut browser = state.browser.lock().expect("shell state lock poisoned");
        let was_finding = {
            let inner = browser
                .windows
                .get_mut(win)
                .ok_or("window is unavailable")?;
            let navigation = inner
                .background_navigation
                .remove(&id)
                .expect("tab has navigation state");
            let previous_nav = std::mem::replace(&mut inner.snapshot.navigation, navigation);
            inner.background_navigation.insert(previous, previous_nav);
            let now = Instant::now();
            inner.tab_last_active.insert(previous, now);
            inner.tab_last_active.insert(id, now);
            inner.snapshot.active_tab = id;
            inner.suggestions_open = false;
            if inner
                .qr_dialog_requested
                .as_ref()
                .is_some_and(|qr| qr.originating_tab_id != id)
            {
                inner.qr_dialog_requested = None;
                inner.pending_qr_png = None;
            }
            let had_find = inner.find_requested || inner.snapshot.find_in_page.visible;
            if had_find {
                inner.find_requested = false;
                inner.snapshot.find_in_page.query.clear();
                inner.snapshot.find_in_page.match_count = 0;
                inner.snapshot.find_in_page.active_match = 0;
                inner.snapshot.find_in_page.failed = false;
            }
            let keep_sidebar = inner.snapshot.active_overlay == Some(ActiveOverlay::Sidebar);
            if !keep_sidebar {
                inner.snapshot.active_overlay = None;
            }
            if !inner.tools_requested {
                inner.snapshot.tools_surface_visible = false;
                if !keep_sidebar {
                    inner.snapshot.sidebar_surface_visible = false;
                }
                inner.snapshot.popup_surface_visible = false;
            }
            had_find
        };
        let (snapshot, plan) = recompute_window_in_browser(&mut browser, win, &state.home_url)
            .ok_or("window is unavailable")?;
        (snapshot, plan, was_finding)
    };

    if let Some(close_tab_id) = plan.close_inspector_tab {
        close_linux_inspector(app, win, close_tab_id);
    }
    if let Some(detach_tab_id) = plan.detach_inspector_tab {
        detach_linux_inspector(app, win, detach_tab_id);
    }

    #[cfg(target_os = "linux")]
    {
        // Switch the visible content view FIRST (inline when on the GTK main thread) and skip
        // redundant topbar `set_bounds` / Cairo input-region / backdrop updates when unchanged,
        // so the topbar tab highlight and WebKit content switch together in a single frame.
        sync_linux_content_views(app, win, &snapshot, true);
        if plan.chrome_bounds_changed {
            let chrome_surface = chrome_surface_bounds(&snapshot);
            let topbar_label = topbar_label_for_window(win);
            let _ = apply_webview_bounds(app, &topbar_label, chrome_surface);
        }
        if plan.input_region_changed {
            sync_chrome_input_from_state(app, win);
        }
        if was_finding {
            with_linux_content_tab(app, win, previous, |wv| {
                use webkit2gtk::{FindControllerExt, WebViewExt};
                if let Some(fc) = wv.find_controller() {
                    fc.search_finish();
                }
            });
        }
        if plan.backdrop_relevant_changed
            || snapshot.tools_visible
            || snapshot.sidebar_surface_visible
            || snapshot.popup_surface_visible
        {
            backdrop::notify_state_changed(app, win);
        }
        if let Some(wake_url) = async_wake_url {
            let app_wake = app.clone();
            let win_wake = win.to_string();
            let profile_wake = state.profile_dir.clone();
            let _ = app.run_on_main_thread(move || {
                glib::idle_add_local_once(move || {
                    let state = app_wake.state::<ShellState>();
                    let still_exists = state
                        .snapshot_for(&win_wake)
                        .is_some_and(|s| s.tabs.iter().any(|t| t.id == id));
                    if !still_exists || has_linux_content_tab(&app_wake, &win_wake, id) {
                        return;
                    }
                    let latest_snap = state.snapshot_for(&win_wake);
                    let wake_bounds = latest_snap
                        .as_ref()
                        .map(|s| s.tab_bounds(id))
                        .unwrap_or(bounds);
                    let still_visible = latest_snap.as_ref().is_some_and(|s| {
                        s.active_tab == id || s.visible_split().is_some_and(|sp| sp.contains(id))
                    });
                    if create_content_view(
                        &app_wake,
                        &win_wake,
                        id,
                        wake_url,
                        &profile_wake,
                        wake_bounds,
                        still_visible,
                    )
                    .is_ok()
                        && let Some(fresh) = state.snapshot_for(&win_wake)
                    {
                        sync_linux_content_views(
                            &app_wake,
                            &win_wake,
                            &fresh,
                            fresh.active_tab == id,
                        );
                    }
                });
            });
        }
    }

    #[cfg(not(target_os = "linux"))]
    {
        if was_finding && let Some(prev_view) = app.get_webview(&content_label(previous)) {
            let _ = prev_view.eval(platform::webview::build_find_in_page_js("close", None));
        }
        sync_non_linux_layers(app, win);
        let focus_topbar = snapshot.active_page.is_internal()
            || has_dismissable_floating_tools(&snapshot)
            || snapshot.active_overlay.is_some();
        if focus_topbar {
            let topbar_label = topbar_label_for_window(win);
            if let Some(topbar) = app.get_webview(&topbar_label) {
                let _ = topbar.set_focus();
            }
        } else if let Some(next_view) = app.get_webview(&content_label(id)) {
            let _ = next_view.set_focus();
        }
    }

    if emit_to_topbar {
        emit_shell_state(app, win, &snapshot);
    }
    #[cfg(target_os = "linux")]
    if !snapshot.private_mode {
        schedule_tab_selection_save(app);
    }
    #[cfg(not(target_os = "linux"))]
    persist_regular_window_session(state, win);
    let win_title = match &snapshot.active_page {
        ShellPage::NewTab => "New tab",
        ShellPage::Downloads => "Downloads",
        ShellPage::History => "History",
        ShellPage::Settings => "Settings",
        ShellPage::PrivacyPolicy => "Privacy Policy",
        ShellPage::LegalTerms => "Legal Terms",
        ShellPage::PdfViewer { filename, .. } => filename.as_str(),
        ShellPage::Web => snapshot.navigation.title.as_str(),
    };
    update_window_title(app, win, win_title);
    Ok(snapshot)
}

fn reopen_closed_tab(
    app: &AppHandle,
    state: &ShellState,
    win: &str,
) -> Result<ShellSnapshot, String> {
    reopen_closed_tab_at(app, state, win, 0)
}

fn reopen_closed_tab_at(
    app: &AppHandle,
    state: &ShellState,
    win: &str,
    index_from_top: usize,
) -> Result<ShellSnapshot, String> {
    let popped = {
        let mut browser = state.browser.lock().expect("shell state lock poisoned");
        browser
            .windows
            .get_mut(win)
            .and_then(|inner| inner.closed_tabs.remove_from_top(index_from_top))
    };
    let Some(entry) = popped else {
        return state
            .snapshot_for(win)
            .ok_or_else(|| "window is unavailable".to_string());
    };

    let tab = entry.tab;
    let (id, target_page, target_url, bounds) = {
        let mut browser = state.browser.lock().expect("shell state lock poisoned");
        let id = browser.next_tab_id;
        browser.next_tab_id += 1;
        let inner = browser
            .windows
            .get_mut(win)
            .ok_or("window is unavailable")?;

        let (page, url_opt) = match tab.page_kind.as_str() {
            "downloads" => (ShellPage::Downloads, None),
            "history" => (ShellPage::History, None),
            "settings" => (ShellPage::Settings, None),
            "privacy-policy" => (ShellPage::PrivacyPolicy, None),
            "legal-terms" => (ShellPage::LegalTerms, None),
            "pdf-viewer" => {
                if let Some(path_str) = tab.pdf_path.as_deref()
                    && Path::new(path_str).is_file()
                {
                    let path = PathBuf::from(path_str);
                    let page_count = probe_pdf_page_count(&path);
                    (
                        ShellPage::PdfViewer {
                            path: path_str.to_string(),
                            filename: tab.title.clone(),
                            page_count,
                        },
                        None,
                    )
                } else {
                    (ShellPage::NewTab, None)
                }
            }
            "web" => match Url::parse(&tab.url) {
                Ok(parsed) if is_allowed_content_navigation(&parsed) => {
                    (ShellPage::Web, Some(parsed))
                }
                _ => (ShellPage::NewTab, None),
            },
            _ => (ShellPage::NewTab, None),
        };

        let mut nav = new_tab_navigation();
        nav.title = if tab.title.trim().is_empty() {
            "New tab".to_string()
        } else {
            tab.title.clone()
        };
        if let Some(ref parsed) = url_opt {
            nav.url = parsed.to_string();
            nav.is_loading = true;
            nav.load_progress = 0.08;
            nav.security = classify_url_security(parsed.as_str());
            inner.navigated_tabs.insert(id);
        }
        if let Some(fav) = tab.favicon_data_url.clone() {
            inner.tab_favicons.insert(id, fav);
        }

        let summary = TabSummary {
            pinned: tab.pinned,
            muted: tab.muted,
            site_muted: false,
            committed_url: url_opt.as_ref().map(Url::to_string),
            id,
            title: nav.title.clone(),
            url: nav.url.clone(),
            page_kind: page.kind_str().to_string(),
            favicon_data_url: tab.favicon_data_url,
            is_loading: url_opt.is_some(),
            is_unloaded: false,
        };
        let insert_idx = tab_actions::insertion_index(
            &inner.snapshot.tabs,
            entry.previous_index,
            summary.pinned,
        );
        inner.snapshot.tabs.insert(insert_idx, summary);
        inner.background_navigation.insert(id, nav);
        inner.tab_pages.insert(id, page.clone());
        inner.tab_last_active.insert(id, Instant::now());
        (id, page, url_opt, inner.snapshot.content_rect)
    };

    if matches!(target_page, ShellPage::Web)
        && let Some(url) = target_url
    {
        create_content_view(app, win, id, url, &state.profile_dir, bounds, false)?;
    }

    activate_tab(app, state, win, id)
}

fn close_tab_internal(
    app: &AppHandle,
    state: &ShellState,
    win: &str,
    id: u64,
    record_in_closed_stack: bool,
) -> Result<ShellSnapshot, String> {
    let (index, closed_record, was_active, replacement_id_opt) = {
        let browser = state.browser.lock().expect("shell state lock poisoned");
        let inner = browser.windows.get(win).ok_or("window is unavailable")?;
        let Some(index) = inner.snapshot.tabs.iter().position(|tab| tab.id == id) else {
            return Ok(inner.snapshot.clone());
        };
        let closed_record = persisted_tab_from_inner(inner, id);
        let was_active = id == inner.snapshot.active_tab;
        let replacement_id_opt = if was_active {
            inner
                .snapshot
                .visible_split()
                .map(|pair| {
                    if pair.left == id {
                        pair.right
                    } else {
                        pair.left
                    }
                })
                .or_else(|| {
                    select_replacement_index_after_close(index, inner.snapshot.tabs.len())
                        .and_then(|idx| inner.snapshot.tabs.get(idx).map(|t| t.id))
                })
        } else {
            None
        };
        (index, closed_record, was_active, replacement_id_opt)
    };

    if was_active {
        let replacement_id = match replacement_id_opt {
            Some(tab_id) => tab_id,
            None => create_tab(state, win)?,
        };
        activate_tab(app, state, win, replacement_id)?;
    }

    clear_pending_permission_prompts_for_tab(app, win, id);

    let close_label = content_label(id);
    if let Some(view) = app.get_webview(&close_label) {
        view.close()
            .map_err(|error| format!("failed to close tab: {error}"))?;
        #[cfg(not(target_os = "linux"))]
        clear_non_linux_content_caches(app, &close_label);
        #[cfg(target_os = "linux")]
        {
            backdrop::detach(app, win, id);
            remove_linux_content_tab(app, win, id, false);
        }
    } else {
        #[cfg(target_os = "linux")]
        {
            backdrop::detach(app, win, id);
            remove_linux_content_tab(app, win, id, true);
        }
    }

    let snapshot = sync_shell_after_mutation(app, state, win, |inner| {
        if record_in_closed_stack {
            inner.closed_tabs.push(closed_record, index);
        }
        inner.snapshot.tabs.retain(|tab| tab.id != id);
        if inner
            .snapshot
            .split_view
            .is_some_and(|pair| pair.contains(id))
        {
            inner.snapshot.split_view = None;
        }
        inner.background_navigation.remove(&id);
        inner.navigated_tabs.remove(&id);
        inner.tab_pages.remove(&id);
        inner.tab_favicons.remove(&id);
        inner.tab_zooms.remove(&id);
        inner.tab_shields.remove(&id);
        inner.pending_restore_urls.remove(&id);
        inner.tab_last_active.remove(&id);
        if inner
            .qr_dialog_requested
            .as_ref()
            .is_some_and(|qr| qr.originating_tab_id == id)
        {
            inner.qr_dialog_requested = None;
            inner.pending_qr_png = None;
        }
    })
    .ok_or("window is unavailable")?;
    apply_all_bounds(app, win, &snapshot);
    persist_regular_window_session(state, win);
    Ok(snapshot)
}

pub(crate) fn build_tab_drag_payload(
    app: &AppHandle,
    win: &str,
    tab_id: u64,
) -> Option<TabDragPayload> {
    let state = app.state::<ShellState>();
    let browser = state.browser.lock().expect("shell state lock poisoned");
    let inner = browser.windows.get(win)?;
    if !inner.snapshot.tabs.iter().any(|t| t.id == tab_id) {
        return None;
    }
    let persisted = persisted_tab_from_inner(inner, tab_id);
    Some(TabDragPayload {
        pinned: persisted.pinned,
        muted: persisted.muted,
        source_pid: std::process::id(),
        source_window: win.to_string(),
        tab_id,
        title: persisted.title,
        url: persisted.url,
        page_kind: persisted.page_kind,
        pdf_path: persisted.pdf_path,
        favicon_data_url: persisted.favicon_data_url,
    })
}

pub(crate) fn handle_same_window_tab_drop(
    app: &AppHandle,
    win: &str,
    tab_id: u64,
    insert_index: usize,
) {
    let source_index = app
        .state::<ShellState>()
        .snapshot_for(win)
        .and_then(|snapshot| snapshot.tabs.iter().position(|tab| tab.id == tab_id));
    let index = insert_index - usize::from(source_index.is_some_and(|from| from < insert_index));
    let _ = change_tab(
        app,
        win,
        TabAction::Reorder {
            id: tab_id,
            to_index: index,
        },
    );
}

pub(crate) fn adopt_transferred_tab(
    app: &AppHandle,
    target_win: &str,
    payload: TabDragPayload,
    insert_index: usize,
) -> Result<ShellSnapshot, String> {
    let state = app.state::<ShellState>();
    let profile = state.profile_for(target_win)?;
    let session = if payload.source_pid == std::process::id() {
        if state.profile_for(&payload.source_window)? != profile {
            return Err("Tabs can only move between windows in the same profile".to_string());
        }
        tab_actions::capture_session(app, &payload.source_window, payload.tab_id)?
    } else {
        if profile.is_some() {
            return Err("Private windows cannot receive tabs from another process".to_string());
        }
        None
    };
    adopt_tab(app, target_win, payload, insert_index, session, true)
}

fn adopt_tab(
    app: &AppHandle,
    target_win: &str,
    payload: TabDragPayload,
    insert_index: usize,
    session: Option<Vec<u8>>,
    focus_window: bool,
) -> Result<ShellSnapshot, String> {
    let state = app.state::<ShellState>();
    let (id, target_page, target_url, bounds) = {
        let mut browser = state.browser.lock().expect("shell state lock poisoned");
        let id = browser.next_tab_id;
        browser.next_tab_id += 1;
        let inner = browser
            .windows
            .get_mut(target_win)
            .ok_or("target window is unavailable")?;

        let (page, url_opt) = match payload.page_kind.as_str() {
            "downloads" => (ShellPage::Downloads, None),
            "history" => (ShellPage::History, None),
            "settings" => (ShellPage::Settings, None),
            "privacy-policy" => (ShellPage::PrivacyPolicy, None),
            "legal-terms" => (ShellPage::LegalTerms, None),
            "pdf-viewer" => {
                if let Some(ref path_str) = payload.pdf_path
                    && Path::new(path_str).is_file()
                    && is_pdf_path(Path::new(path_str))
                {
                    let canonical =
                        fs::canonicalize(path_str).unwrap_or_else(|_| PathBuf::from(path_str));
                    let filename = canonical
                        .file_name()
                        .and_then(|n| n.to_str())
                        .unwrap_or("Document.pdf")
                        .to_string();
                    let page_count = probe_pdf_page_count(&canonical);
                    (
                        ShellPage::PdfViewer {
                            path: canonical.to_string_lossy().to_string(),
                            filename,
                            page_count,
                        },
                        None,
                    )
                } else {
                    (ShellPage::NewTab, None)
                }
            }
            "web" => match Url::parse(&payload.url) {
                Ok(parsed) if is_allowed_content_navigation(&parsed) => {
                    (ShellPage::Web, Some(parsed))
                }
                _ => (ShellPage::NewTab, None),
            },
            _ => (ShellPage::NewTab, None),
        };

        let mut nav = new_tab_navigation();
        nav.title = payload.title.clone();
        if let Some(ref parsed) = url_opt {
            nav.url = parsed.to_string();
            nav.is_loading = true;
            nav.load_progress = 0.08;
            nav.security = classify_url_security(parsed.as_str());
            inner.navigated_tabs.insert(id);
        }
        if let Some(ref fav) = payload.favicon_data_url {
            inner.tab_favicons.insert(id, fav.clone());
        }

        let summary = TabSummary {
            pinned: payload.pinned,
            muted: payload.muted,
            site_muted: false,
            committed_url: url_opt.as_ref().map(Url::to_string),
            id,
            title: nav.title.clone(),
            url: nav.url.clone(),
            page_kind: page.kind_str().to_string(),
            favicon_data_url: payload.favicon_data_url,
            is_loading: url_opt.is_some(),
            is_unloaded: false,
        };
        let clamped_idx =
            tab_actions::insertion_index(&inner.snapshot.tabs, insert_index, payload.pinned);
        inner.snapshot.tabs.insert(clamped_idx, summary);
        inner.background_navigation.insert(id, nav);
        inner.tab_pages.insert(id, page.clone());
        inner.tab_last_active.insert(id, Instant::now());
        (id, page, url_opt, inner.snapshot.content_rect)
    };

    if matches!(target_page, ShellPage::Web)
        && let Some(url) = target_url
        && let Err(error) = create_content_with_session(
            app,
            target_win,
            id,
            url,
            &state.profile_dir,
            bounds,
            false,
            session,
        )
    {
        let _ = close_tab_internal(app, &state, target_win, id, false);
        return Err(error);
    }

    let snap = activate_tab(app, &state, target_win, id)?;
    if focus_window && let Some(window) = app.get_window(target_win) {
        let _ = window.set_focus();
    }
    Ok(snap)
}

pub(crate) fn complete_transferred_tab_removal(app: &AppHandle, source_win: &str, tab_id: u64) {
    let state = app.state::<ShellState>();
    let tab_count = state.snapshot_for(source_win).map_or(0, |s| s.tabs.len());
    if tab_count <= 1
        && (!is_primary_browser_window(source_win) || has_other_browser_window(app, source_win))
    {
        if let Some(window) = app.get_window(source_win) {
            let _ = window.close();
        }
        return;
    }
    let _ = close_tab_internal(app, &state, source_win, tab_id, false);
}

pub(crate) fn complete_tab_tear_out(
    app: &AppHandle,
    source_win: &str,
    tab_id: u64,
    side: DetachSide,
) {
    let state = app.state::<ShellState>();
    let source_tab_count = state.snapshot_for(source_win).map_or(0, |s| s.tabs.len());
    let existing_peer = find_other_browser_window(app, &state, source_win);

    let Some(action) =
        decide_tear_out_target(source_win, existing_peer.as_deref(), source_tab_count)
    else {
        return;
    };
    let Some(payload) = build_tab_drag_payload(app, source_win, tab_id) else {
        return;
    };

    match action {
        TearOutAction::MoveIntoExistingPeer(peer_win) => {
            if adopt_transferred_tab(app, &peer_win, payload, usize::MAX).is_ok() {
                complete_transferred_tab_removal(app, source_win, tab_id);
            }
        }
        TearOutAction::OpenNewWindow => {
            let session = tab_actions::capture_session(app, source_win, tab_id)
                .ok()
                .flatten();
            let Ok(profile) = state.profile_for(source_win) else {
                return;
            };
            if open_browser_window(app, &state, payload, Some(side), session, profile.is_some())
                .is_ok()
            {
                let _ = close_tab_internal(app, &state, source_win, tab_id, false);
            }
        }
    }
}

fn cycle_tab_target_id(tabs: &[TabSummary], active_tab: u64, forward: bool) -> Option<u64> {
    if tabs.len() <= 1 {
        return None;
    }
    let idx = tabs.iter().position(|t| t.id == active_tab)?;
    let next_idx = if forward {
        (idx + 1) % tabs.len()
    } else {
        (idx + tabs.len() - 1) % tabs.len()
    };
    Some(tabs[next_idx].id)
}

fn change_tab(app: &AppHandle, win: &str, action: TabAction) -> Result<ShellSnapshot, String> {
    let state = app.state::<ShellState>();
    match action {
        TabAction::New => {
            let id = create_tab(&state, win)?;
            {
                let mut browser = state.browser.lock().expect("shell state lock poisoned");
                if let Some(inner) = browser.windows.get_mut(win) {
                    inner.tools_requested = true;
                    inner.snapshot.active_overlay = None;
                }
            }
            activate_tab(app, &state, win, id)?;
            send_address_focus(app, win);
            state
                .snapshot_for(win)
                .ok_or_else(|| "window is unavailable".to_string())
        }
        TabAction::Next | TabAction::Prev => {
            let forward = matches!(action, TabAction::Next);
            let target = state
                .snapshot_for(win)
                .and_then(|snap| cycle_tab_target_id(&snap.tabs, snap.active_tab, forward));
            if let Some(target_id) = target {
                activate_tab(app, &state, win, target_id)
            } else {
                state
                    .snapshot_for(win)
                    .ok_or_else(|| "window is unavailable".to_string())
            }
        }
        TabAction::Select { id } => activate_tab_with_emit(app, &state, win, id, false),
        TabAction::ReopenClosed => reopen_closed_tab(app, &state, win),
        TabAction::ReopenClosedAt { index } => reopen_closed_tab_at(app, &state, win, index),
        TabAction::Reorder { id, to_index } => {
            let snapshot = sync_shell_after_mutation(app, &state, win, |inner| {
                reorder_tabs(&mut inner.snapshot.tabs, id, to_index);
            })
            .ok_or("window is unavailable")?;
            persist_regular_window_session(&state, win);
            Ok(snapshot)
        }
        TabAction::Detach { id, side } => {
            complete_tab_tear_out(app, win, id, side);
            state
                .snapshot_for(win)
                .ok_or_else(|| "window is unavailable".to_string())
        }
        TabAction::Close { id } => close_tab_internal(app, &state, win, id, true),
        action => tab_actions::apply(app, &state, win, action),
    }
}

/// Applies a navigation state update for `id`, strictly ignoring any update from closed or stale views.
/// Returns `Some((title_changed, url_changed))` if applied, or `None` if ignored.
fn apply_tab_navigation_update(
    inner: &mut ShellInner,
    id: u64,
    update: impl FnOnce(&mut NavigationSnapshot),
) -> Option<(bool, bool)> {
    // Reject late/stale signals from closed or detached WebKit views.
    if !inner.snapshot.tabs.iter().any(|tab| tab.id == id) {
        return None;
    }
    if inner.snapshot.active_tab == id {
        let prev_title = inner.snapshot.navigation.title.clone();
        let prev_url = inner.snapshot.navigation.url.clone();
        update(&mut inner.snapshot.navigation);
        let title_changed = prev_title != inner.snapshot.navigation.title;
        let url_changed = prev_url != inner.snapshot.navigation.url;
        Some((title_changed, url_changed))
    } else if let Some(navigation) = inner.background_navigation.get_mut(&id) {
        let prev_title = navigation.title.clone();
        let prev_url = navigation.url.clone();
        update(navigation);
        let title_changed = prev_title != navigation.title;
        let url_changed = prev_url != navigation.url;
        Some((title_changed, url_changed))
    } else {
        None
    }
}

fn update_tab_navigation(
    app: &AppHandle,
    win: &str,
    id: u64,
    update: impl FnOnce(&mut NavigationSnapshot),
) {
    let state = app.state::<ShellState>();
    let (
        updates,
        title_changed,
        should_persist,
        is_active,
        active_title,
        quick_sites_to_save,
        history_to_save,
    ) = {
        let mut browser = state.browser.lock().expect("shell state lock poisoned");
        let regular = browser.profile_for(win) == Ok(None);
        let (title_changed, url_changed, is_active, nav_url, nav_title, fav) = {
            let Some(inner) = browser.windows.get_mut(win) else {
                return;
            };
            let prev_bg_loading = (inner.snapshot.active_tab != id)
                .then(|| inner.background_navigation.get(&id).map(|n| n.is_loading))
                .flatten();
            let Some((title_changed, url_changed)) = apply_tab_navigation_update(inner, id, update)
            else {
                return;
            };
            let is_active = inner.snapshot.active_tab == id;
            if !is_active {
                let next_bg_loading = inner.background_navigation.get(&id).map(|n| n.is_loading);
                // Background tabs only expose title, url, and boolean is_loading in TabSummary;
                // skip full snapshot recompute/IPC on intermediate progress ticks.
                if !title_changed && !url_changed && prev_bg_loading == next_bg_loading {
                    return;
                }
            }
            let (nav_url, nav_title) = if is_active {
                (
                    inner.snapshot.navigation.url.clone(),
                    inner.snapshot.navigation.title.clone(),
                )
            } else {
                inner
                    .background_navigation
                    .get(&id)
                    .map(|n| (n.url.clone(), n.title.clone()))
                    .unwrap_or_default()
            };
            let fav = inner.tab_favicons.get(&id).cloned();
            (
                title_changed,
                url_changed,
                is_active,
                nav_url,
                nav_title,
                fav,
            )
        };

        let mut quick_sites_changed = false;
        let mut history_changed = false;
        if regular
            && browser.workspace_store.active_workspace_id.is_some()
            && (url_changed || title_changed)
            && !nav_url.is_empty()
            && !is_home_url(&state.home_url, &nav_url)
        {
            let now_ms = now_epoch_ms();
            quick_sites_changed =
                browser
                    .quick_sites_store
                    .record_visit(&nav_url, &nav_title, fav.clone(), now_ms);
            history_changed = browser
                .history
                .record_visit(&nav_url, &nav_title, fav, now_ms);
        }

        let target_wins: Vec<String> = if quick_sites_changed || history_changed {
            browser
                .windows
                .iter()
                .filter(|(label, inner)| {
                    label.as_str() == win
                        || (quick_sites_changed && inner.snapshot.sidebar_open)
                        || (history_changed
                            && matches!(inner.snapshot.active_page, ShellPage::History))
                })
                .map(|(label, _)| label.clone())
                .collect()
        } else {
            vec![win.to_string()]
        };
        let mut out = Vec::with_capacity(target_wins.len());
        let mut active_title = String::new();
        for w in target_wins {
            if let Some((snap, plan)) =
                recompute_window_in_browser(&mut browser, &w, &state.home_url)
            {
                if w == win {
                    active_title = snap.navigation.title.clone();
                }
                out.push((w, snap, plan));
            }
        }
        (
            out,
            title_changed,
            regular && (title_changed || url_changed),
            is_active,
            active_title,
            quick_sites_changed,
            history_changed,
        )
    };
    if quick_sites_to_save {
        schedule_quick_sites_save(app);
    }
    if history_to_save {
        schedule_history_save(app);
    }
    for (w, snap, plan) in updates {
        execute_surface_plan(app, &w, &snap, plan);
        emit_shell_state(app, &w, &snap);
    }
    if is_active && title_changed {
        update_window_title(app, win, &active_title);
    }
    if should_persist {
        schedule_tab_selection_save(app);
    }
}

fn update_tab_favicon(app: &AppHandle, win: &str, id: u64, favicon_data_url: Option<String>) {
    let state = app.state::<ShellState>();
    let (updates, regular, quick_sites_to_save, history_to_save) = {
        let mut browser = state.browser.lock().expect("shell state lock poisoned");
        let regular = browser.profile_for(win) == Ok(None);
        let (changed, tab_url) = {
            let Some(inner) = browser.windows.get_mut(win) else {
                return;
            };
            if !inner.snapshot.tabs.iter().any(|tab| tab.id == id) {
                return;
            }
            let changed = match favicon_data_url {
                Some(ref url) => {
                    if inner.tab_favicons.get(&id).map(String::as_str) == Some(url.as_str()) {
                        false
                    } else {
                        inner.tab_favicons.insert(id, url.clone());
                        true
                    }
                }
                None => inner.tab_favicons.remove(&id).is_some(),
            };
            let tab_url = if inner.snapshot.active_tab == id {
                inner.snapshot.navigation.url.clone()
            } else {
                inner
                    .background_navigation
                    .get(&id)
                    .map(|n| n.url.clone())
                    .unwrap_or_default()
            };
            (changed, tab_url)
        };
        if !changed {
            return;
        }
        let mut quick_sites_changed = false;
        let mut history_changed = false;
        if regular
            && let Some(ref fav) = favicon_data_url
            && browser.workspace_store.active_workspace_id.is_some()
        {
            if browser.quick_sites_store.update_favicon(&tab_url, fav) {
                quick_sites_changed = true;
            }
            if browser.history.update_favicon(&tab_url, fav) {
                history_changed = true;
            }
        }
        let target_wins: Vec<String> = if quick_sites_changed || history_changed {
            browser
                .windows
                .iter()
                .filter(|(label, inner)| {
                    label.as_str() == win
                        || (quick_sites_changed && inner.snapshot.sidebar_open)
                        || (history_changed
                            && matches!(inner.snapshot.active_page, ShellPage::History))
                })
                .map(|(label, _)| label.clone())
                .collect()
        } else {
            vec![win.to_string()]
        };
        let mut out = Vec::with_capacity(target_wins.len());
        for w in target_wins {
            if let Some((snap, _)) = recompute_window_in_browser(&mut browser, &w, &state.home_url)
            {
                out.push((w, snap));
            }
        }
        (out, regular, quick_sites_changed, history_changed)
    };
    if quick_sites_to_save {
        schedule_quick_sites_save(app);
    }
    if history_to_save {
        schedule_history_save(app);
    }
    for (w, snap) in updates {
        emit_shell_state(app, &w, &snap);
    }
    if regular {
        schedule_tab_selection_save(app);
    }
}

/// Tears down all live WebKit content views belonging to the outgoing workspace and
/// hydrates `session` lazily (loading ONLY the active web tab; background tabs stay unloaded).
fn replace_all_tabs_with_session(
    app: &AppHandle,
    state: &ShellState,
    win: &str,
    session: &PersistedSession,
    close_sidebar: bool,
) -> Result<ShellSnapshot, String> {
    let old_tab_ids: Vec<u64> = {
        let browser = state.browser.lock().expect("shell state lock poisoned");
        browser
            .windows
            .get(win)
            .map(|inner| inner.snapshot.tabs.iter().map(|t| t.id).collect())
            .unwrap_or_default()
    };

    for old_id in old_tab_ids {
        let old_label = content_label(old_id);
        if let Some(view) = app.get_webview(&old_label) {
            #[cfg(target_os = "linux")]
            {
                backdrop::detach(app, win, old_id);
                remove_linux_content_tab(app, win, old_id, false);
            }
            let _ = view.close();
            #[cfg(not(target_os = "linux"))]
            clear_non_linux_content_caches(app, &old_label);
        } else {
            #[cfg(target_os = "linux")]
            {
                backdrop::detach(app, win, old_id);
                remove_linux_content_tab(app, win, old_id, true);
            }
        }
    }

    let fallback_session = PersistedSession::new(vec![PersistedTab::new_tab()], 0);
    let hydrated = hydrate_restored_session(session)
        .or_else(|| hydrate_restored_session(&fallback_session))
        .expect("fallback session always hydrates");

    let (updates, primary_snapshot, active_web_to_load, bounds, viewport) = {
        let mut browser = state.browser.lock().expect("shell state lock poisoned");
        let base_id = browser.next_tab_id;
        let tab_count = hydrated.tabs.len() as u64;
        browser.next_tab_id = base_id + tab_count;

        let now = Instant::now();
        let mut new_tabs = Vec::with_capacity(hydrated.tabs.len());
        let mut new_navigated = HashSet::new();
        let mut new_pages = HashMap::new();
        let mut new_favicons = HashMap::new();
        let mut new_pending = HashMap::new();
        let mut new_bg_nav = HashMap::new();
        let mut new_last_active = HashMap::new();

        for mut tab in hydrated.tabs {
            let old_idx_id = tab.id;
            let new_id = base_id + old_idx_id;
            tab.id = new_id;
            if hydrated.navigated_tabs.contains(&old_idx_id) {
                new_navigated.insert(new_id);
            }
            if let Some(page) = hydrated.tab_pages.get(&old_idx_id) {
                new_pages.insert(new_id, page.clone());
            }
            if let Some(fav) = hydrated.tab_favicons.get(&old_idx_id) {
                new_favicons.insert(new_id, fav.clone());
            }
            if let Some(url) = hydrated.pending_restore_urls.get(&old_idx_id) {
                new_pending.insert(new_id, url.clone());
            }
            if let Some(nav) = hydrated.background_navigation.get(&old_idx_id) {
                new_bg_nav.insert(new_id, nav.clone());
            }
            new_last_active.insert(new_id, now);
            new_tabs.push(tab);
        }

        let new_active_tab = base_id + hydrated.active_tab;
        let active_web = hydrated
            .active_startup_web
            .map(|(old_idx_id, url)| (base_id + old_idx_id, url));

        {
            let inner = browser
                .windows
                .get_mut(win)
                .ok_or("window is unavailable")?;
            inner.snapshot.split_view = None;
            inner.inspector_state = None;
            inner.snapshot.tabs = new_tabs;
            inner.snapshot.active_tab = new_active_tab;
            inner.snapshot.active_page = hydrated.active_page;
            inner.snapshot.navigation = hydrated.active_navigation;
            inner.suggestions_open = false;
            inner.navigated_tabs = new_navigated;
            inner.tab_pages = new_pages;
            inner.tab_favicons = new_favicons;
            inner.tab_zooms.clear();
            inner.pending_restore_urls = new_pending;
            inner.background_navigation = new_bg_nav;
            inner.tab_last_active = new_last_active;
            inner.closed_tabs = ClosedTabStack::default();
            if close_sidebar {
                inner.snapshot.active_overlay = None;
                inner.tools_requested = false;
            }
        }

        let labels: Vec<String> = browser.windows.keys().cloned().collect();
        let mut updates = Vec::with_capacity(labels.len());
        let mut primary = None;
        for w in labels {
            if let Some((snap, plan)) =
                recompute_window_in_browser(&mut browser, &w, &state.home_url)
            {
                if w == win {
                    primary = Some(snap.clone());
                }
                updates.push((w, snap, plan));
            }
        }
        let primary_snap = primary.ok_or("window is unavailable")?;
        let bounds = primary_snap.content_rect;
        let viewport = primary_snap.viewport;
        (updates, primary_snap, active_web, bounds, viewport)
    };

    if let Some((tab_id, url)) = active_web_to_load {
        sync_content_host(app, win, true, viewport);
        if create_content_view(app, win, tab_id, url, &state.profile_dir, bounds, true).is_ok() {
            #[cfg(target_os = "linux")]
            backdrop::notify_state_changed(app, win);
        }
    } else {
        sync_content_host(app, win, false, viewport);
        let topbar_label = topbar_label_for_window(win);
        if let Some(topbar) = app.get_webview(&topbar_label) {
            let _ = topbar.set_focus();
        }
    }

    for (w, snap, plan) in updates {
        execute_surface_plan(app, &w, &snap, plan);
        emit_shell_state(app, &w, &snap);
    }
    apply_all_bounds(app, win, &primary_snapshot);
    persist_session_if_enabled(state);

    let win_title = match &primary_snapshot.active_page {
        ShellPage::NewTab => "New tab",
        ShellPage::Downloads => "Downloads",
        ShellPage::History => "History",
        ShellPage::Settings => "Settings",
        ShellPage::PrivacyPolicy => "Privacy Policy",
        ShellPage::LegalTerms => "Legal Terms",
        ShellPage::PdfViewer { filename, .. } => filename.as_str(),
        ShellPage::Web => primary_snapshot.navigation.title.as_str(),
    };
    update_window_title(app, win, win_title);
    Ok(primary_snapshot)
}

#[tauri::command]
async fn workspace_action(
    action: WorkspaceAction,
    webview: Webview,
    app: AppHandle,
) -> Result<ShellSnapshot, String> {
    let win = trusted_caller_window_from_app(&webview, &app)?;
    run_webview_command(app, move |app| {
        let state = app.state::<ShellState>();
        state.require_regular(&win)?;

        match action {
            WorkspaceAction::Create { name } => {
                let target_session = {
                    let mut browser = state.browser.lock().expect("shell state lock poisoned");
                    let current = browser
                        .windows
                        .get(MAIN_WINDOW_LABEL)
                        .map(build_persisted_session)
                        .unwrap_or_else(|| browser.workspace_store.active_session());
                    let new_id = browser.workspace_store.create_workspace(&name)?;
                    browser.workspace_store.switch_to(
                        Some(&new_id),
                        current.tabs,
                        current.active_index,
                    )?
                };
                let snap = replace_all_tabs_with_session(app, &state, &win, &target_session, true)?;
                focus_address_bar(app, &win);
                Ok(snap)
            }
            WorkspaceAction::Switch { id } => {
                let already_active = {
                    let browser = state.browser.lock().expect("shell state lock poisoned");
                    is_primary_browser_window(&win)
                        && id.is_some()
                        && browser.workspace_store.active_workspace_id == id
                };
                if already_active {
                    return state
                        .snapshot_for(&win)
                        .ok_or_else(|| "window is unavailable".to_string());
                }
                let target_session = {
                    let mut browser = state.browser.lock().expect("shell state lock poisoned");
                    let current = browser
                        .windows
                        .get(MAIN_WINDOW_LABEL)
                        .map(build_persisted_session)
                        .unwrap_or_else(|| browser.workspace_store.active_session());
                    browser.workspace_store.switch_to(
                        id.as_deref(),
                        current.tabs,
                        current.active_index,
                    )?
                };
                let is_new_tab_target =
                    target_session.tabs.len() == 1 && target_session.tabs[0].page_kind == "new-tab";
                let snap = replace_all_tabs_with_session(app, &state, &win, &target_session, true)?;
                if is_new_tab_target {
                    focus_address_bar(app, &win);
                }
                Ok(snap)
            }
            WorkspaceAction::Rename { id, name } => {
                let snapshot = sync_shared_mutation_and_broadcast(app, &state, &win, |browser| {
                    let _ = browser.workspace_store.rename_workspace(&id, &name);
                })
                .ok_or("window is unavailable")?;
                persist_session_if_enabled(&state);
                Ok(snapshot)
            }
            WorkspaceAction::Remove { id, move_tabs_to } => {
                let next_session_if_active = {
                    let mut browser = state.browser.lock().expect("shell state lock poisoned");
                    let current = browser
                        .windows
                        .get(MAIN_WINDOW_LABEL)
                        .map(build_persisted_session)
                        .unwrap_or_else(|| browser.workspace_store.active_session());
                    let was_active = browser.workspace_store.remove_workspace(
                        &id,
                        move_tabs_to.as_deref(),
                        current.tabs,
                        current.active_index,
                    )?;
                    if was_active {
                        Some(browser.workspace_store.active_session())
                    } else {
                        None
                    }
                };

                if let Some(session) = next_session_if_active {
                    replace_all_tabs_with_session(app, &state, &win, &session, false)
                } else {
                    let snapshot = sync_shared_mutation_and_broadcast(app, &state, &win, |_| {})
                        .ok_or("window is unavailable")?;
                    persist_session_if_enabled(&state);
                    Ok(snapshot)
                }
            }
        }
    })
    .await
}

fn focus_content_tab(app: &AppHandle, win: &str, id: u64) {
    if let Some(view) = app.get_webview(&content_label(id)) {
        let _ = view.set_focus();
    } else {
        #[cfg(target_os = "linux")]
        with_linux_content_tab(app, win, id, |view| {
            use gtk::prelude::WidgetExt;
            view.grab_focus();
        });
    }
}

fn open_url_in_window_tab(
    app: &AppHandle,
    state: &ShellState,
    win: &str,
    parsed: Url,
) -> Result<ShellSnapshot, String> {
    if !is_allowed_content_navigation(&parsed) {
        return Err("unsupported URL".to_string());
    }

    let (use_active_tab, target_id, bounds, viewport) = {
        let browser = state.browser.lock().expect("shell state lock poisoned");
        let inner = browser.windows.get(win).ok_or("window is unavailable")?;
        let reuse_current = matches!(
            inner.snapshot.active_page,
            ShellPage::NewTab | ShellPage::History
        );
        (
            reuse_current,
            inner.snapshot.active_tab,
            inner.snapshot.content_rect,
            inner.snapshot.viewport,
        )
    };

    let tab_id = if use_active_tab {
        target_id
    } else {
        let new_id = create_tab(state, win)?;
        activate_tab(app, state, win, new_id)?;
        new_id
    };

    #[cfg(target_os = "linux")]
    let has_native_view = has_linux_content_tab(app, win, tab_id);
    #[cfg(not(target_os = "linux"))]
    let has_native_view = false;

    if let Some(existing) = app.get_webview(&content_label(tab_id)) {
        if parsed.scheme() == "file" {
            let mut browser = state.browser.lock().expect("shell state lock poisoned");
            if let Some(inner) = browser.windows.get_mut(win) {
                if inner.snapshot.active_tab == tab_id {
                    inner.snapshot.navigation.url = parsed.to_string();
                } else if let Some(nav) = inner.background_navigation.get_mut(&tab_id) {
                    nav.url = parsed.to_string();
                }
            }
        }
        existing
            .navigate(parsed.clone())
            .map_err(|err| format!("failed to navigate tab: {err}"))?;
        sync_content_host(app, win, true, viewport);
        let _ = existing.show();
        let _ = existing.set_focus();
    } else if has_native_view {
        #[cfg(target_os = "linux")]
        {
            let url_str = parsed.to_string();
            sync_content_host(app, win, true, viewport);
            with_linux_content_tab(app, win, tab_id, move |wv| {
                use gtk::prelude::WidgetExt;
                load_uri_allowing_local_html(&wv, &url_str);
                wv.show();
                wv.grab_focus();
            });
        }
    } else {
        create_content_view(
            app,
            win,
            tab_id,
            parsed.clone(),
            &state.profile_dir,
            bounds,
            true,
        )?;
        focus_content_tab(app, win, tab_id);
    }

    let snapshot = sync_shell_after_mutation(app, state, win, |inner| {
        inner.pending_restore_urls.remove(&tab_id);
        inner.navigated_tabs.insert(tab_id);
        inner.tab_pages.insert(tab_id, ShellPage::Web);
        inner.tab_last_active.insert(tab_id, Instant::now());
        inner.snapshot.active_overlay = None;
        inner.tools_requested = false;
        inner.snapshot.navigation.url = parsed.to_string();
        inner.snapshot.navigation.is_loading = true;
        inner.snapshot.navigation.load_progress = 0.08;
        inner.snapshot.navigation.security = classify_url_security(parsed.as_str());
        inner.snapshot.navigation.error_summary = None;
    })
    .ok_or("window is unavailable")?;
    #[cfg(target_os = "linux")]
    sync_linux_content_views(app, win, &snapshot, true);
    focus_content_tab(app, win, tab_id);
    persist_regular_window_session(state, win);
    Ok(snapshot)
}

#[tauri::command]
async fn open_quick_site(
    url: String,
    background: Option<bool>,
    webview: Webview,
    app: AppHandle,
) -> Result<ShellSnapshot, String> {
    let win = trusted_caller_window_from_app(&webview, &app)?;
    let parsed = Url::parse(url.trim()).map_err(|err| format!("invalid quick site URL: {err}"))?;
    let in_bg = background.unwrap_or(false);
    run_webview_command(app, move |app| {
        let state = app.state::<ShellState>();
        state.require_regular(&win)?;
        if in_bg {
            open_url_in_background_tab(app, &state, &win, parsed, true)?;
            return state
                .snapshot_for(&win)
                .ok_or_else(|| "window is unavailable".to_string());
        }
        open_url_in_window_tab(app, &state, &win, parsed)
    })
    .await
}

#[tauri::command]
fn remove_quick_site(
    origin: String,
    webview: Webview,
    app: AppHandle,
    state: State<'_, ShellState>,
) -> Result<ShellSnapshot, String> {
    let win = trusted_caller_window(&webview, &state)?;
    state.require_regular(&win)?;
    let snapshot = sync_shared_mutation_and_broadcast(&app, &state, &win, |browser| {
        if browser.quick_sites_store.remove_origin(&origin) {
            let _ = browser
                .quick_sites_store
                .save_to_path(&state.quick_sites_path);
        }
    })
    .ok_or("window is unavailable")?;
    Ok(snapshot)
}

#[tauri::command]
async fn tab_action(
    action: TabAction,
    webview: Webview,
    app: AppHandle,
) -> Result<ShellSnapshot, String> {
    let win = trusted_caller_window_from_app(&webview, &app)?;
    run_webview_command(app, move |app| change_tab(app, &win, action)).await
}

#[tauri::command]
fn prepare_tab_drag(id: u64, webview: Webview, app: AppHandle) -> Result<(), String> {
    let win = trusted_caller_window_from_app(&webview, &app)?;
    #[cfg(target_os = "linux")]
    tab_drag::linux::prepare_drag_preview(&app, &win, id);
    #[cfg(not(target_os = "linux"))]
    let _ = (win, id, app);
    Ok(())
}

#[tauri::command]
fn begin_native_tab_drag(
    id: u64,
    client_x: f64,
    client_y: f64,
    webview: Webview,
    app: AppHandle,
) -> Result<bool, String> {
    let win = trusted_caller_window_from_app(&webview, &app)?;
    #[cfg(target_os = "linux")]
    return tab_drag::linux::begin_native_drag(&app, &win, id, client_x, client_y);
    #[cfg(not(target_os = "linux"))]
    {
        let _ = (win, id, client_x, client_y, app);
        Ok(false)
    }
}

#[tauri::command]
fn get_wallpaper(
    index: usize,
    webview: Webview,
    state: State<'_, ShellState>,
) -> Result<tauri::ipc::Response, String> {
    let _win = trusted_caller_window(&webview, &state)?;
    let bytes = bundled_wallpaper_by_index(index)
        .map(|entry| entry.bytes.to_vec())
        .unwrap_or_default();
    Ok(tauri::ipc::Response::new(bytes))
}

#[tauri::command]
fn get_wallpaper_asset(
    id: String,
    thumbnail: bool,
    webview: Webview,
    state: State<'_, ShellState>,
) -> Result<tauri::ipc::Response, String> {
    let win = trusted_caller_window(&webview, &state)?;
    let bytes = {
        let mut browser = state.browser.lock().expect("shell state lock poisoned");
        if let Some(profile) = browser.profile_for(&win)? {
            browser
                .private_session
                .as_mut()
                .filter(|session| session.id == profile)
                .ok_or("private session has ended")?
                .wallpapers
                .read_asset(&id, thumbnail)?
        } else {
            browser.wallpapers.read_asset(&id, thumbnail)?
        }
    };
    Ok(tauri::ipc::Response::new(bytes))
}

#[cfg(target_os = "linux")]
async fn pick_local_file(
    app: &AppHandle,
    win: &str,
    title: &'static str,
    action: gtk::FileChooserAction,
    accept_label: &'static str,
    configure: impl FnOnce(&gtk::FileChooserDialog) + Send + 'static,
) -> Result<Option<PathBuf>, String> {
    let (tx, rx) = std::sync::mpsc::channel();
    let app_handle = app.clone();
    let win = win.to_string();
    app.run_on_main_thread(move || {
        use gtk::prelude::{DialogExt, FileChooserExt, GtkWindowExt, WidgetExt, WidgetExtManual};

        let Some(parent) = app_handle
            .get_window(&win)
            .and_then(|window| window.gtk_window().ok())
        else {
            let _ = tx.send(Err("window is unavailable".to_string()));
            return;
        };
        // Keep trusted Nimble dialogs usable when a desktop portal cannot present a chooser.
        let chooser = gtk::FileChooserDialog::with_buttons(
            Some(title),
            Some(&parent),
            action,
            &[
                ("Cancel", gtk::ResponseType::Cancel),
                (accept_label, gtk::ResponseType::Accept),
            ],
        );
        chooser.set_modal(true);
        chooser.set_destroy_with_parent(true);
        chooser.set_default_response(gtk::ResponseType::Accept);
        configure(&chooser);

        let sender = Rc::new(RefCell::new(Some(tx)));
        let on_destroy = Rc::clone(&sender);
        chooser.connect_destroy(move |_| {
            if let Some(sender) = on_destroy.borrow_mut().take() {
                let _ = sender.send(Ok(None));
            }
        });
        chooser.connect_response(move |dialog, response| {
            let sender = sender.borrow_mut().take();
            if let Some(sender) = sender {
                let picked = if response == gtk::ResponseType::Accept {
                    dialog.filename()
                } else {
                    None
                };
                let _ = sender.send(Ok(picked));
                // This dialog is finished. Destroying it releases GTK's toplevel reference.
                unsafe { dialog.destroy() };
            }
        });
        chooser.present();
    })
    .map_err(|err| format!("failed to open file chooser: {err}"))?;

    tauri::async_runtime::spawn_blocking(move || rx.recv().unwrap_or(Ok(None)))
        .await
        .map_err(|err| format!("file chooser worker failed: {err}"))?
}

#[cfg(target_os = "linux")]
async fn pick_wallpaper_file(app: &AppHandle, win: &str) -> Result<Option<PathBuf>, String> {
    pick_local_file(
        app,
        win,
        "Choose Wallpaper — Nimble",
        gtk::FileChooserAction::Open,
        "Choose",
        |chooser| {
            use gtk::prelude::FileChooserExt;

            let filter = gtk::FileFilter::new();
            filter.set_name(Some("Images (PNG, JPEG, WebP)"));
            filter.add_mime_type("image/png");
            filter.add_mime_type("image/jpeg");
            filter.add_mime_type("image/webp");
            for extension in ["*.png", "*.jpg", "*.jpeg", "*.webp"] {
                filter.add_pattern(extension);
            }
            chooser.add_filter(filter);
        },
    )
    .await
}

#[cfg(not(target_os = "linux"))]
async fn pick_wallpaper_file(app: &AppHandle, _win: &str) -> Result<Option<PathBuf>, String> {
    use tauri_plugin_dialog::DialogExt;

    let app_handle = app.clone();
    tauri::async_runtime::spawn_blocking(move || {
        Ok(app_handle
            .dialog()
            .file()
            .set_title("Choose Wallpaper Image — Nimble")
            .add_filter("Images", &["png", "jpg", "jpeg", "webp"])
            .blocking_pick_file()
            .and_then(|fp| fp.into_path().ok()))
    })
    .await
    .map_err(|err| format!("wallpaper picker task failed: {err}"))?
}

#[cfg(target_os = "linux")]
async fn pick_qr_save_path(
    app: &AppHandle,
    win: &str,
    suggested_filename: String,
    initial_dir: Option<PathBuf>,
) -> Result<Option<PathBuf>, String> {
    pick_local_file(
        app,
        win,
        "Save QR Code — Nimble",
        gtk::FileChooserAction::Save,
        "Save",
        move |chooser| {
            use gtk::prelude::FileChooserExt;

            chooser.set_do_overwrite_confirmation(true);
            chooser.set_current_name(&suggested_filename);
            if let Some(dir) = initial_dir {
                let _ = chooser.set_current_folder(dir);
            }
            let filter = gtk::FileFilter::new();
            filter.set_name(Some("PNG Image (*.png)"));
            filter.add_mime_type("image/png");
            filter.add_pattern("*.png");
            chooser.add_filter(filter);
        },
    )
    .await
}

#[cfg(not(target_os = "linux"))]
async fn pick_qr_save_path(
    app: &AppHandle,
    _win: &str,
    suggested_filename: String,
    initial_dir: Option<PathBuf>,
) -> Result<Option<PathBuf>, String> {
    use tauri_plugin_dialog::DialogExt;

    let app_handle = app.clone();
    tauri::async_runtime::spawn_blocking(move || {
        let mut builder = app_handle
            .dialog()
            .file()
            .set_title("Save QR Code — Nimble")
            .set_file_name(&suggested_filename)
            .add_filter("PNG Image", &["png"]);
        if let Some(dir) = initial_dir.filter(|d| d.is_dir()) {
            builder = builder.set_directory(dir);
        }
        Ok(builder
            .blocking_save_file()
            .and_then(|fp| fp.into_path().ok()))
    })
    .await
    .map_err(|err| format!("QR save dialog task failed: {err}"))?
}

fn focus_trusted_shell(app: &AppHandle, win: &str) {
    #[cfg(target_os = "linux")]
    {
        let w = win.to_string();
        let _ = app.run_on_main_thread(move || enforce_chrome_z_order(&w));
        let topbar_label = topbar_label_for_window(win);
        if let Some(topbar) = app.get_webview(&topbar_label) {
            let _ = topbar.set_focus();
        }
    }
    #[cfg(not(target_os = "linux"))]
    {
        let app_h = app.clone();
        let topbar_label = topbar_label_for_window(win);
        tauri::async_runtime::spawn(async move {
            if let Some(topbar) = app_h.get_webview(&topbar_label) {
                let _ = topbar.set_focus();
            }
        });
    }
}

#[tauri::command]
async fn wallpaper_action(
    action: WallpaperAction,
    webview: Webview,
    app: AppHandle,
    state: State<'_, ShellState>,
) -> Result<ShellSnapshot, String> {
    let win = trusted_caller_window(&webview, &state)?;
    state.require_regular(&win)?;

    match action {
        WallpaperAction::UploadCustom => {
            let picked = pick_wallpaper_file(&app, &win).await?;
            focus_trusted_shell(&app, &win);
            let Some(path) = picked else {
                // Cancel is an unchanged success.
                return state
                    .snapshot_for(&win)
                    .ok_or_else(|| "window is unavailable".to_string());
            };

            let prepared = tauri::async_runtime::spawn_blocking(move || {
                prepare_custom_upload_from_path(&path)
            })
            .await
            .map_err(|err| format!("wallpaper validation worker failed: {err}"))??;

            let now_ms = now_epoch_ms();
            let outcome = {
                let mut browser = state.browser.lock().expect("shell state lock poisoned");
                let outcome = browser.wallpapers.import_prepared(prepared, now_ms)?;
                if outcome.active_asset_changed {
                    for inner in browser.windows.values_mut() {
                        inner.wallpaper_state.on_custom_selection_changed();
                    }
                }
                outcome
            };
            let _ = outcome;
            sync_shared_mutation_and_broadcast(&app, &state, &win, |_| {})
                .ok_or_else(|| "window is unavailable".to_string())
        }
        WallpaperAction::UseDefaults => {
            {
                let mut browser = state.browser.lock().expect("shell state lock poisoned");
                let outcome = browser.wallpapers.use_defaults()?;
                if outcome.switched_to_defaults {
                    for inner in browser.windows.values_mut() {
                        inner.wallpaper_state.on_switched_to_defaults();
                    }
                }
            }
            sync_shared_mutation_and_broadcast(&app, &state, &win, |_| {})
                .ok_or_else(|| "window is unavailable".to_string())
        }
        WallpaperAction::SelectCustom { id } => {
            {
                let mut browser = state.browser.lock().expect("shell state lock poisoned");
                let outcome = browser.wallpapers.select_custom(&id)?;
                if outcome.active_asset_changed {
                    for inner in browser.windows.values_mut() {
                        inner.wallpaper_state.on_custom_selection_changed();
                    }
                }
            }
            sync_shared_mutation_and_broadcast(&app, &state, &win, |_| {})
                .ok_or_else(|| "window is unavailable".to_string())
        }
        WallpaperAction::RemoveCustom { id } => {
            {
                let mut browser = state.browser.lock().expect("shell state lock poisoned");
                let outcome = browser.wallpapers.remove_custom(&id)?;
                if outcome.switched_to_defaults {
                    for inner in browser.windows.values_mut() {
                        inner.wallpaper_state.on_switched_to_defaults();
                    }
                }
            }
            sync_shared_mutation_and_broadcast(&app, &state, &win, |_| {})
                .ok_or_else(|| "window is unavailable".to_string())
        }
        WallpaperAction::ClearCustomCache => {
            {
                let mut browser = state.browser.lock().expect("shell state lock poisoned");
                let outcome = browser.wallpapers.clear_custom_cache()?;
                if outcome.switched_to_defaults {
                    for inner in browser.windows.values_mut() {
                        inner.wallpaper_state.on_switched_to_defaults();
                    }
                }
            }
            sync_shared_mutation_and_broadcast(&app, &state, &win, |_| {})
                .ok_or_else(|| "window is unavailable".to_string())
        }
    }
}

fn open_qr_dialog_for_link(
    app: &AppHandle,
    state: &ShellState,
    win: &str,
    originating_tab_id: u64,
    url: &Url,
) -> Result<ShellSnapshot, String> {
    let generated = generate_qr_for_url(url)?;
    let dialog_state = QrDialogState {
        url: generated.url,
        png_data_url: generated.png_data_url,
        originating_tab_id,
    };

    let snapshot = sync_shell_after_mutation(app, state, win, |inner| {
        inner.snapshot.active_overlay = None;
        inner.suggestions_open = false;
        inner.qr_dialog_requested = Some(dialog_state);
        inner.pending_qr_png = Some(generated.png_bytes);
    })
    .ok_or_else(|| "window is unavailable".to_string())?;

    focus_trusted_shell(app, win);
    let topbar_label = topbar_label_for_window(win);
    let _ = app.emit_to(
        &topbar_label,
        SHELL_FOCUS_EVENT,
        FocusDirective {
            target: "qr-dialog".to_string(),
        },
    );
    Ok(snapshot)
}

fn dismiss_qr_dialog_internal(
    app: &AppHandle,
    state: &ShellState,
    win: &str,
) -> Result<ShellSnapshot, String> {
    let mut originating_tab_id = None;
    let snapshot = sync_shell_after_mutation(app, state, win, |inner| {
        originating_tab_id = inner
            .qr_dialog_requested
            .take()
            .or_else(|| inner.snapshot.qr_dialog.clone())
            .map(|qr| qr.originating_tab_id);
        inner.pending_qr_png = None;
    })
    .ok_or_else(|| "window is unavailable".to_string())?;

    if !snapshot.active_page.is_internal() {
        let target_tab_id = originating_tab_id
            .filter(|id| *id == snapshot.active_tab)
            .unwrap_or(snapshot.active_tab);
        if let Some(view) = app.get_webview(&content_label(target_tab_id)) {
            let _ = view.set_focus();
        } else {
            #[cfg(target_os = "linux")]
            with_linux_content_tab(app, win, target_tab_id, |wv| {
                use gtk::prelude::WidgetExt;
                wv.grab_focus();
            });
        }
    } else {
        focus_trusted_shell(app, win);
    }

    Ok(snapshot)
}

#[tauri::command]
fn dismiss_qr_dialog(
    webview: Webview,
    app: AppHandle,
    state: State<'_, ShellState>,
) -> Result<ShellSnapshot, String> {
    let win = trusted_caller_window(&webview, &state)?;
    dismiss_qr_dialog_internal(&app, &state, &win)
}

#[tauri::command]
async fn save_qr_image(
    webview: Webview,
    app: AppHandle,
    state: State<'_, ShellState>,
) -> Result<bool, String> {
    let win = trusted_caller_window(&webview, &state)?;
    let (url, png_bytes, initial_dir) = {
        let browser = state.browser.lock().expect("shell state lock poisoned");
        let inner = browser
            .windows
            .get(&win)
            .ok_or_else(|| "window is unavailable".to_string())?;
        let qr = inner
            .snapshot
            .qr_dialog
            .as_ref()
            .ok_or_else(|| "no active QR dialog to save".to_string())?;
        let png = inner
            .pending_qr_png
            .clone()
            .ok_or_else(|| "no pending QR image data available".to_string())?;
        let dir = browser
            .preferences
            .resolved_download_dir(default_downloads_dir());
        (qr.url.clone(), png, dir)
    };

    let suggested = suggested_qr_filename(&url);
    let chosen = pick_qr_save_path(&app, &win, suggested, initial_dir).await?;
    focus_trusted_shell(&app, &win);

    let Some(mut dest_path) = chosen else {
        return Ok(false);
    };
    if dest_path.extension().is_none() {
        dest_path.set_extension("png");
    }

    tauri::async_runtime::spawn_blocking(move || write_file_atomic(&dest_path, &png_bytes))
        .await
        .map_err(|err| format!("QR save worker failed: {err}"))?
        .map_err(|err| format!("failed to save QR image: {err}"))?;

    Ok(true)
}

#[cfg(target_os = "linux")]
fn copy_qr_png_to_clipboard(png_bytes: &[u8]) -> Result<(), String> {
    let pixbuf = gdk::gdk_pixbuf::Pixbuf::from_read(std::io::Cursor::new(png_bytes.to_vec()))
        .map_err(|err| format!("failed to decode QR image for clipboard: {err}"))?;
    let clipboard = gtk::Clipboard::get(&gdk::SELECTION_CLIPBOARD);
    clipboard.set_image(&pixbuf);
    clipboard.store();
    Ok(())
}

#[cfg(not(target_os = "linux"))]
fn copy_qr_png_to_clipboard(png_bytes: &[u8]) -> Result<(), String> {
    platform::copy_png_to_clipboard(png_bytes)
}

fn open_page_qr_dialog_internal(
    app: &AppHandle,
    state: &ShellState,
    win: &str,
) -> Result<ShellSnapshot, String> {
    let (tab_id, url) = {
        let browser = state.browser.lock().expect("shell state lock poisoned");
        let inner = browser
            .windows
            .get(win)
            .ok_or_else(|| "window is unavailable".to_string())?;
        if !matches!(inner.snapshot.active_page, ShellPage::Web) {
            return Err("Open a website to create a QR code for this page.".to_string());
        }
        let parsed = Url::parse(inner.snapshot.navigation.url.trim())
            .map_err(|_| "Current page URL is invalid for QR generation.".to_string())?;
        (inner.snapshot.active_tab, parsed)
    };
    open_qr_dialog_for_link(app, state, win, tab_id, &url)
}

#[tauri::command]
fn copy_qr_image(
    webview: Webview,
    app: AppHandle,
    state: State<'_, ShellState>,
) -> Result<bool, String> {
    let win = trusted_caller_window(&webview, &state)?;
    let png_bytes = {
        let browser = state.browser.lock().expect("shell state lock poisoned");
        let inner = browser
            .windows
            .get(&win)
            .ok_or_else(|| "window is unavailable".to_string())?;
        inner
            .pending_qr_png
            .clone()
            .ok_or_else(|| "no pending QR image data available".to_string())?
    };
    run_on_gtk_main_sync(&app, move || copy_qr_png_to_clipboard(&png_bytes))?;
    Ok(true)
}

#[tauri::command]
fn open_page_qr_dialog(
    webview: Webview,
    app: AppHandle,
    state: State<'_, ShellState>,
) -> Result<ShellSnapshot, String> {
    let win = trusted_caller_window(&webview, &state)?;
    open_page_qr_dialog_internal(&app, &state, &win)
}

#[tauri::command]
fn copy_url_as_qr_to_clipboard(
    url: String,
    webview: Webview,
    app: AppHandle,
    state: State<'_, ShellState>,
) -> Result<String, String> {
    let win = trusted_caller_window(&webview, &state)?;
    let trimmed = url.trim();
    let candidate = if trimmed.is_empty() {
        let browser = state.browser.lock().expect("shell state lock poisoned");
        browser
            .windows
            .get(&win)
            .filter(|inner| matches!(inner.snapshot.active_page, ShellPage::Web))
            .map(|inner| inner.snapshot.navigation.url.clone())
            .unwrap_or_default()
    } else {
        trimmed.to_string()
    };
    let parsed = Url::parse(&candidate)
        .or_else(|_| Url::parse(&format!("https://{candidate}")))
        .map_err(|_| {
            "Enter or select a valid HTTP/HTTPS link to turn into a QR code.".to_string()
        })?;
    let generated = generate_qr_for_url(&parsed)?;
    let png = generated.png_bytes;
    run_on_gtk_main_sync(&app, move || copy_qr_png_to_clipboard(&png))?;
    Ok(generated.url)
}

#[cfg(target_os = "linux")]
async fn pick_save_page_path(
    app: &AppHandle,
    win: &str,
    suggested_filename: String,
    initial_dir: Option<PathBuf>,
) -> Result<Option<PathBuf>, String> {
    pick_local_file(
        app,
        win,
        "Save Page As — Nimble",
        gtk::FileChooserAction::Save,
        "Save",
        move |chooser| {
            use gtk::prelude::FileChooserExt;

            chooser.set_do_overwrite_confirmation(true);
            chooser.set_current_name(&suggested_filename);
            if let Some(dir) = initial_dir {
                let _ = chooser.set_current_folder(dir);
            }
            let mhtml = gtk::FileFilter::new();
            mhtml.set_name(Some("Web Archive, single file (*.mhtml)"));
            mhtml.add_pattern("*.mhtml");
            mhtml.add_pattern("*.mht");
            chooser.add_filter(mhtml);

            let html = gtk::FileFilter::new();
            html.set_name(Some("Webpage, HTML only (*.html)"));
            html.add_mime_type("text/html");
            html.add_pattern("*.html");
            html.add_pattern("*.htm");
            chooser.add_filter(html);
        },
    )
    .await
}

#[cfg(not(target_os = "linux"))]
async fn pick_save_page_path(
    app: &AppHandle,
    _win: &str,
    suggested_filename: String,
    initial_dir: Option<PathBuf>,
) -> Result<Option<PathBuf>, String> {
    use tauri_plugin_dialog::DialogExt;

    let app_handle = app.clone();
    tauri::async_runtime::spawn_blocking(move || {
        let mut builder = app_handle
            .dialog()
            .file()
            .set_title("Save Page As — Nimble")
            .set_file_name(&suggested_filename)
            .add_filter("Webpage", &["html", "htm"]);
        if let Some(dir) = initial_dir.filter(|d| d.is_dir()) {
            builder = builder.set_directory(dir);
        }
        Ok(builder
            .blocking_save_file()
            .and_then(|fp| fp.into_path().ok()))
    })
    .await
    .map_err(|err| format!("Save Page As dialog task failed: {err}"))?
}

#[tauri::command]
async fn save_page_as(
    webview: Webview,
    app: AppHandle,
    state: State<'_, ShellState>,
) -> Result<Option<String>, String> {
    let win = trusted_caller_window(&webview, &state)?;
    let (pdf_source, tab_id, title, url_opt, initial_dir) = {
        let browser = state.browser.lock().expect("shell state lock poisoned");
        let inner = browser
            .windows
            .get(&win)
            .ok_or_else(|| "window is unavailable".to_string())?;
        let dir = browser
            .preferences
            .resolved_download_dir(default_downloads_dir());
        match &inner.snapshot.active_page {
            ShellPage::PdfViewer { path, filename, .. } => (
                Some((PathBuf::from(path), filename.clone())),
                inner.snapshot.active_tab,
                filename.clone(),
                None,
                dir,
            ),
            ShellPage::Web => {
                let parsed = Url::parse(inner.snapshot.navigation.url.trim())
                    .map_err(|_| "Current page URL is unavailable.".to_string())?;
                (
                    None,
                    inner.snapshot.active_tab,
                    inner.snapshot.navigation.title.clone(),
                    Some(parsed),
                    dir,
                )
            }
            _ => return Err("Only web pages and PDF documents can be saved.".to_string()),
        }
    };

    if let Some((source_pdf, suggested_name)) = pdf_source {
        if !source_pdf.is_file() {
            return Err("PDF file is no longer available.".to_string());
        }
        #[cfg(target_os = "linux")]
        let chosen = pick_local_file(
            &app,
            &win,
            "Save PDF — Nimble",
            gtk::FileChooserAction::Save,
            "Save",
            move |chooser| {
                use gtk::prelude::FileChooserExt;

                chooser.set_do_overwrite_confirmation(true);
                chooser.set_current_name(&suggested_name);
                if let Some(dir) = initial_dir {
                    let _ = chooser.set_current_folder(dir);
                }
                let pdf_filter = gtk::FileFilter::new();
                pdf_filter.set_name(Some("PDF Document (*.pdf)"));
                pdf_filter.add_mime_type("application/pdf");
                pdf_filter.add_pattern("*.pdf");
                chooser.add_filter(pdf_filter);
            },
        )
        .await?;
        #[cfg(not(target_os = "linux"))]
        let chosen: Option<PathBuf> = {
            use tauri_plugin_dialog::DialogExt;

            let app_handle = app.clone();
            tauri::async_runtime::spawn_blocking(move || {
                let mut builder = app_handle
                    .dialog()
                    .file()
                    .set_title("Save PDF — Nimble")
                    .set_file_name(&suggested_name)
                    .add_filter("PDF Document", &["pdf"]);
                if let Some(dir) = initial_dir {
                    builder = builder.set_directory(dir);
                }
                builder
                    .blocking_save_file()
                    .and_then(|fp| fp.into_path().ok())
            })
            .await
            .map_err(|err| format!("save PDF dialog task failed: {err}"))?
        };

        focus_trusted_shell(&app, &win);
        let Some(mut dest_path) = chosen else {
            return Ok(None);
        };
        if dest_path.extension().is_none() {
            dest_path.set_extension("pdf");
        }
        fs::copy(&source_pdf, &dest_path)
            .map_err(|err| format!("failed to save PDF copy: {err}"))?;
        return Ok(Some(dest_path.to_string_lossy().to_string()));
    }

    let url = url_opt.ok_or_else(|| "Current page URL is unavailable.".to_string())?;

    let slug = webapp::sanitize_webapp_slug(&title, &url);
    let default_ext = if cfg!(target_os = "linux") {
        "mhtml"
    } else {
        "html"
    };
    let suggested = format!("{slug}.{default_ext}");
    let chosen = pick_save_page_path(&app, &win, suggested, initial_dir).await?;
    focus_trusted_shell(&app, &win);

    let Some(mut dest_path) = chosen else {
        return Ok(None);
    };
    if dest_path.extension().is_none() {
        dest_path.set_extension(default_ext);
    }

    #[cfg(target_os = "linux")]
    {
        let is_html = dest_path
            .extension()
            .and_then(|e| e.to_str())
            .is_some_and(|e| e.eq_ignore_ascii_case("html") || e.eq_ignore_ascii_case("htm"));
        let win_owned = win.clone();
        let dest_clone = dest_path.clone();
        run_on_gtk_main_sync(&app, move || {
            use webkit2gtk::{SaveMode, WebViewExt};

            let view = CONTENT_LAYERS
                .with(|cell| {
                    cell.borrow()
                        .get(&win_owned)
                        .and_then(|layer| layer.content_views.get(&tab_id).cloned())
                })
                .ok_or_else(|| "Active page view is unavailable.".to_string())?;

            let main = glib::MainContext::default();
            if is_html {
                let res = main
                    .block_on(view.evaluate_javascript_future(
                        "document.documentElement ? document.documentElement.outerHTML : ''",
                        None,
                        None,
                    ))
                    .map_err(|err| format!("failed to read page HTML: {err}"))?;
                let html = format!("<!DOCTYPE html>\n{}", res);
                write_file_atomic(&dest_clone, html.as_bytes())
                    .map_err(|err| format!("failed to write HTML file: {err}"))?;
            } else {
                let gfile = gio::File::for_path(&dest_clone);
                main.block_on(view.save_to_file_future(&gfile, SaveMode::Mhtml))
                    .map_err(|err| format!("failed to save page archive: {err}"))?;
            }
            Ok(())
        })?;
    }

    #[cfg(not(target_os = "linux"))]
    {
        let dest_clone = dest_path.clone();
        let page_url = url.clone();
        tauri::async_runtime::spawn_blocking(move || -> Result<(), String> {
            let bytes = if page_url.scheme() == "file" {
                let local_path = page_url
                    .to_file_path()
                    .map_err(|_| "Current page path is unavailable.".to_string())?;
                fs::read(&local_path).map_err(|err| format!("failed to read local page: {err}"))?
            } else if is_http_or_https_url(&page_url) {
                platform::http_get_bytes(page_url.as_str(), 25 * 1024 * 1024, 15)
                    .map_err(|err| format!("failed to download page HTML: {err}"))?
            } else {
                return Err("This page scheme cannot be saved directly.".to_string());
            };
            write_file_atomic(&dest_clone, &bytes)
                .map_err(|err| format!("failed to write HTML file: {err}"))?;
            Ok(())
        })
        .await
        .map_err(|err| format!("Save Page As task failed: {err}"))??;
    }

    Ok(Some(dest_path.to_string_lossy().to_string()))
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct CreateWebappShortcutRequest {
    name: String,
    standalone_window: bool,
    place_on_desktop: bool,
}

#[tauri::command]
fn create_webapp_shortcut(
    request: CreateWebappShortcutRequest,
    webview: Webview,
    state: State<'_, ShellState>,
) -> Result<String, String> {
    let win = trusted_caller_window(&webview, &state)?;
    let (url, favicon_data_url) = {
        let browser = state.browser.lock().expect("shell state lock poisoned");
        let inner = browser
            .windows
            .get(&win)
            .ok_or_else(|| "window is unavailable".to_string())?;
        if !matches!(inner.snapshot.active_page, ShellPage::Web) {
            return Err("Open a website to create a desktop shortcut.".to_string());
        }
        let parsed = Url::parse(inner.snapshot.navigation.url.trim())
            .map_err(|_| "Current page URL is invalid.".to_string())?;
        let fav = inner.tab_favicons.get(&inner.snapshot.active_tab).cloned();
        (parsed, fav)
    };

    let exe =
        env::current_exe().map_err(|err| format!("failed to resolve Nimble binary: {err}"))?;
    let slug = webapp::sanitize_webapp_slug(&request.name, &url);

    #[cfg(target_os = "windows")]
    {
        let display_name = webapp::sanitize_shortcut_filename(&request.name, &slug);
        let apps_dir = webapp::applications_dir()
            .ok_or_else(|| "Could not locate Start Menu Programs directory.".to_string())?;
        let filename = format!("{display_name}.lnk");
        let start_menu_path = apps_dir.join(&filename);
        webapp::create_windows_shortcut(
            &start_menu_path,
            &exe,
            &url,
            &display_name,
            request.standalone_window,
        )?;
        if request.place_on_desktop
            && let Some(desk_dir) = webapp::desktop_dir()
        {
            let desk_path = desk_dir.join(&filename);
            webapp::create_windows_shortcut(
                &desk_path,
                &exe,
                &url,
                &display_name,
                request.standalone_window,
            )?;
            return Ok(desk_path.to_string_lossy().to_string());
        }
        Ok(start_menu_path.to_string_lossy().to_string())
    }

    #[cfg(target_os = "macos")]
    {
        let display_name = webapp::sanitize_shortcut_filename(&request.name, &slug);
        let apps_dir = webapp::applications_dir()
            .ok_or_else(|| "Could not locate Applications directory.".to_string())?;
        let bundle_name = format!("{display_name}.app");
        let app_bundle_path = apps_dir.join(&bundle_name);
        webapp::create_macos_app_shortcut(
            &app_bundle_path,
            &exe,
            &url,
            &display_name,
            &slug,
            request.standalone_window,
        )?;
        if request.place_on_desktop
            && let Some(desk_dir) = webapp::desktop_dir()
        {
            let desk_path = desk_dir.join(&bundle_name);
            webapp::create_macos_app_shortcut(
                &desk_path,
                &exe,
                &url,
                &display_name,
                &slug,
                request.standalone_window,
            )?;
            return Ok(desk_path.to_string_lossy().to_string());
        }
        Ok(app_bundle_path.to_string_lossy().to_string())
    }

    #[cfg(not(any(target_os = "windows", target_os = "macos")))]
    {
        let mut icon_ref = "nimble".to_string();
        if let Some(data_url) = favicon_data_url
            && let Some(b64) = data_url.strip_prefix("data:image/png;base64,")
            && let Ok(bytes) =
                base64::Engine::decode(&base64::engine::general_purpose::STANDARD, b64)
            && let Some(apps) = webapp::applications_dir()
            && let Some(data_home) = apps.parent()
        {
            let icon_path = data_home
                .join("icons/hicolor/64x64/apps")
                .join(format!("nimble-webapp-{slug}.png"));
            if write_file_atomic(&icon_path, &bytes).is_ok() {
                icon_ref = icon_path.to_string_lossy().to_string();
            }
        }

        let desktop_contents = webapp::build_webapp_desktop_entry(
            &request.name,
            &url,
            &exe,
            &icon_ref,
            request.standalone_window,
        )?;

        let apps_dir = webapp::applications_dir()
            .ok_or_else(|| "Could not locate applications directory.".to_string())?;
        let filename = format!("nimble-webapp-{slug}.desktop");
        let app_desktop_path = apps_dir.join(&filename);
        webapp::write_desktop_file(&app_desktop_path, &desktop_contents, false)?;

        if request.place_on_desktop
            && let Some(desk_dir) = webapp::desktop_dir()
        {
            let desk_path = desk_dir.join(&filename);
            webapp::write_desktop_file(&desk_path, &desktop_contents, true)?;
            return Ok(desk_path.to_string_lossy().to_string());
        }

        Ok(app_desktop_path.to_string_lossy().to_string())
    }
}

#[tauri::command]
fn set_chrome_input_region(
    rects: Vec<LogicalRect>,
    suggestions_open: Option<bool>,
    tab_ui: Option<TabUi>,
    tab_drop_slots: Option<Vec<TabDropSlot>>,
    webview: Webview,
    app: AppHandle,
    state: State<'_, ShellState>,
) -> Result<(), String> {
    let win = trusted_caller_window(&webview, &state)?;
    if rects.len() > 16 {
        return Err("invalid browser chrome input region".to_string());
    }
    let (changed_bounds, opening_tab_ui, non_linux_layer_changed) = {
        let mut browser = state.browser.lock().expect("shell state lock poisoned");
        let inner = browser
            .windows
            .get_mut(&win)
            .ok_or("window is unavailable")?;
        let prev = chrome_surface_bounds(&inner.snapshot);
        let prev_tab_ui = inner.snapshot.tab_ui;
        let prev_suggestions_open = inner.suggestions_open;
        inner.chrome_rects = rects;
        if let Some(mut slots) = tab_drop_slots {
            slots.truncate(128);
            slots
                .retain(|slot| slot.index < inner.snapshot.tabs.len() && slot.midpoint.is_finite());
            inner.tab_drop_slots = slots;
        }
        let opening = inner.snapshot.tab_ui.is_none()
            && tab_ui.is_some_and(|ui| ui != TabUi::DefaultBrowserPrompt);
        inner.snapshot.tab_ui = tab_ui;
        if let Some(open) = suggestions_open {
            inner.suggestions_open = open;
        }
        let next = chrome_surface_bounds(&inner.snapshot);
        let layer_changed = prev != next
            || prev_tab_ui != inner.snapshot.tab_ui
            || prev_suggestions_open != inner.suggestions_open;
        ((prev != next).then_some(next), opening, layer_changed)
    };
    #[cfg(target_os = "linux")]
    {
        let _ = non_linux_layer_changed;
        if let Some(bounds) = changed_bounds {
            apply_webview_bounds(&app, &topbar_label_for_window(&win), bounds)?;
        }
        sync_chrome_input_from_state(&app, &win);
    }
    #[cfg(not(target_os = "linux"))]
    {
        let _ = changed_bounds;
        if non_linux_layer_changed {
            schedule_non_linux_layers(&app, &win);
        }
    }
    if opening_tab_ui
        && app
            .get_window(&win)
            .is_some_and(|window| window.is_focused().unwrap_or(false))
    {
        focus_trusted_shell(&app, &win);
    }
    Ok(())
}

pub(crate) fn sync_chrome_input_from_state(app: &AppHandle, win: &str) {
    let Some(topbar) = app.get_webview(&topbar_label_for_window(win)) else {
        return;
    };
    let state = app.state::<ShellState>();
    let (snapshot, mut rects) = {
        let browser = state.browser.lock().expect("shell state lock poisoned");
        let Some(inner) = browser.windows.get(win) else {
            return;
        };
        (inner.snapshot.clone(), inner.chrome_rects.clone())
    };
    let viewport = snapshot.viewport;
    let page_top = snapshot.content_rect.y;
    let split = snapshot.visible_split();
    let modal = snapshot.qr_dialog.is_some()
        || snapshot
            .tab_ui
            .is_some_and(|ui| ui != TabUi::DefaultBrowserPrompt)
        || snapshot.close_window_prompt.is_some();
    let active_unloaded = snapshot
        .tabs
        .iter()
        .any(|t| t.id == snapshot.active_tab && t.is_unloaded);
    if modal || ((snapshot.active_page.is_internal() || active_unloaded) && split.is_none()) {
        let _ = set_native_chrome_input(&topbar, viewport, page_top, None);
        return;
    }
    let base_content = tab_layout::content_rect_for_layout(
        viewport.width,
        viewport.height,
        snapshot.browser_layout,
        snapshot.preferences.vertical_tabs,
        snapshot.tabs.len(),
        snapshot.fullscreen,
        snapshot.app_mode,
    );
    let y_shift = if snapshot.fullscreen {
        layout::PAGE_TOP
    } else {
        0.0
    };
    let is_docked = snapshot.browser_layout.is_docked() && !snapshot.app_mode;
    if rects.is_empty() && snapshot.tools_visible && (!is_docked || snapshot.fullscreen) {
        let toolbar = compute_toolbar_input_rect(base_content.width);
        rects.push(LogicalRect {
            x: base_content.x + toolbar.x,
            y: (toolbar.y - y_shift).max(0.0),
            ..toolbar
        });
    }
    for rect in [
        snapshot
            .sidebar_surface_visible
            .then_some(snapshot.sidebar_rect),
        snapshot
            .popup_surface_visible
            .then_some(snapshot.popup_rect),
    ]
    .into_iter()
    .flatten()
    {
        let hit = compute_panel_input_rect(rect);
        rects.push(LogicalRect {
            x: rect.x + hit.x,
            y: rect.y + hit.y,
            ..hit
        });
    }
    if snapshot.find_in_page.visible {
        let mut find_rect = compute_find_bar_rect_with_top(viewport.width, base_content.y);
        if snapshot.fullscreen {
            find_rect.y = 8.0;
        }
        rects.push(find_rect);
    }
    if snapshot.preferences.vertical_tabs && !snapshot.fullscreen {
        rects.push(LogicalRect {
            x: 0.0,
            y: page_top,
            width: rail_width(viewport.width),
            height: viewport.height - page_top,
        });
    }
    if let Some(split) = split {
        let (left, right) = split.bounds(snapshot.content_rect);
        rects.push(LogicalRect {
            x: left.x + left.width,
            width: right.x - left.x - left.width,
            ..left
        });
        for (id, pane) in [(split.left, left), (split.right, right)] {
            if snapshot
                .tabs
                .iter()
                .any(|tab| tab.id == id && tab.page_kind == "new-tab")
            {
                rects.push(pane);
            }
        }
    }
    if let Some(ref inspector) = snapshot.inspector {
        if let Some(divider) = inspector.divider_rect {
            rects.push(divider);
        }
        if let Some(controls) = inspector.controls_rect {
            rects.push(controls);
        }
    }
    let _ = set_native_chrome_input(&topbar, viewport, page_top, Some(rects));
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
            let strip_h = page_top.round().max(0.0) as i32;
            let region = if strip_h > 0 {
                let strip = RectangleInt::new(0, 0, vw as i32, strip_h);
                Region::create_rectangle(&strip)
            } else {
                Region::create()
            };
            for rect in rects {
                if !rect.x.is_finite()
                    || !rect.y.is_finite()
                    || !rect.width.is_finite()
                    || !rect.height.is_finite()
                {
                    continue;
                }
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

fn toggle_fullscreen_for_window(
    app: &AppHandle,
    state: &ShellState,
    win: &str,
) -> Result<(), String> {
    static LAST_TOGGLE: OnceLock<Mutex<HashMap<String, Instant>>> = OnceLock::new();
    let now = Instant::now();
    {
        let mut map = LAST_TOGGLE
            .get_or_init(|| Mutex::new(HashMap::new()))
            .lock()
            .expect("fullscreen toggle debounce lock poisoned");
        if map
            .get(win)
            .is_some_and(|prev| now.saturating_duration_since(*prev) < Duration::from_millis(200))
        {
            return Ok(());
        }
        map.insert(win.to_string(), now);
    }

    let window = app.get_window(win).ok_or("window is unavailable")?;
    let current_fs = state
        .snapshot_for(win)
        .map(|s| s.fullscreen)
        .unwrap_or_else(|| window.is_fullscreen().unwrap_or(false));
    let next_fs = !current_fs;

    #[cfg(target_os = "linux")]
    {
        // Request the OS/compositor fullscreen transition FIRST so `connect_window_state_event`
        // + `connect_size_allocate` apply the new fullscreen state and window dimensions in one
        // atomic layout pass (eliminating the pre-transition double-resize flicker).
        let win_handle = window.clone();
        let app_fallback = app.clone();
        let win_fallback = win.to_string();
        let _ = app.run_on_main_thread(move || {
            use gtk::prelude::GtkWindowExt;
            if let Ok(gtk_win) = win_handle.gtk_window() {
                if next_fs {
                    gtk_win.fullscreen();
                } else {
                    gtk_win.unfullscreen();
                }
            } else {
                let _ = win_handle.set_fullscreen(next_fs);
            }
            // Safety fallback for WMs that do not emit `window_state_event` promptly.
            glib::timeout_add_local_once(Duration::from_millis(140), move || {
                let state = app_fallback.state::<ShellState>();
                if state.snapshot_for(&win_fallback).map(|s| s.fullscreen) != Some(next_fs) {
                    update_shell_viewport_and_fullscreen(
                        &app_fallback,
                        &win_fallback,
                        None,
                        Some(next_fs),
                    );
                }
            });
        });
    }
    #[cfg(not(target_os = "linux"))]
    {
        // Toggle native fullscreen BEFORE syncing shell bounds so the updated inner size and
        // fullscreen layout commit together in a single surface pass without double-resize flicker.
        window.set_fullscreen(next_fs).map_err(|e| e.to_string())?;
        let updated_viewport = window.inner_size().ok().map(|size| {
            let scale = window.scale_factor().unwrap_or(1.0);
            let chrome_scale = resolve_windows_chrome_scale(&window);
            platform::webview::effective_shell_viewport(
                size.width,
                size.height,
                scale,
                chrome_scale,
            )
        });
        update_shell_viewport_and_fullscreen(app, win, updated_viewport, Some(next_fs));
    }

    Ok(())
}

#[tauri::command]
async fn window_action(
    action: WindowAction,
    webview: Webview,
    app: AppHandle,
) -> Result<(), String> {
    let win = trusted_caller_window_from_app(&webview, &app)?;
    run_webview_command(app, move |app| {
        let state = app.state::<ShellState>();
        let window = app.get_window(&win).ok_or("window is unavailable")?;
        let result = match action {
            WindowAction::Minimize => window.minimize(),
            WindowAction::Maximize if window.is_maximized().unwrap_or(false) => window.unmaximize(),
            WindowAction::Maximize => window.maximize(),
            WindowAction::ToggleFullscreen => {
                return toggle_fullscreen_for_window(app, &state, &win);
            }
            WindowAction::Close => window.close(),
            WindowAction::Drag => window.start_dragging(),
            WindowAction::NewPrivate => return private::open(app, &state, &win),
            WindowAction::BlockPrivateThirdPartyCookies
            | WindowAction::AllowPrivateThirdPartyCookies => {
                #[cfg(target_os = "linux")]
                return private::set_cookie_policy(
                    app,
                    &state,
                    &win,
                    matches!(action, WindowAction::BlockPrivateThirdPartyCookies),
                );
                #[cfg(not(target_os = "linux"))]
                {
                    let blocked = matches!(action, WindowAction::BlockPrivateThirdPartyCookies);
                    {
                        let mut browser = state.browser.lock().expect("shell state lock poisoned");
                        let id = browser
                            .profile_for(&win)?
                            .ok_or("Cookie control is available in private windows")?;
                        let session = browser
                            .private_session
                            .as_mut()
                            .filter(|s| s.id == id)
                            .ok_or("private session has ended")?;
                        session.block_third_party_cookies = blocked;
                    }
                    sync_shared_mutation_and_broadcast(app, &state, &win, |_| {});
                    return Ok(());
                }
            }
        };
        result.map_err(|error| error.to_string())
    })
    .await
}

fn focus_address_bar(app: &AppHandle, win: &str) {
    let state = app.state::<ShellState>();
    sync_shell_after_mutation(app, &state, win, |inner| {
        inner.tools_requested = true;
        inner.snapshot.active_overlay = None;
    });
    send_address_focus(app, win);
}

fn send_address_focus(app: &AppHandle, win: &str) {
    #[cfg(target_os = "linux")]
    {
        let w = win.to_string();
        let _ = app.run_on_main_thread(move || enforce_chrome_z_order(&w));
    }

    let topbar_label = topbar_label_for_window(win);
    if let Some(topbar) = app.get_webview(&topbar_label) {
        let _ = topbar.set_focus();
    }
    let _ = app.emit_to(
        &topbar_label,
        SHELL_FOCUS_EVENT,
        FocusDirective {
            target: "address-bar".to_string(),
        },
    );
}

fn toggle_tools(app: &AppHandle, win: &str) {
    let state = app.state::<ShellState>();
    let Some(snapshot) = sync_shell_after_mutation(app, &state, win, |inner| {
        inner.tools_requested = !inner.snapshot.tools_visible;
        inner.snapshot.active_overlay = None;
    }) else {
        return;
    };
    if snapshot.tools_visible {
        send_address_focus(app, win);
    } else if !snapshot.active_page.is_internal() {
        focus_content_tab(app, win, snapshot.active_tab);
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum EscapeAction {
    CloseQrDialog,
    PropagateToFocusedWidget,
    CloseFindInPage,
    DismissOverlayOrTools,
}

fn decide_escape_action(
    qr_dialog_open: bool,
    find_visible: bool,
    active_overlay: Option<ActiveOverlay>,
    tools_visible: bool,
    suggestions_open: bool,
    shell_has_focus: bool,
) -> EscapeAction {
    if qr_dialog_open {
        return EscapeAction::CloseQrDialog;
    }
    if suggestions_open
        && shell_has_focus
        && tools_visible
        && active_overlay.is_none()
        && !find_visible
    {
        return EscapeAction::PropagateToFocusedWidget;
    }
    if find_visible {
        return EscapeAction::CloseFindInPage;
    }
    if active_overlay.is_some() || tools_visible {
        return EscapeAction::DismissOverlayOrTools;
    }
    EscapeAction::PropagateToFocusedWidget
}

#[cfg(target_os = "linux")]
fn is_shell_focused(gtk_window: &gtk::ApplicationWindow, win: &str) -> bool {
    use gtk::prelude::{Cast, GtkWindowExt, WidgetExt};
    CONTENT_LAYERS.with(|cell| {
        cell.borrow().get(win).is_some_and(|layer| {
            if layer.topbar.has_focus() || layer.topbar.is_focus() {
                return true;
            }
            gtk_window.focused_widget().is_some_and(|focused| {
                focused == *layer.topbar.upcast_ref::<gtk::Widget>()
                    || focused.is_ancestor(&layer.topbar)
            })
        })
    })
}

#[cfg(target_os = "linux")]
fn is_inspector_focused(gtk_window: &gtk::ApplicationWindow, win: &str) -> bool {
    use gtk::prelude::{Cast, GtkWindowExt, WidgetExt};
    CONTENT_LAYERS.with(|cell| {
        cell.borrow().get(win).is_some_and(|layer| {
            if !layer.inspector_dock.is_visible() {
                return false;
            }
            gtk_window.focused_widget().is_some_and(|focused| {
                focused == *layer.inspector_dock.upcast_ref::<gtk::Widget>()
                    || focused.is_ancestor(&layer.inspector_dock)
            })
        })
    })
}

#[cfg(target_os = "linux")]
fn attach_window_shortcuts(app: &AppHandle, win: &str, window: &tauri::Window) {
    use gdk::keys::{Key, constants as keys};
    use gtk::prelude::{EventControllerExt, WidgetExt};
    use std::cell::Cell;

    let Ok(gtk_window) = window.gtk_window() else {
        return;
    };
    let last_super_tap = Rc::new(Cell::new(None::<Instant>));
    let super_pressed = Rc::new(Cell::new(false));
    let floating_shortcut_held = Rc::new(Cell::new(false));
    let controller = gtk::EventControllerKey::new(&gtk_window);
    controller.set_propagation_phase(gtk::PropagationPhase::Capture);
    let app_handle = app.clone();
    let win_label = win.to_string();
    let gtk_window_for_keys = gtk_window.clone();
    controller.connect_key_pressed({
        let last_super_tap = Rc::clone(&last_super_tap);
        let super_pressed = Rc::clone(&super_pressed);
        let floating_shortcut_held = Rc::clone(&floating_shortcut_held);
        let w = win_label.clone();
        let gtk_window = gtk_window_for_keys;
        move |_, keyval, _keycode, state| {
            let key = Key::from(keyval);
            let mods = state & gtk::accelerator_get_default_mod_mask();
            if matches!(key, keys::Super_L | keys::Super_R) {
                if mods.is_empty() {
                    super_pressed.set(true);
                }
                return false;
            }
            super_pressed.set(false);
            last_super_tap.set(None);

            let shell_state = app_handle.state::<ShellState>();
            let (is_recording_shortcut, tab_ui_open, bm_shortcuts, prefs) = {
                let browser = shell_state
                    .browser
                    .lock()
                    .expect("shell state lock poisoned");
                let tab_ui = browser
                    .windows
                    .get(&w)
                    .is_some_and(|inner| inner.snapshot.tab_ui.is_some());
                (
                    browser.shortcut_recording,
                    tab_ui,
                    browser.bettermarks.shortcuts(),
                    browser.preferences_for(&w).clone(),
                )
            };

            // While the user is recording a custom shortcut inside the shell (Settings or
            // BetterMarks), let every keystroke flow directly to the shortcut recorder without
            // GTK intercepting it.
            if is_recording_shortcut && is_shell_focused(&gtk_window, &w) {
                return false;
            }

            let ctrl_held = mods.contains(gdk::ModifierType::CONTROL_MASK);
            let shift_held = mods.contains(gdk::ModifierType::SHIFT_MASK);
            let alt_held = mods.contains(gdk::ModifierType::MOD1_MASK);
            let super_held = mods.contains(gdk::ModifierType::SUPER_MASK)
                || mods.contains(gdk::ModifierType::META_MASK);
            let key_name = key.name();
            let key_str = key_name.as_deref().unwrap_or("");
            let matches_action = |action: &str| -> bool {
                !key_str.is_empty()
                    && matches_shortcut_combo(
                        prefs.effective_shortcut(action),
                        ctrl_held,
                        shift_held,
                        alt_held,
                        super_held,
                        key_str,
                    )
            };

            // Built-in BetterMarks shortcuts take precedence over default browser shortcuts so
            // any user-remapped combo (e.g. Ctrl+S, Ctrl+D, Alt+K, Ctrl+Shift+1, Ctrl+/) works
            // reliably across both web pages and the browser shell.
            if !(tab_ui_open && is_shell_focused(&gtk_window, &w)) && !key_str.is_empty() {
                let bm_target = if matches_shortcut_combo(
                    &bm_shortcuts._execute_action,
                    ctrl_held,
                    shift_held,
                    alt_held,
                    super_held,
                    key_str,
                ) {
                    Some("ext:bettermarks:toggle")
                } else if matches_shortcut_combo(
                    &bm_shortcuts.trigger_bookmark,
                    ctrl_held,
                    shift_held,
                    alt_held,
                    super_held,
                    key_str,
                ) {
                    Some("ext:bettermarks:categorize")
                } else if matches_shortcut_combo(
                    &bm_shortcuts.bookmark_all_tabs,
                    ctrl_held,
                    shift_held,
                    alt_held,
                    super_held,
                    key_str,
                ) {
                    Some("ext:bettermarks:bookmark-all")
                } else {
                    None
                };

                if let Some(target) = bm_target {
                    let topbar_label = topbar_label_for_window(&w);
                    if let Some(topbar) = app_handle.get_webview(&topbar_label) {
                        let _ = topbar.set_focus();
                    }
                    let _ = app_handle.emit_to(
                        &topbar_label,
                        SHELL_FOCUS_EVENT,
                        FocusDirective {
                            target: target.to_string(),
                        },
                    );
                    return true;
                }
            }

            let ctrl = mods == gdk::ModifierType::CONTROL_MASK;
            let alt = mods == gdk::ModifierType::MOD1_MASK;
            let ctrl_shift =
                mods == (gdk::ModifierType::CONTROL_MASK | gdk::ModifierType::SHIFT_MASK);
            if matches_action("toggle-fullscreen")
                || (!prefs.is_shortcut_custom("toggle-fullscreen")
                    && alt
                    && matches!(key, keys::f | keys::F))
            {
                let app_fs = app_handle.clone();
                let w_fs = w.clone();
                glib::idle_add_local_once(move || {
                    let shell_state = app_fs.state::<ShellState>();
                    let _ = toggle_fullscreen_for_window(&app_fs, &shell_state, &w_fs);
                });
                return true;
            }
            if matches_action("save-page-as") {
                let topbar_label = topbar_label_for_window(&w);
                let _ = app_handle.emit_to(
                    &topbar_label,
                    SHELL_FOCUS_EVENT,
                    FocusDirective {
                        target: "save-page-as".to_string(),
                    },
                );
                return true;
            }
            if matches_action("new-private-window") {
                let app = app_handle.clone();
                let source = w.clone();
                glib::idle_add_local_once(move || {
                    let state = app.state::<ShellState>();
                    let _ = private::open(&app, &state, &source);
                });
                return true;
            }
            if matches_action("task-manager") {
                let topbar_label = topbar_label_for_window(&w);
                if let Some(topbar) = app_handle.get_webview(&topbar_label) {
                    let _ = topbar.set_focus();
                }
                let _ = app_handle.emit_to(
                    &topbar_label,
                    SHELL_FOCUS_EVENT,
                    FocusDirective {
                        target: "task-manager".to_string(),
                    },
                );
                return true;
            }
            if tab_ui_open && is_shell_focused(&gtk_window, &w) {
                return false;
            }

            let inspector_focused = is_inspector_focused(&gtk_window, &w);
            if !inspector_focused
                && is_floating_controls_shortcut_for_os(
                    false, ctrl_held, shift_held, alt_held, super_held, key_str,
                )
            {
                if !floating_shortcut_held.replace(true) {
                    trigger_floating_controls_shortcut(&app_handle, &w);
                }
                return true;
            }

            if matches_action("focus-address-bar") {
                focus_address_bar(&app_handle, &w);
                return true;
            }
            if !inspector_focused && !is_shell_focused(&gtk_window, &w) {
                let nav_back = matches_action("navigate-back")
                    || (!prefs.is_shortcut_custom("navigate-back") && alt && key == keys::Left);
                let nav_forward = matches_action("navigate-forward")
                    || (!prefs.is_shortcut_custom("navigate-forward") && alt && key == keys::Right);
                if nav_back || nav_forward {
                    let shell_state = app_handle.state::<ShellState>();
                    if let Some(snap) = shell_state.snapshot_for(&w)
                        && !snap.active_page.is_internal()
                    {
                        with_linux_content_tab(&app_handle, &w, snap.active_tab, move |wv| {
                            use webkit2gtk::WebViewExt;
                            if nav_back {
                                if wv.can_go_back() {
                                    wv.go_back();
                                }
                            } else if wv.can_go_forward() {
                                wv.go_forward();
                            }
                        });
                        return true;
                    }
                }
            }
            if matches_action("hard-reload") {
                let shell_state = app_handle.state::<ShellState>();
                let _ = reload_window_tab(&app_handle, &shell_state, &w, None, true);
                return true;
            }
            if matches_action("reload") {
                let shell_state = app_handle.state::<ShellState>();
                let _ = reload_window_tab(&app_handle, &shell_state, &w, None, false);
                return true;
            }
            if matches_action("delete-browsing-data") {
                let topbar_label = topbar_label_for_window(&w);
                if let Some(topbar) = app_handle.get_webview(&topbar_label) {
                    let _ = topbar.set_focus();
                }
                let _ = app_handle.emit_to(
                    &topbar_label,
                    SHELL_FOCUS_EVENT,
                    FocusDirective {
                        target: "delete-browsing-data".to_string(),
                    },
                );
                return true;
            }
            if matches_action("next-tab") {
                let _ = change_tab(&app_handle, &w, TabAction::Next);
                return true;
            }
            if matches_action("prev-tab") {
                let _ = change_tab(&app_handle, &w, TabAction::Prev);
                return true;
            }
            if matches_action("reopen-closed-tab") {
                let _ = change_tab(&app_handle, &w, TabAction::ReopenClosed);
                return true;
            }
            if matches_action("new-tab") {
                let _ = change_tab(&app_handle, &w, TabAction::New);
                return true;
            }
            if matches_action("close-tab") {
                if let Some(id) = app_handle
                    .state::<ShellState>()
                    .snapshot_for(&w)
                    .map(|s| s.active_tab)
                {
                    let _ = change_tab(&app_handle, &w, TabAction::Close { id });
                }
                return true;
            }
            if matches_action("open-history") {
                let shell_state = app_handle.state::<ShellState>();
                let _ =
                    open_internal_singleton_tab(&app_handle, &shell_state, &w, ShellPage::History);
                return true;
            }
            if matches_action("open-downloads") {
                let shell_state = app_handle.state::<ShellState>();
                let _ = open_internal_singleton_tab(
                    &app_handle,
                    &shell_state,
                    &w,
                    ShellPage::Downloads,
                );
                return true;
            }
            if matches_action("open-settings") {
                let shell_state = app_handle.state::<ShellState>();
                let _ =
                    open_internal_singleton_tab(&app_handle, &shell_state, &w, ShellPage::Settings);
                return true;
            }
            let capture_zoom = |action: &str| -> bool {
                let shell_state = app_handle.state::<ShellState>();
                let (active_is_internal, active_is_pdf) = shell_state
                    .snapshot_for(&w)
                    .map(|snap| {
                        (
                            snap.active_page.is_internal(),
                            matches!(snap.active_page, ShellPage::PdfViewer { .. }),
                        )
                    })
                    .unwrap_or((true, false));
                should_capture_zoom_shortcut_natively(
                    active_is_internal,
                    active_is_pdf,
                    is_shell_focused(&gtk_window, &w),
                    inspector_focused,
                    prefs.is_shortcut_custom(action),
                )
            };
            if matches_action("zoom-in")
                || (!prefs.is_shortcut_custom("zoom-in")
                    && (ctrl || ctrl_shift)
                    && matches!(key, keys::plus | keys::equal | keys::KP_Add))
            {
                if !capture_zoom("zoom-in") {
                    return false;
                }
                let shell_state = app_handle.state::<ShellState>();
                if window_has_active_pdf(&shell_state, &w) {
                    emit_pdf_zoom_event(
                        &app_handle,
                        &w,
                        PdfZoomEvent::Step {
                            action: ZoomAction::In,
                            x: None,
                            y: None,
                        },
                    );
                } else {
                    let _ = apply_tab_zoom(&app_handle, &shell_state, &w, ZoomAction::In);
                }
                return true;
            }
            if matches_action("zoom-out") {
                if !capture_zoom("zoom-out") {
                    return false;
                }
                let shell_state = app_handle.state::<ShellState>();
                if window_has_active_pdf(&shell_state, &w) {
                    emit_pdf_zoom_event(
                        &app_handle,
                        &w,
                        PdfZoomEvent::Step {
                            action: ZoomAction::Out,
                            x: None,
                            y: None,
                        },
                    );
                } else {
                    let _ = apply_tab_zoom(&app_handle, &shell_state, &w, ZoomAction::Out);
                }
                return true;
            }
            if matches_action("zoom-reset") {
                if !capture_zoom("zoom-reset") {
                    return false;
                }
                let shell_state = app_handle.state::<ShellState>();
                if window_has_active_pdf(&shell_state, &w) {
                    emit_pdf_zoom_event(
                        &app_handle,
                        &w,
                        PdfZoomEvent::Step {
                            action: ZoomAction::Reset,
                            x: None,
                            y: None,
                        },
                    );
                } else {
                    let _ = apply_tab_zoom(&app_handle, &shell_state, &w, ZoomAction::Reset);
                }
                return true;
            }
            if matches_action("web-inspector")
                || (!prefs.is_shortcut_custom("web-inspector")
                    && ctrl_shift
                    && matches!(key, keys::i | keys::I))
            {
                let shell_state = app_handle.state::<ShellState>();
                let _ = toggle_or_open_inspector(&app_handle, &shell_state, &w, true);
                return true;
            }
            if matches_action("find-in-page") && !inspector_focused {
                let shell_state = app_handle.state::<ShellState>();
                let _ = apply_find_in_page(&app_handle, &shell_state, &w, FindAction::Open);
                return true;
            }
            if key == keys::F3 {
                let shell_state = app_handle.state::<ShellState>();
                if shell_state
                    .snapshot_for(&w)
                    .is_some_and(|snap| snap.find_in_page.visible)
                {
                    let action = if mods == gdk::ModifierType::SHIFT_MASK {
                        FindAction::Previous
                    } else if mods.is_empty() {
                        FindAction::Next
                    } else {
                        return false;
                    };
                    let _ = apply_find_in_page(&app_handle, &shell_state, &w, action);
                    return true;
                }
            }
            if mods.is_empty() && key == keys::Escape {
                let shell_state = app_handle.state::<ShellState>();
                let shell_has_focus = is_shell_focused(&gtk_window, &w);
                let decision = {
                    let mut browser = shell_state
                        .browser
                        .lock()
                        .expect("shell state lock poisoned");
                    browser.windows.get_mut(&w).map(|inner| {
                        let action = decide_escape_action(
                            inner.snapshot.qr_dialog.is_some(),
                            inner.snapshot.find_in_page.visible,
                            inner.snapshot.active_overlay,
                            has_dismissable_floating_tools(&inner.snapshot),
                            inner.suggestions_open,
                            shell_has_focus,
                        );
                        // Clear suggestions_open once Escape is handed off to the trusted shell or
                        // when focus has moved away from the shell so stale flags cannot stick.
                        if !shell_has_focus || action == EscapeAction::PropagateToFocusedWidget {
                            inner.suggestions_open = false;
                        }
                        action
                    })
                };
                match decision {
                    Some(EscapeAction::CloseQrDialog) => {
                        let _ = dismiss_qr_dialog_internal(&app_handle, &shell_state, &w);
                        return true;
                    }
                    Some(EscapeAction::CloseFindInPage) => {
                        let _ =
                            apply_find_in_page(&app_handle, &shell_state, &w, FindAction::Close);
                        return true;
                    }
                    Some(EscapeAction::DismissOverlayOrTools) => {
                        dismiss_active_overlay_or_tools(&app_handle, &shell_state, &w);
                        return true;
                    }
                    Some(EscapeAction::PropagateToFocusedWidget) | None => {
                        return false;
                    }
                }
            }
            false
        }
    });
    let app_handle = app.clone();
    controller.connect_key_released({
        let last_super_tap = Rc::clone(&last_super_tap);
        let super_pressed = Rc::clone(&super_pressed);
        let floating_shortcut_held = Rc::clone(&floating_shortcut_held);
        let w = win_label;
        move |_, keyval, _keycode, _| {
            let released = Key::from(keyval);
            if matches!(released, keys::s | keys::S | keys::Alt_L | keys::Alt_R) {
                floating_shortcut_held.set(false);
            }
            if matches!(released, keys::Super_L | keys::Super_R) && super_pressed.replace(false) {
                if last_super_tap
                    .take()
                    .is_some_and(|tap| tap.elapsed() <= SUPER_DOUBLE_TAP)
                {
                    toggle_tools(&app_handle, &w);
                } else {
                    last_super_tap.set(Some(Instant::now()));
                }
            }
        }
    });
    gtk_window.connect_focus_in_event(|_, _| {
        workspace_visibility::resume();
        glib::Propagation::Proceed
    });
    gtk_window.connect_focus_out_event(move |_, _| {
        super_pressed.set(false);
        last_super_tap.set(None);
        floating_shortcut_held.set(false);
        glib::Propagation::Proceed
    });
    gtk_window.connect_destroy(move |_| controller.reset());
}

#[tauri::command]
fn get_shell_state(
    webview: Webview,
    state: State<'_, ShellState>,
) -> Result<ShellSnapshot, String> {
    let win = trusted_caller_window(&webview, &state)?;
    #[cfg(target_os = "windows")]
    {
        let chrome_scale = {
            let browser = state.browser.lock().expect("shell state lock poisoned");
            browser
                .windows
                .get(&win)
                .map(|inner| inner.chrome_scale)
                .unwrap_or(1.0)
        };
        if (chrome_scale - 1.0).abs() > 0.0001 {
            let _ = webview.set_zoom(chrome_scale);
        }
    }
    state
        .snapshot_for(&win)
        .ok_or_else(|| "window is unavailable".to_string())
}

#[tauri::command]
fn toggle_overlay(
    overlay: ActiveOverlay,
    webview: Webview,
    app: AppHandle,
    state: State<'_, ShellState>,
) -> Result<ShellSnapshot, String> {
    let win = trusted_caller_window(&webview, &state)?;
    if overlay == ActiveOverlay::Sidebar {
        state.require_regular(&win)?;
    }
    let profile = state.profile_for(&win)?;
    let current = state
        .snapshot_for(&win)
        .ok_or("window is unavailable")?
        .active_overlay;
    let next = compute_toggled_overlay(current, overlay);
    if next == Some(ActiveOverlay::Downloads) {
        let mut browser = state.browser.lock().expect("shell state lock poisoned");
        browser.edit_downloads(profile, None, |downloads| {
            downloads.prune_older_than_retention(now_epoch_ms());
            downloads.refresh_file_existence();
        });
    }
    apply_overlay_selection(&app, &state, &win, next, next.is_some())
        .ok_or_else(|| "window is unavailable".to_string())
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
    let win = trusted_caller_window(&webview, &state)?;
    let current = state
        .snapshot_for(&win)
        .ok_or("window is unavailable")?
        .active_overlay;
    let next = if open {
        state.require_regular(&win)?;
        Some(ActiveOverlay::Sidebar)
    } else if current == Some(ActiveOverlay::Sidebar) {
        None
    } else {
        current
    };
    apply_overlay_selection(&app, &state, &win, next, open)
        .ok_or_else(|| "window is unavailable".to_string())
}

#[tauri::command]
fn sidebar_transition_finished(
    webview: Webview,
    app: AppHandle,
    state: State<'_, ShellState>,
) -> Result<ShellSnapshot, String> {
    let win = trusted_caller_window(&webview, &state)?;

    let (changed, snapshot) = {
        let mut browser = state.browser.lock().expect("shell state lock poisoned");
        let inner = browser
            .windows
            .get_mut(&win)
            .ok_or("window is unavailable")?;
        if !inner.snapshot.sidebar_open && inner.snapshot.sidebar_surface_visible {
            inner.snapshot.sidebar_surface_visible = false;
            inner.snapshot.revision += 1;
            (true, inner.snapshot.clone())
        } else {
            (false, inner.snapshot.clone())
        }
    };

    if changed {
        #[cfg(target_os = "linux")]
        {
            let chrome_surface = chrome_surface_bounds(&snapshot);
            let topbar_label = topbar_label_for_window(&win);
            let _ = apply_webview_bounds(&app, &topbar_label, chrome_surface);
            sync_chrome_input_from_state(&app, &win);
            backdrop::notify_state_changed(&app, &win);
        }
        #[cfg(not(target_os = "linux"))]
        sync_non_linux_layers(&app, &win);
        emit_shell_state(&app, &win, &snapshot);
    }

    Ok(snapshot)
}

#[tauri::command]
fn popup_transition_finished(
    webview: Webview,
    app: AppHandle,
    state: State<'_, ShellState>,
) -> Result<ShellSnapshot, String> {
    let win = trusted_caller_window(&webview, &state)?;

    let (changed, snapshot) = {
        let mut browser = state.browser.lock().expect("shell state lock poisoned");
        let inner = browser
            .windows
            .get_mut(&win)
            .ok_or("window is unavailable")?;
        if inner.snapshot.active_popup.is_none() && inner.snapshot.popup_surface_visible {
            inner.snapshot.popup_surface_visible = false;
            inner.snapshot.revision += 1;
            (true, inner.snapshot.clone())
        } else {
            (false, inner.snapshot.clone())
        }
    };

    if changed {
        #[cfg(target_os = "linux")]
        {
            let chrome_surface = chrome_surface_bounds(&snapshot);
            let topbar_label = topbar_label_for_window(&win);
            let _ = apply_webview_bounds(&app, &topbar_label, chrome_surface);
            sync_chrome_input_from_state(&app, &win);
            backdrop::notify_state_changed(&app, &win);
        }
        #[cfg(not(target_os = "linux"))]
        sync_non_linux_layers(&app, &win);
        emit_shell_state(&app, &win, &snapshot);
    }

    Ok(snapshot)
}

#[tauri::command]
fn tools_transition_finished(
    webview: Webview,
    app: AppHandle,
    state: State<'_, ShellState>,
) -> Result<ShellSnapshot, String> {
    let win = trusted_caller_window(&webview, &state)?;

    let (changed, snapshot) = {
        let mut browser = state.browser.lock().expect("shell state lock poisoned");
        let inner = browser
            .windows
            .get_mut(&win)
            .ok_or("window is unavailable")?;
        if !inner.snapshot.tools_visible && inner.snapshot.tools_surface_visible {
            inner.snapshot.tools_surface_visible = false;
            inner.snapshot.revision += 1;
            (true, inner.snapshot.clone())
        } else {
            (false, inner.snapshot.clone())
        }
    };

    if changed {
        #[cfg(target_os = "linux")]
        {
            let chrome_surface = chrome_surface_bounds(&snapshot);
            let topbar_label = topbar_label_for_window(&win);
            let _ = apply_webview_bounds(&app, &topbar_label, chrome_surface);
            sync_chrome_input_from_state(&app, &win);
            backdrop::notify_state_changed(&app, &win);
        }
        #[cfg(not(target_os = "linux"))]
        sync_non_linux_layers(&app, &win);
        emit_shell_state(&app, &win, &snapshot);
    }

    Ok(snapshot)
}

#[tauri::command]
fn dismiss_active_overlay(
    webview: Webview,
    app: AppHandle,
    state: State<'_, ShellState>,
) -> Result<ShellSnapshot, String> {
    let win = trusted_caller_window(&webview, &state)?;
    dismiss_active_overlay_or_tools(&app, &state, &win)
        .ok_or_else(|| "window is unavailable".to_string())
}

#[tauri::command]
fn dismiss_popup_outside(
    webview: Webview,
    app: AppHandle,
    state: State<'_, ShellState>,
) -> Result<ShellSnapshot, String> {
    let win = trusted_caller_window(&webview, &state)?;
    let snap = state.snapshot_for(&win).ok_or("window is unavailable")?;
    if snap.active_popup.is_some() {
        return apply_overlay_selection(&app, &state, &win, None, false)
            .ok_or_else(|| "window is unavailable".to_string());
    }
    Ok(snap)
}

#[tauri::command]
fn dismiss_tools_outside(
    webview: Webview,
    app: AppHandle,
    state: State<'_, ShellState>,
) -> Result<ShellSnapshot, String> {
    let win = trusted_caller_window(&webview, &state)?;
    dismiss_tools_and_overlays(&app, &state, &win)
        .ok_or_else(|| "window is unavailable".to_string())
}

#[tauri::command]
async fn navigate_address(
    input: String,
    webview: Webview,
    app: AppHandle,
) -> Result<ShellSnapshot, String> {
    let win = trusted_caller_window_from_app(&webview, &app)?;
    run_webview_command(app, move |app| {
        let state = app.state::<ShellState>();
        let (provider, active_id, bounds, viewport, is_existing_navigated) = {
            let browser = state.browser.lock().expect("shell state lock poisoned");
            let inner = browser.windows.get(&win).ok_or("window is unavailable")?;
            let active_id = inner.snapshot.active_tab;
            (
                inner.snapshot.preferences.search_provider,
                active_id,
                inner.snapshot.tab_bounds(active_id),
                inner.snapshot.viewport,
                inner.navigated_tabs.contains(&active_id),
            )
        };
        let resolved = parse_address_bar_input(&input, provider).map_err(|err| err.to_string())?;
        let target_url = resolved.url().clone();

        if target_url.scheme() == "file"
            && let Ok(local_path) = target_url.to_file_path()
            && is_pdf_path(&local_path)
        {
            return open_pdf_in_tab(app, &state, &win, &local_path);
        }

        let has_tauri_webview = app.get_webview(&content_label(active_id)).is_some();
        #[cfg(target_os = "linux")]
        let has_native_webview =
            is_existing_navigated && has_linux_content_tab(app, &win, active_id);
        #[cfg(not(target_os = "linux"))]
        let has_native_webview = false;

        if has_tauri_webview {
            let existing = app
                .get_webview(&content_label(active_id))
                .ok_or("tab is unavailable")?;
            existing
                .navigate(target_url.clone())
                .map_err(|err| format!("failed to navigate content webview: {err}"))?;
            sync_content_host(app, &win, true, viewport);
            existing.show().map_err(|err| err.to_string())?;
            let _ = existing.set_focus();
        } else if has_native_webview {
            #[cfg(target_os = "linux")]
            {
                let url_str = target_url.to_string();
                sync_content_host(app, &win, true, viewport);
                with_linux_content_tab(app, &win, active_id, move |wv| {
                    use gtk::prelude::WidgetExt;
                    load_uri_allowing_local_html(&wv, &url_str);
                    wv.show();
                    wv.grab_focus();
                });
            }
        } else {
            create_content_view(
                app,
                &win,
                active_id,
                target_url.clone(),
                &state.profile_dir,
                bounds,
                true,
            )?;
            focus_content_tab(app, &win, active_id);
        }

        let snapshot = sync_shell_after_mutation(app, &state, &win, |inner| {
            let prev_host = Url::parse(&inner.snapshot.navigation.url)
                .ok()
                .and_then(|u| u.host_str().map(str::to_string));
            let next_host = target_url.host_str().map(str::to_string);
            if prev_host != next_host {
                inner.tab_favicons.remove(&active_id);
            }
            inner.pending_restore_urls.remove(&active_id);
            inner.navigated_tabs.insert(active_id);
            inner.tab_pages.insert(active_id, ShellPage::Web);
            inner.tab_last_active.insert(active_id, Instant::now());
            inner.suggestions_open = false;
            #[cfg(not(target_os = "linux"))]
            {
                // Immediately dismiss the floating toolbar & overlays after submitting a
                // URL/search on Windows & macOS so the webpage is immediately unobstructed
                // and receives clicks with zero conflict.
                inner.tools_requested = false;
                inner.snapshot.tools_surface_visible = false;
                inner.snapshot.sidebar_surface_visible = false;
                inner.snapshot.popup_surface_visible = false;
                inner.snapshot.active_overlay = None;
            }
            #[cfg(target_os = "linux")]
            if inner.snapshot.active_popup.is_some() || inner.snapshot.sidebar_open {
                inner.snapshot.active_overlay = None;
            }
            inner.snapshot.navigation.url = target_url.to_string();
            inner.snapshot.navigation.is_loading = true;
            inner.snapshot.navigation.load_progress = 0.08;
            inner.snapshot.navigation.security = classify_url_security(target_url.as_str());
            inner.snapshot.navigation.error_summary = None;
        })
        .ok_or("window is unavailable")?;
        #[cfg(not(target_os = "linux"))]
        {
            sync_non_linux_layers(app, &win);
            focus_content_tab(app, &win, active_id);
        }
        persist_regular_window_session(&state, &win);

        Ok(snapshot)
    })
    .await
}

#[tauri::command]
fn query_address_suggestions(
    query: String,
    generation: u64,
    webview: Webview,
    state: State<'_, ShellState>,
) -> Result<AddressSuggestionsResponse, String> {
    let win = trusted_caller_window(&webview, &state)?;

    let now_instant = Instant::now();
    let now_ms = now_epoch_ms();
    let browser = state.browser.lock().expect("shell state lock poisoned");
    let inner = browser.windows.get(&win).ok_or("window is unavailable")?;

    let open_tabs: Vec<SuggestionTabCandidate> = inner
        .snapshot
        .tabs
        .iter()
        .filter(|tab| {
            tab.page_kind == "web" && matches!(tab_page_for(inner, tab.id), ShellPage::Web)
        })
        .map(|tab| {
            let last_active_ms = inner
                .tab_last_active
                .get(&tab.id)
                .map(|instant| {
                    let elapsed_ms =
                        now_instant.saturating_duration_since(*instant).as_millis() as u64;
                    now_ms.saturating_sub(elapsed_ms)
                })
                .unwrap_or(now_ms);
            SuggestionTabCandidate {
                id: tab.id,
                title: tab.title.clone(),
                url: tab.url.clone(),
                favicon_data_url: tab.favicon_data_url.clone(),
                last_active_ms,
            }
        })
        .collect();

    let empty_quick_sites = QuickSiteStore::default();
    let (history_entries, quick_sites, pinned_projects) = if inner.snapshot.private_mode {
        (Vec::new(), &empty_quick_sites, Vec::new())
    } else {
        (
            browser.history.entries(),
            &browser.quick_sites_store,
            browser.pinned_projects.list(),
        )
    };

    Ok(build_address_suggestions(
        &query,
        generation,
        inner.snapshot.active_tab,
        inner.snapshot.active_workspace_id.clone(),
        inner.snapshot.preferences.search_provider,
        &state.home_url,
        &open_tabs,
        &history_entries,
        quick_sites,
        &pinned_projects,
    ))
}

#[tauri::command]
fn navigate_back(
    webview: Webview,
    app: AppHandle,
    state: State<'_, ShellState>,
) -> Result<ShellSnapshot, String> {
    let win = trusted_caller_window(&webview, &state)?;
    let snap = state.snapshot_for(&win).ok_or("window is unavailable")?;
    if snap.active_page.is_internal() {
        return Ok(snap);
    }

    #[cfg(target_os = "linux")]
    with_linux_content_tab(&app, &win, snap.active_tab, |wv| {
        use webkit2gtk::WebViewExt;
        if wv.can_go_back() {
            wv.go_back();
        }
    });

    #[cfg(not(target_os = "linux"))]
    if let Some(view) = app.get_webview(&content_label(snap.active_tab)) {
        #[cfg(target_os = "windows")]
        platform::webview::windows::navigate_back(&view);
        #[cfg(target_os = "macos")]
        platform::webview::macos::navigate_back(&view);
    }

    Ok(snap)
}

#[tauri::command]
fn navigate_forward(
    webview: Webview,
    app: AppHandle,
    state: State<'_, ShellState>,
) -> Result<ShellSnapshot, String> {
    let win = trusted_caller_window(&webview, &state)?;
    let snap = state.snapshot_for(&win).ok_or("window is unavailable")?;
    if snap.active_page.is_internal() {
        return Ok(snap);
    }

    #[cfg(target_os = "linux")]
    with_linux_content_tab(&app, &win, snap.active_tab, |wv| {
        use webkit2gtk::WebViewExt;
        if wv.can_go_forward() {
            wv.go_forward();
        }
    });

    #[cfg(not(target_os = "linux"))]
    if let Some(view) = app.get_webview(&content_label(snap.active_tab)) {
        #[cfg(target_os = "windows")]
        platform::webview::windows::navigate_forward(&view);
        #[cfg(target_os = "macos")]
        platform::webview::macos::navigate_forward(&view);
    }

    Ok(snap)
}

#[tauri::command]
async fn reload_or_stop(webview: Webview, app: AppHandle) -> Result<ShellSnapshot, String> {
    let win = trusted_caller_window_from_app(&webview, &app)?;
    run_webview_command(app, move |app| {
        let state = app.state::<ShellState>();
        let snap = state.snapshot_for(&win).ok_or("window is unavailable")?;
        if snap.active_page.is_internal() {
            return Ok(snap);
        }

        #[cfg(target_os = "linux")]
        {
            let tab_id = snap.active_tab;
            let was_loading = run_on_gtk_main_sync(app, {
                let win_label = win.clone();
                move || {
                    use webkit2gtk::WebViewExt;
                    let loading = CONTENT_LAYERS.with(|cell| {
                        cell.borrow()
                            .get(&win_label)
                            .and_then(|layer| layer.content_views.get(&tab_id))
                            .is_some_and(|wv| wv.is_loading())
                    });
                    Ok(loading)
                }
            })
            .unwrap_or(false);

            if was_loading {
                let app_handle = app.clone();
                let win_label = win.clone();
                with_linux_content_tab(app, &win, tab_id, move |wv| {
                    use webkit2gtk::WebViewExt;
                    wv.stop_loading();
                    update_tab_navigation(&app_handle, &win_label, tab_id, |nav| {
                        nav.is_loading = false;
                        nav.load_progress = 0.0;
                    });
                });
                return Ok(snap);
            }

            reload_window_tab(app, &state, &win, Some(tab_id), false)
        }

        #[cfg(not(target_os = "linux"))]
        {
            let tab_id = snap.active_tab;
            if snap.navigation.is_loading {
                if let Some(view) = app.get_webview(&content_label(tab_id)) {
                    #[cfg(target_os = "windows")]
                    platform::webview::windows::stop_loading(&view);
                    #[cfg(target_os = "macos")]
                    platform::webview::macos::stop_loading(&view);
                }
                update_tab_navigation(app, &win, tab_id, |nav| {
                    nav.is_loading = false;
                    nav.load_progress = 0.0;
                });
                return state
                    .snapshot_for(&win)
                    .ok_or_else(|| "window is unavailable".to_string());
            }
            reload_window_tab(app, &state, &win, Some(tab_id), false)
        }
    })
    .await
}

#[derive(Debug, Clone, PartialEq)]
enum ReloadTargetPlan {
    NoopInternal,
    LiveWeb {
        tab_id: u64,
        fallback_url: Option<Url>,
    },
    WakeSleepingWeb {
        tab_id: u64,
        url: Url,
        bounds: LogicalRect,
        is_active: bool,
        saved_zoom_percent: Option<u32>,
    },
}

fn plan_tab_reload(
    inner: &ShellInner,
    requested_tab_id: Option<u64>,
) -> Result<ReloadTargetPlan, String> {
    let target_id = requested_tab_id.unwrap_or(inner.snapshot.active_tab);
    if !inner.snapshot.tabs.iter().any(|tab| tab.id == target_id) {
        return Err("tab is unavailable".to_string());
    }

    let page = tab_page_for(inner, target_id);
    if page.is_internal() {
        return Ok(ReloadTargetPlan::NoopInternal);
    }

    let is_active = inner.snapshot.active_tab == target_id;
    if let Some(restore_url) = inner.pending_restore_urls.get(&target_id) {
        if !is_allowed_content_navigation(restore_url) {
            return Err("tab URL is unavailable for reload".to_string());
        }
        return Ok(ReloadTargetPlan::WakeSleepingWeb {
            tab_id: target_id,
            url: restore_url.clone(),
            bounds: inner.snapshot.content_rect,
            is_active,
            saved_zoom_percent: inner.tab_zooms.get(&target_id).copied(),
        });
    }

    if !inner.navigated_tabs.contains(&target_id) {
        return Err("tab is unavailable for reload".to_string());
    }

    let raw_url = if is_active {
        Some(inner.snapshot.navigation.url.as_str())
    } else {
        inner
            .background_navigation
            .get(&target_id)
            .map(|nav| nav.url.as_str())
    };
    let fallback_url = raw_url
        .and_then(|raw| Url::parse(raw.trim()).ok())
        .filter(is_allowed_content_navigation);

    Ok(ReloadTargetPlan::LiveWeb {
        tab_id: target_id,
        fallback_url,
    })
}

#[cfg(target_os = "linux")]
fn run_on_gtk_main_sync<T: Send + 'static>(
    app: &AppHandle,
    f: impl FnOnce() -> Result<T, String> + Send + 'static,
) -> Result<T, String> {
    if glib::MainContext::default().is_owner() {
        return f();
    }
    let (tx, rx) = std::sync::mpsc::sync_channel(1);
    app.run_on_main_thread(move || {
        let _ = tx.send(f());
    })
    .map_err(|err| format!("failed to dispatch to GTK main thread: {err}"))?;
    rx.recv()
        .map_err(|_| "GTK main thread channel closed".to_string())?
}

#[cfg(not(target_os = "linux"))]
fn run_on_gtk_main_sync<T: Send + 'static>(
    _app: &AppHandle,
    f: impl FnOnce() -> Result<T, String> + Send + 'static,
) -> Result<T, String> {
    f()
}

#[cfg(target_os = "linux")]
fn trigger_webkit_reload(
    wv: &webkit2gtk::WebView,
    tab_id: u64,
    bypass_cache: bool,
    fallback_url: Option<&Url>,
) -> Result<(), String> {
    use webkit2gtk::{BackForwardListExt, WebViewExt};

    let has_committed_item = wv
        .back_forward_list()
        .and_then(|list| list.current_item())
        .is_some();

    if has_committed_item {
        BYPASS_RELOAD_ON_COMMIT.with(|cell| {
            cell.borrow_mut().remove(&tab_id);
        });
        if wv.is_loading() {
            wv.stop_loading();
        }
        if bypass_cache {
            wv.reload_bypass_cache();
        } else {
            wv.reload();
        }
        return Ok(());
    }

    if wv.is_loading() {
        if bypass_cache {
            BYPASS_RELOAD_ON_COMMIT.with(|cell| {
                cell.borrow_mut().insert(tab_id);
            });
        }
        return Ok(());
    }

    if let Some(url) = fallback_url {
        if bypass_cache {
            BYPASS_RELOAD_ON_COMMIT.with(|cell| {
                cell.borrow_mut().insert(tab_id);
            });
        }
        load_uri_allowing_local_html(wv, url.as_str());
        return Ok(());
    }

    Err("tab has no reloadable document".to_string())
}

fn reload_window_tab(
    app: &AppHandle,
    state: &ShellState,
    win: &str,
    tab_id: Option<u64>,
    bypass_cache: bool,
) -> Result<ShellSnapshot, String> {
    let plan = {
        let browser = state.browser.lock().expect("shell state lock poisoned");
        let inner = browser.windows.get(win).ok_or("window is unavailable")?;
        plan_tab_reload(inner, tab_id)?
    };

    match plan {
        ReloadTargetPlan::NoopInternal => state
            .snapshot_for(win)
            .ok_or_else(|| "window is unavailable".to_string()),
        ReloadTargetPlan::WakeSleepingWeb {
            tab_id,
            url,
            bounds,
            is_active,
            saved_zoom_percent,
        } => {
            #[cfg(target_os = "linux")]
            if bypass_cache {
                run_on_gtk_main_sync(app, move || {
                    BYPASS_RELOAD_ON_COMMIT.with(|cell| {
                        cell.borrow_mut().insert(tab_id);
                    });
                    Ok(())
                })?;
            }

            #[cfg_attr(not(target_os = "linux"), allow(clippy::question_mark))]
            if let Err(err) = create_content_view(
                app,
                win,
                tab_id,
                url.clone(),
                &state.profile_dir,
                bounds,
                is_active,
            ) {
                #[cfg(target_os = "linux")]
                if bypass_cache {
                    let _ = run_on_gtk_main_sync(app, move || {
                        BYPASS_RELOAD_ON_COMMIT.with(|cell| {
                            cell.borrow_mut().remove(&tab_id);
                        });
                        Ok(())
                    });
                }
                return Err(err);
            }

            let snapshot = sync_shell_after_mutation(app, state, win, |inner| {
                inner.pending_restore_urls.remove(&tab_id);
                inner.navigated_tabs.insert(tab_id);
                inner.tab_pages.insert(tab_id, ShellPage::Web);
                inner.tab_last_active.insert(tab_id, Instant::now());
                let nav = if inner.snapshot.active_tab == tab_id {
                    Some(&mut inner.snapshot.navigation)
                } else {
                    inner.background_navigation.get_mut(&tab_id)
                };
                if let Some(nav) = nav {
                    nav.url = url.to_string();
                    nav.is_loading = true;
                    nav.load_progress = 0.08;
                    nav.security = classify_url_security(url.as_str());
                    nav.error_summary = None;
                }
            })
            .ok_or("window is unavailable")?;

            #[cfg(target_os = "linux")]
            {
                let win_label = win.to_string();
                let _ = run_on_gtk_main_sync(app, move || {
                    use webkit2gtk::{BackForwardListExt, WebViewExt};
                    let wv = CONTENT_LAYERS.with(|cell| {
                        cell.borrow()
                            .get(&win_label)
                            .and_then(|layer| layer.content_views.get(&tab_id).cloned())
                    });
                    if let Some(wv) = wv {
                        if let Some(zoom_percent) = saved_zoom_percent {
                            wv.set_zoom_level(zoom_level_from_percent(zoom_percent));
                        }
                        if bypass_cache
                            && wv
                                .back_forward_list()
                                .and_then(|list| list.current_item())
                                .is_some()
                            && BYPASS_RELOAD_ON_COMMIT
                                .with(|cell| cell.borrow_mut().remove(&tab_id))
                        {
                            wv.reload_bypass_cache();
                        }
                    }
                    Ok(())
                });
            }
            #[cfg(not(target_os = "linux"))]
            let _ = saved_zoom_percent;

            Ok(snapshot)
        }
        ReloadTargetPlan::LiveWeb {
            tab_id,
            fallback_url,
        } => {
            #[cfg(target_os = "linux")]
            {
                let win_label = win.to_string();
                run_on_gtk_main_sync(app, move || {
                    let Some(wv) = CONTENT_LAYERS.with(|cell| {
                        cell.borrow()
                            .get(&win_label)
                            .and_then(|layer| layer.content_views.get(&tab_id).cloned())
                    }) else {
                        return Err("tab view is unavailable for reload".to_string());
                    };
                    trigger_webkit_reload(&wv, tab_id, bypass_cache, fallback_url.as_ref())
                })?;
            }
            #[cfg(not(target_os = "linux"))]
            {
                let Some(view) = app.get_webview(&content_label(tab_id)) else {
                    return Err("tab view is unavailable for reload".to_string());
                };
                if bypass_cache {
                    #[cfg(target_os = "macos")]
                    {
                        platform::webview::macos::reload_from_origin(&view);
                    }
                    #[cfg(target_os = "windows")]
                    {
                        let _ = fallback_url;
                        platform::webview::windows::reload_bypass_cache(&view);
                    }
                    #[cfg(not(any(target_os = "macos", target_os = "windows")))]
                    {
                        if let Err(err) = view.reload() {
                            if let Some(url) = fallback_url {
                                view.navigate(url).map_err(|nav_err| {
                                    format!("failed to reload tab: {nav_err}")
                                })?;
                            } else {
                                return Err(format!("failed to reload tab: {err}"));
                            }
                        }
                    }
                } else if let Err(err) = view.reload() {
                    if let Some(url) = fallback_url {
                        view.navigate(url)
                            .map_err(|nav_err| format!("failed to reload tab: {nav_err}"))?;
                    } else {
                        return Err(format!("failed to reload tab: {err}"));
                    }
                }
            }

            let snapshot = sync_shell_after_mutation(app, state, win, |inner| {
                let nav = if inner.snapshot.active_tab == tab_id {
                    Some(&mut inner.snapshot.navigation)
                } else {
                    inner.background_navigation.get_mut(&tab_id)
                };
                if let Some(nav) = nav {
                    nav.is_loading = true;
                    nav.load_progress = 0.08;
                    nav.error_summary = None;
                }
            })
            .ok_or_else(|| "window is unavailable".to_string())?;

            Ok(snapshot)
        }
    }
}

#[tauri::command]
async fn reload_tab(
    tab_id: Option<u64>,
    bypass_cache: bool,
    webview: Webview,
    app: AppHandle,
) -> Result<ShellSnapshot, String> {
    let win = trusted_caller_window_from_app(&webview, &app)?;
    run_webview_command(app, move |app| {
        let state = app.state::<ShellState>();
        reload_window_tab(app, &state, &win, tab_id, bypass_cache)
    })
    .await
}

#[tauri::command]
fn focus_content(
    webview: Webview,
    app: AppHandle,
    state: State<'_, ShellState>,
) -> Result<ShellSnapshot, String> {
    let win = trusted_caller_window(&webview, &state)?;
    {
        let mut browser = state.browser.lock().expect("shell state lock poisoned");
        if let Some(inner) = browser.windows.get_mut(&win) {
            inner.suggestions_open = false;
        }
    }
    let snap = state.snapshot_for(&win).ok_or("window is unavailable")?;
    if snap.active_page.is_internal() {
        return Ok(snap);
    }
    focus_content_tab(&app, &win, snap.active_tab);
    Ok(snap)
}

#[tauri::command]
fn cancel_download(
    id: u64,
    webview: Webview,
    app: AppHandle,
    state: State<'_, ShellState>,
) -> Result<ShellSnapshot, String> {
    let win = trusted_caller_window(&webview, &state)?;
    let profile = state.profile_for(&win)?;

    #[cfg(target_os = "linux")]
    {
        use webkit2gtk::DownloadExt;
        let _ = app.run_on_main_thread(move || {
            ACTIVE_DOWNLOADS.with(|map| {
                let download = map.borrow_mut().remove(&(profile, id));
                if let Some(download) = download {
                    download.cancel();
                }
            });
        });
    }

    let snapshot = sync_shared_mutation_and_broadcast(&app, &state, &win, |browser| {
        browser.edit_downloads(profile, Some(&state.downloads_path), |downloads| {
            downloads.mark_cancelled(id);
        });
    })
    .ok_or("window is unavailable")?;
    Ok(snapshot)
}

#[tauri::command]
fn clear_finished_downloads(
    webview: Webview,
    app: AppHandle,
    state: State<'_, ShellState>,
) -> Result<ShellSnapshot, String> {
    let win = trusted_caller_window(&webview, &state)?;
    let profile = state.profile_for(&win)?;

    let snapshot = sync_shared_mutation_and_broadcast(&app, &state, &win, |browser| {
        browser.edit_downloads(profile, Some(&state.downloads_path), |downloads| {
            downloads.clear_finished();
        });
    })
    .ok_or("window is unavailable")?;
    Ok(snapshot)
}

#[tauri::command]
fn remove_download(
    id: u64,
    webview: Webview,
    app: AppHandle,
    state: State<'_, ShellState>,
) -> Result<ShellSnapshot, String> {
    let win = trusted_caller_window(&webview, &state)?;
    let profile = state.profile_for(&win)?;

    let snapshot = sync_shared_mutation_and_broadcast(&app, &state, &win, |browser| {
        browser.edit_downloads(profile, Some(&state.downloads_path), |downloads| {
            downloads.remove(id)
        });
    })
    .ok_or("window is unavailable")?;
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
    #[cfg(target_os = "windows")]
    if let Ok(count) = platform::webview::windows::pdf_page_count(path) {
        return count;
    }
    let Ok(output) = Command::new("pdfinfo").arg(path).output() else {
        return 1;
    };
    if !output.status.success() {
        return 1;
    }
    let stdout = String::from_utf8_lossy(&output.stdout);
    parse_pdfinfo_pages(&stdout).unwrap_or(1)
}

fn open_uri_with_os_app(uri: &str) -> Result<(), String> {
    platform::open_uri_with_os(uri)
}

/// Hands off an external desktop/app protocol URI to the OS while deduplicating rapid
/// back-to-back attempts (e.g. an auth page firing both `window.location` and an `<iframe>`).
fn handoff_external_app_uri(uri: &str) -> bool {
    static RECENT_HANDOFFS: OnceLock<Mutex<HashMap<String, Instant>>> = OnceLock::new();
    let now = Instant::now();
    {
        let mut recent = RECENT_HANDOFFS
            .get_or_init(|| Mutex::new(HashMap::new()))
            .lock()
            .expect("external URI handoff lock poisoned");
        recent.retain(|_, ts| now.saturating_duration_since(*ts) < Duration::from_millis(1500));
        if recent.contains_key(uri) {
            return false;
        }
        recent.insert(uri.to_string(), now);
    }
    open_uri_with_os_app(uri).is_ok()
}

fn sanitize_pdf_cache_filename(suggested: &str, url: &str) -> String {
    let raw = if !suggested.trim().is_empty() {
        suggested.trim().to_string()
    } else {
        Url::parse(url)
            .ok()
            .and_then(|u| {
                u.path_segments()
                    .and_then(|mut s| s.rfind(|seg| !seg.is_empty()).map(str::to_string))
            })
            .unwrap_or_else(|| "Document.pdf".to_string())
    };
    let clean: String = raw
        .chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() || matches!(c, '.' | '-' | '_' | ' ') {
                c
            } else {
                '_'
            }
        })
        .take(96)
        .collect();
    let trimmed = clean.trim();
    if trimmed.is_empty() {
        "Document.pdf".to_string()
    } else if trimmed.to_ascii_lowercase().ends_with(".pdf") {
        trimmed.to_string()
    } else {
        format!("{trimmed}.pdf")
    }
}

fn render_local_text_file_html(filename: &str, text: &str, truncated: bool) -> String {
    let safe_name = crate::navigation::escape_html(filename);
    let safe_body = crate::navigation::escape_html(text);
    let notice = if truncated {
        "<div class=\"notice\">Showing first 2 MiB of this file.</div>"
    } else {
        ""
    };
    format!(
        r#"<!doctype html>
<html lang="en">
<head>
<meta charset="utf-8" />
<meta name="viewport" content="width=device-width, initial-scale=1" />
<title>{safe_name}</title>
<style>
  :root {{ color-scheme: dark light; }}
  body {{
    margin: 0;
    padding: 20px 24px 36px;
    background: #141519;
    color: #e6e7ec;
    font-family: ui-monospace, SFMono-Regular, Menlo, Monaco, Consolas, monospace;
    font-size: 13.5px;
    line-height: 1.55;
  }}
  @media (prefers-color-scheme: light) {{
    body {{ background: #f7f8fb; color: #1d1f26; }}
  }}
  .notice {{
    margin-bottom: 14px;
    padding: 8px 12px;
    border-radius: 8px;
    background: rgba(37, 99, 235, 0.12);
    border: 1px solid rgba(37, 99, 235, 0.28);
    font-family: system-ui, sans-serif;
    font-size: 12.5px;
  }}
  pre {{
    margin: 0;
    white-space: pre-wrap;
    word-break: break-word;
    tab-size: 4;
  }}
</style>
</head>
<body>{notice}<pre>{safe_body}</pre></body>
</html>"#
    )
}

fn open_inline_pdf_in_existing_tab(
    app: &AppHandle,
    state: &ShellState,
    win: &str,
    tab_id: u64,
    path: &Path,
    display_filename: &str,
) -> Result<ShellSnapshot, String> {
    if !path.is_file() {
        return Err("PDF file is unavailable".to_string());
    }
    let canonical = fs::canonicalize(path).unwrap_or_else(|_| path.to_path_buf());
    let path_str = canonical.to_string_lossy().to_string();
    let filename = if display_filename.trim().is_empty() {
        canonical
            .file_name()
            .and_then(|n| n.to_str())
            .unwrap_or("Document.pdf")
            .to_string()
    } else {
        display_filename.to_string()
    };
    let page_count = probe_pdf_page_count(&canonical);

    let tab_exists = {
        let mut browser = state.browser.lock().expect("shell state lock poisoned");
        if let Some(inner) = browser.windows.get_mut(win)
            && inner.snapshot.tabs.iter().any(|t| t.id == tab_id)
        {
            inner.tab_pages.insert(
                tab_id,
                ShellPage::PdfViewer {
                    path: path_str,
                    filename,
                    page_count,
                },
            );
            inner.tools_requested = false;
            inner.snapshot.active_overlay = None;
            true
        } else {
            false
        }
    };
    if !tab_exists {
        let _ = fs::remove_file(&canonical);
        return Err("tab was closed".to_string());
    }

    #[cfg(target_os = "linux")]
    {
        backdrop::detach(app, win, tab_id);
        remove_linux_content_tab(app, win, tab_id, false);
    }

    sync_shell_after_mutation(app, state, win, |_| {})
        .ok_or_else(|| "window is unavailable".to_string())
}

fn open_path_with_os_app(path: &Path) -> Result<(), String> {
    if !path.exists() {
        return Err("File no longer exists on disk".to_string());
    }
    platform::open_path_with_os(path)
}

fn open_pdf_in_tab(
    app: &AppHandle,
    state: &ShellState,
    win: &str,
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
        let browser = state.browser.lock().expect("shell state lock poisoned");
        browser.windows.get(win).and_then(|inner| {
            inner
                .tab_pages
                .iter()
                .find_map(|(&tab_id, page)| match page {
                    ShellPage::PdfViewer { path: p, .. } if p == &path_str => Some(tab_id),
                    _ => None,
                })
        })
    };

    let target_id = if let Some(tab_id) = existing_tab {
        tab_id
    } else {
        create_tab_with_page(
            state,
            win,
            ShellPage::PdfViewer {
                path: path_str,
                filename,
                page_count,
            },
        )?
    };

    {
        let mut browser = state.browser.lock().expect("shell state lock poisoned");
        if let Some(inner) = browser.windows.get_mut(win) {
            inner.tools_requested = false;
            inner.snapshot.active_overlay = None;
        }
    }

    if state
        .snapshot_for(win)
        .is_some_and(|s| s.active_tab == target_id)
    {
        sync_shell_after_mutation(app, state, win, |_| {})
            .ok_or_else(|| "window is unavailable".to_string())
    } else {
        activate_tab(app, state, win, target_id)
    }
}

fn open_internal_singleton_tab(
    app: &AppHandle,
    state: &ShellState,
    win: &str,
    page: ShellPage,
) -> Result<ShellSnapshot, String> {
    if matches!(page, ShellPage::History | ShellPage::Settings) {
        state.require_regular(win)?;
    }
    let profile = state.profile_for(win)?;
    let existing_tab = {
        let mut browser = state.browser.lock().expect("shell state lock poisoned");
        if matches!(page, ShellPage::Downloads) {
            browser.edit_downloads(profile, Some(&state.downloads_path), |downloads| {
                downloads.prune_older_than_retention(now_epoch_ms());
                downloads.refresh_file_existence();
            });
        }
        let inner = browser
            .windows
            .get_mut(win)
            .ok_or("window is unavailable")?;
        inner.tools_requested = false;
        inner.snapshot.active_overlay = None;
        inner
            .tab_pages
            .iter()
            .find_map(|(&tab_id, existing)| (existing == &page).then_some(tab_id))
    };

    let target_id = match existing_tab {
        Some(tab_id) => tab_id,
        None => create_tab_with_page(state, win, page)?,
    };

    if state
        .snapshot_for(win)
        .is_some_and(|s| s.active_tab == target_id)
    {
        sync_shell_after_mutation(app, state, win, |_| {})
            .ok_or_else(|| "window is unavailable".to_string())
    } else {
        activate_tab(app, state, win, target_id)
    }
}

fn apply_tab_zoom(
    app: &AppHandle,
    state: &ShellState,
    win: &str,
    action: ZoomAction,
) -> Result<ShellSnapshot, String> {
    let (active_tab, next_percent, changed, menu_open, snapshot) = {
        let mut browser = state.browser.lock().expect("shell state lock poisoned");
        let inner = browser
            .windows
            .get_mut(win)
            .ok_or("window is unavailable")?;
        if inner.snapshot.active_page.is_internal()
            || inner
                .inspector_state
                .is_some_and(|inspector| inspector.responsive.is_some())
        {
            return Ok(inner.snapshot.clone());
        }
        let tab_id = inner.snapshot.active_tab;
        let current = inner
            .tab_zooms
            .get(&tab_id)
            .copied()
            .unwrap_or(DEFAULT_ZOOM_PERCENT);
        let next = step_zoom(current, action);
        let changed = next != current;
        if changed {
            if next == DEFAULT_ZOOM_PERCENT {
                inner.tab_zooms.remove(&tab_id);
            } else {
                inner.tab_zooms.insert(tab_id, next);
            }
        }
        let menu_open = inner.snapshot.active_popup == Some(ActiveOverlay::Menu);
        let snap = if changed {
            recompute_window_in_browser(&mut browser, win, &state.home_url)
                .map(|(snap, _)| snap)
                .ok_or("window is unavailable")?
        } else {
            inner.snapshot.clone()
        };
        (tab_id, next, changed, menu_open, snap)
    };

    if !changed && action != ZoomAction::Reset {
        return Ok(snapshot);
    }

    #[cfg(target_os = "linux")]
    {
        let level = zoom_level_from_percent(next_percent);
        let reset_mag = action == ZoomAction::Reset;
        let win_for_defer = win.to_string();
        with_linux_content_tab(app, win, active_tab, move |wv| {
            use glib::object::ObjectExt;
            use webkit2gtk::WebViewExt;
            backdrop::defer_during_gesture(&win_for_defer);
            if changed {
                wv.set_zoom_level(level);
            }
            if reset_mag && wv.find_property("magnification").is_some() {
                let mag: f64 = wv.property("magnification");
                if (mag - 1.0).abs() > 0.001 {
                    wv.set_property("magnification", 1.0_f64);
                }
            }
        });

        if changed {
            if menu_open {
                emit_shell_state(app, win, &snapshot);
            } else {
                // Defer chrome state sync until rapid trackpad zoom settles so the full-viewport
                // transparent topbar WebView does not repaint over the content WebView mid-zoom.
                thread_local! {
                    static ZOOM_EMIT_TIMERS: RefCell<HashMap<String, glib::SourceId>> =
                        RefCell::new(HashMap::new());
                }
                let app_h = app.clone();
                let win_label = win.to_string();
                let _ = app.run_on_main_thread(move || {
                    ZOOM_EMIT_TIMERS.with(|cell| {
                        let mut map = cell.borrow_mut();
                        if let Some(prev) = map.remove(&win_label) {
                            prev.remove();
                        }
                        let app_inner = app_h.clone();
                        let win_inner = win_label.clone();
                        let source_id =
                            glib::timeout_add_local_once(Duration::from_millis(180), move || {
                                ZOOM_EMIT_TIMERS.with(|c| {
                                    c.borrow_mut().remove(&win_inner);
                                });
                                let shell_state = app_inner.state::<ShellState>();
                                if let Some(latest) = shell_state.snapshot_for(&win_inner) {
                                    emit_shell_state(&app_inner, &win_inner, &latest);
                                }
                            });
                        map.insert(win_label, source_id);
                    });
                });
            }
        }
    }

    #[cfg(not(target_os = "linux"))]
    {
        let app_h = app.clone();
        let zoom_level = zoom_level_from_percent(next_percent);
        tauri::async_runtime::spawn(async move {
            if let Some(view) = app_h.get_webview(&content_label(active_tab)) {
                let _ = view.set_zoom(zoom_level);
            }
        });
        if changed {
            emit_shell_state(app, win, &snapshot);
        }
    }

    Ok(snapshot)
}

#[cfg(target_os = "linux")]
fn context_menu_css_for_appearance(appearance: AppearanceMode) -> &'static [u8] {
    match appearance {
        AppearanceMode::Dark => {
            br#"
window.popup,
window.popup decoration,
window.popup.csd decoration {
  background-color: transparent;
  background-image: none;
  box-shadow: none;
  border: none;
  margin: 0;
  padding: 0;
  border-radius: 14px;
}
menu,
.context-menu {
  background-color: #1f1f23;
  background-image: none;
  box-shadow: none;
  margin: 0;
  color: #f6f6f6;
  border: 1px solid #515159;
  border-radius: 14px;
  padding: 8px;
  font-family: "DM Sans", sans-serif;
  font-size: 13.5px;
  font-weight: 500;
}
menu menuitem,
.context-menu menuitem {
  min-height: 22px;
  padding: 7px 14px 7px 4px;
  margin: 1px 0;
  border-radius: 8px;
  border: none;
  background-color: transparent;
  background-image: none;
  color: #f6f6f6;
  font-weight: 500;
  transition: background-color 110ms ease;
}
menu menuitem:hover,
.context-menu menuitem:hover {
  background-color: #36383a;
  color: #f6f6f6;
}
menu menuitem:disabled,
menu menuitem:disabled label,
.context-menu menuitem:disabled,
.context-menu menuitem:disabled label {
  color: rgba(246, 246, 246, 0.42);
}
menu menuitem label,
.context-menu menuitem label {
  margin: 0;
  padding: 0;
  font-weight: 500;
}
menu menuitem accelerator,
.context-menu menuitem accelerator {
  color: rgba(246, 246, 246, 0.62);
  font-size: 11.5px;
  font-weight: 500;
  margin-left: 16px;
}
menu menuitem check,
menu menuitem radio {
  min-width: 0;
  min-height: 0;
  margin: 0;
  padding: 0;
}
menu separator,
.context-menu separator {
  min-height: 1px;
  margin: 6px 8px;
  background-color: #515159;
}
menu arrow,
.context-menu arrow {
  color: rgba(246, 246, 246, 0.72);
  min-width: 12px;
  min-height: 12px;
}
"#
        }
        AppearanceMode::Light => {
            br#"
window.popup,
window.popup decoration,
window.popup.csd decoration {
  background-color: transparent;
  background-image: none;
  box-shadow: none;
  border: none;
  margin: 0;
  padding: 0;
  border-radius: 14px;
}
menu,
.context-menu {
  background-color: #dcdce2;
  background-image: none;
  box-shadow: none;
  margin: 0;
  color: #18181c;
  border: 1px solid #b4b4c0;
  border-radius: 14px;
  padding: 8px;
  font-family: "DM Sans", sans-serif;
  font-size: 13.5px;
  font-weight: 500;
}
menu menuitem,
.context-menu menuitem {
  min-height: 22px;
  padding: 7px 14px 7px 4px;
  margin: 1px 0;
  border-radius: 8px;
  border: none;
  background-color: transparent;
  background-image: none;
  color: #18181c;
  font-weight: 500;
  transition: background-color 110ms ease;
}
menu menuitem:hover,
.context-menu menuitem:hover {
  background-color: #fafafd;
  color: #18181c;
}
menu menuitem:disabled,
menu menuitem:disabled label,
.context-menu menuitem:disabled,
.context-menu menuitem:disabled label {
  color: rgba(24, 24, 28, 0.42);
}
menu menuitem label,
.context-menu menuitem label {
  margin: 0;
  padding: 0;
  font-weight: 500;
}
menu menuitem accelerator,
.context-menu menuitem accelerator {
  color: rgba(24, 24, 28, 0.62);
  font-size: 11.5px;
  font-weight: 500;
  margin-left: 16px;
}
menu menuitem check,
menu menuitem radio {
  min-width: 0;
  min-height: 0;
  margin: 0;
  padding: 0;
}
menu separator,
.context-menu separator {
  min-height: 1px;
  margin: 6px 8px;
  background-color: #b4b4c0;
}
menu arrow,
.context-menu arrow {
  color: rgba(24, 24, 28, 0.72);
  min-width: 12px;
  min-height: 12px;
}
"#
        }
    }
}

fn effective_window_appearance(appearance: AppearanceMode, private_mode: bool) -> AppearanceMode {
    if private_mode {
        AppearanceMode::Dark
    } else {
        appearance
    }
}

fn apply_appearance_to_windows(app: &AppHandle, appearance: AppearanceMode) {
    let state = app.state::<ShellState>();
    let window_appearances: Vec<(String, AppearanceMode)> = {
        let browser = state.browser.lock().expect("shell state lock poisoned");
        browser
            .windows
            .iter()
            .map(|(label, inner)| {
                (
                    label.clone(),
                    effective_window_appearance(appearance, inner.snapshot.private_mode),
                )
            })
            .collect()
    };

    for (win_label, win_appearance) in &window_appearances {
        let bg = match win_appearance {
            AppearanceMode::Dark => tauri::window::Color(31, 31, 35, 255),
            AppearanceMode::Light => tauri::window::Color(220, 220, 226, 255),
        };
        if let Some(window) = app.get_window(win_label) {
            let _ = window.set_background_color(Some(bg));
        }
    }
    #[cfg(target_os = "linux")]
    {
        let menu_css = context_menu_css_for_appearance(appearance);
        run_on_gtk_main_now(app, move || {
            use gtk::prelude::{CssProviderExt, StyleContextExt, WidgetExt};
            let dark_provider = gtk::CssProvider::new();
            let _ = dark_provider.load_from_data(b"eventbox { background-color: #1f1f23; }");
            let light_provider = gtk::CssProvider::new();
            let _ = light_provider.load_from_data(b"eventbox { background-color: #dcdce2; }");
            CONTENT_LAYERS.with(|cell| {
                let layers = cell.borrow();
                for (win_label, win_appearance) in &window_appearances {
                    if let Some(layer) = layers.get(win_label) {
                        let provider = match win_appearance {
                            AppearanceMode::Dark => &dark_provider,
                            AppearanceMode::Light => &light_provider,
                        };
                        layer
                            .content_host
                            .style_context()
                            .add_provider(provider, gtk::STYLE_PROVIDER_PRIORITY_APPLICATION + 1);
                    }
                }
            });
            if let Some(screen) = gdk::Screen::default() {
                let menu_provider = gtk::CssProvider::new();
                let _ = menu_provider.load_from_data(menu_css);
                CONTEXT_MENU_CSS.with(|cell| {
                    let mut slot = cell.borrow_mut();
                    if let Some(prev) = slot.take() {
                        gtk::StyleContext::remove_provider_for_screen(&screen, &prev);
                    }
                    gtk::StyleContext::add_provider_for_screen(
                        &screen,
                        &menu_provider,
                        gtk::STYLE_PROVIDER_PRIORITY_APPLICATION + 2,
                    );
                    *slot = Some(menu_provider);
                });
            }
        });
    }
}

#[tauri::command]
fn open_downloads_tab(
    webview: Webview,
    app: AppHandle,
    state: State<'_, ShellState>,
) -> Result<ShellSnapshot, String> {
    let win = trusted_caller_window(&webview, &state)?;
    open_internal_singleton_tab(&app, &state, &win, ShellPage::Downloads)
}

#[tauri::command]
fn open_history_tab(
    webview: Webview,
    app: AppHandle,
    state: State<'_, ShellState>,
) -> Result<ShellSnapshot, String> {
    let win = trusted_caller_window(&webview, &state)?;
    open_internal_singleton_tab(&app, &state, &win, ShellPage::History)
}

#[tauri::command]
fn open_settings_tab(
    webview: Webview,
    app: AppHandle,
    state: State<'_, ShellState>,
) -> Result<ShellSnapshot, String> {
    let win = trusted_caller_window(&webview, &state)?;
    open_internal_singleton_tab(&app, &state, &win, ShellPage::Settings)
}

#[tauri::command]
fn open_legal_tab(
    doc: String,
    webview: Webview,
    app: AppHandle,
    state: State<'_, ShellState>,
) -> Result<ShellSnapshot, String> {
    let win = trusted_caller_window(&webview, &state)?;
    let page = match doc.trim().to_ascii_lowercase().as_str() {
        "privacy" | "privacy-policy" => ShellPage::PrivacyPolicy,
        "terms" | "legal-terms" | "legal" => ShellPage::LegalTerms,
        _ => return Err("unknown legal document".to_string()),
    };
    open_internal_singleton_tab(&app, &state, &win, page)
}

#[tauri::command]
async fn open_history_entry(
    url: String,
    webview: Webview,
    app: AppHandle,
) -> Result<ShellSnapshot, String> {
    let win = trusted_caller_window_from_app(&webview, &app)?;
    let parsed = Url::parse(url.trim()).map_err(|err| format!("invalid history URL: {err}"))?;
    run_webview_command(app, move |app| {
        let state = app.state::<ShellState>();
        state.require_regular(&win)?;
        open_url_in_window_tab(app, &state, &win, parsed)
    })
    .await
}

#[tauri::command]
fn remove_history_entry(
    id: u64,
    webview: Webview,
    app: AppHandle,
    state: State<'_, ShellState>,
) -> Result<ShellSnapshot, String> {
    let win = trusted_caller_window(&webview, &state)?;
    state.require_regular(&win)?;
    sync_shared_mutation_and_broadcast(&app, &state, &win, |browser| {
        if browser.history.remove_entry(id) {
            let _ = browser.history.save_to_path(&state.history_path);
        }
    })
    .ok_or_else(|| "window is unavailable".to_string())
}

#[tauri::command]
fn clear_history(
    webview: Webview,
    app: AppHandle,
    state: State<'_, ShellState>,
) -> Result<ShellSnapshot, String> {
    let win = trusted_caller_window(&webview, &state)?;
    state.require_regular(&win)?;
    sync_shared_mutation_and_broadcast(&app, &state, &win, |browser| {
        if browser.history.clear_all() {
            let _ = browser.history.save_to_path(&state.history_path);
        }
    })
    .ok_or_else(|| "window is unavailable".to_string())
}

#[tauri::command]
fn set_page_zoom(
    action: ZoomAction,
    webview: Webview,
    app: AppHandle,
    state: State<'_, ShellState>,
) -> Result<ShellSnapshot, String> {
    let win = trusted_caller_window(&webview, &state)?;
    apply_tab_zoom(&app, &state, &win, action)
}

#[tauri::command]
fn update_preferences(
    update: UserPreferencesUpdate,
    webview: Webview,
    app: AppHandle,
    state: State<'_, ShellState>,
) -> Result<ShellSnapshot, String> {
    let win = trusted_caller_window(&webview, &state)?;
    state.require_regular(&win)?;
    let (next_appearance, restore_session, next_prefs) = {
        let mut browser = state.browser.lock().expect("shell state lock poisoned");
        browser.preferences.apply_update(update)?;
        browser.preferences.save_to_path(&state.preferences_path)?;
        (
            browser.preferences.appearance,
            browser.preferences.startup == StartupPreference::RestoreSession,
            browser.preferences.clone(),
        )
    };

    apply_appearance_to_windows(&app, next_appearance);
    #[cfg(target_os = "linux")]
    {
        storage::linux::set_persist_session_cookies(&app, restore_session);
        apply_preferences_to_open_webviews(&app, &next_prefs);
    }

    sync_shared_mutation_and_broadcast(&app, &state, &win, |_| {})
        .ok_or_else(|| "window is unavailable".to_string())
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(tag = "status", rename_all = "kebab-case")]
enum LayoutRestartResponse {
    Unchanged,
    #[serde(rename_all = "camelCase")]
    NeedsConfirmation {
        active_downloads: usize,
        private_windows: usize,
    },
    #[serde(rename_all = "camelCase")]
    Restarting {
        layout: BrowserLayout,
    },
}

fn count_restart_safeguards(browser: &BrowserState) -> (usize, usize) {
    let regular_active_downloads = browser
        .downloads
        .items()
        .iter()
        .filter(|d| d.status == downloads::DownloadStatus::InProgress)
        .count();
    let private_active_downloads = browser
        .private_session
        .as_ref()
        .map(|s| {
            s.downloads
                .items()
                .iter()
                .filter(|d| d.status == downloads::DownloadStatus::InProgress)
                .count()
        })
        .unwrap_or(0);
    let private_windows = browser
        .windows
        .values()
        .filter(|w| w.private_session_id.is_some())
        .count();
    (
        regular_active_downloads + private_active_downloads,
        private_windows,
    )
}

#[cfg(target_os = "linux")]
static OWNS_EXTERNAL_OPEN_SOCKET: std::sync::atomic::AtomicBool =
    std::sync::atomic::AtomicBool::new(false);

pub(crate) fn persist_state_before_exit(app: &AppHandle) {
    let state = app.state::<ShellState>();
    persist_session_if_enabled(&state);
    #[cfg(target_os = "linux")]
    storage::linux::flush_session_cookies_sync(app);
    let mut browser = state.browser.lock().expect("shell state lock poisoned");
    for win in browser.windows.values_mut() {
        win.close_confirmed = true;
        win.pending_close_prompt = None;
    }
    let _ = browser.shields.save_to_path(&state.shields_path);
    let _ = browser.history.save_to_path(&state.history_path);
    let _ = browser.downloads.save_to_path(&state.downloads_path);
    let _ = browser
        .quick_sites_store
        .save_to_path(&state.quick_sites_path);
    let _ = browser.preferences.save_to_path(&state.preferences_path);
}

fn flush_all_state_and_schedule_restart(app: &AppHandle, state: &ShellState) {
    persist_session_if_enabled(state);
    #[cfg(target_os = "linux")]
    storage::linux::flush_session_cookies_sync(app);
    {
        let mut browser = state.browser.lock().expect("shell state lock poisoned");
        for win in browser.windows.values_mut() {
            win.close_confirmed = true;
            win.pending_close_prompt = None;
        }
        let _ = browser.shields.save_to_path(&state.shields_path);
        let _ = browser.history.save_to_path(&state.history_path);
        let _ = browser.downloads.save_to_path(&state.downloads_path);
        let _ = browser
            .quick_sites_store
            .save_to_path(&state.quick_sites_path);
        let _ = browser
            .pinned_projects
            .save_to_path(&state.pinned_projects_path);
    }
    #[cfg(target_os = "linux")]
    {
        if OWNS_EXTERNAL_OPEN_SOCKET.swap(false, std::sync::atomic::Ordering::AcqRel) {
            let _ = fs::remove_file(external_open_socket_path());
        }
    }
    #[cfg(not(target_os = "linux"))]
    {
        tauri_plugin_single_instance::destroy(app);
    }

    let app_for_restart = app.clone();
    std::thread::spawn(move || {
        std::thread::sleep(Duration::from_millis(60));
        app_for_restart.request_restart();
    });
}

#[tauri::command]
fn save_browser_layout_and_restart(
    layout: String,
    confirm_safeguards: Option<bool>,
    reset_all_preferences: Option<bool>,
    webview: Webview,
    app: AppHandle,
    state: State<'_, ShellState>,
) -> Result<LayoutRestartResponse, String> {
    let win = trusted_caller_window(&webview, &state)?;
    state.require_regular(&win)?;
    let target_layout = BrowserLayout::parse_strict(&layout)?;
    let reset_all = reset_all_preferences.unwrap_or(false);
    let confirmed = confirm_safeguards.unwrap_or(false);

    {
        let mut browser = state.browser.lock().expect("shell state lock poisoned");
        if browser.restart_in_progress {
            return Err("A restart is already in progress.".to_string());
        }
        if !reset_all
            && target_layout == state.effective_browser_layout
            && browser.preferences.browser_layout == target_layout
        {
            return Ok(LayoutRestartResponse::Unchanged);
        }

        let (active_downloads, private_windows) = count_restart_safeguards(&browser);
        if !confirmed && (active_downloads > 0 || private_windows > 0) {
            return Ok(LayoutRestartResponse::NeedsConfirmation {
                active_downloads,
                private_windows,
            });
        }

        browser.restart_in_progress = true;
        let previous_prefs = browser.preferences.clone();
        if reset_all {
            browser.preferences.reset_to_defaults();
            browser.preferences.browser_layout = target_layout;
        } else {
            browser.preferences.browser_layout = target_layout;
        }
        if let Err(err) = browser.preferences.save_to_path(&state.preferences_path) {
            browser.preferences = previous_prefs;
            browser.restart_in_progress = false;
            return Err(format!("Failed to save layout preference: {err}"));
        }
    }

    flush_all_state_and_schedule_restart(&app, &state);
    Ok(LayoutRestartResponse::Restarting {
        layout: target_layout,
    })
}

#[tauri::command]
fn reset_preferences_to_defaults(
    webview: Webview,
    app: AppHandle,
    state: State<'_, ShellState>,
) -> Result<ShellSnapshot, String> {
    let win = trusted_caller_window(&webview, &state)?;
    state.require_regular(&win)?;
    let (next_appearance, restore_session, next_prefs, layout_changed) = {
        let mut browser = state.browser.lock().expect("shell state lock poisoned");
        if browser.restart_in_progress {
            return Err("A restart is already in progress.".to_string());
        }
        let prev_layout = state.effective_browser_layout;
        let previous_prefs = browser.preferences.clone();
        browser.preferences.reset_to_defaults();
        browser.preferences.onboarding_completed = previous_prefs.onboarding_completed;
        browser.preferences.setup_guide_seen = previous_prefs.setup_guide_seen;
        browser.preferences.default_browser_prompt_dismissed =
            previous_prefs.default_browser_prompt_dismissed;
        if let Err(err) = browser.preferences.save_to_path(&state.preferences_path) {
            browser.preferences = previous_prefs;
            return Err(err);
        }
        let changed = prev_layout != browser.preferences.browser_layout;
        if changed {
            browser.restart_in_progress = true;
        }
        (
            browser.preferences.appearance,
            browser.preferences.startup == StartupPreference::RestoreSession,
            browser.preferences.clone(),
            changed,
        )
    };

    apply_appearance_to_windows(&app, next_appearance);
    #[cfg(target_os = "linux")]
    {
        storage::linux::set_persist_session_cookies(&app, restore_session);
        apply_preferences_to_open_webviews(&app, &next_prefs);
    }

    let snapshot = sync_shared_mutation_and_broadcast(&app, &state, &win, |_| {})
        .ok_or_else(|| "window is unavailable".to_string())?;
    if layout_changed {
        flush_all_state_and_schedule_restart(&app, &state);
    }
    Ok(snapshot)
}

#[tauri::command]
fn get_default_browser_status(
    webview: Webview,
    state: State<'_, ShellState>,
) -> Result<system_integration::DefaultBrowserStatus, String> {
    let _win = trusted_caller_window(&webview, &state)?;
    Ok(system_integration::get_default_browser_status())
}

#[tauri::command]
fn get_spellcheck_status(
    webview: Webview,
    state: State<'_, ShellState>,
) -> Result<system_integration::SpellcheckStatus, String> {
    let _win = trusted_caller_window(&webview, &state)?;
    Ok(system_integration::detect_spellcheck_status())
}

#[tauri::command]
fn set_as_default_browser(
    webview: Webview,
    state: State<'_, ShellState>,
) -> Result<system_integration::DefaultBrowserStatus, String> {
    let _win = trusted_caller_window(&webview, &state)?;
    system_integration::set_nimble_as_default_browser()
}

#[tauri::command]
async fn get_task_manager_snapshot(
    webview: Webview,
    app: AppHandle,
) -> Result<TaskManagerSnapshot, String> {
    let _win = trusted_caller_window_from_app(&webview, &app)?;
    tauri::async_runtime::spawn_blocking(move || {
        let state = app.state::<ShellState>();
        let (processes, total_memory_bytes, total_cpu_percent, raw_tabs) = {
            let mut browser = state.browser.lock().expect("shell state lock poisoned");
            let (processes, total_mem, total_cpu) =
                collect_process_entries(&mut browser.cpu_sampler);
            let mut raw_tabs = Vec::new();
            for (win_label, inner) in &browser.windows {
                for tab in &inner.snapshot.tabs {
                    let is_web = tab.page_kind == "web";
                    raw_tabs.push(TaskManagerTabEntry {
                        id: tab.id,
                        window_label: win_label.clone(),
                        title: tab.title.clone(),
                        url: tab.url.clone(),
                        page_kind: tab.page_kind.clone(),
                        favicon_data_url: tab.favicon_data_url.clone(),
                        is_active: inner.snapshot.active_tab == tab.id,
                        is_sleeping: tab.is_unloaded,
                        is_playing_audio: false,
                        is_muted: tab.muted || tab.site_muted,
                        is_pinned: tab.pinned,
                        can_end_process: is_web && !tab.is_unloaded,
                    });
                }
            }
            (processes, total_mem, total_cpu, raw_tabs)
        };

        #[cfg(target_os = "linux")]
        let tabs = run_on_gtk_main_sync(&app, move || {
            use webkit2gtk::WebViewExt;
            let mut out = raw_tabs;
            CONTENT_LAYERS.with(|cell| {
                let layers = cell.borrow();
                for entry in &mut out {
                    if let Some(wv) = layers
                        .get(&entry.window_label)
                        .and_then(|l| l.content_views.get(&entry.id))
                    {
                        entry.is_playing_audio = wv.is_playing_audio();
                    }
                }
            });
            Ok(out)
        })?;
        #[cfg(not(target_os = "linux"))]
        let tabs = {
            let mut out = raw_tabs;
            for entry in &mut out {
                if entry.is_sleeping || entry.page_kind != "web" {
                    continue;
                }
                if let Some(view) = app.get_webview(&content_label(entry.id)) {
                    #[cfg(target_os = "windows")]
                    {
                        entry.is_playing_audio =
                            platform::webview::windows::is_playing_audio(&view);
                    }
                    #[cfg(target_os = "macos")]
                    {
                        entry.is_playing_audio = platform::webview::macos::is_playing_audio(&view);
                    }
                    #[cfg(not(any(target_os = "windows", target_os = "macos")))]
                    {
                        let _ = view;
                    }
                }
            }
            out
        };

        Ok(TaskManagerSnapshot {
            total_memory_bytes,
            system_memory_bytes: task_manager::read_system_total_memory_bytes(),
            total_cpu_percent,
            cpu_cores: task_manager::available_cpu_cores(),
            processes,
            tabs,
        })
    })
    .await
    .map_err(|err| format!("task manager command failed: {err}"))?
}

#[tauri::command]
fn end_tab_process(
    window_label: String,
    tab_id: u64,
    webview: Webview,
    app: AppHandle,
    state: State<'_, ShellState>,
) -> Result<ShellSnapshot, String> {
    let win = trusted_caller_window(&webview, &state)?;
    let target_url: Option<Url> = {
        let browser = state.browser.lock().expect("shell state lock poisoned");
        let inner = browser
            .windows
            .get(&window_label)
            .ok_or_else(|| "target window is unavailable".to_string())?;
        let raw_url = if inner.snapshot.active_tab == tab_id {
            inner.snapshot.navigation.url.clone()
        } else {
            inner
                .background_navigation
                .get(&tab_id)
                .map(|n| n.url.clone())
                .unwrap_or_default()
        };
        Url::parse(&raw_url)
            .ok()
            .filter(is_allowed_content_navigation)
    };

    #[cfg(target_os = "linux")]
    {
        let w_owned = window_label.clone();
        let app_h = app.clone();
        run_on_gtk_main_sync(&app, move || {
            use webkit2gtk::WebViewExt;
            let view_opt = CONTENT_LAYERS.with(|cell| {
                cell.borrow()
                    .get(&w_owned)
                    .and_then(|l| l.content_views.get(&tab_id).cloned())
            });
            if let Some(wv) = view_opt {
                wv.terminate_web_process();
            }
            backdrop::detach(&app_h, &w_owned, tab_id);
            remove_linux_content_tab(&app_h, &w_owned, tab_id, true);
            Ok(())
        })?;
    }

    #[cfg(not(target_os = "linux"))]
    {
        let label = content_label(tab_id);
        if let Some(view) = app.get_webview(&label) {
            let _ = view.close();
        }
        clear_non_linux_content_caches(&app, &label);
        clear_non_linux_window_layer_cache(&window_label);
    }

    sync_shell_after_mutation(&app, &state, &window_label, |inner| {
        inner.navigated_tabs.remove(&tab_id);
        if let Some(url) = target_url {
            inner.pending_restore_urls.insert(tab_id, url);
        }
    });

    state
        .snapshot_for(&win)
        .ok_or_else(|| "window is unavailable".to_string())
}

#[tauri::command]
fn list_saved_logins(
    webview: Webview,
    state: State<'_, ShellState>,
) -> Result<Vec<SavedLoginSummary>, String> {
    let win = trusted_caller_window(&webview, &state)?;
    state.require_regular(&win)?;
    let browser = state.browser.lock().expect("shell state lock poisoned");
    Ok(browser.passwords.summaries())
}

#[tauri::command]
#[allow(clippy::too_many_arguments)]
fn save_login_credential(
    origin: String,
    username: String,
    email: Option<String>,
    site_name: Option<String>,
    password: String,
    webview: Webview,
    app: AppHandle,
    state: State<'_, ShellState>,
) -> Result<SavedLoginSummary, String> {
    let win = trusted_caller_window(&webview, &state)?;
    state.require_regular(&win)?;
    let now_ms = now_epoch_ms();
    let created = {
        let mut browser = state.browser.lock().expect("shell state lock poisoned");
        browser
            .passwords
            .upsert(origin, username, email, site_name, password, now_ms)?
    };
    sync_shared_mutation_and_broadcast(&app, &state, &win, |_| {});
    Ok(created)
}

#[tauri::command]
fn delete_saved_login(
    id: u64,
    webview: Webview,
    app: AppHandle,
    state: State<'_, ShellState>,
) -> Result<bool, String> {
    let win = trusted_caller_window(&webview, &state)?;
    state.require_regular(&win)?;
    let removed = {
        let mut browser = state.browser.lock().expect("shell state lock poisoned");
        browser.passwords.remove(id)?
    };
    if removed {
        sync_shared_mutation_and_broadcast(&app, &state, &win, |_| {});
    }
    Ok(removed)
}

#[tauri::command]
fn reveal_login_password(
    id: u64,
    webview: Webview,
    state: State<'_, ShellState>,
) -> Result<String, String> {
    let win = trusted_caller_window(&webview, &state)?;
    state.require_regular(&win)?;
    let browser = state.browser.lock().expect("shell state lock poisoned");
    browser
        .passwords
        .reveal_password(id)
        .ok_or_else(|| "Saved login not found".to_string())
}

#[tauri::command]
fn copy_login_password(
    id: u64,
    webview: Webview,
    app: AppHandle,
    state: State<'_, ShellState>,
) -> Result<(), String> {
    let win = trusted_caller_window(&webview, &state)?;
    state.require_regular(&win)?;
    let pw = {
        let browser = state.browser.lock().expect("shell state lock poisoned");
        browser
            .passwords
            .reveal_password(id)
            .ok_or_else(|| "Saved login not found".to_string())?
    };
    #[cfg(target_os = "linux")]
    {
        run_on_gtk_main_sync(&app, move || {
            let clipboard = gtk::Clipboard::get(&gdk::SELECTION_CLIPBOARD);
            clipboard.set_text(&pw);
            clipboard.store();
            Ok(())
        })?;
    }
    #[cfg(not(target_os = "linux"))]
    {
        let _ = app;
        platform::copy_text_to_clipboard(&pw)?;
    }
    Ok(())
}

#[tauri::command]
#[allow(clippy::too_many_arguments)]
fn respond_save_password_prompt(
    save: bool,
    never: Option<bool>,
    username: Option<String>,
    email: Option<String>,
    password: Option<String>,
    site_name: Option<String>,
    webview: Webview,
    app: AppHandle,
    state: State<'_, ShellState>,
) -> Result<ShellSnapshot, String> {
    let win = trusted_caller_window(&webview, &state)?;
    let prompt = {
        let mut browser = state.browser.lock().expect("shell state lock poisoned");
        browser
            .windows
            .get_mut(&win)
            .and_then(|inner| inner.pending_save_password_prompt.take())
    };
    if let Some(p) = prompt {
        if save {
            let now_ms = now_epoch_ms();
            let final_user = username
                .map(|s| s.trim().to_string())
                .filter(|s| !s.is_empty())
                .unwrap_or(p.username);
            let final_email = email
                .map(|s| s.trim().to_string())
                .or_else(|| (!p.email.trim().is_empty()).then_some(p.email));
            let final_pass = password.filter(|s| !s.is_empty()).unwrap_or(p.password);
            let final_site = site_name
                .map(|s| s.trim().to_string())
                .filter(|s| !s.is_empty())
                .or_else(|| (!p.site_name.trim().is_empty()).then_some(p.site_name));
            let target_url = if p.url.trim().is_empty() {
                p.origin
            } else {
                p.url
            };
            let mut browser = state.browser.lock().expect("shell state lock poisoned");
            browser.passwords.upsert(
                target_url,
                final_user,
                final_email,
                final_site,
                final_pass,
                now_ms,
            )?;
        } else if never.unwrap_or(false) {
            let mut browser = state.browser.lock().expect("shell state lock poisoned");
            let _ = browser.passwords.mark_never_save(&p.origin);
        }
    }
    sync_shared_mutation_and_broadcast(&app, &state, &win, |_| {})
        .ok_or_else(|| "window is unavailable".to_string())
}

#[tauri::command]
fn respond_close_window_prompt(
    confirm: bool,
    dont_ask_again: Option<bool>,
    webview: Webview,
    app: AppHandle,
    state: State<'_, ShellState>,
) -> Result<ShellSnapshot, String> {
    let win = trusted_caller_window(&webview, &state)?;
    let (is_private, should_close) = {
        let mut browser = state.browser.lock().expect("shell state lock poisoned");
        let is_priv = browser
            .windows
            .get(&win)
            .is_some_and(|inner| inner.private_session_id.is_some());
        if let Some(inner) = browser.windows.get_mut(&win) {
            inner.pending_close_prompt = None;
            if confirm {
                inner.close_confirmed = true;
            }
        }
        if dont_ask_again.unwrap_or(false) && !is_priv {
            browser.preferences.confirm_close_multiple_tabs = false;
            let _ = browser.preferences.save_to_path(&state.preferences_path);
        }
        (is_priv, confirm)
    };
    let _ = is_private;
    let snapshot = sync_shared_mutation_and_broadcast(&app, &state, &win, |_| {})
        .ok_or_else(|| "window is unavailable".to_string())?;
    if should_close {
        let app_h = app.clone();
        let w = win.clone();
        tauri::async_runtime::spawn(async move {
            if let Some(window) = app_h.get_window(&w) {
                let _ = window.close();
            }
        });
    }
    Ok(snapshot)
}

#[tauri::command]
fn autofill_active_tab(
    login_id: Option<u64>,
    webview: Webview,
    app: AppHandle,
    state: State<'_, ShellState>,
) -> Result<bool, String> {
    let win = trusted_caller_window(&webview, &state)?;
    state.require_regular(&win)?;
    let (tab_id, cred) = {
        let browser = state.browser.lock().expect("shell state lock poisoned");
        let inner = browser
            .windows
            .get(&win)
            .ok_or_else(|| "window is unavailable".to_string())?;
        if !matches!(inner.snapshot.active_page, ShellPage::Web) {
            return Ok(false);
        }
        let origin = site_origin(&inner.snapshot.navigation.url)
            .ok_or_else(|| "No active web origin".to_string())?;
        let chosen = if let Some(id) = login_id {
            browser
                .passwords
                .get_by_id(id)
                .filter(|l| l.origin == origin)
                .cloned()
        } else {
            browser
                .passwords
                .matching_for_origin(&origin)
                .into_iter()
                .next()
                .cloned()
        };
        (inner.snapshot.active_tab, chosen)
    };
    let Some(login) = cred else {
        return Ok(false);
    };
    let user_json = serde_json::to_string(&login.username).unwrap_or_default();
    let email_json = serde_json::to_string(&login.email).unwrap_or_default();
    let pass_json = serde_json::to_string(&login.password).unwrap_or_default();
    let js = format!(
        r#"(function(){{
  var u = {user_json}, e = {email_json}, p = {pass_json};
  var pw = document.querySelector('input[type="password"]');
  var scope = (pw && pw.form) || document;
  var emailEl = scope.querySelector('input[type="email"], input[autocomplete="email"], input[name*="email" i], input[id*="email" i]');
  var usrEl = scope.querySelector('input[autocomplete="username"], input[name*="user" i], input[name*="login" i], input[id*="user" i], input[id*="login" i], input[type="text"]');
  if (!usrEl || usrEl === pw) {{
    usrEl = document.querySelector('input[autocomplete="username"], input[type="email"], input[name*="user" i], input[name*="mail" i], input[id*="user" i], input[id*="mail" i], input[type="text"]');
  }}
  function setVal(el, val) {{
    if (!el || !val) return false;
    var desc = Object.getOwnPropertyDescriptor(window.HTMLInputElement.prototype, "value");
    if (desc && desc.set) desc.set.call(el, val); else el.value = val;
    el.dispatchEvent(new Event("input", {{ bubbles: true }}));
    el.dispatchEvent(new Event("change", {{ bubbles: true }}));
    return true;
  }}
  var filled = false;
  if (emailEl && emailEl !== pw && e) {{
    filled = setVal(emailEl, e) || filled;
  }}
  if (usrEl && usrEl !== pw && usrEl !== emailEl) {{
    filled = setVal(usrEl, u || e) || filled;
  }} else if (usrEl && usrEl !== pw && !e) {{
    filled = setVal(usrEl, u) || filled;
  }}
  if (pw) {{
    filled = setVal(pw, p) || filled;
  }}
  return filled ? "1" : "0";
}})();"#
    );

    #[cfg(target_os = "linux")]
    {
        let w_owned = win.clone();
        let (tx, rx) = std::sync::mpsc::channel::<bool>();
        let _ = app.run_on_main_thread(move || {
            use webkit2gtk::WebViewExt;
            let view_opt = CONTENT_LAYERS.with(|cell| {
                cell.borrow()
                    .get(&w_owned)
                    .and_then(|l| l.content_views.get(&tab_id).cloned())
            });
            let Some(wv) = view_opt else {
                let _ = tx.send(false);
                return;
            };
            wv.evaluate_javascript(&js, None, None, None::<&gio::Cancellable>, move |res| {
                let ok = res.ok().is_some_and(|val| val.to_string().trim() == "1");
                let _ = tx.send(ok);
            });
        });
        Ok(rx.recv_timeout(Duration::from_secs(2)).unwrap_or(false))
    }
    #[cfg(not(target_os = "linux"))]
    {
        if let Some(view) = app.get_webview(&content_label(tab_id)) {
            view.eval(&js)
                .map_err(|err| format!("failed to autofill active tab: {err}"))?;
            return Ok(true);
        }
        Ok(false)
    }
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
struct TranslateSelectionEvent {
    text: String,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
struct TranslateTextResult {
    original_text: String,
    translated_text: String,
    detected_source_lang: Option<String>,
    target_lang: String,
}

fn parse_google_translate_payload(raw: &[u8]) -> Result<(String, Option<String>), String> {
    let parsed: serde_json::Value = serde_json::from_slice(raw)
        .map_err(|_| "Translation service returned invalid JSON".to_string())?;
    let segments = parsed
        .get(0)
        .and_then(|v| v.as_array())
        .ok_or_else(|| "Translation service returned an unexpected format".to_string())?;
    let mut out = String::new();
    for seg in segments {
        if let Some(piece) = seg.get(0).and_then(|v| v.as_str()) {
            out.push_str(piece);
        }
    }
    let detected = parsed
        .get(2)
        .and_then(|v| v.as_str())
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty());
    if out.trim().is_empty() {
        return Err("Translation returned empty output".to_string());
    }
    Ok((out, detected))
}

#[tauri::command]
async fn translate_text(
    text: String,
    target_lang: Option<String>,
    webview: Webview,
    state: State<'_, ShellState>,
) -> Result<TranslateTextResult, String> {
    let win = trusted_caller_window(&webview, &state)?;
    let trimmed = text.trim();
    if trimmed.is_empty() {
        return Err("Highlight some text to translate.".to_string());
    }
    let capped: String = trimmed.chars().take(4000).collect();

    let (preferred_lang, endpoint) = {
        let browser = state.browser.lock().expect("shell state lock poisoned");
        let prefs = browser.preferences_for(&win);
        (
            prefs.translate_language.clone(),
            prefs.translate_endpoint.clone(),
        )
    };
    let lang = target_lang
        .as_deref()
        .map(crate::preferences::sanitize_translate_language)
        .unwrap_or(preferred_lang);

    tauri::async_runtime::spawn_blocking(move || -> Result<TranslateTextResult, String> {
        if !endpoint.is_empty() {
            let body = serde_json::json!({
                "q": capped,
                "source": "auto",
                "target": lang,
                "format": "text"
            })
            .to_string();
            let response_bytes = platform::http_post_json(&endpoint, &body, 1_048_576, 12)
                .map_err(|err| format!("Translation endpoint error ({endpoint}): {err}"))?;
            let parsed: serde_json::Value = serde_json::from_slice(&response_bytes)
                .map_err(|_| "Translation endpoint returned invalid JSON".to_string())?;
            let translated_text = parsed
                .get("translatedText")
                .and_then(|v| v.as_str())
                .map(str::to_string)
                .ok_or_else(|| {
                    "Translation endpoint response missing `translatedText`".to_string()
                })?;
            let detected_source_lang = parsed
                .get("detectedLanguage")
                .and_then(|v| v.get("language"))
                .and_then(|v| v.as_str())
                .map(str::to_string);
            return Ok(TranslateTextResult {
                original_text: capped,
                translated_text,
                detected_source_lang,
                target_lang: lang,
            });
        }

        let request_url = Url::parse_with_params(
            "https://translate.googleapis.com/translate_a/single",
            &[
                ("client", "gtx"),
                ("sl", "auto"),
                ("tl", lang.as_str()),
                ("dt", "t"),
                ("q", capped.as_str()),
            ],
        )
        .map_err(|err| format!("failed to build translation URL: {err}"))?;
        let response_bytes = platform::http_get_bytes(request_url.as_str(), 1_048_576, 10)
            .map_err(|err| format!("Could not reach translation service: {err}"))?;
        let (translated_text, detected_source_lang) =
            parse_google_translate_payload(&response_bytes)?;
        Ok(TranslateTextResult {
            original_text: capped,
            translated_text,
            detected_source_lang,
            target_lang: lang,
        })
    })
    .await
    .map_err(|err| format!("Translation worker failed: {err}"))?
}

#[tauri::command]
fn copy_plain_text(
    text: String,
    webview: Webview,
    app: AppHandle,
    state: State<'_, ShellState>,
) -> Result<(), String> {
    let _win = trusted_caller_window(&webview, &state)?;
    #[cfg(target_os = "linux")]
    {
        run_on_gtk_main_sync(&app, move || {
            let clipboard = gtk::Clipboard::get(&gdk::SELECTION_CLIPBOARD);
            clipboard.set_text(&text);
            clipboard.store();
            Ok(())
        })?;
    }
    #[cfg(not(target_os = "linux"))]
    {
        let _ = app;
        platform::copy_text_to_clipboard(&text)?;
    }
    Ok(())
}

#[cfg(target_os = "linux")]
fn reapply_shields_to_open_tabs(
    app: &AppHandle,
    target_host: Option<&str>,
    reload_win: Option<&str>,
) {
    let target_host = target_host.map(shields::normalize_host);
    let reload_win = reload_win.map(str::to_string);
    let app_h = app.clone();
    let _ = app.run_on_main_thread(move || {
        use webkit2gtk::WebViewExt;
        let state = app_h.state::<ShellState>();
        let views: Vec<(String, u64, webkit2gtk::WebView, bool)> = CONTENT_LAYERS.with(|cell| {
            let layers = cell.borrow();
            let browser = state.browser.lock().expect("shell state lock poisoned");
            let mut out = Vec::new();
            for (win_label, layer) in layers.iter() {
                let active_id = browser
                    .windows
                    .get(win_label)
                    .map(|inner| inner.snapshot.active_tab);
                for (&tab_id, view) in &layer.content_views {
                    out.push((
                        win_label.clone(),
                        tab_id,
                        view.clone(),
                        active_id == Some(tab_id),
                    ));
                }
            }
            out
        });

        for (win_label, _tab_id, view, is_active) in views {
            let uri = view.uri().map(|u| u.to_string()).unwrap_or_default();
            let host = host_from_url(&uri);
            let matches = match (&target_host, &host) {
                (Some(wanted), Some(actual)) => wanted == actual,
                (None, Some(_)) => true,
                _ => false,
            };
            if matches {
                sync_webview_shields_for_url(&app_h, &view, &uri);
                if is_active && reload_win.as_deref() == Some(win_label.as_str()) {
                    view.reload_bypass_cache();
                }
            }
        }
    });
}

#[tauri::command]
fn update_site_shields(
    host: String,
    patch: SiteShieldsPatch,
    webview: Webview,
    app: AppHandle,
    state: State<'_, ShellState>,
) -> Result<ShellSnapshot, String> {
    let win = trusted_caller_window(&webview, &state)?;
    let normalized = shields::normalize_host(&host);
    if normalized.is_empty() {
        return Err("No active website host for Shields".to_string());
    }
    let is_regular = state.profile_for(&win)?.is_none();
    let shields_to_save = {
        let mut browser = state.browser.lock().expect("shell state lock poisoned");
        browser.shields.update_site(&normalized, patch);
        is_regular.then(|| browser.shields.clone())
    };
    if let Some(store) = shields_to_save {
        let _ = store.save_to_path(&state.shields_path);
    }
    #[cfg(target_os = "linux")]
    reapply_shields_to_open_tabs(&app, Some(&normalized), Some(&win));
    #[cfg(target_os = "windows")]
    reapply_windows_shields_to_open_tabs(&app, Some(&normalized), Some(&win));

    sync_shared_mutation_and_broadcast(&app, &state, &win, |_| {})
        .ok_or_else(|| "window is unavailable".to_string())
}

#[tauri::command]
fn update_shields_defaults(
    patch: SiteShieldsPatch,
    webview: Webview,
    app: AppHandle,
    state: State<'_, ShellState>,
) -> Result<ShellSnapshot, String> {
    let win = trusted_caller_window(&webview, &state)?;
    state.require_regular(&win)?;
    let (shields_to_save, block_3p_cookies) = {
        let mut browser = state.browser.lock().expect("shell state lock poisoned");
        let defaults = browser.shields.update_defaults(patch);
        (browser.shields.clone(), defaults.block_third_party_cookies)
    };
    shields_to_save.save_to_path(&state.shields_path)?;
    #[cfg(target_os = "linux")]
    {
        storage::linux::set_cookie_accept_policy(&app, block_3p_cookies);
        reapply_shields_to_open_tabs(&app, None, None);
    }
    #[cfg(target_os = "windows")]
    {
        let _ = block_3p_cookies;
        reapply_windows_shields_to_open_tabs(&app, None, None);
    }
    sync_shared_mutation_and_broadcast(&app, &state, &win, |_| {})
        .ok_or_else(|| "window is unavailable".to_string())
}

#[tauri::command]
fn update_shields_custom_rules(
    rules: String,
    webview: Webview,
    app: AppHandle,
    state: State<'_, ShellState>,
) -> Result<ShellSnapshot, String> {
    let win = trusted_caller_window(&webview, &state)?;
    state.require_regular(&win)?;
    let shields_to_save = {
        let mut browser = state.browser.lock().expect("shell state lock poisoned");
        browser.shields.set_custom_rules(rules.clone());
        browser.shields.clone()
    };
    shields_to_save.save_to_path(&state.shields_path)?;
    #[cfg(target_os = "linux")]
    {
        let store_dir = state.content_filters_dir.clone();
        let rules_copy = rules;
        run_on_gtk_main_sync(&app, move || {
            shields::linux::update_custom_rules_in_engine(&store_dir, &rules_copy).map(|_| ())
        })?;
        reapply_shields_to_open_tabs(&app, None, None);
    }
    #[cfg(target_os = "windows")]
    {
        let _ = rules;
        reapply_windows_shields_to_open_tabs(&app, None, None);
    }
    sync_shared_mutation_and_broadcast(&app, &state, &win, |_| {})
        .ok_or_else(|| "window is unavailable".to_string())
}

#[cfg(target_os = "linux")]
fn extract_tls_certificate_info(
    cert: &gio::TlsCertificate,
    flags: gio::TlsCertificateFlags,
) -> TlsCertificateInfo {
    use gio::prelude::TlsCertificateExt;

    let subject = cert
        .subject_name()
        .map(|s| format_dn_summary(s.as_str()))
        .unwrap_or_else(|| "Unknown".to_string());
    let issuer = cert
        .issuer_name()
        .map(|s| format_dn_summary(s.as_str()))
        .unwrap_or_else(|| "Unknown".to_string());
    let valid_from = cert
        .not_valid_before()
        .and_then(|dt| dt.format("%Y-%m-%d %H:%M UTC").ok())
        .map(|s| s.to_string());
    let valid_until = cert
        .not_valid_after()
        .and_then(|dt| dt.format("%Y-%m-%d %H:%M UTC").ok())
        .map(|s| s.to_string());
    let san_dns_names = cert
        .dns_names()
        .into_iter()
        .filter_map(|b| std::str::from_utf8(b.as_ref()).ok().map(str::to_string))
        .take(16)
        .collect();
    let sha256_fingerprint = cert
        .certificate_pem()
        .and_then(|pem| extract_pem_sha256_fingerprint(pem.as_str()));
    let errors = describe_tls_flags(flags);

    let mut chain = vec![subject.clone()];
    let mut cursor = cert.issuer();
    let mut depth = 0;
    while let Some(next_cert) = cursor {
        if depth >= 6 {
            break;
        }
        depth += 1;
        let label = next_cert
            .subject_name()
            .map(|s| format_dn_summary(s.as_str()))
            .unwrap_or_else(|| "Intermediate CA".to_string());
        chain.push(label);
        cursor = next_cert.issuer();
    }

    TlsCertificateInfo {
        subject,
        issuer,
        valid_from,
        valid_until,
        san_dns_names,
        sha256_fingerprint,
        errors,
        chain,
    }
}

#[cfg(target_os = "linux")]
fn resolve_profile_web_context(
    app: &AppHandle,
    state: &ShellState,
    profile: Option<u64>,
) -> Result<webkit2gtk::WebContext, String> {
    if let Some(private_id) = profile {
        private::context(app, private_id)
    } else {
        let (restore_session_cookies, block_3p_cookies) = {
            let browser = state.browser.lock().expect("shell state lock poisoned");
            (
                browser.preferences.startup == StartupPreference::RestoreSession,
                browser.shields.defaults.block_third_party_cookies,
            )
        };
        Ok(storage::linux::regular_context(
            app,
            &state.profile_dir,
            restore_session_cookies,
            block_3p_cookies,
        ))
    }
}

fn security_as_str(security: ConnectionSecurity) -> &'static str {
    match security {
        ConnectionSecurity::Neutral => "neutral",
        ConnectionSecurity::Secure => "secure",
        ConnectionSecurity::Local => "local",
        ConnectionSecurity::Insecure => "insecure",
        ConnectionSecurity::TlsError => "tls-error",
        ConnectionSecurity::LoadError => "load-error",
    }
}

fn build_site_info_for_window(
    app: &AppHandle,
    state: &ShellState,
    win: &str,
) -> Result<SiteInfoSnapshot, String> {
    let (
        profile,
        active_tab,
        url,
        security,
        error_summary,
        is_web,
        permissions,
        requested_permissions,
        has_custom,
    ) = {
        let browser = state.browser.lock().expect("shell state lock poisoned");
        let inner = browser
            .windows
            .get(win)
            .ok_or_else(|| "window is unavailable".to_string())?;
        let profile = inner.private_session_id;
        let is_web = matches!(inner.snapshot.active_page, ShellPage::Web);
        let url = if is_web {
            inner.snapshot.navigation.url.clone()
        } else {
            String::new()
        };
        let host = is_web.then(|| host_from_url(&url)).flatten();
        let store = browser.site_permissions_for(profile);
        let permissions = store
            .map(|s| s.for_host(host.as_deref()))
            .unwrap_or_default();
        let has_custom = store.is_some_and(|s| s.has_custom(host.as_deref()));
        let mut requested_permissions: Vec<SitePermissionKind> = Vec::new();
        if let Some(ref host_str) = host {
            if let Some(recorded) = inner.requested_site_permissions.get(host_str) {
                for kind in recorded {
                    if !requested_permissions.contains(kind) {
                        requested_permissions.push(*kind);
                    }
                }
            }
            for prompt in &inner.pending_permission_prompts {
                if prompt.host == *host_str {
                    for kind in &prompt.permissions {
                        if !requested_permissions.contains(kind) {
                            requested_permissions.push(*kind);
                        }
                    }
                }
            }
        }
        (
            profile,
            inner.snapshot.active_tab,
            url,
            inner.snapshot.navigation.security,
            inner.snapshot.navigation.error_summary.clone(),
            is_web,
            permissions,
            requested_permissions,
            has_custom,
        )
    };

    let host = is_web.then(|| host_from_url(&url)).flatten();
    let origin = if is_web {
        Url::parse(&url)
            .ok()
            .map(|u| u.origin().ascii_serialization())
    } else {
        None
    };

    #[cfg(target_os = "linux")]
    let (certificate, cookies, storage_bytes, storage_types) = if let Some(ref host_str) = host {
        let app_h = app.clone();
        let win_owned = win.to_string();
        let url_owned = url.clone();
        let host_owned = host_str.clone();
        run_on_gtk_main_sync(app, move || {
            use webkit2gtk::WebViewExt;

            let live_view: Option<webkit2gtk::WebView> = CONTENT_LAYERS.with(|cell| {
                cell.borrow()
                    .get(&win_owned)
                    .and_then(|layer| layer.content_views.get(&active_tab).cloned())
            });

            let cert_info = live_view
                .as_ref()
                .and_then(|view| view.tls_info())
                .map(|(cert, flags)| extract_tls_certificate_info(&cert, flags));

            let context_opt = live_view
                .as_ref()
                .and_then(|view| view.context())
                .or_else(|| {
                    let st = app_h.state::<ShellState>();
                    resolve_profile_web_context(&app_h, &st, profile).ok()
                });

            let (cookies, bytes, types) = if let Some(ctx) = context_opt {
                storage::linux::inspect_site_storage_and_cookies(&ctx, &url_owned, &host_owned)
            } else {
                (Vec::new(), 0, Vec::new())
            };

            Ok((cert_info, cookies, bytes, types))
        })?
    } else {
        (None, Vec::new(), 0, Vec::new())
    };

    #[cfg(not(target_os = "linux"))]
    let (certificate, cookies, storage_bytes, storage_types) = (None, Vec::new(), 0u64, Vec::new());

    Ok(SiteInfoSnapshot {
        url,
        host,
        origin,
        security: security_as_str(security).to_string(),
        error_summary,
        certificate,
        cookies,
        storage_bytes,
        storage_types,
        permissions,
        requested_permissions,
        has_custom_permissions: has_custom,
        private_mode: profile.is_some(),
    })
}

#[tauri::command]
fn get_site_info(
    webview: Webview,
    app: AppHandle,
    state: State<'_, ShellState>,
) -> Result<SiteInfoSnapshot, String> {
    let win = trusted_caller_window(&webview, &state)?;
    build_site_info_for_window(&app, &state, &win)
}

#[tauri::command]
fn update_site_permission(
    host: String,
    permission: SitePermissionKind,
    permission_state: PermissionState,
    webview: Webview,
    app: AppHandle,
    state: State<'_, ShellState>,
) -> Result<SiteInfoSnapshot, String> {
    let win = trusted_caller_window(&webview, &state)?;
    let normalized = shields::normalize_host(&host);
    if normalized.is_empty() {
        return Err("No active website host for site permissions".to_string());
    }
    let profile = state.profile_for(&win)?;
    let now_ms = now_epoch_ms();
    sync_shared_mutation_and_broadcast(&app, &state, &win, |browser| {
        let persist = profile
            .is_none()
            .then_some(state.site_permissions_path.as_path());
        browser.edit_site_permissions(profile, persist, |store| {
            store.set_permission(&normalized, permission, permission_state, now_ms);
        });
    });
    #[cfg(target_os = "windows")]
    clear_windows_profile_permission_overrides(&app, &win, &normalized, Some(permission));
    build_site_info_for_window(&app, &state, &win)
}

#[tauri::command]
fn reset_site_permissions(
    host: String,
    webview: Webview,
    app: AppHandle,
    state: State<'_, ShellState>,
) -> Result<SiteInfoSnapshot, String> {
    let win = trusted_caller_window(&webview, &state)?;
    let normalized = shields::normalize_host(&host);
    if normalized.is_empty() {
        return Err("No active website host for site permissions".to_string());
    }
    let profile = state.profile_for(&win)?;
    sync_shared_mutation_and_broadcast(&app, &state, &win, |browser| {
        let persist = profile
            .is_none()
            .then_some(state.site_permissions_path.as_path());
        browser.edit_site_permissions(profile, persist, |store| {
            store.reset_site(&normalized);
        });
    });
    #[cfg(target_os = "windows")]
    clear_windows_profile_permission_overrides(&app, &win, &normalized, None);
    build_site_info_for_window(&app, &state, &win)
}

#[tauri::command]
fn respond_permission_prompt(
    id: u64,
    decision: PermissionPromptDecision,
    webview: Webview,
    app: AppHandle,
    state: State<'_, ShellState>,
) -> Result<ShellSnapshot, String> {
    let win = trusted_caller_window(&webview, &state)?;
    let profile = state.profile_for(&win)?;
    let prompt_opt = {
        let browser = state.browser.lock().expect("shell state lock poisoned");
        browser.windows.get(&win).and_then(|inner| {
            inner
                .pending_permission_prompts
                .iter()
                .find(|p| p.id == id)
                .cloned()
        })
    };

    if let Some(ref prompt) = prompt_opt {
        let now_ms = now_epoch_ms();
        match decision {
            PermissionPromptDecision::Allow => {
                let mut browser = state.browser.lock().expect("shell state lock poisoned");
                let persist = profile
                    .is_none()
                    .then_some(state.site_permissions_path.as_path());
                browser.edit_site_permissions(profile, persist, |store| {
                    for kind in &prompt.permissions {
                        store.set_permission(&prompt.host, *kind, PermissionState::Allow, now_ms);
                    }
                });
            }
            PermissionPromptDecision::Block => {
                let mut browser = state.browser.lock().expect("shell state lock poisoned");
                let persist = profile
                    .is_none()
                    .then_some(state.site_permissions_path.as_path());
                browser.edit_site_permissions(profile, persist, |store| {
                    for kind in &prompt.permissions {
                        store.set_permission(&prompt.host, *kind, PermissionState::Block, now_ms);
                    }
                });
            }
            PermissionPromptDecision::Dismiss => {}
        }
    }

    #[cfg(target_os = "linux")]
    {
        let _ = run_on_gtk_main_sync(&app, move || {
            use gtk::prelude::WidgetExt;
            use webkit2gtk::PermissionRequestExt;
            let entry = PENDING_PERMISSION_REQUESTS.with(|cell| cell.borrow_mut().remove(&id));
            if let Some(handle) = entry {
                match decision {
                    PermissionPromptDecision::Allow => {
                        handle.request.allow();
                        // Return focus to the content webview so subsequent getUserMedia()
                        // toggles in meeting apps are not blocked by GetUserMediaRequiresFocus.
                        CONTENT_LAYERS.with(|cell| {
                            if let Some(view) = cell
                                .borrow()
                                .get(&handle.win)
                                .and_then(|layer| layer.content_views.get(&handle.tab_id))
                            {
                                view.grab_focus();
                            }
                        });
                    }
                    PermissionPromptDecision::Block | PermissionPromptDecision::Dismiss => {
                        handle.request.deny()
                    }
                }
            }
            Ok(())
        });
    }

    #[cfg(target_os = "windows")]
    platform::webview::windows::resolve_permission_prompt(
        &app,
        id,
        matches!(decision, PermissionPromptDecision::Allow),
    );

    #[cfg(target_os = "macos")]
    platform::webview::macos::resolve_permission_prompt(
        &app,
        id,
        matches!(decision, PermissionPromptDecision::Allow),
    );

    let snapshot = sync_shared_mutation_and_broadcast(&app, &state, &win, |browser| {
        if let Some(inner) = browser.windows.get_mut(&win) {
            inner.pending_permission_prompts.retain(|p| p.id != id);
        }
    })
    .ok_or_else(|| "window is unavailable".to_string())?;

    #[cfg(not(target_os = "linux"))]
    if matches!(decision, PermissionPromptDecision::Allow)
        && let Some(prompt) = prompt_opt
    {
        focus_content_tab(&app, &win, prompt.tab_id);
    }

    Ok(snapshot)
}

#[tauri::command]
fn delete_site_cookie(
    url: String,
    name: String,
    domain: String,
    path: String,
    webview: Webview,
    app: AppHandle,
    state: State<'_, ShellState>,
) -> Result<SiteInfoSnapshot, String> {
    let win = trusted_caller_window(&webview, &state)?;
    let profile = state.profile_for(&win)?;
    #[cfg(target_os = "linux")]
    {
        let app_h = app.clone();
        let profile_dir = profile.is_none().then(|| state.profile_dir.clone());
        run_on_gtk_main_sync(&app, move || {
            let st = app_h.state::<ShellState>();
            let ctx = resolve_profile_web_context(&app_h, &st, profile)?;
            storage::linux::delete_site_cookie_sync(
                &ctx,
                profile_dir.as_deref(),
                &url,
                &name,
                &domain,
                &path,
            )?;
            Ok(())
        })?;
    }
    build_site_info_for_window(&app, &state, &win)
}

#[tauri::command]
fn clear_site_data(
    url: String,
    host: String,
    webview: Webview,
    app: AppHandle,
    state: State<'_, ShellState>,
) -> Result<SiteInfoSnapshot, String> {
    let win = trusted_caller_window(&webview, &state)?;
    let normalized = shields::normalize_host(&host);
    if normalized.is_empty() {
        return Err("No active website host to clear site data".to_string());
    }
    let profile = state.profile_for(&win)?;
    #[cfg(target_os = "linux")]
    {
        let app_h = app.clone();
        let profile_dir = profile.is_none().then(|| state.profile_dir.clone());
        let host_owned = normalized.clone();
        run_on_gtk_main_sync(&app, move || {
            let st = app_h.state::<ShellState>();
            let ctx = resolve_profile_web_context(&app_h, &st, profile)?;
            storage::linux::clear_site_data_sync(&ctx, profile_dir.as_deref(), &url, &host_owned)?;
            Ok(())
        })?;
    }
    build_site_info_for_window(&app, &state, &win)
}

#[tauri::command]
fn get_browsing_data_summary(
    time_range: BrowsingDataTimeRange,
    webview: Webview,
    app: AppHandle,
    state: State<'_, ShellState>,
) -> Result<BrowsingDataSummary, String> {
    let win = trusted_caller_window(&webview, &state)?;
    let profile = state.profile_for(&win)?;
    let cutoff_ms = time_range.cutoff_ms(now_epoch_ms());

    let (history_count, download_count, permission_site_count, wallpaper_upload_count) = {
        let browser = state.browser.lock().expect("shell state lock poisoned");
        let history_count = if profile.is_none() {
            browser.history.count_since(cutoff_ms)
        } else {
            0
        };
        let download_count = browser
            .downloads_for(profile)
            .map_or(0, |d| d.count_finished_since(cutoff_ms));
        let permission_site_count = browser
            .site_permissions_for(profile)
            .map_or(0, |p| p.count_since(cutoff_ms));
        let wallpaper_upload_count = if profile.is_none() {
            browser.wallpapers.count_custom_since(cutoff_ms)
        } else {
            0
        };
        (
            history_count,
            download_count,
            permission_site_count,
            wallpaper_upload_count,
        )
    };

    #[cfg(target_os = "linux")]
    let (cookie_site_count, cache_bytes) = {
        let app_h = app.clone();
        run_on_gtk_main_sync(&app, move || {
            let st = app_h.state::<ShellState>();
            let ctx = resolve_profile_web_context(&app_h, &st, profile)?;
            Ok(storage::linux::measure_browsing_data_sync(&ctx))
        })?
    };
    #[cfg(not(target_os = "linux"))]
    let (cookie_site_count, cache_bytes) = (0usize, 0u64);

    Ok(BrowsingDataSummary {
        time_range,
        history_count,
        cookie_site_count,
        cache_bytes,
        download_count,
        permission_site_count,
        wallpaper_upload_count,
        private_mode: profile.is_some(),
    })
}

#[tauri::command]
fn delete_browsing_data(
    request: DeleteBrowsingDataRequest,
    webview: Webview,
    app: AppHandle,
    state: State<'_, ShellState>,
) -> Result<DeleteBrowsingDataResult, String> {
    let win = trusted_caller_window(&webview, &state)?;
    let profile = state.profile_for(&win)?;
    let cutoff_ms = request.time_range.cutoff_ms(now_epoch_ms());
    let timespan_secs = request.time_range.duration_secs();

    let mut cleared_history = 0usize;
    let mut cleared_downloads = 0usize;
    let mut cleared_permissions = 0usize;
    let mut cleared_wallpapers = 0usize;

    sync_shared_mutation_and_broadcast(&app, &state, &win, |browser| {
        if request.history && profile.is_none() {
            cleared_history = browser.history.clear_since(cutoff_ms);
            if cleared_history > 0 {
                let _ = browser.history.save_to_path(&state.history_path);
            }
            if browser.quick_sites_store.clear_since(cutoff_ms) {
                let _ = browser
                    .quick_sites_store
                    .save_to_path(&state.quick_sites_path);
            }
        }
        if request.download_history {
            let persist = profile.is_none().then_some(state.downloads_path.as_path());
            cleared_downloads = browser
                .edit_downloads(profile, persist, |d| d.clear_finished_since(cutoff_ms))
                .unwrap_or(0);
        }
        if request.site_permissions {
            let persist = profile
                .is_none()
                .then_some(state.site_permissions_path.as_path());
            cleared_permissions = browser
                .edit_site_permissions(profile, persist, |p| p.clear_since(cutoff_ms))
                .unwrap_or(0);
        }
        if request.wallpaper_cache
            && profile.is_none()
            && let Ok((count, outcome)) = browser.wallpapers.clear_custom_since(cutoff_ms)
        {
            cleared_wallpapers = count;
            if outcome.switched_to_defaults || outcome.active_asset_changed {
                for inner in browser.windows.values_mut() {
                    if inner.private_session_id.is_none() {
                        inner.wallpaper_state.on_switched_to_defaults();
                    }
                }
            }
        }
    });

    let mut cleared_cookies = false;
    let mut cleared_cache = false;

    #[cfg(target_os = "linux")]
    if request.cookies_and_site_data || request.cached_images_and_files {
        use webkit2gtk::WebsiteDataTypes;

        let mut types = WebsiteDataTypes::empty();
        if request.cookies_and_site_data {
            types |= WebsiteDataTypes::COOKIES
                | WebsiteDataTypes::LOCAL_STORAGE
                | WebsiteDataTypes::SESSION_STORAGE
                | WebsiteDataTypes::INDEXEDDB_DATABASES
                | WebsiteDataTypes::WEBSQL_DATABASES
                | WebsiteDataTypes::SERVICE_WORKER_REGISTRATIONS
                | WebsiteDataTypes::HSTS_CACHE
                | WebsiteDataTypes::DEVICE_ID_HASH_SALT
                | WebsiteDataTypes::ITP
                | WebsiteDataTypes::PLUGIN_DATA;
        }
        if request.cached_images_and_files {
            types |= WebsiteDataTypes::DISK_CACHE
                | WebsiteDataTypes::MEMORY_CACHE
                | WebsiteDataTypes::OFFLINE_APPLICATION_CACHE
                | WebsiteDataTypes::DOM_CACHE;
        }

        let app_h = app.clone();
        let profile_dir = profile.is_none().then(|| state.profile_dir.clone());
        let clear_cookies_flag = request.cookies_and_site_data;
        run_on_gtk_main_sync(&app, move || {
            let st = app_h.state::<ShellState>();
            let ctx = resolve_profile_web_context(&app_h, &st, profile)?;
            storage::linux::clear_website_data_sync(&ctx, types, timespan_secs)?;
            if clear_cookies_flag && let Some(dir) = profile_dir.as_deref() {
                if timespan_secs.is_none() {
                    storage::clear_session_cookies_file(dir);
                } else {
                    storage::linux::resnapshot_regular_session_cookies(dir, &ctx);
                }
            }
            Ok(())
        })?;
        cleared_cookies = request.cookies_and_site_data;
        cleared_cache = request.cached_images_and_files;
    }

    Ok(DeleteBrowsingDataResult {
        cleared_history,
        cleared_downloads,
        cleared_permissions,
        cleared_wallpapers,
        cleared_cookies,
        cleared_cache,
    })
}

#[cfg(target_os = "linux")]
fn schedule_preferences_save(app: &AppHandle) {
    use std::cell::Cell;

    thread_local! {
        static PREFS_SAVE_PENDING: Cell<bool> = const { Cell::new(false) };
    }

    let app_handle = app.clone();
    let _ = app.run_on_main_thread(move || {
        if PREFS_SAVE_PENDING.replace(true) {
            return;
        }
        glib::timeout_add_local_once(Duration::from_millis(180), move || {
            PREFS_SAVE_PENDING.set(false);
            let state = app_handle.state::<ShellState>();
            let prefs = state
                .browser
                .lock()
                .expect("shell state lock poisoned")
                .preferences
                .clone();
            let _ = prefs.save_to_path(&state.preferences_path);
        });
    });
}

#[cfg(not(target_os = "linux"))]
fn schedule_preferences_save(app: &AppHandle) {
    let state = app.state::<ShellState>();
    let prefs = state
        .browser
        .lock()
        .expect("shell state lock poisoned")
        .preferences
        .clone();
    let _ = prefs.save_to_path(&state.preferences_path);
}

#[cfg(target_os = "linux")]
fn show_linux_inspector(app: &AppHandle, win: &str, tab_id: u64, force_detach: bool) {
    with_linux_content_tab(app, win, tab_id, move |wv| {
        use webkit2gtk::{SettingsExt, WebInspectorExt, WebViewExt};
        if let Some(settings) = WebViewExt::settings(&wv) {
            settings.set_enable_developer_extras(true);
        }
        if force_detach {
            INSPECTOR_FORCE_DETACH_TABS.with(|cell| {
                cell.borrow_mut().insert(tab_id);
            });
        } else {
            INSPECTOR_DETACHING_TABS.with(|cell| {
                cell.borrow_mut().remove(&tab_id);
            });
            INSPECTOR_FORCE_DETACH_TABS.with(|cell| {
                cell.borrow_mut().remove(&tab_id);
            });
        }
        if let Some(inspector) = wv.inspector() {
            INSPECTOR_OPEN_TABS.with(|cell| {
                cell.borrow_mut().insert(tab_id);
            });
            inspector.show();
        }
    });
}

#[cfg(not(target_os = "linux"))]
fn show_linux_inspector(app: &AppHandle, _win: &str, tab_id: u64, _force_detach: bool) {
    if let Some(view) = app.get_webview(&content_label(tab_id)) {
        view.open_devtools();
    }
}

fn open_inspector_for_active_tab(
    app: &AppHandle,
    state: &ShellState,
    win: &str,
    initial_responsive: Option<ResponsiveViewport>,
) -> Result<ShellSnapshot, String> {
    let (tab_id, can_dock, already_open) = {
        let browser = state.browser.lock().expect("shell state lock poisoned");
        let inner = browser
            .windows
            .get(win)
            .ok_or_else(|| "window is unavailable".to_string())?;
        if inner.snapshot.active_page.is_internal() {
            return Err("Web Inspector is available on website tabs.".to_string());
        }
        let tab_id = inner.snapshot.active_tab;
        let base_content = tab_layout::content_rect_for_layout(
            inner.snapshot.viewport.width,
            inner.snapshot.viewport.height,
            inner.snapshot.browser_layout,
            inner.snapshot.preferences.vertical_tabs,
            inner.snapshot.tabs.len(),
            inner.snapshot.fullscreen,
            inner.snapshot.app_mode,
        );
        let can_dock = cfg!(target_os = "linux")
            && can_dock_in_content(base_content, inner.snapshot.visible_split().is_some());
        let already_open = inner
            .inspector_state
            .is_some_and(|insp| insp.tab_id == tab_id);
        (tab_id, can_dock, already_open)
    };

    let snapshot = sync_shell_after_mutation(app, state, win, |inner| {
        let responsive = initial_responsive.or_else(|| {
            inner
                .inspector_state
                .filter(|insp| insp.tab_id == tab_id)
                .and_then(|insp| insp.responsive)
        });
        let docked = if already_open {
            inner
                .inspector_state
                .is_some_and(|insp| insp.docked && can_dock)
        } else {
            can_dock
        };
        inner.inspector_state = Some(InspectorWindowState {
            tab_id,
            docked,
            responsive,
        });
    })
    .ok_or_else(|| "window is unavailable".to_string())?;

    if !already_open {
        show_linux_inspector(app, win, tab_id, !can_dock);
    }
    Ok(snapshot)
}

fn close_inspector_for_window(
    app: &AppHandle,
    state: &ShellState,
    win: &str,
) -> Result<ShellSnapshot, String> {
    let tab_to_close = {
        let browser = state.browser.lock().expect("shell state lock poisoned");
        browser
            .windows
            .get(win)
            .and_then(|inner| inner.inspector_state.map(|s| s.tab_id))
    };

    let snapshot = sync_shell_after_mutation(app, state, win, |inner| {
        inner.inspector_state = None;
    })
    .ok_or_else(|| "window is unavailable".to_string())?;

    if let Some(tab_id) = tab_to_close {
        close_linux_inspector(app, win, tab_id);
    }
    Ok(snapshot)
}

fn toggle_or_open_inspector(
    app: &AppHandle,
    state: &ShellState,
    win: &str,
    toggle: bool,
) -> Result<ShellSnapshot, String> {
    let is_open_for_active = {
        let browser = state.browser.lock().expect("shell state lock poisoned");
        let inner = browser
            .windows
            .get(win)
            .ok_or_else(|| "window is unavailable".to_string())?;
        if inner.snapshot.active_page.is_internal() {
            return Err("Web Inspector is available on website tabs.".to_string());
        }
        inner
            .inspector_state
            .is_some_and(|insp| insp.tab_id == inner.snapshot.active_tab)
    };

    if toggle && is_open_for_active {
        close_inspector_for_window(app, state, win)
    } else {
        open_inspector_for_active_tab(app, state, win, None)
    }
}

fn apply_inspector_action(
    app: &AppHandle,
    state: &ShellState,
    win: &str,
    action: InspectorAction,
) -> Result<ShellSnapshot, String> {
    match action {
        InspectorAction::Toggle => toggle_or_open_inspector(app, state, win, true),
        InspectorAction::Close => close_inspector_for_window(app, state, win),
        InspectorAction::ResizeDock { width } => {
            if !width.is_finite() {
                return Err("Invalid inspector dock width.".to_string());
            }
            let current = state.snapshot_for(win).ok_or("window is unavailable")?;
            if !current
                .inspector
                .as_ref()
                .is_some_and(|inspector| inspector.docked)
            {
                return Ok(current);
            }
            let base = tab_layout::content_rect_for_layout(
                current.viewport.width,
                current.viewport.height,
                current.browser_layout,
                current.preferences.vertical_tabs,
                current.tabs.len(),
                current.fullscreen,
                current.app_mode,
            );
            let max_width =
                inspector::max_dock_width_in_content(base, current.visible_split().is_some());
            let clamped = clamp_preferred_dock_width(width.min(max_width));
            if clamped == current.preferences.inspector_dock_width {
                return Ok(current);
            }
            let snapshot = sync_shared_mutation_and_broadcast(app, state, win, |browser| {
                let _ = browser.update_profile_preferences(win, None, |preferences| {
                    preferences.inspector_dock_width = clamped;
                });
            })
            .ok_or_else(|| "window is unavailable".to_string())?;
            if !current.private_mode {
                schedule_preferences_save(app);
            }
            Ok(snapshot)
        }
        InspectorAction::ToggleResponsive => {
            let current = {
                let browser = state.browser.lock().expect("shell state lock poisoned");
                let inner = browser
                    .windows
                    .get(win)
                    .ok_or_else(|| "window is unavailable".to_string())?;
                if inner.snapshot.active_page.is_internal() {
                    return Err("Responsive view is available on website tabs.".to_string());
                }
                inner.inspector_state
            };

            match current {
                None => open_inspector_for_active_tab(
                    app,
                    state,
                    win,
                    Some(DEFAULT_RESPONSIVE_VIEWPORT),
                ),
                Some(insp) => sync_shell_after_mutation(app, state, win, |inner| {
                    if let Some(ref mut current) = inner.inspector_state
                        && current.tab_id == insp.tab_id
                    {
                        current.responsive = if current.responsive.is_some() {
                            None
                        } else {
                            Some(DEFAULT_RESPONSIVE_VIEWPORT)
                        };
                    }
                })
                .ok_or_else(|| "window is unavailable".to_string()),
            }
        }
        InspectorAction::SetViewport { width, height } => {
            let next_vp = ResponsiveViewport::sanitized(width, height)
                .ok_or_else(|| "Invalid responsive viewport dimensions.".to_string())?;
            let is_open = {
                let browser = state.browser.lock().expect("shell state lock poisoned");
                let inner = browser
                    .windows
                    .get(win)
                    .ok_or_else(|| "window is unavailable".to_string())?;
                if inner.snapshot.active_page.is_internal() {
                    return Err("Responsive view is available on website tabs.".to_string());
                }
                inner.inspector_state.is_some()
            };
            if !is_open {
                open_inspector_for_active_tab(app, state, win, Some(next_vp))
            } else {
                sync_shell_after_mutation(app, state, win, |inner| {
                    if let Some(ref mut current) = inner.inspector_state {
                        current.responsive = Some(next_vp);
                    }
                })
                .ok_or_else(|| "window is unavailable".to_string())
            }
        }
        InspectorAction::Rotate => sync_shell_after_mutation(app, state, win, |inner| {
            if let Some(ref mut current) = inner.inspector_state
                && let Some(resp) = current.responsive
            {
                current.responsive = Some(resp.rotated());
            }
        })
        .ok_or_else(|| "window is unavailable".to_string()),
    }
}

fn step_find_active_match(current: u32, total: u32, forward: bool) -> u32 {
    if total == 0 {
        return 0;
    }
    if current == 0 || current > total {
        return if forward { 1 } else { total };
    }
    if forward {
        if current >= total { 1 } else { current + 1 }
    } else if current <= 1 {
        total
    } else {
        current - 1
    }
}

fn apply_find_in_page(
    app: &AppHandle,
    state: &ShellState,
    win: &str,
    action: FindAction,
) -> Result<ShellSnapshot, String> {
    let (active_tab, is_internal, current_query) = {
        let browser = state.browser.lock().expect("shell state lock poisoned");
        let inner = browser
            .windows
            .get(win)
            .ok_or_else(|| "window is unavailable".to_string())?;
        (
            inner.snapshot.active_tab,
            inner.snapshot.active_page.is_internal(),
            inner.snapshot.find_in_page.query.clone(),
        )
    };

    if is_internal && !matches!(action, FindAction::Close) {
        return state
            .snapshot_for(win)
            .ok_or_else(|| "window is unavailable".to_string());
    }

    match action {
        FindAction::Open => {
            let snapshot = sync_shell_after_mutation(app, state, win, |inner| {
                inner.tools_requested = false;
                inner.snapshot.active_overlay = None;
                inner.snapshot.tools_surface_visible = false;
                inner.snapshot.sidebar_surface_visible = false;
                inner.snapshot.popup_surface_visible = false;
                inner.find_requested = true;
            })
            .ok_or_else(|| "window is unavailable".to_string())?;

            let topbar_label = topbar_label_for_window(win);
            if let Some(topbar) = app.get_webview(&topbar_label) {
                let _ = topbar.set_focus();
            }
            let _ = app.emit_to(
                &topbar_label,
                SHELL_FOCUS_EVENT,
                FocusDirective {
                    target: "find-input".to_string(),
                },
            );

            if !current_query.is_empty() {
                #[cfg(target_os = "linux")]
                {
                    let q = current_query;
                    with_linux_content_tab(app, win, active_tab, move |wv| {
                        use webkit2gtk::{FindControllerExt, FindOptions, WebViewExt};
                        if let Some(fc) = wv.find_controller() {
                            let opts =
                                (FindOptions::CASE_INSENSITIVE | FindOptions::WRAP_AROUND).bits();
                            fc.search(&q, opts, 1000);
                            fc.count_matches(&q, opts, 1000);
                        }
                    });
                }
                #[cfg(not(target_os = "linux"))]
                if let Some(view) = app.get_webview(&content_label(active_tab)) {
                    let _ = view.eval(platform::webview::build_find_in_page_js(
                        "search",
                        Some(&current_query),
                    ));
                }
            }
            Ok(snapshot)
        }
        FindAction::Search { query } => {
            let normalized: String = query.chars().take(256).collect();
            let is_empty = normalized.is_empty();
            let snapshot = sync_shell_after_mutation(app, state, win, |inner| {
                inner.find_requested = true;
                inner.snapshot.find_in_page.query = normalized.clone();
                inner.snapshot.find_in_page.failed = false;
                if is_empty {
                    inner.snapshot.find_in_page.match_count = 0;
                    inner.snapshot.find_in_page.active_match = 0;
                } else {
                    inner.snapshot.find_in_page.active_match = 1;
                }
            })
            .ok_or_else(|| "window is unavailable".to_string())?;

            #[cfg(target_os = "linux")]
            {
                with_linux_content_tab(app, win, active_tab, move |wv| {
                    use webkit2gtk::{FindControllerExt, FindOptions, WebViewExt};
                    if let Some(fc) = wv.find_controller() {
                        if normalized.is_empty() {
                            fc.search_finish();
                        } else {
                            let opts =
                                (FindOptions::CASE_INSENSITIVE | FindOptions::WRAP_AROUND).bits();
                            fc.search(&normalized, opts, 1000);
                            fc.count_matches(&normalized, opts, 1000);
                        }
                    }
                });
            }
            #[cfg(not(target_os = "linux"))]
            if let Some(view) = app.get_webview(&content_label(active_tab)) {
                let cmd = if normalized.is_empty() {
                    "close"
                } else {
                    "search"
                };
                let _ = view.eval(platform::webview::build_find_in_page_js(
                    cmd,
                    Some(&normalized),
                ));
            }
            Ok(snapshot)
        }
        FindAction::Next => {
            let snapshot = sync_shell_after_mutation(app, state, win, |inner| {
                if !inner.snapshot.find_in_page.query.is_empty() {
                    let next = step_find_active_match(
                        inner.snapshot.find_in_page.active_match,
                        inner.snapshot.find_in_page.match_count,
                        true,
                    );
                    inner.snapshot.find_in_page.active_match = next;
                }
            })
            .ok_or_else(|| "window is unavailable".to_string())?;

            if !current_query.is_empty() {
                #[cfg(target_os = "linux")]
                with_linux_content_tab(app, win, active_tab, move |wv| {
                    use webkit2gtk::{FindControllerExt, WebViewExt};
                    if let Some(fc) = wv.find_controller() {
                        fc.search_next();
                    }
                });
                #[cfg(not(target_os = "linux"))]
                if let Some(view) = app.get_webview(&content_label(active_tab)) {
                    let _ = view.eval(platform::webview::build_find_in_page_js("next", None));
                }
            }
            Ok(snapshot)
        }
        FindAction::Previous => {
            let snapshot = sync_shell_after_mutation(app, state, win, |inner| {
                if !inner.snapshot.find_in_page.query.is_empty() {
                    let prev = step_find_active_match(
                        inner.snapshot.find_in_page.active_match,
                        inner.snapshot.find_in_page.match_count,
                        false,
                    );
                    inner.snapshot.find_in_page.active_match = prev;
                }
            })
            .ok_or_else(|| "window is unavailable".to_string())?;

            if !current_query.is_empty() {
                #[cfg(target_os = "linux")]
                with_linux_content_tab(app, win, active_tab, move |wv| {
                    use webkit2gtk::{FindControllerExt, WebViewExt};
                    if let Some(fc) = wv.find_controller() {
                        fc.search_previous();
                    }
                });
                #[cfg(not(target_os = "linux"))]
                if let Some(view) = app.get_webview(&content_label(active_tab)) {
                    let _ = view.eval(platform::webview::build_find_in_page_js("prev", None));
                }
            }
            Ok(snapshot)
        }
        FindAction::Close => {
            let snapshot = sync_shell_after_mutation(app, state, win, |inner| {
                inner.find_requested = false;
            })
            .ok_or_else(|| "window is unavailable".to_string())?;

            #[cfg(target_os = "linux")]
            with_linux_content_tab(app, win, active_tab, move |wv| {
                use webkit2gtk::{FindControllerExt, WebViewExt};
                if let Some(fc) = wv.find_controller() {
                    fc.search_finish();
                }
            });
            #[cfg(not(target_os = "linux"))]
            if let Some(view) = app.get_webview(&content_label(active_tab)) {
                let _ = view.eval(platform::webview::build_find_in_page_js("close", None));
            }

            focus_content_tab(app, win, active_tab);
            Ok(snapshot)
        }
    }
}

#[tauri::command]
fn inspect_active_page(
    webview: Webview,
    app: AppHandle,
    state: State<'_, ShellState>,
) -> Result<ShellSnapshot, String> {
    let win = trusted_caller_window(&webview, &state)?;
    let _ = dismiss_tools_and_overlays(&app, &state, &win);
    toggle_or_open_inspector(&app, &state, &win, false)
}

#[tauri::command]
fn inspector_action(
    action: InspectorAction,
    webview: Webview,
    app: AppHandle,
    state: State<'_, ShellState>,
) -> Result<ShellSnapshot, String> {
    let win = trusted_caller_window(&webview, &state)?;
    apply_inspector_action(&app, &state, &win, action)
}

#[tauri::command]
fn find_in_page(
    action: FindAction,
    webview: Webview,
    app: AppHandle,
    state: State<'_, ShellState>,
) -> Result<ShellSnapshot, String> {
    let win = trusted_caller_window(&webview, &state)?;
    apply_find_in_page(&app, &state, &win, action)
}

#[tauri::command]
fn pin_local_project(
    url: String,
    label: Option<String>,
    webview: Webview,
    app: AppHandle,
    state: State<'_, ShellState>,
) -> Result<ShellSnapshot, String> {
    let win = trusted_caller_window(&webview, &state)?;
    state.require_regular(&win)?;
    {
        let mut browser = state.browser.lock().expect("shell state lock poisoned");
        browser.pinned_projects.pin(&url, label.as_deref())?;
        browser
            .pinned_projects
            .save_to_path(&state.pinned_projects_path)?;
    }
    sync_shared_mutation_and_broadcast(&app, &state, &win, |_| {})
        .ok_or_else(|| "window is unavailable".to_string())
}

#[tauri::command]
fn remove_pinned_project(
    id: u64,
    webview: Webview,
    app: AppHandle,
    state: State<'_, ShellState>,
) -> Result<ShellSnapshot, String> {
    let win = trusted_caller_window(&webview, &state)?;
    state.require_regular(&win)?;
    sync_shared_mutation_and_broadcast(&app, &state, &win, |browser| {
        if browser.pinned_projects.remove(id) {
            let _ = browser
                .pinned_projects
                .save_to_path(&state.pinned_projects_path);
        }
    })
    .ok_or_else(|| "window is unavailable".to_string())
}

#[tauri::command]
async fn open_pinned_project(
    id: u64,
    webview: Webview,
    app: AppHandle,
) -> Result<ShellSnapshot, String> {
    let win = trusted_caller_window_from_app(&webview, &app)?;
    run_webview_command(app, move |app| {
        let state = app.state::<ShellState>();
        state.require_regular(&win)?;
        let project_url = {
            let browser = state.browser.lock().expect("shell state lock poisoned");
            browser
                .pinned_projects
                .find(id)
                .map(|p| p.url.clone())
                .ok_or_else(|| "Pinned project not found".to_string())?
        };
        let parsed =
            Url::parse(&project_url).map_err(|err| format!("invalid project URL: {err}"))?;
        open_url_in_window_tab(app, &state, &win, parsed)
    })
    .await
}

#[tauri::command]
fn open_download(
    id: u64,
    webview: Webview,
    app: AppHandle,
    state: State<'_, ShellState>,
) -> Result<ShellSnapshot, String> {
    let win = trusted_caller_window(&webview, &state)?;
    let profile = state.profile_for(&win)?;

    let destination = {
        let browser = state.browser.lock().expect("shell state lock poisoned");
        browser
            .downloads_for(profile)
            .and_then(|downloads| downloads.find(id))
            .and_then(|item| item.destination.clone())
    };
    let Some(dest_str) = destination else {
        return Err("Download has no local file path".to_string());
    };
    let path = PathBuf::from(&dest_str);
    if !path.exists() {
        let _ = sync_shared_mutation_and_broadcast(&app, &state, &win, |browser| {
            browser.edit_downloads(profile, Some(&state.downloads_path), |downloads| {
                downloads.set_file_exists(id, false);
            });
        });
        return Err("File was moved or deleted".to_string());
    }

    if is_pdf_path(&path) {
        return open_pdf_in_tab(&app, &state, &win, &path);
    }
    if is_browser_viewable_local_file_path(&path) {
        let canonical = fs::canonicalize(&path).unwrap_or_else(|_| path.clone());
        if let Ok(file_url) = Url::from_file_path(&canonical) {
            return open_url_in_window_tab(&app, &state, &win, file_url);
        }
    }

    open_path_with_os_app(&path)?;
    sync_shell_after_mutation(&app, &state, &win, |inner| {
        inner.snapshot.active_overlay = None;
        inner.tools_requested = false;
    })
    .ok_or_else(|| "window is unavailable".to_string())
}

#[tauri::command]
fn open_download_externally(
    path: String,
    webview: Webview,
    state: State<'_, ShellState>,
) -> Result<(), String> {
    let win = trusted_caller_window(&webview, &state)?;
    let target = PathBuf::from(&path);
    let allowed = {
        let browser = state.browser.lock().expect("shell state lock poisoned");
        browser.can_access_document(&win, &target)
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
    let win = trusted_caller_window(&webview, &state)?;
    let profile = state.profile_for(&win)?;

    let destination = {
        let browser = state.browser.lock().expect("shell state lock poisoned");
        browser
            .downloads_for(profile)
            .and_then(|downloads| downloads.find(id))
            .and_then(|item| item.destination.clone())
    };
    let Some(dest_str) = destination else {
        return Err("Download has no local file path".to_string());
    };
    let path = PathBuf::from(&dest_str);
    if !path.exists() {
        let _ = sync_shared_mutation_and_broadcast(&app, &state, &win, |browser| {
            browser.edit_downloads(profile, Some(&state.downloads_path), |downloads| {
                downloads.set_file_exists(id, false);
            });
        });
        return Err("File was moved or deleted".to_string());
    }

    #[cfg(target_os = "linux")]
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
            return state
                .snapshot_for(&win)
                .ok_or_else(|| "window is unavailable".to_string());
        }
    }

    platform::reveal_path_in_folder(&path)?;
    state
        .snapshot_for(&win)
        .ok_or_else(|| "window is unavailable".to_string())
}

#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
struct PdfTextWord {
    x_min: f64,
    y_min: f64,
    x_max: f64,
    y_max: f64,
    text: String,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
struct PdfTextLine {
    words: Vec<PdfTextWord>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Default)]
#[serde(rename_all = "camelCase")]
struct PdfPageTextLayer {
    page_width: f64,
    page_height: f64,
    lines: Vec<PdfTextLine>,
}

fn decode_xml_entities(input: &str) -> String {
    let mut out = String::with_capacity(input.len());
    let mut rest = input;
    while let Some(amp) = rest.find('&') {
        out.push_str(&rest[..amp]);
        rest = &rest[amp + 1..];
        let Some(semi) = rest.find(';') else {
            out.push('&');
            break;
        };
        let entity = &rest[..semi];
        rest = &rest[semi + 1..];
        match entity {
            "amp" => out.push('&'),
            "lt" => out.push('<'),
            "gt" => out.push('>'),
            "quot" => out.push('"'),
            "apos" => out.push('\''),
            _ if entity.starts_with("#x") || entity.starts_with("#X") => {
                if let Ok(code) = u32::from_str_radix(&entity[2..], 16)
                    && let Some(ch) = char::from_u32(code)
                {
                    out.push(ch);
                }
            }
            _ if entity.starts_with('#') => {
                if let Ok(code) = entity[1..].parse::<u32>()
                    && let Some(ch) = char::from_u32(code)
                {
                    out.push(ch);
                }
            }
            _ => {
                out.push('&');
                out.push_str(entity);
                out.push(';');
            }
        }
    }
    out.push_str(rest);
    out
}

fn extract_xml_attr(tag_attrs: &str, attr_name: &str) -> Option<f64> {
    let pattern = format!("{attr_name}=\"");
    let idx = tag_attrs.find(&pattern)?;
    let start = idx + pattern.len();
    let tail = &tag_attrs[start..];
    let end = tail.find('"')?;
    tail[..end].parse::<f64>().ok().filter(|v| v.is_finite())
}

fn parse_pdftotext_bbox_xml(xml: &str) -> PdfPageTextLayer {
    let mut layer = PdfPageTextLayer::default();
    if let Some(page_pos) = xml.find("<page ") {
        let after = &xml[page_pos..];
        if let Some(end) = after.find('>') {
            let tag = &after[..end];
            layer.page_width = extract_xml_attr(tag, "width").unwrap_or(0.0);
            layer.page_height = extract_xml_attr(tag, "height").unwrap_or(0.0);
        }
    }
    if layer.page_width <= 0.0 || layer.page_height <= 0.0 {
        return layer;
    }

    let parse_words_in = |slice: &str| -> Vec<PdfTextWord> {
        let mut words = Vec::new();
        let mut cur = slice;
        while let Some(w_start) = cur.find("<word ") {
            let after_open = &cur[w_start + 6..];
            let Some(gt) = after_open.find('>') else {
                break;
            };
            let attrs = &after_open[..gt];
            let content_start = &after_open[gt + 1..];
            let Some(close) = content_start.find("</word>") else {
                break;
            };
            let raw_text = &content_start[..close];
            cur = &content_start[close + 7..];
            if let (Some(x_min), Some(y_min), Some(x_max), Some(y_max)) = (
                extract_xml_attr(attrs, "xMin"),
                extract_xml_attr(attrs, "yMin"),
                extract_xml_attr(attrs, "xMax"),
                extract_xml_attr(attrs, "yMax"),
            ) {
                let text = decode_xml_entities(raw_text);
                if !text.is_empty() && x_max > x_min && y_max > y_min {
                    words.push(PdfTextWord {
                        x_min,
                        y_min,
                        x_max,
                        y_max,
                        text,
                    });
                }
            }
        }
        words
    };

    if xml.contains("<line ") {
        let mut cur = xml;
        while let Some(l_start) = cur.find("<line ") {
            let after_open = &cur[l_start + 6..];
            let Some(gt) = after_open.find('>') else {
                break;
            };
            let body = &after_open[gt + 1..];
            let Some(close) = body.find("</line>") else {
                break;
            };
            let words = parse_words_in(&body[..close]);
            if !words.is_empty() {
                layer.lines.push(PdfTextLine { words });
            }
            cur = &body[close + 7..];
        }
    } else {
        let words = parse_words_in(xml);
        if !words.is_empty() {
            layer.lines.push(PdfTextLine { words });
        }
    }

    layer
}

#[tauri::command]
async fn extract_pdf_page_text(
    path: String,
    page: u32,
    webview: Webview,
    state: State<'_, ShellState>,
) -> Result<PdfPageTextLayer, String> {
    let win = trusted_caller_window(&webview, &state)?;
    let target = PathBuf::from(&path);
    let allowed = {
        let browser = state.browser.lock().expect("shell state lock poisoned");
        browser.can_access_document(&win, &target)
    };
    if !allowed || !is_pdf_path(&target) || !target.is_file() {
        return Err("PDF document is unavailable".to_string());
    }

    let safe_page = page.max(1);
    let layer = tauri::async_runtime::spawn_blocking(move || -> PdfPageTextLayer {
        let Ok(output) = Command::new("pdftotext")
            .args([
                "-bbox-layout",
                "-f",
                &safe_page.to_string(),
                "-l",
                &safe_page.to_string(),
            ])
            .arg(&target)
            .arg("-")
            .output()
        else {
            return PdfPageTextLayer::default();
        };
        if !output.status.success() || output.stdout.is_empty() {
            return PdfPageTextLayer::default();
        }
        let xml = String::from_utf8_lossy(&output.stdout);
        parse_pdftotext_bbox_xml(&xml)
    })
    .await
    .map_err(|err| format!("PDF text worker failed: {err}"))?;

    Ok(layer)
}

#[tauri::command]
async fn render_pdf_page(
    path: String,
    page: u32,
    dpi: u32,
    webview: Webview,
    state: State<'_, ShellState>,
) -> Result<tauri::ipc::Response, String> {
    let win = trusted_caller_window(&webview, &state)?;

    let target = PathBuf::from(&path);
    let allowed = {
        let browser = state.browser.lock().expect("shell state lock poisoned");
        browser.can_access_document(&win, &target)
    };
    if !allowed || !is_pdf_path(&target) || !target.is_file() {
        return Err("PDF document is unavailable".to_string());
    }

    let safe_page = page.max(1);
    let safe_dpi = dpi.clamp(72, 300);

    let png_bytes = tauri::async_runtime::spawn_blocking(move || -> Result<Vec<u8>, String> {
        #[cfg(target_os = "windows")]
        match platform::webview::windows::render_pdf_page_png(&target, safe_page, safe_dpi) {
            Ok(bytes) => Ok(bytes),
            Err(winrt_err) => {
                // Fall back to external `pdftoppm` only if installed on PATH.
                if let Ok(output) = Command::new("pdftoppm")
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
                    && output.status.success()
                    && !output.stdout.is_empty()
                {
                    return Ok(output.stdout);
                }
                Err(winrt_err)
            }
        }

        #[cfg(not(target_os = "windows"))]
        {
            // High-quality JPEG encoding in `pdftoppm` is ~5-6x faster than libpng deflate on
            // high-DPI PDF pages while staying crisp for text; fall back to `-png` if `-jpegopt`
            // is unavailable on an older Poppler build.
            let jpeg_output = Command::new("pdftoppm")
                .args([
                    "-jpeg",
                    "-jpegopt",
                    "quality=92",
                    "-r",
                    &safe_dpi.to_string(),
                    "-f",
                    &safe_page.to_string(),
                    "-l",
                    &safe_page.to_string(),
                    "-singlefile",
                ])
                .arg(&target)
                .output();
            if let Ok(output) = jpeg_output
                && output.status.success()
                && !output.stdout.is_empty()
            {
                return Ok(output.stdout);
            }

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
        }
    })
    .await
    .map_err(|err| format!("PDF render worker failed: {err}"))??;

    Ok(tauri::ipc::Response::new(png_bytes))
}

#[derive(Debug, Default, PartialEq, Eq)]
struct StartupArgs {
    window_side: Option<DetachSide>,
    open_downloads: bool,
    open_pdfs: Vec<PathBuf>,
    app_mode: bool,
    urls: Vec<Url>,
}

impl StartupArgs {
    #[cfg(target_os = "linux")]
    fn should_forward_to_running_instance(&self) -> bool {
        self.window_side.is_none()
            && !self.app_mode
            && !self.open_downloads
            && (!self.open_pdfs.is_empty() || !self.urls.is_empty())
    }
}

fn is_windows_drive_path(raw: &str) -> bool {
    let bytes = raw.as_bytes();
    bytes.len() >= 3
        && bytes[0].is_ascii_alphabetic()
        && bytes[1] == b':'
        && matches!(bytes[2], b'\\' | b'/')
}

fn parse_pdf_path_arg(raw: &str) -> Option<PathBuf> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return None;
    }
    if !is_windows_drive_path(trimmed)
        && let Ok(url) = Url::parse(trimmed)
    {
        if url.scheme() == "file" {
            return url.to_file_path().ok().filter(|path| is_pdf_path(path));
        }
        return None;
    }
    if trimmed.starts_with('-') {
        return None;
    }
    let path = PathBuf::from(trimmed);
    is_pdf_path(&path).then_some(path)
}

fn parse_local_file_url_arg(raw: &str) -> Option<Url> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return None;
    }
    if !is_windows_drive_path(trimmed)
        && let Ok(url) = Url::parse(trimmed)
    {
        return is_allowed_local_file_url(&url).then_some(url);
    }
    if trimmed.starts_with('-') {
        return None;
    }
    let path = PathBuf::from(trimmed);
    if !is_browser_viewable_local_file_path(&path) {
        return None;
    }
    let abs = if path.is_absolute() {
        path
    } else {
        env::current_dir().ok()?.join(path)
    };
    let resolved = fs::canonicalize(&abs).unwrap_or(abs);
    Url::from_file_path(&resolved).ok()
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
        } else if let Some(pdf_arg) = arg.strip_prefix("--open-pdf=") {
            if let Some(pdf_path) = parse_pdf_path_arg(pdf_arg) {
                parsed.open_pdfs.push(pdf_path);
            } else if !pdf_arg.is_empty() {
                parsed.open_pdfs.push(PathBuf::from(pdf_arg));
            }
        } else if let Some(app_url) = arg.strip_prefix("--app=") {
            if let Ok(url) = Url::parse(app_url)
                && is_http_or_https_url(&url)
            {
                parsed.app_mode = true;
                parsed.urls.clear();
                parsed.urls.push(url);
            }
        } else if let Some(pdf_path) = parse_pdf_path_arg(arg) {
            parsed.open_pdfs.push(pdf_path);
        } else if let Some(local_url) = parse_local_file_url_arg(arg) {
            parsed.urls.push(local_url);
        } else if let Ok(url) = Url::parse(arg)
            && is_allowed_content_navigation(&url)
        {
            parsed.urls.push(url);
        }
    }
    parsed
}

#[derive(Debug, Serialize, Deserialize)]
struct ExternalOpenPayload {
    #[serde(default)]
    pdfs: Vec<PathBuf>,
    #[serde(default)]
    urls: Vec<String>,
    #[serde(default)]
    url: Option<String>,
}

#[cfg(target_os = "linux")]
fn external_open_socket_path() -> PathBuf {
    if let Some(runtime_dir) = env::var_os("XDG_RUNTIME_DIR")
        && !runtime_dir.is_empty()
    {
        return PathBuf::from(runtime_dir).join("nimble-open.sock");
    }
    let user = env::var("USER").unwrap_or_else(|_| "user".to_string());
    let safe_user: String = user
        .chars()
        .filter(|c| c.is_ascii_alphanumeric() || matches!(c, '_' | '-'))
        .collect();
    env::temp_dir().join(format!(
        "nimble-open-{}.sock",
        if safe_user.is_empty() {
            "user"
        } else {
            &safe_user
        }
    ))
}

fn resolve_external_pdf_path(path: &Path) -> PathBuf {
    let abs = if path.is_absolute() {
        path.to_path_buf()
    } else {
        env::current_dir()
            .map(|cwd| cwd.join(path))
            .unwrap_or_else(|_| path.to_path_buf())
    };
    fs::canonicalize(&abs).unwrap_or(abs)
}

#[cfg(target_os = "linux")]
fn try_forward_external_open(startup: &StartupArgs) -> bool {
    use std::io::{BufRead, BufReader, Write};
    use std::os::unix::net::UnixStream;

    if !startup.should_forward_to_running_instance() {
        return false;
    }

    let sock_path = external_open_socket_path();
    let Ok(mut stream) = UnixStream::connect(&sock_path) else {
        return false;
    };
    let _ = stream.set_read_timeout(Some(Duration::from_secs(2)));
    let _ = stream.set_write_timeout(Some(Duration::from_secs(2)));

    let payload = ExternalOpenPayload {
        pdfs: startup
            .open_pdfs
            .iter()
            .map(|p| resolve_external_pdf_path(p))
            .collect(),
        urls: startup.urls.iter().map(|u| u.to_string()).collect(),
        url: None,
    };
    let Ok(mut line) = serde_json::to_string(&payload) else {
        return false;
    };
    line.push('\n');
    if stream.write_all(line.as_bytes()).is_err() || stream.flush().is_err() {
        return false;
    }

    let mut reply = String::new();
    let mut reader = BufReader::new(stream);
    reader.read_line(&mut reply).is_ok() && reply.trim() == "OK"
}

fn pick_target_regular_window(app: &AppHandle, state: &ShellState) -> Option<String> {
    let candidates: Vec<String> = {
        let browser = state.browser.lock().expect("shell state lock poisoned");
        browser
            .windows
            .iter()
            .filter(|(_, inner)| inner.private_session_id.is_none() && !inner.snapshot.app_mode)
            .map(|(label, _)| label.clone())
            .collect()
    };
    if candidates.is_empty() {
        return None;
    }
    if let Some(focused) = candidates.iter().find(|label| {
        app.get_window(label)
            .and_then(|w| w.is_focused().ok())
            .unwrap_or(false)
    }) {
        return Some(focused.clone());
    }
    if candidates.iter().any(|label| label == MAIN_WINDOW_LABEL) {
        return Some(MAIN_WINDOW_LABEL.to_string());
    }
    candidates.into_iter().next()
}

fn present_browser_window(app: &AppHandle, win: &str) {
    let Some(window) = app.get_window(win) else {
        return;
    };
    let _ = window.unminimize();

    #[cfg(target_os = "linux")]
    {
        // Do NOT call `window.show()` on Linux: tao's `Window::show()` invokes
        // `gtk_widget_show_all()`, which re-shows hidden background tab WebViews on top of the
        // newly activated tab. Present the GtkWindow directly and re-sync visible layers + focus.
        let app_h = app.clone();
        let win_l = win.to_string();
        let win_handle = window.clone();
        run_on_gtk_main_now(app, move || {
            use gtk::prelude::GtkWindowExt;
            if let Ok(gtk_win) = win_handle.gtk_window() {
                gtk_win.present();
            }
            if let Some(snapshot) = app_h.state::<ShellState>().snapshot_for(&win_l) {
                sync_linux_content_views(&app_h, &win_l, &snapshot, true);
                sync_chrome_input_from_state(&app_h, &win_l);
            }
        });
    }

    #[cfg(not(target_os = "linux"))]
    {
        let _ = window.show();
        let _ = window.set_focus();
        sync_non_linux_layers(app, win);
        if let Some(snapshot) = app.state::<ShellState>().snapshot_for(win)
            && matches!(snapshot.active_page, ShellPage::Web)
        {
            focus_content_tab(app, win, snapshot.active_tab);
        }
    }
}

fn handle_external_open_on_main(
    app: &AppHandle,
    payload: ExternalOpenPayload,
) -> Result<(), String> {
    let state = app.state::<ShellState>();
    let target_win = pick_target_regular_window(app, &state)
        .ok_or_else(|| "no regular Nimble window available".to_string())?;

    let mut opened_any = false;
    for pdf_path in payload.pdfs {
        if pdf_path.is_file()
            && is_pdf_path(&pdf_path)
            && open_pdf_in_tab(app, &state, &target_win, &pdf_path).is_ok()
        {
            opened_any = true;
        }
    }

    let mut incoming_urls = payload.urls;
    if let Some(legacy_url) = payload.url {
        incoming_urls.push(legacy_url);
    }
    for raw_url in incoming_urls {
        if let Ok(parsed) = Url::parse(raw_url.trim())
            && is_allowed_content_navigation(&parsed)
            && open_url_in_window_tab(app, &state, &target_win, parsed).is_ok()
        {
            opened_any = true;
        }
    }

    if opened_any {
        present_browser_window(app, &target_win);
    }

    Ok(())
}

#[cfg(target_os = "linux")]
fn start_external_open_listener(app: AppHandle) {
    use std::io::{BufRead, BufReader, Read, Write};
    use std::os::unix::fs::PermissionsExt;
    use std::os::unix::net::{UnixListener, UnixStream};

    let sock_path = external_open_socket_path();
    if sock_path.exists() {
        if UnixStream::connect(&sock_path).is_ok() {
            return;
        }
        let _ = fs::remove_file(&sock_path);
    }

    let Ok(listener) = UnixListener::bind(&sock_path) else {
        return;
    };
    OWNS_EXTERNAL_OPEN_SOCKET.store(true, std::sync::atomic::Ordering::Release);
    let _ = fs::set_permissions(&sock_path, fs::Permissions::from_mode(0o600));

    let _ = std::thread::Builder::new()
        .name("nimble-open-ipc".to_string())
        .spawn(move || {
            for incoming in listener.incoming() {
                let Ok(mut stream) = incoming else {
                    continue;
                };
                let _ = stream.set_read_timeout(Some(Duration::from_secs(2)));
                let _ = stream.set_write_timeout(Some(Duration::from_secs(2)));

                let mut line = String::new();
                let read_ok = {
                    let mut limited = BufReader::new(&stream).take(65_536);
                    limited.read_line(&mut line).is_ok()
                };
                if !read_ok || line.trim().is_empty() {
                    continue;
                }
                let Ok(payload) = serde_json::from_str::<ExternalOpenPayload>(line.trim()) else {
                    continue;
                };
                let app_for_main = app.clone();
                if run_on_gtk_main_sync(&app, move || {
                    handle_external_open_on_main(&app_for_main, payload)
                })
                .is_ok()
                {
                    let _ = stream.write_all(b"OK\n");
                    let _ = stream.flush();
                }
            }
        });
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

struct HydratedSession {
    tabs: Vec<TabSummary>,
    active_tab: u64,
    active_page: ShellPage,
    active_navigation: NavigationSnapshot,
    next_tab_id: u64,
    navigated_tabs: HashSet<u64>,
    tab_pages: HashMap<u64, ShellPage>,
    tab_favicons: HashMap<u64, String>,
    pending_restore_urls: HashMap<u64, Url>,
    background_navigation: HashMap<u64, NavigationSnapshot>,
    active_startup_web: Option<(u64, Url)>,
}

fn hydrate_restored_session(session: &PersistedSession) -> Option<HydratedSession> {
    if session.tabs.is_empty() {
        return None;
    }

    let active_index = session.active_index.min(session.tabs.len() - 1);
    let mut tabs = Vec::with_capacity(session.tabs.len());
    let mut navigated_tabs = HashSet::new();
    let mut tab_pages = HashMap::new();
    let mut tab_favicons = HashMap::new();
    let mut pending_restore_urls = HashMap::new();
    let mut background_navigation = HashMap::new();
    let mut active_page = ShellPage::NewTab;
    let mut active_navigation = new_tab_navigation();
    let mut active_startup_web = None;

    for (idx, item) in session.tabs.iter().enumerate() {
        let id = idx as u64;
        let is_active = idx == active_index;
        let (page, parsed_url) = match item.page_kind.as_str() {
            "downloads" => (ShellPage::Downloads, None),
            "history" => (ShellPage::History, None),
            "settings" => (ShellPage::Settings, None),
            "privacy-policy" => (ShellPage::PrivacyPolicy, None),
            "legal-terms" => (ShellPage::LegalTerms, None),
            "pdf-viewer" => {
                if let Some(ref path_str) = item.pdf_path
                    && Path::new(path_str).is_file()
                    && is_pdf_path(Path::new(path_str))
                {
                    let canonical =
                        fs::canonicalize(path_str).unwrap_or_else(|_| PathBuf::from(path_str));
                    let filename = canonical
                        .file_name()
                        .and_then(|n| n.to_str())
                        .unwrap_or("Document.pdf")
                        .to_string();
                    let page_count = probe_pdf_page_count(&canonical);
                    (
                        ShellPage::PdfViewer {
                            path: canonical.to_string_lossy().to_string(),
                            filename,
                            page_count,
                        },
                        None,
                    )
                } else {
                    (ShellPage::NewTab, None)
                }
            }
            "web" => match Url::parse(&item.url) {
                Ok(parsed) if is_allowed_content_navigation(&parsed) => {
                    (ShellPage::Web, Some(parsed))
                }
                _ => (ShellPage::NewTab, None),
            },
            _ => (ShellPage::NewTab, None),
        };

        let mut nav = new_tab_navigation();
        nav.title = match &page {
            ShellPage::NewTab => "New tab".to_string(),
            ShellPage::Downloads => "Downloads".to_string(),
            ShellPage::History => "History".to_string(),
            ShellPage::Settings => "Settings".to_string(),
            ShellPage::PrivacyPolicy => "Privacy Policy".to_string(),
            ShellPage::LegalTerms => "Legal Terms".to_string(),
            ShellPage::PdfViewer { filename, .. } => filename.clone(),
            ShellPage::Web => {
                if item.title.trim().is_empty() {
                    parsed_url
                        .as_ref()
                        .and_then(|u| u.host_str())
                        .unwrap_or("New tab")
                        .to_string()
                } else {
                    item.title.trim().to_string()
                }
            }
        };

        let mut is_unloaded = false;
        let mut is_loading = false;
        if let Some(ref parsed) = parsed_url {
            nav.url = parsed.to_string();
            nav.security = classify_url_security(parsed.as_str());
            if is_active {
                nav.is_loading = true;
                nav.load_progress = 0.08;
                is_loading = true;
                navigated_tabs.insert(id);
                active_startup_web = Some((id, parsed.clone()));
            } else {
                // Keep background restored web tabs unloaded until selected (lazy restore).
                is_unloaded = true;
                pending_restore_urls.insert(id, parsed.clone());
            }
        }

        if let Some(ref fav) = item.favicon_data_url {
            tab_favicons.insert(id, fav.clone());
        }

        tabs.push(TabSummary {
            pinned: item.pinned,
            muted: item.muted,
            site_muted: false,
            committed_url: parsed_url.as_ref().map(Url::to_string),
            id,
            title: nav.title.clone(),
            url: nav.url.clone(),
            page_kind: page.kind_str().to_string(),
            favicon_data_url: item.favicon_data_url.clone(),
            is_loading,
            is_unloaded,
        });
        tab_pages.insert(id, page.clone());
        if is_active {
            active_page = page;
            active_navigation = nav;
        } else {
            background_navigation.insert(id, nav);
        }
    }

    tabs.sort_by_key(|tab| !tab.pinned);
    Some(HydratedSession {
        next_tab_id: tabs.len() as u64,
        active_tab: active_index as u64,
        tabs,
        active_page,
        active_navigation,
        navigated_tabs,
        tab_pages,
        tab_favicons,
        pending_restore_urls,
        background_navigation,
        active_startup_web,
    })
}

#[cfg(target_os = "linux")]
async fn pick_bettermarks_export_path(
    app: &AppHandle,
    win: &str,
    suggested_filename: String,
) -> Result<Option<PathBuf>, String> {
    pick_local_file(
        app,
        win,
        "Export BetterMarks Bookmarks — Nimble",
        gtk::FileChooserAction::Save,
        "Export",
        move |chooser| {
            use gtk::prelude::FileChooserExt;

            chooser.set_do_overwrite_confirmation(true);
            chooser.set_current_name(&suggested_filename);
            let filter = gtk::FileFilter::new();
            filter.set_name(Some("BetterMarks JSON (*.json)"));
            filter.add_mime_type("application/json");
            filter.add_pattern("*.json");
            chooser.add_filter(filter);
        },
    )
    .await
}

#[cfg(not(target_os = "linux"))]
async fn pick_bettermarks_export_path(
    app: &AppHandle,
    _win: &str,
    suggested_filename: String,
) -> Result<Option<PathBuf>, String> {
    use tauri_plugin_dialog::DialogExt;

    let app_handle = app.clone();
    tauri::async_runtime::spawn_blocking(move || {
        Ok(app_handle
            .dialog()
            .file()
            .set_title("Export BetterMarks Bookmarks — Nimble")
            .set_file_name(&suggested_filename)
            .add_filter("BetterMarks JSON", &["json"])
            .blocking_save_file()
            .and_then(|fp| fp.into_path().ok()))
    })
    .await
    .map_err(|err| format!("BetterMarks export dialog task failed: {err}"))?
}

#[cfg(target_os = "linux")]
async fn pick_bettermarks_import_path(
    app: &AppHandle,
    win: &str,
) -> Result<Option<PathBuf>, String> {
    pick_local_file(
        app,
        win,
        "Import BetterMarks Bookmarks — Nimble",
        gtk::FileChooserAction::Open,
        "Import",
        |chooser| {
            use gtk::prelude::FileChooserExt;

            let filter = gtk::FileFilter::new();
            filter.set_name(Some("BetterMarks JSON (*.json)"));
            filter.add_mime_type("application/json");
            filter.add_pattern("*.json");
            chooser.add_filter(filter);
        },
    )
    .await
}

#[cfg(not(target_os = "linux"))]
async fn pick_bettermarks_import_path(
    app: &AppHandle,
    _win: &str,
) -> Result<Option<PathBuf>, String> {
    use tauri_plugin_dialog::DialogExt;

    let app_handle = app.clone();
    tauri::async_runtime::spawn_blocking(move || {
        Ok(app_handle
            .dialog()
            .file()
            .set_title("Import BetterMarks Bookmarks — Nimble")
            .add_filter("BetterMarks JSON", &["json"])
            .blocking_pick_file()
            .and_then(|fp| fp.into_path().ok()))
    })
    .await
    .map_err(|err| format!("BetterMarks import dialog task failed: {err}"))?
}

#[tauri::command]
fn get_platform_info() -> platform::PlatformInfo {
    platform::PlatformInfo::current()
}

#[tauri::command]
fn ext_bettermarks_shortcuts(
    webview: Webview,
    state: State<'_, ShellState>,
) -> Result<BetterMarksShortcutMap, String> {
    let _win = trusted_caller_window(&webview, &state)?;
    let browser = state.browser.lock().expect("shell state lock poisoned");
    Ok(browser.bettermarks.shortcuts())
}

#[tauri::command]
fn ext_bettermarks_load_state(
    webview: Webview,
    state: State<'_, ShellState>,
) -> Result<BetterMarksState, String> {
    let _win = trusted_caller_window(&webview, &state)?;
    let browser = state.browser.lock().expect("shell state lock poisoned");
    Ok(browser.bettermarks.load_hydrated())
}

#[tauri::command]
fn ext_bettermarks_save_state(
    next_state: BetterMarksState,
    webview: Webview,
    state: State<'_, ShellState>,
) -> Result<(), String> {
    let _win = trusted_caller_window(&webview, &state)?;
    let mut browser = state.browser.lock().expect("shell state lock poisoned");
    browser.bettermarks.save_state(next_state)
}

#[tauri::command]
fn ext_bettermarks_set_shortcut_recording(
    recording: bool,
    webview: Webview,
    state: State<'_, ShellState>,
) -> Result<(), String> {
    let _win = trusted_caller_window(&webview, &state)?;
    let mut browser = state.browser.lock().expect("shell state lock poisoned");
    browser.shortcut_recording = recording;
    Ok(())
}

#[tauri::command]
fn ext_bettermarks_save_bg(
    data_url: String,
    old_asset_id: Option<String>,
    webview: Webview,
    state: State<'_, ShellState>,
) -> Result<SavedBgAsset, String> {
    let _win = trusted_caller_window(&webview, &state)?;
    let browser = state.browser.lock().expect("shell state lock poisoned");
    browser
        .bettermarks
        .save_background_data_url(&data_url, old_asset_id.as_deref())
}

#[tauri::command]
fn ext_bettermarks_delete_bg(
    asset_id: String,
    webview: Webview,
    state: State<'_, ShellState>,
) -> Result<(), String> {
    let _win = trusted_caller_window(&webview, &state)?;
    let browser = state.browser.lock().expect("shell state lock poisoned");
    browser.bettermarks.delete_background(&asset_id)
}

#[tauri::command]
fn ext_bettermarks_get_bg(
    asset_id: String,
    webview: Webview,
    state: State<'_, ShellState>,
) -> Result<Option<String>, String> {
    let _win = trusted_caller_window(&webview, &state)?;
    let browser = state.browser.lock().expect("shell state lock poisoned");
    Ok(browser.bettermarks.get_background_data_url(&asset_id))
}

#[tauri::command]
async fn ext_bettermarks_import_remote_bg(
    url: String,
    webview: Webview,
    app: AppHandle,
) -> Result<Option<SavedBgAsset>, String> {
    let state = app.state::<ShellState>();
    let _win = trusted_caller_window(&webview, &state)?;
    let trimmed = url.trim().to_string();
    if trimmed.starts_with("data:image/") {
        let browser = state.browser.lock().expect("shell state lock poisoned");
        return browser
            .bettermarks
            .save_background_data_url(&trimmed, None)
            .map(Some);
    }
    let Ok(parsed) = Url::parse(&trimmed) else {
        return Ok(None);
    };
    if !is_http_or_https_url(&parsed) {
        return Ok(None);
    }
    let downloaded = tauri::async_runtime::spawn_blocking(move || {
        let bytes = platform::http_get_bytes(parsed.as_str(), 10_485_760, 10).ok()?;
        if bytes.is_empty() {
            return None;
        }
        Some(bytes)
    })
    .await
    .ok()
    .flatten();

    let Some(bytes) = downloaded else {
        return Ok(None);
    };
    let browser = state.browser.lock().expect("shell state lock poisoned");
    Ok(browser.bettermarks.save_background_bytes(&bytes, None).ok())
}

#[tauri::command]
async fn ext_bettermarks_get_favicon(
    domain: String,
    webview: Webview,
    app: AppHandle,
) -> Result<Option<String>, String> {
    let state = app.state::<ShellState>();
    let win = trusted_caller_window(&webview, &state)?;
    let normalized = domain.trim().to_ascii_lowercase();
    if normalized.is_empty() || normalized.len() > 253 {
        return Ok(None);
    }

    // 1. Check disk cache & active browser tabs/history first (instant, zero network)
    {
        let browser = state.browser.lock().expect("shell state lock poisoned");
        if let Some(cached) = browser.bettermarks.get_cached_favicon(&normalized) {
            return Ok(Some(cached));
        }
        if let Some(inner) = browser.windows.get(&win) {
            for tab in &inner.snapshot.tabs {
                if let Some(ref icon) = tab.favicon_data_url
                    && let Ok(parsed) = Url::parse(&tab.url)
                    && parsed
                        .host_str()
                        .is_some_and(|h| h.eq_ignore_ascii_case(&normalized))
                {
                    browser.bettermarks.store_cached_favicon(&normalized, icon);
                    return Ok(Some(icon.clone()));
                }
            }
        }
        for entry in browser.history.entries() {
            if let Some(icon) = entry.favicon_data_url
                && let Ok(parsed) = Url::parse(&entry.url)
                && parsed
                    .host_str()
                    .is_some_and(|h| h.eq_ignore_ascii_case(&normalized))
            {
                browser.bettermarks.store_cached_favicon(&normalized, &icon);
                return Ok(Some(icon));
            }
        }
    }

    // 2. Skip network fetch for loopback hosts
    if matches!(
        normalized.as_str(),
        "localhost" | "127.0.0.1" | "::1" | "[::1]" | "0.0.0.0"
    ) || normalized.ends_with(".localhost")
    {
        return Ok(None);
    }

    // 3. Fetch via Google S2 favicon service (matching BetterMarks on Chrome/Brave) & cache locally
    let domain_for_fetch = normalized.clone();
    let fetched = tauri::async_runtime::spawn_blocking(move || {
        let s2_url = format!("https://www.google.com/s2/favicons?domain={domain_for_fetch}&sz=32");
        let bytes = fetch_icon_url_bytes(&s2_url)?;
        let (data_url, _) = encode_fetched_icon_bytes(&bytes)?;
        Some(data_url)
    })
    .await
    .ok()
    .flatten();

    if let Some(ref icon) = fetched {
        let browser = state.browser.lock().expect("shell state lock poisoned");
        browser.bettermarks.store_cached_favicon(&normalized, icon);
    }
    Ok(fetched)
}

#[tauri::command]
async fn ext_bettermarks_export_json(
    suggested_filename: String,
    json_content: String,
    webview: Webview,
    app: AppHandle,
) -> Result<bool, String> {
    let state = app.state::<ShellState>();
    let win = trusted_caller_window(&webview, &state)?;
    let safe_name = if suggested_filename.trim().is_empty() {
        "bettermarks-export.json".to_string()
    } else {
        suggested_filename
    };
    let Some(mut dest) = pick_bettermarks_export_path(&app, &win, safe_name).await? else {
        return Ok(false);
    };
    if dest.extension().is_none() {
        dest.set_extension("json");
    }
    write_file_atomic(&dest, json_content.as_bytes())
        .map_err(|err| format!("failed to write export file: {err}"))?;
    Ok(true)
}

#[tauri::command]
async fn ext_bettermarks_import_json(
    webview: Webview,
    app: AppHandle,
) -> Result<Option<ImportedJsonFile>, String> {
    let state = app.state::<ShellState>();
    let win = trusted_caller_window(&webview, &state)?;
    let Some(path) = pick_bettermarks_import_path(&app, &win).await? else {
        return Ok(None);
    };
    let filename = path
        .file_name()
        .and_then(|n| n.to_str())
        .unwrap_or("bettermarks.json")
        .to_string();
    let content =
        fs::read_to_string(&path).map_err(|err| format!("failed to read import file: {err}"))?;
    Ok(Some(ImportedJsonFile { filename, content }))
}

#[tauri::command]
async fn ext_bettermarks_open_urls(
    urls: Vec<String>,
    active: bool,
    webview: Webview,
    app: AppHandle,
) -> Result<ShellSnapshot, String> {
    let win = trusted_caller_window_from_app(&webview, &app)?;
    run_webview_command(app, move |app| {
        let state = app.state::<ShellState>();
        let mut last_snapshot: Option<ShellSnapshot> = None;
        for raw in urls.into_iter().take(64) {
            let trimmed = raw.trim();
            if trimmed.is_empty() {
                continue;
            }
            let candidate = if trimmed.starts_with("http://") || trimmed.starts_with("https://") {
                trimmed.to_string()
            } else {
                format!("https://{trimmed}")
            };
            let Ok(parsed) = Url::parse(&candidate) else {
                continue;
            };
            if !is_allowed_content_navigation(&parsed) {
                continue;
            }
            if active {
                if let Ok(snap) = open_url_in_window_tab(app, &state, &win, parsed) {
                    last_snapshot = Some(snap);
                }
            } else {
                let _ = open_url_in_background_tab(app, &state, &win, parsed, false);
            }
        }
        if let Some(snap) = last_snapshot {
            return Ok(snap);
        }
        state
            .snapshot_for(&win)
            .ok_or_else(|| "window is unavailable".to_string())
    })
    .await
}

const ONBOARDING_WINDOW_LABEL: &str = "shell-topbar-onboarding";
const ONBOARDING_WIDTH: f64 = 500.0;
const ONBOARDING_HEIGHT: f64 = 452.0;

#[tauri::command]
async fn complete_onboarding(
    webview: Webview,
    app: AppHandle,
    state: State<'_, ShellState>,
) -> Result<(), String> {
    if webview.label() != ONBOARDING_WINDOW_LABEL {
        return Err("complete_onboarding is restricted to the onboarding window".to_string());
    }
    {
        let mut browser = state.browser.lock().expect("shell state lock poisoned");
        browser.preferences.onboarding_completed = true;
        let _ = browser.preferences.save_to_path(&state.preferences_path);
    }

    if let Some(snapshot) =
        sync_shared_mutation_and_broadcast(&app, &state, MAIN_WINDOW_LABEL, |_| {})
    {
        apply_all_bounds(&app, MAIN_WINDOW_LABEL, &snapshot);
    }

    run_webview_command(app, move |app| {
        if let Some(main_win) = app.get_window(MAIN_WINDOW_LABEL) {
            let _ = main_win.show();
            let _ = main_win.unminimize();
            let _ = main_win.set_focus();
        }
        if let Some(topbar) = app.get_webview(&topbar_label_for_window(MAIN_WINDOW_LABEL)) {
            let _ = topbar.set_focus();
        }
        let _ = app.emit_to(
            topbar_label_for_window(MAIN_WINDOW_LABEL),
            "shell:onboarding-completed",
            (),
        );
        if let Some(ob) = app.get_webview_window(ONBOARDING_WINDOW_LABEL) {
            let _ = ob.destroy();
        }
        Ok(())
    })
    .await?;

    Ok(())
}

#[tauri::command]
fn close_onboarding(webview: Webview, app: AppHandle) -> Result<(), String> {
    if webview.label() != ONBOARDING_WINDOW_LABEL {
        return Err("close_onboarding is restricted to the onboarding window".to_string());
    }
    if let Some(ob) = app.get_webview_window(ONBOARDING_WINDOW_LABEL) {
        let _ = ob.destroy();
    }
    app.exit(0);
    Ok(())
}

#[tauri::command]
fn set_banner_height(
    height: f64,
    webview: Webview,
    app: AppHandle,
    state: State<'_, ShellState>,
) -> Result<(), String> {
    let win = trusted_caller_window(&webview, &state)?;
    let clamped = if height.is_finite() {
        height.clamp(0.0, 120.0)
    } else {
        0.0
    };
    let changed = {
        let browser = state.browser.lock().expect("shell state lock poisoned");
        browser
            .windows
            .get(&win)
            .is_some_and(|inner| (inner.banner_height - clamped).abs() > 0.5)
    };
    if !changed {
        return Ok(());
    }
    if let Some(snapshot) = sync_shell_after_mutation(&app, &state, &win, |inner| {
        inner.banner_height = clamped;
    }) {
        apply_all_bounds(&app, &win, &snapshot);
    }
    Ok(())
}

#[tauri::command]
async fn check_for_update(app: AppHandle) -> Result<updater::UpdateInfo, String> {
    updater::check_for_update(&app).await
}

#[tauri::command]
async fn install_update(app: AppHandle) -> Result<(), String> {
    updater::install_pending_update(app).await
}

#[tauri::command]
fn get_uninstall_info() -> uninstall::UninstallInfo {
    let exe = env::current_exe().unwrap_or_default();
    uninstall::collect_uninstall_info(&exe)
}

#[tauri::command]
async fn uninstall_app(app: AppHandle, keep_data: bool) -> Result<(), String> {
    persist_state_before_exit(&app);
    tauri::async_runtime::spawn_blocking(move || uninstall::execute_in_app_uninstall(keep_data))
        .await
        .map_err(|err| format!("Uninstall task failed: {err}"))??;
    app.exit(0);
    Ok(())
}

fn spawn_onboarding_window(app: &AppHandle, appearance: AppearanceMode) -> Result<(), String> {
    let bg = match appearance {
        AppearanceMode::Dark => tauri::window::Color(20, 20, 24, 255),
        AppearanceMode::Light => tauri::window::Color(246, 246, 249, 255),
    };
    let ob_win = tauri::WebviewWindowBuilder::new(
        app,
        ONBOARDING_WINDOW_LABEL,
        WebviewUrl::App("onboarding.html".into()),
    )
    .title("Welcome to Nimble")
    .inner_size(ONBOARDING_WIDTH, ONBOARDING_HEIGHT)
    .min_inner_size(ONBOARDING_WIDTH, ONBOARDING_HEIGHT)
    .resizable(false)
    .maximizable(false)
    .minimizable(false)
    .decorations(false)
    .shadow(true)
    .center()
    .background_color(bg)
    .on_navigation(|url| is_allowed_shell_navigation(url, cfg!(debug_assertions)))
    .build()
    .map_err(|err| format!("failed to create onboarding window: {err}"))?;

    if let Some(icon) = app.default_window_icon() {
        let _ = ob_win.set_icon(icon.clone());
    }

    let app_for_close = app.clone();
    ob_win.on_window_event(move |event| {
        if matches!(
            event,
            WindowEvent::CloseRequested { .. } | WindowEvent::Destroyed
        ) {
            let completed = app_for_close
                .try_state::<ShellState>()
                .map(|s| {
                    s.browser
                        .lock()
                        .map(|b| b.preferences.onboarding_completed)
                        .unwrap_or(false)
                })
                .unwrap_or(false);
            if !completed {
                app_for_close.exit(0);
            }
        }
    });

    let _ = ob_win.show();
    let _ = ob_win.set_focus();
    Ok(())
}

#[cfg_attr(mobile, tauri::mobile_entry_point)]
pub fn run() {
    #[cfg(target_os = "linux")]
    {
        let early_startup = parse_startup_args(env::args().skip(1));
        if try_forward_external_open(&early_startup) {
            return;
        }
    }

    #[allow(unused_mut)]
    let mut builder = tauri::Builder::default()
        .plugin(tauri_plugin_dialog::init())
        .plugin(tauri_plugin_updater::Builder::new().build());

    #[cfg(not(target_os = "linux"))]
    {
        builder = builder.plugin(tauri_plugin_single_instance::init(|app, argv, _cwd| {
            let forwarded = parse_startup_args(argv.into_iter().skip(1));
            if !forwarded.open_pdfs.is_empty() || !forwarded.urls.is_empty() {
                let payload = ExternalOpenPayload {
                    pdfs: forwarded
                        .open_pdfs
                        .iter()
                        .map(|p| resolve_external_pdf_path(p))
                        .collect(),
                    urls: forwarded.urls.into_iter().map(|u| u.to_string()).collect(),
                    url: None,
                };
                let app_h = app.clone();
                tauri::async_runtime::spawn_blocking(move || {
                    let _ = handle_external_open_on_main(&app_h, payload);
                });
            } else if let Some(ob) = app.get_webview_window(ONBOARDING_WINDOW_LABEL) {
                let _ = ob.show();
                let _ = ob.set_focus();
            } else if let Some(window) = app
                .get_window(MAIN_WINDOW_LABEL)
                .or_else(|| app.windows().into_values().next())
            {
                let label = window.label().to_string();
                present_browser_window(app, &label);
            } else {
                // No open windows remain (process is mid-teardown): release lock and exit cleanly.
                tauri_plugin_single_instance::destroy(app);
                app.exit(0);
            }
        }));
    }

    builder
        .setup(|app| {
            let app_data_dir = platform::paths::resolve_app_data_dir(app.path().app_data_dir().ok())
                .map_err(|err| format!("failed to resolve app data dir: {err}"))?;
            let profile_dir = app_data_dir.join("profiles").join("default");
            fs::create_dir_all(&profile_dir)?;
            let downloads_path = app_data_dir.join("downloads.json");
            let session_path = app_data_dir.join("session.json");
            let quick_sites_path = app_data_dir.join("quick_sites.json");
            let pinned_projects_path = app_data_dir.join("pinned_projects.json");
            let history_path = app_data_dir.join("history.json");
            let preferences_path = app_data_dir.join("preferences.json");
            let shields_path = app_data_dir.join("shields.json");
            let site_permissions_path = app_data_dir.join("site_permissions.json");
            let content_filters_dir = profile_dir.join("content-filters");
            let wallpapers_dir = app_data_dir.join("wallpapers");
            let loaded_downloads = DownloadStore::load_from_path(&downloads_path);
            let initial_downloads = loaded_downloads.items();
            let initial_has_active = loaded_downloads.has_active();
            let initial_agg_progress = loaded_downloads.aggregate_progress();

            let loaded_workspace_store =
                WorkspaceStore::load_from_path(&session_path).unwrap_or_default();
            let loaded_quick_sites = QuickSiteStore::load_from_path(&quick_sites_path);
            let loaded_pinned_projects = PinnedProjectStore::load_from_path(&pinned_projects_path);
            let loaded_history = HistoryStore::load_from_path(&history_path);
            let loaded_preferences = UserPreferences::load_from_path(&preferences_path);
            let loaded_wallpapers = WallpaperStore::load_from_dir(wallpapers_dir);
            let loaded_shields = ShieldsStore::load_from_path(&shields_path);
            let loaded_site_permissions =
                SitePermissionsStore::load_from_path(&site_permissions_path);
            let initial_site_permissions = loaded_site_permissions.entries();
            let initial_workspaces = loaded_workspace_store.summaries();
            let initial_active_workspace_id = loaded_workspace_store.active_workspace_id.clone();
            let initial_quick_sites = loaded_quick_sites.top_sites();
            let initial_pinned_projects = loaded_pinned_projects.list();
            let initial_history = loaded_history.entries();
            let initial_preferences = loaded_preferences.clone();

            let startup = parse_startup_args(env::args().skip(1));
            let has_startup_urls = !startup.urls.is_empty();
            let persist_session = startup.window_side.is_none() && !startup.app_mode;

            let fixture_server = LoopbackFixtureServer::start()?;
            let wallpaper_count = loaded_wallpapers.defaults_count();
            let home_url = format!("{}new-tab", fixture_server.url());

            let effective_browser_layout = initial_preferences.browser_layout;
            let initial_docked = effective_browser_layout.is_docked() && !startup.app_mode;
            let initial_viewport = ViewportMetrics {
                width: INITIAL_WINDOW_WIDTH,
                height: INITIAL_WINDOW_HEIGHT,
                scale_factor: 1.0,
            };
            let initial_sidebar =
                compute_sidebar_rect(initial_viewport.width, initial_viewport.height);
            let initial_popup = compute_popup_rect(
                initial_viewport.width,
                initial_viewport.height,
                ActiveOverlay::Menu,
            );

            let startup_pdf_pages: Vec<(ShellPage, String)> = startup
                .open_pdfs
                .iter()
                .filter(|pdf_path| pdf_path.is_file() && is_pdf_path(pdf_path))
                .map(|pdf_path| {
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
                })
                .collect();

            let restored_session = if persist_session
                && loaded_preferences.startup == StartupPreference::RestoreSession
                && !startup.open_downloads
            {
                hydrate_restored_session(&loaded_workspace_store.active_session())
            } else {
                None
            };

            let (
                initial_tabs,
                initial_active_tab,
                initial_page,
                initial_navigation,
                initial_next_tab_id,
                initial_navigated_tabs,
                initial_tab_pages,
                initial_tab_favicons,
                initial_pending_restore_urls,
                initial_background_navigation,
                active_startup_web,
            ) = if let Some(mut hydrated) = restored_session {
                let has_external_targets = !startup_pdf_pages.is_empty() || !startup.urls.is_empty();
                if has_external_targets {
                    if let Some((prev_web_id, prev_web_url)) = hydrated.active_startup_web.take() {
                        hydrated
                            .pending_restore_urls
                            .insert(prev_web_id, prev_web_url);
                    }
                    hydrated
                        .background_navigation
                        .insert(hydrated.active_tab, hydrated.active_navigation.clone());

                    for (pdf_page, filename) in startup_pdf_pages {
                        let pdf_path_str = match &pdf_page {
                            ShellPage::PdfViewer { path, .. } => path.as_str(),
                            _ => "",
                        };
                        let existing_id = hydrated.tab_pages.iter().find_map(|(&tab_id, page)| {
                            matches!(page, ShellPage::PdfViewer { path, .. } if path == pdf_path_str)
                                .then_some(tab_id)
                        });
                        let target_id = if let Some(id) = existing_id {
                            hydrated.background_navigation.remove(&id);
                            id
                        } else {
                            let id = hydrated.next_tab_id;
                            hydrated.next_tab_id = hydrated.next_tab_id.saturating_add(1);
                            hydrated.tab_pages.insert(id, pdf_page.clone());
                            hydrated.tabs.push(TabSummary {
                                pinned: false,
                                muted: false,
                                site_muted: false,
                                committed_url: None,
                                id,
                                title: filename.clone(),
                                url: String::new(),
                                page_kind: pdf_page.kind_str().to_string(),
                                favicon_data_url: None,
                                is_loading: false,
                                is_unloaded: false,
                            });
                            id
                        };
                        let mut pdf_nav = new_tab_navigation();
                        pdf_nav.title = filename;
                        hydrated.active_tab = target_id;
                        hydrated.active_page = pdf_page;
                        hydrated.active_navigation = pdf_nav;
                    }

                    let url_count = startup.urls.len();
                    for (idx, url) in startup.urls.into_iter().enumerate() {
                        let id = hydrated.next_tab_id;
                        hydrated.next_tab_id = hydrated.next_tab_id.saturating_add(1);
                        let title = fallback_title_for_url(url.as_str());
                        let mut nav = new_tab_navigation();
                        nav.url = url.to_string();
                        nav.title = title.clone();
                        nav.security = classify_url_security(url.as_str());
                        hydrated.tab_pages.insert(id, ShellPage::Web);
                        hydrated.tabs.push(TabSummary {
                            pinned: false,
                            muted: false,
                            site_muted: false,
                            committed_url: None,
                            id,
                            title,
                            url: url.to_string(),
                            page_kind: ShellPage::Web.kind_str().to_string(),
                            favicon_data_url: None,
                            is_loading: false,
                            is_unloaded: false,
                        });
                        if idx + 1 == url_count {
                            hydrated
                                .background_navigation
                                .insert(hydrated.active_tab, hydrated.active_navigation.clone());
                            hydrated.active_tab = id;
                            hydrated.active_page = ShellPage::Web;
                            hydrated.active_navigation = nav;
                            hydrated.active_startup_web = Some((id, url));
                        } else {
                            hydrated.pending_restore_urls.insert(id, url);
                            hydrated.background_navigation.insert(id, nav);
                        }
                    }
                }
                (
                    hydrated.tabs,
                    hydrated.active_tab,
                    hydrated.active_page,
                    hydrated.active_navigation,
                    hydrated.next_tab_id,
                    hydrated.navigated_tabs,
                    hydrated.tab_pages,
                    hydrated.tab_favicons,
                    hydrated.pending_restore_urls,
                    hydrated.background_navigation,
                    hydrated.active_startup_web,
                )
            } else if !startup.open_downloads
                && (!startup_pdf_pages.is_empty() || !startup.urls.is_empty())
            {
                let mut tabs = Vec::with_capacity(startup_pdf_pages.len() + startup.urls.len());
                let mut pages = HashMap::with_capacity(startup_pdf_pages.len() + startup.urls.len());
                let mut bg_nav = HashMap::new();
                let mut pending_urls = HashMap::new();
                let mut next_id = 0u64;
                let mut active_tab_id = 0u64;
                let mut active_page = ShellPage::NewTab;
                let mut active_nav = new_tab_navigation();
                let mut startup_web = None;

                let has_urls = !startup.urls.is_empty();
                let pdf_count = startup_pdf_pages.len();
                for (idx, (pdf_page, filename)) in startup_pdf_pages.into_iter().enumerate() {
                    let id = next_id;
                    next_id = next_id.saturating_add(1);
                    pages.insert(id, pdf_page.clone());
                    tabs.push(TabSummary {
                        pinned: false,
                        muted: false,
                        site_muted: false,
                        committed_url: None,
                        id,
                        title: filename.clone(),
                        url: String::new(),
                        page_kind: pdf_page.kind_str().to_string(),
                        favicon_data_url: None,
                        is_loading: false,
                        is_unloaded: false,
                    });
                    let mut nav = new_tab_navigation();
                    nav.title = filename;
                    if !has_urls && idx + 1 == pdf_count {
                        active_tab_id = id;
                        active_page = pdf_page;
                        active_nav = nav;
                    } else {
                        bg_nav.insert(id, nav);
                    }
                }

                let url_count = startup.urls.len();
                for (idx, url) in startup.urls.into_iter().enumerate() {
                    let id = next_id;
                    next_id = next_id.saturating_add(1);
                    let title = fallback_title_for_url(url.as_str());
                    let mut nav = new_tab_navigation();
                    nav.url = url.to_string();
                    nav.title = title.clone();
                    nav.security = classify_url_security(url.as_str());
                    pages.insert(id, ShellPage::Web);
                    tabs.push(TabSummary {
                        pinned: false,
                        muted: false,
                        site_muted: false,
                        committed_url: None,
                        id,
                        title,
                        url: url.to_string(),
                        page_kind: ShellPage::Web.kind_str().to_string(),
                        favicon_data_url: None,
                        is_loading: false,
                        is_unloaded: false,
                    });
                    if idx + 1 == url_count {
                        active_tab_id = id;
                        active_page = ShellPage::Web;
                        active_nav = nav;
                        startup_web = Some((id, url));
                    } else {
                        pending_urls.insert(id, url);
                        bg_nav.insert(id, nav);
                    }
                }

                (
                    tabs,
                    active_tab_id,
                    active_page,
                    active_nav,
                    next_id,
                    HashSet::new(),
                    pages,
                    HashMap::new(),
                    pending_urls,
                    bg_nav,
                    startup_web,
                )
            } else {
                let (page, title) = if startup.open_downloads {
                    (ShellPage::Downloads, "Downloads".to_string())
                } else {
                    (ShellPage::NewTab, "New tab".to_string())
                };
                let mut pages = HashMap::new();
                pages.insert(0, page.clone());
                let tabs = vec![TabSummary {
                    pinned: false,
                    muted: false,
                    site_muted: false,
                    committed_url: None,
                    id: 0,
                    title: title.clone(),
                    url: String::new(),
                    page_kind: page.kind_str().to_string(),
                    favicon_data_url: None,
                    is_loading: false,
                    is_unloaded: false,
                }];
                let mut nav = new_tab_navigation();
                nav.title = title;
                (
                    tabs,
                    0,
                    page,
                    nav,
                    1,
                    HashSet::new(),
                    pages,
                    HashMap::new(),
                    HashMap::new(),
                    HashMap::new(),
                    None,
                )
            };

            let initial_window_title = match &initial_page {
                ShellPage::NewTab => "Nimble".to_string(),
                ShellPage::Downloads => "Downloads — Nimble".to_string(),
                ShellPage::History => "History — Nimble".to_string(),
                ShellPage::Settings => "Settings — Nimble".to_string(),
            ShellPage::PrivacyPolicy => "Privacy Policy — Nimble".to_string(),
            ShellPage::LegalTerms => "Legal Terms — Nimble".to_string(),
                ShellPage::PdfViewer { filename, .. } => format!("{filename} — Nimble"),
                ShellPage::Web => {
                    let t = initial_navigation.title.trim();
                    if t.is_empty() || t == "New tab" {
                        "Nimble".to_string()
                    } else {
                        format!("{t} — Nimble")
                    }
                }
            };

            let mut initial_navigation = initial_navigation;
            initial_navigation.search_provider = initial_preferences.search_provider;
            let mut initial_background_navigation = initial_background_navigation;
            for bg in initial_background_navigation.values_mut() {
                bg.search_provider = initial_preferences.search_provider;
            }

            let now = Instant::now();
            let initial_tab_last_active: HashMap<u64, Instant> =
                initial_tabs.iter().map(|tab| (tab.id, now)).collect();

            let initial_bg_color = match initial_preferences.appearance {
                AppearanceMode::Dark => tauri::window::Color(31, 31, 35, 255),
                AppearanceMode::Light => tauri::window::Color(232, 232, 236, 255),
            };

            let mut initial_wallpaper_state = WallpaperWindowState::new(MAIN_WINDOW_LABEL);
            initial_wallpaper_state.initialize_for_active_page(
                initial_active_tab,
                matches!(initial_page, ShellPage::NewTab),
                loaded_wallpapers.mode(),
            );
            let initial_wallpaper = initial_wallpaper_state.snapshot(&loaded_wallpapers);

            let initial_tab_count = initial_tabs.len();
            let initial_topbar = compute_topbar_rect_for_layout(
                initial_viewport.width,
                initial_viewport.height,
                effective_browser_layout,
                initial_preferences.vertical_tabs,
                initial_tab_count,
                initial_docked,
                startup.app_mode,
            );
            let initial_content = tab_layout::content_rect_for_layout(
                initial_viewport.width,
                initial_viewport.height,
                effective_browser_layout,
                initial_preferences.vertical_tabs,
                initial_tab_count,
                false,
                startup.app_mode,
            );

            let mut windows_map = HashMap::new();
            windows_map.insert(
                MAIN_WINDOW_LABEL.to_string(),
                ShellInner {
                    private_session_id: None,
                    tab_drop_slots: Vec::new(),
                    snapshot: ShellSnapshot {
                        private_mode: false,
                        app_mode: startup.app_mode,
                        browser_layout: effective_browser_layout,
                        fullscreen: false,
                        block_third_party_cookies: false,
                        split_view: None,
                        inspector: None,
                        tab_ui: None,
                        revision: 0,
                        tools_visible: initial_docked,
                        tools_surface_visible: initial_docked,
                        active_tab: initial_active_tab,
                        is_new_tab: matches!(initial_page, ShellPage::NewTab),
                        active_page: initial_page,
                        tabs: initial_tabs,
                        can_reopen_closed_tab: false,
                        closed_tabs: Vec::new(),
                        workspaces: initial_workspaces,
                        active_workspace_id: initial_active_workspace_id,
                        quick_sites: initial_quick_sites,
                        pinned_projects: initial_pinned_projects,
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
                        navigation: initial_navigation,
                        find_in_page: FindInPageState::default(),
                        active_zoom_percent: DEFAULT_ZOOM_PERCENT,
                        preferences: initial_preferences.clone(),
                        history: initial_history,
                        downloads: initial_downloads,
                        has_active_download: initial_has_active,
                        aggregate_download_progress: initial_agg_progress,
                        wallpaper_count,
                        wallpaper: initial_wallpaper,
                        qr_dialog: None,
                        shields: loaded_shields.snapshot_for(None, None),
                        site_permissions: initial_site_permissions,
                        permission_prompt: None,
                        save_password_prompt: None,
            close_window_prompt: None,
                        has_saved_login_for_active_site: false,
                        banner_height: 0.0,
                    },
                    tools_requested: false,
                    find_requested: false,
                    navigated_tabs: initial_navigated_tabs,
                    tab_pages: initial_tab_pages,
                    tab_favicons: initial_tab_favicons,
                    tab_zooms: HashMap::new(),
                    tab_shields: HashMap::new(),
                    pending_restore_urls: initial_pending_restore_urls,
                    tab_last_active: initial_tab_last_active,
                    closed_tabs: ClosedTabStack::default(),
                    background_navigation: initial_background_navigation,
                    chrome_rects: Vec::new(),
                    suggestions_open: false,
                    sync_with_workspace: !startup.app_mode,
                    wallpaper_state: initial_wallpaper_state,
                    qr_dialog_requested: None,
                    pending_qr_png: None,
                    inspector_state: None,
                    pending_permission_prompts: Vec::new(),
                    requested_site_permissions: HashMap::new(),
                    pending_save_password_prompt: None,
            pending_close_prompt: None,
            close_confirmed: false,
            chrome_scale: 1.0,
            banner_height: 0.0,
                },
            );

            let loaded_passwords = PasswordVault::load_from_dir(&app_data_dir);
            let loaded_bettermarks = BetterMarksStore::load_from_dir(
                crate::extensions::extension_data_dir(&app_data_dir, BETTERMARKS_EXT_ID),
            );

            let skip_onboarding = env::var("NIMBLE_SKIP_ONBOARDING")
                .is_ok_and(|v| v == "1" || v.eq_ignore_ascii_case("true"))
                || has_startup_urls
                || !startup.open_pdfs.is_empty()
                || startup.app_mode
                || startup.window_side.is_some()
                || startup.open_downloads;
            let show_onboarding = !loaded_preferences.onboarding_completed && !skip_onboarding;

            app.manage(updater::UpdaterState::default());
            app.manage(ShellState {
                fixture_server,
                home_url,
                profile_dir,
                downloads_path,
                session_path,
                quick_sites_path,
                pinned_projects_path,
                history_path,
                preferences_path,
                shields_path,
                site_permissions_path,
                content_filters_dir,
                persist_session,
                effective_browser_layout,
                wallpaper_count,
                browser: Mutex::new(BrowserState {
                    private_session: None,
                    next_tab_id: initial_next_tab_id,
                    next_window_seq: 2,
                    workspace_store: loaded_workspace_store,
                    quick_sites_store: loaded_quick_sites,
                    pinned_projects: loaded_pinned_projects,
                    downloads: loaded_downloads,
                    history: loaded_history,
                    preferences: loaded_preferences,
                    wallpapers: loaded_wallpapers,
                    shields: loaded_shields,
                    site_permissions: loaded_site_permissions,
                    passwords: loaded_passwords,
                    bettermarks: loaded_bettermarks,
                    shortcut_recording: false,
                    restart_in_progress: false,
                    cpu_sampler: CpuSampler::default(),
                    windows: windows_map,
                }),
            });

            uninstall::ensure_windows_control_panel_registration();

            #[cfg(target_os = "linux")]
            {
                use webkit2gtk::{CacheModel, WebContextExt, WebsiteDataManager};

                gtk::glib::set_application_name("Nimble");
                let mut net_mps = build_network_memory_pressure_settings();
                WebsiteDataManager::set_memory_pressure_settings(&mut net_mps);
                if let Some(default_ctx) = webkit2gtk::WebContext::default() {
                    default_ctx.set_cache_model(CacheModel::DocumentViewer);
                    attach_procname_web_extension(&default_ctx);
                }
            }

            #[allow(unused_mut)]
            let mut main_win_builder = WindowBuilder::new(app, MAIN_WINDOW_LABEL)
                .title(initial_window_title)
                .min_inner_size(MIN_WINDOW_WIDTH, MIN_WINDOW_HEIGHT)
                .resizable(true)
                .maximizable(true)
                .minimizable(true)
                .closable(true)
                .visible(false)
                .background_color(initial_bg_color);

            #[cfg(target_os = "macos")]
            {
                main_win_builder = main_win_builder
                    .decorations(true)
                    .title_bar_style(tauri::TitleBarStyle::Overlay)
                    .hidden_title(true);
            }
            #[cfg(not(target_os = "macos"))]
            {
                main_win_builder = main_win_builder.decorations(false);
            }

            #[cfg(target_os = "linux")]
            {
                main_win_builder =
                    main_win_builder.inner_size(INITIAL_WINDOW_WIDTH, INITIAL_WINDOW_HEIGHT);
            }
            #[cfg(not(target_os = "linux"))]
            {
                let floating = resolve_floating_window_size(app.handle());
                main_win_builder = main_win_builder
                    .inner_size(floating.width, floating.height)
                    .shadow(true)
                    .center();
            }

            let window = main_win_builder.build()?;

            attach_browser_window_chrome(
                app.handle(),
                MAIN_WINDOW_LABEL,
                &window,
                initial_viewport,
                startup.window_side,
                !show_onboarding,
            )?;
            apply_appearance_to_windows(app.handle(), initial_preferences.appearance);

            if show_onboarding
                && let Err(err) =
                    spawn_onboarding_window(app.handle(), initial_preferences.appearance)
            {
                eprintln!("onboarding window fallback: {err}");
                let _ = window.show();
                let _ = window.set_focus();
            }

            // Brave-style 15-minute tab sleep timer: checks every 60s across all platforms
            // and puts inactive background web tabs to sleep without closing them.
            #[cfg(target_os = "linux")]
            {
                workspace_visibility::watch();
                let app_for_sleep = app.handle().clone();
                glib::timeout_add_seconds_local(60, move || {
                    let state = app_for_sleep.state::<ShellState>();
                    sleep_inactive_tabs(&app_for_sleep, &state);
                    trim_idle_renderers(false);
                    if !backdrop::is_gesture_active() {
                        trim_host_allocator();
                    }
                    glib::ControlFlow::Continue
                });
                if persist_session {
                    start_external_open_listener(app.handle().clone());
                }
            }
            #[cfg(not(target_os = "linux"))]
            {
                let app_for_sleep = app.handle().clone();
                let _ = std::thread::Builder::new()
                    .name("nimble-tab-sleep".into())
                    .spawn(move || {
                        loop {
                            std::thread::sleep(Duration::from_secs(60));
                            let state = app_for_sleep.state::<ShellState>();
                            sleep_inactive_tabs(&app_for_sleep, &state);
                            #[cfg(target_os = "windows")]
                            {
                                let all_offscreen = non_linux_windows_all_offscreen(&app_for_sleep);
                                trim_idle_windows_views(&app_for_sleep, &state, all_offscreen);
                            }
                            trim_host_allocator();
                        }
                    });
            }

            // Automatically upgrade any existing low-res Quick Sites icons in the background.
            if persist_session {
                let upgrade_targets: Vec<(String, String, Vec<String>)> = {
                    let state = app.state::<ShellState>();
                    let browser = state.browser.lock().expect("shell state lock poisoned");
                    browser
                        .quick_sites_store
                        .origins_needing_high_res_icons()
                        .into_iter()
                        .map(|(origin, url)| (origin, url, Vec::new()))
                        .collect()
                };
                if !upgrade_targets.is_empty() {
                    schedule_quick_site_icon_upgrades(app.handle().clone(), upgrade_targets);
                }
            }

            // Eagerly load ONLY the active startup/restored web tab while background tabs stay lazy.
            if let Some((tab_id, url)) = active_startup_web {
                let state = app.state::<ShellState>();
                let bounds = state
                    .snapshot_for(MAIN_WINDOW_LABEL)
                    .map(|s| s.content_rect)
                    .unwrap_or(initial_content);
                if create_content_view(
                    app.handle(),
                    MAIN_WINDOW_LABEL,
                    tab_id,
                    url.clone(),
                    &state.profile_dir,
                    bounds,
                    true,
                )
                .is_ok()
                    && let Some(snapshot) = sync_shell_after_mutation(
                        app.handle(),
                        &state,
                        MAIN_WINDOW_LABEL,
                        |inner| {
                            inner.pending_restore_urls.remove(&tab_id);
                            inner.navigated_tabs.insert(tab_id);
                            inner.tab_pages.insert(tab_id, ShellPage::Web);
                            inner.snapshot.navigation.url = url.to_string();
                            inner.snapshot.navigation.is_loading = true;
                            inner.snapshot.navigation.load_progress = 0.08;
                            inner.snapshot.navigation.security = classify_url_security(url.as_str());
                        },
                    ) {
                        apply_all_bounds(app.handle(), MAIN_WINDOW_LABEL, &snapshot);
                    }
            }

            Ok(())
        })
        .invoke_handler(tauri::generate_handler![
            get_platform_info,
            get_shell_state,
            get_wallpaper,
            get_wallpaper_asset,
            wallpaper_action,
            dismiss_qr_dialog,
            save_qr_image,
            toggle_overlay,
            toggle_sidebar,
            set_sidebar_open,
            sidebar_transition_finished,
            popup_transition_finished,
            tools_transition_finished,
            tab_action,
            workspace_action,
            open_quick_site,
            remove_quick_site,
            prepare_tab_drag,
            begin_native_tab_drag,
            set_chrome_input_region,
            window_action,
            dismiss_active_overlay,
            dismiss_popup_outside,
            dismiss_tools_outside,
            navigate_address,
            query_address_suggestions,
            navigate_back,
            navigate_forward,
            reload_or_stop,
            reload_tab,
            focus_content,
            cancel_download,
            clear_finished_downloads,
            remove_download,
            open_download,
            open_download_externally,
            show_download_in_folder,
            open_downloads_tab,
            open_history_tab,
            open_settings_tab,
            open_legal_tab,
            open_history_entry,
            remove_history_entry,
            clear_history,
            set_page_zoom,
            update_preferences,
            save_browser_layout_and_restart,
            inspect_active_page,
            inspector_action,
            find_in_page,
            pin_local_project,
            remove_pinned_project,
            open_pinned_project,
            render_pdf_page,
            extract_pdf_page_text,
            update_site_shields,
            update_shields_defaults,
            update_shields_custom_rules,
            get_site_info,
            update_site_permission,
            reset_site_permissions,
            respond_permission_prompt,
            delete_site_cookie,
            clear_site_data,
            get_browsing_data_summary,
            delete_browsing_data,
            copy_qr_image,
            open_page_qr_dialog,
            copy_url_as_qr_to_clipboard,
            save_page_as,
            create_webapp_shortcut,
            get_task_manager_snapshot,
            end_tab_process,
            reset_preferences_to_defaults,
            get_default_browser_status,
            get_spellcheck_status,
            set_as_default_browser,
            list_saved_logins,
            save_login_credential,
            delete_saved_login,
            reveal_login_password,
            copy_login_password,
            respond_save_password_prompt,
            respond_close_window_prompt,
            autofill_active_tab,
            translate_text,
            copy_plain_text,
            ext_bettermarks_shortcuts,
            ext_bettermarks_load_state,
            ext_bettermarks_save_state,
            ext_bettermarks_save_bg,
            ext_bettermarks_delete_bg,
            ext_bettermarks_get_bg,
            ext_bettermarks_import_remote_bg,
            ext_bettermarks_get_favicon,
            ext_bettermarks_export_json,
            ext_bettermarks_import_json,
            ext_bettermarks_open_urls,
            ext_bettermarks_set_shortcut_recording,
            complete_onboarding,
            close_onboarding,
            set_banner_height,
            check_for_update,
            install_update,
            get_uninstall_info,
            uninstall_app
        ])
        .run(tauri::generate_context!())
        .expect("error while running Nimble");
}

#[cfg(test)]
mod tests {
    use super::*;

    pub(crate) fn sample_shell_snapshot_for_platform_tests() -> ShellSnapshot {
        test_shell_inner().snapshot
    }

    fn test_wallpaper_store() -> WallpaperStore {
        WallpaperStore::load_from_dir(
            std::env::temp_dir().join(format!("nimble-lib-test-wp-{}", std::process::id())),
        )
    }

    fn test_shell_inner() -> ShellInner {
        let viewport = ViewportMetrics {
            width: INITIAL_WINDOW_WIDTH,
            height: INITIAL_WINDOW_HEIGHT,
            scale_factor: 1.0,
        };
        let mut tab_pages = HashMap::new();
        tab_pages.insert(0, ShellPage::NewTab);
        let wp_store = test_wallpaper_store();
        let mut wp_state = WallpaperWindowState::with_seed(12345);
        wp_state.initialize_for_active_page(0, true, wp_store.mode());
        let wp_snap = wp_state.snapshot(&wp_store);
        ShellInner {
            private_session_id: None,
            tab_drop_slots: Vec::new(),
            snapshot: ShellSnapshot {
                private_mode: false,
                app_mode: false,
                browser_layout: BrowserLayout::NimbleFloating,
                fullscreen: false,
                block_third_party_cookies: false,
                split_view: None,
                inspector: None,
                tab_ui: None,
                revision: 0,
                tools_visible: false,
                tools_surface_visible: false,
                active_tab: 0,
                is_new_tab: true,
                active_page: ShellPage::NewTab,
                tabs: vec![TabSummary {
                    pinned: false,
                    muted: false,
                    site_muted: false,
                    committed_url: None,
                    id: 0,
                    title: "New tab".to_string(),
                    url: String::new(),
                    page_kind: "new-tab".to_string(),
                    favicon_data_url: None,
                    is_loading: false,
                    is_unloaded: false,
                }],
                can_reopen_closed_tab: false,
                closed_tabs: Vec::new(),
                workspaces: WorkspaceStore::default().summaries(),
                active_workspace_id: WorkspaceStore::default().active_workspace_id,
                quick_sites: Vec::new(),
                pinned_projects: Vec::new(),
                active_overlay: None,
                sidebar_open: false,
                sidebar_surface_visible: false,
                active_popup: None,
                popup_surface_visible: false,
                viewport,
                topbar_rect: layout::compute_topbar_rect(viewport.width, viewport.height, false),
                content_rect: compute_content_rect(viewport.width, viewport.height),
                sidebar_rect: compute_sidebar_rect(viewport.width, viewport.height),
                popup_rect: compute_popup_rect(
                    viewport.width,
                    viewport.height,
                    ActiveOverlay::Menu,
                ),
                navigation: new_tab_navigation(),
                find_in_page: FindInPageState::default(),
                active_zoom_percent: DEFAULT_ZOOM_PERCENT,
                preferences: UserPreferences::default(),
                history: Vec::new(),
                downloads: Vec::new(),
                has_active_download: false,
                aggregate_download_progress: 0.0,
                wallpaper_count: crate::wallpapers::DEFAULT_WALLPAPERS.len(),
                wallpaper: wp_snap,
                qr_dialog: None,
                shields: ShieldsStore::default().snapshot_for(None, None),
                site_permissions: Vec::new(),
                permission_prompt: None,
                save_password_prompt: None,
                close_window_prompt: None,
                has_saved_login_for_active_site: false,
                banner_height: 0.0,
            },
            tools_requested: false,
            find_requested: false,
            navigated_tabs: HashSet::new(),
            tab_pages,
            tab_favicons: HashMap::new(),
            tab_zooms: HashMap::new(),
            tab_shields: HashMap::new(),
            pending_restore_urls: HashMap::new(),
            tab_last_active: HashMap::new(),
            closed_tabs: ClosedTabStack::default(),
            background_navigation: HashMap::new(),
            chrome_rects: Vec::new(),
            suggestions_open: false,
            sync_with_workspace: true,
            wallpaper_state: wp_state,
            qr_dialog_requested: None,
            pending_qr_png: None,
            inspector_state: None,
            pending_permission_prompts: Vec::new(),
            requested_site_permissions: HashMap::new(),
            pending_save_password_prompt: None,
            pending_close_prompt: None,
            close_confirmed: false,
            chrome_scale: 1.0,
            banner_height: 0.0,
        }
    }

    fn test_recompute(inner: &mut ShellInner, home: &str) -> SurfaceSyncPlan {
        let mut ws = WorkspaceStore::default();
        let qs = QuickSiteStore::default();
        let pp = PinnedProjectStore::default();
        let dl = DownloadStore::default();
        let hist = HistoryStore::default();
        let prefs = UserPreferences::default();
        let wp = test_wallpaper_store();
        let shields = ShieldsStore::default();
        let perms = SitePermissionsStore::default();
        recompute_layout_and_visibility(
            inner, &mut ws, &qs, &pp, &dl, &hist, &prefs, &wp, &shields, &perms, home,
        )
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
                pinned: false,
                muted: false,
                site_muted: false,
                committed_url: None,
                id: 10,
                title: "A".to_string(),
                url: "https://a.example/".to_string(),
                page_kind: "web".to_string(),
                favicon_data_url: None,
                is_loading: false,
                is_unloaded: false,
            },
            TabSummary {
                pinned: false,
                muted: false,
                site_muted: false,
                committed_url: None,
                id: 20,
                title: "B".to_string(),
                url: "https://b.example/".to_string(),
                page_kind: "web".to_string(),
                favicon_data_url: None,
                is_loading: false,
                is_unloaded: false,
            },
            TabSummary {
                pinned: false,
                muted: false,
                site_muted: false,
                committed_url: None,
                id: 30,
                title: "C".to_string(),
                url: "https://c.example/".to_string(),
                page_kind: "web".to_string(),
                favicon_data_url: None,
                is_loading: false,
                is_unloaded: false,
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
            parsed.urls.first().map(Url::as_str),
            Some("https://example.com/docs")
        );
        assert!(!parsed.open_downloads);

        let dl = parse_startup_args(["--window-side=right", "--open-downloads"]);
        assert_eq!(dl.window_side, Some(DetachSide::Right));
        assert!(dl.open_downloads);

        let pdf = parse_startup_args(["--open-pdf=/tmp/report.pdf"]);
        assert_eq!(pdf.open_pdfs, vec![PathBuf::from("/tmp/report.pdf")]);

        let (
            pdf_path_arg,
            pdf_file_url,
            expected_pdf_2,
            archive_arg,
            html_path_arg,
            htm_file_url,
            txt_path_arg,
            png_path_arg,
            disallowed_file_url,
            expected_file_urls,
        ) = if cfg!(windows) {
            (
                r"C:\Users\user\Downloads\MobProg_Reviewer.pdf",
                "file:///C:/Users/user/Downloads/Course%20Slide%201.PDF",
                r"C:\Users\user\Downloads\Course Slide 1.PDF",
                r"C:\Users\user\Downloads\archive.zip",
                r"C:\Users\user\project\index.html",
                "file:///C:/Users/user/My%20Site/about.htm",
                r"C:\Users\user\Downloads\notes.txt",
                r"C:\Users\user\Pictures\photo.png",
                "file:///C:/Windows/System32/drivers/etc/hosts",
                vec![
                    "file:///C:/Users/user/project/index.html",
                    "file:///C:/Users/user/My%20Site/about.htm",
                    "file:///C:/Users/user/Downloads/notes.txt",
                    "file:///C:/Users/user/Pictures/photo.png",
                ],
            )
        } else {
            (
                "/home/user/Downloads/MobProg_Reviewer.pdf",
                "file:///home/user/Downloads/Course%20Slide%201.PDF",
                "/home/user/Downloads/Course Slide 1.PDF",
                "/home/user/Downloads/archive.zip",
                "/home/user/project/index.html",
                "file:///home/user/My%20Site/about.htm",
                "/home/user/Downloads/notes.txt",
                "/home/user/Pictures/photo.png",
                "file:///etc/passwd",
                vec![
                    "file:///home/user/project/index.html",
                    "file:///home/user/My%20Site/about.htm",
                    "file:///home/user/Downloads/notes.txt",
                    "file:///home/user/Pictures/photo.png",
                ],
            )
        };

        let positional_pdfs = parse_startup_args([pdf_path_arg, pdf_file_url, archive_arg]);
        assert_eq!(
            positional_pdfs.open_pdfs,
            vec![PathBuf::from(pdf_path_arg), PathBuf::from(expected_pdf_2)]
        );
        assert!(positional_pdfs.urls.is_empty());

        let local_files = parse_startup_args([
            html_path_arg,
            htm_file_url,
            txt_path_arg,
            png_path_arg,
            disallowed_file_url,
        ]);
        assert!(local_files.open_pdfs.is_empty());
        assert_eq!(
            local_files.urls.iter().map(Url::as_str).collect::<Vec<_>>(),
            expected_file_urls
        );

        let remote_pdf = parse_startup_args(["https://example.com/docs/report.pdf"]);
        assert!(remote_pdf.open_pdfs.is_empty());
        assert_eq!(
            remote_pdf.urls.first().map(Url::as_str),
            Some("https://example.com/docs/report.pdf")
        );

        assert_eq!(fallback_title_for_url(expected_file_urls[0]), "index.html");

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
        let open_plan = test_recompute(&mut inner, home);
        assert!(inner.snapshot.tools_visible);
        assert!(inner.snapshot.is_new_tab);
        assert!(open_plan.input_region_changed);

        // Navigating marks tab 0 as navigated (website tab) and updates title/new-tab flag.
        inner.navigated_tabs.insert(0);
        inner.tab_pages.insert(0, ShellPage::Web);
        inner.snapshot.navigation.url = "http://127.0.0.1:5173/".to_string();
        inner.snapshot.navigation.title = "Local App".to_string();
        let nav_plan = test_recompute(&mut inner, home);
        assert!(!inner.snapshot.is_new_tab);
        assert_eq!(inner.snapshot.active_page, ShellPage::Web);
        assert_eq!(inner.snapshot.tabs[0].title, "Local App");
        assert!(nav_plan.input_region_changed);
        assert!(nav_plan.backdrop_relevant_changed);

        // Outside click dismissal clears both overlay and tools_requested.
        inner.snapshot.active_overlay = Some(ActiveOverlay::Menu);
        test_recompute(&mut inner, home);
        assert!(inner.snapshot.popup_surface_visible);

        inner.snapshot.active_overlay = None;
        inner.tools_requested = false;
        let dismiss_plan = test_recompute(&mut inner, home);
        assert!(!inner.snapshot.tools_visible);
        assert!(inner.snapshot.active_overlay.is_none());
        assert!(dismiss_plan.input_region_changed);
        assert!(dismiss_plan.backdrop_relevant_changed);

        // Once close animations settle on a website tab, `shell-topbar` spans the full viewport
        // across all platforms (Cairo pass-through on Linux; `BelowContent` behind active content
        // views on Windows/macOS so top strip, vertical rail, and split divider stay unobstructed).
        inner.snapshot.tools_surface_visible = false;
        inner.snapshot.sidebar_surface_visible = false;
        inner.snapshot.popup_surface_visible = false;
        let compact = chrome_surface_bounds(&inner.snapshot);
        assert_eq!(compact.height, inner.snapshot.viewport.height);
        #[cfg(not(target_os = "linux"))]
        assert_eq!(
            platform::webview::compute_non_linux_chrome_mode(
                &inner.snapshot,
                false,
                cfg!(target_os = "windows")
            ),
            platform::webview::NonLinuxChromeMode::BelowContent
        );

        // Switching to internal Downloads tab keeps full-viewport shell surface without wallpaper.
        inner.tab_pages.insert(0, ShellPage::Downloads);
        test_recompute(&mut inner, home);
        assert!(!inner.snapshot.is_new_tab);
        assert_eq!(inner.snapshot.active_page, ShellPage::Downloads);
        assert_eq!(inner.snapshot.tabs[0].title, "Downloads");
        assert_eq!(
            chrome_surface_bounds(&inner.snapshot).height,
            inner.snapshot.viewport.height
        );
    }

    #[test]
    fn ignores_navigation_updates_from_closed_or_stale_tab_views() {
        let mut inner = test_shell_inner();
        let home = "http://127.0.0.1:41234/new-tab";

        inner.navigated_tabs.insert(0);
        inner.tab_pages.insert(0, ShellPage::Web);
        inner.snapshot.navigation.url = "https://example.com/active".to_string();
        inner.snapshot.navigation.title = "Active Tab".to_string();
        test_recompute(&mut inner, home);

        // Stale signal from a closed tab (id 99) must be ignored completely.
        let stale = apply_tab_navigation_update(&mut inner, 99, |nav| {
            nav.url = "https://evil.example/stale".to_string();
            nav.title = "Stale Closed Tab".to_string();
        });
        assert!(stale.is_none());
        assert_eq!(inner.snapshot.navigation.url, "https://example.com/active");
        assert_eq!(inner.snapshot.navigation.title, "Active Tab");
        assert!(!inner.background_navigation.contains_key(&99));

        // Background live tab (id 1) updates its own metadata without polluting active chrome.
        inner.snapshot.tabs.push(TabSummary {
            pinned: false,
            muted: false,
            site_muted: false,
            committed_url: None,
            id: 1,
            title: "Localhost".to_string(),
            url: "http://127.0.0.1:5173/".to_string(),
            page_kind: "web".to_string(),
            favicon_data_url: None,
            is_loading: false,
            is_unloaded: false,
        });
        inner.tab_pages.insert(1, ShellPage::Web);
        inner.navigated_tabs.insert(1);
        inner.background_navigation.insert(1, new_tab_navigation());

        let bg_update = apply_tab_navigation_update(&mut inner, 1, |nav| {
            nav.url = "http://127.0.0.1:5173/dashboard".to_string();
            nav.title = "Local Dashboard".to_string();
        });
        assert!(bg_update.is_some());
        test_recompute(&mut inner, home);
        assert_eq!(inner.snapshot.navigation.title, "Active Tab");
        assert_eq!(inner.snapshot.tabs[1].title, "Local Dashboard");
        assert_eq!(
            inner.snapshot.tabs[1].url,
            "http://127.0.0.1:5173/dashboard"
        );
    }

    #[test]
    fn hydrates_and_persists_session_preserving_order_active_tab_and_lazy_background_urls() {
        let session = PersistedSession {
            version: 1,
            active_index: 1,
            tabs: vec![
                PersistedTab {
                    pinned: false,
                    muted: false,
                    title: "Example HTTPS".to_string(),
                    url: "https://example.com/docs".to_string(),
                    page_kind: "web".to_string(),
                    pdf_path: None,
                    favicon_data_url: Some("data:image/png;base64,AAAA".to_string()),
                },
                PersistedTab {
                    pinned: false,
                    muted: false,
                    title: "Local Dev".to_string(),
                    url: "http://127.0.0.1:8080/".to_string(),
                    page_kind: "web".to_string(),
                    pdf_path: None,
                    favicon_data_url: None,
                },
                PersistedTab {
                    pinned: false,
                    muted: false,
                    title: "Downloads".to_string(),
                    url: String::new(),
                    page_kind: "downloads".to_string(),
                    pdf_path: None,
                    favicon_data_url: None,
                },
            ],
        };

        let hydrated = hydrate_restored_session(&session).expect("session should hydrate");
        assert_eq!(hydrated.active_tab, 1);
        assert_eq!(hydrated.tabs.len(), 3);
        assert_eq!(hydrated.tabs[0].title, "Example HTTPS");
        assert!(hydrated.tabs[0].is_unloaded);
        assert!(!hydrated.tabs[1].is_unloaded);
        assert!(hydrated.pending_restore_urls.contains_key(&0));
        assert!(!hydrated.pending_restore_urls.contains_key(&1));
        assert_eq!(
            hydrated
                .active_startup_web
                .as_ref()
                .map(|(id, url)| (*id, url.as_str())),
            Some((1, "http://127.0.0.1:8080/"))
        );

        // Building a persisted session before background tab 0 is ever clicked must keep its URL.
        let mut inner = test_shell_inner();
        inner.snapshot.tabs = hydrated.tabs;
        inner.snapshot.active_tab = hydrated.active_tab;
        inner.snapshot.active_page = hydrated.active_page;
        inner.snapshot.navigation = hydrated.active_navigation;
        inner.tab_pages = hydrated.tab_pages;
        inner.tab_favicons = hydrated.tab_favicons;
        inner.pending_restore_urls = hydrated.pending_restore_urls;
        inner.background_navigation = hydrated.background_navigation;

        let reserialized = build_persisted_session(&inner);
        assert_eq!(reserialized.active_index, 1);
        assert_eq!(reserialized.tabs.len(), 3);
        assert_eq!(reserialized.tabs[0].url, "https://example.com/docs");
        assert_eq!(
            reserialized.tabs[0].favicon_data_url.as_deref(),
            Some("data:image/png;base64,AAAA")
        );
        assert_eq!(reserialized.tabs[1].url, "http://127.0.0.1:8080/");
        assert_eq!(reserialized.tabs[2].page_kind, "downloads");
    }

    #[test]
    fn sleeps_only_excess_background_live_web_tabs_idle_for_two_hours() {
        let now = Instant::now();
        let three_hours_ago = now - Duration::from_secs(3 * 60 * 60);
        let one_hour_ago = now - Duration::from_secs(60 * 60);

        let make_tab = |id: u64, pinned: bool, is_unloaded: bool| TabSummary {
            pinned,
            muted: false,
            site_muted: false,
            committed_url: None,
            id,
            title: format!("Tab {id}"),
            url: format!("https://tab{id}.example/"),
            page_kind: "web".to_string(),
            favicon_data_url: None,
            is_loading: false,
            is_unloaded,
        };

        // 9 live web tabs + 1 already sleeping -> at most 1 tab (9 - 8) may sleep.
        let tabs = vec![
            make_tab(0, false, false), // Active tab -> never sleeps
            make_tab(1, false, false), // > 2h idle -> eligible (oldest)
            make_tab(2, true, false),  // Pinned & > 2h idle -> never sleeps
            make_tab(3, false, true),  // Already sleeping -> skipped
            make_tab(4, false, false), // < 2h idle -> stays awake
            make_tab(5, false, false), // < 2h idle -> stays awake
            make_tab(6, false, false), // < 2h idle -> stays awake
            make_tab(7, false, false), // < 2h idle -> stays awake
            make_tab(8, false, false), // < 2h idle -> stays awake
            make_tab(9, false, false), // < 2h idle -> stays awake
        ];

        let mut tab_pages = HashMap::new();
        for id in 0..=9 {
            tab_pages.insert(id, ShellPage::Web);
        }
        let navigated: HashSet<u64> = [0, 1, 2, 4, 5, 6, 7, 8, 9].into_iter().collect();
        let mut pending = HashMap::new();
        pending.insert(3, Url::parse("https://tab3.example/").unwrap());

        let mut last_active = HashMap::new();
        last_active.insert(0, three_hours_ago);
        last_active.insert(1, three_hours_ago);
        last_active.insert(2, three_hours_ago);
        last_active.insert(3, three_hours_ago);
        for id in 4..=9 {
            last_active.insert(id, one_hour_ago);
        }

        let to_sleep = collect_tabs_ready_to_sleep(
            0,
            &tabs,
            &tab_pages,
            &navigated,
            &pending,
            &last_active,
            now,
            TAB_SLEEP_TIMEOUT,
        );
        assert_eq!(to_sleep, vec![1]);

        // With <= MIN_LIVE_WEB_TABS_BEFORE_SLEEP (8) live tabs, nothing sleeps.
        let fewer_navigated: HashSet<u64> = [0, 1, 2, 4, 5, 6, 7, 8].into_iter().collect();
        let none_sleep = collect_tabs_ready_to_sleep(
            0,
            &tabs[..9],
            &tab_pages,
            &fewer_navigated,
            &pending,
            &last_active,
            now,
            TAB_SLEEP_TIMEOUT,
        );
        assert!(none_sleep.is_empty());
    }

    #[test]
    fn allows_more_than_two_windows_and_preserves_single_tab_secondary_tear_out() {
        // Single window with 1 tab: cannot tear out.
        assert_eq!(decide_tear_out_target(MAIN_WINDOW_LABEL, None, 1), None);

        // Single window with 2+ tabs: opens a fresh regular browser window.
        assert_eq!(
            decide_tear_out_target(MAIN_WINDOW_LABEL, None, 2),
            Some(TearOutAction::OpenNewWindow)
        );

        // Two or more windows ALREADY open: tearing out a tab when >1 tab opens a new regular window (>2 windows!).
        assert_eq!(
            decide_tear_out_target(MAIN_WINDOW_LABEL, Some("window-2"), 3),
            Some(TearOutAction::OpenNewWindow)
        );
        assert_eq!(
            decide_tear_out_target("window-2", Some(MAIN_WINDOW_LABEL), 2),
            Some(TearOutAction::OpenNewWindow)
        );

        // Tearing out the sole remaining tab of a secondary window moves it into an existing peer window.
        assert_eq!(
            decide_tear_out_target("window-2", Some(MAIN_WINDOW_LABEL), 1),
            Some(TearOutAction::MoveIntoExistingPeer(
                MAIN_WINDOW_LABEL.to_string()
            ))
        );
        assert_eq!(
            decide_tear_out_target("window-3", Some("window-2"), 1),
            Some(TearOutAction::MoveIntoExistingPeer("window-2".to_string()))
        );
    }

    #[test]
    fn allocates_unique_labels_beyond_two_windows_and_keeps_primary_workspace_owner() {
        let mut browser = BrowserState {
            private_session: None,
            next_tab_id: 1,
            next_window_seq: 2,
            workspace_store: WorkspaceStore::default(),
            quick_sites_store: QuickSiteStore::default(),
            pinned_projects: PinnedProjectStore::default(),
            downloads: DownloadStore::default(),
            history: HistoryStore::default(),
            preferences: UserPreferences::default(),
            wallpapers: test_wallpaper_store(),
            shields: ShieldsStore::default(),
            site_permissions: SitePermissionsStore::default(),
            passwords: PasswordVault::load_from_dir(
                &std::env::temp_dir().join("nimble-test-vault-1"),
            ),
            bettermarks: BetterMarksStore::load_from_dir(
                std::env::temp_dir().join("nimble-test-bm-1"),
            ),
            shortcut_recording: false,
            restart_in_progress: false,
            cpu_sampler: CpuSampler::default(),
            windows: HashMap::new(),
        };
        browser
            .windows
            .insert(MAIN_WINDOW_LABEL.to_string(), test_shell_inner());

        let w2 = browser.allocate_window_label();
        assert_eq!(w2, "window-2");
        assert_eq!(topbar_label_for_window(&w2), "shell-topbar-2");
        let mut inner2 = test_shell_inner();
        inner2.sync_with_workspace = false;
        browser.windows.insert(w2.clone(), inner2);

        let w3 = browser.allocate_window_label();
        assert_eq!(w3, "window-3");
        assert_eq!(topbar_label_for_window(&w3), "shell-topbar-3");
        let mut inner3 = test_shell_inner();
        inner3.sync_with_workspace = false;
        inner3.navigated_tabs.insert(0);
        inner3.tab_pages.insert(0, ShellPage::Web);
        inner3.snapshot.navigation.url = "https://third.example/".to_string();
        browser.windows.insert(w3.clone(), inner3);

        // Mutating the third window must NEVER overwrite the primary workspace session.
        recompute_window_in_browser(&mut browser, &w3, "http://127.0.0.1:41234/new-tab");
        let active_session = browser.workspace_store.active_session();
        assert!(
            active_session
                .tabs
                .iter()
                .all(|tab| tab.url != "https://third.example/"),
            "secondary/third windows must not overwrite primary workspace tabs"
        );
    }

    #[test]
    fn private_windows_scope_downloads_documents_preferences_and_shell_data() {
        let mut regular = test_shell_inner();
        regular.sync_with_workspace = true;
        let mut private_tab = test_shell_inner();
        private_tab.private_session_id = Some(2);
        private_tab.snapshot.private_mode = true;
        private_tab.sync_with_workspace = false;
        let mut browser = BrowserState {
            private_session: Some(private::PrivateSession::new(2, UserPreferences::default())),
            next_tab_id: 3,
            next_window_seq: 3,
            workspace_store: WorkspaceStore::default(),
            quick_sites_store: QuickSiteStore::default(),
            pinned_projects: PinnedProjectStore::default(),
            downloads: DownloadStore::default(),
            history: HistoryStore::default(),
            preferences: UserPreferences::default(),
            wallpapers: test_wallpaper_store(),
            shields: ShieldsStore::default(),
            site_permissions: SitePermissionsStore::default(),
            passwords: PasswordVault::load_from_dir(
                &std::env::temp_dir().join("nimble-test-vault-2"),
            ),
            bettermarks: BetterMarksStore::load_from_dir(
                std::env::temp_dir().join("nimble-test-bm-2"),
            ),
            shortcut_recording: false,
            restart_in_progress: false,
            cpu_sampler: CpuSampler::default(),
            windows: [
                (MAIN_WINDOW_LABEL.to_string(), regular),
                ("window-2".to_string(), private_tab),
            ]
            .into(),
        };
        let url = "https://regular.example/";
        browser.history.record_visit(url, "Regular", None, 50_000);
        browser
            .quick_sites_store
            .record_visit(url, "Regular", None, 50_000);
        browser.pinned_projects.pin("localhost:5173", None).unwrap();
        let path = std::env::temp_dir().join(format!(
            "nimble-private-no-write-{}-{}",
            std::process::id(),
            now_epoch_ms()
        ));
        browser
            .update_profile_preferences("window-2", Some(&path), |preferences| {
                preferences.vertical_tabs = true;
            })
            .unwrap();
        let document = Path::new("/tmp/nimble-private-document.pdf");
        let download = |downloads: &mut DownloadStore| {
            downloads.start_download(
                "private.pdf".to_string(),
                "https://private.example/".to_string(),
                Some(document.to_string_lossy().into_owned()),
                None,
            )
        };
        assert!(
            browser
                .edit_downloads(Some(2), Some(&path), download)
                .is_some()
        );
        assert!(
            !path.exists(),
            "private actions wrote regular profile files"
        );
        assert!(browser.can_access_document("window-2", document));
        assert!(!browser.can_access_document(MAIN_WINDOW_LABEL, document));

        // Open Downloads popup on private window and History page on regular window to verify
        // both lazy snapshot gating and strict private/regular data isolation.
        if let Some(priv_inner) = browser.windows.get_mut("window-2") {
            priv_inner.snapshot.active_overlay = Some(ActiveOverlay::Downloads);
        }
        let (private, _) = recompute_window_in_browser(&mut browser, "window-2", url).unwrap();
        assert!(private.private_mode && private.block_third_party_cookies);
        assert!(private.history.is_empty() && private.quick_sites.is_empty());
        assert!(private.pinned_projects.is_empty() && private.workspaces.is_empty());
        assert!(private.active_workspace_id.is_none());
        assert!(private.wallpaper.recent_uploads.is_empty());
        assert_eq!(private.downloads.len(), 1);
        assert!(private.preferences.vertical_tabs);

        if let Some(reg_inner) = browser.windows.get_mut(MAIN_WINDOW_LABEL) {
            let active_id = reg_inner.snapshot.active_tab;
            reg_inner.tab_pages.insert(active_id, ShellPage::History);
        }
        let (regular, _) =
            recompute_window_in_browser(&mut browser, MAIN_WINDOW_LABEL, url).unwrap();
        assert_eq!(regular.history.len(), 1);
        assert!(regular.downloads.is_empty() && !regular.preferences.vertical_tabs);

        browser.private_session = Some(private::PrivateSession::new(3, UserPreferences::default()));
        assert!(browser.edit_downloads(Some(2), None, download).is_none());
        assert!(browser.downloads_for(Some(3)).unwrap().items().is_empty());
    }

    #[test]
    fn propagates_preferences_history_and_zoom_into_shell_snapshots() {
        let mut inner = test_shell_inner();
        let home = "http://127.0.0.1:41234/new-tab";
        let mut ws = WorkspaceStore::default();
        let qs = QuickSiteStore::default();
        let mut pp = PinnedProjectStore::default();
        pp.pin("localhost:5173", Some("Vite Dev")).unwrap();
        let dl = DownloadStore::default();
        let mut hist = HistoryStore::default();
        hist.record_visit("https://example.com/guide", "Guide", None, 50_000);

        let mut prefs = UserPreferences::default();
        prefs
            .apply_update(UserPreferencesUpdate {
                search_provider: Some(SearchProvider::Brave),
                appearance: Some(AppearanceMode::Light),
                startup: Some(StartupPreference::NewTab),
                download_behavior: Some(DownloadBehavior::AutoSave),
                download_dir: None,
                ..Default::default()
            })
            .unwrap();

        let wp = test_wallpaper_store();
        inner.tab_zooms.insert(0, step_zoom(100, ZoomAction::In));
        inner.tab_pages.insert(0, ShellPage::History);
        let shields = ShieldsStore::default();
        let perms = SitePermissionsStore::default();
        recompute_layout_and_visibility(
            &mut inner, &mut ws, &qs, &pp, &dl, &hist, &prefs, &wp, &shields, &perms, home,
        );

        assert_eq!(inner.snapshot.active_zoom_percent, 110);
        assert_eq!(
            inner.snapshot.navigation.search_provider,
            SearchProvider::Brave
        );
        assert_eq!(inner.snapshot.preferences.appearance, AppearanceMode::Light);
        assert_eq!(inner.snapshot.history.len(), 1);
        assert_eq!(inner.snapshot.pinned_projects.len(), 1);
        assert_eq!(inner.snapshot.pinned_projects[0].label, "Vite Dev");
        assert_eq!(inner.snapshot.tabs[0].title, "History");
        assert_eq!(inner.snapshot.tabs[0].url, "nimble://history");

        inner.tab_pages.insert(0, ShellPage::Settings);
        let shields = ShieldsStore::default();
        let perms = SitePermissionsStore::default();
        recompute_layout_and_visibility(
            &mut inner, &mut ws, &qs, &pp, &dl, &hist, &prefs, &wp, &shields, &perms, home,
        );
        assert_eq!(inner.snapshot.tabs[0].title, "Settings");
        assert_eq!(inner.snapshot.tabs[0].url, "nimble://settings");
    }

    #[test]
    fn find_in_page_steps_wrap_and_clear_when_entering_internal_page() {
        assert_eq!(step_find_active_match(0, 0, true), 0);
        assert_eq!(step_find_active_match(0, 4, true), 1);
        assert_eq!(step_find_active_match(0, 4, false), 4);
        assert_eq!(step_find_active_match(1, 4, true), 2);
        assert_eq!(step_find_active_match(4, 4, true), 1);
        assert_eq!(step_find_active_match(1, 4, false), 4);
        assert_eq!(step_find_active_match(3, 4, false), 2);

        let mut inner = test_shell_inner();
        let home = "http://127.0.0.1:41234/new-tab";
        inner.tab_pages.insert(0, ShellPage::Web);
        inner.navigated_tabs.insert(0);
        inner.snapshot.navigation.url = "http://localhost:5173/".to_string();
        test_recompute(&mut inner, home);

        inner.find_requested = true;
        inner.snapshot.find_in_page.query = "nimble".to_string();
        inner.snapshot.find_in_page.match_count = 3;
        inner.snapshot.find_in_page.active_match = 1;
        let open_plan = test_recompute(&mut inner, home);
        assert!(inner.snapshot.find_in_page.visible);
        assert!(open_plan.input_region_changed);
        if cfg!(target_os = "linux") {
            assert_eq!(
                chrome_surface_bounds(&inner.snapshot).height,
                inner.snapshot.viewport.height
            );
        }

        // Switching the active tab to an internal page clears Find in Page automatically.
        inner.tab_pages.insert(0, ShellPage::Settings);
        test_recompute(&mut inner, home);
        assert!(!inner.find_requested);
        assert!(!inner.snapshot.find_in_page.visible);
        assert!(inner.snapshot.find_in_page.query.is_empty());
        assert_eq!(inner.snapshot.find_in_page.match_count, 0);
    }

    #[test]
    fn plans_tab_reloads_for_active_background_sleeping_internal_and_stale_targets() {
        let mut inner = test_shell_inner();
        let home = "http://127.0.0.1:41234/new-tab";

        // Active internal New Tab is a harmless no-op.
        assert_eq!(
            plan_tab_reload(&inner, None).unwrap(),
            ReloadTargetPlan::NoopInternal
        );
        assert_eq!(
            plan_tab_reload(&inner, Some(0)).unwrap(),
            ReloadTargetPlan::NoopInternal
        );

        // Stale / unknown tab ID fails cleanly.
        assert!(plan_tab_reload(&inner, Some(999)).is_err());

        // Add live background web tab (id 1) and sleeping background web tab (id 2).
        inner.snapshot.tabs.push(TabSummary {
            pinned: false,
            muted: false,
            site_muted: false,
            committed_url: None,
            id: 1,
            title: "Live BG".to_string(),
            url: "http://127.0.0.1:5173/app".to_string(),
            page_kind: "web".to_string(),
            favicon_data_url: None,
            is_loading: false,
            is_unloaded: false,
        });
        inner.tab_pages.insert(1, ShellPage::Web);
        inner.navigated_tabs.insert(1);
        let mut bg_nav = new_tab_navigation();
        bg_nav.url = "http://127.0.0.1:5173/app".to_string();
        inner.background_navigation.insert(1, bg_nav);

        inner.snapshot.tabs.push(TabSummary {
            pinned: false,
            muted: false,
            site_muted: false,
            committed_url: None,
            id: 2,
            title: "Sleeping BG".to_string(),
            url: "https://example.com/cached".to_string(),
            page_kind: "web".to_string(),
            favicon_data_url: None,
            is_loading: false,
            is_unloaded: true,
        });
        inner.tab_pages.insert(2, ShellPage::Web);
        inner.pending_restore_urls.insert(
            2,
            Url::parse("https://example.com/cached").expect("valid URL"),
        );
        inner.tab_zooms.insert(2, 125);
        test_recompute(&mut inner, home);

        assert_eq!(
            plan_tab_reload(&inner, Some(1)).unwrap(),
            ReloadTargetPlan::LiveWeb {
                tab_id: 1,
                fallback_url: Some(Url::parse("http://127.0.0.1:5173/app").unwrap()),
            }
        );

        // Sleeping background tab stays in the background (`is_active == false`) and preserves zoom.
        assert_eq!(
            plan_tab_reload(&inner, Some(2)).unwrap(),
            ReloadTargetPlan::WakeSleepingWeb {
                tab_id: 2,
                url: Url::parse("https://example.com/cached").unwrap(),
                bounds: inner.snapshot.content_rect,
                is_active: false,
                saved_zoom_percent: Some(125),
            }
        );

        // Web tab with neither live navigation nor restore URL is rejected instead of faking reload.
        inner.snapshot.tabs.push(TabSummary {
            pinned: false,
            muted: false,
            site_muted: false,
            committed_url: None,
            id: 3,
            title: "Broken Web".to_string(),
            url: String::new(),
            page_kind: "web".to_string(),
            favicon_data_url: None,
            is_loading: false,
            is_unloaded: false,
        });
        inner.tab_pages.insert(3, ShellPage::Web);
        assert!(plan_tab_reload(&inner, Some(3)).is_err());
    }

    #[test]
    fn arbitrates_gtk_escape_priority_and_clears_stale_suggestions_state() {
        // Active QR dialog has topmost Escape priority above find-in-page, overlays, tools, and suggestions.
        assert_eq!(
            decide_escape_action(true, true, Some(ActiveOverlay::Menu), true, true, true),
            EscapeAction::CloseQrDialog
        );
        assert_eq!(
            decide_escape_action(true, false, None, false, false, false),
            EscapeAction::CloseQrDialog
        );

        // First Escape with open suggestions, visible toolbar, no overlay/find, and shell focus
        // propagates to the trusted shell so it closes the popup while keeping draft and focus.
        assert_eq!(
            decide_escape_action(false, false, None, true, true, true),
            EscapeAction::PropagateToFocusedWidget
        );

        // Once suggestions close, the next Escape dismisses the floating toolbar.
        assert_eq!(
            decide_escape_action(false, false, None, true, false, true),
            EscapeAction::DismissOverlayOrTools
        );

        // Stale suggestions_open flag must NOT interfere when focus has moved to content.
        assert_eq!(
            decide_escape_action(false, false, None, true, true, false),
            EscapeAction::DismissOverlayOrTools
        );
        assert_eq!(
            decide_escape_action(false, false, None, false, true, false),
            EscapeAction::PropagateToFocusedWidget
        );

        // Active overlay or Find-in-Page takes precedence over a stale suggestions flag.
        assert_eq!(
            decide_escape_action(false, false, Some(ActiveOverlay::Menu), true, true, true),
            EscapeAction::DismissOverlayOrTools
        );
        assert_eq!(
            decide_escape_action(false, true, None, true, true, true),
            EscapeAction::CloseFindInPage
        );

        // Recomputing layout clears stale suggestions_open whenever tools close or an overlay opens.
        let mut inner = test_shell_inner();
        let home = "http://127.0.0.1:41234/new-tab";
        inner.tools_requested = true;
        inner.suggestions_open = true;
        test_recompute(&mut inner, home);
        assert!(inner.suggestions_open);

        inner.snapshot.active_overlay = Some(ActiveOverlay::Downloads);
        test_recompute(&mut inner, home);
        assert!(!inner.suggestions_open);

        inner.snapshot.active_overlay = None;
        inner.suggestions_open = true;
        inner.tools_requested = false;
        test_recompute(&mut inner, home);
        assert!(!inner.suggestions_open);
    }

    #[test]
    fn qr_dialog_expands_shell_bounds_and_serializes_shared_contract_fields() {
        let mut inner = test_shell_inner();
        let home = "http://127.0.0.1:41234/new-tab";
        inner.navigated_tabs.insert(0);
        inner.tab_pages.insert(0, ShellPage::Web);
        inner.snapshot.navigation.url = "https://example.com/page".to_string();
        test_recompute(&mut inner, home);

        // Idle website tabs keep full-viewport `shell-topbar` (Cairo pass-through on Linux;
        // `BelowContent` behind active content views on Windows/macOS).
        assert_eq!(
            chrome_surface_bounds(&inner.snapshot).height,
            inner.snapshot.viewport.height
        );
        #[cfg(not(target_os = "linux"))]
        assert_eq!(
            platform::webview::compute_non_linux_chrome_mode(
                &inner.snapshot,
                false,
                cfg!(target_os = "windows")
            ),
            platform::webview::NonLinuxChromeMode::BelowContent
        );

        let qr = generate_qr_for_url(&Url::parse("https://example.com/target").unwrap()).unwrap();
        inner.qr_dialog_requested = Some(QrDialogState {
            url: qr.url,
            png_data_url: qr.png_data_url,
            originating_tab_id: 0,
        });
        inner.pending_qr_png = Some(qr.png_bytes);
        let plan = test_recompute(&mut inner, home);
        assert!(plan.input_region_changed);
        assert_eq!(
            chrome_surface_bounds(&inner.snapshot).height,
            inner.snapshot.viewport.height
        );
        #[cfg(not(target_os = "linux"))]
        assert_eq!(
            platform::webview::compute_non_linux_chrome_mode(
                &inner.snapshot,
                false,
                cfg!(target_os = "windows")
            ),
            platform::webview::NonLinuxChromeMode::AboveFullViewport
        );

        // Verify exact camelCase JSON contract for both `wallpaper` and `qrDialog`.
        let serialized = serde_json::to_value(&inner.snapshot).expect("snapshot serializes");
        assert_eq!(serialized["wallpaper"]["mode"], "defaults");
        assert_eq!(serialized["wallpaper"]["defaultsCount"], 10);
        assert!(serialized["wallpaper"]["activeAsset"]["id"].is_string());
        assert_eq!(serialized["wallpaper"]["activeAsset"]["source"], "default");
        assert!(serialized["wallpaper"]["activeAsset"]["label"].is_string());
        assert!(serialized["wallpaper"]["recentUploads"].is_array());
        assert!(serialized["wallpaper"]["selectedCustomId"].is_null());
        assert!(serialized["wallpaper"]["drawGeneration"].is_u64());

        assert_eq!(serialized["qrDialog"]["url"], "https://example.com/target");
        assert!(
            serialized["qrDialog"]["pngDataUrl"]
                .as_str()
                .unwrap()
                .starts_with("data:image/png;base64,")
        );
        assert_eq!(serialized["qrDialog"]["originatingTabId"], 0);

        // Dismissing QR dialog restores pass-through input sync.
        inner.qr_dialog_requested = None;
        let close_plan = test_recompute(&mut inner, home);
        assert!(close_plan.input_region_changed);
        assert!(inner.snapshot.qr_dialog.is_none());
        assert!(inner.pending_qr_png.is_none());
        if cfg!(target_os = "linux") {
            assert_eq!(
                chrome_surface_bounds(&inner.snapshot).height,
                inner.snapshot.viewport.height
            );
        }
    }

    #[test]
    fn inspector_layout_tracks_dock_responsive_forced_detach_and_target_clear() {
        let mut inner = test_shell_inner();
        let home = "http://127.0.0.1:41234/new-tab";
        inner.tab_pages.insert(0, ShellPage::Web);
        inner.navigated_tabs.insert(0);
        inner.snapshot.navigation.url = "http://localhost:5173/".to_string();
        test_recompute(&mut inner, home);

        // Open right-docked inspector with responsive off: controlsRect must remain null.
        inner.inspector_state = Some(InspectorWindowState {
            tab_id: 0,
            docked: true,
            responsive: None,
        });
        let dock_plan = test_recompute(&mut inner, home);
        assert!(dock_plan.content_bounds_changed);
        assert!(dock_plan.input_region_changed);
        assert_eq!(dock_plan.close_inspector_tab, None);
        assert_eq!(dock_plan.detach_inspector_tab, None);
        let insp = inner.snapshot.inspector.as_ref().expect("inspector open");
        assert_eq!(insp.tab_id, 0);
        assert!(insp.docked);
        assert!(insp.dock_rect.is_some());
        assert!(insp.divider_rect.is_some());
        assert_eq!(insp.controls_rect, None);
        assert_eq!(insp.responsive, None);
        if cfg!(target_os = "linux") {
            assert_eq!(
                chrome_surface_bounds(&inner.snapshot).height,
                inner.snapshot.viewport.height
            );
        }

        // Enable responsive Desktop 1440x900: controlsRect appears above stageRect and scrollable=true.
        inner.inspector_state = Some(InspectorWindowState {
            tab_id: 0,
            docked: true,
            responsive: ResponsiveViewport::sanitized(1440.0, 900.0),
        });
        let resp_plan = test_recompute(&mut inner, home);
        assert!(resp_plan.content_bounds_changed);
        assert!(resp_plan.input_region_changed);
        let insp = inner.snapshot.inspector.as_ref().expect("responsive open");
        assert!(insp.controls_rect.is_some());
        assert!(insp.scrollable);
        assert_eq!(
            insp.responsive,
            Some(ResponsiveViewport {
                width: 1440.0,
                height: 900.0
            })
        );

        // Verify exact camelCase wire contract on ShellSnapshot.inspector.
        let serialized = serde_json::to_value(&inner.snapshot).expect("snapshot serializes");
        assert_eq!(serialized["inspector"]["tabId"], 0);
        assert_eq!(serialized["inspector"]["docked"], true);
        assert!(serialized["inspector"]["dockRect"].is_object());
        assert!(serialized["inspector"]["dividerRect"].is_object());
        assert!(serialized["inspector"]["controlsRect"].is_object());
        assert_eq!(serialized["inspector"]["responsive"]["width"], 1440.0);
        assert_eq!(serialized["inspector"]["responsive"]["height"], 900.0);

        // Shrink window below minimum dock + split width: forced detach keeps responsive mode in page area.
        inner.snapshot.viewport = ViewportMetrics {
            width: 640.0,
            height: 420.0,
            scale_factor: 1.0,
        };
        inner.snapshot.tabs.push(TabSummary {
            pinned: false,
            muted: false,
            site_muted: false,
            committed_url: None,
            id: 1,
            title: "Partner".to_string(),
            url: "http://localhost:5174/".to_string(),
            page_kind: "web".to_string(),
            favicon_data_url: None,
            is_loading: false,
            is_unloaded: false,
        });
        inner.tab_pages.insert(1, ShellPage::Web);
        inner.navigated_tabs.insert(1);
        inner.snapshot.split_view = Some(SplitView {
            left: 0,
            right: 1,
            ratio: 0.5,
        });
        let mut ws = WorkspaceStore::default();
        let qs = QuickSiteStore::default();
        let pp = PinnedProjectStore::default();
        let dl = DownloadStore::default();
        let hist = HistoryStore::default();
        let prefs = UserPreferences {
            vertical_tabs: true,
            ..UserPreferences::default()
        };
        let wp = test_wallpaper_store();
        let shields = ShieldsStore::default();
        let perms = SitePermissionsStore::default();
        let narrow_plan = recompute_layout_and_visibility(
            &mut inner, &mut ws, &qs, &pp, &dl, &hist, &prefs, &wp, &shields, &perms, home,
        );
        assert_eq!(narrow_plan.detach_inspector_tab, Some(0));
        let insp = inner
            .snapshot
            .inspector
            .as_ref()
            .expect("detached fallback open");
        assert!(!insp.docked);
        assert_eq!(insp.dock_rect, None);
        assert_eq!(insp.divider_rect, None);
        assert!(insp.controls_rect.is_some());
        assert!(insp.responsive.is_some());

        // Switching target tab clears inspector and responsive mode automatically.
        inner.snapshot.active_tab = 1;
        let switch_plan = recompute_layout_and_visibility(
            &mut inner, &mut ws, &qs, &pp, &dl, &hist, &prefs, &wp, &shields, &perms, home,
        );
        assert_eq!(switch_plan.close_inspector_tab, Some(0));
        assert!(inner.inspector_state.is_none());
        assert!(inner.snapshot.inspector.is_none());
    }

    #[test]
    fn parses_multi_segment_google_translate_payload() {
        let raw = br#"[[["Hello world. ","Kumusta mundo. ",null,null,1],["How are you?","Kumusta ka?",null,null,1]],null,"tl"]"#;
        let (translated, detected) = parse_google_translate_payload(raw).expect("valid payload");
        assert_eq!(translated, "Hello world. How are you?");
        assert_eq!(detected.as_deref(), Some("tl"));
    }

    #[test]
    fn inserts_new_link_tabs_directly_after_active_tab_and_pinned_group() {
        let make = |id: u64, pinned: bool| TabSummary {
            id,
            title: format!("Tab {id}"),
            url: String::new(),
            page_kind: "web".to_string(),
            favicon_data_url: None,
            is_loading: false,
            is_unloaded: false,
            pinned,
            muted: false,
            site_muted: false,
            committed_url: None,
        };
        let tabs = vec![
            make(10, true),
            make(11, true),
            make(12, false),
            make(13, false),
            make(14, false),
        ];

        // Active unpinned tab in the middle -> directly to its right.
        assert_eq!(next_tab_insert_index_after_active(&tabs, 12), 3);
        assert_eq!(next_tab_insert_index_after_active(&tabs, 13), 4);
        // Active tab at end -> appends at the end.
        assert_eq!(next_tab_insert_index_after_active(&tabs, 14), 5);
        // Active pinned tab -> directly after the pinned group so unpinned tabs stay grouped.
        assert_eq!(next_tab_insert_index_after_active(&tabs, 10), 2);
        assert_eq!(next_tab_insert_index_after_active(&tabs, 11), 2);
        // Unknown active tab -> falls back to end.
        assert_eq!(next_tab_insert_index_after_active(&tabs, 999), 5);
    }

    #[test]
    fn private_windows_always_use_dark_appearance() {
        assert_eq!(
            effective_window_appearance(AppearanceMode::Light, true),
            AppearanceMode::Dark
        );
        assert_eq!(
            effective_window_appearance(AppearanceMode::Dark, true),
            AppearanceMode::Dark
        );
        assert_eq!(
            effective_window_appearance(AppearanceMode::Light, false),
            AppearanceMode::Light
        );
        assert_eq!(
            effective_window_appearance(AppearanceMode::Dark, false),
            AppearanceMode::Dark
        );
    }

    #[test]
    fn smooth_pinch_filter_caps_sudden_jumps_and_rejects_release_bounce() {
        let mut filter = SmoothPinchFilter::default();
        filter.begin();

        // Invalid / non-finite values are ignored.
        filter.feed_update(f64::NAN);
        filter.feed_update(-1.0);
        assert_eq!(filter.tick(), None);

        // Sudden 1.0 -> 1.8 spike is smoothly ramped across frames instead of teleporting.
        filter.feed_update(1.8);
        let first = filter.tick().expect("first smoothed tick");
        assert!(
            first > 1.05 && first <= 1.15,
            "first frame capped, got {first}"
        );
        let second = filter.tick().expect("second smoothed tick");
        assert!(second > first && second < 1.8);
        for _ in 0..20 {
            let _ = filter.tick();
        }
        assert!((filter.current_scale() - 1.8).abs() < 0.005);

        // Asymmetric finger-lift reversal right before END is rejected instead of snapping back.
        filter.feed_update(1.72);
        assert_eq!(filter.finish(false), None);
        assert!((filter.current_scale() - 1.8).abs() < 0.005);

        // A quick deliberate pinch flushes to the final scale on END.
        filter.begin();
        filter.feed_update(1.15);
        let _ = filter.tick();
        filter.feed_update(1.30);
        let flushed = filter.finish(false).expect("flushes deliberate target");
        assert!((flushed - 1.30).abs() < 0.001);

        // Cancelled gesture never flushes.
        filter.begin();
        filter.feed_update(1.40);
        assert_eq!(filter.finish(true), None);
    }

    #[test]
    fn docked_browser_layouts_reserve_top_chrome_and_keep_tools_visible() {
        let mut workspace_store = WorkspaceStore::default();
        let quick_sites = QuickSiteStore::default();
        let pinned_projects = PinnedProjectStore::default();
        let downloads = DownloadStore::default();
        let history = HistoryStore::default();
        let wallpapers = test_wallpaper_store();
        let shields = ShieldsStore::default();
        let site_permissions = SitePermissionsStore::default();

        for layout in BrowserLayout::ALL {
            let mut inner = test_shell_inner();
            inner.snapshot.browser_layout = layout;
            let mut prefs = UserPreferences {
                browser_layout: layout,
                ..Default::default()
            };

            let _ = recompute_layout_and_visibility(
                &mut inner,
                &mut workspace_store,
                &quick_sites,
                &pinned_projects,
                &downloads,
                &history,
                &prefs,
                &wallpapers,
                &shields,
                &site_permissions,
                "http://127.0.0.1/new-tab",
            );

            assert_eq!(inner.snapshot.tools_visible, layout.is_docked());
            let expected_y = layout::chrome_top_height(layout, false, 1, false, false);
            assert_eq!(inner.snapshot.content_rect.y, expected_y);
            assert_eq!(inner.snapshot.content_rect.x, 0.0);

            // Opening a second tab expands Centered's shallow tab shelf from 50 -> 82.
            inner.snapshot.tabs.push(inner.snapshot.tabs[0].clone());
            let _ = recompute_layout_and_visibility(
                &mut inner,
                &mut workspace_store,
                &quick_sites,
                &pinned_projects,
                &downloads,
                &history,
                &prefs,
                &wallpapers,
                &shields,
                &site_permissions,
                "http://127.0.0.1/new-tab",
            );
            let expected_y_multi = layout::chrome_top_height(layout, false, 2, false, false);
            assert_eq!(inner.snapshot.content_rect.y, expected_y_multi);
            if layout == BrowserLayout::Centered {
                assert_eq!(expected_y, 50.0);
                assert_eq!(expected_y_multi, 82.0);
            }

            // Enabling vertical tabs keeps docked toolbar height and reserves left rail.
            prefs.vertical_tabs = true;
            let _ = recompute_layout_and_visibility(
                &mut inner,
                &mut workspace_store,
                &quick_sites,
                &pinned_projects,
                &downloads,
                &history,
                &prefs,
                &wallpapers,
                &shields,
                &site_permissions,
                "http://127.0.0.1/new-tab",
            );
            assert!(inner.snapshot.content_rect.x > 0.0);
            assert_eq!(
                inner.snapshot.content_rect.y,
                layout::chrome_top_height(layout, true, 2, false, false)
            );
        }
    }

    #[test]
    fn dismissable_floating_tools_distinguishes_docked_vs_floating_and_fullscreen() {
        let mut inner = test_shell_inner();
        inner.snapshot.browser_layout = BrowserLayout::NimbleFloating;
        inner.snapshot.tools_visible = false;
        assert!(!has_dismissable_floating_tools(&inner.snapshot));
        inner.snapshot.tools_visible = true;
        assert!(has_dismissable_floating_tools(&inner.snapshot));

        // Docked layouts keep tools_visible = true permanently, so Escape must propagate to pages.
        for docked in [
            BrowserLayout::Compact,
            BrowserLayout::Utility,
            BrowserLayout::Workspace,
            BrowserLayout::Centered,
            BrowserLayout::Classic,
        ] {
            inner.snapshot.browser_layout = docked;
            inner.snapshot.fullscreen = false;
            inner.snapshot.app_mode = false;
            inner.snapshot.tools_visible = true;
            assert!(!has_dismissable_floating_tools(&inner.snapshot));
            assert_eq!(
                decide_escape_action(
                    false,
                    false,
                    None,
                    has_dismissable_floating_tools(&inner.snapshot),
                    false,
                    false
                ),
                EscapeAction::PropagateToFocusedWidget
            );

            // In fullscreen or app_mode, floating tools become dismissable again.
            inner.snapshot.fullscreen = true;
            assert!(has_dismissable_floating_tools(&inner.snapshot));
            inner.snapshot.fullscreen = false;
            inner.snapshot.app_mode = true;
            assert!(has_dismissable_floating_tools(&inner.snapshot));
        }
    }

    #[test]
    fn lazy_snapshot_collections_skip_unused_payloads_on_web_tabs() {
        let mut inner = test_shell_inner();
        let home = "http://127.0.0.1:41234/new-tab";
        let mut ws = WorkspaceStore::default();
        let mut qs = QuickSiteStore::default();
        qs.record_visit("https://example.com", "Example", None, 1_000);
        let pp = PinnedProjectStore::default();
        let mut dl = DownloadStore::default();
        dl.start_download(
            "archive.zip".to_string(),
            "https://example.com/archive.zip".to_string(),
            None,
            Some(1024),
        );
        let mut hist = HistoryStore::default();
        hist.record_visit("https://example.com", "Example", None, 1_000);
        let prefs = UserPreferences::default();
        let wp = test_wallpaper_store();
        let shields = ShieldsStore::default();
        let mut perms = SitePermissionsStore::default();
        perms.set_permission(
            "https://example.com",
            SitePermissionKind::Notifications,
            PermissionState::Allow,
            1_000,
        );

        // On an ordinary web tab with no popups/sidebar open, heavy collections stay empty
        // while lightweight download badge scalars remain populated.
        inner.tab_pages.insert(0, ShellPage::Web);
        inner.navigated_tabs.insert(0);
        inner.snapshot.active_overlay = None;
        recompute_layout_and_visibility(
            &mut inner, &mut ws, &qs, &pp, &dl, &hist, &prefs, &wp, &shields, &perms, home,
        );
        assert!(inner.snapshot.history.is_empty());
        assert!(inner.snapshot.downloads.is_empty());
        assert!(inner.snapshot.quick_sites.is_empty());
        assert!(inner.snapshot.site_permissions.is_empty());
        assert!(inner.snapshot.has_active_download);

        // Opening each surface immediately populates only the corresponding collection.
        inner.snapshot.active_overlay = Some(ActiveOverlay::Sidebar);
        recompute_layout_and_visibility(
            &mut inner, &mut ws, &qs, &pp, &dl, &hist, &prefs, &wp, &shields, &perms, home,
        );
        assert_eq!(inner.snapshot.quick_sites.len(), 1);
        assert!(inner.snapshot.history.is_empty());

        inner.snapshot.active_overlay = Some(ActiveOverlay::Downloads);
        recompute_layout_and_visibility(
            &mut inner, &mut ws, &qs, &pp, &dl, &hist, &prefs, &wp, &shields, &perms, home,
        );
        assert_eq!(inner.snapshot.downloads.len(), 1);
        assert!(inner.snapshot.quick_sites.is_empty());

        inner.snapshot.active_overlay = None;
        inner.tab_pages.insert(0, ShellPage::History);
        recompute_layout_and_visibility(
            &mut inner, &mut ws, &qs, &pp, &dl, &hist, &prefs, &wp, &shields, &perms, home,
        );
        assert_eq!(inner.snapshot.history.len(), 1);

        inner.tab_pages.insert(0, ShellPage::Settings);
        recompute_layout_and_visibility(
            &mut inner, &mut ws, &qs, &pp, &dl, &hist, &prefs, &wp, &shields, &perms, home,
        );
        assert_eq!(inner.snapshot.site_permissions.len(), 1);
        assert!(inner.snapshot.history.is_empty());
    }

    #[test]
    fn floating_controls_shortcut_matches_alt_s_on_windows_linux_and_cmd_s_on_macos() {
        // Windows / Linux: Alt+S only
        assert!(is_floating_controls_shortcut_for_os(
            false, false, false, true, false, "s"
        ));
        assert!(is_floating_controls_shortcut_for_os(
            false, false, false, true, false, "S"
        ));
        assert!(!is_floating_controls_shortcut_for_os(
            false, true, false, false, false, "s"
        ));
        assert!(!is_floating_controls_shortcut_for_os(
            false, true, false, true, false, "s"
        ));
        assert!(!is_floating_controls_shortcut_for_os(
            false, false, true, true, false, "s"
        ));
        assert!(!is_floating_controls_shortcut_for_os(
            false, false, false, true, true, "s"
        ));
        assert!(!is_floating_controls_shortcut_for_os(
            false, false, false, false, false, "slash"
        ));

        // macOS: Cmd+S only (mapped to ctrl_held by AppKit monitor)
        assert!(is_floating_controls_shortcut_for_os(
            true, true, false, false, false, "s"
        ));
        assert!(is_floating_controls_shortcut_for_os(
            true, true, false, false, false, "S"
        ));
        assert!(!is_floating_controls_shortcut_for_os(
            true, false, false, true, false, "s"
        ));
        assert!(!is_floating_controls_shortcut_for_os(
            true, true, false, true, false, "s"
        ));
        assert!(!is_floating_controls_shortcut_for_os(
            true, true, true, false, false, "s"
        ));
        assert!(!is_floating_controls_shortcut_for_os(
            true, false, false, false, false, "s"
        ));
    }

    #[test]
    fn topbar_file_drop_passes_through_web_panes_and_accepts_chrome_and_internal_pages() {
        let mut inner = test_shell_inner();
        let home = "http://127.0.0.1:41234/new-tab";
        let mut ws = WorkspaceStore::default();
        let qs = QuickSiteStore::default();
        let pp = PinnedProjectStore::default();
        let dl = DownloadStore::default();
        let hist = HistoryStore::default();
        let mut prefs = UserPreferences::default();
        let wp = test_wallpaper_store();
        let shields = ShieldsStore::default();
        let perms = SitePermissionsStore::default();

        // Internal New Tab page: dropping anywhere opens in Nimble.
        recompute_layout_and_visibility(
            &mut inner, &mut ws, &qs, &pp, &dl, &hist, &prefs, &wp, &shields, &perms, home,
        );
        assert!(tab_drag::should_topbar_accept_file_drop(
            &inner.snapshot,
            500.0,
            400.0
        ));

        // Live webpage (e.g. Gemini chatbox): dropping inside the web pane MUST pass through
        // to the webpage, while dropping on the top tab strip still opens a new tab.
        inner.tab_pages.insert(0, ShellPage::Web);
        inner.navigated_tabs.insert(0);
        inner.snapshot.active_overlay = None;
        recompute_layout_and_visibility(
            &mut inner, &mut ws, &qs, &pp, &dl, &hist, &prefs, &wp, &shields, &perms, home,
        );
        let content = inner.snapshot.content_rect;
        assert!(!tab_drag::should_topbar_accept_file_drop(
            &inner.snapshot,
            content.x + content.width * 0.5,
            content.y + content.height * 0.5
        ));
        assert!(tab_drag::should_topbar_accept_file_drop(
            &inner.snapshot,
            200.0,
            12.0
        ));
        // Outer side/bottom rim pixels beside a live webpage must NEVER steal file drops.
        assert!(!tab_drag::should_topbar_accept_file_drop(
            &inner.snapshot,
            content.x + content.width + 2.0,
            content.y + 120.0
        ));
        assert!(!tab_drag::should_topbar_accept_file_drop(
            &inner.snapshot,
            content.x + 120.0,
            content.y + content.height + 2.0
        ));

        // Vertical tab rail: dropping on the left rail accepts, dropping on web pane passes through.
        prefs.vertical_tabs = true;
        recompute_layout_and_visibility(
            &mut inner, &mut ws, &qs, &pp, &dl, &hist, &prefs, &wp, &shields, &perms, home,
        );
        let v_content = inner.snapshot.content_rect;
        assert!(v_content.x > 100.0);
        assert!(tab_drag::should_topbar_accept_file_drop(
            &inner.snapshot,
            24.0,
            240.0
        ));
        assert!(!tab_drag::should_topbar_accept_file_drop(
            &inner.snapshot,
            v_content.x + 120.0,
            v_content.y + 120.0
        ));

        // Active overlay covers the pane: topbar accepts the drop.
        inner.snapshot.active_overlay = Some(ActiveOverlay::Downloads);
        assert!(tab_drag::should_topbar_accept_file_drop(
            &inner.snapshot,
            v_content.x + 120.0,
            v_content.y + 120.0
        ));

        // Non-finite coordinates are rejected safely.
        assert!(!tab_drag::should_topbar_accept_file_drop(
            &inner.snapshot,
            f64::NAN,
            100.0
        ));
    }

    #[test]
    fn zoom_shortcut_capture_lets_webpages_handle_default_zoom_first() {
        // Live webpage with default zoom shortcut -> let webpage handle first.
        assert!(!should_capture_zoom_shortcut_natively(
            false, false, false, false, false
        ));
        // Internal page -> capture natively.
        assert!(should_capture_zoom_shortcut_natively(
            true, false, false, false, false
        ));
        // PDF viewer -> capture natively.
        assert!(should_capture_zoom_shortcut_natively(
            false, true, false, false, false
        ));
        // Shell chrome focused -> capture natively.
        assert!(should_capture_zoom_shortcut_natively(
            false, false, true, false, false
        ));
        // Web Inspector focused -> capture natively.
        assert!(should_capture_zoom_shortcut_natively(
            false, false, false, true, false
        ));
        // Custom user shortcut -> capture natively.
        assert!(should_capture_zoom_shortcut_natively(
            false, false, false, false, true
        ));
    }

    #[test]
    fn dropped_file_navigation_intercepts_drops_without_looping_new_file_tabs() {
        #[cfg(target_os = "windows")]
        let (img_url, other_img_url, pdf_url) = (
            Url::parse("file:///C:/Users/Test/sample.png").unwrap(),
            Url::parse("file:///C:/Users/Test/other.png").unwrap(),
            Url::parse("file:///C:/Users/Test/doc.pdf").unwrap(),
        );
        #[cfg(not(target_os = "windows"))]
        let (img_url, other_img_url, pdf_url) = (
            Url::parse("file:///tmp/sample.png").unwrap(),
            Url::parse("file:///tmp/other.png").unwrap(),
            Url::parse("file:///tmp/doc.pdf").unwrap(),
        );

        // Freshly opened tab for sample.png (committed_url = None, initial = sample.png) must load!
        assert!(!should_intercept_dropped_file_navigation(
            &img_url,
            Some(&img_url),
            None,
            None
        ));
        // Reloading an already-committed sample.png must load!
        assert!(!should_intercept_dropped_file_navigation(
            &img_url,
            Some(&img_url),
            Some(img_url.as_str()),
            Some(img_url.as_str())
        ));
        // Explicit navigation to sample.png on a reused tab must load!
        assert!(!should_intercept_dropped_file_navigation(
            &img_url,
            None,
            Some("https://example.com/"),
            Some(img_url.as_str())
        ));
        // Dropping sample.png onto a live https webpage MUST be intercepted!
        assert!(should_intercept_dropped_file_navigation(
            &img_url,
            None,
            Some("https://example.com/"),
            Some("https://example.com/")
        ));
        // Dropping a DIFFERENT image onto a file:// tab MUST be intercepted!
        assert!(should_intercept_dropped_file_navigation(
            &other_img_url,
            Some(&img_url),
            Some(img_url.as_str()),
            Some(img_url.as_str())
        ));
        // Any PDF file:// navigation MUST always route to Nimble's built-in PDF viewer!
        assert!(should_intercept_dropped_file_navigation(
            &pdf_url,
            Some(&pdf_url),
            None,
            Some(pdf_url.as_str())
        ));
        // Normal https navigation is never intercepted.
        let https = Url::parse("https://example.com/").unwrap();
        assert!(!should_intercept_dropped_file_navigation(
            &https,
            None,
            Some("https://example.com/"),
            Some("https://example.com/")
        ));
    }

    #[test]
    fn cosmetic_style_js_includes_youtube_rules_for_standard_and_strict() {
        assert!(shields::build_cosmetic_style_js(shields::BlockingLevel::Off).is_empty());
        let std_js = shields::build_cosmetic_style_js(shields::BlockingLevel::Standard);
        assert!(std_js.contains("ytd-ad-slot-renderer"));
        assert!(std_js.contains("#player-ads"));
        let strict_js = shields::build_cosmetic_style_js(shields::BlockingLevel::Strict);
        assert!(strict_js.len() > std_js.len());
    }

    #[test]
    fn shields_first_party_brand_siblings_allow_facebook_qr_login_while_blocking_third_party() {
        let custom = HashSet::new();
        // On facebook.com, Meta's connect.facebook.net SDK must NOT be blocked (required for QR login).
        assert!(shields::is_same_site_or_brand_sibling(
            "connect.facebook.net",
            "www.facebook.com"
        ));
        assert!(
            shields::matched_blocked_domain_for_page(
                "https://connect.facebook.net/en_US/sdk.js",
                Some("www.facebook.com"),
                shields::BlockingLevel::Standard,
                &custom,
            )
            .is_none()
        );
        // On third-party websites, connect.facebook.net MUST still be blocked!
        assert_eq!(
            shields::matched_blocked_domain_for_page(
                "https://connect.facebook.net/en_US/fbevents.js",
                Some("example.com"),
                shields::BlockingLevel::Standard,
                &custom,
            )
            .as_deref(),
            Some("connect.facebook.net")
        );
        // First-party YouTube ad endpoints must still be blocked on youtube.com.
        assert!(
            shields::matched_blocked_domain_for_page(
                "https://www.youtube.com/pagead/viewthroughconversion/123",
                Some("www.youtube.com"),
                shields::BlockingLevel::Standard,
                &custom,
            )
            .is_some()
        );
        // High-volume media CDNs fast-skip cleanly.
        assert!(
            shields::matched_blocked_domain_for_page(
                "https://rr1---sn-example.googlevideo.com/videoplayback?id=123",
                Some("www.youtube.com"),
                shields::BlockingLevel::Standard,
                &custom,
            )
            .is_none()
        );
    }

    #[test]
    fn content_focus_only_dismisses_floating_tools_for_visible_web_tabs() {
        let mut inner = test_shell_inner();
        inner.snapshot.tools_visible = true;
        inner.snapshot.active_tab = 0;
        inner.snapshot.active_page = ShellPage::NewTab;
        // Trailing GotFocus from a background content tab must NEVER dismiss the address bar on NewTab.
        assert!(!should_dismiss_tools_on_content_focus(&inner.snapshot, 0));
        assert!(!should_dismiss_tools_on_content_focus(&inner.snapshot, 99));

        inner.snapshot.active_page = ShellPage::Web;
        // Visible active web tab dismisses floating tools; hidden background tab does not.
        assert!(should_dismiss_tools_on_content_focus(&inner.snapshot, 0));
        assert!(!should_dismiss_tools_on_content_focus(&inner.snapshot, 99));
    }

    #[test]
    fn ctrl_tab_cycles_forward_and_backward_with_wraparound() {
        let make_tab = |id: u64| TabSummary {
            id,
            title: format!("Tab {id}"),
            url: String::new(),
            committed_url: None,
            page_kind: "web".to_string(),
            favicon_data_url: None,
            is_loading: false,
            is_unloaded: false,
            pinned: false,
            muted: false,
            site_muted: false,
        };
        let tabs = vec![make_tab(10), make_tab(20), make_tab(30)];
        assert_eq!(cycle_tab_target_id(&tabs, 10, true), Some(20));
        assert_eq!(cycle_tab_target_id(&tabs, 30, true), Some(10));
        assert_eq!(cycle_tab_target_id(&tabs, 10, false), Some(30));
        assert_eq!(cycle_tab_target_id(&tabs, 20, false), Some(10));
        assert_eq!(cycle_tab_target_id(&tabs[..1], 10, true), None);
        assert!(matches_shortcut_combo(
            "Ctrl+Tab", true, false, false, false, "Tab"
        ));
        assert!(matches_shortcut_combo(
            "Ctrl+Shift+Tab",
            true,
            true,
            false,
            false,
            "ISO_Left_Tab"
        ));
    }

    #[cfg(target_os = "linux")]
    pub(crate) fn run_on_test_gtk_thread<R: Send + 'static>(
        f: impl FnOnce() -> R + Send + 'static,
    ) -> R {
        use std::sync::{OnceLock, mpsc};

        static GTK_TX: OnceLock<mpsc::Sender<Box<dyn FnOnce() + Send>>> = OnceLock::new();
        let tx = GTK_TX.get_or_init(|| {
            let (tx, rx) = mpsc::channel::<Box<dyn FnOnce() + Send>>();
            std::thread::Builder::new()
                .name("nimble-test-gtk".to_string())
                .spawn(move || {
                    for job in rx {
                        job();
                    }
                })
                .expect("spawn test gtk thread");
            tx
        });
        let (done_tx, done_rx) = mpsc::channel();
        tx.send(Box::new(move || {
            let _ = done_tx.send(f());
        }))
        .expect("send job to test gtk thread");
        done_rx.recv().expect("receive result from test gtk thread")
    }

    #[cfg(target_os = "linux")]
    #[test]
    fn linux_content_webview_settings_enable_media_and_mse_features() {
        for host in ["youtube.com", "www.youtube.com", "m.youtube.com"] {
            assert_eq!(
                linux_user_agent_for_url(&format!("https://{host}/watch?v=example")),
                LINUX_SAFARI_USER_AGENT
            );
        }
        assert_eq!(
            linux_user_agent_for_url("https://youtube.com.example.org/"),
            LINUX_CHROME_USER_AGENT
        );
        assert_eq!(
            linux_user_agent_for_url("https://www.facebook.com/messages/t/123"),
            LINUX_CHROME_USER_AGENT
        );
        assert_eq!(
            linux_user_agent_for_url("https://www.messenger.com/t/123"),
            LINUX_CHROME_USER_AGENT
        );
        assert_eq!(
            linux_user_agent_for_url("https://web.telegram.org/k/"),
            LINUX_CHROME_USER_AGENT
        );
        assert_eq!(
            linux_user_agent_for_url("https://accounts.google.com/v3/signin/identifier"),
            LINUX_SAFARI_USER_AGENT
        );
        assert_eq!(
            linux_user_agent_for_url("https://accounts.google.com/gsi/iframe/select"),
            LINUX_CHROME_USER_AGENT
        );
        assert_eq!(
            linux_user_agent_for_url("https://appleid.apple.com/auth/authorize"),
            LINUX_SAFARI_USER_AGENT
        );
        for meeting_url in [
            "https://meet.google.com/abc-defg-hij",
            "https://teams.microsoft.com/v2/",
            "https://teams.live.com/v2/",
            "https://teams.cloud.microsoft/",
            "https://app.zoom.us/wc",
            "https://meet.jit.si/demo",
            "https://web.webex.com/sign-in",
            "https://whereby.com/room",
            "https://app.gather.town/app",
        ] {
            assert_eq!(
                linux_user_agent_for_url(meeting_url),
                MACOS_SAFARI_USER_AGENT,
                "expected macOS Safari WebKit UA for {meeting_url}"
            );
        }
        assert!(is_embedded_helper_iframe_url(
            "https://ogs.google.com/widget/app"
        ));
        assert!(is_embedded_helper_iframe_url(
            "https://accounts.google.com/RotateCookiesPage?origin=https://meet.google.com"
        ));
        assert!(is_embedded_helper_iframe_url(
            "https://teams.public.onecdn.static.microsoft/assets/frame.html"
        ));
        assert!(!is_embedded_helper_iframe_url(
            "https://meet.google.com/new"
        ));
        assert!(!is_embedded_helper_iframe_url(
            "https://teams.microsoft.com/v2/"
        ));

        run_on_test_gtk_thread(|| {
            if gtk::init().is_err() {
                eprintln!("Skipping WebKitGTK content settings test without a display");
                return;
            }
            use webkit2gtk::SettingsExt;

            let settings = webkit2gtk::Settings::new();
            apply_content_webview_settings(&settings);
            assert!(settings.enables_page_cache());
            assert!(settings.enables_smooth_scrolling());
            assert!(settings.enables_media());
            assert!(settings.enables_mediasource());
            assert!(settings.enables_media_capabilities());
            assert!(settings.enables_media_stream());
            assert!(settings.enables_webrtc());
            assert!(settings.enables_encrypted_media());
            assert!(settings.enables_webaudio());
            assert!(settings.is_media_playback_allows_inline());
            assert_eq!(
                settings.user_agent().as_deref(),
                Some(LINUX_CHROME_USER_AGENT)
            );
            assert_eq!(
                enable_webkit_features_by_id(&settings, LINUX_CONTENT_WEBKIT_FEATURES),
                LINUX_CONTENT_WEBKIT_FEATURES.len()
            );
        });
    }

    #[test]
    fn decode_best_icon_image_picks_largest_frame_from_multi_size_ico() {
        use image::codecs::png::PngEncoder;
        use image::{ExtendedColorType, GenericImageView, ImageEncoder};

        let make_png = |dim: u32, rgba: [u8; 4]| -> Vec<u8> {
            let mut buf = Vec::new();
            let pixels = rgba.repeat((dim * dim) as usize);
            PngEncoder::new(&mut buf)
                .write_image(&pixels, dim, dim, ExtendedColorType::Rgba8)
                .expect("encode png");
            buf
        };
        let small = make_png(16, [255, 0, 0, 255]);
        let large = make_png(128, [0, 128, 255, 255]);

        let header_len = 6 + 2 * 16;
        let small_off = header_len as u32;
        let large_off = (header_len + small.len()) as u32;

        let mut ico = Vec::new();
        ico.extend_from_slice(&[0, 0, 1, 0, 2, 0]);
        // Entry 0: 16x16
        ico.extend_from_slice(&[16, 16, 0, 0, 1, 0, 32, 0]);
        ico.extend_from_slice(&(small.len() as u32).to_le_bytes());
        ico.extend_from_slice(&small_off.to_le_bytes());
        // Entry 1: 128x128
        ico.extend_from_slice(&[128, 128, 0, 0, 1, 0, 32, 0]);
        ico.extend_from_slice(&(large.len() as u32).to_le_bytes());
        ico.extend_from_slice(&large_off.to_le_bytes());
        ico.extend_from_slice(&small);
        ico.extend_from_slice(&large);

        let decoded = decode_best_icon_image(&ico).expect("decode multi-size ico");
        assert_eq!(decoded.dimensions(), (128, 128));
        let (data_url, px) = encode_fetched_icon_bytes(&ico).expect("encode ico");
        assert_eq!(px, 128);
        assert_eq!(crate::quick_sites::favicon_pixel_size(&data_url), 128);
    }

    #[test]
    fn download_start_and_finish_reveal_browser_controls_while_allowing_mid_download_dismissal() {
        let home = "https://nimble.local/home";
        let mut inner = test_shell_inner();
        let mut ws = WorkspaceStore::default();
        let qs = QuickSiteStore::default();
        let pp = PinnedProjectStore::default();
        let mut dl = DownloadStore::default();
        let hist = HistoryStore::default();
        let prefs = UserPreferences::default();
        let wp = test_wallpaper_store();
        let shields = ShieldsStore::default();
        let perms = SitePermissionsStore::default();

        inner.tab_pages.insert(0, ShellPage::Web);
        inner.navigated_tabs.insert(0);
        recompute_layout_and_visibility(
            &mut inner, &mut ws, &qs, &pp, &dl, &hist, &prefs, &wp, &shields, &perms, home,
        );
        assert!(!inner.snapshot.tools_visible);

        // 1. Download starts -> browser controls and Downloads popup reveal.
        let id = dl.start_download(
            "report.pdf".to_string(),
            "https://example.com/report.pdf".to_string(),
            None,
            Some(2048),
        );
        reveal_browser_controls_for_download(&mut inner, true);
        recompute_layout_and_visibility(
            &mut inner, &mut ws, &qs, &pp, &dl, &hist, &prefs, &wp, &shields, &perms, home,
        );
        assert!(inner.snapshot.tools_visible);
        assert_eq!(
            inner.snapshot.active_overlay,
            Some(ActiveOverlay::Downloads)
        );

        // 2. User dismisses browser controls mid-download -> stays hidden across progress ticks.
        inner.snapshot.active_overlay = None;
        inner.tools_requested = false;
        dl.update_progress(id, 1024, Some(2048), 0.5);
        recompute_layout_and_visibility(
            &mut inner, &mut ws, &qs, &pp, &dl, &hist, &prefs, &wp, &shields, &perms, home,
        );
        assert!(!inner.snapshot.tools_visible);
        assert!(inner.snapshot.has_active_download);

        // 3. Download completes -> browser controls reveal again.
        assert!(dl.mark_completed(id));
        reveal_browser_controls_for_download(&mut inner, false);
        recompute_layout_and_visibility(
            &mut inner, &mut ws, &qs, &pp, &dl, &hist, &prefs, &wp, &shields, &perms, home,
        );
        assert!(inner.snapshot.tools_visible);
        assert_eq!(
            inner.snapshot.active_overlay,
            Some(ActiveOverlay::Downloads)
        );
        assert!(!inner.snapshot.has_active_download);

        // 4. Completion does not clobber another open overlay, and cancelled downloads never re-open.
        let id2 = dl.start_download(
            "video.mp4".to_string(),
            "https://example.com/video.mp4".to_string(),
            None,
            Some(4096),
        );
        inner.snapshot.active_overlay = Some(ActiveOverlay::Sidebar);
        assert!(dl.mark_completed(id2));
        reveal_browser_controls_for_download(&mut inner, false);
        assert_eq!(inner.snapshot.active_overlay, Some(ActiveOverlay::Sidebar));

        let id3 = dl.start_download(
            "cancel.zip".to_string(),
            "https://example.com/cancel.zip".to_string(),
            None,
            Some(4096),
        );
        inner.snapshot.active_overlay = None;
        inner.tools_requested = false;
        dl.mark_cancelled(id3);
        assert!(!dl.mark_completed(id3));
        recompute_layout_and_visibility(
            &mut inner, &mut ws, &qs, &pp, &dl, &hist, &prefs, &wp, &shields, &perms, home,
        );
        assert!(!inner.snapshot.tools_visible);
    }

    #[cfg(target_os = "linux")]
    #[test]
    fn pooled_tabs_favor_quiet_renderers_with_bounded_skew() {
        assert!(renderer_load(1, false) < renderer_load(1, true));
        assert!(renderer_load(2, false) < renderer_load(1, true));
        assert!(renderer_load(3, false) > renderer_load(1, true));
        assert!(renderer_load(1, true) < renderer_load(2, true));
    }

    #[test]
    fn renderer_reclamation_waits_for_all_peers_and_respects_cooldown() {
        let now = Instant::now();
        assert!(!can_trim_renderer(None, now, true));
        assert!(can_trim_renderer(None, now, false));
        assert!(!can_trim_renderer(
            Some(now),
            now + Duration::from_secs(59),
            false
        ));
        assert!(can_trim_renderer(
            Some(now),
            now + Duration::from_secs(60),
            false
        ));
        assert!(!can_trim_renderer(
            Some(now),
            now + Duration::from_secs(60),
            true
        ));
    }

    #[test]
    fn offscreen_reclamation_requires_every_browser_window_to_be_offscreen() {
        assert!(!all_windows_offscreen(&[]));
        assert!(all_windows_offscreen(&[true]));
        assert!(all_windows_offscreen(&[true, true]));
        assert!(!all_windows_offscreen(&[true, false]));
        assert!(!all_windows_offscreen(&[false]));
    }

    #[test]
    fn linux_web_process_pool_and_memory_pressure_scale_with_ram() {
        assert_eq!(linux_web_process_pool_limit(4 * 1024), 2);
        assert_eq!(linux_web_process_pool_limit(8 * 1024), 2);
        assert_eq!(linux_web_process_pool_limit(16 * 1024), 3);
        assert_eq!(linux_web_process_pool_limit(32 * 1024), 4);

        let (lim8, cons8, strict8, poll8) = web_process_memory_pressure_budget(8 * 1024);
        assert_eq!(lim8, 448);
        assert!(cons8 > 0.0 && cons8 < strict8 && strict8 < 1.0);
        assert!(poll8 > 0.0 && poll8 <= 10.0);

        let (lim16, cons16, strict16, _) = web_process_memory_pressure_budget(16 * 1024);
        assert_eq!(lim16, 1024);
        assert!(cons16 > 0.0 && cons16 < strict16 && strict16 < 1.0);

        assert_eq!(network_memory_pressure_limit_mib(8 * 1024), 128);
        assert_eq!(network_memory_pressure_limit_mib(16 * 1024), 192);
    }

    #[cfg(target_os = "linux")]
    #[test]
    fn linux_webrtc_compat_script_covers_meet_sdp_ice_and_device_recovery() {
        let src = NIMBLE_WEBRTC_COMPAT_SCRIPT_SOURCE;
        assert!(src.contains("a=ssrc-group:FID "));
        assert!(src.contains("NBL1/"));
        assert!(src.contains("a=ice-ufrag:"));
        assert!(src.contains("a=ice-pwd:"));
        assert!(src.contains("ssltcp"));
        assert!(src.contains("currentRemoteDescription"));
        assert!(src.contains("enumerateDevices"));
        assert!(!LINUX_CONTENT_WEBKIT_FEATURES.contains(&"MediaStreamTrackProcessing"));
    }
}
