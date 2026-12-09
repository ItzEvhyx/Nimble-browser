# Nimble Browser — Cross-Platform Architecture & Implementation Plan

> **Status:** **Milestone P0 completed** (cross-platform `platform/` module, pure-Rust HTTP/crypto/keyring/clipboard/task-manager, `tauri-plugin-dialog`, `tauri-plugin-single-instance`, `get_platform_info`, and multi-OS GitHub Actions CI). Ready for Milestone P1 (`BrowserEngine` trait extraction) → P2 (Windows WebView2) → P3 (macOS WKWebView).
> **Scope:** Bring **Nimble** from Linux-only (WebKitGTK 4.1 + GTK3) to first-class **Linux, Windows, and macOS** support while preserving Nimble's clear-glass aesthetic, security boundary, built-in extensions (BetterMarks), and low-overhead native performance.
> **Reference Architecture:** Mirrors the proven cross-platform patterns established in **Thocci** (`/home/yhvhan/Thocci`) — OS-dispatched Rust backends, platform-agnostic state machines tested on all OSes, Tauri 2 plugins, multi-OS GitHub Actions CI/release matrices, NSIS/DMG/DEB bundles, signed auto-updates, and SHA-256 verified install scripts.

---

## 1. Executive Summary & Lessons Adopted from Thocci

Analyzing `/home/yhvhan/Thocci` reveals five structural habits that make a Tauri 2 + Rust desktop app maintainable across **Linux, Windows, and macOS**:

| Thocci Pattern | Where in Thocci | How Nimble Will Adopt It |
| --- | --- | --- |
| **Pure logic in `mod.rs`, thin OS glue in `linux.rs` / `windows.rs` / `macos.rs`** | `crates/thocci-core/src/input/{mod,linux,windows,macos}.rs`, `src-tauri/src/platform.rs` | Extract every pure browser state machine (tabs, workspaces, history, shields rules, extensions, layout math, shortcut parsing) from `lib.rs` and isolate engine/OS APIs behind a clean `platform/` + `engine/` boundary so **every OS's logic is unit-tested on all CI runners**. |
| **Unified cross-platform paths + env override** | `crates/thocci-core/src/paths.rs` (`THOCCI_STATE_DIR`) | Centralize profile/state roots in `src-tauri/src/platform/paths.rs` (`XDG_DATA_HOME` on Linux, `%LOCALAPPDATA%\Nimble` on Windows, `~/Library/Application Support/io.github.itzevhyx.nimble` on macOS) with `NIMBLE_PROFILE_DIR` override for tests & portable runs. |
| **Target-scoped Cargo dependencies & Tauri 2 plugins** | `src-tauri/Cargo.toml` (`[target.'cfg(...)'.dependencies]`, `tauri-plugin-dialog`, `tauri-plugin-single-instance`, `tauri-plugin-updater`) | Replace Linux-only `gtk::FileChooserDialog`, Unix domain socket IPC, `curl`, `openssl`, and `secret-tool` shell-outs with cross-platform Rust crates and Tauri 2 plugins. |
| **Multi-OS CI matrix (`ubuntu`, `windows`, `macos`)** | `.github/workflows/ci.yml` | Add GitHub Actions CI enforcing `npm ci`, `npm run build`, `npm test`, `cargo fmt --check`, `cargo clippy -- -D warnings`, and `cargo test` on all three OSes on every PR/push. |
| **Multi-target Release pipeline + NSIS/DMG/DEB + signed `latest.json` + installers** | `.github/workflows/release.yml`, `src-tauri/windows/hooks.nsh`, `install.sh`, `install.ps1` | Publish `Nimble-Setup-x64.exe` (NSIS with update-safe `hooks.nsh`), `Nimble-macOS.dmg` (Apple Silicon + Intel + Universal), `Nimble-Linux-{x64,arm64}.deb` + tarballs, signed `latest.json` for `tauri-plugin-updater`, and `install.sh` / `install.ps1`. |

### The Key Difference Between Thocci and Nimble

Thocci renders a single Tauri WebView dashboard plus an OS keyboard hook daemon. **Nimble is a full multi-webview desktop browser** that currently embeds **609 Linux-specific lines across 9 Rust files** (including **177 `#[cfg(target_os = "linux")]` blocks in `src-tauri/src/lib.rs`** alone) directly calling GTK3, Cairo, WebKitGTK 4.1, libsoup3, `/proc`, `xdg-*`, `curl`, `openssl`, and `secret-tool`.

Because Tauri 2 delegates to each OS's native system WebView engine, Nimble must bridge **three different native engines and compositors**:

| Target OS | Native Web Engine | Native Windowing / Compositor | Rust Native Bindings |
| --- | --- | --- | --- |
| **Linux** | **WebKitGTK 4.1** (WebKit) | GTK3 + GDK + Cairo (`input_shape_combine_region`) | `webkit2gtk`, `gtk`, `gdk`, `gio`, `glib`, `soup3` *(already implemented)* |
| **Windows** | **Edge WebView2** (Chromium) | Win32 (`HWND`) + DWM / DirectComposition | `windows` (`Win32_UI_WindowsAndMessaging`, `Win32_Graphics_Dwm`, `Win32_System_ProcessStatus`), `webview2-com` |
| **macOS** | **WKWebView** (WebKit) | AppKit (`NSWindow`, `NSView`, `NSVisualEffectView`) | `objc2`, `objc2-foundation`, `objc2-app-kit`, `objc2-web-kit`, `security-framework` |

---

## 2. Complete Audit of Linux-Coupled Subsystems in Nimble

Every Linux-only dependency currently in `src-tauri/` was audited and grouped into **4 tiers** (from easiest to hardest to port):

### Tier 1 — Replace Linux CLI / POSIX Shell-Outs with Pure-Rust Cross-Platform Crates
These currently break immediately on Windows/macOS and can be made 100% cross-platform in one pass before touching native WebView engines:

| Subsystem | Current Linux Implementation | Cross-Platform Replacement |
| --- | --- | --- |
| **Password Vault (`passwords.rs`)** | Shells out to `secret-tool` (GNOME Keyring) and `openssl` CLI for encryption; uses `std::os::unix::fs::PermissionsExt`. | Use Rust **`keyring`** crate (Linux Secret Service, Windows Credential Manager, macOS Keychain) + pure-Rust **`aes-gcm`** & **`rand`** (with one-time read fallback for existing Linux `openssl`-encrypted vaults). |
| **HTTP Fetching (`lib.rs`, `bettermarks`, `translate`)** | Shells out to `Command::new("curl")` for favicons, BetterMarks remote background imports, and translation requests. | Pure-Rust **`ureq`** (or `reqwest` with `rustls-tls`) — zero external `curl` binary dependency, works identically on Windows/macOS/Linux. |
| **File Open / Save Dialogs (`lib.rs`)** | `gtk::FileChooserDialog` (`pick_local_file`, wallpapers, QR save, Save Page As, BetterMarks JSON import/export). | **`tauri-plugin-dialog`** (native GTK/Portal on Linux, Common Item Dialog on Windows, `NSOpenPanel`/`NSSavePanel` on macOS). |
| **Clipboard (text & QR PNG) (`lib.rs`)** | GTK/Wayland clipboard helpers. | **`arboard`** (or `tauri-plugin-clipboard-manager`) supporting both UTF-8 text and RGBA/PNG images across Win32, Cocoa, and Wayland/X11. |
| **Single-Instance & External Open (`lib.rs`)** | Custom Unix domain socket (`std::os::unix::net::UnixListener` / `UnixStream`). | **`tauri-plugin-single-instance`** (exact pattern used in Thocci) handling URL/PDF forwarding on Windows, macOS (`open-url` event), and Linux. |
| **Atomic File Writes & Paths (`wallpapers.rs`, `storage.rs`, `history.rs`)** | Unix `fs::rename` over existing target (fails on Windows when destination exists if not handled!) + XDG env assumptions. | Dedicated `platform/paths.rs` (mirroring Thocci's `paths.rs`) + Windows-safe atomic replace (`rename` with remove-or-`MoveFileExW(MOVEFILE_REPLACE_EXISTING)` fallback). |

### Tier 2 — OS Integration Modules (`src-tauri/src/platform/{linux,windows,macos}.rs`)

| Subsystem | Linux (Existing) | Windows Target | macOS Target |
| --- | --- | --- | --- |
| **Default Browser (`system_integration.rs`)** | `xdg-settings` / `xdg-mime` + `.desktop` | Register URL/file ProgIDs (`NimbleHTML`) in `HKCU\Software\RegisteredApplications` (via NSIS + runtime check) and launch `ms-settings:defaultapps` (Windows 10/11 blocks silent programmatic default changes). | Declare `CFBundleURLTypes` (`http`, `https`) and `CFBundleDocumentTypes` (`html`, `pdf`) in `Info.plist`; check via `LSCopyDefaultHandlerForURLScheme` and prompt via `NSWorkspace` / System Settings. |
| **Desktop Web App Shortcuts (`webapp.rs`)** | Writes `~/.local/share/applications/*.desktop` | Create `.lnk` shortcut in Start Menu / Desktop pointing to `nimble.exe --app=<url>` using COM `IShellLink` (via `windows` crate) and converted `.ico`. | Generate a minimal launcher `.app` bundle in `~/Applications/Nimble Apps/` (with `Info.plist`, `.icns`, and small exec stub invoking `open -n -a Nimble --args --app=<url>`). |
| **Task Manager (`task_manager.rs`)** | Parses `/proc/stat`, `/proc/meminfo`, `/proc/<pid>/*` + `webext/procname.c`. | **`sysinfo`** crate (or Win32 `CreateToolhelp32Snapshot` + `GetProcessMemoryInfo`) + WebView2 `ICoreWebView2Environment8::GetProcessInfos` for accurate per-tab renderer PIDs. | **`sysinfo`** crate (`proc_pidinfo` / `libproc`) + `WKWebView` PID (`_webProcessIdentifier` or process-tree grouping under main PID). |
| **Spellcheck Languages (`system_integration.rs`)** | Enchant / GTK spellcheck dictionaries. | Windows built-in WinRT/WebView2 spellcheck (automatic via OS language packs; read installed input languages from Registry / WinRT). | Native macOS `NSSpellChecker` (built into `WKWebView` automatically; enumerate languages via `NSSpellChecker.sharedSpellChecker.availableLanguages`). |
| **Keyboard Modifiers (`Ctrl` vs `Cmd`)** | `Ctrl+*` everywhere. | `Ctrl+*` (identical to Linux). | **Primary modifier = `Cmd` (`⌘`)** (`Cmd+T`, `Cmd+W`, `Cmd+L`, `Cmd+R`, `Cmd+F`, `Cmd+Shift+B/S/A`, etc.), exposed to frontend via `PlatformInfo.primaryModifier` so tooltips, menus, and BetterMarks shortcut badges show `⌘` on macOS and `Ctrl` on Windows/Linux! |

### Tier 3 — Multi-WebView Browser Engine Abstraction (`src-tauri/src/engine/`)

Right now `src-tauri/src/lib.rs` (~16,600 lines) mixes Tauri commands, browser state, and WebKitGTK FFI together. Before writing Windows or macOS engine code, Nimble **must extract a clean `BrowserEngine` abstraction** (`src-tauri/src/engine/{mod,webkitgtk,webview2,wkwebview}.rs`):

```text
src-tauri/src/
  platform/
    mod.rs              # PlatformInfo, PathLayout, PrimaryModifier, pure geometry/shortcut logic
    paths.rs            # Cross-platform profile/data/cache dirs + NIMBLE_PROFILE_DIR override
    linux.rs            # XDG, Hyprland/Sway helpers, GTK main-thread dispatch
    windows.rs          # Win32 Registry, ShellLink, DWM glass, HWND helpers
    macos.rs            # AppKit, NSVisualEffectView, Keychain/LaunchServices helpers
  engine/
    mod.rs              # TabHandle, EngineCapabilities, NavigationEvents, ContentFilterEngine, CookieRecord
    webkitgtk.rs        # Existing Linux WebKitGTK 4.1 implementation moved cleanly out of lib.rs
    webview2.rs         # Windows Edge WebView2 backend (ICoreWebView2* via webview2-com + windows)
    wkwebview.rs        # macOS WKWebView backend (objc2-web-kit + objc2-app-kit)
```

Mapping each core browser capability across the 3 engines:

| Browser Capability | Linux (`webkitgtk.rs`) | Windows (`webview2.rs`) | macOS (`wkwebview.rs`) |
| --- | --- | --- | --- |
| **Per-Tab WebView & Bounds** | `webkit2gtk::WebView` inside `gtk::Fixed` | `ICoreWebView2Controller` bound to content `HWND`; `put_Bounds` + `put_IsVisible` | `WKWebView` subview inside content `NSView`; `setFrame:` + `setHidden:` |
| **Navigation, History & Zoom** | `load_uri`, `go_back`/`go_forward`, `set_zoom_level` | `Navigate`, `GoBack`/`GoForward`, `put_ZoomFactor` | `loadRequest:`, `goBack`/`goForward`, `pageZoom` (macOS 11+) |
| **Tab Audio Mute & Sleep** | `set_is_muted`; unload/destroy WebView on sleep | `ICoreWebView2_8::put_IsMuted`; **`ICoreWebView2_3::TrySuspend`** (native Chromium freeze!) | `setAllMediaPlaybackSuspended:` / JS mute + unload-to-URL on sleep |
| **Private / Incognito Profile** | `WebsiteDataManager::new_ephemeral()` | `ICoreWebView2ControllerOptions::put_IsInPrivateModeEnabled(true)` (shared private `ICoreWebView2Environment`) | Shared `WKWebsiteDataStore.nonPersistentDataStore()` |
| **Downloads** | `WebContext::connect_download_started` | `ICoreWebView2_4::add_DownloadStarting` (`ICoreWebView2DownloadOperation` progress/cancel/path) | `WKNavigationDelegate` + `WKDownloadDelegate` |
| **Shields / Ad Blocking** | `UserContentFilterStore` (WebKit JSON) + JS script | `AddWebResourceRequestedFilter` + Rust EasyList/domain matcher (reusing `shields.rs` parser!) + `AddScriptToExecuteOnDocumentCreated` | **`WKContentRuleListStore`** — consumes the **exact same WebKit JSON** already compiled by `shields.rs`! + `WKUserScript` |
| **Cookies & Clear Site Data** | `WebsiteDataManager` + `soup3` `CookieManager` | `ICoreWebView2CookieManager` + `ICoreWebView2Profile2::ClearBrowsingDataInTimeRange` | `WKHTTPCookieStore` + `WKWebsiteDataStore.removeDataOfTypes:modifiedSince:` |
| **Site Permissions** | `connect_permission_request` | `add_PermissionRequested` (Camera, Mic, Geolocation, Notifications, Clipboard, Autoplay) | `WKUIDelegate` (`requestMediaCapturePermissionForOrigin`, etc.) |
| **TLS Certificate Info** | `gio::TlsCertificate` on `LoadEvent::Committed` | `add_ServerCertificateErrorDetected` + `ICoreWebView2NavigationCompletedEventArgs` / `GetSecurityState` | `WKWebView.serverTrust` → `SecTrustCopyCertificateChain` |
| **Find in Page** | `FindController` | `ICoreWebView2_28::Find` (or injected lightweight range highlighter fallback on older runtimes) | Injected JS highlight/scroll controller (matches Safari/WebKit extension pattern) |
| **Context Menus (Link/Page/Translate/QR)** | `connect_context_menu` (`webkit2gtk::ContextMenu`) | `ICoreWebView2_11::add_ContextMenuRequested` (native Win32 menu customization!) | Subclass `WKWebView` `willOpenMenu:withEvent:` (`NSMenu`) |
| **Web Inspector / DevTools** | Embedded `WebInspector` (right dock or detached) | `OpenDevToolsWindow()` (native Chromium DevTools — detached by default; optional Win32 `SetParent` dock research) | `developerExtrasEnabled` + native Safari Web Inspector (detached) |
| **Auth / Password Autofill Bridge** | `UserContentManager` + `nimbleAuth` message handler | `AddScriptToExecuteOnDocumentCreated` + `add_WebMessageReceived` | `WKUserContentController` + `WKScriptMessageHandler` |
| **Window-Level Shortcuts** | `gtk::EventControllerKey` (Capture phase) | `ICoreWebView2Controller::add_AcceleratorKeyPressed` + Win32 window subclass `WM_KEYDOWN` | `NSEvent.addLocalMonitorForEventsMatchingMask:` + `NSMenu` key equivalents |

### Tier 4 — The Compositing & Floating-Chrome Architecture (Highest Technical Risk)

This is the single most important architectural decision for making Nimble look and feel identical across all three OSes:

* **Linux (Current):** `shell-topbar` is a single full-viewport transparent GTK WebView raised above `content_host`, using **Cairo `input_shape_combine_region`** so clicks outside `chrome_rects` pass straight through to websites underneath, while floating popups, `.canvas-rim`, and the `900×675` BetterMarks overlay float seamlessly over any webpage.
* **macOS (Clean 1:1 Match):**
  * `WKWebView` supports genuine transparency (`setValue:@NO forKey:@"drawsBackground"`) inside AppKit's Core Animation layer tree.
  * Subclass/wrap the topbar `NSView` with a custom `hitTest:` method that checks `chrome_rects` (or `modal` flag) and returns `nil` outside active chrome regions so mouse & scroll events pass straight through to the underlying content `WKWebView` — **exact architectural parity with Linux!**
  * Bonus: macOS can back floating chrome panels with native **`NSVisualEffectView`** (true real-time frosted glass blur with zero CPU snapshot overhead), disabling `backdrop.rs` polling on macOS.
* **Windows (Critical Win32 / WebView2 Airspace Constraint):**
  * In Win32, a standard `HWND`-hosted WebView2 (`CreateCoreWebView2Controller`) is a separate child window that **does not reliably composite transparent pixels or click-through regions over another sibling `HWND` WebView2** (classic Win32 airspace problem).
  * **Two Viable Windows Approaches (with clear recommendation):**
    1. **Recommended — Split Surface Architecture (Top Strip + Owned Transparent Overlay Window):**
       * `shell-topbar` occupies ONLY the non-overlapping top tab strip (`0..PAGE_TOP`, `48px` height) — zero overlap with content WebView2s during normal browsing, so 100% native 60/120fps scrolling, zero airspace bugs, and minimal RAM!
       * When the user reveals floating controls, opens a toolbar popup (Downloads / Extensions / Shields / Site Info / Menu), opens a modal dialog (QR / Delete Data / Task Manager), or opens **BetterMarks (`900×675` or Categorize card)**, Nimble shows a **transparent, borderless, owned child popup `HWND` (`WS_EX_LAYERED` / `WS_EX_TOOLWINDOW`)** positioned strictly over the active window's bounds (synchronized on window move/resize via `WM_WINDOWPOSCHANGED`)!
       * Because it is a real owned popup window with `DefaultBackgroundColor = transparent`, Win32 DWM composites its alpha shadows and rounded corners cleanly **above** any content WebView2 with zero flickering, zero airspace clipping, and crisp click-outside dismissal!
    2. *Alternative (Research Option):* **WebView2 Visual Hosting (`CreateCoreWebView2CompositionController`)** using DirectComposition visual trees inside a single `HWND` (allows true single-window layered composition like Linux/macOS, but adds significant DirectComposition + Win32 pointer-forwarding complexity).
  * **Recommendation:** Start with **Approach 1 (Top Strip + Owned Transparent Overlay Window)** on Windows for rock-solid reliability and rapid parity, keeping `engine/webview2.rs` modular so DirectComposition visual hosting can be evaluated later if desired.

---

## 3. Frontend & Built-In Extensions Cross-Platform Readiness

Good news: **~95% of Nimble's TypeScript frontend (`src/`) and 100% of BetterMarks (`src/extensions/bettermarks/`) are ALREADY platform-independent!** Only a small set of targeted adaptations are needed:

1. **Platform Info Command (`get_platform_info`, mirroring Thocci's `PlatformInfo`):**
   - Expose `{ os: "linux" | "windows" | "macos", arch, primaryModifier: "Ctrl" | "⌘", supportsDockedInspector: boolean, supportsNativeGlass: boolean }` to `src/main.ts` and `src/extensions/client.ts`.
2. **macOS Shortcut Label Adaptation:**
   - Replace hardcoded `"Ctrl+"` display badges in Quick Settings, Tab Search, Settings, and BetterMarks' Shortcuts/About modals with `Cmd+` / `⌘` on macOS (while keeping `Ctrl+` on Windows & Linux).
   - Map `event.metaKey` on macOS wherever `event.ctrlKey` is checked for browser shortcuts (`src/main.ts` and `src/extensions/bettermarks/popup.ts`).
3. **macOS Window Controls Placement:**
   - On macOS, window traffic lights (`close`, `minimize`, `maximize`) sit on the **top-left** (either native `TitleBarStyle::Overlay` traffic lights with left tab-bar padding, or Nimble's monochrome buttons moved to the left on `data-os="macos"`).
4. **Tab Drag-and-Drop (`tab_drag.rs`):**
   - Replace Linux GTK/GDK/Hyprland drag-tear-out with a cross-platform pointer-tracking coordinator using Tauri window coordinates so dragging tabs across windows works identically on Windows, macOS, and Linux.
5. **BetterMarks Built-In Extension:**
   - Already uses `nimbleExt` RPC → Rust `extensions/bettermarks.rs`! Once Tier 1 replaces `curl` with `ureq` and `gtk::FileChooserDialog` with `tauri-plugin-dialog`, **BetterMarks works 100% out of the box on Windows, macOS, and Linux** with zero changes to `popup.html`, `popup.css`, `bg-crop.ts`, or `categorize-overlay.ts`!

---

## 4. Packaging, CI/CD, Auto-Updates & Installers (Mirroring Thocci)

Adopt Thocci's exact distribution setup so Nimble ships cleanly to all three platforms from Git tags (`v*`):

### 4.1 `src-tauri/tauri.conf.json` Bundle Targets
Update `"targets": ["deb"]` → `"targets": "all"` (controlled per-runner via `--bundles` in CI, exactly like Thocci):
- **Windows:** `nsis` (`installMode: "currentUser"`, LZMA compression, `src-tauri/windows/hooks.nsh` that registers `NimbleHTML` ProgID and guards `%LOCALAPPDATA%\Nimble` with `$UpdateMode <> 1` so updates never wipe profiles, passwords, or BetterMarks bookmarks!) + `msi`.
- **macOS:** `app`, `dmg` (660×400 layout with `Nimble.app` → `Applications` drop target; `Info.plist` declaring `http`/`https`/`html`/`pdf` browser handlers).
- **Linux:** `deb` (+ optional `AppImage` / `.tar.gz` desktop archive for Arch/CachyOS/Fedora users).

### 4.2 GitHub Actions Workflows
1. **`.github/workflows/ci.yml`** (modeled directly on Thocci's `ci.yml`):
   - Matrix: `[ubuntu-latest, windows-latest, macos-latest]` (`fail-fast: false`).
   - Steps: install Linux WebKitGTK deps on Ubuntu → Node 22 (`npm ci && npm run build && npm test`) → Rust stable (`rustfmt`, `clippy`) → `cargo fmt --check` → `cargo clippy --all-targets -- -D warnings` → `cargo test --locked`.
   - Syntax-check `install.sh` (`bash -n`) and `install.ps1` (PowerShell AST parser).
2. **`.github/workflows/release.yml`** (modeled directly on Thocci's `release.yml`):
   - Triggered on `v*` tags and `workflow_dispatch`.
   - Build matrix:
     - `x86_64-pc-windows-msvc` (`windows-latest`, bundles `nsis,msi` → `Nimble-Setup-x64.exe`)
     - `aarch64-apple-darwin` (`macos-latest`, bundles `app,dmg` → `Nimble-macOS-AppleSilicon.dmg`)
     - `x86_64-apple-darwin` (`macos-latest`, bundles `app,dmg` → `Nimble-macOS-Intel.dmg`)
     - `universal-apple-darwin` (`macos-latest`, bundles `app,dmg` → `Nimble-macOS.dmg`)
     - `x86_64-unknown-linux-gnu` (`ubuntu-latest`, bundles `deb` → `Nimble-Linux-x64.deb` + tarball)
     - `aarch64-unknown-linux-gnu` (`ubuntu-24.04-arm`, bundles `deb` → `Nimble-Linux-arm64.deb` + tarball)
   - Generates SHA-256 checksums, optional Tauri updater signatures (`TAURI_SIGNING_PRIVATE_KEY`), and signed `latest.json` for `tauri-plugin-updater`.
3. **One-Line Installers (`install.sh` & `install.ps1`):**
   - `install.sh` (Linux + macOS): detects OS/arch, downloads latest GitHub release archive, verifies SHA-256, installs desktop entry / `.app`.
   - `install.ps1` (Windows, ASCII-only for PowerShell 5.1 compatibility like Thocci): verifies SHA-256, installs or runs silent NSIS installer, creates Start Menu shortcut.

### 4.3 Signing & OS Trust Notes (Plan Early)
- **Windows:** Unsigned `.exe`/`.msi` triggers SmartScreen warnings until signed with an Authenticode certificate (e.g., Azure Trusted Signing or SignPath for open-source). WebView2 Evergreen Runtime is pre-installed on Windows 11 and modern Windows 10; NSIS can bundle Tauri's `downloadBootstrapper` mode for older machines.
- **macOS:** Unsigned `.dmg` triggers Gatekeeper quarantine (`xattr -cr /Applications/Nimble.app` workaround for local testers). For public distribution, budget an Apple Developer ID certificate + `notarytool` step in `release.yml`.

---

## 5. Phased Implementation Roadmap (Milestones P0 → P6)

Following Nimble's disciplined milestone-by-milestone workflow, **keep Linux working with zero regressions at every single milestone**:

### Milestone P0 — Cross-Platform Core Cleanup & CI Foundation (Zero Engine Changes Yet)
- Extract `src-tauri/src/platform/paths.rs` (`NIMBLE_PROFILE_DIR` + OS-standard directories + Windows-safe atomic writes).
- Replace `Command::new("curl")` with pure-Rust HTTP (`ureq`), `secret-tool` + `openssl` with `keyring` + `aes-gcm`, `gtk::FileChooserDialog` with `tauri-plugin-dialog`, GTK clipboard with `arboard`, and custom Unix socket single-instance with `tauri-plugin-single-instance`.
- Add `get_platform_info` IPC command and adapt frontend shortcut labels (`Ctrl` vs `⌘`).
- Add `.github/workflows/ci.yml` verifying `cargo check` / `cargo test` compiles cleanly on `ubuntu-latest`, `windows-latest`, and `macos-latest` (with stub engine backends on Windows/macOS initially).
- **Gate:** All 3 OSes pass CI green (`npm test` + `cargo test`) with zero Linux regressions.

### Milestone P1 — Extract `BrowserEngine` Trait & Refactor `lib.rs`
- Decompose Linux WebKitGTK code out of `src-tauri/src/lib.rs` into `src-tauri/src/engine/mod.rs` and `src-tauri/src/engine/webkitgtk.rs`.
- Separate `platform/{mod,linux,windows,macos}.rs` for shortcuts, default browser, web apps, task manager (`sysinfo`), and spellcheck.
- **Gate:** Linux binary behaves 100% identically to today; `lib.rs` shrinks dramatically to OS-agnostic orchestration + Tauri commands; all existing Rust & WebKitGTK integration tests pass.

### Milestone P2 — Windows Backend (`engine/webview2.rs` & `platform/windows.rs`)
- Implement Win32 + Edge WebView2 (`webview2-com` + `windows` crate):
  - Topbar strip + owned transparent overlay popup `HWND` (synchronized on window move/resize/DPI change) for floating controls, popups, dialogs, and BetterMarks.
  - Multi-tab `ICoreWebView2Controller` lifecycle, navigation, back/forward/reload, zoom, mute, `TrySuspend` tab sleep, and split view.
  - Private windows (`IsInPrivateModeEnabled`), downloads (`DownloadStarting`), permissions (`PermissionRequested`), context menu (`ContextMenuRequested`), DevTools (`OpenDevToolsWindow`), and global shortcuts (`AcceleratorKeyPressed` + `Ctrl+Shift+B/S/A`).
  - Shields ad/tracker blocking via `AddWebResourceRequestedFilter` reusing Nimble's EasyList matcher + document-start script injection.
  - Windows Task Manager (`GetProcessInfos` + `sysinfo`), Registry default browser deep-link, and `.lnk` Web App shortcuts.
- **Gate:** Full browsing, Shields, downloads, BetterMarks (with local cropped wallpapers), and all shortcuts verified on Windows 11/10.

### Milestone P3 — macOS Backend (`engine/wkwebview.rs` & `platform/macos.rs`)
- Implement AppKit + `WKWebView` (`objc2`, `objc2-app-kit`, `objc2-web-kit`):
  - Transparent full-viewport `shell-topbar` `WKWebView` with custom `hitTest:` pass-through (exact parity with Linux!) + optional `NSVisualEffectView` frosted glass.
  - Left-side traffic light layout (`data-os="macos"`) and `Cmd` (`⌘`) shortcut bindings (`Cmd+Shift+B/S/A`, `Cmd+T/W/L/R/F`, etc.).
  - Multi-tab `WKWebView` lifecycle, split view, private `nonPersistentDataStore()`, `WKDownloadDelegate`, `WKHTTPCookieStore`, `SecTrust` TLS inspection, `WKUIDelegate` permissions, and `NSMenu` context menus.
  - Shields via `WKContentRuleListStore` reusing Nimble's existing WebKit content-blocker JSON directly!
  - macOS `.app` Web App launcher generator and `Info.plist` browser URL/document registration.
- **Gate:** Full browsing, Shields, downloads, BetterMarks, `⌘` shortcuts, and native glass verified on Apple Silicon & Intel macOS.

### Milestone P4 — Cross-Platform Tab Drag-and-Drop & Multi-Window Polish
- Replace GTK/GDK/Hyprland-only tear-out in `tab_drag.rs` with pointer-coordinate cross-window drag & drop working across Win32, Cocoa, and Wayland/X11.
- Verify HiDPI mixed-monitor scaling (100% / 125% / 150% / 200% Retina) on all three OSes.

### Milestone P5 — Packaging, Release Pipeline, Updater & Installers
- Configure `tauri.conf.json` (`nsis` + `src-tauri/windows/hooks.nsh`, `dmg` + `Info.plist`, `deb` + tarball), `tauri-plugin-updater` with signed `latest.json`, `.github/workflows/release.yml`, `install.sh`, and `install.ps1` (directly following Thocci's release workflow).
- **Gate:** Tagged release builds and publishes signed, checksummed installers for Windows x64, macOS Universal/Apple Silicon/Intel, and Linux x64/arm64; clean install + in-app update preserves user profiles, passwords, and BetterMarks data on every OS.

### Milestone P6 — Cross-Platform E2E Parity Matrix & Performance Benchmark
- Run the full parity checklist (browsing, Shields, Site Info, downloads, private windows, split view, DevTools, password vault, BetterMarks + local wallpapers + Brave↔Nimble JSON round-trip, default browser, Web Apps) across Linux, Windows, and macOS.
- Benchmark startup time and idle/5-tab RAM against Brave/Edge/Safari on each OS.

---

## 6. Key Risks & Decisions to Confirm Before Starting P0

1. **Windows Compositing Strategy:** Confirm whether to proceed with the recommended **Top Strip + Owned Transparent Popup `HWND`** architecture on Windows (fast, zero WebView2 airspace bugs) vs investing upfront in DirectComposition visual hosting (`ICoreWebView2CompositionController`).
2. **macOS Modifier Keys:** Confirm mapping primary shortcuts to **`Cmd` (`⌘`)** on macOS (including `Cmd+Shift+B/S/A` for BetterMarks) while keeping `Ctrl` on Windows and Linux.
3. **Engine-Specific DevTools & Shields Trade-offs:**
   - On Windows (WebView2) and macOS (WKWebView), native DevTools open detached cleanly (matching Nimble's existing detached inspector fallback), whereas Linux retains the right-docked GTK inspector.
   - On Windows, Shields will use `AddWebResourceRequestedFilter` backed by Nimble's existing EasyList rules (instead of WebKit's `UserContentFilterStore`).
4. **Release Signing & Auto-Updater:** Confirm whether to include `tauri-plugin-updater` + signed `latest.json` (same setup as Thocci's `~/.tauri/` keypair) in P5, and whether macOS notarization / Windows Authenticode signing will be configured now or deferred to public release.
