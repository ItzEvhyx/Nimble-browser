# BetterMarks Built-In Extension — Implementation Plan

## 1. Goal & Source of Truth

Integrate **BetterMarks** (`/home/yhvhan/BetterMarks`) into **Nimble** as Nimble's first **built-in browser extension**, replacing the traditional browser bookmark bar/manager while establishing a reusable **Built-In Extensions Architecture** under Nimble's Extensions menu (`#btn-extensions` / `#view-extensions`) so future built-in extensions can be added cleanly.

- **Visual & Behavioral Reference:** `/home/yhvhan/BetterMarks` (v1.4.5 — `popup.html`, `popup.css`, `popup.js`, `popup-overlay.js`, `categorize-overlay.js/css`, `import.html/js`, `js/bg-crop.js`, `js/fonts.js`).
- **Host Browser Reference:** [implementation.md](./implementation.md), [src/main.ts](./src/main.ts), [src-tauri/src/lib.rs](./src-tauri/src/lib.rs), [src-tauri/src/layout.rs](./src-tauri/src/layout.rs).
- **Design Principle:** BetterMarks must look and behave identically to how it works on Brave/Chrome, while running cleanly inside Nimble's Tauri 2 + Rust + WebKitGTK architecture (zero Tauri capabilities leaked to untrusted webpage webviews, local disk persistence for images/favicons, instant startup).

---

## 2. Confirmed Product & Architectural Decisions

| Topic | Decision |
| --- | --- |
| Plan location | Separate `bettermarks-implementation.md` in repo root; keep existing `implementation.md` untouched. |
| Toolbar / Extensions placement | BetterMarks icon & entry live **inside the Extensions popup container** (`#view-extensions`, opened via the puzzle button), keeping Nimble's top toolbar minimal. |
| Keybind mapping | `Ctrl+Shift+B` → Open/toggle BetterMarks floating overlay.<br>`Ctrl+Shift+S` → Save current tab (opens Categorize overlay).<br>`Ctrl+Shift+A` → Auto-bookmark all open tabs into `Auto bookmarks - <Date>` and open BetterMarks overlay. |
| `Ctrl+Shift+A` conflict with Tab Search | Remove `Ctrl+Shift+A` from Tab Search (`src-tauri/src/lib.rs`, `src/main.ts`, `index.html:1643`). Keep Tab Search accessible via the toolbar chevron button (`#btn-tab-search`). |
| Background images, fonts & favicons | Store cropped popup & category backgrounds **locally** in Nimble's app data directory via Rust (no Cloudinary keys/quota needed). Allow **Google Fonts** (built-in lazy loading + custom font embedding) and **favicons** with local disk caching. |

---

## 3. Reusable Built-In Extensions Architecture

To make adding future built-in extensions straightforward, separate generic extension hosting from BetterMarks-specific logic on both the frontend and Rust backend.

### 3.1 Proposed File Layout

```text
src/
  extensions/
    types.ts                      # BuiltInExtensionManifest, ExtensionCommand, ExtensionOverlaySpec, RPC types
    registry.ts                   # Central list of built-in extensions + renders #view-extensions popup list
    host.ts                       # Manages extension floating overlays, Categorize/auxiliary overlays, focus, Escape, input regions
    bridge.ts                     # Parent-side postMessage RPC dispatcher (iframe <-> Tauri invoke)
    client.ts                     # Reusable iframe-side SDK (`window.nimbleExt`) for any built-in extension
    bettermarks/
      manifest.ts                 # BetterMarks manifest (id, name, icon, overlay size 900x675, commands)
      popup.html                  # Vite multi-page entry for BetterMarks main UI (1:1 DOM with /home/yhvhan/BetterMarks/popup.html)
      popup.css                   # 1:1 BetterMarks styling + iframe-mode rules
      popup.ts                    # Ported BetterMarks popup controller using `nimbleExt` instead of `chrome.*`
      bg-crop.ts                  # Interactive pan/zoom canvas cropper (720x540 popup, 130x96 category)
      fonts.ts                    # Lazy Google Font loader + HEAD-validated custom font embedder
      categorize-overlay.ts       # Top-left Shadow DOM categorize card (ported from categorize-overlay.js)
      categorize-overlay.css      # 1:1 categorize card + toast + dropdown animations
      import-modal.ts             # In-app JSON import flow (progress bar, smart merge, Brave <-> Nimble compatibility)
      assets/                     # Copied icons & logo (bettermark_logo.png, bg/color/export/font/keycap/search icons)

src-tauri/src/
  extensions/
    mod.rs                        # Generic built-in extension storage root, asset helpers, shortcut registry
    bettermarks.rs                # BetterMarks state JSON store, local background image store, favicon cache, JSON import/export
```

### 3.2 Multi-Page Vite Bundling (`vite.config.ts`)

Add BetterMarks' HTML entry as a Vite multi-page input so it bundles as a first-class local asset (`tauri://localhost/src/extensions/bettermarks/popup.html` in release, `http://localhost:1420/src/extensions/bettermarks/popup.html` in dev):

```ts
build: {
  rollupOptions: {
    input: {
      main: resolve(process.cwd(), "index.html"),
      bettermarks: resolve(process.cwd(), "src/extensions/bettermarks/popup.html"),
    },
  },
}
```

### 3.3 Why Same-Origin `<iframe>` Inside `shell-topbar` (Main UI) + Closed Shadow DOM (Categorize Card)

On Linux, Nimble's `shell-topbar` WebView already spans the full viewport above `content_host` (`enforce_chrome_z_order` in `src-tauri/src/lib.rs`) using Cairo `input_shape_combine_region` pass-through.

- **Main BetterMarks Floating Window (`900×675px`):** Mounted inside a host `<div id="extension-overlay-host">` in `index.html` containing a same-origin `<iframe>` pointing to `bettermarks/popup.html`.
  - **100% CSS/Font Isolation:** BetterMarks' global resets, `body::before` image dimmer, `:root` variables (`--accent`, `--font`, `--modal-bg`), `.modal`, and Google Font `<link>` tags never collide with Nimble's clear-glass shell CSS.
  - **1:1 Visual Fidelity:** Preserves exact dimensions (`900×675px`, `14px` border radius, `box-shadow`, fade-in/out keyframes) matching `popup-overlay.js` on Brave.
  - **Clean Input Routing & Outside Click:** When the extension overlay is open, `syncChromeInput()` sets `tabUi: "extension"` (full-viewport input capture) with a transparent backdrop layer behind the `900×675` card so clicking anywhere outside immediately closes the overlay and restores focus to the active webpage—zero script injection into untrusted websites!
- **Categorize Overlay (`Ctrl+Shift+S`):** Mounted inside a closed Shadow DOM host in `shell-topbar` anchored at top-left (`top: 56px; left: 16px;` below Nimble's tab bar, or `top: 16px; left: 16px;` in fullscreen), with its bounding rect registered in `syncChromeInput()` (or modal capture while open so Escape/Arrows/Enter work immediately without leaving the page).
- **Security Boundary Preserved:** Content webviews keep zero Tauri capabilities. The extension `<iframe>` never needs direct `withGlobalTauri`; it communicates exclusively through the scoped `postMessage` RPC bridge in `src/extensions/bridge.ts` (`origin === window.location.origin`), which forwards validated calls to Rust commands scoped to `shell-trusted` in `src-tauri/capabilities/shell.json`.

### 3.4 Generic `nimbleExt` Bridge API (`src/extensions/client.ts` & `bridge.ts`)

Every built-in extension communicates with Nimble through a single typed interface:

- `nimbleExt.storage.get(extId)` / `nimbleExt.storage.set(extId, state)` — atomic JSON persistence in `<app_data>/extensions/<extId>/state.json`
- `nimbleExt.tabs.getActive()` — returns `{ id, title, url, pageKind, faviconDataUrl }`
- `nimbleExt.tabs.listWindow()` — returns all open tabs in the active window/workspace (filtered to `http`/`https` for Auto-Bookmark All Tabs)
- `nimbleExt.tabs.open(url, { active?: boolean })` — opens a single bookmark or batch-opens multi-selected bookmarks in background tabs (`active: false`)
- `nimbleExt.assets.saveImage(extId, jpegBytes, oldAssetId?)` — stores cropped JPEG in `<app_data>/extensions/<extId>/backgrounds/<id>.jpg`, deletes `oldAssetId` if replaced, returns `{ assetId, dataUrl }`
- `nimbleExt.assets.deleteImage(extId, assetId)` — removes unused local background file
- `nimbleExt.assets.getFavicon(domain)` — returns cached PNG data URL from `<app_data>/extensions/<extId>/favicons/<sha256>.png` (checking Nimble's active/history favicon cache first, then fetching `https://www.google.com/s2/favicons?domain=<domain>&sz=32` via Rust `soup3` and caching on disk)
- `nimbleExt.files.exportJson(suggestedFilename, jsonString)` — opens native GTK Save dialog via Rust
- `nimbleExt.files.importJson()` — opens native GTK Open `.json` dialog via Rust and returns `{ filename, content }`
- `nimbleExt.shortcuts.get()` / `nimbleExt.shortcuts.set(map)` — reads/writes custom extension keybinds directly into Nimble's shortcut handler
- `nimbleExt.ui.closeOverlay()` — dismisses the active floating extension overlay and restores content focus

---

## 4. CSP, Storage & Persistence Design

### 4.1 CSP Update (`src-tauri/tauri.conf.json`)

Update the shell CSP narrowly to permit Google Fonts (for the 20 built-in Google Fonts + custom Google Font embedder) while keeping all images/favicons strictly `self`, `data:`, and `blob:` (fetched/cached through Rust):

```json
"csp": "default-src 'self'; connect-src 'self' ipc: http://ipc.localhost https://fonts.googleapis.com; img-src 'self' data: blob:; style-src 'self' 'unsafe-inline' https://fonts.googleapis.com; font-src 'self' data: https://fonts.gstatic.com"
```

- `connect-src` allows `https://fonts.googleapis.com` so BetterMarks' `fetch(url, { method: 'HEAD' })` CSS validation in `loadFontFromUrl()` works identically to Chrome/Brave.
- `img-src` remains locked to `'self' data: blob:`—cropped backgrounds and cached favicons are served locally as `data:`/`blob:` URLs via Rust.

### 4.2 Rust Persistence Layout (`src-tauri/src/extensions/bettermarks.rs`)

Under Nimble's app data directory (`<app_data>/extensions/bettermarks/`):

```text
extensions/
  bettermarks/
    state.json              # Versioned atomic JSON (tmp + rename, matching history.rs / storage.rs)
    backgrounds/
      <uuid>.jpg            # Cropped popup (720x540) and category (130x96) JPEGs
    favicons/
      <domain-hash>.png     # Cached 32x32 favicons (with TTL / bounded LRU cap)
```

`state.json` schema (compatible with BetterMarks' data model):

```json
{
  "version": 1,
  "selectedCategoryId": "cat_...",
  "settings": {
    "accent": "#ffffff",
    "font": "'Nunito', sans-serif",
    "bg": "linear-gradient(135deg, #1a1a2e, #16213e)",
    "bgType": "gradient",
    "bgAssetId": null,
    "modalBg": null,
    "customFonts": [],
    "sidebarHidden": false,
    "favouritesBg": null,
    "favouritesBgAssetId": null,
    "customShortcuts": {
      "trigger_bookmark": "Ctrl+Shift+S",
      "_execute_action": "Ctrl+Shift+B",
      "bookmark_all_tabs": "Ctrl+Shift+A"
    }
  },
  "categories": [
    {
      "id": "cat_1733720000000",
      "name": "Design",
      "bg": null,
      "bgAssetId": null,
      "bookmarks": [
        { "id": "bm_...", "name": "Figma", "url": "https://figma.com", "pinned": false }
      ]
    }
  ]
}
```

### 4.3 Cross-Browser JSON Export / Import Compatibility (Brave ↔ Nimble)

- **Export:** Writes the exact BetterMarks JSON v1.0 schema (`version: "1.0"`, `exportedAt`, `app: "BetterMarks"`, `settings`, `categories`). For locally stored background images (`bgAssetId`), exports an embedded `data:image/jpeg;base64,...` URI (or preserves `https://` URLs if originally imported from Brave) so backups are self-contained and portable.
- **Import:** Accepts both Nimble exports and Chrome/Brave BetterMarks exports:
  - Case-insensitive merge by category name, deduplicating bookmarks by `url`.
  - If an imported category/popup background is a `data:image/...` URI, Rust decodes and stores it into `backgrounds/<uuid>.jpg` automatically.
  - If an imported background is a remote `https://` URL (e.g., from a Brave Cloudinary export), Rust downloads it once into `backgrounds/<uuid>.jpg` (with graceful fallback to `null` if offline) so imported Brave backups render with identical backgrounds in Nimble despite strict `img-src`.

---

## 5. Extensions Popup UI (`#view-extensions`)

Transform the currently blank `260×170px` `#view-extensions` container ([index.html](./index.html#L1302), [layout.rs](./src-tauri/src/layout.rs#L172), [styles.css](./src/styles.css#L2054)) into Nimble's built-in **Extensions** launcher panel:

- **Header:** `Extensions` title matching Nimble's Downloads & Quick Settings popups (`.popup-header` / `.popup-title`), Clear Glass Dark & Light tokens.
- **Extension List (`#extensions-list`):** Rendered dynamically from `src/extensions/registry.ts`.
  - Each row shows:
    - Rounded icon tile (`32×32`) with the extension's logo (`bettermark_logo.png` tinted to Nimble's theme foreground).
    - Extension name (`BetterMarks`) + subtle description (`Visual bookmark manager`).
    - Shortcut hint pill (`Ctrl+Shift+B`) matching `.shortcut-hint`.
  - Clicking the BetterMarks row closes the `#view-extensions` dropdown (`dismiss_active_overlay`) and immediately opens the `900×675` BetterMarks floating overlay.
  - Keyboard accessible (`ArrowUp`/`ArrowDown`, `Enter`, `Escape`).
- **Auto-sizing:** Update `.popup-panel[data-kind="extensions"]` and `layout.rs` (`ActiveOverlay::Extensions`) to `width: 288px`, `height: auto` (up to `360px` max-height) so additional future built-in extensions stack cleanly without clipping.

---

## 6. Keybind Routing & Focus Integration

### 6.1 Global Window Shortcuts (`src-tauri/src/lib.rs` — `attach_window_shortcuts`)

Update `attach_window_shortcuts` (around line 9900) and `src/main.ts` (`keydown` handler around line 3760):

| Shortcut | Action | Notes |
| --- | --- | --- |
| `Ctrl+Shift+B` | Emit `FocusDirective { target: "ext:bettermarks:toggle" }` | Toggles the `900×675` BetterMarks floating overlay. Works whether floating toolbar is hidden or visible. |
| `Ctrl+Shift+S` | Emit `FocusDirective { target: "ext:bettermarks:categorize" }` | Opens the top-left Categorize overlay for the active tab. On internal pages (`new-tab`, `settings`, `downloads`, `history`), shows the `"Can't bookmark this page"` card. |
| `Ctrl+Shift+A` | Emit `FocusDirective { target: "ext:bettermarks:bookmark-all" }` | **Replaces Tab Search binding.** Collects all `http`/`https` tabs in the current window, creates `Auto bookmarks - <Mon Day, Year>`, saves, and opens BetterMarks overlay. |
| *(Removed)* `Ctrl+Shift+A` on Tab Search | Remove from `lib.rs:10036`, `main.ts:3760`, and `<kbd class="tab-search-shortcut">Ctrl+Shift+A</kbd>` in `index.html:1643`. | Tab Search remains available via the top-right chevron button (`#btn-tab-search`). |

### 6.2 Custom Shortcut Support

In Chrome/Brave, BetterMarks' Shortcuts modal only stores display strings because Chrome restricts extensions from modifying `chrome.commands`. In Nimble:
- Keep the exact same Shortcuts modal UI (click row → `"Press keys..."` → press combo → `Enter` to confirm, `Escape` to cancel).
- Replace the `"Open browser shortcut settings →"` link with an informative note or a `"Reset to defaults"` action, and **wire the saved `customShortcuts` directly into Rust's `ShellState`** so user-remapped shortcuts actually fire natively in `attach_window_shortcuts`!
- Keep defaults strictly set to `Ctrl+Shift+S` (Save bookmark), `Ctrl+Shift+B` (Open BetterMarks), and `Ctrl+Shift+A` (Bookmark all tabs).

### 6.3 Escape & Click-Outside Priority (`decide_escape_action`)

- When the BetterMarks `900×675` overlay or Categorize overlay is open, `shell-topbar` has focus (`tabUi` is active), so `Escape` propagates into the focused BetterMarks iframe/Shadow DOM first:
  1. Cancel shortcut recording (if recording)
  2. Close open modal/panel (`#modal-bg-crop`, `#modal-shortcuts`, `#modal-about`, `#modal-add-category`, `#modal-add-bookmark`, `#panel-bg`, `#panel-font`, `#panel-color`)
  3. Exit search navigation / clear search query
  4. Close the BetterMarks floating overlay (`bm-close-overlay` → `host.ts` closes host and restores focus to the active webpage).

---

## 7. Complete Feature Parity Checklist (1:1 with `/home/yhvhan/BetterMarks`)

Every single feature from `/home/yhvhan/BetterMarks` must be implemented with identical visuals and interactions:

- [ ] **Floating Overlay Window:** `900×675px`, `14px` radius, top-right anchored (`top: 56px; right: 8px;` below Nimble tab strip, `top: 8px` in fullscreen), fade/scale open & close animations, click-outside & Escape & tab-switch close.
- [ ] **Restricted Page Notice:** `"Can't bookmark this page"` card (`empty-tab.html` parity) when triggering `Ctrl+Shift+S` on `nimble://` internal pages.
- [ ] **Top-Left Categorize Overlay (`Ctrl+Shift+S`):** Closed Shadow DOM card themed with user's `accent`, `bg`, and `modalBg`; custom dropdown pre-selecting last-used category; mouse + `ArrowUp`/`ArrowDown`/`Enter`/`Escape` keyboard nav; `"Saved to <Category>!"` toast + slide-out animation.
- [ ] **Auto-Bookmark All Tabs (`Ctrl+Shift+A`):** Creates `Auto bookmarks - <Mon Day, Year>` with all `http`/`https` tabs in the current window, selects it, and opens the BetterMarks overlay.
- [ ] **Category Management:** Virtual `★ Favourites` card (`__favourites__`) with saved count & editable background; create/edit/delete custom categories with validation error messages; `★ N` pin count badges; drag-and-drop card reordering with tilted `.drag-ghost` and glowing `.drop-indicator`.
- [ ] **Bookmark Management:** Manual `+ Add Bookmark` modal (`https://` auto-prepend); delete bookmark; favicons (local cache + Google fallback); `★` pin/unpin with `★ Pinned` section & `All Bookmarks` divider; single-bookmark drag-and-drop reorder within category AND hover-over-category-card to auto-open target category and drop at exact position.
- [ ] **Drag-Rectangle Multi-Select:** Hold & drag in bookmark area (`> 6px`) to draw `.rect-select-box`, highlight intersecting bookmarks (`.rect-selected`), edge auto-scroll (`40px` zone, `8px/frame`), open all selected in background tabs on release, cancel on `Escape` or right-click.
- [ ] **Global Instant Search & Keyboard Navigation:** Real-time cross-category search grouped by category headers with `.search-top-result`; `/` and `Ctrl+B` focus search; `Enter` opens top/focused match; `ArrowDown` enters `searchNavActive`, `ArrowUp` at top or typing returns to search; `ArrowLeft`/`ArrowRight` cycles categories; `ArrowUp`/`ArrowDown` + `Enter` navigates/opens bookmarks.
- [ ] **Background Personalization:** "None" + 21 linear gradient presets, 32 solid color swatches, custom hex with live preview, custom image upload → interactive drag-to-pan / scroll-to-zoom canvas cropper (`720×540` popup, `130×96` category) → local Rust storage + cleanup of old image; automatic `0.55` dark dimmer overlay (`body.bg-dimmed`) on custom images.
- [ ] **Font Personalization:** 23 built-in fonts (`Nunito` default + 19 lazy-loaded Google Fonts + 3 system fonts); full preview sheet lazy-loaded on panel open; custom Google Font embedder (`HEAD` CSS check + `document.fonts.ready` preview + persistence).
- [ ] **Color Personalization:** 32 accent swatches + custom hex + CSS `mask-image` icon tinting; 32 modal color swatches + custom hex + auto-derived modal background + `.modal-light` luminance contrast adaptation (`> 160`).
- [ ] **Collapsible Floating Pill Sidebar:** Hide/show animation (`sidebarHidden` persisted) + bottom-left `#fab-hamburger` restore button.
- [ ] **JSON Export & Import:** Native file dialogs; exact BetterMarks JSON v1.0 schema; smart case-insensitive category merge & URL deduplication; progress bar + summary status; full Brave ↔ Nimble round-trip compatibility.
- [ ] **Keyboard Shortcuts Modal:** Interactive key recorder + live Nimble shortcut updates.
- [ ] **About & "What's New" Modal:** Two-page sliding container (`See what's new →` / `← Back`), features list, shortcut cheat sheet, credits & socials.

---

## 8. Phased Milestones & Acceptance Gates

### Milestone E1 — Built-In Extensions Framework & Extensions Popup UI
- Create `src/extensions/types.ts`, `src/extensions/registry.ts`, `src/extensions/host.ts`, `src/extensions/bridge.ts`, `src/extensions/client.ts`.
- Register BetterMarks in `src/extensions/bettermarks/manifest.ts` and bundle its logo/icon assets.
- Populate `#view-extensions` in `index.html`, `src/main.ts`, and `src/styles.css` with the reusable extensions list (Clear Glass Dark & Light styling).
- Adjust `ActiveOverlay::Extensions` sizing in `src-tauri/src/layout.rs`.
- **Checks:** `npm run build`, `npm test`, `cargo test --manifest-path src-tauri/Cargo.toml --locked`. Verify clicking the puzzle icon shows BetterMarks inside the popup container.

### Milestone E2 — Rust Backend Persistence, Local Image Store, Favicon Cache & IPC
- Create `src-tauri/src/extensions/mod.rs` and `src-tauri/src/extensions/bettermarks.rs`.
- Implement Tauri commands and register them in `src-tauri/src/lib.rs` and `src-tauri/capabilities/shell.json`:
  - `ext_bettermarks_load_state` / `ext_bettermarks_save_state`
  - `ext_bettermarks_save_bg` / `ext_bettermarks_delete_bg` / `ext_bettermarks_get_bg`
  - `ext_bettermarks_get_favicon`
  - `ext_bettermarks_export_json` / `ext_bettermarks_import_json`
  - `ext_bettermarks_open_urls` (supports active tab or batch background tabs)
  - `ext_bettermarks_get_open_tabs` (for `Ctrl+Shift+A`)
- Update `src-tauri/tauri.conf.json` CSP for Google Fonts.
- **Checks:** Rust unit tests for atomic state read/write, background save/replace/delete cleanup, JSON export/import round-trip, and path-traversal safety.

### Milestone E3 — BetterMarks Main Overlay (`900×675` Iframe) & Core Bookmark/Category Workflows
- Add Vite multi-page entry for `src/extensions/bettermarks/popup.html`.
- Port `popup.html`, `popup.css`, `popup.js` → `popup.ts` wired to `nimbleExt`.
- Wire `host.ts` to open/close the floating `900×675` overlay with animations, outside-click dismissal, Escape routing, and Cairo input region integration (`syncChromeInput`).
- Implement Categories CRUD, Favourites card, Bookmarks CRUD, Pinning, Global Search, Keyboard Navigation, Category drag-reorder, Bookmark drag-reorder & hover-to-open cross-category move, and Drag-Rectangle Multi-Select with edge auto-scroll.
- **Checks:** `npm run build`, `npm test` (unit tests for search, pinning, drag math, import merge), launch Nimble and verify full core interaction.

### Milestone E4 — Personalization Panels, Image Cropper, Lazy Fonts & About Modal
- Port `js/bg-crop.js` → `bg-crop.ts` and `js/fonts.js` → `fonts.ts`.
- Wire Background panel (presets, solid swatches, custom hex, upload → pan/zoom cropper → local Rust image store + `0.55` dimmer).
- Wire Font panel (23 built-in fonts with lazy Google Fonts loading + custom font embedder).
- Wire Color panel (accent swatches/hex + mask tinting; modal color swatches/hex + auto-derivation + `.modal-light` contrast adaptation).
- Wire collapsible sidebar + FAB hamburger, Shortcuts modal, Import modal, Export action, and About / "What's New" sliding modal.
- **Checks:** Verify every customization persists across app restart and updates both the main overlay and Categorize overlay immediately.

### Milestone E5 — Global Shortcuts (`Ctrl+Shift+B/S/A`), Categorize Overlay & Tab Search Update
- Update `attach_window_shortcuts` in `src-tauri/src/lib.rs` and `src/main.ts`:
  - Bind `Ctrl+Shift+B` (toggle BetterMarks), `Ctrl+Shift+S` (Categorize overlay), `Ctrl+Shift+A` (Auto-bookmark all tabs).
  - Remove `Ctrl+Shift+A` from Tab Search (`lib.rs`, `main.ts`, `index.html:1643`).
  - Load user-customized shortcuts from BetterMarks settings into Rust so in-modal remapping works live.
- Port `categorize-overlay.js/css` into `src/extensions/bettermarks/categorize-overlay.ts` (closed Shadow DOM, top-left card, theme sync, keyboard nav, toast, plus `"Can't bookmark this page"` fallback on internal pages).
- **Checks:** Rust shortcut tests + manual test of all 3 shortcuts on regular websites, internal pages, and fullscreen mode.

### Milestone E6 — Automated Tests & Side-by-Side E2E Parity Verification (Brave vs Nimble)
- Run full automated suite:
  ```sh
  npm run build
  npm test
  cargo fmt --manifest-path src-tauri/Cargo.toml --check
  cargo test --manifest-path src-tauri/Cargo.toml --locked
  ```
- Perform side-by-side E2E verification comparing `/home/yhvhan/BetterMarks` loaded unpacked in **Brave** (`/usr/bin/brave`) against **Nimble** (`npm run tauri dev`) across every workflow below.

---

## 9. End-to-End Parity Test Matrix (Brave vs Nimble)

| # | Scenario | Expected Behavior (Must Match Brave 1:1) |
| --- | --- | --- |
| 1 | **Open via Extensions popup** | Click puzzle icon → BetterMarks appears inside the popup container → click BetterMarks → popup closes and `900×675` rounded floating overlay fades in top-right. |
| 2 | **Toggle via `Ctrl+Shift+B`** | Pressing `Ctrl+Shift+B` opens the overlay; pressing again or clicking outside or pressing `Escape` closes it smoothly and restores webpage focus. |
| 3 | **Save current tab (`Ctrl+Shift+S`)** | On an `https://` page, top-left Categorize card appears with user theme, page title, and pre-selected category. Arrow keys + `Enter` saves bookmark, shows `"Saved to <Category>!"` toast, and slides out. On `nimble://newtab`, shows `"Can't bookmark this page"`. |
| 4 | **Auto-bookmark all tabs (`Ctrl+Shift+A`)** | Creates `Auto bookmarks - <Mon Day, Year>` containing all open `http`/`https` tabs, selects it, and opens the BetterMarks overlay. Tab Search no longer opens on `Ctrl+Shift+A` (still works via chevron button). |
| 5 | **Categories & Favourites** | Create category with name + cropped background; edit name/bg; reorder categories via drag (ghost + glowing bar); pin bookmarks (`★` badge on card, `★ Pinned` section, aggregated in `★ Favourites`); edit Favourites card background; delete category cleans up local bg file. |
| 6 | **Bookmark Drag & Multi-Select** | Reorder bookmark within category; drag bookmark over another category card → target category opens live → drop at exact insertion indicator; drag selection rectangle across 3+ bookmarks → release opens all selected in background tabs; `Escape` cancels selection. |
| 7 | **Global Search & Keyboard Nav** | Press `/` → type query → grouped results with top-result highlight → `ArrowDown` steps through results → `Enter` opens selected bookmark; `ArrowLeft`/`ArrowRight` cycles categories. |
| 8 | **Theming & Sidebar** | Switch gradient preset, solid color + custom hex, and uploaded cropped image (verifying `0.55` dimmer); switch built-in font & embed a custom Google Font (e.g., `Space Mono`); change accent color (all masked icons tint) & light modal color (`.modal-light` dark text contrast); collapse/restore sidebar via FAB. |
| 9 | **Brave ↔ Nimble JSON Round-Trip** | Export JSON from Brave BetterMarks → Import into Nimble → categories, bookmarks, pins, and theme restore cleanly. Export JSON from Nimble → Import into Brave → parses cleanly with zero schema errors. |
| 10 | **Persistence Across Restart** | Close and relaunch Nimble → all categories, bookmarks, pins, local cropped backgrounds, custom fonts, theme colors, sidebar state, and custom shortcuts restore instantaneously. |
