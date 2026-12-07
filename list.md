# Nimble Browser — Feature Implementation List

> **Workflow Rule (Important):**
> Do **not** implement this list in one go. Work **one category at a time**, and **ask the user first** how they want each feature in that category to behave before designing or coding it. Nimble should have its own tailored, modified behavior rather than copying other browsers verbatim.

---

## 1. Queued Roadmap Batches (Batches 3, 4, and 5)

See [browser-feature-parity.md](.agents/handoffs/browser-feature-parity.md) for the current draft specifications (reconfirm any modified behaviors with the user before implementing each batch):

- [x] **Batch 3 — Tab Actions & Layout:** Tab context menu (`Open new tab to the right`, `Move tab to a new window`, `Add tab to split view`, `Reload` / `Force Reload`, `Duplicate tab`, `Pin/Unpin tab`, `Mute/Unmute tab`, `Mute/Unmute site`, `Close`, `Close duplicate tabs`, `Close other tabs`, `Use Vertical/Horizontal tabs`), split view, and a persistent left tab rail. At ten tabs, horizontal mode offers to switch. Workspaces remain in the separate side panel.
- [x] **Batch 4 — Right-Docked Web Inspector & Responsive View:** Resizable right dock, a detached fallback for narrow layouts, and responsive presets with editable CSS-pixel dimensions and rotation.
- [x] **Batch 5 — Private Window Release:** Shared temporary private session, Nimble incognito welcome screen, third-party cookie control, `Ctrl+Shift+N`, and `Open in private window` from link menus.

---

## 2. Privacy, Security & Blocking *(partially overlaps with v1 M4)*

- [ ] **Per-site Ad & Tracker Blocker ("Shields" popup)** — Toolbar shield button with per-site on/off toggle, blocked tracker/ad counter, bundled WebKit content filter, and advanced rules (strict/standard blocking, HTTPS-Only upgrade, block scripts, block third-party cookies, custom filter lists).
- [ ] **Site Info & Permissions Popup** — Click the security/tune icon in the address bar to view TLS certificate details, per-site cookies & storage, and toggle/revoke site permissions (camera, microphone, location, notifications, autoplay, popups).
- [ ] **Granular "Delete browsing data" (`Ctrl+Shift+Del`)** — Modal with time-range picker and separate checkboxes for browsing history, cookies/site data, cached images/files, download history, site permissions, and wallpaper cache *(Nimble currently only has `Clear history`)*.

---

## 3. Bookmarks, Lists & Navigation

- [ ] **Tab Search (`Ctrl+Shift+A`)** — Searchable popover listing all open tabs (with relative time & quick-close `×`) plus **Recently Closed** tabs. *(Note: will use a modified Nimble version — ask user for exact behavior before implementing.)*

---

## 4. Page Tools & Sharing

- [ ] **Save Page As (`Ctrl+S`)** — Save the current webpage HTML/archive locally.
- [ ] **Create QR Code for Current Page** — Generate/save a QR code for the active tab’s URL from the page context menu or address bar *(currently only available when right-clicking a link)*.
- [ ] **Fullscreen Mode (`Alt+F11` & Zoom-row toggle)** — True distraction-free fullscreen toggle, triggered via `Alt+F11` plus a button next to the zoom controls.
- [ ] **Create Desktop Shortcut / Web App Mode** — Save any site as a standalone `.desktop` launcher shortcut.

---

## 5. Power-User, System & Customization

- [ ] **Browser Task Manager (`Shift+Esc`) & Performance Controls** — Per-tab/process CPU & RAM viewer with "End process", plus configurable tab-sleep timeout and per-site sleep exclusions *(currently hardcoded to 15 min)*.
- [ ] **Searchable Settings + Accessibility & Reset** — Search box in Settings, default font family/size & minimum font size, caret browsing, and "Reset settings to defaults".
- [ ] **OS Default Browser Registration** — One-click "Set Nimble as default browser" (`xdg-settings`).
- [ ] **Local Password Manager & Autofill** — Encrypted local login vault (OS keyring-backed) and basic form autofill.
- [ ] **Page Translation & Spellcheck** — On-demand page translation *(requires choosing a translation backend or local model to keep zero-telemetry)* and GTK spellcheck language selector.
