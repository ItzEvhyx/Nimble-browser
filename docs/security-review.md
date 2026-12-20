# Nimble pre-release security review

**Decision — hold public release.** The [checklist](../security-implementation.md) is the acceptance standard. A passing unit test only covers its assertions. A control stays open until the corresponding shipping artifact or environment has been checked. Keep sensitive reports and user data out of public issues.

## Review baseline

2026-12-20 · Nimble 1.0.9 · base 786af94 plus the existing working tree. Linux x86_64, WebKitGTK 4.1 runtime 2.54.5, Node 26.15.0, Cargo 1.99.1. Before hardening, `npm test` passed 56 tests and `cargo test --manifest-path src-tauri/Cargo.toml --locked --lib` passed 164. This review covers defensive controls and functional verification. It does not certify exploit resistance.

## Milestone decisions and evidence required

These are baseline observations. Use the verification log below to distinguish subsequent changes from open work.

| Phase | Observed at intake | Treatment and acceptance evidence |
| --- | --- | --- |
| 0 · Baseline | Native Rust host, local Tauri shell, remote pages, OS handlers and data stores have separate authority. | Map the boundaries, test the production configuration guard on valid and invalid fixtures, enforce it in both workflows and verify tracker labels. |
| 1 · Distribution | Cargo locks Tauri 2.13.0, Wry 0.58.2 and updater 2.14.1. The existing HTTPS feed has package signatures. The publication job builds JSON separately and allows incomplete signing. The standalone installers treat checksums as optional. | Record actual tested engines, monitor vendor releases, sign the exact manifest and each final package, reject stale or mismatched versions and recheck rollout before installing. Verify each OS signature, bootstrap installer and checksum in a clean account. |
| 2 · Processes | Linux uses profile-specific WebContexts and a related-view pool. Windows sets WebView2 process options. Page inspection is a product feature. | Leave independent site process selection to the engines. Check the sandbox on regular and ephemeral contexts, deny remote debugging in release and keep shell debugging off. Capture process evidence for each OS. Do not infer site isolation from process count. |
| 3 · Web platform | Native navigation policies distinguish popups, OS protocols and local documents. Web engines enforce web standards. | Require user intent for file access, external applications and risky downloads. Record relevant WPT revisions, engine versions, controls and outcomes for origin, cookie, mixed-content and popup behavior. |
| 4 · TLS | Public bare domains resolve to HTTPS. Linux has certificate error pages for tabs and popups. | Keep system trust decisions authoritative, with no override. Check HSTS across restart, HTTP fallback behavior, certificate UI and vendor revocation and transparency coverage on each OS. |
| 5 · Trusted UI | The shell renders address and security state separately from pages. | Use the committed origin, ASCII host and visible port. Test editing vs display, truncation, navigation changes, fullscreen exit and permission visibility. |
| 6 · Privacy | Linux private contexts are ephemeral. Permission records use hosts. Translation and remote icon retrieval involve third parties. | Scope grants to requesting origins, invalidate pending decisions on navigation, prevent accidental prompt acceptance. Check disposable profiles and network destinations before publishing privacy claims. |
| 7 · Local data | The encrypted vault supports a local fallback key. Session restore can serialize cookie values into JSON. Engine stores are separate. | Require the OS secret store for new secrets. Preserve access during migration and on keyring failure. Check profile permissions, saved sessions, engine storage and log redaction using synthetic data only. |
| 8 · Extensions | Bettermarks is bundled. The Linux WebKit web-process extension is native application code. | Document built-in privileges, validate assets and data scope, disallow external code loading, and review any future third-party extension support separately. |
| 9 · IPC | The local shell capability and owner checks constrain privileged calls. Rust commands, native webview callbacks and events are different entry points. | Inventory direction, authority and schemas. Enforce caller ownership and typed bounds in Rust, restrict internal origins and keep the shell CSP minimal. Test inventory drift. |
| 10 · Supply chain | Both lockfiles are tracked. The workflows use mutable action references. Main reported no branch protection at intake. | Scan history with redacted output, lock builds, limit CI permissions, pin actions and generate release SBOMs. Verify repository protections and maintainer access separately. |
| 11 · Verification | Local unit coverage and platform CI exist. | Run defensive static checks, sanitizers and isolated correctness tests. Record clean OS installation results. Arrange independent review before treating any high-risk boundary as verified. |
| 12 · Release | GitHub private vulnerability reporting was disabled at intake. | Verify a private channel before directing users there. Document response ownership, practice a test release, run an opt-in beta for 2–4 weeks, then reassess every P0 item. |

## Engine policy

Use the [Tauri webview matrix](https://v2.tauri.app/reference/webview-versions/) to distinguish bindings from installed engines. Preserve the [WebView2 Evergreen update channel](https://learn.microsoft.com/en-us/microsoft-edge/webview2/concepts/distribution), macOS system updates and distribution security updates for [WebKitGTK](https://webkitgtk.org/security.html). Record exact runtime and OS builds for every supported target at qualification. Requalify security fixes within seven days, or within 48 hours for critical or actively exploited issues. If a vendor patch is unavailable, suspend affected distribution and communicate the limitation.

## Verification log

- Phase 0 — Created and read back the GitHub labels `security` and `release-blocker` on ItzEvhyx/Nimble-browser. No issue contents posted.
- Linux baseline — `npm run build`, `cargo check --release --locked --manifest-path src-tauri/Cargo.toml` and `git diff --check` passed. The pre-existing Linux executable linked WebKitGTK 4.1 and showed PIE, RELRO, immediate binding and a non-executable stack under `readelf`. Recheck the final candidate after signing.
- Existing CI blockers — `cargo fmt --check` reported differences in seven files. Strict Clippy flagged fixed-size chunks in tab previews, a redundant borrow in hover dismissal and nine parameters in the chrome input command. Recorded separately to preserve pre-existing work.
- Engine inventory — queried the local WebKitGTK shared library directly and matched 2.54.5 to [vendor releases](https://webkitgtk.org/news.html). Track [WebView2 Runtime releases](https://learn.microsoft.com/en-us/microsoft-edge/webview2/release-notes/runtime/) and [Apple security releases](https://support.apple.com/en-us/100100) separately. The other OS runtimes have not been measured on this Linux machine.
- The existing Linux multi-window ACL and GTK menu tests passed (2). Real WebKitGTK Shields and session persistence also passed (1) with a disposable test directory. That test expects regular cookies to survive restart. Retain this functional check when changing how session data is protected.

- Phase 0 accepted locally — [threat model](threat-model.md), [audit](../scripts/audit-release-config.mjs), CI and release gates implemented. All 66 JavaScript tests passed. Independently verified 6 packaging and runtime cases and 8 additional TLS, downgrade and CSP cases using temporary fixtures. Hosted CI has not run on these changes.

## Phase 1 implementation contract

1. Record tested versions from native APIs or installed system packages. A binding version, SDK, browser user agent or the version reported by a vendor website is insufficient evidence of the runtime loaded by a release. Monitor each vendor on a schedule. Create a deduplicated tracking task per new stable and surface feed failures.
2. Keep the embedded Tauri trust root. Sign the final bytes of each update with the app version, and separately sign the exact manifest bytes. Accept only bounded, authenticated metadata over HTTPS. Use the locked updater's `restore_update` for target selection, version comparison and version-bound package validation. Enforce HTTPS on redirects. Never let unsigned metadata decide whether a package may install.
3. Store an increasing release sequence and signed rollout policy. Check the running version, accepted sequence, expiry, rollout eligibility and stop switch again at install. Permit an identical recheck of an outstanding offer. Do not install a different version from the one the user approved. Avoid sending an installation identifier to the server.
4. Test using disposable keys and synthetic files. Expect success only with an intact manifest and matching signed package. Check missing or changed signatures, previous and equal versions, stale or changed metadata, paused distribution, absent target and failed downloads. Require a signed migration release before retiring the previous feed.
5. Sign the Windows executable before packaging, verify the installer separately, verify macOS hardened runtime and notarization, and authenticate Linux packages and checksums. Preserve Gatekeeper quarantine. Fail closed on absent verification tools, keys, incomplete targets or a tag that differs from the application version. Test both the terminal installer and in-app updater paths.
6. Keep production signing material in a protected release environment. No repository Actions secrets were reported at intake. A successful test with temporary keys cannot establish publisher identity. Never publish a test key or a test build on the production channel.

## Transparency checks for the release candidate

At intake the README and in-app policy described direct requests only. The [Phase 6 inventory](network-inventory.md) supersedes the table below. This is a source inventory, not a packet capture. Run idle, navigation, private-window and feature-specific checks against a disposable profile. Record service names and triggering actions without recording user URLs or selected text.

| Trigger at intake | Recipient and data | Source |
| --- | --- | --- |
| Regular browser startup after three seconds, or manual update check | GitHub Releases and asset delivery servers receive a release request and normal connection metadata | `src/appLifecycle.ts`, `src-tauri/tauri.conf.json` |
| Site icon lookup when first-party images are insufficient | Google favicon endpoints may receive a site origin or hostname | `fetch_high_res_site_icon_data_url` in `src-tauri/src/lib.rs` |
| Bettermarks font loading | Google Fonts styles and font files may be requested | `src/extensions/bettermarks/popup.html`, `fonts.ts`, `popup.ts` |
| Translate selection | Configured service or Google Translate receives the selected text and target language | `translate_text` in `src-tauri/src/lib.rs` |
| Search, navigation, restored pages, downloads and remote background imports | Selected service or destination receives the corresponding request | `navigation.rs`, `lib.rs`, `extensions/bettermarks.rs` |

The intake vault policy also assumed an available OS keyring. Explicitly check locked and missing keyrings, account changes and recovery before making that promise. Existing private downloads saved by the user must remain intact.

## Phase 1 distribution evidence

[Public v1.0.9](https://github.com/ItzEvhyx/Nimble-browser/releases/tag/v1.0.9) was already available at review time. This is a read-only inspection of existing distribution, separate from the local candidate. No downloaded program was run.

- GitHub listed 32 assets. Its digests matched 11 individual checksum files and all 18 entries in the aggregate SHA-256 file. Recomputed SHA-256 matched for five samples — Windows setup and portable ZIP, Linux x64 DEB and both macOS application archives. Hash agreement alone cannot verify the publisher.
- The Windows setup executable and the portable ZIP's application both had empty [PE certificate tables](https://learn.microsoft.com/en-us/windows/win32/debug/pe-format) according to `objdump -p`. Neither contained an embedded Authenticode signature.
- Neither macOS archive contained a bundle CodeResources seal. The Intel executable had no LC_CODE_SIGNATURE. The arm64 executable had a single CodeDirectory with flags 0x20002, including Apple's [ad hoc flag](https://github.com/apple-oss-distributions/xnu/blob/main/osfmk/kern/cs_blobs.h). This inspection does not replace Gatekeeper and notarization checks on the DMGs.
- The Linux sample contained only debian-binary, control and data archives. There were no detached GPG signatures among the release assets. The published release also lacked latest.json and its signature. An existing client cannot obtain an update manifest at that release URL.
- The configured updater public key matches a local Tauri public key. No private production key was accessed. A disposable CLI key signed a dummy file bound to 1.0.10. Independent verification with the locked minisign library and an explicit version check accepted the original and rejected changed bytes, the production public key against the test signature, and a different expected version. This tests tool compatibility only.

### Engine currency verification

- Verified all 16 recorded binding versions against the lockfile. The local Linux release executable links the same WebKitGTK 4.1 library measured as 2.54.5. The new [engine policy](engine-security.md) sets the seven-day and 48-hour deadlines. Windows and macOS evidence remains outstanding.
- Validated both pinned workflow action IDs against their upstream version tags and ran actionlint. A live read-only run matched the current baselines. Repeating with a disposable 13 December baseline found six expected later releases across all three vendors. No external issue was created.
- All 15 offline tests passed after adding checks for failed issue lookup, trusted authors, restricted API redirects and independent test baselines. Hosted activation still requires the workflow on the default branch.

### Update and signing verification

The 17 Rust updater tests, six publisher tests and initial 14 standalone installer tests passed locally. PowerShell 7 ran on Linux. The release configuration audit and actionlint also passed. These counts precede the final archive verification changes and the combined publisher-to-client test. The [Neon handoff](../security-plan.md) lists the remaining qualification steps. No production keys or live installs were used.

### Signed publisher-to-client integration · 2026-12-20

Using a temporary key, the locked Tauri CLI signed harmless payloads for the release target map and the publisher generated the actual manifest. The mock Rust client accepted the Linux x64 offer from 1.0.9 to 1.2.0 and verified the matching payload. It rejected changed payload and metadata bytes. The production public key rejected the fixture signature. After persisting paused sequence 11, the client refused the earlier unpaused sequence 10 and remained paused on recheck. No release was uploaded or installed.

Independently reran all 18 updater tests and the complete 182-test Rust library suite. Both passed. The locked Linux release check, updater formatting, fixture syntax and tracked diff whitespace checks passed. This verifies local publishing and client compatibility. A live release, real publisher identity, update rollout renewal and native installation remain unverified.

### Phase 1 local integration and qualification · 2026-12-20

- **Installers (`installer.sh`, `installer.ps1`):** Re-verified all 14 tests in `tests/installerVerification.test.ts` (including PowerShell 7 on Linux via `PWSH_BIN`), confirming mandatory version-bound minisign `.sig` verification across both release-metadata and explicit-tag fallback paths, SHA-256 enforcement, archive/binary validation, macOS codesign/spctl checks with quarantine preserved, Windows Authenticode checks, and uninstall/purge without requiring `minisign`.
- **Release audit job & GPG test hygiene:** Wired `tests/installerVerification.test.ts` alongside `tests/releaseSigning.test.ts` in `.github/workflows/release.yml` (`release-config-audit`), running strictly after Phase 0 config audits and locked `npm ci --ignore-scripts`. Confirmed zero machine-specific tool paths remain in security scripts, tests, or workflows. Hardened `generateDisposableGpgKey` in `tests/releaseSigning.test.ts` with `--no-tty --pinentry-mode loopback` and `allow-loopback-pinentry` to prevent GnuPG 2.4.9 agent crashes under parallel `npm test` execution.
- **Extended publisher-to-client lifecycle:** Extended `tests/fixtures/generate-updater-fixture.mjs` and `src-tauri/src/updater_tests.rs` to verify resuming distribution (sequence 12 after paused sequence 11), stale rejection of sequence 11, expiry rejection after 30 days, expiry renewal (sequence 13), persisted state across simulated restart, and `NIMBLE_MIN_SEQUENCE` continuity (next automated release `1.2.1` generated with raw sequence 12 + `--min-sequence 13` emitting sequence 14, verifying its signed payload, and rejecting downgrade back to `1.2.0`). Documented legacy client migration limits and interrupted manifest/signature upload recovery in `docs/signing.md`.
- **Full local verification counts:** `npm test` 86/86 passed (0 skipped); `npm run build` passed; `npm run audit:release-config` passed (12 files, 0 findings); `test_engine_currency.py` 15/15 passed; `engine-version.py --check` passed (WebKitGTK 2.54.5); `engine-monitor.py --dry-run` passed (0 errors); `actionlint` passed on all workflows; `cargo test --lib` 182/182 passed (including 18/18 `updater::` tests); Linux integration tests 3/3 passed; `cargo check --release --locked` passed; `rustfmt --check` passed on `updater.rs` and `updater_tests.rs`; `git diff --check` clean.
- **Open Phase 1 release gates (require external/native hosts):** Windows & macOS native engine runtime evidence capture, hosted `engine-monitor.yml` run on default branch, provisioning `release-production` signing secrets/variables, real OS code signing/notarization/GPG publication, and clean standard-user native install/update/uninstall testing. Release status remains **NO-GO**.

### Phase 2 process model, sandbox, and OS hardening · 2026-12-20

- **Renderer sandbox & environment lockdown (`src-tauri/src/sandbox.rs`, `main.rs`, `storage.rs`, `private.rs`, `lib.rs`):**
  - Enabled WebKitGTK's bubblewrap/seccomp renderer sandbox (`set_sandbox_enabled(true)`) across all three Linux `WebContext`s: regular persistent (`storage::linux::build_persistent_context`), ephemeral private (`private::create_context`), and default shell (`WebContext::default()`), granting read-only sandbox access solely to the bundled `libnimble_procname.so` extension directory via `add_path_to_sandbox(dir, true)`.
  - Added single-threaded startup hardening (`sandbox::harden_process_environment_at_startup`) in `main.rs` before Tauri/engine init: strips `WEBKIT_DISABLE_SANDBOX_THIS_IS_DANGEROUS`, `WEBKIT_INSPECTOR_SERVER`, and `WEBKIT_INSPECTOR_HTTP_SERVER` and sets `WEBKIT_FORCE_SANDBOX=1` on Linux release builds; strips `WEBKIT_INSPECTOR_*` on macOS release builds; unconditionally overwrites `WEBVIEW2_ADDITIONAL_BROWSER_ARGUMENTS` with Nimble's allowlisted `--site-per-process --renderer-process-limit=<N>` baseline on Windows release builds (blocking local env injection of `--no-sandbox`, `--remote-debugging-port`, `--disable-web-security`, etc.).
- **Multi-process & site isolation:**
  - Removed cross-tab `.related_view(&anchor)` pooling for independent Linux tabs in `lib.rs` so independent tabs always construct directly on `.web_context(&context)`, preserving WebKitGTK's Process Swap on Cross-Site Navigation (PSON) and separate renderer processes across unrelated sites while retaining `.related_view(opener_wv)` strictly for DOM-coupled `window.open` popups and keeping idle memory trim intact.
  - **Recorded site-isolation boundary:** On Linux WebKitGTK 2.54.5, independent tabs and cross-site top-level navigations (PSON) run in separate sandboxed `WebKitWebProcess` instances; cross-origin subframes within the same document remain subject to upstream WebKitGTK's process model. On Windows WebView2, `--site-per-process` is explicitly enforced alongside Chromium's default strict site isolation. On macOS, WKWebView delegates rendering to Apple's out-of-process `com.apple.WebKit.WebContent` XPC services.
- **Privileged shell separation & DevTools lockdown:**
  - Locked DevTools off in release builds on all privileged shell WebViews (`shell-topbar`, `shell-topbar-*`, and `shell-topbar-onboarding`) across Linux, Windows, and macOS via `.devtools(sandbox::shell_devtools_enabled())` while preserving user-invoked Web Inspector on unprivileged `content-*` website tabs (`open_inspector_for_active_tab` continues to reject internal pages).
  - Marked the Electron-only checklist item inapplicable (`N/A — Tauri 2 / Wry native engines; no Electron runtime`); equivalent Tauri 2 controls (`withGlobalTauri: false`, shell-scoped capabilities, strict CSP) and Electron-flag rejection in `audit-release-config.mjs` remain active.
- **OS binary hardening & release config audit:**
  - Linux (`src-tauri/build.rs`): hardened `libnimble_procname.so` with `-fstack-protector-strong`, `-D_FORTIFY_SOURCE=2`, `-Wl,-z,relro,-z,now`, `-Wl,-z,noexecstack`, and explicitly emitted `-Wl,-z,relro,-z,now` and `-Wl,-z,noexecstack` for Linux targets. Verified via `readelf` and `nm` on both `nimble` (`DYN` PIE, `GNU_RELRO`, `BIND_NOW`, `GNU_STACK RW`) and `libnimble_procname.so` (`DYN`, `GNU_RELRO`, `BIND_NOW`, `GNU_STACK RW`, `__stack_chk_fail`).
  - Windows (`src-tauri/build.rs`, `src-tauri/.cargo/config.toml`): explicitly emitted `/DYNAMICBASE`, `/HIGHENTROPYVA`, `/NXCOMPAT`, `/GUARD:CF` and `-C control-flow-guard=yes` for MSVC targets.
  - macOS (`src-tauri/tauri.conf.json`, `src-tauri/Entitlements.plist`): explicitly enabled `"hardenedRuntime": true` and minimal entitlements (`com.apple.security.network.client`, `com.apple.security.device.audio-input`, `com.apple.security.device.camera` only).
  - Extended `scripts/audit-release-config.mjs` and `tests/releaseConfigAudit.test.ts` to also reject `--remote-debugging-pipe`, `WEBKIT_INSPECTOR_SERVER`, `WEBKIT_INSPECTOR_HTTP_SERVER`, and `bundle.macOS.hardenedRuntime: false`.
- **Verification counts:**
  - Live Linux sandbox integration test (`src-tauri/tests/webkit_sandbox_and_isolation.rs`): **1 passed** — verified `is_sandbox_enabled() == true` on regular and ephemeral contexts, two independent tabs executing in 2 distinct `WebKitWebProcess` PIDs with `NoNewPrivs=1`, `Seccomp=2`, distinct isolated mount namespaces and PID namespaces, and `window.__TAURI__`/`window.__TAURI_INTERNALS__` undefined in page JS.
  - Existing Linux GTK/WebKit integration tests (`batch2_link_menu_and_third_window` + `webkit_shields_and_persistence`): **3 passed** (confirming sandboxing preserves Shields content blocking and cookie persistence across restart).
  - Rust unit tests: **185 passed** (3 new `sandbox::` tests); `cargo check --release --locked`: passed; `npm run audit:release-config`: passed (13 files, 0 findings, including `Entitlements.plist`); `npm test`: **86 passed** (0 skipped); `npm run build`: passed; `git diff --check`: clean.
- **Open Phase 2 gates (require Windows/macOS hosts):** Native Windows WebView2 AppContainer/process-token verification, `dumpbin /headers /loadconfig` CFG verification, and native macOS WKWebView XPC / `codesign -dvv` hardened runtime + entitlements verification on built release binaries. Release status remains **NO-GO**.

### Phase 3 web security model · 2026-12-20

- **Scheme & `file://` isolation (`security.rs`, `navigation.rs`, `lib.rs`):**
  - Separated top-level web navigation policy (`is_allowed_top_level_web_navigation`) from subframe policy (`is_allowed_content_subresource_url`), closing a vulnerability where `data:image/svg+xml` matched `image/` and was permitted in top-level navigations and popups. Top-level `data:`, `javascript:`, `vbscript:`, `filesystem:`, `blob:file://`, `blob:null/`, and internal schemes are now blocked across Linux (`connect_decide_policy`) and Windows/macOS (`on_navigation`).
  - Explicitly enforced `set_allow_file_access_from_file_urls(false)` and `set_allow_universal_access_from_file_urls(false)` on Linux content WebViews and restricted Windows/macOS `file://` navigations strictly to explicit user-initiated local tabs (never web-origin links). Added `filesystem:`, `nimble:`, `ipc:`, `asset:` to explicit address-bar scheme rejection in `navigation.rs`.
  - Expanded blocked dangerous OS schemes in `is_allowed_external_app_uri` (`ssh`, `sftp`, `telnet`, `rdp`, `vnc`, `jnlp`, `ms-appinstaller`, `ms-officecmd`, Office URI handlers, `cmd`, `powershell`, etc.), required explicit user intent on Linux external URI handoffs, and added burst rate limiting (`3 / 10s`).
- **Popups & redirects (`security.rs`, `lib.rs`):**
  - Switched popup URL checks to strict `is_allowed_popup_url` (blocking `data:` popups), added per-opener `SlidingWindowRateLimiter` (`3 / 10s`) on both Linux (`connect_create`) and Windows/macOS (`on_new_window`), and gated non-gesture Linux popups to same-origin/OAuth dialogs only.
- **Download safety (`downloads.rs`, `lib.rs`, `src/types.ts`, `src/main.ts`):**
  - Added `sanitize_download_filename` (strips traversal, control chars, and Unicode Bidi/RLO spoofing chars `U+202A..=U+202E` / `U+2066..=U+2069`) and `classify_download_danger` (flags executables, installers, scripts, shortcuts, disk images, browser extensions, and macro documents on `DownloadRecord.is_dangerous` / `danger_reason`).
  - Disabled silent AutoSave for dangerous downloads on Linux (forcing an explicit Save warning dialog), required `confirm_dangerous: true` in `open_download` with a frontend confirmation prompt in `src/main.ts`, stripped Unix execute bits (`& !0o111`) on completed downloads, and added Windows NTFS `:Zone.Identifier` (`ZoneId=3` Mark-of-the-Web) writing with INI-injection sanitization on download completion.
- **Live WPT-aligned verification & policy documentation ([docs/wpt-results.md](wpt-results.md)):**
  - Created `src-tauri/tests/webkit_web_security_wpt.rs` and ran it live on sandboxed WebKitGTK 2.54.5, verifying SOP (cross-origin iframe `SecurityError`, `localStorage`, `file://`), CORS (missing ACAO, matching ACAO, wildcard+credentials rejection, preflight `OPTIONS` allow/deny), CSP (`script-src 'self'` blocking inline/eval, `connect-src 'self'`), cookies (`HttpOnly`, `SameSite=Strict/Lax` cross-site omission, `__Secure-`/`__Host-` rejection, HTTPS-only `Secure` scoping, `NoThirdParty` private mode blocking), top-level `data:`/`file://` blocking, and `target="_blank"` `rel=noopener` default (`window.opener === null`).
- **Verification counts:** Rust unit tests **188 passed** (3 new `security::` & `downloads::` tests); Linux integration tests **5 passed** (`batch2_link_menu_and_third_window` 2, `webkit_shields_and_persistence` 1, `webkit_sandbox_and_isolation` 1, `webkit_web_security_wpt` 1); `cargo check --release --locked` passed; `npm run audit:release-config` passed (13 files, 0 findings); `npm test` **86 passed** (0 skipped); `npm run build` passed; `git diff --check` clean.
- **Open Phase 3 gates:** Live HTTPS→HTTP active/passive mixed-content test fixture, full upstream WPT revision runs on Windows WebView2 and macOS WKWebView, and native Windows NTFS `:Zone.Identifier` ADS verification on a Windows host. Release status remains **NO-GO**.

### Phase 4 TLS and certificates · 2026-12-20

- **Codebase-wide TLS bypass audit (`scripts/audit-release-config.mjs`, `tests/releaseConfigAudit.test.ts`):**
  - Expanded the CI release audit to recursively scan all 39 production Rust source files under `src-tauri/src/` (stripping `#[cfg(test)]` modules and skipping `*_tests.rs`) for `danger_accept_invalid_certs(true)`, `danger_accept_invalid_hostnames(true)`, `disable_verification(true)`, `TLSErrorsPolicy::Ignore`, `allow_tls_certificate_for_host`, custom `impl ServerCertVerifier`, `COREWEBVIEW2_SERVER_CERTIFICATE_ERROR_ACTION_ALWAYS_ALLOW`, and `NSURLSessionAuthChallengeUseCredential`. All 52 audited files passed with 0 findings.
- **Explicit TLS enforcement & no-bypass interstitial (`sandbox.rs`, `navigation.rs`, `lib.rs`):**
  - Explicitly enforced `WebsiteDataManager::set_tls_errors_policy(TLSErrorsPolicy::Fail)` across Linux regular, ephemeral, and shell contexts in `sandbox::configure_linux_web_context`.
  - Confirmed `render_tls_error_html` renders clear wording ("Your connection is not private", exact HTML-escaped URI and system trust errors) with **zero bypass controls** (only "Go Back" and "Try Again") across both tabs and OAuth popups, ensuring HSTS hosts cannot be bypassed with a one-click override.
- **HTTPS-first & HTTP fallback warning (`navigation.rs`, `lib.rs`):**
  - Preserved automatic bare public-domain HTTPS resolution (`example.com` → `https://example.com/`) while keeping loopback (`localhost`, `127.0.0.1`, `[::1]`) local HTTP.
  - Added `is_public_cleartext_http_url`, `upgrade_public_http_to_https`, and `render_http_fallback_warning_html`, wired into Linux `connect_decide_policy` so public cleartext HTTP navigations under HTTPS-First mode pause with an explicit warning interstitial and proceed only after a user-gesture click on "Continue to HTTP Site".
- **Per-engine revocation & Certificate Transparency (CT) capabilities:**
  - **Windows (WebView2 Evergreen / Chromium):** Native Chromium CRLSets/OCSP revocation and mandatory CT enforcement; `--disable-certificate-transparency` is banned by CI audit.
  - **macOS (WKWebView / Security.framework):** Native Apple CT policy and OCSP/Valid revocation checking; zero ATS bypasses (`NSAllowsArbitraryLoads` banned).
  - **Linux (WebKitGTK 4.1 / glib-networking):** System trust store (`p11-kit`/`ca-certificates`) with `TLSErrorsPolicy::Fail` and `gio::TlsCertificateFlags::REVOKED` surfaced when reported. *Upstream limitation documented:* `glib-networking`/WebKitGTK does not enforce mandatory Chromium/Apple-style CT logs or CRLSets out of the box.
  - **Rust HTTP & Updater (`ureq` / `reqwest` + `rustls` 0.23 `ring` + `webpki-roots`):** Strict X.509 chain, expiry, SAN/hostname, and signature validation; zero custom verifier bypasses.
- **Live Linux verification (`src-tauri/tests/webkit_tls_and_hsts.rs`):**
  - Verified live self-signed HTTPS server rejection by both `platform::http_get_bytes` (`ureq`/`rustls`) and sandboxed WebKitGTK 2.54.5 (`UNKNOWN_CA`, `"Certificate Error — Nimble"` interstitial rendered, untrusted body never shown).
  - Verified persisted HSTS store (`<profile_dir>/hsts-storage.sqlite`) survives restart in both `soup::HSTSEnforcerDB` and a freshly restarted `WebContext`'s `WebsiteDataManager` (`WebsiteDataTypes::HSTS_CACHE`).
- **Verification counts:** `npm run audit:release-config` passed (52 files, 0 findings); `npm test` **87 passed** (0 skipped); `npm run build` passed; Rust unit tests **188 passed**; Linux integration tests **6 passed** (`batch2_link_menu_and_third_window` 2, `webkit_shields_and_persistence` 1, `webkit_sandbox_and_isolation` 1, `webkit_web_security_wpt` 1, `webkit_tls_and_hsts` 1); `cargo check --release --locked` passed; `git diff --check` clean.
- **Open Phase 4 gates (require Windows/macOS hosts):** Native Windows WebView2 and macOS WKWebView persisted HSTS across restart and invalid-cert interstitial verification. Release status remains **NO-GO**.

### Phase 5 browser UI spoofing defenses · 2026-12-20

- **Trusted address display & IDN/homograph protection (`src/addressDisplay.ts`, `src/main.ts`, `index.html`, `src/styles.css`):**
  - Implemented `formatTrustedAddressDisplay` and `resolveAuthoritativeWebIdentity` in `src/addressDisplay.ts`: strips `@` userinfo from non-editing display, normalizes all IDNs strictly to ASCII punycode (`xn--...`), strips ASCII control characters and Unicode Bidi/RLO/zero-width characters (`U+202A..U+202E`, `U+2066..U+2069`, `U+200B..U+200F`, `U+061C`, `U+FEFF`), left-truncates deceptive subdomain chains so the registrable host tail + explicit port remain visible, bounds overly long paths, and anchors identity and security indicators to `committedUrl` during provisional/stalled loads so uncommitted HTTPS navigations never display a false "secure" state.
  - Enforced `dir="ltr"` on `#address-input`, `direction: ltr; unicode-bidi: isolate;` in CSS, and `addressInput.scrollLeft = 0` on non-editing renders/blur while seamlessly switching to full sanitized `editText` on focus.
- **Fullscreen, pointer-lock, and popup chrome isolation (`index.html`, `src/styles.css`, `src/main.ts`, `src-tauri/src/lib.rs`):**
  - Added a persistent trusted `#fullscreen-exit-hint` pill showing the committed ASCII origin, `"Press Esc or F11 to exit full screen"`, and a clickable Exit button registered in `syncChromeInput`.
  - Connected WebKitGTK `enter_fullscreen` / `leave_fullscreen` so webpage-initiated HTML5 DOM fullscreen triggers the same trusted exit hint, and gated `PointerLockPermissionRequest` so silent non-fullscreen pointer lock is denied.
  - Hardened `format_popup_origin` and `open_related_popup_window` in `src-tauri/src/lib.rs` to strip userinfo and Bidi/control chars, show ASCII punycode + explicit port + `"Not secure · "` prefix for public HTTP, and append the true origin to popup window titles.
- **Spoofing test set (`tests/spoofing/`):**
  - Created `tests/spoofing/index.html` (interactive fixture pages) and `tests/spoofing/spoofing.test.ts` (wired into `npm test` via `tests/spoofingDefenses.test.ts`).
- **Verification counts:** `tests/spoofing/spoofing.test.ts` **6 passed**; `npm test` **93 passed** (0 skipped); `npm run build` passed; `npm run audit:release-config` passed (52 files, 0 findings); Rust unit tests **189 passed** (including new popup origin spoofing test); Linux integration tests **6 passed**; `cargo check --release --locked` passed; `git diff --check` clean.
- **Open Phase 5 gates (require Windows/macOS hosts):** Interactive native Windows/macOS DOM fullscreen, pointer-lock, and popup visual checks on real OS hosts. Release status remains **NO-GO**.

### Phase 6 permissions and privacy

2026-12-20 · Linux x86_64 · Nimble 1.0.9 working tree · WebKitGTK 2.54.5 · **Release remains on hold.**

**Permission handling**

- [Origin store](../src-tauri/src/site_permissions.rs) uses the scheme, ASCII hostname and effective port. On load, host-only grants return to Ask. Legacy domain blocks survive on the base HTTPS origin unless an exact rule exists. Migration is saved on the next successful write. Reset, range clearing and private rules have regression tests.
- [Native decisions](../src-tauri/src/lib.rs) check the active tab and committed origin. Empty capability lists, missing tabs and unknown requests are denied. The response must belong to the displayed prompt in the focused window. A stale Allow or Block is dismissed. Regular permission changes must save successfully before taking effect. Private permissions stay in the session.
- Linux handles camera, mic, location, notifications and clipboard requests exposed by WebKitGTK. It denies cross-site storage exceptions, which may affect embedded sign-in. Screen sharing still relies on the system picker and DRM negotiation remains enabled. The callback uses the top-level view URI. It does not establish the requester of every subframe.
- [Platform hooks](../src-tauri/src/platform/webview.rs) use the WebView2 request URI and decline unmapped kinds. WKWebView media decisions require the main frame and use the supplied protocol, host and port. Other macOS permissions depend on native controls. Removed blanket clipboard access from remote content builders and Linux content settings. Trusted shell clipboard support remains.
- [Prompt guard](../src/permissionPromptGuard.ts) and [UI](../src/privacyControls.ts) delay Allow and Block for 500 ms, require trusted input, re-arm after focus or visibility changes and check overlays, dialogs, viewport bounds and sampled hit points. The full ASCII origin wraps. Dismiss remains immediate. These checks cannot establish visibility through unrelated OS windows.

**Private mode and network**

- [Private sessions](../src-tauri/src/private.rs) own a unique Linux PDF preview directory created with mode 0700. Missing sessions and creation failures cancel the preview. Normal teardown removes the directory. Forced termination can leave files. User-saved downloads remain.
- [WebKit disk comparison](../src-tauri/tests/webkit_private_mode_disk_diff.rs) used disposable home, profile and XDG paths with a local HTTP fixture. It exercised a persistent cookie, HTTP-cacheable resources, local and session storage, IndexedDB and Cache Storage. It checked readback and marker absence while the context was live and compared files after teardown. The private run produced **zero site-data file changes**. The persistent control changed **16 files** with **14 marker hits** in the final run. Runtime shader and media cache changes are reported separately and included in marker scans. This fixture does not launch the complete shell or inspect the entire OS.
- [Network inventory](network-inventory.md) documents direct origin icon retrieval without Google favicon proxies, blocked native icon redirects, updater destination restrictions, automatic and optional traffic, and two 19-second Linux idle traces. The [README policy](../README.md#privacy-policy) and [in-app page](../index.html) describe regular session cookie storage, fallback vault key, optional requests, downloads and temporary files. No external publication was performed.

**Verification**

| Check | Result |
| --- | --- |
| Frontend build, Tauri debug build with bundled assets, locked release check and whitespace check | Passed |
| Frontend tests with PowerShell 7.7.1 and telemetry disabled | 97 passed, zero skipped |
| Locked Rust library tests | 194 passed |
| Selected Linux integration tests | Eight passed. Two link/menu checks, the settings roundtrip, private disk comparison, sandbox/isolation, Shields/persistence, TLS/HSTS and web security checks. Two unrelated settings tests were filtered out. |
| Release configuration audit | 52 files checked, zero findings |
| Linux workflow | YAML parsed. Added an Xvfb private disk test. Hosted execution remains unverified. |
| Repository-wide Rust format check | Differences remain outside the Phase 6 edits in lib.rs, platform/webview.rs, preferences.rs, shields.rs, tab_drag.rs, tab_preview.rs and webkit_captcha_compat.rs. Resolve before CI sign-off. |

**Open release checks**

1. On each native platform exercise camera, microphone, location, notifications and clipboard with disposable sites, including port changes, embedded frames and unsupported devices. Confirm that cross-origin frames cannot inherit top-level grants. Test revocation, reload, switching tabs, focus loss, obstruction and keyboard input. Confirm denial or a native prompt wherever Nimble has no callback.
2. Compare complete packaged profiles before, during and after closing the last private window. Check history, restore, previews, cache, permissions and downloads. Include crash recovery and separately record DNS, swap and OS crash reporting. Verify private session separation on Windows and macOS.
3. Complete scoped packet captures as described in the inventory. Confirm signed release behavior, publish the policy with the approved artifacts and verify the visible text. Keep earlier signing and platform gates open.

### Phase 7 Local data protection · 2026-12-20

**Summary:** Local Phase 7 implementation and Linux verification are complete. Detailed disposable-profile and live GNOME keyring evidence is recorded in [local-data-protection.md](local-data-protection.md). Release status remains **NO-GO** pending native Windows and macOS verification and earlier release gates.

**Key treatments implemented**

- **OS-backed password vault & recoverable migration (`src-tauri/src/passwords.rs`, `src-tauri/src/lib.rs`):**
  - Removed plaintext `.vault.key` fallback creation for new saves; saving credentials now requires a working OS keyring (`Secret Service` on Linux, Keychain on macOS, Credential Manager on Windows).
  - Hardened legacy `.vault.key` migration to verify the legacy key decrypts the existing vault, write + verify keyring readback without overwriting a conflicting existing keyring key, and only remove `.vault.key` after the replacement is verified.
  - Extracted `apply_save_password_prompt_response` in `lib.rs` so failed `upsert` or `mark_never_save` writes return `Err` and preserve `pending_save_password_prompt` for retry, missing prompts fail closed instead of reporting success, and private windows cannot mutate the regular vault.
- **Encrypted Linux session & persistent cookie stores (`src-tauri/src/storage/cookie_crypto.rs`, `src-tauri/src/storage/cookie_jar.rs`, `src-tauri/src/storage.rs`):**
  - Replaced plaintext `session_cookies.json` and WebKitGTK `cookies.sqlite` persistence with AES-256-GCM encrypted stores (`session_cookies.enc` and `persistent_cookies.enc`, mode `0600`, domain-separated subkeys derived from a separate OS keyring key `cookie-store-master-key`).
  - Added recoverable migration from legacy `session_cookies.json`, `cookies.sqlite`, and Netscape `cookies` text jars with verified encrypted readback before removing legacy files, and fail-closed refusal to overwrite encrypted or legacy stores when the keyring is locked/unavailable or readback fails after `set_key`.
  - Added generation-guarded async cookie snapshots (`COOKIE_SNAPSHOT_GENERATION`) so in-flight async/background snapshots cannot resurrect cookies after clear/delete operations, fail-closed WebKitGTK `fetch_all_cookies_async` and startup restore completeness checks, and error propagation on encrypted cookie deletion/clear and `delete_browsing_data`.
- **Owner-only profile directory & private atomic file writes (`src-tauri/src/profile_security.rs`, `src-tauri/src/platform/paths.rs`, `src-tauri/src/lib.rs`, `src-tauri/src/wallpapers.rs`, and all 10 JSON store modules):**
  - Added `prepare_startup_app_data_dirs` and fail-closed `ensure_private_app_data_layout` enforcing `0700`/`0600` on Unix and protected per-user NTFS DACLs on Windows (`build_windows_private_sddl` / `is_windows_dacl_sddl_private`), rejecting forbidden system/shared/home paths, symlinks/reparse points, and hard links (`nlink > 1`) before creating descendants or modifying unrelated files/ancestors, and skipping redundant chmods on already-private entries.
  - Migrated all 10 Nimble JSON record stores (`preferences`, `session`, `workspaces`, `quick_sites`, `history`, `downloads`, `site_permissions`, `shields`, `pinned_projects`, BetterMarks `state.json`), custom wallpapers/thumbnails/manifest, encrypted cookie files, and Linux `libnimble_procname.so` temp creation to symlink-safe private atomic writes.
- **Credential redaction in browsing records & crash/diagnostic logs (`src-tauri/src/diagnostics.rs`, `src-tauri/src/security.rs`, `src-tauri/src/main.rs`, `src/diagnosticLog.ts`, `tests/diagnosticLogging.test.ts`):**
  - Installed a process-wide redacting panic hook (`install_redacting_panic_hook`) and diagnostic redactor stripping URLs, tokens, cookies, credentials, and user-specific source path prefixes.
  - Redacted URL userinfo, recognized auth/OAuth/signed-URL credential parameters, nested redirects, and URL-like titles before persisting history, sessions, workspaces, downloads, Quick Sites, and BetterMarks records while preserving ordinary search queries, pagination cursors, anchors, and local file paths.
  - Updated `README.md` and in-app Privacy Policy (`index.html`) to match measured behavior for credentials, Linux encrypted cookies, legacy files, and native Windows/macOS engine stores.

**Verification**

| Check | Result |
| --- | --- |
| `cargo test --locked --lib` | **261 passed, 0 failed** |
| Linux integration tests (9 binaries) | **18 passed, 0 failed** (`phase7_profile_and_diagnostics` 7, `settings_functional_e2e` 3, `batch2_link_menu_and_third_window` 2, `webkit_cookie_protection` 1, `webkit_private_mode_disk_diff` 1, `webkit_shields_and_persistence` 1, `webkit_sandbox_and_isolation` 1, `webkit_tls_and_hsts` 1, `webkit_web_security_wpt` 1) |
| Live disposable GNOME keyring suites | **Passed** — unlocked save/restart/delete/migration, disconnected outage preservation, and **locked Secret Service collection** preservation + unlock recovery + zero synthetic plaintext markers on disk for both vault and cookies |
| `npm run audit:release-config` | **Passed** (56 files checked, 0 findings) |
| `npm test` (with PowerShell 7) & `npm run build` | **100 passed, 0 failed, 0 skipped** · Frontend build passed |
| `cargo check --release --locked` & `git diff --check` | **Passed** · 0 new clippy warnings in Phase 7 files |
| Linux CI (`.github/workflows/ci.yml`) | Added `phase7_profile_and_diagnostics`, `webkit_cookie_protection`, `webkit_shields_and_persistence`, and `webkit_private_mode_disk_diff` under `xvfb-run` |

**Open Phase 7 release gates**

- Native Windows verification: DPAPI/Credential Manager vault behavior, Win32 NTFS protected DACL compilation/enforcement (`windows_acl` in `paths.rs`) under a second standard user account, and WebView2 user-data-folder inspection.
- Native macOS verification: Keychain vault behavior (locked/unlocked/restart), `0700`/`0600` profile permissions across accounts, and `WKWebsiteDataStore` inspection.
- OS-managed crash dumps, native engine diagnostics, and clipboard history verification on native hosts.

### Phase 8 Extensions · 2026-12-20

**Summary:** Local Phase 8 implementation and automated verification are complete across both extension boundaries (built-in BetterMarks overlay and Linux native `libnimble_procname.so` WebKitGTK WebExtension). Detailed policy and boundaries are documented in [extensions-security.md](extensions-security.md). Release status remains **NO-GO** pending open native OS, signing, and subsequent-phase release gates.

**Key treatments implemented**

- **Permission model & built-in capability enforcement (`src/extensions/types.ts`, `src/extensions/bettermarks/manifest.ts`, `src/extensions/bridge.ts`, `src/extensions/registry.ts`, `src-tauri/src/extensions/mod.rs`, `src-tauri/src/lib.rs`):**
  - Defined an explicit 8-capability least-privilege permission model (`bookmarks.storage`, `tabs.readWeb`, `tabs.openWeb`, `files.importExport`, `network.favicons`, `network.remoteBackgrounds`, `ui.appearance`, `ui.shortcuts`) enforced in both the frontend RPC bridge (`METHOD_REQUIRED_PERMISSION`) and Rust backend (`ensure_extension_authorized`).
  - Disclosed BetterMarks' scoped permissions and kill-switch status in the Extensions menu (`registry.ts`) and enforced `sandbox="allow-scripts allow-forms allow-same-origin"` plus strict `event.origin`, `event.source`, and RPC envelope validation across `bridge.ts` and `host.ts` (including `bm-close-overlay`).
- **Internal page isolation (`src/extensions/bridge.ts`, `src/extensions/host.ts`, `src-tauri/src/extensions/mod.rs`, `src-tauri/src/lib.rs`):**
  - Blocked internal pages and non-web schemes (`about:*`, `tauri:*`, `nimble:*`, `ipc:*`, `asset:*`, `file:*`, `blob:*`, `data:*`, `javascript:*`, `pageKind !== "web"`, and Nimble's internal loopback fixture origin) across `tabs.getActive`, `tabs.listOpen`, `tabs.openUrls`, `triggerCategorizeCurrentTab`, `triggerBookmarkAllTabs`, and Rust `ext_bettermarks_open_urls`.
- **Extension API hardening (`src-tauri/src/security.rs`, `src-tauri/src/platform/mod.rs`, `src-tauri/src/extensions/bettermarks.rs`, `src-tauri/src/lib.rs`, `src/extensions/bettermarks/fonts.ts`, `src/extensions/bettermarks/logic.ts`, `src/extensions/bettermarks/popup.ts`):**
  - Eliminated SSRF in `ext_bettermarks_import_remote_bg`: enforced HTTPS-only port 443, syntactic + DNS-resolved public-IP validation (`is_public_ip`, blocking loopback, RFC1918, CGNAT, link-local/cloud metadata `169.254.169.254`, ULA, and IPv4-mapped IPv6), and zero HTTP redirects (`http_get_public_https_no_redirects`).
  - Blocked arbitrary third-party CSS injection and CSS breakout in `fonts.ts`, `popup.ts`, and `bettermarks.rs` (restricting custom fonts strictly to `https://fonts.googleapis.com/css2?family=...` and safe alphanumeric/space/hyphen family names; rejecting `data:image/svg+xml`, raw `http(s)://` CSS background URLs, and CSS breakout characters).
  - Bounded `ext_bettermarks_import_json` and `ext_bettermarks_export_json` to 5 MiB with sanitized export filenames, bounded image dimensions (`<= 8192×8192`) against decompression bombs, and bounded persisted state collections (100 categories, 5,000 bookmarks, 50 custom fonts).
- **Linux native WebKitGTK WebExtension anti-sideloading & parser hardening (`src-tauri/src/lib.rs`, `src-tauri/webext/procname.c`, `scripts/audit-release-config.mjs`):**
  - Added `prepare_verified_webext_dir` to verify `0700` ownership, purge any foreign files/symlinks/rogue `.so` libraries from `web-extensions/`, reject symlinks/hard links, verify exact embedded `PROCNAME_WEBEXT_SO` bytes, and fail closed before `set_web_extensions_directory`.
  - Hardened `nimble_decode_nbl1_token` and `nimble_decode_candidate_ufrag` in `procname.c` with explicit length caps (`<= 512` / `<= 4096`) and strict RFC 5245/8445 + base64url ICE credential character validation (blocking CR/LF injection).
  - Expanded `scripts/audit-release-config.mjs` to fail CI on `--load-extension`, `--disable-extensions-except`, or `AreBrowserExtensionsEnabled(true)`.
- **Signed remote extension kill-switch (`src-tauri/src/updater.rs`, `src-tauri/src/updater_tests.rs`, `src-tauri/src/lib.rs`, `src-tauri/capabilities/shell.json`, `src-tauri/build.rs`, `src/extensions/host.ts`):**
  - Added optional `disabledExtensions` to the Ed25519/minisign-authenticated update manifest (`latest.json`), persisted across restarts in `updater-state.json`, broadcast live via `nimble://extensions-killswitch-updated`, and enforced in both the shell UI and Rust commands (with monotonic sequence anti-replay protection).

**Verification**

| Check | Result |
| --- | --- |
| `cargo test --locked --lib` | **265 passed, 0 failed** (includes new SSRF guard, BetterMarks SVG/CSS/font bounds, signed extension kill-switch lifecycle, and Linux `web-extensions` foreign `.so` purge tests) |
| Linux integration tests | **12 passed, 0 failed** (`batch2_link_menu_and_third_window` 2, `phase7_profile_and_diagnostics` 7, `webkit_cookie_protection` 1, `webkit_private_mode_disk_diff` 1, `webkit_sandbox_and_isolation` 1) |
| `npm test` (with PowerShell 7) | **107 passed, 0 failed, 0 skipped** (includes 6 new `extensionSecurity.test.ts` tests + new sideloading check in `releaseConfigAudit.test.ts`) |
| `npm run audit:release-config` | **Passed** (56 files checked, 0 findings) |
| `npm run build` & `cargo check --release --locked` | **Passed** (0 warnings in Phase 8 code) |

**Notes / future gates**

- Third-party extension sideloading is disabled by default; install-time permission prompts and isolated extension WebView/origin architecture are required before any future external extension support is enabled.
- Live end-to-end signed remote kill-switch delivery requires the hosted signed update feed (Phase 1.2/1.3 external gate).

### Phase 9 Internal pages and IPC · 2026-12-20

**Summary:** Local Phase 9 implementation and automated + live Linux WebKitGTK verification are complete. The full IPC inventory and internal-page CSP matrix are documented in [ipc-inventory.md](ipc-inventory.md) and enforced against drift by [tests/ipcSecurity.test.ts](../tests/ipcSecurity.test.ts). Release status remains **NO-GO** pending open native Windows/macOS, signing, and subsequent-phase release gates.

**Key treatments implemented**

- **Internal pages unreachable from web content (`src-tauri/src/security.rs`, `src-tauri/src/lib.rs`, `src-tauri/src/fixture.rs`):**
  - Added `is_reserved_tauri_host`, `is_internal_browser_url`, and `is_web_navigation_to_internal_fixture` blocking `nimble:*`, `tauri:*`, `ipc:*`, `asset:*`, `about:settings`/`about:downloads`/`about:history`/`about:newtab`/`about:legal`, `http(s)://tauri.localhost`, `http(s)://ipc.localhost`, `blob:http://tauri.localhost/...`, and Nimble's internal loopback fixture origin (`http://127.0.0.1:<fixture_port>`) across top-level navigations, `<iframe>` subframes, and `window.open()` popups on Linux (`connect_decide_policy`, `connect_create`, `child_wv.connect_decide_policy`) and Windows/macOS (`on_navigation`, `on_new_window`).
  - Hardened `LoopbackFixtureServer` (`/new-tab`, `/new-tab.js`, `/wallpaper/`) with `X-Frame-Options: DENY`, strict `Content-Security-Policy` (`frame-ancestors 'none'; script-src 'self'`), `X-Content-Type-Options: nosniff`, and `Cross-Origin-Resource-Policy: same-origin`, moving `new-tab.html`'s inline `<script>` to external `/new-tab.js`.
- **Complete IPC inventory & automated drift guard (`docs/ipc-inventory.md`, `tests/ipcSecurity.test.ts`):**
  - Inventoried all **108 Tauri commands**, **4 native WebKitGTK isolated-world script-message handlers** (`nimbleSpell`, `nimbleZoom`, `nimbleAuth`, `nimbleShields`), **2 WebKitUserMessage channels** (`nimble-tab-mem`, `nimble-idle-trim`), **13 Tauri backend events**, and **14 extension `postMessage` RPC methods + 2 control channels**.
  - Added automated CI drift tests verifying 1:1 parity across `lib.rs` `#[tauri::command]`, `generate_handler!`, `build.rs`, `capabilities/shell.json`, and `docs/ipc-inventory.md`, plus 100% Rust caller-webview authentication.
- **Hostile-renderer IPC validation & 100% command caller authentication (`src-tauri/src/ipc_validation.rs`, `src-tauri/src/lib.rs`):**
  - Added `ipc_validation::parse_hostile_auth_ipc` fixing cross-origin credential-prompt spoofing (anchoring `origin`/`url` strictly to browser-process committed tab URL, rejecting mismatched renderer URL claims and background tabs, capping payload at 16 KiB).
  - Added `parse_hostile_spell_ipc` (32 KiB cap, max 256 words/batch, control-char stripping), `parse_hostile_zoom_ipc` (16-byte cap + active-tab verification), and `parse_hostile_shields_ipc` (2 KiB cap + strict `http(s)` URL / ASCII hostname validation).
  - Added Rust caller authentication (`trusted_caller_window` + `require_regular` where appropriate) to the remaining 5 unauthenticated commands (`get_platform_info`, `check_for_update`, `install_update`, `get_uninstall_info`, `uninstall_app`), bringing Rust caller authentication to **108/108 (100%)**, and enforced NUL-free byte bounds (`validate_ipc_text_bound`) on `navigate_address`, `query_address_suggestions`, `copy_plain_text`, and `update_shields_custom_rules`.
- **Strict CSP on all internal pages (`src-tauri/tauri.conf.json`, `src-tauri/src/new-tab.html`, `src-tauri/src/fixture.rs`, `src-tauri/src/navigation.rs`):**
  - Hardened `tauri.conf.json` CSP with explicit `script-src 'self'`, `frame-src 'self'`, `object-src 'none'`, `base-uri 'none'`, `form-action 'none'`, and `frame-ancestors 'none'` (zero `unsafe-eval`, zero inline `<script>` in `index.html`, `onboarding.html`, `popup.html`, or `new-tab.html`).
  - Removed inline `onclick=` attributes from TLS, HTTP-fallback, and navigation-error interstitials in `navigation.rs` and added exact SHA-256 hash-locked `<meta http-equiv="Content-Security-Policy">` directives.

**Verification**

| Check | Result |
| --- | --- |
| Live internal-pages & hostile-renderer WebKitGTK test ([webkit_internal_pages_and_ipc.rs](../src-tauri/tests/webkit_internal_pages_and_ipc.rs)) | **Passed** (blocked `nimble://`, `about:settings`, `http://tauri.localhost/`, and internal fixture across navigation, `<iframe>`, `window.open`, verified zero `__TAURI__`/`webkit.messageHandlers` access, verified fixture headers/CSP, and fuzzed all hostile IPC validators) |
| Linux WebKit integration tests | **5 passed, 0 failed** (`webkit_internal_pages_and_ipc` 1, `batch2_link_menu_and_third_window` 2, `webkit_tls_and_hsts` 1, `webkit_web_security_wpt` 1) |
| `cargo test --locked --lib` | **269 passed, 0 failed** (includes 4 new `ipc_validation::tests` hostile-renderer suites) |
| `npm test` (with PowerShell 7) & `npm run build` | **110 passed, 0 failed, 0 skipped** (includes 3 new IPC drift & CSP tests in `tests/ipcSecurity.test.ts`) · Frontend build passed |
| `npm run audit:release-config` | **Passed** (57 files checked, 0 findings) |
| `cargo check --release --locked` & `git diff --check` | **Passed** (0 warnings in Phase 9 code) |
| Linux CI (`.github/workflows/ci.yml`) | Added `webkit_internal_pages_and_ipc` under `xvfb-run` |

**Open Phase 9 notes / native gates**

- Native Windows WebView2 and macOS WKWebView runtime verification of `on_navigation` / `on_new_window` internal-fixture blocking remains open on native OS hosts.

## Phase 10 supply chain and build

2026-12-20 · Nimble 1.0.9 · Linux x86_64 · base `786af94` plus the shared working tree. See [the runbook](supply-chain.md) for operation and acceptance checks.

**Secret scanning.** The checkout was complete. All advertised branch and tag tips were present locally. Gitleaks 8.30.1 reported 149 commits in its all-ref patch scan. To cover the difference with Git’s count, an independent local object scan included 985 distinct file blobs, all 203 commit objects and 12 annotated tags. Both patch findings and all 12 object matches were versions of the Shift+Escape shortcut in HTML. The source snapshot had the same shortcut and 15 synthetic redaction and vault test matches. No confirmed credentials required rotation. This is a point-in-time scan of reachable Git data and non-ignored source, with no assurance about deleted remote refs, external logs, ignored secrets or binary contents.

A control showed that global Gitleaks path filters could skip an entire file. The checked-in filters use specific rule IDs, paths and exact synthetic values. A different test value in the same file triggered detection. The end-to-end scan passed with the control enabled, including the separate message and tag scans.

**Dependency remediation.** npm audit found zero advisories. cargo-audit 0.23.0 reported three advisories on serde_json 1.0.154 and three yanked Serde packages. Updated serde_json to 1.0.157 for [RUSTSEC-2026-0649](https://rustsec.org/advisories/RUSTSEC-2026-0649.html), [RUSTSEC-2026-0650](https://rustsec.org/advisories/RUSTSEC-2026-0650.html) and [RUSTSEC-2026-0659](https://rustsec.org/advisories/RUSTSEC-2026-0659.html). Updated serde, serde_core and serde_derive to 1.0.230. The rerun reported zero vulnerabilities and zero yanked crates.

Seven unmaintained package versions remain in the lockfile. They cover chrono 0.4.45 via serde_with and two versions each of zbus_names, zvariant and zvariant_derive via zbus, used by Secret Service and Tauri single-instance support. RustSec reported no fixed upgrade. Review target-specific use and upstream replacements during dependency updates. The audit keeps these warnings visible and fails on vulnerabilities, yanked or unsound packages.

**CI and repository changes.** The live repository initially had no protection on main, no rulesets and no production environment. Verified the new ruleset and environment using GitHub’s API. One human had write access. Deletion and force pushes on main are blocked. Production deployment requires owner approval, allows self-review and accepts only `v*` tags, with administrator bypass disabled. Direct pushes remain possible. No signing credentials were added or accessed. The authenticated account response did not establish two-factor status.

The local workflows pin 25 external action uses by SHA. Only the monitor can write issues and only the publisher can write releases and attestations or obtain an OIDC token. Production builds depend on the reusable scanning workflow. A manually supplied unsigned build label is validated and passed as data. The locked npm install disables lifecycle scripts. Rust CI uses locked dependency resolution. Adjusted Rust formatting, an IPC lint annotation, pixel handling and test helpers to satisfy the pinned toolchain.

**Local evidence**

| Check | Result |
| --- | --- |
| Gitleaks, npm audit and cargo-audit | Passed with the seven maintenance warnings above |
| CycloneDX 1.6 inventory | 580 Cargo and 58 npm components. Independent output comparison and official JSON schema validation passed. A synthetic signed release rejected a modified inventory. |
| Rust 1.99.1 | 269 library tests passed. Format, strict all-target Clippy and locked release check passed. The initial parallel release check was terminated during GTK compilation. A single-job retry passed. |
| Selected Linux integrations | 16 passed across nine binaries. WebKit needed a shorter temporary sandbox socket path in the isolated harness. The rerun passed without disabling the sandbox. |
| Node 24.24.0 and npm 11.21.3 | Clean locked install, frontend build, 110 frontend tests with PowerShell, 57-file configuration audit |
| Python and workflow checks | 24 tests passed. actionlint 1.7.12 and whitespace checks passed. |

**Hold release.** The workflows and both revised lockfiles are local. Hosted CI, active Dependabot updates, independent approval, 2FA evidence, production signing, published inventory and attestation verification, and clean-build comparisons are outstanding. Earlier native and privacy gates remain open.

## Phase 11 Testing and verification · 2026-12-20

2026-12-20 · Nimble 1.0.9 · Linux x86_64 · base `786af94` plus the shared working tree. See the [Phase 11 testing runbook](testing-and-verification.md) for language scope, sanitizer coverage, clean-VM procedures, evidence templates, and independent peer-review requirements.

**Code and automation changes**

1. **CI static analysis (CodeQL):** Added [`.github/workflows/codeql.yml`](../.github/workflows/codeql.yml), [`.github/codeql/codeql-config.yml`](../.github/codeql/codeql-config.yml), and [`scripts/check-sarif.py`](../scripts/check-sarif.py). Pins `github/codeql-action/{init,analyze}@536ab0cf61cdc964bbc218ac93b5274e7c297b2c` (`v4.39.7`, bundling `codeql-bundle-v2.27.7`) verified from official publisher release tags, uses `security-extended`, covers `javascript-typescript` (`none`), `rust` (`none`, pinned Rust `1.99.1`), `c-cpp` (`manual` build of `src-tauri/webext/procname.c` with `webkit2gtk-4.1` and `gstreamer-webrtc-1.0` / `-DNIMBLE_HAS_GST_WEBRTC=1`), and `python` (`none`). Runs strictly read-only (`permissions: {}` at root, `contents: read` + `actions: read` in job, `upload: never`), does **not** upload raw SARIF artifacts in public CI, and enforces a strict blocking SARIF gate in `scripts/check-sarif.py` (requires valid `tool.driver.name`, explicit `results` array of objects, valid `invocations` when present with `executionSuccessful: true` and zero `toolExecutionNotifications`/`toolConfigurationNotifications` errors, treats only `status: "accepted"` suppressions as approved while evaluating `rejected`/`underReview`/status-less suppressions by normal severity with SARIF 2.1.0 default inheritance, and emits sanitized aggregate counts only without untrusted messages, raw paths, or workflow commands). Compatible with `tests/test_supply_chain.py`. Bash/PowerShell scripts and Windows/macOS `#[cfg(target_os)]` Rust branches remain outside Linux CodeQL extraction.
2. **Deterministic parser & boundary regression tests (distinct from fuzzing):** Added harmless synthetic schema/boundary suites preserving ordinary valid inputs and testing explicit accept/reject boundaries across URL parsing & IP/scheme policies, custom HTML/CSS/font/filename sanitization, all four renderer IPC channels + extension RPC envelopes, and signed update-manifest parsing in [`src-tauri/src/phase11_parser_tests.rs`](../src-tauri/src/phase11_parser_tests.rs), [`src-tauri/src/updater_tests.rs`](../src-tauri/src/updater_tests.rs), and [`tests/parserContracts.test.ts`](../tests/parserContracts.test.ts). Explicitly documented that these deterministic contracts do not replace coverage-guided fuzzing (`cargo-fuzz`/`libFuzzer`/`AFL++`), which stays open.
3. **Sanitizer automation:** Added [`tests/c/test_procname_sanitizers.c`](../tests/c/test_procname_sanitizers.c), [`scripts/run-sanitizers.sh`](../scripts/run-sanitizers.sh), and [`.github/workflows/sanitizers.yml`](../.github/workflows/sanitizers.yml). Exercises the exact production `src-tauri/webext/procname.c` under GCC ASan+UBSan+LSan (`detect_leaks=1`), shared-library ASan+UBSan build, and separate multi-threaded TSan (`8` threads × `200` iterations), verifying `__asan_init`, `__ubsan_handle_*`, and `__tsan_init` via SIGPIPE-safe temp-file `nm` capture that preserves tool errors. Configures pinned Rust nightly (`nightly-2026-12-20`, verified published on `https://static.rust-lang.org/dist/2026-12-20/channel-rust-nightly.toml` with `rustc 1.103.0-nightly`, `cargo`, `rust-std`, and `rust-src` for `x86_64-unknown-linux-gnu`) in separate CI matrix jobs (`rust-asan` covering `phase11_service_and_ipc_contracts` plus 53 library tests matching `phase11_`, `ipc_validation::`, `security::`, `navigation::`, `updater::`; `rust-tsan` running `-Z build-std` on `phase11_service_and_ipc_contracts`), using `CARGO_INCREMENTAL=0`, `$RUNNER_TEMP`/`$SANITIZER_TMPDIR`, and immediate target-directory cleanup between builds without modifying `Cargo.toml` `[profile.release]`, `build.rs`, or `release.yml`.
4. **Offline loopback service contract tests:** Added [`src-tauri/tests/phase11_service_and_ipc_contracts.rs`](../src-tauri/tests/phase11_service_and_ipc_contracts.rs) and extended [`src-tauri/src/updater_tests.rs`](../src-tauri/src/updater_tests.rs) (and wired into [`.github/workflows/ci.yml`](../.github/workflows/ci.yml)) to test disposable loopback HTTP responses, security headers (`CSP`, `X-Frame-Options: DENY`, `nosniff`, `CORP: same-origin`, `Cache-Control: no-store`), 404/traversal/oversized/error-status rejections, and 6-thread concurrent requests for `LoopbackFixtureServer` and the updater client. Confirmed no sync backend exists in this build. Local loopback contracts do not represent an external ZAP/Burp or live-server assessment.
5. **Clean-VM runbook & independent review scope:** Documented actionable Linux/WebKitGTK, Windows/WebView2, and macOS/WKWebView standard-user clean-VM procedures, evidence template, and independent IPC/updater peer-review scope in [`docs/testing-and-verification.md`](testing-and-verification.md).

**Local verification evidence (2026-12-20, Linux x86_64)**

| Check | Status | Details |
| --- | --- | --- |
| `bash scripts/run-sanitizers.sh c` | **Passed locally** | GCC 16.2.1 ASan+UBSan+LSan harness (`__asan_init` + `__ubsan_handle_` verified), ASan shared `.so` build, and separate multi-threaded TSan harness (`__tsan_init` verified) all passed |
| `bash scripts/run-sanitizers.sh rust` | **Unavailable locally (fails closed)** | Host has stable `rustc 1.99.1` only (system toolchain left untouched); exits non-zero as designed. Official `nightly-2026-12-20` manifest verified available on `static.rust-lang.org`; non-sanitizer Rust ASan filter verified 53/53 pure-Rust tests |
| `CARGO_BUILD_JOBS=1 cargo test --locked --lib` | **Passed locally** | **275 passed, 0 failed** (Phase 10 baseline 269 + 6 new Phase 11 parser/updater/loopback tests) |
| `CARGO_BUILD_JOBS=1 cargo test --locked --test phase11_service_and_ipc_contracts` | **Passed locally** | **2 passed, 0 failed** (browser-hosted loopback headers/routes/rejection + concurrent IPC/fixture suite) |
| `cargo fmt -- --check` & `cargo clippy --locked --all-targets -- -D warnings` | **Passed locally** | 0 formatting diffs, 0 clippy warnings (`CARGO_BUILD_JOBS=1`) |
| `npm test` (`PWSH_BIN=/tmp/nimble-p6-Rhh0Rm/pwsh/pwsh`, `POWERSHELL_TELEMETRY_OPTOUT=1`) | **Passed locally** | **113 passed, 0 failed, 0 skipped** (Phase 10 baseline 110 + 3 new `tests/parserContracts.test.ts` suites) |
| `npm run build` & `npm run audit:release-config` | **Passed locally** | Frontend built cleanly; 57 files audited, 0 findings |
| `python3 -B -m unittest discover -s tests -p 'test_*.py'` | **Passed locally** | **38 passed, 0 failed** (Phase 10 baseline 24 + 14 Phase 11 tests covering SARIF schema/invocations/suppressions/inheritance/log safety, SIGPIPE-safe `require_symbol` large-stream & error regressions, workflow pins, and release isolation) |
| `actionlint` v1.7.12 & script checks (`bash -n`, `py_compile`, `git diff --check`) | **Passed locally** | Official `actionlint_1.7.12_linux_amd64.tar.gz` (verified SHA-256 `8aca8db96f1b94770f1b0d72b6dddcb1ebb8123cb3712530b08cc387b349a3d8` in disposable temp dir, deleted after run) reported **0 findings** across all 6 workflows (`.github/workflows/*.yml`) |

**Status classification & open gates**

- **CI configured, unexecuted on hosted GitHub Actions:** `.github/workflows/codeql.yml`, `.github/workflows/sanitizers.yml` (C and separate Rust nightly `rust-asan`/`rust-tsan` matrix jobs), and updated `.github/workflows/ci.yml`.
- **Unavailable local environments:** Rust nightly (`-Z sanitizer`) toolchain on this resource-constrained host (no local toolchain mutations made) and clean native Linux/Windows/macOS VMs for signed-candidate installation.
- **Pending external/unperformed work:** Coverage-guided fuzzing (`cargo-fuzz`/`libFuzzer`/`AFL++`), hosted CodeQL & Rust sanitizer runs, external web-service assessment against live endpoints where applicable, clean-VM standard-user installs across Linux/Windows/macOS, and independent peer review of IPC and update paths.
- **Release decision:** **NO-GO.** Next milestone after closing applicable open gates is Phase 12 (Release Readiness).

## Phase 12 Release readiness · 2026-12-20

2026-12-20 · Nimble 1.0.9 · Linux x86_64 · base `786af94` plus the shared working tree. See [`SECURITY.md`](../SECURITY.md), the [emergency patch runbook](emergency-patch-runbook.md), and the [beta & Go/No-Go readiness review](release-readiness.md).

**Findings & treatments implemented**

1. **Missing disclosure policy & disabled GitHub repository security controls (P0 / P1).** `SECURITY.md` was absent from the repository root, and read-only GitHub API inspection on 2026-12-20 reported `private-vulnerability-reporting: enabled: false` plus `secret_scanning`, `secret_scanning_push_protection`, and `dependabot_security_updates` all `disabled` on `ItzEvhyx/Nimble-browser`. Authored [`SECURITY.md`](../SECURITY.md) (and linked it from [`README.md`](../README.md)) with active private contact (`subayhvhan@gmail.com`), private advisory intake instructions, supported-versions policy (explicitly marking unsigned legacy `v1.0.9` unsupported), response/remediation SLAs aligned with [`docs/engine-security.md`](engine-security.md) (24–48h acknowledgment, 48h critical containment/patch, 7d standard security release, 90d disclosure window), scope, and safe harbor. Left live GitHub repo settings untouched and documented exact pre-launch activation commands in [`docs/release-readiness.md`](release-readiness.md).
2. **Publisher kill-switch gap & emergency-patch runbook (P0).** Auditing [`scripts/release-signing.mjs`](../scripts/release-signing.mjs) against `src-tauri/src/updater.rs` revealed that `buildUpdaterManifest`, `updateManifestPolicy`, and `verifyReleaseArtifacts` did not support or validate `disabledExtensions`, and `updateManifestPolicy` would silently drop an active `disabledExtensions` list during policy renewals. Added `parseDisabledExtensions` (matching Rust `src-tauri/src/extensions/mod.rs` ID & 64-entry bounds), wired `--disabled-extensions` / `--clear-disabled-extensions` into `build-manifest` and `update-manifest` (preserving existing `disabledExtensions` when omitted), and enforced fail-closed validation in `verify-release`. Wrote [`docs/emergency-patch-runbook.md`](emergency-patch-runbook.md) covering solo-maintainer decision authority, SEV-0/1/2 containment (< 2h pause / extension kill-switch / legacy unsigned release mitigation / key compromise), emergency build/verify/sign/attest release steps with `NIMBLE_MIN_SEQUENCE` continuity, and user notification.
3. **End-to-end emergency-patch dry run (P0).** Added reproducible disposable-key dry-run harness [`scripts/dry-run-emergency-patch.mjs`](../scripts/dry-run-emergency-patch.mjs), Node test suite [`tests/emergencyPatchDryRun.test.ts`](../tests/emergencyPatchDryRun.test.ts), and Rust client test `phase12_emergency_patch_runbook_dry_run_end_to_end` in [`src-tauri/src/updater_tests.rs`](../src-tauri/src/updater_tests.rs). Verified end to end with disposable Ed25519 minisign + GPG keys (destroyed in `finally`): signed baseline `v1.0.9` (`sequence: 20`) -> immediate containment (`sequence: 21`, `paused: true`, `rollout: 0`, `disabledExtensions: ["bettermarks"]`, preserved across renewals, stale `sequence: 20` replay rejected) -> emergency patch `v1.0.10` (simulated lower `run_number: 19` + `--min-sequence 21` -> effective `sequence: 22`, `paused: false`, `rollout: 100`, `disabledExtensions: []`, 638-component CycloneDX SBOM in `SHA256SUMS.txt`, 7 GPG detached signatures, 6 engine evidence files) -> simulated restart -> Rust client accepts `v1.0.10`, verifies payload signature, clears `bettermarks` kill-switch, and rejects post-upgrade downgrade/replay back to `v1.0.9` (`sequence: 21`). Negative controls confirmed SBOM tamper, payload tamper, invalid extension IDs, and sequence regression all fail closed.
4. **Limited beta plan, bug-bounty decision, and final 11-gate Go/No-Go review (P1).** Documented the 2–4 week limited beta plan (15–30 testers across Linux/Windows/macOS, privacy-preserving manual opt-in redacted diagnostics with zero silent telemetry/crash uploads, entry/exit criteria, and live beta-to-beta update check), solo-maintainer coordinated disclosure / post-GA bug-bounty re-evaluation policy, and complete 11-gate Go/No-Go release gate audit in [`docs/release-readiness.md`](release-readiness.md) and [`security-implementation.md`](../security-implementation.md).

**Local evidence**

| Check | Result | Details |
| --- | --- | --- |
| `node scripts/dry-run-emergency-patch.mjs` | **Passed locally** | Baseline `v1.0.9` (seq 20) -> containment (seq 21, paused + `bettermarks` kill-switch) -> patch `v1.0.10` (seq 22 via `NIMBLE_MIN_SEQUENCE`), 638 SBOM components, 7 GPG signatures, 4/4 tamper & rollback controls rejected, disposable keys deleted |
| `cargo test --manifest-path src-tauri/Cargo.toml --locked --lib` | **Passed locally** | **276 passed, 0 failed, 0 ignored** (includes `updater::tests::phase12_emergency_patch_runbook_dry_run_end_to_end`) |
| `cargo fmt -- --check`, `cargo clippy --locked --all-targets -- -D warnings`, `cargo check --release --locked` | **Passed locally** | 0 formatting diffs, 0 clippy warnings, locked release check passed |
| `npm test` (`PWSH_BIN=/tmp/nimble-p6-Rhh0Rm/pwsh/pwsh`, `POWERSHELL_TELEMETRY_OPTOUT=1`) | **Passed locally** | **116 passed, 0 failed, 0 skipped** (includes 3 new `tests/emergencyPatchDryRun.test.ts` suites) |
| `npm run build` & `npm run audit:release-config` | **Passed locally** | Frontend built cleanly; 57 files audited, 0 findings |
| `python3 -B -m unittest discover -s tests -p 'test_*.py'` | **Passed locally** | **38 passed, 0 failed** |
| `bash scripts/check-supply-chain.sh` | **Passed locally** | Gitleaks 0 leaks across git history, working tree (incl. Phase 12 docs/scripts), commit messages, and tags; `npm audit` 0 vulnerabilities; `cargo-audit` 0 vulnerabilities / 0 yanked / 7 known unmaintained warnings |
| `git diff --check` | **Passed locally** | 0 whitespace/conflict issues |

**Release decision — NO-GO.** 5 of 11 Go/No-Go gates pass locally (`Release config audit`, `No TLS bypasses`, `Spoofing test suite`, `IPC inventory & validation`, `Repo history secret scan`). 6 of 11 P0 gates remain open pending: (1) committing/pushing Phases 0–12 (including `SECURITY.md`) to `main` and enabling GitHub Private Vulnerability Reporting, Secret Scanning, Push Protection, and Dependabot Security Updates, (2) green hosted CI runs across all workflows, (3) provisioning production signing credentials in `release-production` and verifying signed releases + attestations, (4) native Windows & macOS runtime/sandbox/TLS/keyring/clean-VM verification, and (5) executing the 2–4 week limited beta on a signed release candidate.
