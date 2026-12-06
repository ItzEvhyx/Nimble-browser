# Nimble Browser requirements

## Project details

Build Nimble, a standalone desktop browser for personal use on CachyOS and other compatible Arch-based Linux systems. The browser should support everyday web browsing and local development in the same window. It should launch from its own desktop entry, load websites in its own tabs, and keep its own browsing profile. A machine with the required system libraries and no other browser installed must be able to run it.

Tauri 2 hosts the desktop application, Rust owns browser state and actions, and WebKitGTK loads and renders pages. WebKitGTK handles HTTP, HTTPS, HTML, CSS, JavaScript, and website storage. The app provides the address bar, tabs, navigation controls, and settings. The search provider is optional and receives only queries submitted to it. [Tauri webview versions](https://v2.tauri.app/reference/webview-versions/)

## Goals

| Goal | What that means for the browser |
| --- | --- |
| Lightweight | Start into a usable address bar quickly, load restored background tabs on demand, and aim to use less settled RAM than Brave with the same pages. |
| Customizable | Make the search provider, appearance, project shortcuts, startup behavior, and site-blocking rules configurable. Build personal workflow features directly into the app. |
| Secure | Keep the engine sandbox and normal web security policies enabled. Limit access to native commands to the bundled UI. Handle certificate failures, website permissions, and downloads explicitly. |
| Free of bloatware | Ship a compact interface with the controls needed for browsing and development. Keep the new tab page ad-free and free of sponsored content or feeds. |
| Zero telemetry | Send zero browser usage analytics or automatic crash reports. Store browser history, bookmarks, and settings locally. Derive address-bar suggestions from local data and submit search queries on Enter. |

## Basic functionality for v1

| Area | Required behavior |
| --- | --- |
| Address bar | Open HTTP and HTTPS URLs inside the active tab. Treat a bare public domain as HTTPS and `localhost:5173`, `127.0.0.1:3000`, and `[::1]:5173` as local HTTP when the scheme is omitted. Preserve explicit HTTP and HTTPS schemes, ports, paths, and query strings. Send plain text to the configured search provider using URL-encoded parameters. Show the current page URL after redirects. |
| Navigation | Support back, forward, reload, stop loading, and a useful error page. Keep the title, location, and loading indicator in sync with the active tab. Display insecure HTTP and invalid-certificate states clearly. |
| Tabs and links | Open, switch, reorder, close, and reopen recently closed tabs. Support links that request a new tab and the popups needed by supported login flows. Implement `Ctrl+L`, `Ctrl+T`, `Ctrl+W`, and `Ctrl+Shift+T`. |
| Page interaction | Support link context menus, copy and paste, find in page, zoom, and uploads through the system file picker. |
| Downloads | Start downloads through the webview, let the user choose where to save them, and report completion or failure. |
| Browsing data | Share one persistent WebKitGTK profile across regular tabs so website sign-ins survive a restart. Save bookmarks, browsing history, and session state locally. Provide controls to clear history and website data. |
| Website permissions | Show the requesting site for supported camera, microphone, location, and notification requests. Deny requests until the user grants access, and let the user revoke saved decisions. |
| Ad and tracker blocking | Enable a bundled WebKit content filter by default. Support a per-site exception and apply it on reload. Make external filter-list updates an explicit user action. |
| Local development | Load loopback URLs directly, including explicit ports and local HTTPS when the certificate is trusted. Support hot reload and WebSocket traffic. Provide an Inspect action and `F12` for the active tab, and allow pinned project URLs. Development servers can run from the terminal or editor. |

Private windows, multiple profiles, OS default-browser registration, and a third-party extension system can be added as separate milestones.

## Technologies and tools

| Technology or tool | Role |
| --- | --- |
| Tauri 2, Tauri CLI, and `create-tauri-app` | Create, run, and package the desktop app. Prototype the one-window, multiwebview layout first using `WebviewBuilder` and `Window::add_child`, which currently require Tauri's `unstable` Cargo feature. Enable `devtools` for Web Inspector in the personal release build. |
| Rust, `rustup`, and Cargo | Implement navigation, tab lifecycle, settings, and native integration. Build and run Rust tests with Cargo, and commit the dependency lockfile. |
| WebKitGTK 4.1 and matching `webkit2gtk` Rust bindings | Use the system engine, and use Tauri's native webview handle for Linux-specific features such as content filters. Keep WebKitGTK current through the system package manager. |
| TypeScript, HTML, CSS, Vite, Node.js, and npm | Suggested starter stack for the toolbar, tab strip, new-tab page, and settings. Use Vite and npm during development to produce bundled UI assets for the release. |
| Rust `url`, `serde`, and `serde_json` crates | Parse address-bar input, encode search queries, and persist settings and session metadata. Let WebKitGTK manage website data. |
| SQLite | Candidate for searchable local history as it grows. A bounded local history file is sufficient for the first implementation. |
| Arch build tools and system dependencies | Use `base-devel`, `webkit2gtk-4.1`, `pkg-config` and the applicable packages listed in Tauri's Arch instructions. Use Git for version control. |
| Web Inspector and Linux process metrics | Inspect the active page and measure idle CPU, startup time, and resident RAM across browser processes. Use proportional set size (PSS) to account for shared memory. |

Use Google Search (`https://www.google.com/search?q=`) as the default search provider and offer Brave Search as an alternative. Each is a URL template and can be used with ordinary page navigation. [Brave Search template](https://search.brave.com/opensearch.xml)

Build and integration references are available in the official docs. [Tauri prerequisites](https://v2.tauri.app/start/prerequisites/) · [Project setup](https://v2.tauri.app/start/create-project/) · [Child webview API](https://docs.rs/tauri/latest/tauri/webview/struct.WebviewBuilder.html) · [Debugging](https://v2.tauri.app/develop/debug/) · [WebKitGTK content filters](https://webkitgtk.org/reference/webkit2gtk/2.39.7/class.UserContentFilterStore.html)

## Security boundary

Run the bundled toolbar and settings in a dedicated trusted webview. Load websites, localhost apps, and popups in separate webviews with zero native app capabilities. Scope custom commands through Tauri's app manifest and grant them to the trusted webview by label. Keep external navigation out of the trusted webview. Validate TLS with the system trust store and show certificate errors without automatically bypassing them. [Tauri capabilities](https://v2.tauri.app/security/capabilities/) · [WebKitGTK navigation and permission signals](https://webkitgtk.org/reference/webkit2gtk/2.36.3/WebKitWebView.html)

## First milestone and release checks

1. Launch from a Linux desktop entry on a test setup with WebKitGTK installed. Open a public HTTPS site and a localhost app in separate tabs and navigate within both.
2. Confirm that a local frontend hot-reloads after a source edit and that `F12` attaches Web Inspector to the active page. Verify a sign-in flow and confirm the sign-in and open-tab list survive a restart.
3. Verify a download, a file upload, an invalid certificate, a site permission prompt, and an ad-blocking fixture with the filter enabled and disabled. Confirm that page views cannot invoke privileged app commands.
4. Check network activity on a clean launch into the bundled new-tab page. Verify that the app sends zero telemetry, automatic crash reports, and sponsored requests.
5. Record release-build startup time, idle CPU, and total browser PSS with one new tab, one localhost tab, and five localhost tabs. Compare the same workloads on the same machine with comparable blocking settings.
