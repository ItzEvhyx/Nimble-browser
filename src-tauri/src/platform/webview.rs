//! Cross-platform floating-window geometry, non-Linux chrome/content Z-order &
//! surface state machine, Find-in-Page JS bridge, and Windows/macOS native WebView
//! lifecycle hooks (WebView2 on Windows, WKWebView/AppKit on macOS).

use crate::ShellSnapshot;
use crate::layout::{
    INITIAL_WINDOW_HEIGHT, INITIAL_WINDOW_WIDTH, LogicalRect, MIN_WINDOW_HEIGHT, MIN_WINDOW_WIDTH,
    ViewportMetrics, physical_to_logical,
};

/// Computes the shell chrome zoom factor on Windows so 1080p/HiDPI Windows displays
/// (which commonly default to 125% or 150% OS scaling, reducing a 1920x1080 display
/// to 1536x864 or 1280x720 logical pixels) match Nimble's 1:1 Linux 1920x1080 layout.
pub fn compute_windows_chrome_scale(monitor_physical_w: u32, scale_factor: f64) -> f64 {
    if !scale_factor.is_finite() || scale_factor <= 1.01 || monitor_physical_w == 0 {
        return 1.0;
    }
    let phys_w = f64::from(monitor_physical_w);
    let logical_w = phys_w / scale_factor;
    let target_logical_w = phys_w.min(1920.0);
    if logical_w >= target_logical_w - 1.0 {
        return 1.0;
    }
    (logical_w / target_logical_w).clamp(0.60, 1.0)
}

/// Converts a shell CSS-pixel rect into native Tauri logical coordinates when the
/// chrome webview is zoomed by `chrome_scale` (1.0 on Linux/macOS, <= 1.0 on HiDPI Windows).
pub fn scale_rect_for_window(rect: LogicalRect, chrome_scale: f64) -> LogicalRect {
    if !chrome_scale.is_finite() || chrome_scale <= 0.0 || (chrome_scale - 1.0).abs() < 0.0001 {
        return rect;
    }
    LogicalRect {
        x: rect.x * chrome_scale,
        y: rect.y * chrome_scale,
        width: (rect.width * chrome_scale).max(1.0),
        height: (rect.height * chrome_scale).max(1.0),
    }
}

/// Convert native logical dimensions to the shell's CSS viewport, and vice versa.
pub fn scale_viewport(viewport: ViewportMetrics, scale: f64) -> ViewportMetrics {
    ViewportMetrics {
        width: (viewport.width * scale).max(1.0),
        height: (viewport.height * scale).max(1.0),
        scale_factor: viewport.scale_factor,
    }
}

/// Converts physical window dimensions into the effective CSS viewport seen inside
/// `shell-topbar` after applying `chrome_scale`.
pub fn effective_shell_viewport(
    width: u32,
    height: u32,
    scale_factor: f64,
    chrome_scale: f64,
) -> ViewportMetrics {
    let logical = physical_to_logical(width, height, scale_factor);
    let safe_chrome = if chrome_scale.is_finite() && chrome_scale > 0.0 {
        chrome_scale
    } else {
        1.0
    };
    scale_viewport(logical, 1.0 / safe_chrome)
}

/// Compact top-strip height on Windows when ONLY the floating toolbar is open over
/// a web page (tab strip 48px + toolbar 66..112px + shadow padding), keeping the
/// webpage below 100% live, visible, and clickable.
pub const WINDOWS_TOOLBAR_STRIP_HEIGHT: f64 = 136.0;

/// Expanded top-strip height on Windows when address-bar suggestions are open over
/// a web page, showing all up-to-6 suggestion rows while keeping the lower webpage live.
pub const WINDOWS_SUGGESTIONS_STRIP_HEIGHT: f64 = 520.0;

/// Compact top-strip height on Windows when ONLY Find-in-Page is open over a web page
/// (tab strip 48px + 10px gap + 46px bar + 12px shadow), keeping highlighted page
/// matches visible and scrollable below.
pub const WINDOWS_FIND_BAR_STRIP_HEIGHT: f64 = 116.0;

/// Compact top-strip height on Windows when ONLY the floating Brave-style Default Browser
/// popup card is open over a web page, keeping the lower webpage live and visible.
pub const WINDOWS_DEFAULT_BROWSER_CARD_EXTRA_HEIGHT: f64 = 228.0;

/// Extra strip height below `content_rect.y` on Windows when a horizontal tab hover preview
/// card is open over a web page, keeping the lower webpage visible and unobstructed.
pub const WINDOWS_HOVER_PREVIEW_EXTRA_HEIGHT: f64 = 320.0;

/// Strips Microsoft Edge branding tokens (`Edg/...`, `EdgA/...`, `EdgiOS/...`) from a
/// WebView2 User-Agent string while keeping the exact Chromium version intact so sites like
/// Facebook never misidentify Nimble as Microsoft Edge.
pub fn strip_edge_from_user_agent(ua: &str) -> String {
    let cleaned = ua
        .split_whitespace()
        .filter(|tok| {
            !tok.starts_with("Edg/") && !tok.starts_with("EdgA/") && !tok.starts_with("EdgiOS/")
        })
        .collect::<Vec<_>>()
        .join(" ");
    if cleaned.is_empty() {
        "Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/136.0.0.0 Safari/537.36".to_string()
    } else {
        cleaned
    }
}

/// DocumentStart snippet for Windows WebView2 that removes `"Microsoft Edge"` from
/// `navigator.userAgentData` (`brands` & `getHighEntropyValues().fullVersionList`) so web apps
/// like Facebook don't display Edge-specific prompts inside Nimble.
#[cfg(target_os = "windows")]
pub const WINDOWS_STRIP_EDGE_BRAND_JS: &str = r#"(function(){try{var uad=navigator.userAgentData;if(!uad||!Array.isArray(uad.brands))return;var keep=function(list){return Array.isArray(list)?list.filter(function(b){return!b||!/microsoft\s*edge/i.test(String(b.brand||''));}):list;};var filteredBrands=keep(uad.brands);if(filteredBrands.length===uad.brands.length)return;var origHigh=typeof uad.getHighEntropyValues==='function'?uad.getHighEntropyValues.bind(uad):null;var origJson=typeof uad.toJSON==='function'?uad.toJSON.bind(uad):null;var proxy=Object.create(Object.getPrototypeOf(uad)||Object.prototype);Object.defineProperties(proxy,{brands:{value:Object.freeze(filteredBrands),enumerable:true},mobile:{value:Boolean(uad.mobile),enumerable:true},platform:{value:uad.platform||'Windows',enumerable:true},getHighEntropyValues:{value:function(hints){if(!origHigh)return Promise.resolve({});return origHigh(hints).then(function(res){if(!res||typeof res!=='object')return res;var out=Object.assign({},res);if(Array.isArray(out.brands))out.brands=keep(out.brands);if(Array.isArray(out.fullVersionList))out.fullVersionList=keep(out.fullVersionList);return out;});},enumerable:true},toJSON:{value:function(){var base=origJson?origJson():{mobile:Boolean(uad.mobile),platform:uad.platform||'Windows'};return Object.assign({},base,{brands:filteredBrands.slice()});},enumerable:true}});Object.defineProperty(Navigator.prototype,'userAgentData',{get:function(){return proxy;},configurable:true});}catch(_){}})();"#;

/// Initial floating desktop window logical size for Windows and macOS.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct FloatingWindowSize {
    pub width: f64,
    pub height: f64,
}

/// Computes a comfortable floating window size clamped to the monitor's logical work area.
///
/// Prevents a fresh window from overflowing common 125% / 150% DPI scaled laptop screens
/// (for example 1920x1080 @ 150% = 1280x720 logical, where an unclamped 800px height
/// would clip below the taskbar).
pub fn compute_floating_window_size(
    monitor_logical_w: f64,
    monitor_logical_h: f64,
) -> FloatingWindowSize {
    if !monitor_logical_w.is_finite()
        || !monitor_logical_h.is_finite()
        || monitor_logical_w < MIN_WINDOW_WIDTH
        || monitor_logical_h < MIN_WINDOW_HEIGHT
    {
        return FloatingWindowSize {
            width: INITIAL_WINDOW_WIDTH,
            height: INITIAL_WINDOW_HEIGHT,
        };
    }

    let max_w = (monitor_logical_w * 0.88).floor().max(MIN_WINDOW_WIDTH);
    let max_h = (monitor_logical_h * 0.86).floor().max(MIN_WINDOW_HEIGHT);

    FloatingWindowSize {
        width: INITIAL_WINDOW_WIDTH.min(max_w).min(monitor_logical_w),
        height: INITIAL_WINDOW_HEIGHT.min(max_h).min(monitor_logical_h),
    }
}

/// Z-order and sizing policy for `shell-topbar` relative to `content-*` WebViews on
/// Windows (WebView2 child `HWND`s) and macOS (`WKWebView` child `NSView`s).
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum NonLinuxChromeMode {
    /// Full-viewport `shell-topbar` sits *below* active `content-*` WebView(s).
    /// Active content WebView(s) occupy `tab_bounds(id)` (`y >= PAGE_TOP`,
    /// `x >= rail_width` when vertical tabs are enabled, and side-by-side panes in
    /// split view), leaving the tab strip, vertical rail, and split divider completely
    /// unobstructed with zero click/press conflicts.
    BelowContent,
    /// `shell-topbar` shrinks to a compact top strip and rises *above* `content-*`
    /// WebView(s) (Windows only, for floating toolbar / Find-in-Page without full-height
    /// overlays so the webpage underneath stays live and directly clickable).
    AboveTopStrip { height: f64 },
    /// Full-viewport `shell-topbar` rises *above* `content-*` WebView(s) (used for
    /// internal pages, BetterMarks, modals, sidebar, toolbar popups, and macOS
    /// translucent overlays where `WKWebView` composites alpha cleanly over content).
    AboveFullViewport,
}

/// Pure state-machine decision for non-Linux chrome layering.
///
/// Keyed on immediate semantic state (`tools_visible`, `sidebar_open`, `active_popup`,
/// `active_overlay`, `tab_ui`, `qr_dialog`, `find_in_page.visible`, prompts) rather than
/// CSS exit-animation linger flags so dismissing overlays or navigating returns clicks to
/// the webpage immediately with zero lag or stuck-overlay risk.
pub fn compute_non_linux_chrome_mode(
    snapshot: &ShellSnapshot,
    suggestions_open: bool,
    hover_preview_open: bool,
    is_windows: bool,
) -> NonLinuxChromeMode {
    let vh = snapshot.viewport.height.round().max(1.0);
    let active_unloaded = snapshot
        .tabs
        .iter()
        .any(|tab| tab.id == snapshot.active_tab && tab.is_unloaded);
    let has_split = snapshot.visible_split().is_some();

    if (snapshot.active_page.is_internal() || active_unloaded) && !has_split {
        return NonLinuxChromeMode::AboveFullViewport;
    }

    let default_browser_card_open =
        snapshot.tab_ui == Some(crate::tab_layout::TabUi::DefaultBrowserPrompt);
    let has_full_overlay = snapshot.sidebar_open
        || snapshot.active_popup.is_some()
        || snapshot.active_overlay.is_some()
        || snapshot.qr_dialog.is_some()
        || (snapshot.tab_ui.is_some() && !default_browser_card_open)
        || snapshot.permission_prompt.is_some()
        || snapshot.save_password_prompt.is_some()
        || snapshot.close_window_prompt.is_some();

    if has_full_overlay {
        return NonLinuxChromeMode::AboveFullViewport;
    }

    if default_browser_card_open {
        if is_windows && !snapshot.preferences.vertical_tabs {
            let mut strip_h = snapshot.content_rect.y + WINDOWS_DEFAULT_BROWSER_CARD_EXTRA_HEIGHT;
            if suggestions_open {
                strip_h = strip_h.max(WINDOWS_SUGGESTIONS_STRIP_HEIGHT);
            }
            if hover_preview_open {
                strip_h = strip_h.max(snapshot.content_rect.y + WINDOWS_HOVER_PREVIEW_EXTRA_HEIGHT);
            }
            return NonLinuxChromeMode::AboveTopStrip {
                height: strip_h.min(vh).max(1.0),
            };
        }
        return NonLinuxChromeMode::AboveFullViewport;
    }

    if snapshot.browser_layout.is_docked() && !snapshot.app_mode && !snapshot.fullscreen {
        if suggestions_open || hover_preview_open || snapshot.find_in_page.visible {
            if is_windows && !snapshot.preferences.vertical_tabs {
                let mut strip_h = 0.0f64;
                if suggestions_open {
                    strip_h = strip_h.max(WINDOWS_SUGGESTIONS_STRIP_HEIGHT);
                }
                if hover_preview_open {
                    strip_h =
                        strip_h.max(snapshot.content_rect.y + WINDOWS_HOVER_PREVIEW_EXTRA_HEIGHT);
                }
                if snapshot.find_in_page.visible {
                    strip_h = strip_h
                        .max((snapshot.content_rect.y + 72.0).max(WINDOWS_FIND_BAR_STRIP_HEIGHT));
                }
                return NonLinuxChromeMode::AboveTopStrip {
                    height: strip_h.min(vh).max(1.0),
                };
            }
            return NonLinuxChromeMode::AboveFullViewport;
        }
        return NonLinuxChromeMode::BelowContent;
    }

    if snapshot.tools_visible {
        if is_windows && !snapshot.preferences.vertical_tabs {
            let mut strip_h = if suggestions_open {
                WINDOWS_SUGGESTIONS_STRIP_HEIGHT
            } else {
                WINDOWS_TOOLBAR_STRIP_HEIGHT
            };
            if hover_preview_open {
                strip_h = strip_h.max(snapshot.content_rect.y + WINDOWS_HOVER_PREVIEW_EXTRA_HEIGHT);
            }
            return NonLinuxChromeMode::AboveTopStrip {
                height: strip_h.min(vh).max(1.0),
            };
        }
        return NonLinuxChromeMode::AboveFullViewport;
    }

    if hover_preview_open {
        if is_windows && !snapshot.preferences.vertical_tabs {
            let strip_h = (snapshot.content_rect.y + WINDOWS_HOVER_PREVIEW_EXTRA_HEIGHT)
                .max(WINDOWS_FIND_BAR_STRIP_HEIGHT);
            return NonLinuxChromeMode::AboveTopStrip {
                height: strip_h.min(vh).max(1.0),
            };
        }
        return NonLinuxChromeMode::AboveFullViewport;
    }

    if snapshot.find_in_page.visible {
        if is_windows && !snapshot.preferences.vertical_tabs {
            return NonLinuxChromeMode::AboveTopStrip {
                height: WINDOWS_FIND_BAR_STRIP_HEIGHT.min(vh).max(1.0),
            };
        }
        return NonLinuxChromeMode::AboveFullViewport;
    }

    NonLinuxChromeMode::BelowContent
}

/// Computes the exact `shell-topbar` logical bounds for Windows and macOS.
pub fn non_linux_chrome_bounds(
    snapshot: &ShellSnapshot,
    suggestions_open: bool,
    hover_preview_open: bool,
    is_windows: bool,
) -> LogicalRect {
    let vw = snapshot.viewport.width.round().max(1.0);
    let vh = snapshot.viewport.height.round().max(1.0);
    match compute_non_linux_chrome_mode(snapshot, suggestions_open, hover_preview_open, is_windows)
    {
        NonLinuxChromeMode::AboveTopStrip { height } => LogicalRect {
            x: 0.0,
            y: 0.0,
            width: vw,
            height: height.round().clamp(1.0, vh),
        },
        NonLinuxChromeMode::BelowContent | NonLinuxChromeMode::AboveFullViewport => LogicalRect {
            x: 0.0,
            y: 0.0,
            width: vw,
            height: vh,
        },
    }
}

/// Maps a Win32 Virtual-Key code (`VK_*`) to the canonical key name consumed by
/// `preferences::matches_shortcut_combo` (matching GDK/Web key naming).
pub fn windows_vk_to_key_name(vk: u32) -> Option<&'static str> {
    match vk {
        0x41 => Some("a"),
        0x42 => Some("b"),
        0x43 => Some("c"),
        0x44 => Some("d"),
        0x45 => Some("e"),
        0x46 => Some("f"),
        0x47 => Some("g"),
        0x48 => Some("h"),
        0x49 => Some("i"),
        0x4A => Some("j"),
        0x4B => Some("k"),
        0x4C => Some("l"),
        0x4D => Some("m"),
        0x4E => Some("n"),
        0x4F => Some("o"),
        0x50 => Some("p"),
        0x51 => Some("q"),
        0x52 => Some("r"),
        0x53 => Some("s"),
        0x54 => Some("t"),
        0x55 => Some("u"),
        0x56 => Some("v"),
        0x57 => Some("w"),
        0x58 => Some("x"),
        0x59 => Some("y"),
        0x5A => Some("z"),
        0x30 | 0x60 => Some("0"),
        0x31 => Some("1"),
        0x32 => Some("2"),
        0x33 => Some("3"),
        0x34 => Some("4"),
        0x35 => Some("5"),
        0x36 => Some("6"),
        0x37 => Some("7"),
        0x38 => Some("8"),
        0x39 => Some("9"),
        0x70 => Some("F1"),
        0x71 => Some("F2"),
        0x72 => Some("F3"),
        0x73 => Some("F4"),
        0x74 => Some("F5"),
        0x75 => Some("F6"),
        0x76 => Some("F7"),
        0x77 => Some("F8"),
        0x78 => Some("F9"),
        0x79 => Some("F10"),
        0x7A => Some("F11"),
        0x7B => Some("F12"),
        0x1B => Some("Escape"),
        0x09 => Some("Tab"),
        0x08 => Some("BackSpace"),
        0x2E => Some("Delete"),
        0x25 => Some("Left"),
        0x27 => Some("Right"),
        0x26 => Some("Up"),
        0x28 => Some("Down"),
        0xBC => Some("comma"),
        0xBE => Some("period"),
        0xBF | 0x6F => Some("slash"),
        0xBB | 0x6B => Some("equal"),
        0xBD | 0x6D => Some("minus"),
        0xDB => Some("bracketleft"),
        0xDD => Some("bracketright"),
        _ => None,
    }
}

/// Maps a macOS `NSEvent` keyCode + `charactersIgnoringModifiers` to the canonical key name
/// consumed by `preferences::matches_shortcut_combo`.
pub fn macos_key_to_key_name(key_code: u16, chars: Option<&str>) -> Option<String> {
    let special = match key_code {
        53 => Some("Escape"),
        48 => Some("Tab"),
        51 => Some("BackSpace"),
        117 => Some("Delete"),
        123 => Some("Left"),
        124 => Some("Right"),
        125 => Some("Down"),
        126 => Some("Up"),
        122 => Some("F1"),
        120 => Some("F2"),
        99 => Some("F3"),
        118 => Some("F4"),
        96 => Some("F5"),
        97 => Some("F6"),
        98 => Some("F7"),
        100 => Some("F8"),
        101 => Some("F9"),
        109 => Some("F10"),
        103 => Some("F11"),
        111 => Some("F12"),
        _ => None,
    };
    if let Some(name) = special {
        return Some(name.to_string());
    }
    let ch = chars?.chars().next()?;
    let mapped = match ch {
        ',' => "comma".to_string(),
        '.' => "period".to_string(),
        '/' => "slash".to_string(),
        '=' | '+' => "equal".to_string(),
        '-' => "minus".to_string(),
        '[' => "bracketleft".to_string(),
        ']' => "bracketright".to_string(),
        c if c.is_ascii_alphanumeric() => c.to_ascii_lowercase().to_string(),
        _ => return None,
    };
    Some(mapped)
}

/// Builds a self-contained JS snippet that highlights, counts, and navigates Find-in-Page
/// matches inside non-Linux content WebViews (WebView2 / WKWebView) without leaking
/// privileged APIs or mutating page scripts.
pub fn build_find_in_page_js(command: &str, query: Option<&str>) -> String {
    let query_json = serde_json::to_string(query.unwrap_or("")).unwrap_or_else(|_| "\"\"".into());
    let cmd_json = serde_json::to_string(command).unwrap_or_else(|_| "\"close\"".into());
    format!(
        r#"(function(cmd, q) {{
  var STATE_KEY = '__nimbleFindState';
  var ATTR = 'data-nimble-find-mark';
  var ACTIVE_ATTR = 'data-nimble-find-active';
  function clearMarks() {{
    var marks = document.querySelectorAll('mark[' + ATTR + ']');
    for (var i = 0; i < marks.length; i++) {{
      var m = marks[i];
      var parent = m.parentNode;
      if (!parent) continue;
      parent.replaceChild(document.createTextNode(m.textContent || ''), m);
      parent.normalize();
    }}
    window[STATE_KEY] = {{ marks: [], idx: -1, query: '' }};
  }}
  function ensureStyle() {{
    if (document.getElementById('__nimble-find-style')) return;
    var s = document.createElement('style');
    s.id = '__nimble-find-style';
    s.textContent = 'mark[' + ATTR + ']{{background:#facc15 !important;color:#111 !important;border-radius:2px;padding:0 1px;}}mark[' + ACTIVE_ATTR + '="1"]{{background:#fb923c !important;color:#111 !important;outline:2px solid #fb923c;}}';
    (document.head || document.documentElement).appendChild(s);
  }}
  function reportFind(active, total) {{
    try {{
      if (window.chrome && window.chrome.webview && typeof window.chrome.webview.postMessage === 'function') {{
        window.chrome.webview.postMessage('__nimble_find__:' + active + ':' + total);
      }}
    }} catch (_) {{}}
  }}
  function activate(state, nextIdx) {{
    if (!state.marks.length) {{
      reportFind(0, 0);
      return;
    }}
    for (var i = 0; i < state.marks.length; i++) {{
      state.marks[i].removeAttribute(ACTIVE_ATTR);
    }}
    var wrapped = ((nextIdx % state.marks.length) + state.marks.length) % state.marks.length;
    state.idx = wrapped;
    var el = state.marks[wrapped];
    el.setAttribute(ACTIVE_ATTR, '1');
    try {{ el.scrollIntoView({{ block: 'center', inline: 'nearest', behavior: 'smooth' }}); }} catch (_) {{ el.scrollIntoView(); }}
    reportFind(wrapped + 1, state.marks.length);
  }}
  if (cmd === 'close') {{
    clearMarks();
    reportFind(0, 0);
    return;
  }}
  if (cmd === 'search') {{
    clearMarks();
    if (!q) {{
      reportFind(0, 0);
      return;
    }}
    ensureStyle();
    var needle = q.toLowerCase();
    var walker = document.createTreeWalker(document.body || document.documentElement, NodeFilter.SHOW_TEXT, null);
    var nodes = [];
    var n;
    while ((n = walker.nextNode())) {{
      var p = n.parentElement;
      if (!p) continue;
      var tag = p.tagName;
      if (tag === 'SCRIPT' || tag === 'STYLE' || tag === 'NOSCRIPT' || tag === 'TEXTAREA' || tag === 'INPUT') continue;
      if (n.nodeValue && n.nodeValue.toLowerCase().indexOf(needle) !== -1) nodes.push(n);
      if (nodes.length >= 400) break;
    }}
    var marks = [];
    for (var j = 0; j < nodes.length && marks.length < 500; j++) {{
      var textNode = nodes[j];
      var text = textNode.nodeValue || '';
      var lower = text.toLowerCase();
      var start = 0;
      var pos = lower.indexOf(needle, start);
      if (pos === -1) continue;
      var frag = document.createDocumentFragment();
      while (pos !== -1 && marks.length < 500) {{
        if (pos > start) frag.appendChild(document.createTextNode(text.slice(start, pos)));
        var mark = document.createElement('mark');
        mark.setAttribute(ATTR, '1');
        mark.textContent = text.slice(pos, pos + q.length);
        frag.appendChild(mark);
        marks.push(mark);
        start = pos + q.length;
        pos = lower.indexOf(needle, start);
      }}
      if (start < text.length) frag.appendChild(document.createTextNode(text.slice(start)));
      if (textNode.parentNode) textNode.parentNode.replaceChild(frag, textNode);
    }}
    var st = {{ marks: marks, idx: -1, query: q }};
    window[STATE_KEY] = st;
    if (marks.length) activate(st, 0);
    else reportFind(0, 0);
    return;
  }}
  var cur = window[STATE_KEY];
  if (!cur || !cur.marks || !cur.marks.length) return;
  if (cmd === 'next') activate(cur, cur.idx + 1);
  else if (cmd === 'prev') activate(cur, cur.idx - 1);
}})({cmd_json}, {query_json});"#
    )
}

/// Builds a JS snippet to mute or unmute all `<audio>`/`<video>` elements on a page
/// (used on macOS WKWebView and as fallback where engine-level tab mute is unavailable).
pub fn build_media_mute_js(muted: bool) -> String {
    let flag = if muted { "true" } else { "false" };
    format!(
        "(function(m){{window.__nimbleTabMuted=m;document.querySelectorAll('audio,video').forEach(function(el){{try{{el.muted=m;}}catch(_){{}}}});if(!window.__nimbleMuteObs){{window.__nimbleMuteObs=new MutationObserver(function(){{if(window.__nimbleTabMuted){{document.querySelectorAll('audio,video').forEach(function(el){{try{{el.muted=true;}}catch(_){{}}}});}}}});if(document.documentElement)window.__nimbleMuteObs.observe(document.documentElement,{{childList:true,subtree:true}});}}}})({flag});"
    )
}

/// Matching `--canvas-corner-radius: 22px` in `src/styles.css` so Windows & macOS content
/// WebViews clip their top corners 1:1 with Linux `.canvas-rim` and New Tab.
pub const CANVAS_CORNER_RADIUS_LOGICAL: f64 = 22.0;

/// Per-webview rounded corner clip specification for active webpage panes.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ContentCornerMask {
    pub radius_logical: f64,
    pub round_top_left: bool,
    pub round_top_right: bool,
}

/// Computes which top corners of a content WebView should be rounded to match Linux `.canvas-rim`.
/// - Fullscreen: square (`0px`, both corners unrounded).
/// - Split View: left pane rounds top-left only; right pane rounds top-right only.
/// - Single pane (all 6 layouts, horizontal or vertical tabs): rounds both top-left and top-right.
pub fn compute_content_corner_mask(snapshot: &ShellSnapshot, tab_id: u64) -> ContentCornerMask {
    if snapshot.fullscreen {
        return ContentCornerMask {
            radius_logical: 0.0,
            round_top_left: false,
            round_top_right: false,
        };
    }
    if let Some(split) = snapshot.visible_split().filter(|s| s.contains(tab_id)) {
        return ContentCornerMask {
            radius_logical: CANVAS_CORNER_RADIUS_LOGICAL,
            round_top_left: tab_id == split.left,
            round_top_right: tab_id == split.right,
        };
    }
    ContentCornerMask {
        radius_logical: CANVAS_CORNER_RADIUS_LOGICAL,
        round_top_left: true,
        round_top_right: true,
    }
}

/// Clean macOS Safari User-Agent for `WKWebView` content tabs.
///
/// Raw `WKWebView` omits `Version/... Safari/605.1.15`, causing sites such as Facebook,
/// Messenger, Instagram, and Vimeo to classify Nimble as an unsupported embedded WebView
/// and break or downgrade chat video / MSE playback. Advertising standard macOS Safari
/// restores native Apple WebKit AVFoundation video playback and OAuth sign-in flows.
#[cfg_attr(not(target_os = "macos"), allow(dead_code))]
pub const MACOS_SAFARI_USER_AGENT: &str = "Mozilla/5.0 (Macintosh; Intel Mac OS X 10_15_7) AppleWebKit/605.1.15 (KHTML, like Gecko) Version/18.3 Safari/605.1.15";

/// Maps a WebView2 `COREWEBVIEW2_PERMISSION_KIND` raw discriminant to Nimble's
/// cross-platform `SitePermissionKind`.
#[cfg_attr(not(target_os = "windows"), allow(dead_code))]
pub fn map_windows_permission_kind(
    kind_raw: i32,
) -> Option<crate::site_permissions::SitePermissionKind> {
    use crate::site_permissions::SitePermissionKind;
    match kind_raw {
        1 => Some(SitePermissionKind::Microphone),
        2 => Some(SitePermissionKind::Camera),
        3 => Some(SitePermissionKind::Location),
        4 => Some(SitePermissionKind::Notifications),
        6 => Some(SitePermissionKind::ClipboardRead),
        9 => Some(SitePermissionKind::Autoplay),
        _ => None,
    }
}

/// Maps a macOS `WKMediaCaptureType` raw discriminant (`0=Camera`, `1=Microphone`,
/// `2=CameraAndMicrophone`) to Nimble's cross-platform `SitePermissionKind` list.
#[cfg_attr(not(target_os = "macos"), allow(dead_code))]
pub fn map_macos_media_capture_type(
    capture_type_raw: isize,
) -> Vec<crate::site_permissions::SitePermissionKind> {
    use crate::site_permissions::SitePermissionKind;
    match capture_type_raw {
        0 => vec![SitePermissionKind::Camera],
        1 => vec![SitePermissionKind::Microphone],
        2 => vec![SitePermissionKind::Camera, SitePermissionKind::Microphone],
        _ => Vec::new(),
    }
}

#[cfg(target_os = "windows")]
pub mod windows {
    use super::{map_windows_permission_kind, windows_vk_to_key_name};
    use crate::site_permissions::SitePermissionKind;
    use std::cell::RefCell;
    use std::collections::HashMap;
    use std::path::Path;
    use std::sync::{Mutex, OnceLock};
    use tauri::{AppHandle, Webview};
    use webview2_com::Microsoft::Web::WebView2::Win32::{
        COREWEBVIEW2_KEY_EVENT_KIND, COREWEBVIEW2_KEY_EVENT_KIND_KEY_DOWN,
        COREWEBVIEW2_KEY_EVENT_KIND_SYSTEM_KEY_DOWN, COREWEBVIEW2_MEMORY_USAGE_TARGET_LEVEL_LOW,
        COREWEBVIEW2_MEMORY_USAGE_TARGET_LEVEL_NORMAL, COREWEBVIEW2_PERMISSION_KIND,
        COREWEBVIEW2_PERMISSION_KIND_AUTOPLAY, COREWEBVIEW2_PERMISSION_KIND_CAMERA,
        COREWEBVIEW2_PERMISSION_KIND_CLIPBOARD_READ, COREWEBVIEW2_PERMISSION_KIND_GEOLOCATION,
        COREWEBVIEW2_PERMISSION_KIND_MICROPHONE, COREWEBVIEW2_PERMISSION_KIND_NOTIFICATIONS,
        COREWEBVIEW2_PERMISSION_STATE_ALLOW, COREWEBVIEW2_PERMISSION_STATE_DEFAULT,
        COREWEBVIEW2_PERMISSION_STATE_DENY, COREWEBVIEW2_PHYSICAL_KEY_STATUS,
        COREWEBVIEW2_WEB_RESOURCE_CONTEXT, COREWEBVIEW2_WEB_RESOURCE_CONTEXT_ALL,
        COREWEBVIEW2_WEB_RESOURCE_CONTEXT_DOCUMENT, COREWEBVIEW2_WEB_RESOURCE_CONTEXT_FETCH,
        COREWEBVIEW2_WEB_RESOURCE_CONTEXT_FONT, COREWEBVIEW2_WEB_RESOURCE_CONTEXT_IMAGE,
        COREWEBVIEW2_WEB_RESOURCE_CONTEXT_MEDIA, COREWEBVIEW2_WEB_RESOURCE_CONTEXT_PING,
        COREWEBVIEW2_WEB_RESOURCE_CONTEXT_SCRIPT, COREWEBVIEW2_WEB_RESOURCE_CONTEXT_STYLESHEET,
        COREWEBVIEW2_WEB_RESOURCE_CONTEXT_WEBSOCKET,
        COREWEBVIEW2_WEB_RESOURCE_CONTEXT_XML_HTTP_REQUEST,
        GetAvailableCoreWebView2BrowserVersionString, ICoreWebView2_2, ICoreWebView2_8,
        ICoreWebView2_13, ICoreWebView2_19, ICoreWebView2Deferral,
        ICoreWebView2PermissionRequestedEventArgs, ICoreWebView2PermissionRequestedEventArgs2,
        ICoreWebView2PermissionRequestedEventArgs3, ICoreWebView2Profile4, ICoreWebView2Settings2,
    };
    use webview2_com::{
        AcceleratorKeyPressedEventHandler, AddScriptToExecuteOnDocumentCreatedCompletedHandler,
        CallDevToolsProtocolMethodCompletedHandler, FocusChangedEventHandler,
        HistoryChangedEventHandler, PermissionRequestedEventHandler,
        SetPermissionStateCompletedHandler, SourceChangedEventHandler,
        WebMessageReceivedEventHandler, WebResourceRequestedEventHandler,
        ZoomFactorChangedEventHandler,
    };
    use windows::Data::Pdf::{PdfDocument, PdfPageRenderOptions};
    use windows::Storage::StorageFile;
    use windows::Storage::Streams::{DataReader, InMemoryRandomAccessStream};
    use windows::UI::Color;
    use windows::Win32::Foundation::HWND;
    use windows::Win32::Graphics::Gdi::{
        CombineRgn, CreateRectRgn, CreateRoundRectRgn, DeleteObject, HGDIOBJ, RGN_OR, SetWindowRgn,
    };
    use windows::Win32::System::Com::{
        COINIT_MULTITHREADED, CoInitializeEx, CoTaskMemFree, CoUninitialize,
    };
    use windows::Win32::UI::Input::KeyboardAndMouse::{
        GetKeyState, VK_CONTROL, VK_LWIN, VK_MENU, VK_RWIN, VK_SHIFT,
    };
    use windows::Win32::UI::WindowsAndMessaging::{
        HWND_BOTTOM, HWND_TOP, SWP_NOACTIVATE, SWP_NOMOVE, SWP_NOSIZE, SetWindowPos,
    };
    use windows_core::{BOOL, HSTRING, Interface, PCWSTR, PWSTR, w};

    #[derive(Debug, Default, Clone)]
    struct ShieldsScriptEntry {
        cache_key: Option<(crate::shields::BlockingLevel, String, String)>,
        script_id: Option<String>,
    }

    fn shields_script_cache() -> &'static Mutex<HashMap<String, ShieldsScriptEntry>> {
        static CACHE: OnceLock<Mutex<HashMap<String, ShieldsScriptEntry>>> = OnceLock::new();
        CACHE.get_or_init(|| Mutex::new(HashMap::new()))
    }

    pub fn clear_shields_script_cache(label: &str) {
        if let Ok(mut map) = shields_script_cache().lock() {
            map.remove(label);
        }
    }

    struct PendingWindowsPermission {
        tab_id: u64,
        args: ICoreWebView2PermissionRequestedEventArgs,
        deferral: ICoreWebView2Deferral,
    }

    thread_local! {
        static PENDING_WINDOWS_PERMISSIONS: RefCell<HashMap<u64, PendingWindowsPermission>> =
            RefCell::new(HashMap::new());
    }

    fn site_permission_to_webview2_kind(
        kind: SitePermissionKind,
    ) -> Option<COREWEBVIEW2_PERMISSION_KIND> {
        match kind {
            SitePermissionKind::Camera => Some(COREWEBVIEW2_PERMISSION_KIND_CAMERA),
            SitePermissionKind::Microphone => Some(COREWEBVIEW2_PERMISSION_KIND_MICROPHONE),
            SitePermissionKind::Location => Some(COREWEBVIEW2_PERMISSION_KIND_GEOLOCATION),
            SitePermissionKind::Notifications => Some(COREWEBVIEW2_PERMISSION_KIND_NOTIFICATIONS),
            SitePermissionKind::ClipboardRead => Some(COREWEBVIEW2_PERMISSION_KIND_CLIPBOARD_READ),
            SitePermissionKind::Autoplay => Some(COREWEBVIEW2_PERMISSION_KIND_AUTOPLAY),
            SitePermissionKind::Popups => None,
        }
    }

    /// Resolves a deferred Windows WebView2 permission request after the user responds
    /// in Nimble's `#permission-prompt` UI.
    pub fn resolve_permission_prompt(app: &AppHandle, id: u64, allow: bool) {
        let _ = app.run_on_main_thread(move || {
            let entry = PENDING_WINDOWS_PERMISSIONS.with(|cell| cell.borrow_mut().remove(&id));
            if let Some(pending) = entry {
                unsafe {
                    let state = if allow {
                        COREWEBVIEW2_PERMISSION_STATE_ALLOW
                    } else {
                        COREWEBVIEW2_PERMISSION_STATE_DENY
                    };
                    let _ = pending.args.SetState(state);
                    let _ = pending.deferral.Complete();
                }
            }
        });
    }

    /// Denies and completes any pending deferred WebView2 permission prompts owned by `tab_id`
    /// when that tab navigates away, unloads, or closes.
    pub fn clear_pending_permissions_for_tab(app: &AppHandle, tab_id: u64) {
        let _ = app.run_on_main_thread(move || {
            let removed: Vec<PendingWindowsPermission> = PENDING_WINDOWS_PERMISSIONS.with(|cell| {
                let mut map = cell.borrow_mut();
                let ids: Vec<u64> = map
                    .iter()
                    .filter_map(|(&id, entry)| (entry.tab_id == tab_id).then_some(id))
                    .collect();
                ids.into_iter().filter_map(|id| map.remove(&id)).collect()
            });
            for pending in removed {
                unsafe {
                    let _ = pending.args.SetState(COREWEBVIEW2_PERMISSION_STATE_DENY);
                    let _ = pending.deferral.Complete();
                }
            }
        });
    }

    /// Resets any legacy WebView2 profile-stored permission overrides for `host` back to
    /// `COREWEBVIEW2_PERMISSION_STATE_DEFAULT` so Nimble's `SitePermissionsStore` remains the
    /// single source of truth after toggling or resetting permissions in Site Info.
    pub fn clear_profile_permission_overrides(
        webview: &Webview,
        origin_or_host: &str,
        kind: Option<SitePermissionKind>,
    ) {
        let origins =
            if origin_or_host.starts_with("http://") || origin_or_host.starts_with("https://") {
                vec![origin_or_host.to_string()]
            } else {
                vec![
                    format!("https://{origin_or_host}"),
                    format!("http://{origin_or_host}"),
                ]
            };
        let kinds: Vec<COREWEBVIEW2_PERMISSION_KIND> = match kind {
            Some(k) => site_permission_to_webview2_kind(k).into_iter().collect(),
            None => vec![
                COREWEBVIEW2_PERMISSION_KIND_CAMERA,
                COREWEBVIEW2_PERMISSION_KIND_MICROPHONE,
                COREWEBVIEW2_PERMISSION_KIND_GEOLOCATION,
                COREWEBVIEW2_PERMISSION_KIND_NOTIFICATIONS,
                COREWEBVIEW2_PERMISSION_KIND_CLIPBOARD_READ,
                COREWEBVIEW2_PERMISSION_KIND_AUTOPLAY,
            ],
        };
        if kinds.is_empty() {
            return;
        }
        let _ = webview.with_webview(move |platform| unsafe {
            let Ok(core) = platform.controller().CoreWebView2() else {
                return;
            };
            let Ok(core13) = core.cast::<ICoreWebView2_13>() else {
                return;
            };
            let Ok(profile) = core13.Profile() else {
                return;
            };
            let Ok(profile4) = profile.cast::<ICoreWebView2Profile4>() else {
                return;
            };
            for origin in &origins {
                let wide_origin = HSTRING::from(origin.as_str());
                for &w2_kind in &kinds {
                    let done = SetPermissionStateCompletedHandler::create(Box::new(|_| Ok(())));
                    let _ = profile4.SetPermissionState(
                        w2_kind,
                        PCWSTR(wide_origin.as_ptr()),
                        COREWEBVIEW2_PERMISSION_STATE_DEFAULT,
                        &done,
                    );
                }
            }
        });
    }

    /// Returns a clean Chromium User-Agent matching the installed WebView2 runtime's exact
    /// major version (without the `Edg/...` token) so websites like Facebook never identify
    /// Nimble as Microsoft Edge.
    pub fn clean_user_agent() -> &'static str {
        static CLEAN_UA: OnceLock<String> = OnceLock::new();
        CLEAN_UA.get_or_init(|| {
            let major = unsafe {
                let mut ver_ptr = PWSTR::null();
                if GetAvailableCoreWebView2BrowserVersionString(PCWSTR::null(), &mut ver_ptr)
                    .is_ok()
                {
                    take_com_pwstr(ver_ptr).and_then(|v| {
                        let first = v.split('.').next()?.trim();
                        first.parse::<u32>().ok().map(|n| n.to_string())
                    })
                } else {
                    None
                }
            }
            .unwrap_or_else(|| "136".to_string());
            format!(
                "Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/{major}.0.0.0 Safari/537.36"
            )
        })
    }

    fn normalize_winrt_path(path: &Path) -> Result<String, String> {
        let resolved = std::fs::canonicalize(path).unwrap_or_else(|_| path.to_path_buf());
        let raw = resolved.to_string_lossy();
        let clean = raw.strip_prefix(r"\\?\").unwrap_or(&raw);
        if clean.is_empty() {
            return Err("empty PDF path".to_string());
        }
        Ok(clean.to_string())
    }

    /// Runs a WinRT closure on a dedicated MTA worker thread so the calling thread (especially
    /// Tauri/tao's STA main UI thread) NEVER has its COM apartment changed to MTA (`RPC_E_CHANGED_MODE`).
    fn run_on_winrt_mta_thread<T, F>(f: F) -> Result<T, String>
    where
        T: Send + 'static,
        F: FnOnce() -> Result<T, String> + Send + 'static,
    {
        std::thread::Builder::new()
            .name("nimble-winrt-pdf".into())
            .spawn(move || {
                let initialized = unsafe { CoInitializeEx(None, COINIT_MULTITHREADED).is_ok() };
                let result = f();
                if initialized {
                    unsafe { CoUninitialize() };
                }
                result
            })
            .map_err(|err| format!("failed to spawn WinRT PDF worker thread: {err}"))?
            .join()
            .map_err(|_| "WinRT PDF worker thread panicked".to_string())?
    }

    fn load_winrt_pdf_document(path: &Path) -> Result<PdfDocument, String> {
        let clean_path = normalize_winrt_path(path)?;
        let file = StorageFile::GetFileFromPathAsync(&HSTRING::from(clean_path))
            .map_err(|err| format!("WinRT StorageFile failed: {err}"))?
            .join()
            .map_err(|err| format!("WinRT StorageFile await failed: {err}"))?;
        PdfDocument::LoadFromFileAsync(&file)
            .map_err(|err| format!("WinRT PdfDocument failed: {err}"))?
            .join()
            .map_err(|err| format!("WinRT PdfDocument await failed: {err}"))
    }

    /// Probes the exact PDF page count using Windows' native `Windows.Data.Pdf` runtime
    /// on an isolated MTA worker thread (safe to call from the STA main thread during startup).
    pub fn pdf_page_count(path: &Path) -> Result<u32, String> {
        let target = path.to_path_buf();
        run_on_winrt_mta_thread(move || {
            let doc = load_winrt_pdf_document(&target)?;
            let count = doc
                .PageCount()
                .map_err(|err| format!("WinRT PdfDocument::PageCount failed: {err}"))?;
            Ok(count.max(1))
        })
    }

    /// Renders a 1-indexed PDF page to PNG bytes at the requested DPI using Windows' native
    /// `Windows.Data.Pdf` GPU/Direct2D rasterizer on an isolated MTA worker thread.
    pub fn render_pdf_page_png(path: &Path, page: u32, dpi: u32) -> Result<Vec<u8>, String> {
        let target = path.to_path_buf();
        run_on_winrt_mta_thread(move || {
            let doc = load_winrt_pdf_document(&target)?;
            let count = doc
                .PageCount()
                .map_err(|err| format!("WinRT PdfDocument::PageCount failed: {err}"))?;
            if count == 0 {
                return Err("PDF document has no pages".to_string());
            }
            let page_index = page.saturating_sub(1).min(count - 1);
            let pdf_page = doc
                .GetPage(page_index)
                .map_err(|err| format!("WinRT PdfDocument::GetPage failed: {err}"))?;
            let size = pdf_page
                .Size()
                .map_err(|err| format!("WinRT PdfPage::Size failed: {err}"))?;
            let scale = f64::from(dpi.clamp(72, 300)) / 96.0;
            let dest_w = (f64::from(size.Width) * scale).round().clamp(64.0, 4800.0) as u32;
            let opts = PdfPageRenderOptions::new()
                .map_err(|err| format!("WinRT PdfPageRenderOptions::new failed: {err}"))?;
            let _ = opts.SetDestinationWidth(dest_w);
            let _ = opts.SetBackgroundColor(Color {
                A: 255,
                R: 255,
                G: 255,
                B: 255,
            });

            let stream = InMemoryRandomAccessStream::new()
                .map_err(|err| format!("WinRT InMemoryRandomAccessStream::new failed: {err}"))?;
            pdf_page
                .RenderWithOptionsToStreamAsync(&stream, &opts)
                .map_err(|err| {
                    format!("WinRT PdfPage::RenderWithOptionsToStreamAsync failed: {err}")
                })?
                .join()
                .map_err(|err| format!("WinRT PDF render await failed: {err}"))?;

            let stream_size = stream
                .Size()
                .map_err(|err| format!("WinRT stream size failed: {err}"))?;
            let byte_len = u32::try_from(stream_size).map_err(|_| "rendered PDF page too large")?;
            if byte_len == 0 {
                return Err("rendered PDF page was empty".to_string());
            }
            let input = stream
                .GetInputStreamAt(0)
                .map_err(|err| format!("WinRT GetInputStreamAt failed: {err}"))?;
            let reader = DataReader::CreateDataReader(&input)
                .map_err(|err| format!("WinRT DataReader failed: {err}"))?;
            let loaded = reader
                .LoadAsync(byte_len)
                .map_err(|err| format!("WinRT DataReader::LoadAsync failed: {err}"))?
                .join()
                .map_err(|err| format!("WinRT DataReader await failed: {err}"))?;
            let mut bytes = vec![0u8; loaded as usize];
            reader
                .ReadBytes(&mut bytes)
                .map_err(|err| format!("WinRT DataReader::ReadBytes failed: {err}"))?;
            Ok(bytes)
        })
    }

    /// Performs a cache-bypassing reload on WebView2 via CDP `Page.reload({ignoreCache: true})`,
    /// falling back to `ICoreWebView2::Reload` if CDP returns an error.
    pub fn reload_bypass_cache(webview: &Webview) {
        let _ = webview.with_webview(|platform| unsafe {
            let Ok(core) = platform.controller().CoreWebView2() else {
                return;
            };
            let core_fallback = core.clone();
            let handler =
                CallDevToolsProtocolMethodCompletedHandler::create(Box::new(move |err_code, _| {
                    if err_code.is_err() {
                        let _ = core_fallback.Reload();
                    }
                    Ok(())
                }));
            if core
                .CallDevToolsProtocolMethod(
                    w!("Page.reload"),
                    w!(r#"{"ignoreCache":true}"#),
                    &handler,
                )
                .is_err()
            {
                let _ = core.Reload();
            }
        });
    }

    /// Captures a compact 16:10 JPEG thumbnail of a WebView2 content tab via CDP
    /// `Page.captureScreenshot`, storing it in `tab_preview` and optionally replying on `reply`.
    pub fn capture_tab_thumbnail_async(
        webview: &Webview,
        tab_id: u64,
        url: String,
        reply: Option<std::sync::mpsc::Sender<Option<String>>>,
    ) {
        if url.trim().is_empty() || url.starts_with("nimble://") {
            if let Some(tx) = reply {
                let _ = tx.send(None);
            }
            return;
        }
        let ticket = crate::tab_preview::begin_capture(tab_id, url);
        let reply_slot = std::sync::Arc::new(std::sync::Mutex::new(reply));
        let reply_err = reply_slot.clone();
        let dispatch_res = webview.with_webview(move |platform| unsafe {
            let Ok(core) = platform.controller().CoreWebView2() else {
                if let Ok(mut slot) = reply_slot.lock()
                    && let Some(tx) = slot.take()
                {
                    let _ = tx.send(None);
                }
                return;
            };
            let reply_cb = reply_slot.clone();
            let handler = CallDevToolsProtocolMethodCompletedHandler::create(Box::new(
                move |err_code, json| {
                    let tx = reply_cb.lock().ok().and_then(|mut slot| slot.take());
                    if err_code.is_err() || json.is_empty() {
                        if let Some(tx) = tx {
                            let _ = tx.send(None);
                        }
                        return Ok(());
                    }
                    tauri::async_runtime::spawn_blocking(move || {
                        use base64::Engine;
                        let encoded = serde_json::from_str::<serde_json::Value>(&json)
                            .ok()
                            .and_then(|v| {
                                v.get("data").and_then(|d| d.as_str()).map(str::to_string)
                            })
                            .and_then(|b64| {
                                base64::engine::general_purpose::STANDARD.decode(b64).ok()
                            })
                            .and_then(|raw| {
                                crate::tab_preview::reencode_image_bytes_thumbnail(&raw)
                            });
                        let encoded = ticket.finish(encoded);
                        if let Some(tx) = tx {
                            let _ = tx.send(encoded);
                        }
                    });
                    Ok(())
                },
            ));
            if core
                .CallDevToolsProtocolMethod(
                    w!("Page.captureScreenshot"),
                    w!(r#"{"format":"jpeg","quality":72}"#),
                    &handler,
                )
                .is_err()
                && let Ok(mut slot) = reply_slot.lock()
                && let Some(tx) = slot.take()
            {
                let _ = tx.send(None);
            }
        });
        if dispatch_res.is_err()
            && let Ok(mut slot) = reply_err.lock()
            && let Some(tx) = slot.take()
        {
            let _ = tx.send(None);
        }
    }

    /// Synchronizes Nimble Shields' DocumentStart scriptlet + Brave `adblock-rust` Pass 1/2
    /// cosmetic CSS & procedural runner on a Windows WebView2 content tab.
    pub fn sync_shields_script(
        webview: &Webview,
        label: &str,
        url: &str,
        level: crate::shields::BlockingLevel,
    ) {
        let host_key = crate::shields::host_from_url(url).unwrap_or_default();
        let fp = crate::adblock_engine::current_runtime()
            .map(|r| r.fingerprint.clone())
            .unwrap_or_default();
        let next_key = (level, host_key, fp);

        let prev_id = {
            let Ok(mut map) = shields_script_cache().lock() else {
                return;
            };
            let entry = map.entry(label.to_string()).or_default();
            if entry.cache_key.as_ref() == Some(&next_key) {
                return;
            }
            entry.cache_key = Some(next_key.clone());
            entry.script_id.take()
        };

        let label_owned = label.to_string();
        let script_src = if level == crate::shields::BlockingLevel::Off {
            Some(crate::shields::TEXT_SELECTION_HIGHLIGHT_JS.to_string())
        } else {
            let mut js = crate::shields::TEXT_SELECTION_HIGHLIGHT_JS.to_string();
            js.push('\n');
            js.push_str(&crate::shields::build_windows_document_start_js(url, level));
            Some(js)
        };

        let _ = webview.with_webview(move |platform| unsafe {
            let Ok(core) = platform.controller().CoreWebView2() else {
                return;
            };
            if let Some(old_id) = prev_id {
                let wide_id = HSTRING::from(old_id);
                let _ = core.RemoveScriptToExecuteOnDocumentCreated(PCWSTR(wide_id.as_ptr()));
            }
            if let Some(js) = script_src {
                let wide_js = HSTRING::from(js);
                let label_cb = label_owned.clone();
                let expected_key = next_key.clone();
                let handler = AddScriptToExecuteOnDocumentCreatedCompletedHandler::create(
                    Box::new(move |err_code, id| {
                        if err_code.is_ok()
                            && !id.is_empty()
                            && let Ok(mut map) = shields_script_cache().lock()
                            && let Some(entry) = map.get_mut(&label_cb)
                            && entry.cache_key.as_ref() == Some(&expected_key)
                        {
                            entry.script_id = Some(id);
                        }
                        Ok(())
                    }),
                );
                let _ =
                    core.AddScriptToExecuteOnDocumentCreated(PCWSTR(wide_js.as_ptr()), &handler);
            }
        });
    }

    /// Delivers Pass 2 dynamic generic cosmetic CSS selectors to a Windows WebView2 tab.
    pub fn apply_cosmetic_selectors(webview: &Webview, selectors: &[String]) {
        if selectors.is_empty() {
            return;
        }
        let Ok(json) = serde_json::to_string(selectors) else {
            return;
        };
        let js = format!(
            "if(window.__nimbleApplyCosmeticSelectors)window.__nimbleApplyCosmeticSelectors({json});"
        );
        let _ = webview.eval(&js);
    }

    unsafe fn take_com_pwstr(ptr: PWSTR) -> Option<String> {
        if ptr.is_null() {
            return None;
        }
        let text = unsafe { ptr.to_string().ok() };
        unsafe { CoTaskMemFree(Some(ptr.0.cast())) };
        text
    }

    type CornerClipKey = (i32, i32, i32, bool, bool);

    fn corner_clip_cache() -> &'static Mutex<HashMap<String, CornerClipKey>> {
        static CACHE: OnceLock<Mutex<HashMap<String, CornerClipKey>>> = OnceLock::new();
        CACHE.get_or_init(|| Mutex::new(HashMap::new()))
    }

    pub fn clear_content_corner_cache(label: &str) {
        if let Ok(mut map) = corner_clip_cache().lock() {
            map.remove(label);
        }
    }

    /// Clips a WebView2 child container `HWND` with top-left and/or top-right rounded corners
    /// matching Linux `.canvas-rim` (`22px` scaled to physical pixels), keeping bottom corners
    /// crisp and square. Caches the last applied key per webview label to skip redundant GDI work.
    pub fn apply_content_corner_clip(
        webview: &Webview,
        label: &str,
        phys_w: i32,
        phys_h: i32,
        radius_phys: i32,
        round_tl: bool,
        round_tr: bool,
    ) {
        let key = (phys_w, phys_h, radius_phys, round_tl, round_tr);
        if let Ok(mut cache) = corner_clip_cache().lock() {
            if cache.get(label).copied() == Some(key) {
                return;
            }
            cache.insert(label.to_string(), key);
        }
        let _ = webview.with_webview(move |platform| unsafe {
            let mut hwnd = HWND::default();
            if platform.controller().ParentWindow(&mut hwnd).is_err() || hwnd.0.is_null() {
                return;
            }
            if radius_phys <= 0 || (!round_tl && !round_tr) || phys_w <= 2 || phys_h <= 2 {
                let _ = SetWindowRgn(hwnd, None, true);
                return;
            }
            let r = radius_phys.min(phys_w / 2).min(phys_h / 2).max(1);
            let rgn = CreateRoundRectRgn(0, 0, phys_w + 1, phys_h + 1, r * 2, r * 2);
            if rgn.is_invalid() {
                return;
            }
            let bottom = CreateRectRgn(0, r, phys_w + 1, phys_h + 1);
            if !bottom.is_invalid() {
                let _ = CombineRgn(Some(rgn), Some(rgn), Some(bottom), RGN_OR);
                let _ = DeleteObject(HGDIOBJ(bottom.0));
            }
            if !round_tr {
                let top_right = CreateRectRgn(r, 0, phys_w + 1, r + 1);
                if !top_right.is_invalid() {
                    let _ = CombineRgn(Some(rgn), Some(rgn), Some(top_right), RGN_OR);
                    let _ = DeleteObject(HGDIOBJ(top_right.0));
                }
            }
            if !round_tl {
                let top_left = CreateRectRgn(0, 0, (phys_w - r).max(1), r + 1);
                if !top_left.is_invalid() {
                    let _ = CombineRgn(Some(rgn), Some(rgn), Some(top_left), RGN_OR);
                    let _ = DeleteObject(HGDIOBJ(top_left.0));
                }
            }
            if SetWindowRgn(hwnd, Some(rgn), true) == 0 {
                let _ = DeleteObject(HGDIOBJ(rgn.0));
            }
        });
    }

    /// Queries whether a WebView2 tab is currently playing document audio (used by the tab
    /// sleeper so media tabs are never unloaded on Windows).
    pub fn is_playing_audio(webview: &Webview) -> bool {
        let (tx, rx) = std::sync::mpsc::sync_channel(1);
        if webview
            .with_webview(move |platform| unsafe {
                let playing = platform
                    .controller()
                    .CoreWebView2()
                    .ok()
                    .and_then(|core| core.cast::<ICoreWebView2_8>().ok())
                    .map(|core8| {
                        let mut flag = BOOL::default();
                        core8.IsDocumentPlayingAudio(&mut flag).is_ok() && flag.as_bool()
                    })
                    .unwrap_or(false);
                let _ = tx.send(playing);
            })
            .is_err()
        {
            return false;
        }
        rx.recv_timeout(std::time::Duration::from_millis(120))
            .unwrap_or(false)
    }

    pub fn raise_webview_to_top(webview: &Webview) {
        let _ = webview.with_webview(|platform| unsafe {
            let mut hwnd = HWND::default();
            if platform.controller().ParentWindow(&mut hwnd).is_ok() && !hwnd.0.is_null() {
                let _ = SetWindowPos(
                    hwnd,
                    Some(HWND_TOP),
                    0,
                    0,
                    0,
                    0,
                    SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE,
                );
            }
        });
    }

    pub fn lower_webview_to_bottom(webview: &Webview) {
        let _ = webview.with_webview(|platform| unsafe {
            let mut hwnd = HWND::default();
            if platform.controller().ParentWindow(&mut hwnd).is_ok() && !hwnd.0.is_null() {
                let _ = SetWindowPos(
                    hwnd,
                    Some(HWND_BOTTOM),
                    0,
                    0,
                    0,
                    0,
                    SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE,
                );
            }
        });
    }

    pub fn navigate_back(webview: &Webview) {
        let _ = webview.with_webview(|platform| unsafe {
            if let Ok(core) = platform.controller().CoreWebView2() {
                let _ = core.GoBack();
            }
        });
    }

    pub fn navigate_forward(webview: &Webview) {
        let _ = webview.with_webview(|platform| unsafe {
            if let Ok(core) = platform.controller().CoreWebView2() {
                let _ = core.GoForward();
            }
        });
    }

    pub fn stop_loading(webview: &Webview) {
        let _ = webview.with_webview(|platform| unsafe {
            if let Ok(core) = platform.controller().CoreWebView2() {
                let _ = core.Stop();
            }
        });
    }

    pub fn set_muted(webview: &Webview, muted: bool) {
        let _ = webview.with_webview(move |platform| unsafe {
            if let Ok(core) = platform.controller().CoreWebView2()
                && let Ok(core8) = core.cast::<ICoreWebView2_8>()
            {
                let _ = core8.SetIsMuted(muted);
            }
        });
    }

    /// Hints WebView2 to shed decoded caches, idle V8 heaps, and GPU tile buffers when a tab is
    /// hidden (`low = true`) and restore normal memory budgets when visible (`low = false`),
    /// without discarding DOM state or interrupting background audio/downloads.
    pub fn set_memory_usage_low(webview: &Webview, low: bool) {
        let level = if low {
            COREWEBVIEW2_MEMORY_USAGE_TARGET_LEVEL_LOW
        } else {
            COREWEBVIEW2_MEMORY_USAGE_TARGET_LEVEL_NORMAL
        };
        let _ = webview.with_webview(move |platform| unsafe {
            if let Ok(core) = platform.controller().CoreWebView2()
                && let Ok(core19) = core.cast::<ICoreWebView2_19>()
            {
                let _ = core19.SetMemoryUsageTargetLevel(level);
            }
        });
    }

    pub fn sync_back_forward_state(app: &AppHandle, win: &str, tab_id: u64, webview: &Webview) {
        let app_h = app.clone();
        let win_l = win.to_string();
        let _ = webview.with_webview(move |platform| unsafe {
            if let Ok(core) = platform.controller().CoreWebView2() {
                let mut can_back = BOOL::default();
                let mut can_fwd = BOOL::default();
                let _ = core.CanGoBack(&mut can_back);
                let _ = core.CanGoForward(&mut can_fwd);
                let back = can_back.as_bool();
                let fwd = can_fwd.as_bool();
                tauri::async_runtime::spawn(async move {
                    crate::update_non_linux_back_forward(&app_h, &win_l, tab_id, back, fwd);
                });
            }
        });
    }

    /// Attaches native Win32 WebView2 focus, accelerator, zoom-sync, Shields network/script,
    /// and JS bridge (`WebMessageReceived`) hooks to a content WebView:
    /// - Clicking/focusing the webpage automatically dismisses any open floating toolbar.
    /// - Browser shortcuts (`Alt+S` for floating browser controls, `Ctrl+L`, `Ctrl+T`, `Ctrl+W`,
    ///   `Ctrl+R`, `Ctrl+F`, `F11`, `F12`, `Alt+Left/Right`, `Escape`, BetterMarks, etc.) are
    ///   intercepted natively and dispatched asynchronously (never re-entrantly blocking WebView2).
    /// - Native WebView2 zoom (`Ctrl+Scroll`/`Ctrl++`/`Ctrl+-`/`Ctrl+0`) syncs back to Nimble's
    ///   per-tab zoom state.
    /// - Nimble Shields blocks ad/tracker subresources via `WebResourceRequested`, injects
    ///   YouTube/cosmetic scriptlets at DocumentStart, and increments the per-tab Shields counter.
    /// - Find-in-Page match counts report cleanly back to Nimble's Find bar.
    pub fn attach_content_hooks(app: &AppHandle, win: &str, tab_id: u64, webview: &Webview) {
        let app_focus = app.clone();
        let win_focus = win.to_string();
        let app_keys = app.clone();
        let win_keys = win.to_string();
        let app_zoom = app.clone();
        let win_zoom = win.to_string();
        let app_req = app.clone();
        let win_req = win.to_string();
        let app_msg = app.clone();
        let win_msg = win.to_string();
        let app_src = app.clone();
        let win_src = win.to_string();
        let app_hist = app.clone();
        let win_hist = win.to_string();
        let app_perm = app.clone();
        let win_perm = win.to_string();
        let _ = webview.with_webview(move |platform| unsafe {
            let controller = platform.controller();

            let mut focus_token: i64 = 0;
            let focus_handler = FocusChangedEventHandler::create(Box::new(move |_, _| {
                let app_h = app_focus.clone();
                let win_l = win_focus.clone();
                tauri::async_runtime::spawn(async move {
                    crate::dismiss_tools_when_content_focused(&app_h, &win_l, tab_id);
                });
                Ok(())
            }));
            let _ = controller.add_GotFocus(&focus_handler, &mut focus_token);

            let mut zoom_token: i64 = 0;
            let zoom_handler = ZoomFactorChangedEventHandler::create(Box::new(move |sender, _| {
                if let Some(ctrl) = sender {
                    let mut factor: f64 = 1.0;
                    if ctrl.ZoomFactor(&mut factor).is_ok() && factor.is_finite() && factor > 0.05 {
                        let app_h = app_zoom.clone();
                        let win_l = win_zoom.clone();
                        tauri::async_runtime::spawn(async move {
                            crate::sync_non_linux_tab_zoom_factor(&app_h, &win_l, tab_id, factor);
                        });
                    }
                }
                Ok(())
            }));
            let _ = controller.add_ZoomFactorChanged(&zoom_handler, &mut zoom_token);

            let mut accel_token: i64 = 0;
            let accel_handler =
                AcceleratorKeyPressedEventHandler::create(Box::new(move |_, args| {
                    let Some(args) = args else {
                        return Ok(());
                    };
                    let mut kind = COREWEBVIEW2_KEY_EVENT_KIND::default();
                    if args.KeyEventKind(&mut kind).is_err() {
                        return Ok(());
                    }
                    if kind != COREWEBVIEW2_KEY_EVENT_KIND_KEY_DOWN
                        && kind != COREWEBVIEW2_KEY_EVENT_KIND_SYSTEM_KEY_DOWN
                    {
                        return Ok(());
                    }
                    let mut vk: u32 = 0;
                    if args.VirtualKey(&mut vk).is_err() {
                        return Ok(());
                    }
                    let Some(key_name) = windows_vk_to_key_name(vk) else {
                        return Ok(());
                    };
                    let mut phys = COREWEBVIEW2_PHYSICAL_KEY_STATUS::default();
                    let is_repeat =
                        args.PhysicalKeyStatus(&mut phys).is_ok() && phys.WasKeyDown.as_bool();
                    let ctrl = (GetKeyState(i32::from(VK_CONTROL.0)) as u16 & 0x8000) != 0;
                    let shift = (GetKeyState(i32::from(VK_SHIFT.0)) as u16 & 0x8000) != 0;
                    let alt = (GetKeyState(i32::from(VK_MENU.0)) as u16 & 0x8000) != 0;
                    let super_held = (GetKeyState(i32::from(VK_LWIN.0)) as u16 & 0x8000) != 0
                        || (GetKeyState(i32::from(VK_RWIN.0)) as u16 & 0x8000) != 0;

                    if crate::dispatch_non_linux_content_shortcut(
                        &app_keys, &win_keys, ctrl, shift, alt, super_held, key_name, is_repeat,
                    ) {
                        let _ = args.SetHandled(true);
                    }
                    Ok(())
                }));
            let _ = controller.add_AcceleratorKeyPressed(&accel_handler, &mut accel_token);

            if let Ok(core) = controller.CoreWebView2() {
                // 0. Ensure Microsoft Edge branding is stripped from WebView2's User-Agent.
                if let Ok(settings) = core.Settings()
                    && let Ok(settings2) = settings.cast::<ICoreWebView2Settings2>()
                {
                    let mut ua_ptr = PWSTR::null();
                    if settings2.UserAgent(&mut ua_ptr).is_ok()
                        && let Some(raw_ua) = take_com_pwstr(ua_ptr)
                        && (raw_ua.contains("Edg/")
                            || raw_ua.contains("EdgA/")
                            || raw_ua.contains("EdgiOS/"))
                    {
                        let cleaned = super::strip_edge_from_user_agent(&raw_ua);
                        let wide = HSTRING::from(cleaned);
                        let _ = settings2.SetUserAgent(PCWSTR(wide.as_ptr()));
                    }
                }

                // 1. Nimble Shields network subresource blocker (HTTP/HTTPS only so `data:`,
                //    `blob:`, `about:`, and `file:` never incur cross-process IPC).
                let _ = core.AddWebResourceRequestedFilter(
                    w!("https://*"),
                    COREWEBVIEW2_WEB_RESOURCE_CONTEXT_ALL,
                );
                let _ = core.AddWebResourceRequestedFilter(
                    w!("http://*"),
                    COREWEBVIEW2_WEB_RESOURCE_CONTEXT_ALL,
                );
                let core_for_resp = core.clone();
                let mut req_token: i64 = 0;
                let req_handler =
                    WebResourceRequestedEventHandler::create(Box::new(move |_, args| {
                        let Some(args) = args else {
                            return Ok(());
                        };
                        let mut ctx = COREWEBVIEW2_WEB_RESOURCE_CONTEXT::default();
                        let _ = args.ResourceContext(&mut ctx);
                        if ctx == COREWEBVIEW2_WEB_RESOURCE_CONTEXT_DOCUMENT {
                            return Ok(());
                        }
                        // Fast-path skip COM Request/Uri calls entirely when Shields is off for this tab.
                        if !crate::is_windows_shields_enabled_fast(tab_id) {
                            return Ok(());
                        }
                        let Ok(request) = args.Request() else {
                            return Ok(());
                        };
                        let mut uri_ptr = PWSTR::null();
                        if request.Uri(&mut uri_ptr).is_err() {
                            return Ok(());
                        }
                        let Some(req_uri) = take_com_pwstr(uri_ptr) else {
                            return Ok(());
                        };
                        let req_type = match ctx {
                            COREWEBVIEW2_WEB_RESOURCE_CONTEXT_SCRIPT => "script",
                            COREWEBVIEW2_WEB_RESOURCE_CONTEXT_IMAGE => "image",
                            COREWEBVIEW2_WEB_RESOURCE_CONTEXT_STYLESHEET => "stylesheet",
                            COREWEBVIEW2_WEB_RESOURCE_CONTEXT_XML_HTTP_REQUEST
                            | COREWEBVIEW2_WEB_RESOURCE_CONTEXT_FETCH => "xmlhttprequest",
                            COREWEBVIEW2_WEB_RESOURCE_CONTEXT_MEDIA => "media",
                            COREWEBVIEW2_WEB_RESOURCE_CONTEXT_FONT => "font",
                            COREWEBVIEW2_WEB_RESOURCE_CONTEXT_PING => "ping",
                            COREWEBVIEW2_WEB_RESOURCE_CONTEXT_WEBSOCKET => "websocket",
                            _ => "other",
                        };
                        match crate::evaluate_windows_shields_request_fast(
                            tab_id, &req_uri, req_type,
                        ) {
                            crate::adblock_engine::NetworkDecision::Allow => {}
                            crate::adblock_engine::NetworkDecision::Redirect {
                                matched_domain,
                                data_url,
                            } => {
                                if let Ok(core2) = core_for_resp.cast::<ICoreWebView2_2>()
                                    && let Ok(env) = core2.Environment()
                                {
                                    if let Some((mime, body)) =
                                        crate::adblock_engine::decode_redirect_data_url(&data_url)
                                    {
                                        let stream =
                                            windows::Win32::UI::Shell::SHCreateMemStream(Some(
                                                &body,
                                            ));
                                        let headers = HSTRING::from(format!(
                                            "Content-Type: {mime}\r\nAccess-Control-Allow-Origin: *\r\n"
                                        ));
                                        if let Ok(resp) = env.CreateWebResourceResponse(
                                            stream.as_ref(),
                                            200,
                                            w!("OK"),
                                            PCWSTR(headers.as_ptr()),
                                        ) {
                                            let _ = args.SetResponse(&resp);
                                        }
                                    } else if let Ok(resp) = env.CreateWebResourceResponse(
                                        None,
                                        403,
                                        w!("Blocked"),
                                        w!("Content-Type: text/plain\r\n"),
                                    ) {
                                        let _ = args.SetResponse(&resp);
                                    }
                                }
                                let app_h = app_req.clone();
                                let win_l = win_req.clone();
                                tauri::async_runtime::spawn(async move {
                                    crate::record_non_linux_tab_shields_block(
                                        &app_h,
                                        &win_l,
                                        tab_id,
                                        &matched_domain,
                                    );
                                });
                            }
                            crate::adblock_engine::NetworkDecision::Block { matched_domain } => {
                                if let Ok(core2) = core_for_resp.cast::<ICoreWebView2_2>()
                                    && let Ok(env) = core2.Environment()
                                    && let Ok(resp) = env.CreateWebResourceResponse(
                                        None,
                                        403,
                                        w!("Blocked"),
                                        w!("Content-Type: text/plain\r\n"),
                                    )
                                {
                                    let _ = args.SetResponse(&resp);
                                }
                                let app_h = app_req.clone();
                                let win_l = win_req.clone();
                                tauri::async_runtime::spawn(async move {
                                    crate::record_non_linux_tab_shields_block(
                                        &app_h,
                                        &win_l,
                                        tab_id,
                                        &matched_domain,
                                    );
                                });
                            }
                        }
                        Ok(())
                    }));
                let _ = core.add_WebResourceRequested(&req_handler, &mut req_token);

                // 2. WebMessageReceived bridge for Shields reports + Find-in-Page match counters.
                let mut msg_token: i64 = 0;
                let msg_handler =
                    WebMessageReceivedEventHandler::create(Box::new(move |_, args| {
                        let Some(args) = args else {
                            return Ok(());
                        };
                        let mut msg_ptr = PWSTR::null();
                        if args.TryGetWebMessageAsString(&mut msg_ptr).is_err() {
                            return Ok(());
                        }
                        let Some(msg) = take_com_pwstr(msg_ptr) else {
                            return Ok(());
                        };
                        if let Some(payload) = msg.strip_prefix("__nimble_shields__:") {
                            let clean = payload.trim().to_string();
                            let app_h = app_msg.clone();
                            let win_l = win_msg.clone();
                            tauri::async_runtime::spawn(async move {
                                crate::handle_windows_shields_message(
                                    &app_h, &win_l, tab_id, &clean,
                                );
                            });
                        } else if let Some(rest) = msg.strip_prefix("__nimble_find__:") {
                            let mut parts = rest.split(':');
                            if let (Some(a), Some(t)) = (parts.next(), parts.next())
                                && let (Ok(active), Ok(total)) =
                                    (a.parse::<u32>(), t.parse::<u32>())
                            {
                                let app_h = app_msg.clone();
                                let win_l = win_msg.clone();
                                tauri::async_runtime::spawn(async move {
                                    crate::update_non_linux_find_matches(
                                        &app_h, &win_l, tab_id, active, total,
                                    );
                                });
                            }
                        }
                        Ok(())
                    }));
                let _ = core.add_WebMessageReceived(&msg_handler, &mut msg_token);

                // 3. SPA URL sync (`history.pushState` / `replaceState` / hash changes on YouTube,
                //    GitHub, Claude, etc.) matching Linux WebKitGTK `notify::uri`.
                let mut src_token: i64 = 0;
                let src_handler = SourceChangedEventHandler::create(Box::new(move |sender, _| {
                    if let Some(core_sender) = sender {
                        let mut uri_ptr = PWSTR::null();
                        if core_sender.Source(&mut uri_ptr).is_ok()
                            && let Some(uri) = take_com_pwstr(uri_ptr)
                        {
                            let app_h = app_src.clone();
                            let win_l = win_src.clone();
                            tauri::async_runtime::spawn(async move {
                                crate::handle_windows_source_changed(&app_h, &win_l, tab_id, &uri);
                            });
                        }
                    }
                    Ok(())
                }));
                let _ = core.add_SourceChanged(&src_handler, &mut src_token);

                // 4. Instant Back/Forward button state sync on both full and SPA navigations.
                let mut hist_token: i64 = 0;
                let hist_handler =
                    HistoryChangedEventHandler::create(Box::new(move |sender, _| {
                        if let Some(core_sender) = sender {
                            let mut can_back = BOOL::default();
                            let mut can_fwd = BOOL::default();
                            let _ = core_sender.CanGoBack(&mut can_back);
                            let _ = core_sender.CanGoForward(&mut can_fwd);
                            let back = can_back.as_bool();
                            let fwd = can_fwd.as_bool();
                            let app_h = app_hist.clone();
                            let win_l = win_hist.clone();
                            tauri::async_runtime::spawn(async move {
                                crate::update_non_linux_back_forward(
                                    &app_h, &win_l, tab_id, back, fwd,
                                );
                            });
                        }
                        Ok(())
                    }));
                let _ = core.add_HistoryChanged(&hist_handler, &mut hist_token);

                // 5. Site Permissions parity (`Camera`, `Microphone`, `Location`, `Notifications`,
                //    `Autoplay`, `Clipboard`) routed through Nimble's `SitePermissionsStore` and
                //    pill-styled `#permission-prompt` instead of Edge's built-in dialog.
                let mut perm_token: i64 = 0;
                let perm_handler =
                    PermissionRequestedEventHandler::create(Box::new(move |_sender, args| {
                        let Some(args) = args else {
                            return Ok(());
                        };
                        let mut kind = COREWEBVIEW2_PERMISSION_KIND::default();
                        if args.PermissionKind(&mut kind).is_err() {
                            let _ = args.SetState(COREWEBVIEW2_PERMISSION_STATE_DENY);
                            return Ok(());
                        }
                        // Keep Nimble's `SitePermissionsStore` as the single source of truth
                        // so resetting or changing permissions in Site Info always takes effect.
                        if let Ok(args3) = args.cast::<ICoreWebView2PermissionRequestedEventArgs3>()
                        {
                            let _ = args3.SetSavesInProfile(false);
                        }
                        let Some(site_kind) = map_windows_permission_kind(kind.0) else {
                            // Fail closed for unmapped WebView2 permission kinds (e.g. sensors,
                            // MIDI SysEx, local fonts, file read/write, window management) so
                            // no sensitive capability can ever be silently granted.
                            let _ = args.SetState(COREWEBVIEW2_PERMISSION_STATE_DENY);
                            if let Ok(args2) =
                                args.cast::<ICoreWebView2PermissionRequestedEventArgs2>()
                            {
                                let _ = args2.SetHandled(true);
                            }
                            return Ok(());
                        };

                        let mut uri_ptr = PWSTR::null();
                        let req_uri = if args.Uri(&mut uri_ptr).is_ok() {
                            take_com_pwstr(uri_ptr)
                        } else {
                            None
                        };
                        // Never substitute the top page for an unknown requesting frame.
                        let raw_url = req_uri.unwrap_or_default();

                        if site_kind == SitePermissionKind::Autoplay {
                            let blocked =
                                crate::should_block_site_autoplay(&app_perm, &win_perm, &raw_url);
                            let _ = args.SetState(if blocked {
                                COREWEBVIEW2_PERMISSION_STATE_DENY
                            } else {
                                COREWEBVIEW2_PERMISSION_STATE_ALLOW
                            });
                            if let Ok(args2) =
                                args.cast::<ICoreWebView2PermissionRequestedEventArgs2>()
                            {
                                let _ = args2.SetHandled(true);
                            }
                            return Ok(());
                        }

                        match crate::decide_site_permission_request(
                            &app_perm,
                            &win_perm,
                            tab_id,
                            &raw_url,
                            vec![site_kind],
                        ) {
                            crate::SitePermissionOutcome::Allow => {
                                let _ = args.SetState(COREWEBVIEW2_PERMISSION_STATE_ALLOW);
                                if let Ok(args2) =
                                    args.cast::<ICoreWebView2PermissionRequestedEventArgs2>()
                                {
                                    let _ = args2.SetHandled(true);
                                }
                            }
                            crate::SitePermissionOutcome::Deny => {
                                let _ = args.SetState(COREWEBVIEW2_PERMISSION_STATE_DENY);
                                if let Ok(args2) =
                                    args.cast::<ICoreWebView2PermissionRequestedEventArgs2>()
                                {
                                    let _ = args2.SetHandled(true);
                                }
                            }
                            crate::SitePermissionOutcome::Prompt(prompt) => {
                                if let Ok(deferral) = args.GetDeferral() {
                                    if let Ok(args2) =
                                        args.cast::<ICoreWebView2PermissionRequestedEventArgs2>()
                                    {
                                        let _ = args2.SetHandled(true);
                                    }
                                    let prompt_id = prompt.id;
                                    PENDING_WINDOWS_PERMISSIONS.with(|cell| {
                                        cell.borrow_mut().insert(
                                            prompt_id,
                                            PendingWindowsPermission {
                                                tab_id,
                                                args: args.clone(),
                                                deferral,
                                            },
                                        );
                                    });
                                    let app_h = app_perm.clone();
                                    let win_l = win_perm.clone();
                                    tauri::async_runtime::spawn(async move {
                                        crate::enqueue_pending_permission_prompt(
                                            &app_h, &win_l, prompt,
                                        );
                                    });
                                } else {
                                    let _ = args.SetState(COREWEBVIEW2_PERMISSION_STATE_DENY);
                                }
                            }
                        }
                        Ok(())
                    }));
                let _ = core.add_PermissionRequested(&perm_handler, &mut perm_token);
            }
        });
    }
}

#[cfg(target_os = "macos")]
pub use macos::capture_tab_thumbnail_async;
#[cfg(target_os = "windows")]
pub use windows::capture_tab_thumbnail_async;

#[cfg(target_os = "macos")]
pub mod macos {
    use super::{build_media_mute_js, macos_key_to_key_name, map_macos_media_capture_type};
    use block2::{Block, RcBlock};
    use objc2::rc::Retained;
    use objc2::runtime::{AnyObject, NSObject, NSObjectProtocol, ProtocolObject, Sel};
    use objc2::{DefinedClass, MainThreadMarker, MainThreadOnly, define_class, msg_send, sel};
    use objc2_app_kit::{NSEvent, NSEventMask, NSEventModifierFlags, NSView, NSWindowOrderingMode};
    use objc2_quartz_core::CACornerMask;
    use objc2_web_kit::{
        WKFrameInfo, WKInactiveSchedulingPolicy, WKMediaCaptureType, WKPermissionDecision,
        WKSecurityOrigin, WKUIDelegate, WKWebView,
    };
    use std::cell::RefCell;
    use std::collections::HashMap;
    use std::ptr::NonNull;
    use std::sync::atomic::{AtomicBool, Ordering};
    use std::sync::{Mutex, OnceLock};
    use tauri::{AppHandle, Manager, Webview};

    struct PendingMacosPermission {
        tab_id: u64,
        decision_handler: Option<RcBlock<dyn Fn(WKPermissionDecision)>>,
    }

    impl PendingMacosPermission {
        fn finish(&mut self, decision: WKPermissionDecision) {
            if let Some(handler) = self.decision_handler.take() {
                handler.call((decision,));
            }
        }
    }

    impl Drop for PendingMacosPermission {
        fn drop(&mut self) {
            // Apple WebKit requires every WKUIDelegate decisionHandler to be invoked
            // before deallocation; default to Deny if dropped unexpectedly.
            self.finish(WKPermissionDecision::Deny);
        }
    }

    struct NimbleMacUIDelegateIvars {
        app: AppHandle,
        win: String,
        tab_id: u64,
        original: Option<Retained<ProtocolObject<dyn WKUIDelegate>>>,
    }

    define_class!(
        #[unsafe(super(NSObject))]
        #[thread_kind = MainThreadOnly]
        #[ivars = NimbleMacUIDelegateIvars]
        struct NimbleMacUIDelegate;

        unsafe impl NSObjectProtocol for NimbleMacUIDelegate {}

        impl NimbleMacUIDelegate {
            #[unsafe(method(respondsToSelector:))]
            fn __nimble_responds_to_selector(&self, selector: Sel) -> bool {
                let super_responds: bool =
                    unsafe { msg_send![super(self), respondsToSelector: selector] };
                if super_responds {
                    true
                } else if let Some(orig) = &self.ivars().original {
                    unsafe { msg_send![&**orig, respondsToSelector: selector] }
                } else {
                    false
                }
            }

            #[unsafe(method(forwardingTargetForSelector:))]
            fn __nimble_forwarding_target(&self, selector: Sel) -> *mut AnyObject {
                if let Some(orig) = &self.ivars().original {
                    let handles: bool =
                        unsafe { msg_send![&**orig, respondsToSelector: selector] };
                    if handles {
                        let any_ref: &AnyObject = (**orig).as_ref();
                        std::ptr::from_ref(any_ref).cast_mut()
                    } else {
                        std::ptr::null_mut()
                    }
                } else {
                    std::ptr::null_mut()
                }
            }
        }

        unsafe impl WKUIDelegate for NimbleMacUIDelegate {
            #[unsafe(method(webView:requestMediaCapturePermissionForOrigin:initiatedByFrame:type:decisionHandler:))]
            fn __nimble_request_media_capture_permission(
                &self,
                _web_view: &WKWebView,
                origin: &WKSecurityOrigin,
                frame: &WKFrameInfo,
                capture_type: WKMediaCaptureType,
                decision_handler: &Block<dyn Fn(WKPermissionDecision)>,
            ) {
                let ivars = self.ivars();
                let host = unsafe { origin.host().to_string() };
                let scheme = unsafe { origin.protocol().to_string() };
                let port = unsafe { origin.port() };
                let host = if host.contains(':') && !host.starts_with('[') {
                    format!("[{host}]")
                } else {
                    host
                };
                let raw_url = if !unsafe { frame.isMainFrame() } || host.is_empty() {
                    String::new()
                } else if port == 0 {
                    format!("{scheme}://{host}")
                } else {
                    format!("{scheme}://{host}:{port}")
                };
                let requested = map_macos_media_capture_type(capture_type.0);
                match crate::decide_site_permission_request(
                    &ivars.app,
                    &ivars.win,
                    ivars.tab_id,
                    &raw_url,
                    requested,
                ) {
                    crate::SitePermissionOutcome::Allow => {
                        decision_handler.call((WKPermissionDecision::Grant,));
                    }
                    crate::SitePermissionOutcome::Deny => {
                        decision_handler.call((WKPermissionDecision::Deny,));
                    }
                    crate::SitePermissionOutcome::Prompt(prompt) => {
                        let prompt_id = prompt.id;
                        let copied = decision_handler.copy();
                        PENDING_MACOS_PERMISSIONS.with(|cell| {
                            cell.borrow_mut().insert(
                                prompt_id,
                                PendingMacosPermission {
                                    tab_id: ivars.tab_id,
                                    decision_handler: Some(copied),
                                },
                            );
                        });
                        let app_h = ivars.app.clone();
                        let win_l = ivars.win.clone();
                        tauri::async_runtime::spawn(async move {
                            crate::enqueue_pending_permission_prompt(&app_h, &win_l, prompt);
                        });
                    }
                }
            }
        }
    );

    impl NimbleMacUIDelegate {
        fn new(
            mtm: MainThreadMarker,
            app: AppHandle,
            win: String,
            tab_id: u64,
            original: Option<Retained<ProtocolObject<dyn WKUIDelegate>>>,
        ) -> Retained<Self> {
            let delegate = mtm.alloc::<Self>().set_ivars(NimbleMacUIDelegateIvars {
                app,
                win,
                tab_id,
                original,
            });
            unsafe { msg_send![super(delegate), init] }
        }
    }

    thread_local! {
        static PENDING_MACOS_PERMISSIONS: RefCell<HashMap<u64, PendingMacosPermission>> =
            RefCell::new(HashMap::new());
        static MACOS_UI_DELEGATES: RefCell<HashMap<String, Retained<NimbleMacUIDelegate>>> =
            RefCell::new(HashMap::new());
    }

    /// Resolves a deferred macOS `WKWebView` media capture permission request after the user
    /// clicks Allow, Block, or Dismiss in Nimble's `#permission-prompt` UI.
    pub fn resolve_permission_prompt(app: &AppHandle, id: u64, allow: bool) {
        let _ = app.run_on_main_thread(move || {
            let entry = PENDING_MACOS_PERMISSIONS.with(|cell| cell.borrow_mut().remove(&id));
            if let Some(mut pending) = entry {
                pending.finish(if allow {
                    WKPermissionDecision::Grant
                } else {
                    WKPermissionDecision::Deny
                });
            }
        });
    }

    /// Denies and releases any pending macOS media capture permission prompts for `tab_id`.
    pub fn clear_pending_permissions_for_tab(app: &AppHandle, tab_id: u64) {
        let _ = app.run_on_main_thread(move || {
            let removed: Vec<PendingMacosPermission> = PENDING_MACOS_PERMISSIONS.with(|cell| {
                let mut map = cell.borrow_mut();
                let ids: Vec<u64> = map
                    .iter()
                    .filter_map(|(&id, entry)| (entry.tab_id == tab_id).then_some(id))
                    .collect();
                ids.into_iter().filter_map(|id| map.remove(&id)).collect()
            });
            for mut pending in removed {
                pending.finish(WKPermissionDecision::Deny);
            }
        });
    }

    /// Releases the strongly retained forwarding `WKUIDelegate` when a content tab closes.
    pub fn clear_content_delegate(app: &AppHandle, label: &str) {
        let owned = label.to_string();
        let _ = app.run_on_main_thread(move || {
            MACOS_UI_DELEGATES.with(|cell| {
                cell.borrow_mut().remove(&owned);
            });
        });
    }

    static SHORTCUT_MONITOR_INSTALLED: AtomicBool = AtomicBool::new(false);

    type MacCornerClipKey = (i32, bool, bool);

    fn corner_clip_cache() -> &'static Mutex<HashMap<String, MacCornerClipKey>> {
        static CACHE: OnceLock<Mutex<HashMap<String, MacCornerClipKey>>> = OnceLock::new();
        CACHE.get_or_init(|| Mutex::new(HashMap::new()))
    }

    pub fn clear_content_corner_cache(label: &str) {
        if let Ok(mut map) = corner_clip_cache().lock() {
            map.remove(label);
        }
    }

    /// Applies Core Animation GPU-accelerated rounded top corners to a `WKWebView` matching
    /// Linux `.canvas-rim` (`22px` logical, single pane or split-view outer corner, square fullscreen).
    pub fn apply_content_corner_clip(
        webview: &Webview,
        label: &str,
        radius_logical: f64,
        round_tl: bool,
        round_tr: bool,
    ) {
        let key = (radius_logical.round() as i32, round_tl, round_tr);
        if let Ok(mut cache) = corner_clip_cache().lock() {
            if cache.get(label).copied() == Some(key) {
                return;
            }
            cache.insert(label.to_string(), key);
        }
        let _ = webview.with_webview(move |platform| unsafe {
            let ptr = platform.inner().cast::<NSView>();
            if let Some(view) = ptr.as_ref() {
                view.setWantsLayer(true);
                if let Some(layer) = view.layer() {
                    if radius_logical <= 0.0 || (!round_tl && !round_tr) {
                        layer.setCornerRadius(0.0);
                        layer.setMasksToBounds(false);
                    } else {
                        let flipped = layer.isGeometryFlipped();
                        let mut mask = CACornerMask::empty();
                        if round_tl {
                            mask |= if flipped {
                                CACornerMask::LayerMinXMinYCorner
                            } else {
                                CACornerMask::LayerMinXMaxYCorner
                            };
                        }
                        if round_tr {
                            mask |= if flipped {
                                CACornerMask::LayerMaxXMinYCorner
                            } else {
                                CACornerMask::LayerMaxXMaxYCorner
                            };
                        }
                        layer.setMaskedCorners(mask);
                        layer.setCornerRadius(radius_logical);
                        layer.setMasksToBounds(true);
                    }
                }
            }
        });
    }

    pub fn raise_webview_to_top(webview: &Webview) {
        let _ = webview.with_webview(|platform| unsafe {
            let ptr = platform.inner().cast::<NSView>();
            if let Some(view) = ptr.as_ref()
                && let Some(superview) = view.superview()
            {
                superview.addSubview_positioned_relativeTo(view, NSWindowOrderingMode::Above, None);
            }
        });
    }

    pub fn lower_webview_to_bottom(webview: &Webview) {
        let _ = webview.with_webview(|platform| unsafe {
            let ptr = platform.inner().cast::<NSView>();
            if let Some(view) = ptr.as_ref()
                && let Some(superview) = view.superview()
            {
                superview.addSubview_positioned_relativeTo(view, NSWindowOrderingMode::Below, None);
            }
        });
    }

    pub fn navigate_back(webview: &Webview) {
        let _ = webview.with_webview(|platform| unsafe {
            let ptr = platform.inner().cast::<WKWebView>();
            if let Some(wk) = ptr.as_ref()
                && wk.canGoBack()
            {
                let _ = wk.goBack();
            }
        });
    }

    pub fn navigate_forward(webview: &Webview) {
        let _ = webview.with_webview(|platform| unsafe {
            let ptr = platform.inner().cast::<WKWebView>();
            if let Some(wk) = ptr.as_ref()
                && wk.canGoForward()
            {
                let _ = wk.goForward();
            }
        });
    }

    pub fn stop_loading(webview: &Webview) {
        let _ = webview.with_webview(|platform| unsafe {
            let ptr = platform.inner().cast::<WKWebView>();
            if let Some(wk) = ptr.as_ref() {
                wk.stopLoading();
            }
        });
    }

    pub fn reload_from_origin(webview: &Webview) {
        let _ = webview.with_webview(|platform| unsafe {
            let ptr = platform.inner().cast::<WKWebView>();
            if let Some(wk) = ptr.as_ref() {
                let _ = wk.reloadFromOrigin();
            }
        });
    }

    pub fn set_muted(webview: &Webview, muted: bool) {
        let _ = webview.eval(build_media_mute_js(muted));
    }

    /// Queries whether a `WKWebView` tab is currently playing audio (used by the tab
    /// sleeper and Task Manager so active media tabs are never unloaded on macOS).
    pub fn is_playing_audio(webview: &Webview) -> bool {
        let (tx, rx) = std::sync::mpsc::sync_channel(1);
        if webview
            .with_webview(move |platform| unsafe {
                let ptr = platform.inner().cast::<WKWebView>();
                let playing = ptr.as_ref().is_some_and(|wk| {
                    if wk.respondsToSelector(sel!(_isPlayingAudio)) {
                        objc2::msg_send![wk, _isPlayingAudio]
                    } else {
                        false
                    }
                });
                let _ = tx.send(playing);
            })
            .is_err()
        {
            return false;
        }
        rx.recv_timeout(std::time::Duration::from_millis(120))
            .unwrap_or(false)
    }

    /// Queries the underlying `WebContent` helper process ID backing a `WKWebView` tab.
    pub fn web_process_pid(webview: &Webview) -> Option<u32> {
        let (tx, rx) = std::sync::mpsc::sync_channel(1);
        if webview
            .with_webview(move |platform| unsafe {
                let ptr = platform.inner().cast::<WKWebView>();
                let pid = ptr.as_ref().and_then(|wk| {
                    if wk.respondsToSelector(sel!(_webProcessIdentifier)) {
                        let raw: i32 = objc2::msg_send![wk, _webProcessIdentifier];
                        (raw > 0).then_some(raw as u32)
                    } else {
                        None
                    }
                });
                let _ = tx.send(pid);
            })
            .is_err()
        {
            return None;
        }
        rx.recv_timeout(std::time::Duration::from_millis(120))
            .ok()
            .flatten()
    }

    /// Capture a visible WKWebView using WebKit's native snapshot API. The thumbnail is
    /// encoded on a blocking worker after the AppKit image has been copied into bytes.
    pub fn capture_tab_thumbnail_async(
        webview: &Webview,
        tab_id: u64,
        url: String,
        reply: Option<std::sync::mpsc::Sender<Option<String>>>,
    ) {
        use objc2_app_kit::{NSBitmapImageFileType, NSBitmapImageRep, NSImage};
        use objc2_foundation::{NSDictionary, NSError, NSNumber};
        use objc2_web_kit::WKSnapshotConfiguration;

        let ticket = crate::tab_preview::begin_capture(tab_id, url);
        let _ = webview.with_webview(move |platform| unsafe {
            let ptr = platform.inner().cast::<WKWebView>();
            let Some(wk) = ptr.as_ref() else {
                return;
            };
            let Some(mtm) = MainThreadMarker::new() else {
                return;
            };
            let config = WKSnapshotConfiguration::new(mtm);
            config.setSnapshotWidth(Some(&NSNumber::numberWithDouble(600.0)));
            config.setAfterScreenUpdates(false);
            let job = RefCell::new(Some((ticket, reply)));
            let completion = RcBlock::new(move |image: *mut NSImage, _: *mut NSError| {
                let Some((ticket, reply)) = job.borrow_mut().take() else {
                    return;
                };
                let raw = image
                    .as_ref()
                    .and_then(NSImage::TIFFRepresentation)
                    .and_then(|tiff| NSBitmapImageRep::imageRepWithData(&tiff))
                    .and_then(|bitmap| {
                        bitmap.representationUsingType_properties(
                            NSBitmapImageFileType::PNG,
                            &NSDictionary::new(),
                        )
                    })
                    .map(|png| png.to_vec());
                tauri::async_runtime::spawn_blocking(move || {
                    let encoded = raw
                        .as_deref()
                        .and_then(crate::tab_preview::reencode_image_bytes_thumbnail);
                    let encoded = ticket.finish(encoded);
                    if let Some(tx) = reply {
                        let _ = tx.send(encoded);
                    }
                });
            });
            wk.takeSnapshotWithConfiguration_completionHandler(Some(&config), &completion);
        });
    }

    /// Returns `true` when AppKit reports that no part of `window` is visible on any
    /// display or Mission Control Space (`NSWindowOcclusionStateVisible` is clear).
    /// Split/side-by-side windows and windows on secondary monitors return `false`.
    pub fn is_window_occluded(app: &AppHandle, win_label: &str) -> bool {
        fn check_on_main(app: &AppHandle, win_label: &str) -> bool {
            let Some(window) = app.get_window(win_label) else {
                return false;
            };
            let Ok(raw) = window.ns_window() else {
                return false;
            };
            if raw.is_null() {
                return false;
            }
            unsafe {
                let ptr = raw.cast::<objc2_app_kit::NSWindow>();
                let Some(ns_win) = ptr.as_ref() else {
                    return false;
                };
                if !ns_win.respondsToSelector(sel!(occlusionState)) {
                    return false;
                }
                let state: usize = objc2::msg_send![ns_win, occlusionState];
                // NSWindowOcclusionStateVisible == 1 << 1
                (state & (1 << 1)) == 0
            }
        }

        if MainThreadMarker::new().is_some() {
            return check_on_main(app, win_label);
        }
        let (tx, rx) = std::sync::mpsc::sync_channel(1);
        let app_h = app.clone();
        let label = win_label.to_string();
        if app
            .run_on_main_thread(move || {
                let _ = tx.send(check_on_main(&app_h, &label));
            })
            .is_err()
        {
            return false;
        }
        rx.recv_timeout(std::time::Duration::from_millis(120))
            .unwrap_or(false)
    }

    /// Configures macOS `WKWebView` preferences for full HTML5 video fullscreen support,
    /// background-tab throttling, and forwarding `WKUIDelegate` media-capture permission hooks
    /// so Camera/Microphone requests flow through Nimble's `SitePermissionsStore` and
    /// `#permission-prompt` UI while preserving `wry`'s popups and file-upload dialogs.
    pub fn configure_content_webview(app: &AppHandle, win: &str, tab_id: u64, webview: &Webview) {
        let app_h = app.clone();
        let win_l = win.to_string();
        let label = webview.label().to_string();
        let _ = webview.with_webview(move |platform| unsafe {
            let ptr = platform.inner().cast::<WKWebView>();
            if let Some(wk) = ptr.as_ref() {
                let config = wk.configuration();
                let prefs = config.preferences();
                if prefs.respondsToSelector(sel!(setElementFullscreenEnabled:)) {
                    prefs.setElementFullscreenEnabled(true);
                }
                if prefs.respondsToSelector(sel!(setInactiveSchedulingPolicy:)) {
                    prefs.setInactiveSchedulingPolicy(WKInactiveSchedulingPolicy::Throttle);
                }
                if let Some(mtm) = MainThreadMarker::new() {
                    let original = wk.UIDelegate();
                    let delegate = NimbleMacUIDelegate::new(
                        mtm,
                        app_h.clone(),
                        win_l.clone(),
                        tab_id,
                        original,
                    );
                    let proto = ProtocolObject::from_ref(&*delegate);
                    wk.setUIDelegate(Some(proto));
                    MACOS_UI_DELEGATES.with(|cell| {
                        cell.borrow_mut().insert(label.clone(), delegate);
                    });
                }
            }
        });
    }

    pub fn sync_back_forward_state(app: &AppHandle, win: &str, tab_id: u64, webview: &Webview) {
        let app_h = app.clone();
        let win_l = win.to_string();
        let _ = webview.with_webview(move |platform| unsafe {
            let ptr = platform.inner().cast::<WKWebView>();
            if let Some(wk) = ptr.as_ref() {
                let back = wk.canGoBack();
                let fwd = wk.canGoForward();
                tauri::async_runtime::spawn(async move {
                    crate::update_non_linux_back_forward(&app_h, &win_l, tab_id, back, fwd);
                });
            }
        });
    }

    /// Installs a single process-wide AppKit local `KeyDown` monitor so browser shortcuts
    /// (`Cmd+S` for floating browser controls, `Cmd+L`, `Cmd+T`, `Cmd+W`, `Cmd+R`, `Cmd+F`,
    /// `Cmd+Shift+B/S/A`, `Escape`, etc.) work identically across both content `WKWebView`s
    /// and the shell.
    pub fn ensure_shortcut_monitor(app: &AppHandle) {
        if SHORTCUT_MONITOR_INSTALLED.swap(true, Ordering::SeqCst) {
            return;
        }
        let app_h = app.clone();
        let _ = app.run_on_main_thread(move || {
            let block = RcBlock::new(move |event_ptr: NonNull<NSEvent>| -> *mut NSEvent {
                let event = unsafe { event_ptr.as_ref() };
                let is_repeat = event.isARepeat();
                let Some(mtm) = MainThreadMarker::new() else {
                    return event_ptr.as_ptr();
                };
                let Some(ns_win) = event.window(mtm) else {
                    return event_ptr.as_ptr();
                };
                let target_ptr =
                    (&*ns_win as *const objc2_app_kit::NSWindow).cast::<std::ffi::c_void>();
                let mut matched_win: Option<String> = None;
                for (label, window) in app_h.windows() {
                    if let Ok(raw) = window.ns_window()
                        && raw.cast_const() == target_ptr
                    {
                        matched_win = Some(label);
                        break;
                    }
                }
                let Some(win_label) = matched_win else {
                    return event_ptr.as_ptr();
                };
                let flags = event.modifierFlags();
                let cmd = flags.contains(NSEventModifierFlags::Command);
                let ctrl = flags.contains(NSEventModifierFlags::Control);
                let shift = flags.contains(NSEventModifierFlags::Shift);
                let alt = flags.contains(NSEventModifierFlags::Option);
                let chars = event.charactersIgnoringModifiers().map(|s| s.to_string());
                let Some(key_name) = macos_key_to_key_name(event.keyCode(), chars.as_deref())
                else {
                    return event_ptr.as_ptr();
                };

                if is_repeat
                    && !crate::is_floating_controls_shortcut_for_os(
                        true,
                        cmd && !ctrl,
                        shift,
                        alt,
                        false,
                        &key_name,
                    )
                {
                    return event_ptr.as_ptr();
                }

                // Map macOS Command (`⌘`) onto Nimble's primary modifier slot (`ctrl_held`)
                // without hijacking macOS Ctrl+A/E/K text-editing combos.
                if crate::dispatch_non_linux_content_shortcut(
                    &app_h,
                    &win_label,
                    cmd && !ctrl,
                    shift,
                    alt,
                    false,
                    &key_name,
                    is_repeat,
                ) {
                    return std::ptr::null_mut();
                }
                event_ptr.as_ptr()
            });
            unsafe {
                let monitor = NSEvent::addLocalMonitorForEventsMatchingMask_handler(
                    NSEventMask::KeyDown,
                    &block,
                );
                // Keep the process-wide monitor alive for the lifetime of the application.
                std::mem::forget(monitor);
            }
        });
    }

    type MacosCompiledRuleCache = (String, Vec<Retained<objc2_web_kit::WKContentRuleList>>);
    type MacosChunkCompileAcc = (usize, Vec<Retained<objc2_web_kit::WKContentRuleList>>);

    thread_local! {
        static MACOS_COMPILED_STD: RefCell<MacosCompiledRuleCache> =
            const { RefCell::new((String::new(), Vec::new())) };
        static MACOS_COMPILED_STRICT: RefCell<MacosCompiledRuleCache> =
            const { RefCell::new((String::new(), Vec::new())) };
        static MACOS_COMPILING_STD: RefCell<Option<String>> = const { RefCell::new(None) };
        static MACOS_COMPILING_STRICT: RefCell<Option<String>> = const { RefCell::new(None) };
    }

    fn compile_macos_chunks_async(
        lists_dir: std::path::PathBuf,
        enabled_lists: Vec<String>,
        custom_rules: String,
        level: crate::shields::BlockingLevel,
        fp: String,
        app: AppHandle,
    ) {
        std::thread::spawn(move || {
            let chunks = crate::adblock_engine::build_webkit_content_blocker_chunks(
                Some(&lists_dir),
                &enabled_lists,
                &custom_rules,
                level,
                &fp,
            );
            if chunks.is_empty() {
                return;
            }
            let app_ui = app.clone();
            let _ = app.run_on_main_thread(move || {
                use objc2_foundation::NSString;
                use objc2_web_kit::{WKContentRuleList, WKContentRuleListStore};
                let Some(mtm) = MainThreadMarker::new() else {
                    return;
                };
                let Some(store) = (unsafe { WKContentRuleListStore::defaultStore(mtm) }) else {
                    return;
                };
                let total = chunks.len();
                let acc: std::rc::Rc<RefCell<MacosChunkCompileAcc>> =
                    std::rc::Rc::new(RefCell::new((0, Vec::with_capacity(total))));
                for chunk in chunks {
                    let Ok(json_str) = String::from_utf8(chunk.json) else {
                        continue;
                    };
                    let ns_id = NSString::from_str(&chunk.identifier);
                    let ns_json = NSString::from_str(&json_str);
                    let acc_cb = std::rc::Rc::clone(&acc);
                    let fp_cb = fp.clone();
                    let app_cb = app_ui.clone();
                    let handler = RcBlock::new(
                        move |list_ptr: *mut WKContentRuleList, _err: *mut objc2_foundation::NSError| {
                            let mut finished = false;
                            let mut collected = Vec::new();
                            {
                                let mut state = acc_cb.borrow_mut();
                                state.0 += 1;
                                if let Some(nn) = NonNull::new(list_ptr)
                                    && let Some(retained) =
                                        unsafe { Retained::retain(nn.as_ptr()) }
                                {
                                    state.1.push(retained);
                                }
                                if state.0 >= total {
                                    finished = true;
                                    collected = std::mem::take(&mut state.1);
                                }
                            }
                            if finished && !collected.is_empty() {
                                match level {
                                    crate::shields::BlockingLevel::Standard => {
                                        MACOS_COMPILED_STD.with(|c| *c.borrow_mut() = (fp_cb.clone(), collected));
                                        MACOS_COMPILING_STD.with(|c| *c.borrow_mut() = None);
                                    }
                                    crate::shields::BlockingLevel::Strict => {
                                        MACOS_COMPILED_STRICT.with(|c| *c.borrow_mut() = (fp_cb.clone(), collected));
                                        MACOS_COMPILING_STRICT.with(|c| *c.borrow_mut() = None);
                                    }
                                    crate::shields::BlockingLevel::Off => {}
                                }
                                crate::reapply_macos_shields_to_open_tabs(&app_cb, None, None);
                            }
                        },
                    );
                    unsafe {
                        store.compileContentRuleListForIdentifier_encodedContentRuleList_completionHandler(
                            Some(&ns_id),
                            Some(&ns_json),
                            Some(&handler),
                        );
                    }
                }
            });
        });
    }

    /// Synchronizes Brave `adblock-rust` `WKContentRuleList` chunks + per-URL cosmetic/procedural
    /// scripts & scriptlets on a macOS `WKWebView` tab.
    pub fn sync_shields_for_webview(
        app: &AppHandle,
        webview: &Webview,
        url: &str,
        config: &crate::shields::SiteShieldsConfig,
        lists_dir: &std::path::Path,
        enabled_lists: &[String],
        custom_rules: &str,
    ) {
        let effective_level = if config.enabled {
            config.level
        } else {
            crate::shields::BlockingLevel::Off
        };
        let rt = crate::adblock_engine::current_runtime();
        let fp = rt
            .as_ref()
            .map(|r| r.fingerprint.clone())
            .unwrap_or_default();

        if !fp.is_empty() && effective_level != crate::shields::BlockingLevel::Off {
            let needs_compile = match effective_level {
                crate::shields::BlockingLevel::Standard => {
                    MACOS_COMPILED_STD.with(|c| c.borrow().0 != fp)
                        && MACOS_COMPILING_STD.with(|c| c.borrow().as_deref() != Some(fp.as_str()))
                }
                crate::shields::BlockingLevel::Strict => {
                    MACOS_COMPILED_STRICT.with(|c| c.borrow().0 != fp)
                        && MACOS_COMPILING_STRICT
                            .with(|c| c.borrow().as_deref() != Some(fp.as_str()))
                }
                crate::shields::BlockingLevel::Off => false,
            };
            if needs_compile {
                match effective_level {
                    crate::shields::BlockingLevel::Standard => {
                        MACOS_COMPILING_STD.with(|c| *c.borrow_mut() = Some(fp.clone()));
                    }
                    crate::shields::BlockingLevel::Strict => {
                        MACOS_COMPILING_STRICT.with(|c| *c.borrow_mut() = Some(fp.clone()));
                    }
                    crate::shields::BlockingLevel::Off => {}
                }
                compile_macos_chunks_async(
                    lists_dir.to_path_buf(),
                    enabled_lists.to_vec(),
                    custom_rules.to_string(),
                    effective_level,
                    fp.clone(),
                    app.clone(),
                );
            }
        }

        let plan = rt
            .as_ref()
            .filter(|_| effective_level != crate::shields::BlockingLevel::Off)
            .map(|r| r.plan_cosmetic_for_url(url, effective_level))
            .unwrap_or_default();
        let runner_js = if effective_level == crate::shields::BlockingLevel::Off {
            String::new()
        } else {
            let mut s = crate::shields::build_cosmetic_runner_js(&plan, effective_level, true);
            s.push('\n');
            s.push_str(crate::shields::COSMETIC_AND_VIDEO_ADBLOCK_JS);
            s
        };
        let scriptlet_js = if effective_level != crate::shields::BlockingLevel::Off
            && !plan.injected_script.is_empty()
            && !crate::shields::is_captcha_or_challenge_url(url)
        {
            format!(
                "(function(){{try{{\n{}\n}}catch(_){{}}}})();",
                plan.injected_script
            )
        } else {
            String::new()
        };

        let _ = webview.with_webview(move |platform| unsafe {
            use objc2::MainThreadOnly;
            use objc2_foundation::NSString;
            use objc2_web_kit::{WKContentWorld, WKUserScript, WKUserScriptInjectionTime};
            let Some(mtm) = MainThreadMarker::new() else {
                return;
            };
            let wk: &WKWebView = &*(platform.inner() as *const WKWebView);
            let ucc = wk.configuration().userContentController();
            ucc.removeAllContentRuleLists();
            ucc.removeAllUserScripts();

            let sel_src = NSString::from_str(crate::shields::TEXT_SELECTION_HIGHLIGHT_JS);
            let sel_script =
                WKUserScript::initWithSource_injectionTime_forMainFrameOnly_inContentWorld(
                    WKUserScript::alloc(mtm),
                    &sel_src,
                    WKUserScriptInjectionTime::AtDocumentStart,
                    false,
                    &WKContentWorld::defaultClientWorld(mtm),
                );
            ucc.addUserScript(&sel_script);

            if effective_level == crate::shields::BlockingLevel::Off {
                return;
            }
            let active_lists = match effective_level {
                crate::shields::BlockingLevel::Standard => {
                    MACOS_COMPILED_STD.with(|c| c.borrow().1.clone())
                }
                crate::shields::BlockingLevel::Strict => {
                    MACOS_COMPILED_STRICT.with(|c| c.borrow().1.clone())
                }
                crate::shields::BlockingLevel::Off => Vec::new(),
            };
            for rule_list in &active_lists {
                ucc.addContentRuleList(rule_list);
            }
            if !scriptlet_js.is_empty() {
                let ns_src = NSString::from_str(&scriptlet_js);
                let script =
                    WKUserScript::initWithSource_injectionTime_forMainFrameOnly_inContentWorld(
                        WKUserScript::alloc(mtm),
                        &ns_src,
                        WKUserScriptInjectionTime::AtDocumentStart,
                        false,
                        &WKContentWorld::pageWorld(mtm),
                    );
                ucc.addUserScript(&script);
            }
            if !runner_js.is_empty() {
                let ns_src = NSString::from_str(&runner_js);
                let script =
                    WKUserScript::initWithSource_injectionTime_forMainFrameOnly_inContentWorld(
                        WKUserScript::alloc(mtm),
                        &ns_src,
                        WKUserScriptInjectionTime::AtDocumentStart,
                        false,
                        &WKContentWorld::defaultClientWorld(mtm),
                    );
                ucc.addUserScript(&script);
            }
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::layout::{ActiveOverlay, ViewportMetrics, compute_content_rect};
    use crate::tab_layout::{SplitView, TabUi};
    use crate::{ShellPage, TabSummary};

    fn base_web_snapshot() -> ShellSnapshot {
        let mut snap = crate::tests::sample_shell_snapshot_for_platform_tests();
        snap.is_new_tab = false;
        snap.active_page = ShellPage::Web;
        snap.viewport = ViewportMetrics {
            width: 1280.0,
            height: 800.0,
            scale_factor: 1.0,
        };
        snap.content_rect = compute_content_rect(1280.0, 800.0);
        snap.tabs = vec![TabSummary {
            pinned: false,
            muted: false,
            site_muted: false,
            committed_url: Some("https://example.com".into()),
            id: 1,
            title: "Example".into(),
            url: "https://example.com".into(),
            page_kind: "web".into(),
            favicon_data_url: None,
            is_loading: false,
            is_unloaded: false,
        }];
        snap.active_tab = 1;
        snap
    }

    #[test]
    fn floating_window_size_clamps_for_hidpi_laptops() {
        // 1920x1080 @ 150% DPI = 1280x720 logical: must fit cleanly inside screen
        let laptop = compute_floating_window_size(1280.0, 720.0);
        assert!(laptop.width <= 1280.0 && laptop.width >= MIN_WINDOW_WIDTH);
        assert!(laptop.height < 720.0 && laptop.height >= MIN_WINDOW_HEIGHT);

        // Large 2560x1440 monitor keeps comfortable default 1280x800 floating window
        let desktop = compute_floating_window_size(2560.0, 1440.0);
        assert_eq!(desktop.width, INITIAL_WINDOW_WIDTH);
        assert_eq!(desktop.height, INITIAL_WINDOW_HEIGHT);
    }

    #[test]
    fn windows_chrome_scale_normalizes_1080p_hidpi_to_1_to_1_linux_layout() {
        // 1920x1080 @ 150% Windows DPI -> zoom = 1/1.5 -> exact 1920x1080 CSS chrome
        let scale_150 = compute_windows_chrome_scale(1920, 1.5);
        assert!((scale_150 - (2.0 / 3.0)).abs() < 1e-6);
        let vp_150 = effective_shell_viewport(1920, 1080, 1.5, scale_150);
        assert!((vp_150.width - 1920.0).abs() < 0.01);
        assert!((vp_150.height - 1080.0).abs() < 0.01);

        // 1920x1080 @ 125% Windows DPI -> zoom = 0.8 -> exact 1920x1080 CSS chrome
        let scale_125 = compute_windows_chrome_scale(1920, 1.25);
        assert!((scale_125 - 0.8).abs() < 1e-6);
        let vp_125 = effective_shell_viewport(1920, 1080, 1.25, scale_125);
        assert!((vp_125.width - 1920.0).abs() < 0.01);
        assert!((vp_125.height - 1080.0).abs() < 0.01);

        // 1920x1080 @ 100% and 4K @ 200% are already 1920x1080 logical -> 1.0
        assert_eq!(compute_windows_chrome_scale(1920, 1.0), 1.0);
        assert_eq!(compute_windows_chrome_scale(3840, 2.0), 1.0);
        assert_eq!(compute_windows_chrome_scale(2560, 1.25), 1.0);

        // Scaling a 48px CSS PAGE_TOP rect by 2/3 produces 32.0 logical px (= 48 physical px @ 1.5x)
        let content = compute_content_rect(1920.0, 1080.0);
        let win_rect = scale_rect_for_window(content, scale_150);
        assert!((win_rect.y - 32.0).abs() < 1e-6);
        assert!((win_rect.width - 1280.0).abs() < 1e-6);
        assert!((win_rect.height - 688.0).abs() < 1e-6);
    }

    #[test]
    fn non_linux_chrome_mode_eliminates_click_conflicts_on_windows_and_macos() {
        let mut snap = base_web_snapshot();

        // Normal web browsing: chrome sits BELOW content so clicks go straight to webpage & tab bar
        assert_eq!(
            compute_non_linux_chrome_mode(&snap, false, false, true),
            NonLinuxChromeMode::BelowContent
        );
        assert_eq!(
            compute_non_linux_chrome_mode(&snap, false, false, false),
            NonLinuxChromeMode::BelowContent
        );

        // Windows toolbar only -> compact top strip keeping lower webpage live & clickable
        snap.tools_visible = true;
        assert_eq!(
            compute_non_linux_chrome_mode(&snap, false, false, true),
            NonLinuxChromeMode::AboveTopStrip {
                height: WINDOWS_TOOLBAR_STRIP_HEIGHT
            }
        );
        // Windows toolbar + suggestions -> taller strip still leaving bottom live
        assert_eq!(
            compute_non_linux_chrome_mode(&snap, true, false, true),
            NonLinuxChromeMode::AboveTopStrip {
                height: WINDOWS_SUGGESTIONS_STRIP_HEIGHT
            }
        );
        // macOS translucent toolbar -> full viewport above content (live page shines through)
        assert_eq!(
            compute_non_linux_chrome_mode(&snap, false, false, false),
            NonLinuxChromeMode::AboveFullViewport
        );

        // Opening BetterMarks or any popup -> full viewport above content on both OSes
        snap.tools_visible = false;
        snap.tab_ui = Some(TabUi::Extension);
        assert_eq!(
            compute_non_linux_chrome_mode(&snap, false, false, true),
            NonLinuxChromeMode::AboveFullViewport
        );
        snap.tab_ui = None;
        snap.active_overlay = Some(ActiveOverlay::Menu);
        assert_eq!(
            compute_non_linux_chrome_mode(&snap, false, false, true),
            NonLinuxChromeMode::AboveFullViewport
        );

        // Find-in-page only on Windows -> compact 116px strip so matches remain visible
        snap.active_overlay = None;
        snap.find_in_page.visible = true;
        assert_eq!(
            compute_non_linux_chrome_mode(&snap, false, false, true),
            NonLinuxChromeMode::AboveTopStrip {
                height: WINDOWS_FIND_BAR_STRIP_HEIGHT
            }
        );

        // Split view with one web tab and one new-tab stays BelowContent when no overlay open
        snap.find_in_page.visible = false;
        snap.active_page = ShellPage::NewTab;
        snap.split_view = Some(SplitView {
            left: 1,
            right: 2,
            ratio: 0.5,
        });
        assert_eq!(
            compute_non_linux_chrome_mode(&snap, false, false, true),
            NonLinuxChromeMode::BelowContent
        );

        // Docked layout in normal mode stays BelowContent even though tools_visible is true,
        // while docked layout in fullscreen rises above content when the floating toolbar opens.
        let mut docked = base_web_snapshot();
        docked.browser_layout = crate::preferences::BrowserLayout::Classic;
        docked.tools_visible = true;
        assert_eq!(
            compute_non_linux_chrome_mode(&docked, false, false, true),
            NonLinuxChromeMode::BelowContent
        );
        assert_eq!(
            compute_non_linux_chrome_mode(&docked, false, false, false),
            NonLinuxChromeMode::BelowContent
        );
        // Hover preview in horizontal docked mode uses a compact top strip on Windows and full viewport on macOS.
        assert_eq!(
            compute_non_linux_chrome_mode(&docked, false, true, true),
            NonLinuxChromeMode::AboveTopStrip {
                height: docked.content_rect.y + WINDOWS_HOVER_PREVIEW_EXTRA_HEIGHT
            }
        );
        assert_eq!(
            compute_non_linux_chrome_mode(&docked, false, true, false),
            NonLinuxChromeMode::AboveFullViewport
        );
        // Hover preview in vertical tabs mode uses full viewport on both Windows and macOS so the right-side card renders over content.
        docked.preferences.vertical_tabs = true;
        assert_eq!(
            compute_non_linux_chrome_mode(&docked, false, true, true),
            NonLinuxChromeMode::AboveFullViewport
        );
        docked.preferences.vertical_tabs = false;
        docked.fullscreen = true;
        assert_eq!(
            compute_non_linux_chrome_mode(&docked, false, false, true),
            NonLinuxChromeMode::AboveTopStrip {
                height: WINDOWS_TOOLBAR_STRIP_HEIGHT
            }
        );
        assert_eq!(
            compute_non_linux_chrome_mode(&docked, false, false, false),
            NonLinuxChromeMode::AboveFullViewport
        );
        docked.tools_visible = false;
        assert_eq!(
            compute_non_linux_chrome_mode(&docked, false, false, true),
            NonLinuxChromeMode::BelowContent
        );
    }

    #[test]
    fn key_mappers_translate_common_shortcuts() {
        assert_eq!(windows_vk_to_key_name(0x4C), Some("l"));
        assert_eq!(windows_vk_to_key_name(0x53), Some("s"));
        assert_eq!(windows_vk_to_key_name(0x1B), Some("Escape"));
        assert_eq!(windows_vk_to_key_name(0x7B), Some("F12"));
        assert_eq!(windows_vk_to_key_name(0xBF), Some("slash"));
        assert_eq!(macos_key_to_key_name(53, None).as_deref(), Some("Escape"));
        assert_eq!(macos_key_to_key_name(37, Some("l")).as_deref(), Some("l"));
        assert_eq!(macos_key_to_key_name(1, Some("s")).as_deref(), Some("s"));
        assert_eq!(
            macos_key_to_key_name(44, Some("/")).as_deref(),
            Some("slash")
        );
    }

    #[test]
    fn find_in_page_js_safely_escapes_special_characters() {
        let js = build_find_in_page_js("search", Some("a\"b'c\n</script>"));
        assert!(js.contains("\"search\""));
        assert!(js.contains("\\\"b'c\\n</script>"));
    }

    #[test]
    fn content_corner_mask_matches_linux_canvas_rim_across_all_layouts() {
        let mut snap = base_web_snapshot();
        for layout in crate::preferences::BrowserLayout::ALL {
            snap.browser_layout = layout;
            snap.fullscreen = false;
            snap.split_view = None;
            let mask = compute_content_corner_mask(&snap, 1);
            assert_eq!(mask.radius_logical, CANVAS_CORNER_RADIUS_LOGICAL);
            assert!(mask.round_top_left);
            assert!(mask.round_top_right);
        }

        // Split view: left pane rounds top-left only; right pane rounds top-right only.
        snap.split_view = Some(SplitView {
            left: 1,
            right: 2,
            ratio: 0.5,
        });
        let left_mask = compute_content_corner_mask(&snap, 1);
        assert_eq!(left_mask.radius_logical, CANVAS_CORNER_RADIUS_LOGICAL);
        assert!(left_mask.round_top_left);
        assert!(!left_mask.round_top_right);

        let right_mask = compute_content_corner_mask(&snap, 2);
        assert_eq!(right_mask.radius_logical, CANVAS_CORNER_RADIUS_LOGICAL);
        assert!(!right_mask.round_top_left);
        assert!(right_mask.round_top_right);

        // Fullscreen disables corner rounding across single and split views.
        snap.fullscreen = true;
        let fs_mask = compute_content_corner_mask(&snap, 1);
        assert_eq!(fs_mask.radius_logical, 0.0);
        assert!(!fs_mask.round_top_left);
        assert!(!fs_mask.round_top_right);
    }

    #[test]
    fn strip_edge_from_user_agent_removes_edge_tokens_and_preserves_chrome() {
        let edge_ua = "Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/138.0.0.0 Safari/537.36 Edg/138.0.3351.83";
        let clean = strip_edge_from_user_agent(edge_ua);
        assert!(!clean.contains("Edg/"));
        assert!(clean.contains("Chrome/138.0.0.0"));
        assert!(clean.contains("Safari/537.36"));
    }

    #[test]
    fn small_1366x768_screens_size_and_scale_cleanly() {
        // Windows 10 1366x768 @ 100% DPI (work area 1366x728 with taskbar)
        assert!((compute_windows_chrome_scale(1366, 1.0) - 1.0).abs() < 0.001);
        let win10 = compute_floating_window_size(1366.0, 728.0);
        assert!(win10.width <= 1202.0 && win10.width >= MIN_WINDOW_WIDTH);
        assert!(win10.height <= 626.0 && win10.height >= MIN_WINDOW_HEIGHT);

        // Windows 10 1366x768 @ 125% DPI (1093x582 logical work area)
        let scale125 = compute_windows_chrome_scale(1366, 1.25);
        assert!((scale125 - 0.8).abs() < 0.01);
        let win10_125 = compute_floating_window_size(1093.0, 582.0);
        assert!(win10_125.width <= 962.0 && win10_125.width >= MIN_WINDOW_WIDTH);
        assert!(win10_125.height <= 501.0 && win10_125.height >= MIN_WINDOW_HEIGHT);
    }

    #[test]
    fn default_browser_prompt_uses_compact_top_strip_on_windows() {
        let mut snap = base_web_snapshot();
        snap.tab_ui = Some(crate::tab_layout::TabUi::DefaultBrowserPrompt);
        assert_eq!(
            compute_non_linux_chrome_mode(&snap, false, false, true),
            NonLinuxChromeMode::AboveTopStrip {
                height: snap.content_rect.y + WINDOWS_DEFAULT_BROWSER_CARD_EXTRA_HEIGHT
            }
        );
        assert_eq!(
            compute_non_linux_chrome_mode(&snap, false, false, false),
            NonLinuxChromeMode::AboveFullViewport
        );
    }

    #[test]
    fn macos_safari_user_agent_advertises_full_safari_for_media_compatibility() {
        assert!(MACOS_SAFARI_USER_AGENT.contains("Macintosh"));
        assert!(MACOS_SAFARI_USER_AGENT.contains("Version/"));
        assert!(MACOS_SAFARI_USER_AGENT.contains("Safari/605.1.15"));
    }

    #[test]
    fn windows_and_macos_permission_mappers_cover_meeting_and_site_permissions() {
        use crate::site_permissions::SitePermissionKind;

        assert_eq!(
            map_windows_permission_kind(1),
            Some(SitePermissionKind::Microphone)
        );
        assert_eq!(
            map_windows_permission_kind(2),
            Some(SitePermissionKind::Camera)
        );
        assert_eq!(
            map_windows_permission_kind(3),
            Some(SitePermissionKind::Location)
        );
        assert_eq!(
            map_windows_permission_kind(4),
            Some(SitePermissionKind::Notifications)
        );
        assert_eq!(
            map_windows_permission_kind(6),
            Some(SitePermissionKind::ClipboardRead)
        );
        assert_eq!(
            map_windows_permission_kind(9),
            Some(SitePermissionKind::Autoplay)
        );
        assert_eq!(map_windows_permission_kind(5), None);
        assert_eq!(map_windows_permission_kind(11), None);
        assert_eq!(map_windows_permission_kind(0), None);

        assert!(map_macos_media_capture_type(999).is_empty());
        assert_eq!(
            map_macos_media_capture_type(0),
            vec![SitePermissionKind::Camera]
        );
        assert_eq!(
            map_macos_media_capture_type(1),
            vec![SitePermissionKind::Microphone]
        );
        assert_eq!(
            map_macos_media_capture_type(2),
            vec![SitePermissionKind::Camera, SitePermissionKind::Microphone]
        );
    }

    #[test]
    fn permission_prompt_raises_chrome_above_content_on_windows_and_macos() {
        let mut snap = base_web_snapshot();
        snap.permission_prompt = Some(crate::site_permissions::PendingPermissionPrompt {
            id: 42,
            tab_id: 1,
            host: "meet.google.com".into(),
            permissions: vec![
                crate::site_permissions::SitePermissionKind::Camera,
                crate::site_permissions::SitePermissionKind::Microphone,
            ],
        });
        assert_eq!(
            compute_non_linux_chrome_mode(&snap, false, false, true),
            NonLinuxChromeMode::AboveFullViewport
        );
        assert_eq!(
            compute_non_linux_chrome_mode(&snap, false, false, false),
            NonLinuxChromeMode::AboveFullViewport
        );
    }
}
