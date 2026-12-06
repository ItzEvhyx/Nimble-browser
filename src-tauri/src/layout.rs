use serde::{Deserialize, Serialize};

pub const INITIAL_WINDOW_WIDTH: f64 = 1280.0;
pub const INITIAL_WINDOW_HEIGHT: f64 = 800.0;
pub const MIN_WINDOW_WIDTH: f64 = 640.0;
pub const MIN_WINDOW_HEIGHT: f64 = 420.0;

// The tab strip is 38 logical pixels tall, followed by a 10 pixel tray edge.
// Opening the floating controls only grows the chrome surface.
pub const PAGE_TOP: f64 = 48.0;
const FLOATING_CHROME_HEIGHT: f64 = 108.0;
const PANEL_TOP: f64 = 96.0;
const PANEL_PADDING: f64 = 22.0;
const SIDEBAR_LEFT_PADDING: f64 = 27.0;

/// Shared overlay coordinator across the left drawer and anchored toolbar popups.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum ActiveOverlay {
    Sidebar,
    Downloads,
    Extensions,
    Menu,
}

impl ActiveOverlay {
    pub fn is_toolbar_popup(self) -> bool {
        matches!(self, Self::Downloads | Self::Extensions | Self::Menu)
    }

    pub fn trigger_focus_target(self) -> &'static str {
        match self {
            Self::Sidebar => "sidebar-toggle",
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

pub fn compute_topbar_rect(
    viewport_width: f64,
    viewport_height: f64,
    tools_visible: bool,
) -> LogicalRect {
    let desired_height = if tools_visible {
        FLOATING_CHROME_HEIGHT
    } else {
        PAGE_TOP
    };
    LogicalRect {
        x: 0.0,
        y: 0.0,
        width: viewport_width.round().max(1.0),
        height: desired_height.min((viewport_height.round() - 1.0).max(1.0)),
    }
}

pub fn compute_content_rect(viewport_width: f64, viewport_height: f64) -> LogicalRect {
    let top = PAGE_TOP.min((viewport_height.round() - 1.0).max(0.0));
    LogicalRect {
        x: 0.0,
        y: top,
        width: viewport_width.round().max(1.0),
        height: (viewport_height.round() - top).max(1.0),
    }
}

pub fn compute_sidebar_rect(viewport_width: f64, viewport_height: f64) -> LogicalRect {
    overlay_rect(
        viewport_width,
        viewport_height,
        218.0 + PANEL_PADDING * 2.0,
        172.0,
        0.0,
    )
}

pub fn compute_popup_rect(
    viewport_width: f64,
    viewport_height: f64,
    overlay: ActiveOverlay,
) -> LogicalRect {
    let (width, height, right) = match overlay {
        ActiveOverlay::Downloads => (356.0, 344.0, 136.0),
        ActiveOverlay::Extensions => (304.0, 214.0, 52.0),
        ActiveOverlay::Menu => (220.0, 224.0, 0.0),
        ActiveOverlay::Sidebar => return compute_sidebar_rect(viewport_width, viewport_height),
    };
    overlay_rect(
        viewport_width,
        viewport_height,
        width,
        height,
        (viewport_width - right - width).max(0.0),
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

/// Interactive input area inside `shell-sidebar` (excludes transparent shadow padding
/// so the upper shadow cushion never intercepts clicks on the floating toolbar).
pub fn compute_sidebar_input_rect(surface: LogicalRect) -> LogicalRect {
    LogicalRect {
        x: SIDEBAR_LEFT_PADDING,
        y: PANEL_PADDING,
        width: (surface.width - SIDEBAR_LEFT_PADDING - PANEL_PADDING).max(0.0),
        height: (surface.height - PANEL_PADDING * 2.0).max(0.0),
    }
}

/// Interactive input area inside `shell-popup` (excludes transparent shadow padding
/// so the upper shadow cushion never intercepts clicks on toolbar triggers or the page).
pub fn compute_popup_input_rect(surface: LogicalRect) -> LogicalRect {
    LogicalRect {
        x: PANEL_PADDING,
        y: PANEL_PADDING,
        width: (surface.width - PANEL_PADDING * 2.0).max(0.0),
        height: (surface.height - PANEL_PADDING * 2.0).max(0.0),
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
        let dl = compute_popup_rect(1280.0, 800.0, ActiveOverlay::Downloads);
        let ext = compute_popup_rect(1280.0, 800.0, ActiveOverlay::Extensions);
        let menu = compute_popup_rect(1280.0, 800.0, ActiveOverlay::Menu);

        assert!(dl.x < ext.x);
        assert!(ext.x < menu.x);
        assert_eq!(menu.x + menu.width, 1280.0);
        assert_eq!(menu.y + PANEL_PADDING, PANEL_TOP);
        assert_eq!(compute_sidebar_rect(1280.0, 800.0).y, menu.y);

        let narrow_dl = compute_popup_rect(340.0, 420.0, ActiveOverlay::Downloads);
        assert!(narrow_dl.x >= 0.0);
        assert!(narrow_dl.x + narrow_dl.width <= 340.0);
        assert!(narrow_dl.y + narrow_dl.height <= 420.0);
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
        let sidebar_hit = compute_sidebar_input_rect(sidebar);
        // Floating top-row ends at y = 94; interactive card starts at y = PANEL_TOP (100).
        assert_eq!(sidebar.y + sidebar_hit.y, PANEL_TOP);
        assert!(sidebar_hit.width > 0.0 && sidebar_hit.height > 0.0);

        for kind in [
            ActiveOverlay::Downloads,
            ActiveOverlay::Extensions,
            ActiveOverlay::Menu,
        ] {
            let popup = compute_popup_rect(1280.0, 800.0, kind);
            let popup_hit = compute_popup_input_rect(popup);
            assert_eq!(popup.y + popup_hit.y, PANEL_TOP);
            assert!(popup_hit.width > 0.0 && popup_hit.height > 0.0);
        }
    }
}
