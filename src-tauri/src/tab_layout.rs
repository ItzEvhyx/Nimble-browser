use serde::{Deserialize, Serialize};
use url::Url;

use crate::layout::{LogicalRect, chrome_top_height, compute_content_rect_with_top};
use crate::preferences::{BrowserLayout, UserPreferences};

const SPLIT_GUTTER: f64 = 8.0;
const MIN_PANE_WIDTH: f64 = 180.0;

#[derive(Debug, Clone, Copy, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "kebab-case")]
pub enum TabUi {
    Menu,
    LayoutPrompt,
    Search,
    DeleteData,
    TaskManager,
    Translate,
    Extension,
    PasswordModal,
    CloseConfirm,
    Wallpaper,
    SetupGuide,
    UninstallModal,
    DefaultBrowserPrompt,
}

#[derive(Debug, Clone, Copy, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SplitView {
    pub left: u64,
    pub right: u64,
    pub ratio: f64,
}

impl SplitView {
    pub fn contains(self, id: u64) -> bool {
        self.left == id || self.right == id
    }

    pub fn bounds(self, content: LogicalRect) -> (LogicalRect, LogicalRect) {
        let width = (content.width - SPLIT_GUTTER).max(2.0);
        let minimum = MIN_PANE_WIDTH.min(width / 2.0);
        let left_width = (width * self.ratio).round().clamp(minimum, width - minimum);
        let right_x = content.x + left_width + SPLIT_GUTTER;
        (
            LogicalRect {
                width: left_width,
                ..content
            },
            LogicalRect {
                x: right_x,
                width: width - left_width,
                ..content
            },
        )
    }
}

impl UserPreferences {
    fn rail_width(&self, window_width: f64) -> f64 {
        if self.collapsed_vertical_tabs {
            56.0
        } else if window_width <= 760.0 {
            176.0
        } else {
            248.0
        }
    }
}

#[cfg(test)]
pub fn content_rect(width: f64, height: f64, vertical: bool) -> LogicalRect {
    content_rect_for_state(width, height, vertical, false)
}

#[cfg(test)]
pub fn content_rect_for_state(
    width: f64,
    height: f64,
    vertical: bool,
    fullscreen: bool,
) -> LogicalRect {
    content_rect_for_layout(
        width,
        height,
        BrowserLayout::NimbleFloating,
        &UserPreferences {
            vertical_tabs: vertical,
            ..Default::default()
        },
        1,
        fullscreen,
        false,
    )
}

pub fn content_rect_for_layout(
    width: f64,
    height: f64,
    layout: BrowserLayout,
    prefs: &UserPreferences,
    tab_count: usize,
    fullscreen: bool,
    app_mode: bool,
) -> LogicalRect {
    if fullscreen {
        return LogicalRect {
            x: 0.0,
            y: 0.0,
            width: width.round().max(1.0),
            height: height.round().max(1.0),
        };
    }
    let top = chrome_top_height(layout, prefs.vertical_tabs, tab_count, false, app_mode);
    let rect = compute_content_rect_with_top(width, height, top);
    if prefs.vertical_tabs {
        let inset = prefs.rail_width(width).min(rect.width - 1.0);
        LogicalRect {
            x: inset,
            width: rect.width - inset,
            ..rect
        }
    } else {
        rect
    }
}

pub fn site_origin(raw: &str) -> Option<String> {
    let url = Url::parse(raw).ok()?;
    matches!(url.scheme(), "http" | "https").then(|| url.origin().ascii_serialization())
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum TabSwitchChordOutcome {
    Ignored,
    Pending { buffer: String },
    Commit { tab_index: usize },
    OutOfRange,
}

/// Stateful chord accumulator for `Ctrl+1..9` and multi-digit `Ctrl+1 0`, `Ctrl+1 1`, ...
/// tab switching across native window key handlers.
#[derive(Debug, Default, Clone)]
pub struct TabSwitchChord {
    buffer: String,
}

impl TabSwitchChord {
    pub fn has_pending(&self) -> bool {
        !self.buffer.is_empty()
    }

    pub fn cancel(&mut self) {
        self.buffer.clear();
    }

    pub fn push_digit(&mut self, digit: u8, tab_count: usize) -> TabSwitchChordOutcome {
        if digit > 9 || tab_count == 0 {
            self.buffer.clear();
            return TabSwitchChordOutcome::Ignored;
        }
        if self.buffer.is_empty() && digit == 0 {
            return TabSwitchChordOutcome::Ignored;
        }
        self.buffer.push(char::from(b'0' + digit));
        let Ok(value) = self.buffer.parse::<usize>() else {
            self.buffer.clear();
            return TabSwitchChordOutcome::Ignored;
        };
        if value == 0 {
            self.buffer.clear();
            return TabSwitchChordOutcome::Ignored;
        }
        if value > tab_count {
            self.buffer.clear();
            return TabSwitchChordOutcome::OutOfRange;
        }
        if value.saturating_mul(10) <= tab_count {
            TabSwitchChordOutcome::Pending {
                buffer: self.buffer.clone(),
            }
        } else {
            self.buffer.clear();
            TabSwitchChordOutcome::Commit {
                tab_index: value - 1,
            }
        }
    }

    pub fn flush_pending(&mut self, tab_count: usize) -> Option<usize> {
        if self.buffer.is_empty() {
            return None;
        }
        let parsed = self.buffer.parse::<usize>().ok();
        self.buffer.clear();
        parsed.and_then(|value| (1..=tab_count).contains(&value).then_some(value - 1))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn split_bounds_reserve_the_rail_and_keep_both_panes_usable() {
        for (width, vertical) in [(640.0, false), (640.0, true), (1280.0, true)] {
            let content = content_rect(width, 800.0, vertical);
            for ratio in [0.0, 0.5, 1.0] {
                let (left, right) = SplitView {
                    left: 1,
                    right: 2,
                    ratio,
                }
                .bounds(content);
                assert_eq!(left.x, content.x);
                assert_eq!(left.x + left.width + SPLIT_GUTTER, right.x);
                assert_eq!(right.x + right.width, width);
                assert!(left.width >= MIN_PANE_WIDTH && right.width >= MIN_PANE_WIDTH);
                assert_eq!(right.height, content.height);
            }
        }
    }

    #[test]
    fn collapsed_rail_gives_its_width_to_the_page_only_in_vertical_mode() {
        let mut prefs = UserPreferences {
            collapsed_vertical_tabs: true,
            ..Default::default()
        };
        for width in [640.0, 1280.0] {
            for layout in BrowserLayout::ALL {
                for (vertical, fullscreen, inset) in
                    [(true, false, 56.0), (false, false, 0.0), (true, true, 0.0)]
                {
                    prefs.vertical_tabs = vertical;
                    let rect =
                        content_rect_for_layout(width, 800.0, layout, &prefs, 2, fullscreen, false);
                    assert_eq!(rect.x, inset);
                    assert_eq!(rect.width + rect.x, width);
                }
            }
        }
    }

    #[test]
    fn mute_origins_preserve_ports_and_schemes() {
        assert_eq!(
            site_origin("http://localhost:8080/a?b=1#anchor").as_deref(),
            Some("http://localhost:8080")
        );
        assert_ne!(
            site_origin("http://localhost:8080/a"),
            site_origin("http://localhost:8081/a")
        );
        assert_ne!(
            site_origin("http://localhost/a"),
            site_origin("https://localhost/a")
        );
        assert_eq!(site_origin("nimble://settings"), None);
    }

    #[test]
    fn fullscreen_content_rect_expands_edge_to_edge_even_with_vertical_tabs() {
        let normal = content_rect_for_state(1920.0, 1080.0, true, false);
        assert!(normal.x > 0.0);
        assert!(normal.y > 0.0);

        let fs = content_rect_for_state(1920.0, 1080.0, true, true);
        assert_eq!(fs.x, 0.0);
        assert_eq!(fs.y, 0.0);
        assert_eq!(fs.width, 1920.0);
        assert_eq!(fs.height, 1080.0);
    }

    #[test]
    fn tab_switch_chord_supports_single_and_multi_digit_tabs() {
        let mut chord = TabSwitchChord::default();
        // Leading 0 is ignored so Ctrl+0 zoom-reset continues working.
        assert_eq!(chord.push_digit(0, 12), TabSwitchChordOutcome::Ignored);
        assert!(!chord.has_pending());

        // Fewer than 10 tabs: every valid digit commits immediately.
        assert_eq!(
            chord.push_digit(1, 5),
            TabSwitchChordOutcome::Commit { tab_index: 0 }
        );
        assert_eq!(
            chord.push_digit(5, 5),
            TabSwitchChordOutcome::Commit { tab_index: 4 }
        );
        assert_eq!(chord.push_digit(6, 5), TabSwitchChordOutcome::OutOfRange);

        // 12 tabs: Ctrl+2 commits immediately, Ctrl+1 buffers for 10/11/12.
        assert_eq!(
            chord.push_digit(2, 12),
            TabSwitchChordOutcome::Commit { tab_index: 1 }
        );
        assert_eq!(
            chord.push_digit(1, 12),
            TabSwitchChordOutcome::Pending {
                buffer: "1".to_string()
            }
        );
        assert_eq!(
            chord.push_digit(0, 12),
            TabSwitchChordOutcome::Commit { tab_index: 9 }
        );

        // Ctrl+1 followed by Ctrl release flushes to tab 1 (index 0).
        assert_eq!(
            chord.push_digit(1, 12),
            TabSwitchChordOutcome::Pending {
                buffer: "1".to_string()
            }
        );
        assert_eq!(chord.flush_pending(12), Some(0));
        assert!(!chord.has_pending());

        // Ctrl+1 then 2 commits tab 12 (index 11).
        assert_eq!(
            chord.push_digit(1, 12),
            TabSwitchChordOutcome::Pending {
                buffer: "1".to_string()
            }
        );
        assert_eq!(
            chord.push_digit(2, 12),
            TabSwitchChordOutcome::Commit { tab_index: 11 }
        );
    }
}
