use serde::{Deserialize, Serialize};

use crate::preferences::BrowserLayout;

pub const INITIAL_WINDOW_WIDTH: f64 = 1280.0;
pub const INITIAL_WINDOW_HEIGHT: f64 = 800.0;
pub const MIN_WINDOW_WIDTH: f64 = 640.0;
pub const MIN_WINDOW_HEIGHT: f64 = 420.0;

// The tab strip is 38 logical pixels tall, followed by a 10 pixel tray edge.
// Opening the floating controls only grows the chrome surface.
pub const PAGE_TOP: f64 = 48.0;
pub const DOCKED_SINGLE_ROW_HEIGHT: f64 = 48.0;
pub const DOCKED_TWO_ROW_HEIGHT: f64 = 86.0;
pub const CLASSIC_TWO_ROW_HEIGHT: f64 = 94.0;
pub const CENTERED_SINGLE_TAB_HEIGHT: f64 = 50.0;
pub const CENTERED_MULTI_TAB_HEIGHT: f64 = 82.0;
// Keep the native input and backdrop bounds aligned with the toolbar sizes in styles.css.
const TOOLBAR_TOP: f64 = 66.0;
const TOOLBAR_BUTTON_SIZE: f64 = 46.0;
const TOOLBAR_HOVER_PAD: f64 = 12.0;
const TOOLBAR_MAX_WIDTH: f64 = 1264.0;
const TOOLBAR_GUTTER: f64 = 24.0;
const FLOATING_CHROME_HEIGHT: f64 = 132.0;
pub const PANEL_TOP: f64 = 136.0;
const PANEL_PADDING: f64 = 22.0;

pub fn chrome_top_height(
    layout: BrowserLayout,
    vertical_tabs: bool,
    tab_count: usize,
    fullscreen: bool,
    app_mode: bool,
) -> f64 {
    if fullscreen {
        return 0.0;
    }
    if app_mode {
        return PAGE_TOP;
    }
    match layout {
        BrowserLayout::NimbleFloating => PAGE_TOP,
        BrowserLayout::Compact => DOCKED_SINGLE_ROW_HEIGHT,
        BrowserLayout::Utility | BrowserLayout::Workspace => {
            if vertical_tabs {
                DOCKED_SINGLE_ROW_HEIGHT
            } else {
                DOCKED_TWO_ROW_HEIGHT
            }
        }
        BrowserLayout::Classic => {
            if vertical_tabs {
                DOCKED_SINGLE_ROW_HEIGHT
            } else {
                CLASSIC_TWO_ROW_HEIGHT
            }
        }
        BrowserLayout::Centered => {
            if vertical_tabs || tab_count <= 1 {
                CENTERED_SINGLE_TAB_HEIGHT
            } else {
                CENTERED_MULTI_TAB_HEIGHT
            }
        }
    }
}

pub fn panel_top_for_layout(
    layout: BrowserLayout,
    vertical_tabs: bool,
    tab_count: usize,
    fullscreen: bool,
    app_mode: bool,
) -> f64 {
    if !layout.is_docked() || app_mode {
        return if fullscreen {
            (PANEL_TOP - PAGE_TOP).max(8.0)
        } else {
            PANEL_TOP
        };
    }
    if fullscreen {
        return DOCKED_SINGLE_ROW_HEIGHT + 12.0;
    }
    chrome_top_height(layout, vertical_tabs, tab_count, false, false) + 12.0
}

/// Shared overlay coordinator across the left drawer and anchored toolbar popups.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum ActiveOverlay {
    Sidebar,
    SiteInfo,
    Shields,
    Downloads,
    Extensions,
    Menu,
}

impl ActiveOverlay {
    pub fn is_toolbar_popup(self) -> bool {
        matches!(
            self,
            Self::SiteInfo | Self::Shields | Self::Downloads | Self::Extensions | Self::Menu
        )
    }

    pub fn trigger_focus_target(self) -> &'static str {
        match self {
            Self::Sidebar => "sidebar-toggle",
            Self::SiteInfo => "site-info-btn",
            Self::Shields => "shields-btn",
            Self::Downloads => "downloads-btn",
            Self::Extensions => "extensions-btn",
            Self::Menu => "menu-btn",
        }
    }
}

pub fn toggle_overlay(
    current: Option<ActiveOverlay>,
    requested: ActiveOverlay,
) -> Option<ActiveOverlay> {
    if current == Some(requested) {
        None
    } else {
        Some(requested)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct LogicalRect {
    pub x: f64,
    pub y: f64,
    pub width: f64,
    pub height: f64,
}

#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct ViewportMetrics {
    pub width: f64,
    pub height: f64,
    pub scale_factor: f64,
}

pub fn physical_to_logical(width: u32, height: u32, scale_factor: f64) -> ViewportMetrics {
    let safe_scale = if scale_factor.is_finite() && scale_factor > 0.0 {
        scale_factor
    } else {
        1.0
    };
    ViewportMetrics {
        width: (width as f64 / safe_scale).max(1.0),
        height: (height as f64 / safe_scale).max(1.0),
        scale_factor: safe_scale,
    }
}

#[cfg(test)]
pub fn compute_topbar_rect(
    viewport_width: f64,
    viewport_height: f64,
    tools_visible: bool,
) -> LogicalRect {
    compute_topbar_rect_for_layout(
        viewport_width,
        viewport_height,
        BrowserLayout::NimbleFloating,
        false,
        1,
        tools_visible,
        false,
    )
}

pub fn compute_topbar_rect_for_layout(
    viewport_width: f64,
    viewport_height: f64,
    layout: BrowserLayout,
    vertical_tabs: bool,
    tab_count: usize,
    tools_visible: bool,
    app_mode: bool,
) -> LogicalRect {
    let desired_height = if !layout.is_docked() || app_mode {
        if tools_visible {
            FLOATING_CHROME_HEIGHT
        } else {
            PAGE_TOP
        }
    } else {
        chrome_top_height(layout, vertical_tabs, tab_count, false, false)
    };
    LogicalRect {
        x: 0.0,
        y: 0.0,
        width: viewport_width.round().max(1.0),
        height: desired_height.min((viewport_height.round() - 1.0).max(1.0)),
    }
}

pub fn compute_content_rect(viewport_width: f64, viewport_height: f64) -> LogicalRect {
    compute_content_rect_with_top(viewport_width, viewport_height, PAGE_TOP)
}

pub fn compute_content_rect_with_top(
    viewport_width: f64,
    viewport_height: f64,
    chrome_top: f64,
) -> LogicalRect {
    let top = chrome_top.min((viewport_height.round() - 1.0).max(0.0));
    LogicalRect {
        x: 0.0,
        y: top,
        width: viewport_width.round().max(1.0),
        height: (viewport_height.round() - top).max(1.0),
    }
}

pub fn compute_toolbar_input_rect(viewport_width: f64) -> LogicalRect {
    let viewport_width = viewport_width.round().max(1.0);
    let width = TOOLBAR_MAX_WIDTH.min((viewport_width - TOOLBAR_GUTTER * 2.0).max(1.0));
    LogicalRect {
        x: ((viewport_width - width) / 2.0 - TOOLBAR_HOVER_PAD).max(0.0),
        y: TOOLBAR_TOP - TOOLBAR_HOVER_PAD,
        width: (width + TOOLBAR_HOVER_PAD * 2.0).min(viewport_width),
        height: TOOLBAR_BUTTON_SIZE + TOOLBAR_HOVER_PAD * 2.0,
    }
}

pub fn compute_sidebar_rect(viewport_width: f64, viewport_height: f64) -> LogicalRect {
    let toolbar = compute_toolbar_input_rect(viewport_width);
    let sidebar_button_center = toolbar.x + TOOLBAR_HOVER_PAD + TOOLBAR_BUTTON_SIZE / 2.0;
    anchored_panel_rect(
        viewport_width,
        viewport_height,
        252.0,
        600.0,
        sidebar_button_center,
    )
}

pub fn compute_popup_rect(
    viewport_width: f64,
    viewport_height: f64,
    overlay: ActiveOverlay,
) -> LogicalRect {
    let viewport_width = viewport_width.round().max(1.0);
    let toolbar = compute_toolbar_input_rect(viewport_width);
    let toolbar_right = toolbar.x + toolbar.width - TOOLBAR_HOVER_PAD;
    let compact = viewport_width <= 760.0;
    let gap = if compact { 6.0 } else { 8.0 };
    let extensions_width = TOOLBAR_BUTTON_SIZE;
    let extensions_right = toolbar_right - TOOLBAR_BUTTON_SIZE - gap;
    let (panel_width, panel_height, anchor_x) = match overlay {
        ActiveOverlay::SiteInfo => {
            let omnibox_left = toolbar.x + TOOLBAR_HOVER_PAD + if compact { 148.0 } else { 196.0 };
            let width = 404.0;
            (width, 640.0, omnibox_left + width / 2.0)
        }
        // The one-pixel divider sits between Downloads and Extensions, with a gap on each side.
        ActiveOverlay::Shields => {
            let downloads_left =
                extensions_right - extensions_width - gap * 2.0 - 1.0 - TOOLBAR_BUTTON_SIZE;
            (336.0, 440.0, (downloads_left - gap - 22.0).max(0.0))
        }
        ActiveOverlay::Downloads => (
            338.0,
            410.0,
            extensions_right - extensions_width - gap * 2.0 - 1.0 - TOOLBAR_BUTTON_SIZE / 2.0,
        ),
        ActiveOverlay::Extensions => (292.0, 220.0, extensions_right - extensions_width / 2.0),
        ActiveOverlay::Menu => (324.0, 648.0, toolbar_right - TOOLBAR_BUTTON_SIZE / 2.0),
        ActiveOverlay::Sidebar => return compute_sidebar_rect(viewport_width, viewport_height),
    };
    anchored_panel_rect(
        viewport_width,
        viewport_height,
        panel_width,
        panel_height,
        anchor_x,
    )
}

fn anchored_panel_rect(
    viewport_width: f64,
    viewport_height: f64,
    panel_width: f64,
    panel_height: f64,
    anchor_x: f64,
) -> LogicalRect {
    let viewport_width = viewport_width.round().max(1.0);
    let width = (panel_width + PANEL_PADDING * 2.0).min(viewport_width);
    let x = (anchor_x - width / 2.0).clamp(0.0, viewport_width - width);
    overlay_rect(
        viewport_width,
        viewport_height,
        width,
        panel_height + PANEL_PADDING * 2.0,
        x,
    )
}

fn overlay_rect(
    viewport_width: f64,
    viewport_height: f64,
    width: f64,
    height: f64,
    x: f64,
) -> LogicalRect {
    // The transparent padding keeps the panel shadow within the native webview.
    let y = (PANEL_TOP - PANEL_PADDING)
        .min((viewport_height - 1.0).max(0.0))
        .round();
    LogicalRect {
        x: x.round(),
        y,
        width: width.min((viewport_width - x).max(1.0)).round(),
        height: height.min((viewport_height - y).max(1.0)).round(),
    }
}

/// Interactive area of a floating panel, excluding its transparent shadow padding.
pub fn compute_panel_input_rect(surface: LogicalRect) -> LogicalRect {
    LogicalRect {
        x: PANEL_PADDING,
        y: PANEL_PADDING,
        width: (surface.width - PANEL_PADDING * 2.0).max(0.0),
        height: (surface.height - PANEL_PADDING * 2.0).max(0.0),
    }
}

/// Floating Find-in-Page bar anchored to the top-right just below the tab bar / chrome.
#[cfg(test)]
pub fn compute_find_bar_rect(viewport_width: f64) -> LogicalRect {
    compute_find_bar_rect_with_top(viewport_width, PAGE_TOP)
}

pub fn compute_find_bar_rect_with_top(viewport_width: f64, chrome_top: f64) -> LogicalRect {
    let viewport_width = viewport_width.round().max(1.0);
    let width = 348.0_f64.min((viewport_width - 24.0).max(200.0));
    let x = (viewport_width - width - 16.0).max(8.0);
    LogicalRect {
        x: x.round(),
        y: (chrome_top + 10.0).round(),
        width: width.round(),
        height: 46.0,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn overlay_coordinator_replaces_different_overlay_and_toggles_same_off() {
        let s1 = toggle_overlay(None, ActiveOverlay::Downloads);
        assert_eq!(s1, Some(ActiveOverlay::Downloads));

        let s2 = toggle_overlay(s1, ActiveOverlay::Extensions);
        assert_eq!(s2, Some(ActiveOverlay::Extensions));

        let s3 = toggle_overlay(s2, ActiveOverlay::Menu);
        assert_eq!(s3, Some(ActiveOverlay::Menu));

        let s4 = toggle_overlay(s3, ActiveOverlay::Menu);
        assert_eq!(s4, None);

        assert_eq!(
            ActiveOverlay::Sidebar.trigger_focus_target(),
            "sidebar-toggle"
        );
        assert_eq!(
            ActiveOverlay::Downloads.trigger_focus_target(),
            "downloads-btn"
        );
        assert_eq!(
            ActiveOverlay::Extensions.trigger_focus_target(),
            "extensions-btn"
        );
        assert_eq!(ActiveOverlay::Menu.trigger_focus_target(), "menu-btn");
    }

    #[test]
    fn anchors_toolbar_popups_within_viewport_bounds() {
        let dl = compute_popup_rect(1920.0, 1080.0, ActiveOverlay::Downloads);
        let ext = compute_popup_rect(1920.0, 1080.0, ActiveOverlay::Extensions);
        let menu = compute_popup_rect(1920.0, 1080.0, ActiveOverlay::Menu);

        assert_eq!(dl.x + dl.width / 2.0, 1452.0);
        assert_eq!(ext.x + ext.width / 2.0, 1515.0);
        assert_eq!(menu.x + menu.width / 2.0, 1569.0);
        assert_eq!(menu.y + PANEL_PADDING, PANEL_TOP);
        let sidebar = compute_sidebar_rect(1920.0, 1080.0);
        assert_eq!(sidebar.x + sidebar.width / 2.0, 351.0);
        assert_eq!(sidebar.y, menu.y);
        assert_eq!(compute_sidebar_rect(640.0, 420.0).x, 0.0);

        let narrow_dl = compute_popup_rect(640.0, 420.0, ActiveOverlay::Downloads);
        assert_eq!(narrow_dl.x + narrow_dl.width, 640.0);
        assert_eq!(narrow_dl.y + narrow_dl.height, 420.0);
        let narrow_menu = compute_popup_rect(640.0, 420.0, ActiveOverlay::Menu);
        assert_eq!(narrow_menu.x + narrow_menu.width, 640.0);
    }

    #[test]
    fn floats_controls_above_an_unchanged_edge_to_edge_viewport() {
        for (width, height) in [(1440.0, 810.0), (640.0, 420.0), (1003.2, 687.1)] {
            let page = compute_content_rect(width, height);
            let hidden = compute_topbar_rect(width, height, false);
            let revealed = compute_topbar_rect(width, height, true);
            assert_eq!(page.x, 0.0);
            assert_eq!(page.width, width.round());
            assert_eq!(page.y + page.height, height.round());
            assert_eq!(hidden.height, page.y);
            assert!(revealed.height > page.y);
        }
    }

    #[test]
    fn converts_hidpi_physical_pixels_to_logical_metrics() {
        let metrics = physical_to_logical(2560, 1600, 2.0);
        assert_eq!(metrics.width, 1280.0);
        assert_eq!(metrics.height, 800.0);
        assert_eq!(metrics.scale_factor, 2.0);
    }

    #[test]
    fn overlay_input_rects_exclude_shadow_padding_overlapping_toolbar() {
        let sidebar = compute_sidebar_rect(1280.0, 800.0);
        let sidebar_hit = compute_panel_input_rect(sidebar);
        let toolbar = compute_toolbar_input_rect(1280.0);
        assert!(toolbar.y + toolbar.height < PANEL_TOP);
        assert_eq!(sidebar.y + sidebar_hit.y, PANEL_TOP);
        assert!(sidebar_hit.width > 0.0 && sidebar_hit.height > 0.0);

        for kind in [
            ActiveOverlay::SiteInfo,
            ActiveOverlay::Shields,
            ActiveOverlay::Downloads,
            ActiveOverlay::Extensions,
            ActiveOverlay::Menu,
        ] {
            let popup = compute_popup_rect(1280.0, 800.0, kind);
            let popup_hit = compute_panel_input_rect(popup);
            assert_eq!(popup.y + popup_hit.y, PANEL_TOP);
            assert!(popup_hit.width > 0.0 && popup_hit.height > 0.0);
        }

        let find_wide = compute_find_bar_rect(1280.0);
        assert_eq!(find_wide.y, PAGE_TOP + 10.0);
        assert!(find_wide.x + find_wide.width <= 1280.0);
        let find_narrow = compute_find_bar_rect(640.0);
        assert!(find_narrow.x >= 8.0);
        assert!(find_narrow.x + find_narrow.width <= 640.0);
    }

    #[test]
    fn computes_chrome_and_content_heights_for_all_six_browser_layouts() {
        assert_eq!(
            chrome_top_height(BrowserLayout::NimbleFloating, false, 1, false, false),
            48.0
        );
        assert_eq!(
            chrome_top_height(BrowserLayout::Compact, false, 4, false, false),
            48.0
        );
        assert_eq!(
            chrome_top_height(BrowserLayout::Compact, true, 4, false, false),
            48.0
        );
        for two_row in [BrowserLayout::Utility, BrowserLayout::Workspace] {
            assert_eq!(chrome_top_height(two_row, false, 1, false, false), 86.0);
            assert_eq!(chrome_top_height(two_row, true, 3, false, false), 48.0);
        }
        assert_eq!(
            chrome_top_height(BrowserLayout::Classic, false, 1, false, false),
            94.0
        );
        assert_eq!(
            chrome_top_height(BrowserLayout::Classic, true, 3, false, false),
            48.0
        );
        // Centered collapses its shallow tab shelf for 1 tab or vertical tabs, and expands for 2+ horizontal tabs.
        assert_eq!(
            chrome_top_height(BrowserLayout::Centered, false, 1, false, false),
            50.0
        );
        assert_eq!(
            chrome_top_height(BrowserLayout::Centered, false, 2, false, false),
            82.0
        );
        assert_eq!(
            chrome_top_height(BrowserLayout::Centered, true, 5, false, false),
            50.0
        );

        // Fullscreen always collapses chrome to 0 across all six layouts.
        for layout in BrowserLayout::ALL {
            assert_eq!(chrome_top_height(layout, false, 3, true, false), 0.0);
            assert_eq!(chrome_top_height(layout, true, 3, true, false), 0.0);
            // Minimum window size always leaves usable content height.
            let top = chrome_top_height(layout, false, 3, false, false);
            let content = compute_content_rect_with_top(MIN_WINDOW_WIDTH, MIN_WINDOW_HEIGHT, top);
            assert_eq!(content.y, top);
            assert!(content.height >= MIN_WINDOW_HEIGHT - 96.0);
        }
    }
}
