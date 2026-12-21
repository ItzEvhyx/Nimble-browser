# Nimble Browser IPC & Internal Pages Inventory

**Last verified:** 2026-12-20 · **Drift guard:** [tests/ipcSecurity.test.ts](../tests/ipcSecurity.test.ts) (runs in `npm test`).

Every cross-process IPC channel in Nimble Browser is inventoried below with its **name**, **direction**, **privilege/trust level**, and **input schema / validation boundary**. Any undocumented or unregistered channel fails automated CI tests.

---

## Trust Levels

| Level | Description |
| --- | --- |
| `shell-trusted` | Tauri shell webview (`shell-topbar` or `shell-topbar-*`) verified by both `src-tauri/capabilities/shell.json` and Rust `trusted_caller_window` / `trusted_caller_window_from_app`. Accessible to regular and private shell windows. |
| `shell-regular` | `shell-trusted` + Rust `state.require_regular(&win)` — denied to private/incognito windows. |
| `shell-ext` | `shell-trusted` + Rust `ensure_extension_authorized(&state, ext_id, perm)` (capability manifest + signed remote kill-switch check). |
| `onboarding-only` | Restricted exclusively to the `shell-topbar-onboarding` webview label (`webview.label() == ONBOARDING_WINDOW_LABEL`). |
| `renderer-isolated-world` | WebKitGTK content renderer (`WebKitWebProcess`) isolated world (`NIMBLE_INTERNAL_WORLD`) → privileged browser process. Treated as **hostile** in Rust (`src-tauri/src/ipc_validation.rs`) in case of renderer compromise. |
| `browser-to-webext` | Privileged browser process → sandboxed Linux `WebKitWebProcess` (`libnimble_procname.so`). Web content JS cannot send messages on this channel. |
| `browser-to-shell` | Privileged browser process → trusted shell webview (`emit_to(&topbar_label, ...)` or app-wide `emit`). |
| `ext-iframe-to-shell` | Sandboxed BetterMarks iframe (`sandbox="allow-scripts allow-forms allow-same-origin"`) → shell `window` via `postMessage` (`src/extensions/bridge.ts`). |

---

## 1. Tauri Commands (Shell WebView → Privileged Browser Process — 109 Commands)

All 109 commands are declared in `src-tauri/build.rs`, granted exclusively to `["shell-topbar", "shell-topbar-*"]` in `src-tauri/capabilities/shell.json`, registered in `tauri::generate_handler![]`, and authenticate the calling webview in Rust.

### Window, Chrome, Layout & Lifecycle

| Command | Direction | Privilege | Input Schema & Validation |
| --- | --- | --- | --- |
| `get_platform_info` | Shell/Onboarding → Browser | `shell-trusted` / `onboarding-only` | `(none)` |
| `get_shell_state` | Shell → Browser | `shell-trusted` | `(none)` |
| `window_action` | Shell → Browser | `shell-trusted` | `action: WindowAction` (enum: minimize, maximize, close, fullscreen, new window, new private window, etc.) |
| `set_chrome_input_region` | Shell → Browser | `shell-trusted` | `rects: Vec<LogicalRect>` (max 16 rects), `suggestions_open: Option<bool>`, `hover_preview_open: Option<bool>`, `hover_preview_tracking: Option<HoverPreviewTracking>`, `tab_ui: Option<TabUi>`, `tab_drop_slots: Option<Vec<TabDropSlot>>` (truncated to 128, finite midpoints) |
| `set_banner_height` | Shell → Browser | `shell-trusted` | `height: f64` (clamped finite range) |
| `toggle_overlay` | Shell → Browser | `shell-trusted` | `overlay: ActiveOverlay` (typed enum) |
| `toggle_sidebar` | Shell → Browser | `shell-trusted` | `(none)` |
| `set_sidebar_open` | Shell → Browser | `shell-trusted` | `open: bool` |
| `sidebar_transition_finished` | Shell → Browser | `shell-trusted` | `(none)` |
| `popup_transition_finished` | Shell → Browser | `shell-trusted` | `(none)` |
| `tools_transition_finished` | Shell → Browser | `shell-trusted` | `(none)` |
| `dismiss_active_overlay` | Shell → Browser | `shell-trusted` | `(none)` |
| `dismiss_popup_outside` | Shell → Browser | `shell-trusted` | `(none)` |
| `dismiss_tools_outside` | Shell → Browser | `shell-trusted` | `(none)` |
| `focus_content` | Shell → Browser | `shell-trusted` | `(none)` |
| `respond_close_window_prompt` | Shell → Browser | `shell-trusted` | `confirm: bool`, `dont_ask_again: Option<bool>` |
| `complete_onboarding` | Onboarding → Browser | `onboarding-only` | `(none)` |
| `close_onboarding` | Onboarding → Browser | `onboarding-only` | `(none)` |

### Tabs, Workspaces, Navigation & Suggestions

| Command | Direction | Privilege | Input Schema & Validation |
| --- | --- | --- | --- |
| `tab_action` | Shell → Browser | `shell-trusted` | `action: TabAction` (typed enum; tab IDs scoped to caller window) |
| `prepare_tab_drag` | Shell → Browser | `shell-trusted` | `id: u64` |
| `begin_native_tab_drag` | Shell → Browser | `shell-trusted` | `id: u64`, `client_x: f64`, `client_y: f64` |
| `workspace_action` | Shell → Browser | `shell-regular` | `action: WorkspaceAction` (typed enum; private windows denied) |
| `navigate_address` | Shell → Browser | `shell-trusted` | `input: String` (`<= 8 KiB`, no NUL; rejects `javascript:`, `data:`, `filesystem:`, `nimble:`, `ipc:`, `asset:`; upgrades bare public domains to HTTPS) |
| `query_address_suggestions` | Shell → Browser | `shell-trusted` | `query: String` (`<= 512` bytes, no NUL), `generation: u64` |
| `navigate_back` | Shell → Browser | `shell-trusted` | `(none)` |
| `navigate_forward` | Shell → Browser | `shell-trusted` | `(none)` |
| `reload_or_stop` | Shell → Browser | `shell-trusted` | `(none)` |
| `reload_tab` | Shell → Browser | `shell-trusted` | `tab_id: Option<u64>`, `bypass_cache: bool` |
| `set_page_zoom` | Shell → Browser | `shell-trusted` | `action: ZoomAction` (typed enum) |
| `find_in_page` | Shell → Browser | `shell-trusted` | `action: FindAction` (typed enum) |
| `get_tab_hover_preview` | Shell → Browser | `shell-trusted` | `tab_id: u64`, `include_thumbnail: Option<bool>`, `include_memory: Option<bool>` |
| `open_quick_site` | Shell → Browser | `shell-regular` | `url: String` (scheme-checked), `background: Option<bool>` |
| `remove_quick_site` | Shell → Browser | `shell-regular` | `origin: String` |
| `pin_local_project` | Shell → Browser | `shell-regular` | `url: String` (loopback validation), `label: Option<String>` |
| `remove_pinned_project` | Shell → Browser | `shell-regular` | `id: u64` |
| `open_pinned_project` | Shell → Browser | `shell-regular` | `id: u64` |

### Internal Pages, History, Downloads & PDF Viewer

| Command | Direction | Privilege | Input Schema & Validation |
| --- | --- | --- | --- |
| `open_downloads_tab` | Shell → Browser | `shell-trusted` | `(none)` |
| `open_history_tab` | Shell → Browser | `shell-trusted` | `(none)` |
| `open_settings_tab` | Shell → Browser | `shell-trusted` | `(none)` |
| `open_legal_tab` | Shell → Browser | `shell-trusted` | `doc: String` (allowlisted doc IDs) |
| `open_history_entry` | Shell → Browser | `shell-regular` | `url: String` (scheme-validated) |
| `remove_history_entry` | Shell → Browser | `shell-regular` | `id: u64` |
| `clear_history` | Shell → Browser | `shell-regular` | `(none)` |
| `cancel_download` | Shell → Browser | `shell-trusted` | `id: u64` (scoped to window/profile) |
| `clear_finished_downloads` | Shell → Browser | `shell-trusted` | `(none)` |
| `remove_download` | Shell → Browser | `shell-trusted` | `id: u64` |
| `open_download` | Shell → Browser | `shell-trusted` | `id: u64`, `confirm_dangerous: Option<bool>` (requires `Some(true)` for dangerous file types) |
| `open_download_externally` | Shell → Browser | `shell-trusted` | `path: String` (`browser.can_access_document(&win, &target)` authorization required) |
| `show_download_in_folder` | Shell → Browser | `shell-trusted` | `id: u64` |
| `render_pdf_page` | Shell → Browser | `shell-trusted` | `path: String` (`can_access_document` + `.pdf` check), `page: u32` (`>= 1`), `dpi: u32` (clamped `72..=300`) |
| `read_active_pdf` | Shell → Browser | `shell-trusted` | Active PDF tab in caller window only, no path parameter, regular PDF file up to 128 MiB |
| `extract_pdf_page_text` | Shell → Browser | `shell-trusted` | `path: String` (`can_access_document` + `.pdf` check), `page: u32` (`>= 1`) |

### Privacy, Site Permissions, Shields & Browsing Data

| Command | Direction | Privilege | Input Schema & Validation |
| --- | --- | --- | --- |
| `get_site_info` | Shell → Browser | `shell-trusted` | `(none)` |
| `update_site_shields` | Shell → Browser | `shell-trusted` | `host: String`, `patch: SiteShieldsPatch` |
| `update_shields_defaults` | Shell → Browser | `shell-regular` | `patch: SiteShieldsPatch` |
| `update_shields_custom_rules` | Shell → Browser | `shell-regular` | `rules: String` (`<= 256 KiB`, no NUL) |
| `toggle_shields_filter_list` | Shell → Browser | `shell-regular` | `list_id: String` (allowlisted built-in catalog ID), `enabled: bool` |
| `set_shields_auto_update` | Shell → Browser | `shell-regular` | `enabled: bool` |
| `update_shields_filter_lists` | Shell → Browser | `shell-regular` | None (fetches allowlisted HTTPS filter lists into profile cache) |
| `update_site_permission` | Shell → Browser | `shell-trusted` | `host: String` (exact web origin validation), `permission: SitePermissionKind`, `permission_state: PermissionState` |
| `reset_site_permissions` | Shell → Browser | `shell-trusted` | `host: String` |
| `respond_permission_prompt` | Shell → Browser | `shell-trusted` | `id: u64` (must match active displayed prompt in focused window), `decision: PermissionPromptDecision` |
| `delete_site_cookie` | Shell → Browser | `shell-trusted` | `url: String`, `name: String`, `domain: String`, `path: String` |
| `clear_site_data` | Shell → Browser | `shell-trusted` | `url: String`, `host: String` |
| `get_browsing_data_summary` | Shell → Browser | `shell-trusted` | `time_range: BrowsingDataTimeRange` |
| `delete_browsing_data` | Shell → Browser | `shell-trusted` | `request: DeleteBrowsingDataRequest` |

### Password Vault & Credentials

| Command | Direction | Privilege | Input Schema & Validation |
| --- | --- | --- | --- |
| `list_saved_logins` | Shell → Browser | `shell-regular` | `(none)` (returns summaries without plaintext passwords) |
| `save_login_credential` | Shell → Browser | `shell-regular` | `origin: String` (HTTP/HTTPS origin), `username: String`, `email: Option<String>`, `site_name: Option<String>`, `credential_secret: String` |
| `delete_saved_login` | Shell → Browser | `shell-regular` | `id: u64` |
| `reveal_login_password` | Shell → Browser | `shell-regular` | `id: u64` |
| `copy_login_password` | Shell → Browser | `shell-regular` | `id: u64` |
| `respond_save_password_prompt` | Shell → Browser | `shell-regular` (on save/never) | `save: bool`, `never: Option<bool>`, `username: Option<String>`, `email: Option<String>`, `credential_secret: Option<String>`, `site_name: Option<String>` (preserves retry prompt on vault failure; rejects missing prompt) |
| `autofill_active_tab` | Shell → Browser | `shell-regular` | `login_id: Option<u64>` (origin-matched against committed active tab URL) |

### Settings, Wallpapers, Tools, QR, Save Page, DevTools & System

| Command | Direction | Privilege | Input Schema & Validation |
| --- | --- | --- | --- |
| `update_preferences` | Shell → Browser | `shell-regular` | `update: UserPreferencesUpdate` (typed struct; download dir & LibreTranslate URL validated) |
| `save_browser_layout_and_restart` | Shell → Browser | `shell-regular` | `layout: String`, `confirm_safeguards: Option<bool>`, `reset_all_preferences: Option<bool>` |
| `reset_preferences_to_defaults` | Shell → Browser | `shell-regular` | `(none)` |
| `get_wallpaper` | Shell → Browser | `shell-trusted` | `index: usize` |
| `get_wallpaper_asset` | Shell → Browser | `shell-trusted` | `id: String` (validated asset ID), `thumbnail: bool` |
| `wallpaper_action` | Shell → Browser | `shell-regular` | `action: WallpaperAction` (typed enum; image decode + bounds checks) |
| `dismiss_qr_dialog` | Shell → Browser | `shell-trusted` | `(none)` |
| `save_qr_image` | Shell → Browser | `shell-trusted` | `(none)` |
| `copy_qr_image` | Shell → Browser | `shell-trusted` | `(none)` |
| `open_page_qr_dialog` | Shell → Browser | `shell-trusted` | `(none)` |
| `copy_url_as_qr_to_clipboard` | Shell → Browser | `shell-trusted` | `url: String` |
| `save_page_as` | Shell → Browser | `shell-trusted` | `(none)` (native file picker) |
| `create_webapp_shortcut` | Shell → Browser | `shell-trusted` | `request: CreateWebappShortcutRequest` (sanitized desktop entry / shortcut fields) |
| `translate_text` | Shell → Browser | `shell-trusted` | `text: String` (bounded `<= 4000` chars), `target_lang: Option<String>` |
| `copy_plain_text` | Shell → Browser | `shell-trusted` | `text: String` (`<= 1 MiB`, no NUL) |
| `inspect_active_page` | Shell → Browser | `shell-trusted` | `(none)` (content page WebInspector only; shell DevTools locked down in release) |
| `inspector_action` | Shell → Browser | `shell-trusted` | `action: InspectorAction` |
| `get_task_manager_snapshot` | Shell → Browser | `shell-trusted` | `(none)` |
| `end_tab_process` | Shell → Browser | `shell-trusted` | `window_label: String`, `tab_id: u64` |
| `get_default_browser_status` | Shell → Browser | `shell-trusted` | `(none)` |
| `get_spellcheck_status` | Shell → Browser | `shell-trusted` | `(none)` |
| `set_as_default_browser` | Shell → Browser | `shell-trusted` | `(none)` |
| `check_for_update` | Shell → Browser | `shell-regular` | `(none)` (signed `latest.json` + `.sig`, HTTPS-only GitHub Releases) |
| `install_update` | Shell → Browser | `shell-regular` | `(none)` (re-verifies signed offer + payload signature) |
| `get_uninstall_info` | Shell → Browser | `shell-trusted` | `(none)` |
| `uninstall_app` | Shell → Browser | `shell-regular` | `keep_data: bool` |

### Built-in Extensions (`BetterMarks` & Kill-Switch)

| Command | Direction | Privilege | Input Schema & Validation |
| --- | --- | --- | --- |
| `ext_get_disabled_extensions` | Shell → Browser | `shell-trusted` | `(none)` (reads signed `disabled_extensions` from `updater-state.json`) |
| `ext_bettermarks_shortcuts` | Shell → Browser | `shell-trusted` | `(none)` |
| `ext_bettermarks_load_state` | Shell → Browser | `shell-ext` (`BookmarksStorage`) | `(none)` |
| `ext_bettermarks_save_state` | Shell → Browser | `shell-ext` (`BookmarksStorage`) | `next_state: BetterMarksState` (bounded 100 cats / 5,000 bookmarks / 50 Google Fonts; SVG/CSS/URL-secret sanitized) |
| `ext_bettermarks_set_shortcut_recording` | Shell → Browser | `shell-ext` (`UiShortcuts` when `true`) | `recording: bool` |
| `ext_bettermarks_save_bg` | Shell → Browser | `shell-ext` (`BookmarksStorage`) | `data_url: String` (raster only, no SVG, `<= 15 MiB`, `<= 8192×8192`), `old_asset_id: Option<String>` (`is_safe_asset_id`) |
| `ext_bettermarks_delete_bg` | Shell → Browser | `shell-ext` (`BookmarksStorage`) | `asset_id: String` (`is_safe_asset_id`) |
| `ext_bettermarks_get_bg` | Shell → Browser | `shell-ext` (`BookmarksStorage`) | `asset_id: String` (`is_safe_asset_id`) |
| `ext_bettermarks_import_remote_bg` | Shell → Browser | `shell-ext` (`NetworkRemoteBackgrounds`) | `url: String` (HTTPS port 443, public-IP DNS check, zero redirects, `<= 10 MiB`, `<= 8192×8192`) |
| `ext_bettermarks_get_favicon` | Shell → Browser | `shell-ext` (`NetworkFavicons`) | `domain: String` (valid non-loopback domain, direct first-party HTTPS, zero redirects) |
| `ext_bettermarks_export_json` | Shell → Browser | `shell-ext` (`FilesImportExport`) | `suggested_filename: String` (sanitized), `json_content: String` (`<= 5 MiB`) |
| `ext_bettermarks_import_json` | Shell → Browser | `shell-ext` (`FilesImportExport`) | `(none)` (native file picker, bounded `<= 5 MiB` UTF-8 read) |
| `ext_bettermarks_open_urls` | Shell → Browser | `shell-ext` (`TabsOpenWeb`) | `urls: Vec<String>` (max 64, `is_extension_accessible_web_url` blocks internal/non-web), `active: bool` |

---

## 2. Native Content-Renderer Script-Message Handlers (WebKitGTK `NIMBLE_INTERNAL_WORLD` → Browser Process — 4 Channels)

All 4 channels are registered exclusively in the isolated script world `NIMBLE_INTERNAL_WORLD` (never exposed to untrusted page JS `window.webkit.messageHandlers`) AND validated defensively in `src-tauri/src/ipc_validation.rs` against a compromised renderer process.

| Handler Name | Direction | Privilege | Input Schema & Hostile-Renderer Validation |
| --- | --- | --- | --- |
| `nimbleSpell` | Content Renderer → Browser | `renderer-isolated-world` | JSON `{"kind":"context","word","editable","selection"}` or `{"kind":"check","seq","words":[...]}`; capped at `<= 32 KiB`, max 256 words/batch, `<= 128` chars/word, `<= 4096` chars selection, control chars stripped |
| `nimbleZoom` | Content Renderer → Browser | `renderer-isolated-world` | Literal string `"in" \| "out" \| "reset"` (`<= 16` bytes); ignored unless sender tab is the active tab |
| `nimbleAuth` | Content Renderer → Browser | `renderer-isolated-world` (regular tabs only) | JSON `{"username","email","password","url","siteName"}`; capped at `<= 16 KiB`, active tab only, **strictly anchored to browser-process committed tab origin** (cross-origin `url` claims rejected), `password <= 4096`, identities `<= 256`, `siteName <= 128` |
| `nimbleShields` | Content Renderer → Browser | `renderer-isolated-world` | `"url:<http(s)://...>"` or `"domain:<hostname>"` (`<= 2 KiB`), or `"cosmetic:{seq,classes,ids}"` (`<= 16 KiB`, max 128 classes & 128 IDs per batch, printable ASCII tokens `<= 128` bytes) |

---

## 3. Native WebKitGTK WebExtension `WebKitUserMessage` Channels (Browser Process → Sandboxed `WebKitWebProcess` — 2 Channels)

Handled by `src-tauri/webext/procname.c` (`libnimble_procname.so`). Unreachable from web content JS.

| Message Name | Direction | Privilege | Payload / Reply Schema |
| --- | --- | --- | --- |
| `nimble-tab-mem` | Browser → WebProcess | `browser-to-webext` | Request: empty → Reply `nimble-tab-mem-reply` `GVariant "(ttu)"` `(pid, pss_or_rss_bytes, live_page_count)` |
| `nimble-idle-trim` | Browser → WebProcess | `browser-to-webext` | Request: empty → Runs `JSGarbageCollect` + glibc `malloc_trim(0)` → Reply `nimble-idle-trim-done` |

---

## 4. Tauri Backend Events (Browser Process → Shell WebView — 13 Events)

| Event Name | Direction | Privilege | Payload |
| --- | --- | --- | --- |
| `shell:state` | Browser → Shell (`emit_to`) | `browser-to-shell` | `ShellSnapshot` (committed URLs, tabs, permissions, downloads, preferences) |
| `shell:focus` | Browser → Shell (`emit_to`) | `browser-to-shell` | `FocusDirective { target }` |
| `shell:pdf-zoom` | Browser → Shell (`emit_to`) | `browser-to-shell` | `PdfZoomEvent` |
| `shell:toast` | Browser → Shell (`emit_to`) | `browser-to-shell` | Redacted toast notification string |
| `shell:translate-selection` | Browser → Shell (`emit_to`) | `browser-to-shell` | Selected text payload for translate popover |
| `shell:file-drop-preview` | Browser → Shell (`emit_to`) | `browser-to-shell` | File drag-over preview state |
| `shell:tab-drop-target` | Browser → Shell (`emit_to`) | `browser-to-shell` | Drag reorder target index |
| `shell:tab-tear-preview` | Browser → Shell (`emit_to`) | `browser-to-shell` | Torn-off tab preview coordinates |
| `shell:tab-drag-ended` | Browser → Shell (`emit_to`) | `browser-to-shell` | `()` |
| `shell:tab-hover-dismiss` | Browser → Shell (`emit_to`) | `browser-to-shell` | Dismissal token |
| `shell:onboarding-completed` | Browser → Shell (`emit_to`) | `browser-to-shell` | `()` |
| `nimble://update-progress` | Browser → Shell (`emit`) | `browser-to-shell` | `UpdateProgress { phase, downloaded, total }` |
| `nimble://extensions-killswitch-updated` | Browser → Shell (`emit`) | `browser-to-shell` | `Vec<String>` signed disabled extension IDs |

---

## 5. Extension `postMessage` Bridge Channels (BetterMarks Iframe ↔ Shell — 14 RPC Methods + 2 Control Channels)

Enforced by `src/extensions/bridge.ts` and `src/extensions/host.ts` (`event.origin === window.location.origin`, `event.source === activeIframe.contentWindow`, strict envelope bounds, manifest permission check, and kill-switch check).

| Channel / Method | Direction | Required Permission | Input Schema |
| --- | --- | --- | --- |
| `bettermarks.loadState` | Iframe → Shell | `bookmarks.storage` | `(none)` |
| `bettermarks.saveState` | Iframe → Shell | `bookmarks.storage` | `{ state: BetterMarksState }` |
| `bettermarks.saveBgImage` | Iframe → Shell | `bookmarks.storage` | `{ dataUrl: string, oldAssetId?: string \| null }` |
| `bettermarks.deleteBgImage` | Iframe → Shell | `bookmarks.storage` | `{ assetId: string }` |
| `bettermarks.getBgDataUrl` | Iframe → Shell | `bookmarks.storage` | `{ assetId: string }` |
| `bettermarks.importRemoteBg` | Iframe → Shell | `network.remoteBackgrounds` | `{ url: string }` |
| `bettermarks.getFavicon` | Iframe → Shell | `network.favicons` | `{ domain: string }` |
| `bettermarks.exportJson` | Iframe → Shell | `files.importExport` | `{ suggestedFilename: string, jsonContent: string }` |
| `bettermarks.importJson` | Iframe → Shell | `files.importExport` | `(none)` |
| `bettermarks.setShortcutRecording` | Iframe → Shell | `ui.shortcuts` | `{ recording: boolean }` |
| `tabs.getActive` | Iframe → Shell | `tabs.readWeb` | `(none)` (filters out all internal/non-web tabs) |
| `tabs.listOpen` | Iframe → Shell | `tabs.readWeb` | `(none)` (filters out all internal/non-web tabs) |
| `tabs.openUrls` | Iframe → Shell | `tabs.openWeb` | `{ urls: string[], active?: boolean }` (web `http(s)` only) |
| `ui.getAppearance` | Iframe → Shell | `ui.appearance` | `(none)` |
| `bm-close-overlay` | Iframe → Shell | Active iframe source check | `{ type: "bm-close-overlay" }` |
| `nimble-ext-event` | Shell → Iframe | Shell origin | `{ channel: "nimble-ext-event", event: "state-updated" \| "focus-overlay" \| "appearance-changed", payload? }` |

---

## 6. Internal Pages & CSP Matrix

| Internal Page / Surface | Origin / Delivery | CSP & Framing Defenses | Web Content Reachability |
| --- | --- | --- | --- |
| Trusted Shell (`index.html`, Settings, History, Downloads, PDF Viewer, Legal) | Tauri app protocol (`tauri://localhost` / `http://tauri.localhost`) | `default-src 'self'; script-src 'self'; connect-src 'self' ipc: http://ipc.localhost https://fonts.googleapis.com; img-src 'self' data: blob:; style-src 'self' 'unsafe-inline' https://fonts.googleapis.com; font-src 'self' data: https://fonts.gstatic.com; frame-src 'self'; object-src 'none'; base-uri 'none'; form-action 'none'; frame-ancestors 'none'` (zero `eval`, zero inline `<script>`) | Blocked across navigation, `<iframe>`, and `window.open` (`is_internal_browser_url`) |
| Onboarding (`onboarding.html`) | Tauri app protocol | Same strict `tauri.conf.json` CSP; zero inline `<script>`; isolated `shell-topbar-onboarding` label | Blocked |
| BetterMarks Overlay (`src/extensions/bettermarks/popup.html`) | Tauri app protocol in sandboxed `<iframe>` | Same strict `tauri.conf.json` CSP + `sandbox="allow-scripts allow-forms allow-same-origin"`; zero inline `<script>` | Blocked |
| Loopback Fixture New Tab (`fixture.rs` `/new-tab`) | `http://127.0.0.1:<ephemeral>` | HTTP headers: `Content-Security-Policy: default-src 'none'; script-src 'self'; img-src 'self'; style-src 'self' 'unsafe-inline'; frame-ancestors 'none'; base-uri 'none'; form-action 'none'; object-src 'none'`, `X-Frame-Options: DENY`, `X-Content-Type-Options: nosniff`, `Cross-Origin-Resource-Policy: same-origin`; external `/new-tab.js` (zero inline `<script>`) | Blocked from web origins across navigation, `<iframe>`, and `window.open` (`is_web_navigation_to_internal_fixture`) |
| TLS / HTTP-Fallback / Navigation Error Interstitials (`navigation.rs`) | Local HTML loaded via `load_alternate_html` / `load_html` | `<meta http-equiv="Content-Security-Policy" content="default-src 'none'; style-src 'unsafe-inline'; script-src 'sha256-...'; base-uri 'none'; form-action 'none'; object-src 'none'" />` (zero `eval`, zero `onclick=` attributes, exact SHA-256 hash per static script) | Generated only by browser process |
