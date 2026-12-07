# Nimble browser feature handoff

Baseline is the current working tree on `main` at `1c4d589`. Preserve the existing work in `src/main.ts`, `src-tauri/tauri.conf.json`, `packaging/`, and `scripts/`. This handoff records proposed Nimble behavior and acceptance criteria for development.

## Current coverage

| Area | Existing entry point | Work for this handoff |
| --- | --- | --- |
| Address bar | `src/main.ts` handles focus, selection, and Enter. Rust resolves URL vs search. Recent history, open tabs, quick sites, pinned projects, and cached favicons exist. | Local suggestions, keyboard selection, and leading favicon. |
| Reload | Toolbar command `reload_or_stop` uses WebKit reload or stop. GTK has a shortcut capture path. | Normal and cache-bypassing reload actions that target a specific tab, plus shortcut handling. |
| Developer tools | `F12`, `Ctrl+Shift+I`, and Inspect use WebKit Web Inspector. | Resizable right dock and real viewport presets. |
| Wallpaper | `src/main.ts` and the native fixture have an indexed placeholder carousel. `fixture.rs` discovers a home-directory pack. | Bundled default set, rotation, custom library, and Nimble picker. |
| Page menu | Native WebKit hit test; custom new-tab item, native copy/edit/Inspect; current code removes the stock new-window item. | Requested link menu with QR action, and disabled private action until the private release. |
| Tabs and windows | Select, reorder, close, reopen, and drag/tear-out. A two-normal-window model exists and is covered by tests. | Tab context menu, true new-window behavior, split view, duplicate, pin, mute, bulk close, and vertical layout. |
| Private browsing | Regular windows share the persistent WebKit profile. | A separate release for ephemeral windows and the link action. |

Other gaps worth tracking outside the implementation batches below include a full bookmark manager, per-site permission and data controls, default-browser registration, browser profiles, and extension support. Reconfirm current coverage when those items are picked up. [Current project requirements](../../requirements.md)

## 1. Address suggestions

- Open a compact anchored list only after a user edit produces nonblank text. Clicking the field, pressing `Ctrl+L`, programmatic updates, and initial tab activation leave it closed. Pasting is an edit. Wait for IME composition to commit. Hide on clear, Escape, outside click, blur, submit, tab or workspace change, and toolbar dismissal.
- Suggest local HTTP(S) destinations from open tabs in the current window and workspace, followed by the history, quick-site, and pinned-project stores as applicable. Match case-insensitive hostname, URL, and title. Rank exact/prefix host or URL first, then title prefix, then substring matches. Break ties by recency and deduplicate equivalent destination URLs. Show up to six destination rows and a final search row when the typed text is a query. Include a `Switch to tab` cue for a matching open tab. Future bookmarks can use the same local source contract.
- While editing, the leading magnifier changes to the cached favicon of the highlighted website or, before highlighting, the highest-ranked website match. Use the magnifier for text search or a missing/broken icon. Restore the resting icon when the edit closes. Keep each row's icon and title/destination aligned with the leading icon as keyboard selection changes.
- Keep existing Enter behavior until the user explicitly highlights a suggestion. Arrow keys move the active row while focus stays in the input. Enter or a pointer selection activates the row. An open-tab row switches to that tab, a destination row navigates the active tab, and the search row uses the configured provider. Escape closes the list while preserving the draft and input focus. Tab leaves the field normally.
- Use an accessible combobox/listbox and report the active option. Anchor the list beside the overflow-clipped omnibox pill, preserve the connection badge, and submit the list bounds as part of the Wayland input region. Resolve pointer selection before the field's blur reset. Give the open list first priority in the GTK Escape path so its dismissal leaves the draft intact. Drop stale asynchronous responses when the query, tab, workspace, or focus generation changes. Use only local cached favicons and avoid network traffic on edit.

Reference behavior and privacy model. [Chrome address bar](https://support.google.com/chrome/answer/13730681?hl=en) · [Chromium favicon behavior](https://github.com/chromium/chromium/blob/main/components/omnibox/common/omnibox_features.cc) · [Chrome address-bar shortcuts](https://support.google.com/chrome/answer/157179?hl=en)

## 2. Reload and Force Reload

- `Reload` shows `Ctrl+R`. `Force Reload` shows `Ctrl+Shift+R`. The shortcuts target the active content tab or focused split pane. Tab menu commands target the clicked tab, which can be in the background. Toolbar click keeps its current reload/stop behavior during loading.
- Use WebKit's `reload_bypass_cache()` for a live tab. Give the GTK key controller sole ownership of the shortcuts on Linux. Preserve website storage, sign-ins, navigation history, and zoom. Disable both menu items for unsupported internal surfaces. Wake a sleeping website tab in the background, preserving the active tab. A fresh `load_uri()` can still use the disk cache, so verify that the wake path reaches the origin for the document and its cacheable subresources.
- Verify with a local HTTP fixture serving a cacheable subresource. Change its response between ordinary and forced reloads, assert that the forced load reaches the server and shows the new response, and verify both content and address-field keyboard focus. Exercise the tab menu on an inactive tab.

[Chrome keyboard shortcuts](https://support.google.com/chrome/answer/157179?hl=en) · [WebKitGTK reload_bypass_cache](https://webkitgtk.org/reference/webkit2gtk/2.41.1/method.WebView.reload_bypass_cache.html)

## 3. New Tab wallpaper

- Put a wallpaper button in the top-right of the **New Tab content area**. Give it the accessible name `Choose wallpaper`. Use a Nimble modal anchored to that corner, with the existing monochrome glass treatment, clear text against bright and dark images, and one compact preview. Show `Nimble defaults` and `Your wallpapers` with an upload action and up to five recent thumbnails. Keep keyboard focus inside the open modal, show selection and pending state, and restore focus after dismissal or return from the system file chooser.
- The default collection is a fixed manifest of the ten requested images. Draw once on entry into a different blank tab or on activation of a newly opened blank tab. Draw again when returning from a web page to a blank tab. Use a shuffled cycle with no immediate repeat. Keep the current image through rerenders, resize, focus changes, and picker interactions. Applying the defaults from custom mode draws immediately.
- Upload via a trusted local file picker. Decode and validate common static raster images, with PNG, JPEG, and WebP as the first supported formats. Bound bytes and decoded pixels. Copy into a Nimble-managed wallpaper cache, store a selected ID and newest-first list of successful uploads, deduplicate identical imports, and evict the oldest at six. Selecting a prior upload applies that image profile-wide. Custom mode keeps the chosen image across blank tabs and restarts. Let users remove an upload or clear saved uploads from the picker. Removing the active upload or clearing the wallpaper cache returns to defaults. Connect this cache to the app's cached-data clearing surface when available. Keep private uploads out of this persistent stash.
- Apply immediately on successful selection. Decode the incoming image first, then crossfade from the current image in roughly 150 ms. Swap immediately under reduced motion. Keep the last good image if decoding fails and show a concise error in the picker. The shipped defaults must work offline on a clean profile. Serve user uploads only to trusted New Tab UI, never by adding them to the fixture's HTTP wallpaper route.

| Prompt name | Matching local asset |
| --- | --- |
| `Wallpaper_imagepack5_15` | `wallpaper_imagepack5_15.png` |
| `wallpaper_imagepacks 7` | `wallpaper_imagepack5_7.png` |
| `wallpaper_imagepacks 2` | `wallpaper_imagepack5_2.png` |
| `wallpaper_imagepackd_15` | `wallpaper_imagepack4_15.png` |
| `wallpaper_imagepacka 8` | `wallpaper_imagepack4_8.png` |
| `wallpaper_imagepack3_19` | `wallpaper_imagepack3_19.png` |
| `wallpaper_imagepack3_13` | `wallpaper_imagepack3_13.png` |
| `wallpaper_imagepack3 5` | `wallpaper_imagepack3_5.png` |
| `wallpaper_imagepackd_12` | `wallpaper_imagepack4_12.png` |
| `wallpaper_imagepack3 3` | `wallpaper_imagepack3_3.png` |

All ten PNGs are under `/home/yhvhan/Pictures/Wallpapers/Pictures`. The mapping interprets the repeated `s` as pack 5, and `d` and `a` as pack 4. These are filename-based inferences for the development manifest. The transferred prompt carried the image references as text.

The shipped files use the same names with a `.webp` extension in `src-tauri/assets/wallpapers/`. They preserve aspect ratio, apply a 2880 × 1800 size cap, and total 2.9 MiB.

## 4. Page link menu

Use the native hit-tested hyperlink destination for both plain links and linked images. A standalone image keeps its image actions. A linked image keeps those actions below a separator. Keep ordinary edit actions and Inspect in their existing contexts. Put these five items at the top in this order, using the supplied wording as the source for capitalization and spacing.

| Label | Behavior |
| --- | --- |
| Open link in new tab | Open the URL in a background tab in this window and workspace. Keep focus and selection on the source tab. |
| Open link in new window | Open a new regular Nimble window with the URL and bring it forward. Share the normal profile. In the private release, a link invoked from a private window opens another window in that private session. |
| Open in private window | Visible and disabled until the private release. Then open the URL in a private window through the ephemeral profile path. |
| Copy link address | Copy the actual resolved hyperlink URL to the system clipboard. |
| Create QR for this link | Open a trusted dialog with a locally generated QR for the exact URL, a readable destination, and a way to save the QR image. Support Escape and return focus to the originating view. |

Use the existing navigation policy for open actions. Keep the hyperlink separate from image source and page URL. Remove stock duplicates in the link group. Let the native GTK menu own the five labels and the trusted shell own the QR dialog. The existing URL opener can reuse or activate the current tab, so add an explicit background disposition for this command. Give the dialog its own visible shell surface and use the originating tab ID to restore focus. [Chromium context-menu source](https://github.com/chromium/chromium/blob/main/chrome/browser/renderer_context_menu/render_view_context_menu.cc) · [Chrome QR sharing](https://support.google.com/chrome/answer/10051760?hl=en)

Before shipping the new-window action, replace the hardcoded peer cap with unique browser window labels and corresponding trusted shell labels. Update focus lookup, appearance broadcast, transfer target lookup, and command permissions together. Validate the shell label and its registered owning window, and test that website webviews still have zero app capabilities. Keep the primary regular window as owner of the persisted workspace session. Flush that workspace on close and keep secondary windows from overwriting it.

## 5. Tab context menu

Open from a tab by pointer or keyboard context-menu action on the focused tab. Keep the targeted ID stable while the menu is open. Support arrows, Enter, Escape, focus restoration, and viewport clamping. Reflect disabled entries and inverse labels. Use separators between the first three actions, the reload pair, duplicate/pin/mute, closing actions, and the layout switch.

| Label | Behavior |
| --- | --- |
| Open new tab to the right | Insert and activate a blank tab immediately after the target. For a pinned target, place it at the start of the unpinned region. This is the next row in vertical mode. Focus the address bar. |
| Move tab to a new window | Move the target into a newly created regular window. Preserve its live view and back/forward state where the native transfer supports it. Verify a state-preserving fallback if reparenting is unavailable. Remove the source only after the receiver succeeds. When moving the sole tab, close the now-empty source window after success. Resolve the current two-window cap explicitly so this command always means a new window. |
| Add tab to split view | Pair the clicked background web tab with the active web tab. When invoked on the active tab, show eligible web tabs and a New Tab choice. Keep focus on the previously active pane when pairing two existing tabs. For New Tab, render a trusted blank surface within its pane bounds, keep the partner webview visible, and focus the address bar for the new pane. Display a resizable divider and route address, back/forward, reload, find, and inspection to the active pane. Selecting a third tab shows it full-width and remembers the pair. Selecting either member restores the split. Separate split view, closing a partner, or switching workspace dissolves the pair. Keep a surviving partner usable and exclude both visible panes from tab sleep. First implementation supports one pair per window, in memory. |
| Reload | Reload the target using normal cache behavior. Show `Ctrl+R`. |
| Force Reload | Bypass cache for the target. Show `Ctrl+Shift+R`. |
| Duplicate tab | Open an independent duplicate immediately after the source and select it. Restore native back/forward session state when available. Use the current URL fallback for restored or sleeping tabs where session state is unavailable, and verify the live case retains back/forward. |
| Pin tab / Unpin tab | Move into or out of the pinned region, display compact icon-first tabs, and persist across restart. Keep pinned tabs at the start of either orientation. |
| Mute tab / Unmute tab | Toggle audio for the specific tab. Maintain the tab-level flag through navigation and sleeping/waking. |
| Mute site / Unmute site | Store a regular-profile rule for the committed origin, including a distinct localhost port. Apply to current and future matching tabs. Effective mute is the union of the tab flag and origin rule. Private rules are session-local. |
| Close | Close the clicked tab through the existing close flow. Keep normal last-tab and recently closed behavior. |
| Close duplicate tabs | Keep the clicked tab and close other unpinned tabs in this window and workspace whose committed normalized URL equals its URL, including path, query, and fragment. Ignore blank/internal tabs. Use exact URL matching to avoid closing unrelated pages on the same host. Disable when there is no eligible duplicate. |
| Close other tabs | Keep the clicked tab and all pinned tabs. Close the remaining tabs in the current workspace/window through the existing recently closed flow. Disable when nothing would close. |
| Use Vertical tabs / Use Horizontal tabs | Switch the tab strip to/from a persistent left-side tab rail. Preserve order, selection, pinning, drag/drop, and workspace access. The existing tools drawer retains its own trigger and purpose. |

Duplicate scope follows Brave's clicked-tab action. Exact-URL matching, protecting pins during bulk closes, origin-based site muting, and the split target picker are specified Nimble policies. [Brave duplicate-tab behavior](https://github.com/brave/brave-browser/issues/45199) · [Opera tab menus](https://help.opera.com/en/latest/browser-window/) · [Brave split view](https://support.brave.app/hc/en-us/articles/35087087593997-How-do-I-use-Split-view-in-Brave) · [Opera GX split screen](https://blogs.opera.com/news/2025/05/opera-gx-drops-new-update-to-level-up-your-tab-game/) · [Chromium tab duplication](https://chromium.googlesource.com/chromium/src/+/main/chrome/browser/ui/browser_commands.cc) · [Brave vertical tabs](https://brave.com/blog/vertical-tabs/) · [Firefox tab mute](https://support.mozilla.org/en-US/kb/mute-sound-firefox-tabs)

## 6. Right-docked Web Inspector and responsive view

- Use the existing WebKit Inspector with `F12`, `Ctrl+Shift+I`, and Inspect Element. Spike right-dock integration with the WebKitGTK inspector widget and GTK attach/open-window/detach/closed lifecycle. The dock must resize actual native page bounds and allow dragging its divider. Keep WebKit's native inspector window as a working fallback if docking is unavailable for a target.
- Include responsive width/height in CSS px, editable dimensions, rotation, fit-to-space display, and initial Nimble presets such as Mobile `390 × 844`, Tablet `768 × 1024`, and Desktop `1440 × 900`. Verify `window.innerWidth`, `window.innerHeight`, CSS media queries, and pointer mapping at each size. Use a scrollable 1:1 viewport for oversized presets if fit scaling cannot preserve those results. Keep toolbar zoom separate from viewport fit. Save the dock width and clear tab-specific viewport overrides when closing or changing target.
- Keep Web Inspector's available panels and shortcuts. Record WebKit support and verification for any deeper Chrome device-mode controls such as UA, DPR, touch, network/CPU throttling, sensors, and screenshots. Exact Chromium DevTools parity needs a separate engine/product decision. Ship only controls with working engine behavior. Verify the split-view and inspector combination at minimum supported window widths, with clear handling if space is insufficient.

[Chrome DevTools docking](https://developer.chrome.com/docs/devtools/customize) · [Chrome Device Mode](https://developer.chrome.com/docs/devtools/device-mode) · [WebKitGTK Web Inspector](https://webkitgtk.org/reference/webkit2gtk/2.37.1/class.WebInspector.html)

## 7. Private window release

Ship the enabled link action alongside `New private window` and `Ctrl+Shift+N`. Use a separate ephemeral WebKit context/session shared by current private windows, released when the last closes. Keep private URLs, history, favicon updates, recent sites, closed tabs, session restore, permissions, downloads metadata, and other profile mutations out of regular persistence. Isolate child windows, popups, shortcuts, and tab transfers by profile. User-saved download files remain on disk. Use an unmistakable Nimble private window indicator and explain the local storage scope on the private blank tab.

The pinned Wry version creates an ephemeral context per incognito webview. Create the private WebKit context once per private session and explicitly share it with private tabs and popups. Keep suggestions to tabs in the current private window and the search row. Use the bundled wallpaper rotation in private New Tab, with the regular upload library and upload controls hidden.

The Nimble welcome screen uses the supplied incognito mark and explains local cleanup, activity visibility, and saved downloads. Third-party cookie blocking starts enabled and applies across the current private session.

Verify separate regular/private sign-ins, same-session sharing between two private windows, disappearance of private cookies and site storage after the last window closes, and lack of private entries in normal history and restore after restarting. Include redirects, new tabs, popups, and automatic wallpaper selection in the checks. [Chrome Incognito lifecycle](https://support.google.com/chrome/answer/95464) · [WebKitGTK ephemeral data managers](https://webkitgtk.org/reference/webkit2gtk/2.30.4/WebKitWebsiteDataManager.html)

## Development assignments and acceptance

| Batch | Gemini 4 Neon High | Sol 6.2 High |
| --- | --- | --- |
| 1. Address and navigation | Own local suggestion ranking and result validation, action dispatch, reload shortcut and engine path. | Own address suggestions, leading favicon, keyboard and pointer interactions, and reload shortcut display. |
| 2. Wallpaper and linked images | Own the manifest, rotation, cache/import/eviction, native link hit-testing and dispatch, and offline QR generation. Share window creation work with batch 3. | Own the New Tab button, original Nimble modal, crossfade, empty/error states, linked-image menu presentation, and QR dialog. |
| 3. Tab actions and layout | Own stable tab IDs, windows and transfers, native split layout, session migrations, audio and bulk-close semantics. | Own the tab menu, vertical tabs, pane divider and focus markers, and drag/drop visuals. |
| 4. Inspector | Own the native dock and verify real viewport behavior and panel support. | Own the Nimble dock boundary, responsive-controls layout, and resize/keyboard interactions. |
| 5. Private | Own ephemeral context lifecycle and isolation of every application persistence route. | Own the private-window chrome and launch and menu states. |

Agree on typed snapshots, action IDs, validation, and window/tab targeting before editing shared code. Keep Rust authoritative for browser actions and native bounds, with capability checks in the trusted shell. Use `src/main.ts`, `src/types.ts`, `index.html`, and `src/styles.css` for trusted UI. Reuse tab/window helpers in `src-tauri/src/lib.rs`, `tab_drag.rs`, the geometry functions in `layout.rs`, and the stores in the Rust project. Coordinate edits that touch both sides of an IPC or geometry contract.

- Start with this IPC contract. `query_address_suggestions({ query, generation })` returns the echoed generation, effective tab ID and workspace ID, and typed suggestion rows carrying only cached favicons. The UI also checks its local focus generation before rendering. Use the existing navigation and tab-selection commands with resolved inputs for activation. `reload_tab({ tabId, bypassCache })` uses the supplied stable tab ID or the active tab/pane when null. Keep the toolbar on `reload_or_stop`. Register new commands in the handler list, app manifest, and trusted shell capability.
- Reuse the `tab_action` discriminator and target tab IDs for later menu items. Derive the window and profile from the trusted caller. Return per-tab availability flags with the authoritative snapshot for context actions. Treat a stale target as a harmless failure and refresh menu state. Keep binaries such as wallpaper bytes on their existing separate request path.
- Emit the visible surface state and its logical bounds per window. The current compact chrome clips to the tab strip, so tab menus, the QR dialog, the vertical rail, and dividers need explicit native surface and input-region handling even when the toolbar is closed. Derive split and inspector layout from the same available content rectangle. Give the topmost focused surface first dismissal priority.
- Start with address suggestions and the reload pair. Resolve their Wayland focus and hit regions before adding more chrome surfaces. Prove background action targeting and cache bypass independently of the menu layout.

For Batch 2, `ShellSnapshot.wallpaper` supplies the mode, active asset, upload list, selected upload, and draw generation. `get_wallpaper_asset({ id, thumbnail })` returns image bytes, and `wallpaper_action({ action })` returns the updated snapshot after applying, importing, or removing an image. `ShellSnapshot.qrDialog` supplies the destination URL, PNG data URL, and originating tab ID while visible. `save_qr_image` saves the current dialog's QR through the native file chooser, and `dismiss_qr_dialog` restores content focus through the trusted shell.

Exercise each batch independently with `npm test`, `npm run build`, `cargo fmt --manifest-path src-tauri/Cargo.toml --check`, and `cargo test --manifest-path src-tauri/Cargo.toml`, using narrow suites first. Launch `npm run tauri dev` for the Linux/Wayland check. Verify pointer hit regions through native child webviews at normal and fractional scaling, window resize, stable focus, background tab targeting, and behavior after restart where persistence applies. Report the verified behavior and remaining limitations at each local review described in the project's [implementation handoff](../../implementation.md).

### Batch 1 — Ready for local review

Gemini 4 Neon High implemented local ranking, trusted IPC, and GTK reload actions. Sol 6.2 High implemented the address suggestions list, favicon updates, and reload shortcut hints.

- `npm test` passed 15 tests, and `npm run build` passed.
- `cargo fmt --manifest-path src-tauri/Cargo.toml --check` and `cargo test --manifest-path src-tauri/Cargo.toml --locked` passed. The Rust suite ran 53 unit tests and one live WebKitGTK cache test covering an active view and a hidden view awakened for reload. Strict Clippy still reports six pre-existing lints in unrelated functions.
- A fresh-profile Tauri run on Hyprland/Wayland verified that `Ctrl+R` reloads and that `Ctrl+Shift+R` fetches a changed cacheable subresource from both page and address-field focus. Typing displayed local results and swapped the leading icon to the fixture favicon. Escape preserved the draft, Down and Enter switched to an existing tab without another resource request, and a pointer click navigated a website suggestion over the native page surface at 100% display scaling.
- Run `npm run tauri dev` from the project root to review. If Vite is already serving this checkout on port 1420, use `npm run tauri -- dev --config '{"build":{"beforeDevCommand":null}}'` to reuse it. Open a previously visited site, press `Ctrl+L`, type part of its name, and try selecting a result with the mouse and keyboard. Check fractional display scaling if available. Try both reload shortcuts from the page and the address bar.

### Batch 2 — Ready for local review

Sol 6.2 High implemented the New Tab wallpaper button, monochrome glass picker modal, crossfade transitions, and the link QR dialog. Gemini 4 Neon High implemented the 10-image offline bundled default wallpaper manifest and rotation, custom upload validation/storage/eviction (up to 5 recent uploads), native GTK link context menu actions, offline QR PNG generation, GTK file choosers, and unlimited multi-window shell labels.

- `npm test` passed 15 tests, and `npm run build` passed.
- `cargo fmt --manifest-path src-tauri/Cargo.toml --check` and `cargo test --manifest-path src-tauri/Cargo.toml --locked` passed (66 unit tests, 2 Batch 2 integration tests covering the native GTK link menu order/disabled private item and third-window capability scoping, and 1 live WebKitGTK cache reload test).
- Fresh-profile Tauri runs on Hyprland/Wayland verified:
  - Right-clicking a linked image displays all five link actions in the exact requested order and capitalization (`Open link in new tab`, `Open link in new window`, disabled `Open in private window`, `Copy link address`, `Create QR for this link`), while preserving image actions below a separator; standalone images omit the link group.
  - `Create QR for this link` renders a locally generated QR code matching the exact hyperlink URL (including query and fragment) without requesting the destination, and `Save PNG` writes a decodable PNG through Nimble’s GTK save chooser.
  - `Open link in new tab` opens the link in a background tab without moving focus; `Open link in new window` opens fresh 2nd and 3rd regular windows whose trusted shell toolbars operate independently.
  - Opening consecutive blank tabs rotates visibly different bundled default wallpapers offline, and uploading a PNG via Nimble’s GTK file chooser persists to the wallpaper cache and applies immediately on New Tab.
- Run `npm run tauri dev` from the project root to review. If Vite is already serving this checkout on port 1420, use `npm run tauri -- dev --config '{"build":{"beforeDevCommand":null}}'` to reuse it.
- Manual checklist:
  1. Open several blank New Tabs and confirm bundled default wallpapers rotate without immediate repeats.
  2. Click the top-right **Wallpaper** button on New Tab, switch between `Nimble defaults` and `Your wallpapers`, upload a PNG/JPEG/WebP, verify the ~150 ms crossfade, restart to confirm persistence, and remove/clear an upload to return to defaults.
  3. Right-click a linked image, plain link, and standalone image; test `Open link in new tab`, `Open link in new window` (including opening a 3rd window), disabled `Open in private window`, `Copy link address`, and `Create QR for this link` + `Save PNG` + `Escape`.

### Batch 3 — Ready for local review

- The tab menu targets the clicked or keyboard-focused tab. Split view supports two website panes or a website and New Tab, with a resizable divider and browser controls following the focused pane.
- Vertical tabs use a left rail with an address shortcut, New Tab, and a button for the existing workspace panel. The first time a workspace reaches ten tabs in horizontal mode during a window session, Nimble offers to switch. The chosen orientation is a regular-profile preference.
- Moving a tab recreates the destination view and restores its WebKit session history. Live JavaScript state and unsaved in-page edits may reset. Sleeping tabs duplicate or move from their saved URL.
- `npm test` passed 17 tests. `npm run build`, Rust formatting, and the locked Rust suite passed. Rust ran 69 unit tests and three integration tests.
- Live Hyprland/Wayland checks covered the ten-tab prompt and both choices, keyboard tab-menu navigation, active-pane input and resize, vertical reorder and cross-window drops, blank panes, exact-URL bulk closing, pin and mute state, and back/forward history after duplication and moves through a third window. Physical input was checked at 100% display scaling.
- Launch from the repository root with `npm run tauri dev`. Open ten tabs, choose a layout, and right-click a tab to try split view or move it to a fresh window. Click both panes and drag the divider to check the focused tab and page sizing.

### Batch 4 — Ready for local review

- Gemini 4 Neon implemented the native WebKit inspector dock, lifecycle, and GTK viewport. Sol 6.2 implemented the Nimble responsive controls and divider, and verified the integrated app.
- Open Web Inspector with `F12`, `Ctrl+Shift+I`, Inspect Element, or Quick Settings. Drag its divider or focus the divider and use the arrow keys to resize. Nimble saves the preferred dock width. When layout space runs out, WebKit opens a detached inspector and Nimble keeps both split panes.
- Select **Responsive** in the tab bar for Mobile `390 × 844`, Tablet `768 × 1024`, Desktop `1440 × 900`, custom dimensions from 160 to 4096 CSS px, and rotation. Oversized viewports scroll at 1:1. Responsive view temporarily uses 100% page zoom to keep CSS dimensions exact and restores the previous page zoom on exit. Closing the inspector or changing tabs clears the responsive viewport.
- `npm test` passed 18 tests. `npm run build`, Rust formatting, and the locked Rust suite passed. Rust ran 74 unit tests and four integration tests.
- Live Hyprland/Wayland checks covered F12 and native Inspect Element docking, keyboard and physical divider resizing, exact dimensions and media queries across presets, pointer mapping inside Mobile, zoom restoration, and detachment at a 640 px window width with vertical tabs and both split panes. The WebKit integration test also checked pointer mapping inside a scrolled oversized viewport. Desktop input was verified at 100% display scaling.
- Run `npm run tauri dev` from the repository root for local review. Open a website, press F12, and choose **Responsive** in the tab bar.
