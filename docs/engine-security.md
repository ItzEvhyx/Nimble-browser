# Engine Security & Currency Policy

Nimble is built on Tauri 2 and delegates web rendering to each operating system's native webview engine. Binding versions in `src-tauri/Cargo.lock` are distinct from the runtime engine loaded on a user's machine (see the [Tauri WebView Versions Matrix](https://v2.tauri.app/reference/webview-versions/)).

## Engine Inventory & Bindings

Exact locked bindings and observed runtimes are recorded in [`ENGINE_VERSION`](../ENGINE_VERSION).

| Target OS | Native Runtime Engine | Locked Bindings (`src-tauri/Cargo.lock`) | Update Channel Policy | Recorded Status (2026-12-20) |
| --- | --- | --- | --- | --- |
| Linux | WebKitGTK 4.1 (`libwebkit2gtk-4.1.so.0`) | `tauri 2.13.0`, `wry 0.58.2`, `webkit2gtk 3.1.0`, `javascriptcore-rs 2.1.0`, `soup3 0.9.0` | Keep OS distribution security updates enabled. Do not bundle or freeze stale WebKitGTK builds. | Observed `2.54.5` on CachyOS Linux (`x86_64`, `webkit2gtk-4.1 2.54.5-1`) via native `webkit_get_*_version()` |
| Windows | Microsoft Edge WebView2 Evergreen Runtime | `tauri 2.13.0`, `wry 0.58.2`, `webview2-com 0.39.1`, `webview2-com-sys 0.39.1` | Keep Evergreen automatic updates (`downloadBootstrapper`) and Windows Update enabled. Do not switch to Fixed Version without a dedicated patch/redistribution pipeline. | Unmeasured on Linux host; capture on Windows release runner/host |
| macOS | Apple WKWebView (`WebKit.framework`) | `tauri 2.13.0`, `wry 0.58.2`, `objc2-web-kit 0.3.2` | Keep macOS Software Update and Background/Rapid Security Improvements enabled. | Unmeasured on Linux host; capture on macOS release runner/host |

> **Evidence rule:** A Rust binding version, SDK version, browser user-agent string, or vendor web page is **not** evidence of the runtime loaded by a release. Always record native runtime and OS build evidence from the actual target OS.

## Upstream Patch & Requalification SLA

- **Standard stable security releases:** Requalify Nimble against the updated runtime/OS build and update [`ENGINE_VERSION`](../ENGINE_VERSION) within **7 days** of upstream stable release.
- **Critical or actively exploited (in-the-wild) vulnerabilities:** Triage, requalify, and ship any required binding/mitigation update within **48 hours** (apply the `release-blocker` issue label).
- **Unavailable vendor patch:** If a critical engine vulnerability has no upstream fix yet, suspend distribution for the affected platform and publish a clear limitation notice until a patched runtime is available.

## Portable Release Evidence Capture

Capture native runtime and build evidence on each supported OS before release qualification:

```bash
python3 scripts/engine-version.py --output engine-evidence.json --check
```

Optional `--binary /path/to/nimble` also hashes the release executable and records `libwebkit2gtk-4.1` dynamic linkage on Linux.

What [`scripts/engine-version.py`](../scripts/engine-version.py) collects natively per OS:

- **Linux (WebKitGTK 4.1):** Calls `webkit_get_{major,minor,micro}_version()` on `libwebkit2gtk-4.1.so.0` via `ctypes`, records the mapped shared library path, distro package versions (`dpkg-query` / `pacman` / `rpm`), `pkg-config --modversion webkit2gtk-4.1`, `/etc/os-release`, and `src-tauri/Cargo.lock` bindings.
- **Windows (WebView2 Evergreen):** Queries `WebView2Loader.dll` (`GetAvailableCoreWebView2BrowserVersionString`) when available and the official Evergreen `EdgeUpdate` client registry key (`{F3017226-FE2A-4295-8BDF-00C3A9A7E4C5}`), `tauri.conf.json` `webviewInstallMode`, Windows `CurrentVersion` (`ProductName`, `DisplayVersion`, `CurrentBuildNumber`, `UBR`), and `Cargo.lock` bindings.
- **macOS (WKWebView):** Reads `/System/Library/Frameworks/WebKit.framework/Versions/A/Resources/Info.plist` (`CFBundleShortVersionString`, `CFBundleVersion`), `JavaScriptCore.framework` and `Safari.app` plists, `sw_vers` / `SystemVersion.plist` (including `ProductVersionExtra`), and `Cargo.lock` bindings.

After capturing evidence on Windows, macOS, and Linux, update the corresponding `runtimes.<target>` entries in [`ENGINE_VERSION`](../ENGINE_VERSION) with the observed versions, dates, and OS builds.

## Automated Upstream Release Monitoring

[`.github/workflows/engine-monitor.yml`](../.github/workflows/engine-monitor.yml) runs [`scripts/engine-monitor.py`](../scripts/engine-monitor.py) daily on a schedule (and via `workflow_dispatch`, which defaults to `dry_run: true`) with least-privilege permissions (`contents: read`, `issues: write`) and commit-SHA-pinned GitHub Actions.

Monitored upstream feeds and filters:

1. **WebKitGTK:** `https://webkitgtk.org/news.html` — tracks stable releases only (**even minor** version, e.g. `2.54.x`; excludes odd-minor development releases and standalone advisory posts).
2. **WebView2 Runtime:** `https://learn.microsoft.com/en-us/microsoft-edge/webview2/release-notes/runtime/` — tracks stable **Runtime** releases only (excludes `Preview` runtimes and `SDK` releases).
3. **Apple Security Releases:** `https://support.apple.com/en-us/100100` — tracks **macOS** and **Safari** security updates (including macOS Background Security Improvements; excludes iOS/iPadOS/watchOS/tvOS/visionOS/Xcode).

Operational guarantees:

- **No historical flooding:** New issues are filed only for releases newer than the per-vendor watermark in `ENGINE_VERSION` (`upstream_monitor_baseline`).
- **Deduplication across open and closed issues:** Queries `GET /repos/{owner}/{repo}/issues?state=all` across all pages and matches both the embedded `<!-- nimble-engine-key: ... -->` marker and normalized issue title before creating an issue.
- **Visible failure on feed breakage:** HTTP errors, timeouts, missing table headers, zero-entry parses, or unparseable dates fail the workflow run visibly with a non-zero exit code and job summary diagnostics.
