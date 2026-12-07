use serde::{Deserialize, Serialize};

use crate::layout::LogicalRect;
use crate::tab_layout::SplitView;

pub const DEFAULT_INSPECTOR_DOCK_WIDTH: u32 = 420;
pub const MIN_INSPECTOR_DOCK_WIDTH: f64 = 260.0;
pub const MAX_INSPECTOR_DOCK_WIDTH: f64 = 960.0;
pub const INSPECTOR_DIVIDER_WIDTH: f64 = 8.0;
pub const MIN_PAGE_WIDTH_WITH_DOCK: f64 = 320.0;
/// Two 180px split panes plus the 8px split gutter (matches `tab_layout.rs`).
pub const MIN_SPLIT_AREA_WITH_DOCK: f64 = 368.0;

pub const RESPONSIVE_CONTROLS_HEIGHT: f64 = 40.0;
pub const MIN_RESPONSIVE_DIM: f64 = 160.0;
pub const MAX_RESPONSIVE_DIM: f64 = 4096.0;

pub const DEFAULT_RESPONSIVE_VIEWPORT: ResponsiveViewport = ResponsiveViewport {
    width: 390.0,
    height: 844.0,
};

#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ResponsiveViewport {
    pub width: f64,
    pub height: f64,
}

impl ResponsiveViewport {
    pub fn sanitized(width: f64, height: f64) -> Option<Self> {
        if !width.is_finite() || !height.is_finite() || width <= 0.0 || height <= 0.0 {
            return None;
        }
        Some(Self {
            width: width.round().clamp(MIN_RESPONSIVE_DIM, MAX_RESPONSIVE_DIM),
            height: height.round().clamp(MIN_RESPONSIVE_DIM, MAX_RESPONSIVE_DIM),
        })
    }

    pub fn rotated(self) -> Self {
        Self {
            width: self.height,
            height: self.width,
        }
    }
}

#[derive(Debug, Clone, Copy, Deserialize, PartialEq)]
#[serde(tag = "kind", rename_all = "kebab-case")]
pub enum InspectorAction {
    Toggle,
    Close,
    ResizeDock { width: f64 },
    ToggleResponsive,
    SetViewport { width: f64, height: f64 },
    Rotate,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct InspectorSnapshot {
    pub tab_id: u64,
    pub docked: bool,
    pub dock_rect: Option<LogicalRect>,
    pub divider_rect: Option<LogicalRect>,
    pub controls_rect: Option<LogicalRect>,
    pub responsive: Option<ResponsiveViewport>,
    pub stage_rect: LogicalRect,
    pub scrollable: bool,
    pub can_dock: bool,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct InspectorWindowState {
    pub tab_id: u64,
    pub docked: bool,
    pub responsive: Option<ResponsiveViewport>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct InspectorLayout {
    pub content_rect: LogicalRect,
    pub snapshot: InspectorSnapshot,
    pub forced_detach: bool,
}

pub fn clamp_preferred_dock_width(width: f64) -> u32 {
    if !width.is_finite() {
        return DEFAULT_INSPECTOR_DOCK_WIDTH;
    }
    width
        .round()
        .clamp(MIN_INSPECTOR_DOCK_WIDTH, MAX_INSPECTOR_DOCK_WIDTH) as u32
}

pub fn can_dock_in_content(base_content: LogicalRect, has_visible_split: bool) -> bool {
    let min_page_area = if has_visible_split {
        MIN_SPLIT_AREA_WITH_DOCK
    } else {
        MIN_PAGE_WIDTH_WITH_DOCK
    };
    base_content.width >= min_page_area + INSPECTOR_DIVIDER_WIDTH + MIN_INSPECTOR_DOCK_WIDTH
}

pub fn max_dock_width_in_content(base_content: LogicalRect, has_visible_split: bool) -> f64 {
    let min_page_area = if has_visible_split {
        MIN_SPLIT_AREA_WITH_DOCK
    } else {
        MIN_PAGE_WIDTH_WITH_DOCK
    };
    (base_content.width - min_page_area - INSPECTOR_DIVIDER_WIDTH)
        .min(MAX_INSPECTOR_DOCK_WIDTH)
        .max(MIN_INSPECTOR_DOCK_WIDTH)
}

pub fn compute_inspector_layout(
    base_content: LogicalRect,
    state: InspectorWindowState,
    preferred_dock_width: u32,
    visible_split: Option<SplitView>,
) -> InspectorLayout {
    let has_visible_split = visible_split.is_some();
    let can_dock = can_dock_in_content(base_content, has_visible_split);
    let forced_detach = state.docked && !can_dock;
    let effective_docked = state.docked && can_dock;

    let (content_rect, divider_rect, dock_rect) = if effective_docked {
        let max_dock = max_dock_width_in_content(base_content, has_visible_split);
        let dock_width = f64::from(preferred_dock_width)
            .clamp(MIN_INSPECTOR_DOCK_WIDTH, max_dock)
            .round();
        let page_width = (base_content.width - dock_width - INSPECTOR_DIVIDER_WIDTH).max(1.0);
        let page_rect = LogicalRect {
            width: page_width,
            ..base_content
        };
        let divider = LogicalRect {
            x: base_content.x + page_width,
            y: base_content.y,
            width: INSPECTOR_DIVIDER_WIDTH,
            height: base_content.height,
        };
        let dock = LogicalRect {
            x: divider.x + divider.width,
            y: base_content.y,
            width: dock_width,
            height: base_content.height,
        };
        (page_rect, Some(divider), Some(dock))
    } else {
        (base_content, None, None)
    };

    let target_pane = if let Some(split) = visible_split.filter(|s| s.contains(state.tab_id)) {
        let (left, right) = split.bounds(content_rect);
        if state.tab_id == split.left {
            left
        } else {
            right
        }
    } else {
        content_rect
    };

    let (controls_rect, stage_rect, scrollable) = if let Some(resp) = state.responsive {
        let controls_h = RESPONSIVE_CONTROLS_HEIGHT.min((target_pane.height - 1.0).max(0.0));
        let controls = LogicalRect {
            x: target_pane.x,
            y: target_pane.y,
            width: target_pane.width,
            height: controls_h,
        };
        let stage = LogicalRect {
            x: target_pane.x,
            y: target_pane.y + controls_h,
            width: target_pane.width,
            height: (target_pane.height - controls_h).max(1.0),
        };
        let scrollable = resp.width > stage.width || resp.height > stage.height;
        (Some(controls), stage, scrollable)
    } else {
        (None, target_pane, false)
    };

    InspectorLayout {
        content_rect,
        snapshot: InspectorSnapshot {
            tab_id: state.tab_id,
            docked: effective_docked,
            dock_rect,
            divider_rect,
            controls_rect,
            responsive: state.responsive,
            stage_rect,
            scrollable,
            can_dock,
        },
        forced_detach,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::tab_layout::content_rect;

    #[test]
    fn docks_on_right_and_leaves_page_and_divider_contiguous() {
        let base = content_rect(1280.0, 800.0, false);
        let layout = compute_inspector_layout(
            base,
            InspectorWindowState {
                tab_id: 7,
                docked: true,
                responsive: None,
            },
            420,
            None,
        );
        assert!(layout.snapshot.docked);
        assert!(layout.snapshot.can_dock);
        assert!(!layout.forced_detach);
        assert_eq!(layout.snapshot.controls_rect, None);

        let divider = layout.snapshot.divider_rect.expect("divider rect");
        let dock = layout.snapshot.dock_rect.expect("dock rect");
        assert_eq!(layout.content_rect.x, base.x);
        assert_eq!(layout.content_rect.x + layout.content_rect.width, divider.x);
        assert_eq!(divider.width, INSPECTOR_DIVIDER_WIDTH);
        assert_eq!(divider.x + divider.width, dock.x);
        assert_eq!(dock.width, 420.0);
        assert_eq!(dock.x + dock.width, base.x + base.width);
        assert_eq!(layout.snapshot.stage_rect, layout.content_rect);
    }

    #[test]
    fn coexists_with_split_view_and_vertical_rail_when_wide_and_detaches_when_narrow() {
        let split = SplitView {
            left: 1,
            right: 2,
            ratio: 0.5,
        };

        // 1280px + vertical rail (224px) => 1056px available: fits split (368+) + divider (8) + dock (420).
        let wide_base = content_rect(1280.0, 800.0, true);
        let wide = compute_inspector_layout(
            wide_base,
            InspectorWindowState {
                tab_id: 2,
                docked: true,
                responsive: Some(DEFAULT_RESPONSIVE_VIEWPORT),
            },
            420,
            Some(split),
        );
        assert!(wide.snapshot.docked);
        assert!(!wide.forced_detach);
        let (left, right) = split.bounds(wide.content_rect);
        assert!(left.width >= 180.0 && right.width >= 180.0);
        let controls = wide.snapshot.controls_rect.expect("responsive controls");
        assert_eq!(controls.x, right.x);
        assert_eq!(controls.width, right.width);
        assert_eq!(controls.height, RESPONSIVE_CONTROLS_HEIGHT);
        assert_eq!(wide.snapshot.stage_rect.x, right.x);
        assert_eq!(wide.snapshot.stage_rect.y, right.y + controls.height);

        // 640px + vertical rail (164px) => 476px available: cannot fit dock -> forced detach fallback.
        let narrow_base = content_rect(640.0, 420.0, true);
        let narrow = compute_inspector_layout(
            narrow_base,
            InspectorWindowState {
                tab_id: 2,
                docked: true,
                responsive: Some(DEFAULT_RESPONSIVE_VIEWPORT),
            },
            420,
            Some(split),
        );
        assert!(!narrow.snapshot.docked);
        assert!(!narrow.snapshot.can_dock);
        assert!(narrow.forced_detach);
        assert_eq!(narrow.snapshot.dock_rect, None);
        assert_eq!(narrow.snapshot.divider_rect, None);
        assert_eq!(narrow.content_rect, narrow_base);
        // Responsive view remains active in the original page area when detached.
        assert!(narrow.snapshot.controls_rect.is_some());
        assert!(narrow.snapshot.scrollable);
    }

    #[test]
    fn responsive_presets_rotation_and_scrollability() {
        let base = content_rect(1280.0, 800.0, false);
        let mobile = ResponsiveViewport::sanitized(390.0, 844.0).unwrap();
        let rotated = mobile.rotated();
        assert_eq!(
            rotated,
            ResponsiveViewport {
                width: 844.0,
                height: 390.0
            }
        );

        let desktop = ResponsiveViewport::sanitized(1440.0, 900.0).unwrap();
        let layout = compute_inspector_layout(
            base,
            InspectorWindowState {
                tab_id: 1,
                docked: true,
                responsive: Some(desktop),
            },
            420,
            None,
        );
        assert!(layout.snapshot.scrollable);
        assert!(layout.snapshot.controls_rect.is_some());

        // Small custom viewport that fits entirely within stage is not scrollable.
        let compact = ResponsiveViewport::sanitized(320.0, 480.0).unwrap();
        let compact_layout = compute_inspector_layout(
            base,
            InspectorWindowState {
                tab_id: 1,
                docked: true,
                responsive: Some(compact),
            },
            420,
            None,
        );
        assert!(!compact_layout.snapshot.scrollable);
        assert_eq!(ResponsiveViewport::sanitized(f64::NAN, 800.0), None);
        assert_eq!(ResponsiveViewport::sanitized(-10.0, 800.0), None);
        assert_eq!(
            ResponsiveViewport::sanitized(50.0, 9999.0),
            Some(ResponsiveViewport {
                width: MIN_RESPONSIVE_DIM,
                height: MAX_RESPONSIVE_DIM,
            })
        );
    }

    #[test]
    fn deserializes_agreed_inspector_actions_and_serializes_snapshot_fields() {
        let toggle: InspectorAction = serde_json::from_str(r#"{"kind":"toggle"}"#).unwrap();
        assert_eq!(toggle, InspectorAction::Toggle);
        let close: InspectorAction = serde_json::from_str(r#"{"kind":"close"}"#).unwrap();
        assert_eq!(close, InspectorAction::Close);
        let resize: InspectorAction =
            serde_json::from_str(r#"{"kind":"resize-dock","width":480}"#).unwrap();
        assert_eq!(resize, InspectorAction::ResizeDock { width: 480.0 });
        let toggle_resp: InspectorAction =
            serde_json::from_str(r#"{"kind":"toggle-responsive"}"#).unwrap();
        assert_eq!(toggle_resp, InspectorAction::ToggleResponsive);
        let set_vp: InspectorAction =
            serde_json::from_str(r#"{"kind":"set-viewport","width":768,"height":1024}"#).unwrap();
        assert_eq!(
            set_vp,
            InspectorAction::SetViewport {
                width: 768.0,
                height: 1024.0
            }
        );
        let rotate: InspectorAction = serde_json::from_str(r#"{"kind":"rotate"}"#).unwrap();
        assert_eq!(rotate, InspectorAction::Rotate);

        let base = content_rect(1280.0, 800.0, false);
        let snap = compute_inspector_layout(
            base,
            InspectorWindowState {
                tab_id: 3,
                docked: true,
                responsive: Some(DEFAULT_RESPONSIVE_VIEWPORT),
            },
            420,
            None,
        )
        .snapshot;
        let json = serde_json::to_value(&snap).unwrap();
        assert_eq!(json["tabId"], 3);
        assert_eq!(json["docked"], true);
        assert!(json["dockRect"].is_object());
        assert!(json["dividerRect"].is_object());
        assert!(json["controlsRect"].is_object());
        assert_eq!(json["responsive"]["width"], 390.0);
        assert_eq!(json["responsive"]["height"], 844.0);
    }
}
