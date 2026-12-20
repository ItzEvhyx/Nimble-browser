# Nimble Browser Extensions Security Model & Distribution Policy

**Status:** Phase 8 local implementation and automated verification complete (2026-12-20).

Nimble Browser treats its two extension surfaces as **distinct trust boundaries**:

1. **Built-in UI Extension (`BetterMarks`)** — a first-party, compile-time-bundled bookmark manager overlay hosted in the shell UI.
2. **Linux Native WebKitGTK WebExtension (`libnimble_procname.so`)** — a first-party, compile-time-embedded C shared library loaded inside sandboxed `WebKitWebProcess` helper processes on Linux only.

**Third-party / external browser extension sideloading is disabled by default across all platforms.**

---

## 1. Permission Model (Built-in Extensions)

Every built-in extension must declare its exact, least-privilege capabilities in both TypeScript (`src/extensions/types.ts` + `src/extensions/bettermarks/manifest.ts`) and Rust (`src-tauri/src/extensions/mod.rs`).

| Permission | Scope | Enforcement |
| --- | --- | --- |
| `bookmarks.storage` | Persist extension state and validated raster background assets inside `<app_data_dir>/extensions/<id>/` | `bridge.ts` + `ensure_extension_authorized` in `lib.rs`; `state.json` written `0600` atomically |
| `tabs.readWeb` | Read title, URL, and favicon of open web (`http:` / `https:`) tabs only | `bridge.ts` (`isWebTabAccessibleToExtensions`) — **strips all internal/local/non-web tabs** |
| `tabs.openWeb` | Open up to 64 `http:` / `https:` URLs in browser tabs | `bridge.ts` + `lib.rs` (`extensions::is_extension_accessible_web_url`) |
| `files.importExport` | User-chosen JSON import/export via native OS file picker | `lib.rs` capped at **5 MiB** read/write + sanitized export filename |
| `network.favicons` | Direct first-party HTTPS favicon fetch for valid public domains | `lib.rs` (no third-party proxy, no redirects, private sessions never write to disk cache) |
| `network.remoteBackgrounds` | Download remote HTTPS background images on user import | `lib.rs` + `platform::http_get_public_https_no_redirects` (**HTTPS only, port 443, DNS-verified public IPs only, zero redirects, 10 MiB / 8192×8192 max**) |
| `ui.appearance` | Read Nimble light/dark theme mode | `bridge.ts` |
| `ui.shortcuts` | Register customizable extension keyboard shortcuts | `bridge.ts` + `lib.rs` |

### Internal Page & Browser UI Isolation

- Extensions are **blocked from reading, bookmarking, or opening internal pages** (`about:*`, `tauri:*`, `nimble:*`, `ipc:*`, `asset:*`, `file:*`, `blob:*`, `data:*`, `javascript:*`, `vbscript:*`, `filesystem:*`, `pageKind !== "web"`, and Nimble's internal loopback fixture server origin).
- The BetterMarks overlay `<iframe>` is sandboxed with `sandbox="allow-scripts allow-forms allow-same-origin"` (blocking top-level navigation, popups, modal dialogs, pointer lock, and direct downloads), communicates strictly via the `postMessage` RPC bridge (`src/extensions/client.ts` ↔ `src/extensions/bridge.ts`), and verifies `event.origin === window.location.origin`, `event.source === activeIframe.contentWindow`, strict request-envelope bounds, declared manifest permissions, and kill-switch status on every message.
- **Architectural boundary note:** Because `allow-same-origin` is required for Vite's `crossorigin` ES module bundles on the Tauri shell origin, **only compile-time-bundled first-party extensions may load inside the shell overlay**. Untrusted or third-party extensions must never be loaded on the shell origin; any future third-party extension runtime must use an isolated origin / separate non-privileged WebView with install-time permission prompts and zero shell DOM or Tauri IPC access.

### Extension API Input & Asset Hardening

- **No arbitrary external CSS or font breakout:** `loadFontFromUrl` (`fonts.ts`) and `BetterMarksStore::sanitize_state` (`bettermarks.rs`) allow only `https://fonts.googleapis.com/css2?family=...` stylesheets (no userinfo, no fragments, no third-party hosts) and strictly alphanumeric/space/hyphen font family names (`<= 64` chars).
- **No SVG XSS or CSS injection in backgrounds:** `save_background_data_url`, `sanitize_bettermarks_bg_value`, and `isSafeBetterMarksBackgroundValue` reject `data:image/svg+xml`, raw `http(s)://` CSS background URLs, and CSS breakout characters (`'`, `"`, `\`, `;`, `{`, `}`, `\r`, `\n`), and enforce `<= 8192×8192` pixel bounds before decoding.
- **Bounded persistence:** `BetterMarksStore::save_state` enforces bounded collection sizes (max 100 categories, 5,000 bookmarks, 50 custom fonts) and strips embedded URL credentials before persisting `0600` `state.json`.

---

## 2. Linux Native WebKitGTK WebExtension (`libnimble_procname.so`)

- **Boundary:** Runs exclusively inside **sandboxed `WebKitWebProcess` helper processes** on Linux (compiled from `src-tauri/webext/procname.c` at build time and embedded via `include_bytes!`). Exposes **zero JavaScript APIs or DOM globals** to web content.
- **Responsibilities:**
  1. Sets `/proc/<pid>/comm` to `nimble` and GLib app name to `Nimble`.
  2. Appends `Range: bytes=0-` to initial `http(s)` `GET` HTML5 media requests lacking `Range`.
  3. Responds only to browser-process-initiated `WebKitUserMessage` IPC (`nimble-tab-mem` memory reporting and `nimble-idle-trim` GC/heap trim).
  4. Clamps GStreamer `ring-buffer-max-size` and bridges WebRTC ICE credential/codec compatibility (`NBL1/` decoding strictly bounded to `<= 512` bytes and RFC 5245/8445 + base64url character set `A-Za-z0-9+/=_-`, blocking CR/LF injection).
- **Anti-sideloading enforcement (`prepare_verified_webext_dir` in `src-tauri/src/lib.rs`):**
  - Stored in owner-only `0700` `<xdg_data_home>/com.nimble.browser/web-extensions/`.
  - Before registering `set_web_extensions_directory`, Nimble verifies directory ownership/mode (`0700`), **purges every foreign file, symlink, subdirectory, or extra `.so`** from the directory, refuses symlinks/hard links at `libnimble_procname.so`, verifies exact byte equality against the embedded `PROCNAME_WEBEXT_SO`, and **fails closed** (does not call `set_web_extensions_directory`) if any foreign entry cannot be removed.

---

## 3. Distribution, Sideloading & Kill-Switch Policy

- **Distribution policy:** Only compile-time-bundled first-party extensions reviewed in Nimble's source repository and covered by signed Nimble releases are shipped. Third-party extension sideloading (`--load-extension`, `--disable-extensions-except`, WebView2 `AreBrowserExtensionsEnabled(true)`) is disabled by default and enforced by `scripts/audit-release-config.mjs` in CI.
- **Install-time prompts (future third-party gate):** Before any external or third-party extension support may be enabled in a future release, Nimble must add an isolated extension origin/WebView, mandatory cryptographic package signature verification, store/source review rules, and an explicit install-time permission prompt showing every requested capability before activation.
- **Signed remote extension kill-switch (`P2`):**
  - Nimble's Ed25519/minisign-authenticated update manifest (`latest.json` + `latest.json.sig`) supports an optional `disabledExtensions: string[]` field (`src-tauri/src/updater.rs`).
  - When a signed manifest with a monotonic `sequence` disables an extension (even on the same browser version or with `paused: true`), the kill-switch list is persisted to `updater-state.json`, broadcast via `nimble://extensions-killswitch-updated`, and enforced in both the shell host/RPC bridge (`host.ts`, `bridge.ts`) and every Rust extension IPC command (`ensure_extension_authorized` in `lib.rs`).
  - Older manifests cannot replay to re-enable a disabled extension; re-enabling requires a newer signed manifest with a higher `sequence` and updated `disabledExtensions`.
