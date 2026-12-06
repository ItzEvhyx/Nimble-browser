# Nimble-browser implementation handoff

## Project and source of truth

Build **Nimble**, a standalone personal desktop browser for CachyOS and compatible Arch-based Linux systems, in the `Nimble-browser` repository. Work from the repository root. Read [requirements.md](./requirements.md) in full before changing code. It defines the goals, v1 scope, renderer boundary, and release checks. This document defines the build order and the local acceptance gates. [GitHub repository](https://github.com/ItzEvhyx/Nimble-browser)

Use **Nimble · Glass comparison → Clear glass / Dark** as the primary UI reference and **Clear glass / Light** for the light theme. If the link opens on a selected layer, inspect its parent browser frame for the full composition. Keep the floating top row visible during browsing and put tabs in the left drawer. Use the approved dark glass squirrel for the app icon. The selected source on this workstation is `/home/yhvhan/Documents/Codex/2026-12-05/d/outputs/nimble-mascot-05-squirrel.png`. Copy it into the app when preparing icons in M0. [Selected Figma design](https://www.figma.com/design/eA0EwayUCSMl44IrkrRxpr/Untitled?node-id=20-838&t=3dZx2UQq894akOax-0)

The native window should feel full-screen when maximized. The website fills the viewport and the controls sit above it. Use Montserrat, rounded monochrome controls, bold icons, translucent neutral fills, and restrained edge highlights. Use real page content for testing the overlap. Keep the reference photograph as design sample content. The sidebar slides in from the left. Downloads and Extensions pop up under their buttons, and Quick Settings drops down from the hamburger.

## How to work across sessions

1. Check the current branch, working tree, and any existing repo instructions. Start with the earliest milestone the user has authorized and work on that milestone only. Use the repository root when scaffolding. Preserve existing files and Git history.
2. Build the UI and its behavior together for the current slice. For controls that belong to later slices, use a clearly disabled state or the explicitly requested empty panel. Add regression tests where they catch concrete issues, and keep the app launchable after each slice.
3. Run the relevant automated tests and launch the app locally on Linux when a display is available. Check the specific acceptance cases below. When an environment limitation prevents a check, report it and give the user the exact steps to verify it.
4. Hand off with the milestone ID, what changed, commands and results, the exact launch command, and a short manual checklist. Record the milestone as **ready for local review** in the handoff. Stop so the user can test it. Begin the next milestone only after explicit approval. Fix reported issues within the current milestone and repeat its checks before advancing.
5. Keep each slice independently reviewable. Leave changes local unless the user asks to push or open a pull request.

## Technology stack

| Area | Use |
| --- | --- |
| Desktop shell | Tauri 2 and the project-local Tauri CLI. Use `create-tauri-app` with the Vanilla TypeScript template, preserving the existing root docs and license. |
| Frontend | Vanilla TypeScript, HTML, CSS, Vite, Node.js and npm. Bundle Montserrat, icon assets, and any local new-tab visuals. Use CSS for motion, focus states, and visual tokens. |
| Backend | Stable Rust, Cargo, `url`, `serde`, and `serde_json`. Rust owns navigation state, tab IDs, workspace membership, downloads, and settings. Use bounded local JSON for browser metadata first. WebKitGTK owns cookies, storage, and cache. |
| Linux renderer | System WebKitGTK 4.1 with Rust bindings compatible with the selected Tauri/Wry versions. Evaluate `WebviewBuilder` and `Window::add_child`, which Tauri currently exposes behind its `unstable` feature. Use the native WebKitGTK APIs for engine behavior and Web Inspector for page inspection. |
| Build and checks | Install the Arch dependencies documented by Tauri, including `base-devel`, `webkit2gtk-4.1`, and a working `pkg-config`. Commit the Cargo and npm lockfiles as part of implementation. Use Cargo tests, TypeScript checks, and a real Wayland desktop smoke test. |

[Tauri prerequisites](https://v2.tauri.app/start/prerequisites/) · [Project setup](https://v2.tauri.app/start/create-project/) · [Tauri webview versions](https://v2.tauri.app/reference/webview-versions/) · [Child webview API](https://docs.rs/tauri/latest/tauri/window/struct.Window.html#method.add_child) · [WebKitGTK WebView API](https://webkitgtk.org/reference/webkit2gtk/2.42.5/class.WebView.html)

## Architecture constraints

- Run the bundled shell and settings in a trusted local webview. Put websites, loopback apps, and website popups in separate content webviews with zero Tauri capabilities. Scope app commands to the trusted webview label and validate their inputs in Rust. Keep the trusted shell on bundled app routes and retain normal TLS validation, sandboxing, and web security policies. [Tauri capabilities](https://v2.tauri.app/security/capabilities/)
- Let the native layer own view placement and input routing. A CSS blur declared inside the shell does not give it access to pixels from a separate native website surface. Verify actual layering, alpha, hit testing, focus, and resizing on CachyOS/Wayland before relying on a glass effect. If the native stack can only show translucent tint over the page, bring a working sample to the milestone review and get approval for the visual tradeoff before carrying it into the full UI.
- Store browser metadata locally in the app data directory, using safe writes and a versioned format when persistence is introduced. Use one persistent WebKitGTK website profile across regular tabs. Keep features local by default. Send search text only on explicit submit to the chosen provider. Bundle assets and the initial filter rules so cold start needs no background analytics, third-party UI requests, or automatic filter fetches.

## Milestones and acceptance gates

### M0 — Launch the native window

- Scaffold Tauri in the existing repo and choose a stable app ID and a distinct local profile location. Configure the app name and squirrel icon. Make `npm run tauri dev` launch a Nimble window, with a bundled shell and a minimal page area.
- Run a small rendering smoke test with a separate content webview against a public HTTPS page and a loopback fixture. Verify one rounded shell surface can appear above the content, clicks reach the correct surface, and the content follows window resize and scale changes. Keep this probe small enough to replace in M1A.
- **Automated checks.** Run the frontend build, Rust format and test checks, and verify the capability configuration scopes app commands to the shell webview. Record the resolved Tauri and WebKitGTK versions used for the smoke test.
- **Local review.** The window opens independently, has the expected app identity, resizes cleanly, and renders both fixture pages. Show the layering result and any visual tradeoff. Stop for approval.

### M1A — Build the top row and left panel transition

- Build the row in Figma order. Add the sidebar toggle; back, forward, and reload/stop; the combined search/address field; the Downloads and Extensions group; and the hamburger. Keep browsing actions awaiting M1B or M1C visibly disabled. Implement the sidebar toggle now, with the glass drawer sliding in from the left and withdrawing when closed. Leave the workspace and tab content for M2.
- For all overlays, keep inactive areas click-through, preserve focus indication, and honor reduced motion. Use Escape to close the current overlay and return focus to its trigger or the active page as appropriate.
- **Automated checks.** Exercise drawer open/close state and the reduced-motion path where the frontend supports a focused test.
- **Local review.** Compare against the clear-glass reference with a bright and a dark page behind it. Verify the top-row layout, sidebar animation, keyboard focus, hit testing, and window resizing. Stop for approval.

### M1B — Wire search, address, back, forward, and reload

- Wire the address field to the active view, with `Ctrl+L` to focus and select the displayed address. Accept HTTP/HTTPS URLs, bare domains, loopback development addresses, and plain-text queries using the parsing rules in [requirements.md](./requirements.md). Default to Google Search with a configurable provider. Encode query text and submit only on Enter.
- Wire the chevrons to the active view’s back and forward history, with disabled states derived from the engine. Wire reload and stop to load state. Update the trusted address field, title, progress, and connection/error indicators after redirects and failures. Keep TLS errors blocking and show a useful local error view.
- **Automated checks.** Cover explicit schemes, bare domains, IPv4 and IPv6 loopback with ports, path/query preservation, encoded search, and rejected or unsupported schemes.
- **Local review.** Load a public site and a local project, submit a search, follow a redirect, navigate back and forward, reload, and confirm a certificate error produces a visible blocking state. Stop for approval.

### M1C — Wire toolbar popups and downloads

- Pair Downloads with an anchored, animated recent-downloads popup and WebKitGTK download events. Use the system save chooser, then show progress and completed, cancelled, or failed states. Show an empty state before any downloads.
- Pair Extensions with an anchored popup and an empty state. Leave third-party extension support for v2. Pair the hamburger with an anchored dropdown shell. Wire its populated Quick Settings actions in M3. Coordinate overlays so clicking a different trigger replaces the current popup. Support Escape, outside click, and focus return.
- **Automated checks.** Exercise download state transitions and shared overlay dismissal logic.
- **Local review.** Save a small test file, cancel a second download, and check the resulting list. Open and dismiss each popup using both the mouse and keyboard. Stop for approval.

### M2A — Build the tab list and tab lifecycle

- Add the sidebar's Tabs section with an active highlight, favicon/title, a close affordance, and a New Tab action. Pair it with open, select, reorder, close, and reopen actions. Wire `Ctrl+T`, `Ctrl+W`, and `Ctrl+Shift+T`. Provide an immediate local new-tab view.
- Keep stable tab IDs and separate history for each tab. Route site-requested new tabs and supported login popups into isolated content views with the engine relationship the flow needs. Prevent closed or stale views from updating the active chrome. Restore tab metadata and order, loading background tabs on selection.
- **Automated checks.** Cover close and reopen order, active-tab selection, session restore, and ignored updates from closed views.
- **Local review.** Use an HTTPS site and localhost in separate tabs. Switch, reorder, close, and reopen them. Restart and check tab order, titles, and the active tab. Test a site-requested new tab. Stop for approval.

### M2B — Build the workspace picker

- Add the rounded workspace tile grid above Tabs. Pair the tile selection with switching the visible tab list and restoring that workspace's active tab. Pair the Add tile with workspace creation and provide rename and remove actions. Keep existing tabs recoverable when removing a workspace by letting the user move its tabs before removal. Preserve workspace order and membership across relaunches. Regular workspaces share the same website profile.
- **Automated checks.** Cover workspace switching, last-active tab restore, and tab reassignment when removing a workspace.
- **Local review.** Create a Dev workspace with local URLs and a Reading workspace with web URLs. Switch between them, rename one, and relaunch to confirm both sets of tabs restore. Stop for approval.

### M3 — Build Quick Settings and connect its actions

- Fill the hamburger dropdown with **New tab**, **Downloads**, **History**, **Zoom**, and **Settings**, matching the Figma ordering and spacing. Reuse the tab action and downloads list from earlier milestones.
- Pair History with a locally stored visit list and reopen action. Pair Zoom with decrease, percentage/reset, and increase for the active website. Pair Settings with the search provider, clear-glass light/dark appearance, startup preference, and download preference. Persist preferences and reflect updated values in open controls.
- **Automated checks.** Cover zoom limits and reset, preference read/write, and history navigation. Confirm existing shortcuts still reach the same commands.
- **Local review.** Open the dropdown by keyboard and mouse. Try each action, switch the appearance and search provider, and relaunch to confirm preferences persist. Stop for approval.

### M4 — Add privacy controls and browsing data

- Pair a trusted site-controls surface with connection state, site permissions, and the per-site ad/tracker exception. Deny permissions before the user grants them and show the requesting origin. Allow saved decisions to be revoked. Apply a local WebKitGTK content filter by default and apply site exception changes on reload. Make any filter update user-initiated.
- Pair Settings with separate controls for clearing local history and website data. Finish bookmarks and the local history affordances. Keep the two data types distinct in the UI so clearing site sign-ins is an intentional choice.
- **Automated checks.** Check filter state and exception matching, permission decision storage, and each data-clear scope. Use local fixtures to verify blocked vs allowed resources.
- **Local review.** Check a permission request and revocation, a filter exception applied after reload, and clearing each category of data. Stop for approval. [WebKitGTK content filter API](https://webkitgtk.org/reference/webkit2gtk/2.42.5/class.UserContentFilterStore.html)

### M5 — Finish the dev workflow and browser interactions

- Pair `F12` and a trusted Inspect action with Web Inspector for the active website webview. Allow pinned local project URLs. Verify loopback with explicit ports, trusted local HTTPS, hot reload, and WebSockets. Enable the inspector in personal release builds as required.
- Pair Find in Page with a small search overlay and match navigation. Complete link context menus, copy/paste, and file-picker uploads. Verify regular tabs share sign-in state within Nimble and that sessions survive a restart.
- **Automated checks.** Exercise relevant regressions for keyboard actions, fixture navigation, and session persistence.
- **Local review.** Use a real local development server and a representative sign-in flow. Check hot reload, inspection, context menus, find, and upload. Stop for approval. [WebKitGTK WebView API](https://webkitgtk.org/reference/webkit2gtk/2.42.5/class.WebView.html)

### M6 — Package and verify v1

- Build a local Linux release. Verify the desktop entry, squirrel icon, clean-profile startup, and all release checks in [requirements.md](./requirements.md). Check a clean idle launch for outgoing app telemetry or background service requests. Keep private windows, multiple profiles, default-browser registration, and extension support as separate follow-up work.
- **Performance checks.** Measure startup time, settled CPU, and total browser PSS with one new tab, one localhost tab, and five localhost tabs. Compare against Brave using the same machine, pages, sampling window, and comparable blocking settings. Report measured values and conditions.
- **Local review.** Launch the release from the desktop entry, repeat the everyday browsing and dev smoke checks, and hand off any remaining issues.

## Commands and milestone report

Once M0 has created the lockfiles and scripts, run the checks relevant to the slice from the repo root. Keep the launch command stable across sessions.

```sh
npm ci
npm run build
cargo fmt --manifest-path src-tauri/Cargo.toml --check
cargo test --manifest-path src-tauri/Cargo.toml --locked
npm run tauri dev
```

Run the release build with `npm run tauri build` at M6. In each handoff include the completed milestone ID, automated results, any checks that need the user's desktop, and a short manual test list. Wait for the user's approval before starting the next milestone.
