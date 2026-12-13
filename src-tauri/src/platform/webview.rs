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
    ViewportMetrics {
        width: (logical.width / safe_chrome).max(1.0),
        height: (logical.height / safe_chrome).max(1.0),
        scale_factor: logical.scale_factor,
    }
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

    let has_full_overlay = snapshot.sidebar_open
        || snapshot.active_popup.is_some()
        || snapshot.active_overlay.is_some()
        || snapshot.qr_dialog.is_some()
        || snapshot.tab_ui.is_some()
        || snapshot.permission_prompt.is_some()
        || snapshot.save_password_prompt.is_some()
        || snapshot.close_window_prompt.is_some();

    if has_full_overlay {
        return NonLinuxChromeMode::AboveFullViewport;
    }

    if snapshot.browser_layout.is_docked() && !snapshot.app_mode && !snapshot.fullscreen {
        if suggestions_open {
            if is_windows && !snapshot.preferences.vertical_tabs {
                return NonLinuxChromeMode::AboveTopStrip {
                    height: WINDOWS_SUGGESTIONS_STRIP_HEIGHT.min(vh).max(1.0),
                };
            }
            return NonLinuxChromeMode::AboveFullViewport;
        }
        if snapshot.find_in_page.visible {
            if is_windows && !snapshot.preferences.vertical_tabs {
                let find_h = (snapshot.content_rect.y + 72.0).max(WINDOWS_FIND_BAR_STRIP_HEIGHT);
                return NonLinuxChromeMode::AboveTopStrip {
                    height: find_h.min(vh).max(1.0),
                };
            }
            return NonLinuxChromeMode::AboveFullViewport;
        }
        return NonLinuxChromeMode::BelowContent;
    }

    if snapshot.tools_visible {
        if is_windows && !snapshot.preferences.vertical_tabs {
            let strip_h = if suggestions_open {
                WINDOWS_SUGGESTIONS_STRIP_HEIGHT
            } else {
                WINDOWS_TOOLBAR_STRIP_HEIGHT
            };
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
    is_windows: bool,
) -> LogicalRect {
    let vw = snapshot.viewport.width.round().max(1.0);
    let vh = snapshot.viewport.height.round().max(1.0);
    match compute_non_linux_chrome_mode(snapshot, suggestions_open, is_windows) {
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
        0x30 => Some("0"),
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
  function activate(state, nextIdx) {{
    if (!state.marks.length) return;
    for (var i = 0; i < state.marks.length; i++) {{
      state.marks[i].removeAttribute(ACTIVE_ATTR);
    }}
    var wrapped = ((nextIdx % state.marks.length) + state.marks.length) % state.marks.length;
    state.idx = wrapped;
    var el = state.marks[wrapped];
    el.setAttribute(ACTIVE_ATTR, '1');
    try {{ el.scrollIntoView({{ block: 'center', inline: 'nearest', behavior: 'smooth' }}); }} catch (_) {{ el.scrollIntoView(); }}
  }}
  if (cmd === 'close') {{
    clearMarks();
    return;
  }}
  if (cmd === 'search') {{
    clearMarks();
    if (!q) return;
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

/// Native host message channel used by the DocumentStart `//` double-slash capture script.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SlashTransport {
    /// Windows WebView2: posts JSON object `{ "__nimbleSlash": nonce }` (never a raw string, so
    /// wry's `TryGetWebMessageAsString` exits early with zero Tauri IPC noise or `console.error`).
    WindowsWebMessage,
    /// Linux WebKit2GTK & macOS WKWebView: posts `nonce` to `window.webkit.messageHandlers.nimbleSlash`.
    WebKitMessageHandler,
}

/// Generates a per-webview 128-bit cryptographic nonce so untrusted page JS cannot spoof `//`.
pub fn generate_content_slash_nonce() -> String {
    let mut bytes = [0u8; 16];
    let _ = getrandom::fill(&mut bytes);
    let mut out = String::with_capacity(32);
    for b in bytes {
        use std::fmt::Write;
        let _ = write!(&mut out, "{b:02x}");
    }
    out
}

/// Extracts and validates the `__nimbleSlash` nonce from a Windows WebView2 `WebMessageAsJson` payload.
pub fn parse_windows_slash_message_nonce(json_payload: &str, expected_nonce: &str) -> bool {
    if expected_nonce.is_empty() || !json_payload.contains("__nimbleSlash") {
        return false;
    }
    serde_json::from_str::<serde_json::Value>(json_payload)
        .ok()
        .and_then(|v| {
            v.get("__nimbleSlash")
                .and_then(|s| s.as_str())
                .map(|s| s == expected_nonce)
        })
        .unwrap_or(false)
}

/// Builds a lightweight DocumentStart capture-phase content script that detects `//` identically
/// across Linux, Windows, and macOS (including cross-origin iframes) while preventing single-`/`
/// page search-bar shortcuts (YouTube, GitHub, Google, Reddit, etc.) from hijacking the first `/`:
/// - When typing inside any editable element (`<input>`, `<textarea>`, `contentEditable`, ARIA
///   textbox/searchbox/combobox, Shadow DOM inputs, or IME composition), `/` passes through
///   immediately with zero delay or interference.
/// - Outside editable elements, the first unmodified `/` is held briefly (300ms) and suppressed
///   from page listeners. A second `/` within 350ms immediately triggers Nimble's floating
///   controls / address bar without the website ever seeing either `/`.
/// - If the user only intended a single `/` (pauses > 300ms or types a following character), a
///   synthetic `/` `keydown`/`keyup` is replayed so site search shortcuts still work.
pub fn build_double_slash_content_script(nonce: &str, transport: SlashTransport) -> String {
    let nonce_json = serde_json::to_string(nonce).unwrap_or_else(|_| "\"\"".into());
    let (capture_expr, send_expr) = match transport {
        SlashTransport::WindowsWebMessage => (
            "var _post = (window.chrome && window.chrome.webview && typeof window.chrome.webview.postMessage === 'function') ? window.chrome.webview.postMessage.bind(window.chrome.webview) : null;",
            "var fn = _post || (window.chrome && window.chrome.webview && typeof window.chrome.webview.postMessage === 'function' ? window.chrome.webview.postMessage.bind(window.chrome.webview) : null); if (fn) fn({ __nimbleSlash: NONCE });",
        ),
        SlashTransport::WebKitMessageHandler => (
            "var _post = (window.webkit && window.webkit.messageHandlers && window.webkit.messageHandlers.nimbleSlash && typeof window.webkit.messageHandlers.nimbleSlash.postMessage === 'function') ? window.webkit.messageHandlers.nimbleSlash.postMessage.bind(window.webkit.messageHandlers.nimbleSlash) : null;",
            "var fn = _post || (window.webkit && window.webkit.messageHandlers && window.webkit.messageHandlers.nimbleSlash && typeof window.webkit.messageHandlers.nimbleSlash.postMessage === 'function' ? window.webkit.messageHandlers.nimbleSlash.postMessage.bind(window.webkit.messageHandlers.nimbleSlash) : null); if (fn) fn(NONCE);",
        ),
    };

    format!(
        r#"(function(NONCE) {{
  if (window.__nimbleSlashHookInstalled) return;
  try {{ Object.defineProperty(window, '__nimbleSlashHookInstalled', {{ value: true, configurable: false, enumerable: false, writable: false }}); }} catch (_) {{ window.__nimbleSlashHookInstalled = true; }}
  {capture_expr}
  var DOUBLE_TAP_MS = 350;
  var HOLD_MS = 300;
  var pending = null;
  var suppressKeyup = 0;
  var replaying = false;

  function notifyHost() {{
    try {{
      if (window !== window.top && window.top) {{
        window.top.postMessage({{ __nimbleSlashFwd: NONCE }}, '*');
        return;
      }}
      {send_expr}
    }} catch (_) {{}}
  }}

  if (window === window.top) {{
    window.addEventListener('message', function(ev) {{
      var d = ev && ev.data;
      if (d && typeof d === 'object' && d.__nimbleSlashFwd === NONCE) {{
        ev.stopImmediatePropagation();
        notifyHost();
      }}
    }}, true);
  }}

  function isEditableEl(el) {{
    if (!el || el.nodeType !== 1) return false;
    if (el.isContentEditable) return true;
    var tag = el.tagName;
    if (tag === 'TEXTAREA') return !el.readOnly && !el.disabled;
    if (tag === 'INPUT') {{
      var t = (el.type || 'text').toLowerCase();
      if (
        t === 'button' || t === 'submit' || t === 'reset' ||
        t === 'checkbox' || t === 'radio' || t === 'file' ||
        t === 'image' || t === 'range' || t === 'color' || t === 'hidden'
      ) return false;
      return !el.readOnly && !el.disabled;
    }}
    if (typeof el.getAttribute === 'function') {{
      var role = el.getAttribute('role');
      if (role === 'textbox' || role === 'searchbox' || role === 'combobox') return true;
    }}
    return false;
  }}

  function isEditableEvent(e) {{
    if (document.designMode === 'on') return true;
    if (typeof e.composedPath === 'function') {{
      var path = e.composedPath();
      for (var i = 0; i < path.length; i++) {{
        if (isEditableEl(path[i])) return true;
      }}
    }}
    var active = document.activeElement;
    var depth = 0;
    while (active && depth < 12) {{
      if (isEditableEl(active)) return true;
      active = active.shadowRoot ? active.shadowRoot.activeElement : null;
      depth++;
    }}
    return false;
  }}

  function clearPending() {{
    if (pending) {{
      clearTimeout(pending.timer);
      pending = null;
    }}
  }}

  function flushPending() {{
    if (!pending) return;
    var p = pending;
    clearPending();
    var target = (p.target && p.target.isConnected)
      ? p.target
      : (document.activeElement || document.body || document.documentElement);
    if (!target || isEditableEl(target)) return;
    replaying = true;
    try {{
      var init = {{
        key: '/',
        code: p.code || 'Slash',
        keyCode: 191,
        which: 191,
        charCode: 47,
        bubbles: true,
        cancelable: true,
        composed: true
      }};
      target.dispatchEvent(new KeyboardEvent('keydown', init));
      target.dispatchEvent(new KeyboardEvent('keyup', init));
    }} catch (_) {{}} finally {{
      replaying = false;
    }}
  }}

  window.addEventListener('keydown', function(e) {{
    if (replaying || !e) return;
    var isSlash = !e.ctrlKey && !e.altKey && !e.metaKey && !e.isComposing && e.key === '/';
    if (isSlash) {{
      if (e.repeat) {{
        if (pending) {{
          e.preventDefault();
          e.stopImmediatePropagation();
        }}
        return;
      }}
      if (isEditableEvent(e)) {{
        clearPending();
        return;
      }}
      e.preventDefault();
      e.stopImmediatePropagation();
      var now = performance.now();
      if (pending && (now - pending.ts) <= DOUBLE_TAP_MS) {{
        clearPending();
        suppressKeyup = 2;
        notifyHost();
        return;
      }}
      clearPending();
      suppressKeyup = 1;
      pending = {{
        ts: now,
        target: e.target || document.activeElement || document.body || document.documentElement,
        code: e.code || 'Slash',
        timer: setTimeout(flushPending, HOLD_MS)
      }};
      return;
    }}
    if (pending) {{
      var k = e.key;
      if (k === 'Shift' || k === 'Control' || k === 'Alt' || k === 'Meta') return;
      if (k === 'Escape' || k === 'Tab' || k === 'Enter') {{
        clearPending();
        return;
      }}
      if (k && k.length === 1 && !e.ctrlKey && !e.altKey && !e.metaKey) {{
        flushPending();
      }} else {{
        clearPending();
      }}
    }}
  }}, true);

  window.addEventListener('keyup', function(e) {{
    if (replaying || !e) return;
    if (e.key === '/' && suppressKeyup > 0) {{
      suppressKeyup--;
      e.preventDefault();
      e.stopImmediatePropagation();
    }}
  }}, true);

  window.addEventListener('blur', function() {{
    clearPending();
    suppressKeyup = 0;
  }});
}})({nonce_json});"#
    )
}

#[cfg(target_os = "windows")]
pub mod windows {
    use super::{parse_windows_slash_message_nonce, windows_vk_to_key_name};
    use std::collections::HashMap;
    use std::sync::{Mutex, OnceLock};
    use tauri::{AppHandle, Webview};
    use webview2_com::Microsoft::Web::WebView2::Win32::{
        COREWEBVIEW2_KEY_EVENT_KIND, COREWEBVIEW2_KEY_EVENT_KIND_KEY_DOWN,
        COREWEBVIEW2_KEY_EVENT_KIND_SYSTEM_KEY_DOWN, COREWEBVIEW2_PHYSICAL_KEY_STATUS,
        ICoreWebView2_8,
    };
    use webview2_com::{
        AcceleratorKeyPressedEventHandler, FocusChangedEventHandler,
        WebMessageReceivedEventHandler, take_pwstr,
    };
    use windows::Win32::Foundation::HWND;
    use windows::Win32::Graphics::Gdi::{
        CombineRgn, CreateRectRgn, CreateRoundRectRgn, DeleteObject, HGDIOBJ, RGN_OR, SetWindowRgn,
    };
    use windows::Win32::UI::Input::KeyboardAndMouse::{
        GetKeyState, VK_CONTROL, VK_LWIN, VK_MENU, VK_RWIN, VK_SHIFT,
    };
    use windows::Win32::UI::WindowsAndMessaging::{
        HWND_BOTTOM, HWND_TOP, SWP_NOACTIVATE, SWP_NOMOVE, SWP_NOSIZE, SetWindowPos,
    };
    use windows_core::{BOOL, Interface, PWSTR};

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

    /// Attaches native Win32 WebView2 focus, `//` web-message, and accelerator hooks to a content
    /// WebView:
    /// - Clicking/focusing the webpage automatically dismisses any open floating toolbar.
    /// - Double-slash `//` from any focused webpage (including child iframes) arrives via
    ///   `WebMessageReceived` (since WebView2 `AcceleratorKeyPressed` never fires for bare `/`),
    ///   authenticated by the per-webview `slash_nonce`.
    /// - Browser shortcuts (`Ctrl+L`, `Ctrl+T`, `Ctrl+W`, `Ctrl+R`, `Ctrl+F`, `F11`,
    ///   `F12`, `Alt+Left/Right`, `Escape`, BetterMarks, etc.) are intercepted natively
    ///   and dispatched asynchronously (never re-entrantly blocking WebView2).
    pub fn attach_content_hooks(
        app: &AppHandle,
        win: &str,
        webview: &Webview,
        slash_nonce: String,
    ) {
        let app_focus = app.clone();
        let win_focus = win.to_string();
        let app_keys = app.clone();
        let win_keys = win.to_string();
        let app_slash = app.clone();
        let win_slash = win.to_string();
        let _ = webview.with_webview(move |platform| unsafe {
            let controller = platform.controller();

            let mut focus_token: i64 = 0;
            let focus_handler = FocusChangedEventHandler::create(Box::new(move |_, _| {
                let app_h = app_focus.clone();
                let win_l = win_focus.clone();
                tauri::async_runtime::spawn(async move {
                    crate::dismiss_tools_when_content_focused(&app_h, &win_l);
                });
                Ok(())
            }));
            let _ = controller.add_GotFocus(&focus_handler, &mut focus_token);

            if let Ok(core) = controller.CoreWebView2() {
                let mut msg_token: i64 = 0;
                let msg_handler =
                    WebMessageReceivedEventHandler::create(Box::new(move |_, args| {
                        let Some(args) = args else {
                            return Ok(());
                        };
                        let mut raw = PWSTR::null();
                        if args.WebMessageAsJson(&mut raw).is_ok() && !raw.is_null() {
                            let json = take_pwstr(raw);
                            if parse_windows_slash_message_nonce(&json, &slash_nonce) {
                                let app_h = app_slash.clone();
                                let win_l = win_slash.clone();
                                tauri::async_runtime::spawn(async move {
                                    crate::trigger_content_double_slash(&app_h, &win_l);
                                });
                            }
                        }
                        Ok(())
                    }));
                let _ = core.add_WebMessageReceived(&msg_handler, &mut msg_token);
            }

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
                        crate::reset_non_linux_slash_tap(&app_keys, &win_keys);
                        return Ok(());
                    };
                    if key_name == "slash" {
                        let mut phys = COREWEBVIEW2_PHYSICAL_KEY_STATUS::default();
                        if args.PhysicalKeyStatus(&mut phys).is_ok() && phys.WasKeyDown.as_bool() {
                            return Ok(());
                        }
                    }
                    let ctrl = (GetKeyState(i32::from(VK_CONTROL.0)) as u16 & 0x8000) != 0;
                    let shift = (GetKeyState(i32::from(VK_SHIFT.0)) as u16 & 0x8000) != 0;
                    let alt = (GetKeyState(i32::from(VK_MENU.0)) as u16 & 0x8000) != 0;
                    let super_held = (GetKeyState(i32::from(VK_LWIN.0)) as u16 & 0x8000) != 0
                        || (GetKeyState(i32::from(VK_RWIN.0)) as u16 & 0x8000) != 0;

                    if crate::dispatch_non_linux_content_shortcut(
                        &app_keys, &win_keys, ctrl, shift, alt, super_held, key_name,
                    ) {
                        let _ = args.SetHandled(true);
                    }
                    Ok(())
                }));
            let _ = controller.add_AcceleratorKeyPressed(&accel_handler, &mut accel_token);
        });
    }
}

#[cfg(target_os = "macos")]
pub mod macos {
    use super::{build_media_mute_js, macos_key_to_key_name};
    use block2::RcBlock;
    use objc2::rc::Retained;
    use objc2::runtime::{NSObject, ProtocolObject};
    use objc2::{DeclaredClass, MainThreadMarker, MainThreadOnly, define_class, msg_send};
    use objc2_app_kit::{NSEvent, NSEventMask, NSEventModifierFlags, NSView, NSWindowOrderingMode};
    use objc2_foundation::{NSObjectProtocol, NSString};
    use objc2_quartz_core::CACornerMask;
    use objc2_web_kit::{
        WKScriptMessage, WKScriptMessageHandler, WKUserContentController, WKWebView,
    };
    use std::collections::HashMap;
    use std::ptr::NonNull;
    use std::sync::atomic::{AtomicBool, Ordering};
    use std::sync::{Mutex, OnceLock};
    use tauri::{AppHandle, Manager, Webview};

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

    struct NimbleSlashHandlerIvars {
        app: AppHandle,
        win: String,
        nonce: String,
    }

    define_class!(
        #[unsafe(super(NSObject))]
        #[thread_kind = MainThreadOnly]
        #[ivars = NimbleSlashHandlerIvars]
        struct NimbleSlashHandler;

        unsafe impl NSObjectProtocol for NimbleSlashHandler {}

        unsafe impl WKScriptMessageHandler for NimbleSlashHandler {
            #[unsafe(method(userContentController:didReceiveScriptMessage:))]
            fn did_receive(
                &self,
                _controller: &WKUserContentController,
                message: &WKScriptMessage,
            ) {
                let body = unsafe { message.body() };
                if let Ok(text) = body.downcast::<NSString>()
                    && text.to_string() == self.ivars().nonce
                {
                    let app_h = self.ivars().app.clone();
                    let win_l = self.ivars().win.clone();
                    tauri::async_runtime::spawn(async move {
                        crate::trigger_content_double_slash(&app_h, &win_l);
                    });
                }
            }
        }
    );

    impl NimbleSlashHandler {
        fn new(
            mtm: MainThreadMarker,
            app: AppHandle,
            win: String,
            nonce: String,
        ) -> Retained<Self> {
            let this = Self::alloc(mtm).set_ivars(NimbleSlashHandlerIvars { app, win, nonce });
            unsafe { msg_send![super(this), init] }
        }
    }

    /// Registers a per-webview `WKScriptMessageHandler` (`nimbleSlash`) so the DocumentStart
    /// capture-phase `//` script works identically to Linux & Windows with full DOM input awareness.
    pub fn attach_content_hooks(
        app: &AppHandle,
        win: &str,
        webview: &Webview,
        slash_nonce: String,
    ) {
        let app_h = app.clone();
        let win_l = win.to_string();
        let _ = webview.with_webview(move |platform| unsafe {
            let Some(mtm) = MainThreadMarker::new() else {
                return;
            };
            let ptr = platform.inner().cast::<WKWebView>();
            if let Some(wk) = ptr.as_ref() {
                let controller = wk.configuration().userContentController();
                let name = NSString::from_str("nimbleSlash");
                let handler = NimbleSlashHandler::new(mtm, app_h, win_l, slash_nonce);
                let proto = ProtocolObject::from_ref(&*handler);
                controller.addScriptMessageHandler_name(proto, &name);
            }
        });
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
    /// (`Cmd+L`, `Cmd+T`, `Cmd+W`, `Cmd+R`, `Cmd+F`, `Cmd+Shift+B/S/A`, `Escape`, etc.)
    /// work identically across both content `WKWebView`s and the shell.
    pub fn ensure_shortcut_monitor(app: &AppHandle) {
        if SHORTCUT_MONITOR_INSTALLED.swap(true, Ordering::SeqCst) {
            return;
        }
        let app_h = app.clone();
        let _ = app.run_on_main_thread(move || {
            let block = RcBlock::new(move |event_ptr: NonNull<NSEvent>| -> *mut NSEvent {
                let event = unsafe { event_ptr.as_ref() };
                if event.isARepeat() {
                    return event_ptr.as_ptr();
                }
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

                // Let unmodified `/` flow to the DocumentStart capture script (content tabs) and
                // shell keydown listener (internal pages) so DOM input checks and single-`/` site
                // search-bar deferral work identically across macOS, Windows, and Linux.
                if !cmd && !ctrl && !alt && key_name == "slash" {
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
            compute_non_linux_chrome_mode(&snap, false, true),
            NonLinuxChromeMode::BelowContent
        );
        assert_eq!(
            compute_non_linux_chrome_mode(&snap, false, false),
            NonLinuxChromeMode::BelowContent
        );

        // Windows toolbar only -> compact top strip keeping lower webpage live & clickable
        snap.tools_visible = true;
        assert_eq!(
            compute_non_linux_chrome_mode(&snap, false, true),
            NonLinuxChromeMode::AboveTopStrip {
                height: WINDOWS_TOOLBAR_STRIP_HEIGHT
            }
        );
        // Windows toolbar + suggestions -> taller strip still leaving bottom live
        assert_eq!(
            compute_non_linux_chrome_mode(&snap, true, true),
            NonLinuxChromeMode::AboveTopStrip {
                height: WINDOWS_SUGGESTIONS_STRIP_HEIGHT
            }
        );
        // macOS translucent toolbar -> full viewport above content (live page shines through)
        assert_eq!(
            compute_non_linux_chrome_mode(&snap, false, false),
            NonLinuxChromeMode::AboveFullViewport
        );

        // Opening BetterMarks or any popup -> full viewport above content on both OSes
        snap.tools_visible = false;
        snap.tab_ui = Some(TabUi::Extension);
        assert_eq!(
            compute_non_linux_chrome_mode(&snap, false, true),
            NonLinuxChromeMode::AboveFullViewport
        );
        snap.tab_ui = None;
        snap.active_overlay = Some(ActiveOverlay::Menu);
        assert_eq!(
            compute_non_linux_chrome_mode(&snap, false, true),
            NonLinuxChromeMode::AboveFullViewport
        );

        // Find-in-page only on Windows -> compact 116px strip so matches remain visible
        snap.active_overlay = None;
        snap.find_in_page.visible = true;
        assert_eq!(
            compute_non_linux_chrome_mode(&snap, false, true),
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
            compute_non_linux_chrome_mode(&snap, false, true),
            NonLinuxChromeMode::BelowContent
        );

        // Docked layout in normal mode stays BelowContent even though tools_visible is true,
        // while docked layout in fullscreen rises above content when the floating toolbar opens.
        let mut docked = base_web_snapshot();
        docked.browser_layout = crate::preferences::BrowserLayout::Classic;
        docked.tools_visible = true;
        assert_eq!(
            compute_non_linux_chrome_mode(&docked, false, true),
            NonLinuxChromeMode::BelowContent
        );
        assert_eq!(
            compute_non_linux_chrome_mode(&docked, false, false),
            NonLinuxChromeMode::BelowContent
        );
        docked.fullscreen = true;
        assert_eq!(
            compute_non_linux_chrome_mode(&docked, false, true),
            NonLinuxChromeMode::AboveTopStrip {
                height: WINDOWS_TOOLBAR_STRIP_HEIGHT
            }
        );
        assert_eq!(
            compute_non_linux_chrome_mode(&docked, false, false),
            NonLinuxChromeMode::AboveFullViewport
        );
        docked.tools_visible = false;
        assert_eq!(
            compute_non_linux_chrome_mode(&docked, false, true),
            NonLinuxChromeMode::BelowContent
        );
    }

    #[test]
    fn key_mappers_translate_common_shortcuts() {
        assert_eq!(windows_vk_to_key_name(0x4C), Some("l"));
        assert_eq!(windows_vk_to_key_name(0x1B), Some("Escape"));
        assert_eq!(windows_vk_to_key_name(0x7B), Some("F12"));
        assert_eq!(windows_vk_to_key_name(0xBF), Some("slash"));
        assert_eq!(macos_key_to_key_name(53, None).as_deref(), Some("Escape"));
        assert_eq!(macos_key_to_key_name(37, Some("l")).as_deref(), Some("l"));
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
    fn double_slash_script_and_nonce_validation_work_for_both_transports() {
        let nonce_a = generate_content_slash_nonce();
        let nonce_b = generate_content_slash_nonce();
        assert_eq!(nonce_a.len(), 32);
        assert_ne!(nonce_a, nonce_b);

        assert!(parse_windows_slash_message_nonce(
            &format!(r#"{{"__nimbleSlash":"{nonce_a}"}}"#),
            &nonce_a
        ));
        assert!(!parse_windows_slash_message_nonce(
            &format!(r#"{{"__nimbleSlash":"{nonce_b}"}}"#),
            &nonce_a
        ));
        assert!(!parse_windows_slash_message_nonce("not json", &nonce_a));
        assert!(!parse_windows_slash_message_nonce(
            r#"{"__nimbleSlash":""}"#,
            ""
        ));

        let win_js = build_double_slash_content_script(&nonce_a, SlashTransport::WindowsWebMessage);
        assert!(win_js.contains(&nonce_a));
        assert!(win_js.contains("window.chrome.webview"));
        assert!(win_js.contains("__nimbleSlashFwd"));
        assert!(win_js.contains("stopImmediatePropagation"));

        let wk_js =
            build_double_slash_content_script(&nonce_b, SlashTransport::WebKitMessageHandler);
        assert!(wk_js.contains(&nonce_b));
        assert!(wk_js.contains("messageHandlers.nimbleSlash"));
        assert!(wk_js.contains("__nimbleSlashFwd"));
    }
}
