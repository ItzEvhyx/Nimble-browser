# Nimble Browser — Web Platform Security Test Results (`docs/wpt-results.md`)

**Date:** 2026-12-20 · **Version:** Nimble 1.0.9 · **Scope:** Phase 3 (Web Security Model)

## Test Environment & Engine Matrix

| Platform | Engine / Runtime | Harness / Scope Executed | Status |
| --- | --- | --- | --- |
| Linux (`x86_64`) | WebKitGTK 4.1 runtime `2.54.5` (`webkit2gtk 3.1.0`, `soup3 0.9.0`) | Live sandboxed WebKitGTK integration suite ([`webkit_web_security_wpt.rs`](../src-tauri/tests/webkit_web_security_wpt.rs)) + [`webkit_shields_and_persistence.rs`](../src-tauri/tests/webkit_shields_and_persistence.rs) + Rust unit tests (`security::`, `navigation::`, `downloads::`) | **Executed & Passed** |
| Windows (`x86_64`) | Microsoft Edge WebView2 Evergreen | Rust policy unit tests (`security::`, `navigation::`, `downloads::`, Zone.Identifier formatting) + CI config audit; live native WebView2 WPT execution pending Windows host | **Pending native host** |
| macOS (`arm64` / `x86_64`) | Apple WKWebView (`WebKit.framework`) | Rust policy unit tests + CI config audit; live native WKWebView WPT execution pending macOS host | **Pending native host** |

> **WPT Reference Baseline:** The automated checks in [`src-tauri/tests/webkit_web_security_wpt.rs`](../src-tauri/tests/webkit_web_security_wpt.rs) mirror the core security invariants from the upstream [Web Platform Tests](https://github.com/web-platform-tests/wpt) specifications (`html/browsers/origin`, `fetch/api/cors`, `content-security-policy`, `cookies`, `mixed-content`, and `html/semantics/links`). Because this host has no checked-out full upstream WPT runner and covers Linux WebKitGTK only, full upstream WPT revision runs across WebView2 and WKWebView remain tracked for cross-OS qualification.

## Linux WebKitGTK 2.54.5 Live Results

| WPT Security Area | Test Case | Result | Notes / Engine Behavior |
| --- | --- | --- | --- |
| **Same-Origin Policy** (`html/browsers/origin`) | Same-origin `<iframe>` DOM read (`127.0.0.1:A` → `127.0.0.1:A`) | **PASS** | Permitted as expected (`A_SAME`). |
| **Same-Origin Policy** (`html/browsers/origin`) | Cross-origin `<iframe>` DOM read (`127.0.0.1:A` → `127.0.0.1:B`) | **PASS** | Blocked with `SecurityError`. |
| **Same-Origin Policy** (`webstorage`) | Cross-origin `localStorage` isolation (`127.0.0.1:A` vs `127.0.0.1:B`) | **PASS** | Storage partitioned strictly by origin (`null` across ports). |
| **Same-Origin Policy** (`file://`) | `allow_file_access_from_file_urls` & `allow_universal_access_from_file_urls` | **PASS** | Explicitly set `false` in `apply_content_webview_settings` (`lib.rs`); local `file://` documents cannot read arbitrary local files or cross-origin web data. |
| **CORS** (`fetch/api/cors`) | Cross-origin `fetch()` without `Access-Control-Allow-Origin` | **PASS** | Blocked (`TypeError`). |
| **CORS** (`fetch/api/cors`) | Cross-origin `fetch()` with matching `Access-Control-Allow-Origin` | **PASS** | Allowed (`CORS_OK`). |
| **CORS** (`fetch/api/cors`) | Credentialed `fetch(..., { credentials: 'include' })` with `ACAO: *` | **PASS** | Rejected per Fetch/CORS spec. |
| **CORS** (`fetch/api/cors`) | Preflight `OPTIONS` (custom header `X-Nimble-Test`) allowed when approved | **PASS** | Allowed (`PREFLIGHT_OK`). |
| **CORS** (`fetch/api/cors`) | Preflight `OPTIONS` returning `403 Forbidden` blocks actual request | **PASS** | Blocked. |
| **CSP** (`content-security-policy`) | `script-src 'self'` blocks inline `<script>` execution | **PASS** | Inline script did not execute (`inlineBlocked: true`). |
| **CSP** (`content-security-policy`) | `script-src 'self'` blocks `eval()` | **PASS** | `eval()` blocked (`evalBlocked: true`). |
| **CSP** (`content-security-policy`) | `connect-src 'self'` blocks cross-origin `fetch()` | **PASS** | Cross-origin `fetch()` blocked (`connectBlocked: true`). |
| **Cookies** (`cookies/http-state`) | `HttpOnly` cookie hidden from `document.cookie` | **PASS** | `http_only_tok` omitted from `document.cookie`. |
| **Cookies** (`cookies/samesite`) | `SameSite=Strict` and `SameSite=Lax` omitted on cross-site fetch (`127.0.0.1` → `localhost`) | **PASS** | Neither `ss_strict` nor `ss_lax` sent cross-site. |
| **Cookies** (`cookies/prefix`) | `__Secure-` without `Secure` attribute rejected | **PASS** | Rejected by engine. |
| **Cookies** (`cookies/prefix`) | `__Host-` with `Domain=` or non-`/` `Path=/sub` rejected | **PASS** | Both malformed `__Host-` cookies rejected by engine. |
| **Cookies** (`cookies/secure`) | `Secure` cookie (`__Host-tok`) sent on `https://` and withheld on `http://` | **PASS** | Confirmed via `CookieManager`: returned for `https://secure.test/`, withheld for `http://secure.test/`. |
| **Cookies** (`NoThirdParty`) | Third-party cookie blocked in ephemeral/private mode | **PASS** | `tp_tracker` from `localhost` blocked under `127.0.0.1` with `CookieAcceptPolicy::NoThirdParty`. |
| **Scheme Handling** (`fetch/data-urls`, `html`) | Top-level `data:text/html`, `data:image/svg+xml`, `file:///etc/passwd` from web content | **PASS** | Blocked by Nimble's `connect_decide_policy` (`is_allowed_top_level_web_navigation`). `javascript:`, `vbscript:`, `filesystem:`, `blob:file://`, `tauri://`, `nimble://` also verified blocked in unit tests. |
| **Popups** (`html/semantics/links`) | `<a target="_blank">` defaults to `rel=noopener` (`window.opener === null`) | **PASS** | Confirmed `window.opener === null` (`RESULT:NOOPENER`) on live WebKitGTK 2.54.5. |

## Documented Policies & Engine Deviations

1. **Third-Party Cookie Policy (Explicit Decision):**
   - **Private / Ephemeral windows:** Third-party cookies are **blocked by default** (`CookieAcceptPolicy::NoThirdParty` on Linux; incognito isolation on Windows/macOS).
   - **Regular windows:** Allowed by default for standard web compatibility (federated SSO/OAuth and embedded apps), with an explicit global and per-site **"Block third-party cookies"** switch in Nimble Shields (`block_third_party_cookies` → `CookieAcceptPolicy::NoThirdParty` + content-blocking rules).
2. **Mixed Content Policy:**
   - All three native engines (WebKitGTK 2.54+, WebView2/Chromium, WKWebView) block active mixed content (HTTP scripts, stylesheets, iframes, XHR/fetch on HTTPS pages) and upgrade/restrict passive mixed content per W3C Mixed Content Level 2.
   - Nimble never disables mixed-content blocking (`--allow-running-insecure-content` and `allowRunningInsecureContent: true` are banned by [`scripts/audit-release-config.mjs`](../scripts/audit-release-config.mjs)), and Shields supports optional HTTPS upgrades (`https_upgrade`).
   - *Pending native verification:* Live HTTPS→HTTP active/passive mixed-content test fixture with a trusted local test CA on Linux/Windows/macOS.
3. **Engine Deviations Observed & Explained:**
   - **WebKitGTK/libsoup3 `Secure` cookies on `http://localhost`:** WebKitGTK 2.54.5 strictly requires the `https://` scheme for `Secure` cookies (including `__Host-*; Secure`), rejecting them on cleartext `http://localhost`. This is stricter than Chromium/WebView2's potentially-trustworthy localhost exception and does not weaken security.
   - **Historical SQLite reload behavior** — The earlier Linux jar changed `SameSite=None; Secure` to `SameSite=Lax` on reload. Phase 7 replaces regular SQLite cookie persistence with an in-memory WebKitGTK jar and encrypted snapshots. Recheck cookie attributes across both migration and restart using [the integration test](../src-tauri/tests/webkit_cookie_protection.rs) and [the local data matrix](local-data-protection.md).
4. **Scheme, Popup, External URI, and Download Hardening:**
   - Top-level `data:` (including `data:image/svg+xml`), `javascript:`, `vbscript:`, `filesystem:`, `blob:file://`, and internal schemes are blocked from web content across Linux (`connect_decide_policy`) and Windows/macOS (`on_navigation`).
   - `file://` navigation is blocked from web origins and permitted only on explicit user intent (address bar, drag-and-drop, or local file tab navigation) with viewable-type allowlisting and `allow_file_access_from_file_urls(false)` / `allow_universal_access_from_file_urls(false)`.
   - External OS protocol URIs block dangerous shell/remote/Office schemes (`ms-msdt`, `ms-appinstaller`, `ms-officecmd`, `search-ms`, `shell`, `smb`, `ssh`, `rdp`, `jnlp`, etc.), require user intent on Linux, and are deduplicated + rate-limited (`3 / 10s`).
   - `window.open` popups use `is_allowed_popup_url` (no `data:` popups), per-origin sliding-window rate limiting (`3 / 10s`), and non-gesture gating for non-OAuth cross-origin popups.
   - Downloads never auto-open; dangerous executables/scripts/installers/shortcuts/disk-images/macros are classified (`DownloadRecord.is_dangerous`), sanitized against path traversal and Unicode Bidi/RLO spoofing (`U+202E`), force an explicit Save prompt on Linux (never silent AutoSave), require explicit user confirmation before `open_download` launches them, strip Unix execute bits (`& !0o111`), and write NTFS `:Zone.Identifier` (`ZoneId=3` Mark-of-the-Web) on Windows.
