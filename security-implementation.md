# Security Implementation Plan

Pre-release security plan for the custom browser. Work through the phases in order; each task has a **Done when** line so it can be verified rather than assumed.

**Legend:** `[ ]` not started · `[~]` in progress · `[x]` done
**Priority:** P0 = release blocker · P1 = fix before public launch · P2 = fix soon after launch

> Fill in once: **Engine/base:** `Tauri 2 / Wry — WebKitGTK (Linux), WKWebView (macOS), WebView2 Evergreen (Windows)` · **Target OSes:** `Windows / macOS / Linux` · **Release target date:** `____`

---

## Phase 0: Threat Model and Baseline (do first)

- [x] **P0 Write a one-page threat model.** List assets (user credentials, cookies, history, local files), attackers (malicious website, malicious extension, network attacker, local malware, supply-chain attacker), and trust boundaries (web content ↔ browser UI ↔ OS).
  - **Done when:** `docs/threat-model.md` exists and lists each boundary and what crosses it.
- [x] **P0 Create a release-config audit script** that fails the build if dangerous flags are present (`--no-sandbox`, `--disable-web-security`, `--ignore-certificate-errors`, `nodeIntegration: true`, etc.).
  - **Done when:** CI fails when any banned flag is added to a release config.
- [x] **P1 Set up a security tracking board/labels** (`security`, `release-blocker`) in the issue tracker.

---

## Phase 1: Engine, Updates, and Signing

Resume from [the Neon handoff](security-plan.md). Local implementation and production verification are tracked separately.

### 1.1 Engine currency
- [~] **P0 Pin the exact engine version** and record it in a `ENGINE_VERSION` file or lockfile.
- [x] **P0 Define an upstream patch SLA** (e.g., adopt each stable security release within 7 days; critical/in-the-wild exploit within 48 hours).
- [~] **P1 Automate upstream release monitoring** (RSS/GitHub release watcher, or Chrome Releases blog alert) that opens an issue on each new stable.
  - **Done when:** a new upstream release automatically creates a tracked task.

Evidence is tracked in [ENGINE_VERSION](ENGINE_VERSION) and the [engine policy](docs/engine-security.md). Linux was measured locally. Windows and macOS qualification and a hosted monitor run remain open.

### 1.2 Auto-update
- [~] **P0 Implement an update channel** served over HTTPS only.
- [~] **P0 Sign update manifests and payloads**; verify signatures client-side before applying.
- [x] **P0 Add downgrade protection** (monotonic version check; reject older or replayed manifests).
- [~] **P1 Add staged rollouts and a kill switch** to halt a bad update.
  - **Done when:** a tampered or older update package is rejected in a test run.

The [local updater suite](src-tauri/src/updater_tests.rs) passed all 18 tests. The signed publisher fixture verified package integrity, pause/resume transitions, expiry renewal, simulated restart persistence, `NIMBLE_MIN_SEQUENCE` continuity across releases, and replay/downgrade rejection. Live delivery and native installation remain open.

### 1.3 Code signing and distribution
- [~] **P0 Windows:** Authenticode-sign installer and binaries.
- [~] **P0 macOS:** sign, harden runtime, and notarize.
- [~] **P0 Linux:** sign packages/repos (GPG) and publish checksums.
- [~] **P1 Store signing keys offline or in an HSM/secrets manager**; document who has access.
  - **Done when:** a fresh install on each OS shows no "unknown publisher" warning and checksums match.

Local publisher signing tests (6) and standalone installer verification tests (14, including mandatory version-bound `.sig` enforcement across metadata and explicit-tag fallback paths for `installer.sh` and `installer.ps1`) all passed. Production credentials, hosted workflow execution, and clean native OS installs remain open.

---

## Phase 2: Process Model and Sandbox

- [~] **P0 Verify the renderer sandbox is enabled in release builds** on every OS.
  - **Done when:** an automated check (e.g., `chrome://sandbox`-equivalent or process-token inspection) confirms sandboxed renderers.
- [~] **P0 Confirm multi-process architecture and site isolation are on.**
- [x] **P0 Separate browser UI process from web content**; web content has no direct access to privileged APIs.
- [x] **P0 (Electron only — N/A: Tauri 2 / Wry native engines)** `nodeIntegration: false`, `contextIsolation: true`, `sandbox: true`, minimal preload exposing a narrow API via `contextBridge`, no `remote` module, `webSecurity` left on.
- [x] **P1 Disable or lock down devtools/debug ports** (`--remote-debugging-port`) in release builds.
- [~] **P1 Apply OS hardening** where available (ASLR/DEP, Windows CFG, macOS hardened runtime entitlements kept minimal).

Linux verified locally via [webkit_sandbox_and_isolation.rs](src-tauri/tests/webkit_sandbox_and_isolation.rs) (`is_sandbox_enabled()` on regular & ephemeral contexts, live `/proc` kernel checks confirming `NoNewPrivs=1`, `Seccomp=2`, distinct isolated mount/PID namespaces per independent tab, zero `__TAURI__` exposure) and `readelf`/`nm` on `nimble` and `libnimble_procname.so`. Cross-tab `.related_view` pooling removed; Windows (`--site-per-process`, release env-override lockdown, ASLR/DEP/CFG) and macOS (`hardenedRuntime: true`, minimal [Entitlements.plist](src-tauri/Entitlements.plist)) hardening implemented in code/config. Native Windows/macOS runtime sandbox, site-isolation, and binary verification remain open.

---

## Phase 3: Web Security Model

- [~] **P0 Run the relevant web-platform-tests** (same-origin policy, CORS, CSP, mixed content, cookies) and record failures.
  - **Done when:** results are stored in `docs/wpt-results.md`; any deviation from the upstream engine is explained or fixed.
- [x] **P0 Cookies:** confirm `SameSite`, `Secure`, `HttpOnly`, and `__Host-`/`__Secure-` prefix behavior; decide the third-party cookie policy explicitly.
- [~] **P0 Mixed content blocking** enabled (active content blocked, passive upgraded or warned).
- [x] **P0 Scheme handling review:** test `file://`, `data:`, `blob:`, `javascript:`, `filesystem:`, `about:`, and every custom scheme for origin confusion and navigation abuse.
  - **Done when:** top-level navigation to `data:` and `javascript:` from web content is blocked, and `file://` cannot read arbitrary local paths from web origins.
- [x] **P1 Popup/redirect abuse checks:** popup blocker, `window.open` rate limits, user-gesture requirements, `rel=noopener` defaults.
- [~] **P1 Download safety:** warn on dangerous file types, no auto-open, mark-of-the-web on Windows.

Results, policies, and engine deviations are recorded in [docs/wpt-results.md](docs/wpt-results.md) and verified live on Linux WebKitGTK 2.54.5 via [webkit_web_security_wpt.rs](src-tauri/tests/webkit_web_security_wpt.rs). Live HTTPS mixed-content fixtures, full upstream WPT runs on Windows WebView2 and macOS WKWebView, and native Windows NTFS `:Zone.Identifier` verification remain open.

---

## Phase 4: TLS and Certificates

- [x] **P0 Audit the codebase for certificate-validation bypasses** (`ignoreCertificateErrors`, custom verifiers returning true, debug-only paths).
  - **Done when:** grep/CI check finds none in release code.
- [x] **P0 Invalid-cert interstitial** with clear wording; no one-click bypass on HSTS hosts.
- [~] **P0 HSTS** supported, including a persisted store.
- [x] **P1 HTTPS-first mode** (upgrade typed URLs to HTTPS, warn before HTTP fallback).
- [x] **P2 Revocation/CT checking** configured per engine capabilities.

Verified locally on Linux via [audit-release-config.mjs](scripts/audit-release-config.mjs) (52 files including all 39 production Rust files, 0 TLS bypasses) and live integration test [webkit_tls_and_hsts.rs](src-tauri/tests/webkit_tls_and_hsts.rs) (live self-signed HTTPS rejection in WebKitGTK + `ureq`/`rustls`, no-bypass certificate error interstitial, `TLSErrorsPolicy::Fail`, and persisted `hsts-storage.sqlite` across `WebContext` restart). Native Windows WebView2 and macOS WKWebView persisted HSTS checks remain open.

---

## Phase 5: Browser UI Spoofing Defenses

- [x] **P0 Address bar spoofing tests:** very long URLs, `@` in URLs, whitespace/control characters, RTL override characters, and scroll/truncation tricks; always show the true origin.
- [x] **P0 IDN/homograph handling:** display punycode for mixed-script or confusable domains.
- [x] **P0 Trusted UI isolation:** page content cannot render over or imitate the address bar, security indicator, permission prompts, or dialogs (check fullscreen, popups, pointer lock, JS `alert`).
- [~] **P1 Fullscreen/pointer-lock safeguards:** persistent exit hint; browser chrome cannot be hidden silently.
  - **Done when:** a spoofing test page set (collected in `tests/spoofing/`) passes with no false security indicators.

Implemented in [src/addressDisplay.ts](src/addressDisplay.ts), [src/main.ts](src/main.ts), [index.html](index.html), and [src-tauri/src/lib.rs](src-tauri/src/lib.rs); verified by [tests/spoofing/spoofing.test.ts](tests/spoofing/spoofing.test.ts) (6/6 passed) and [tests/spoofing/index.html](tests/spoofing/index.html) plus Rust popup-origin unit tests. Native Windows/macOS interactive DOM fullscreen and pointer-lock verification remains open.

---

## Phase 6: Permissions and Privacy

[Local implementation and evidence](docs/security-review.md#phase-6-permissions-and-privacy) · [Network inventory](docs/network-inventory.md) · [Privacy policy](README.md#privacy-policy). Local checks passed on Linux. Partial marks retain the native, packaged-build and publication requirements.

- [~] **P0 Per-origin permission prompts** for camera, mic, geolocation, notifications, clipboard read, and MIDI/USB/Bluetooth if supported; no silent grants.
- [~] **P0 Permission UI is not spoofable or clickjackable** (delay input briefly after prompt appears, block when occluded).
- [~] **P0 Private/incognito mode audit:** confirm nothing persists to disk (history, cache, cookies, localStorage/IndexedDB, DNS cache, session restore, thumbnails, crash dumps).
  - **Done when:** a file-system diff before/after a private session shows no site data written.
- [~] **P1 Telemetry review:** inventory all outbound requests the browser makes on its own; make telemetry opt-in or clearly disclosed; strip URLs and identifiers.
  - **Done when:** a network capture of a fresh idle install matches a documented allowlist.
- [~] **P1 Publish a privacy policy** that matches actual behavior.

---

## Phase 7: Local Data Protection

[Baseline, Linux evidence, and release verification matrix](docs/local-data-protection.md) · [Phase 7 review log](docs/security-review.md#phase-7-local-data-protection--2026-12-20). No Nimble account sync service or crash-upload client was identified in the source review. Local implementation and Linux verification (261 unit tests, 18 Linux integration tests, and live unlocked/offline/locked disposable GNOME keyring tests) are complete; native Windows (Credential Manager, Win32 NTFS ACL, WebView2 user data) and macOS (Keychain, `WKWebsiteDataStore`) verification and OS crash-dump checks remain open.

- [~] **P0 Encrypt stored secrets** (saved passwords, cookies if persisted, tokens) using OS facilities: DPAPI (Windows), Keychain (macOS), libsecret/KWallet (Linux).
- [~] **P0 Restrict profile directory permissions** (user-only access).
- [x] **P1 Sync/accounts (not applicable in this build).** If introduced, test authentication, token storage/rotation, rate limiting, and server-side authorization for every endpoint separately; use end-to-end encryption for sensitive sync data where feasible.
- [~] **P1 Crash reports** scrubbed of URLs, cookies, and tokens.
  - **Done when:** opening the profile database/files with a plain text tool reveals no readable credentials.

---

## Phase 8: Extensions (skip if unsupported)

[Extensions security model & distribution policy](docs/extensions-security.md) · [Phase 8 review log](docs/security-review.md#phase-8-extensions--2026-12-20). Nimble ships only first-party compile-time-bundled extensions (`BetterMarks` UI overlay and Linux native `libnimble_procname.so` WebKitGTK WebExtension); third-party extension sideloading is disabled by default and audited in CI.

- [x] **P0 Define the permission model** and show install-time permission prompts. *(Defined explicit 8-capability least-privilege permission model enforced in both `bridge.ts` and Rust `ensure_extension_authorized`, disclosed in the Extensions menu; third-party installation is disabled by default and install-time prompts are gated as a mandatory prerequisite before any future external extension support.)*
- [x] **P0 Block extension access to internal pages and browser UI.** *(Blocked `about:*`, `tauri:*`, `nimble:*`, `file:*`, `data:*`, `javascript:*`, `pageKind !== "web"`, and internal loopback fixture URLs across `tabs.getActive`, `tabs.listOpen`, `tabs.openUrls`, and Rust `ext_bettermarks_open_urls`; sandboxed overlay iframe and verified strict `event.origin`/`event.source` on `postMessage`.)*
- [x] **P1 Review every extension API** for privilege escalation, cross-origin leakage, and unsafe message passing. *(Hardened `ext_bettermarks_import_remote_bg` against SSRF with HTTPS-only public-IP DNS checks & zero redirects; blocked SVG/CSS/font injection in `fonts.ts`, `popup.ts`, and `bettermarks.rs`; capped import/export/image/state bounds; hardened `procname.c` ICE token decoding & purged rogue `.so` files from `web-extensions/`.)*
- [x] **P1 Decide the distribution policy** (store review, sideloading rules, signature verification) and disable unsafe sideloading by default. *(Documented in `docs/extensions-security.md`; unauthorized sideloading flags/APIs blocked by `audit-release-config.mjs` and `prepare_verified_webext_dir`.)*
- [~] **P2 Provide an extension kill-switch** (remote disable list). *(Implemented & unit-tested via signed `latest.json` `disabledExtensions` with monotonic sequence persistence in `updater.rs`, live event broadcast, and Rust/frontend enforcement; live hosted delivery remains tied to Phase 1.2/1.3 release feed provisioning.)*

---

## Phase 9: Internal Pages and IPC

[Complete IPC & internal-pages inventory](docs/ipc-inventory.md) · [Phase 9 review log](docs/security-review.md#phase-9-internal-pages-and-ipc--2026-12-20) · [Automated drift & CSP guard](tests/ipcSecurity.test.ts) · [Live WebKitGTK internal-page & hostile-IPC test](src-tauri/tests/webkit_internal_pages_and_ipc.rs).

- [x] **P0 Internal pages** (e.g., `nimble://settings`) are unreachable from web content: block navigation, `<iframe>`, and `window.open` from web origins.
- [x] **P0 Inventory every IPC channel** between processes in `docs/ipc-inventory.md` (name, direction, privilege level, input schema).
- [x] **P0 Validate all IPC input in the privileged process**; treat the renderer as hostile.
- [x] **P1 Apply a strict CSP to internal pages** and avoid `eval`/inline scripts.
  - **Done when:** a hostile-renderer test (sending malformed/unexpected IPC messages) cannot crash or escalate the privileged process.

---

## Phase 10: Supply Chain and Build

See the [evidence log](docs/security-review.md#phase-10-supply-chain-and-build) and [operating procedure](docs/supply-chain.md).

- [x] **P0 Scan all reachable Git history and current source.** No confirmed credentials in the reviewed results. Rotate immediately if a genuine exposure is found.
- [~] **P0 Scan dependencies in CI.** npm audit, cargo-audit and Gitleaks ran locally. The workflow and Dependabot configuration still need hosted execution. No Python package manifest is present.
- [~] **P0 Pin dependency versions and commit lockfiles.** The exact versions and both tracked lockfiles agree. The changes remain uncommitted with the rest of the security work.
- [~] **P1 Protect CI.** External actions have full commit pins and jobs use restricted permissions. Main blocks deletion and force pushes. Production requires owner approval on version tags. Independent review and maintainer 2FA evidence remain open.
- [~] **P1 Generate an SBOM per release.** Validated a 638-component CycloneDX 1.6 inventory and signed checksum coverage locally. Check the published copy against the release tag.
- [~] **P2 Improve reproducibility and publish provenance.** The inventory is reproducible and the publishing job requests GitHub attestations. Verify them after publication and compare independent clean builds.

---

## Phase 11: Testing and Verification

See the [Phase 11 runbook & clean-VM/peer-review templates](docs/testing-and-verification.md) and [Phase 11 evidence log](docs/security-review.md#phase-11-testing-and-verification--2026-12-20). Local defensive checks passed on Linux x86_64; hosted CI execution, coverage-guided fuzzing, Rust nightly sanitizer runs, fresh-VM installs across all OSes, and independent peer review remain open.

- [~] **P0 Static analysis in CI:** CodeQL and/or Semgrep with a security ruleset. *(Added read-only SHA-pinned [codeql.yml](.github/workflows/codeql.yml) + [codeql-config.yml](.github/codeql/codeql-config.yml) with `security-extended` covering `javascript-typescript`, `rust`, `c-cpp` (`procname.c`), and `python`, with `upload: never`, no public raw SARIF artifact upload, and fail-closed safe-summary SARIF gate [check-sarif.py](scripts/check-sarif.py) (`actionlint` v1.7.12 passed); hosted GitHub Actions execution remains open.)*
- [~] **P1 Fuzzing:** URL parser, any custom HTML/JS/CSS handling, IPC message handlers, update-manifest parser (libFuzzer/AFL++/cargo-fuzz). *(Added isolated deterministic boundary/schema regression tests across all four surfaces in [phase11_parser_tests.rs](src-tauri/src/phase11_parser_tests.rs), [updater_tests.rs](src-tauri/src/updater_tests.rs), and [parserContracts.test.ts](tests/parserContracts.test.ts); continuous coverage-guided fuzzing via `cargo-fuzz`/`libFuzzer`/`AFL++` remains open.)*
- [~] **P1 Sanitizer builds** (ASan/UBSan/TSan) for native code; run the test suite under them. *(Linux C WebExtension `procname.c` passed locally under GCC ASan+UBSan+LSan and separate multi-threaded TSan via [run-sanitizers.sh](scripts/run-sanitizers.sh) with SIGPIPE-safe temp-file `nm` verification; Rust nightly ASan+TSan configured in separate disk-isolated matrix jobs in [sanitizers.yml](.github/workflows/sanitizers.yml) pinned to official `nightly-2026-12-20` + `rust-src` (`actionlint` v1.7.12 passed), but unavailable on local stable `rustc 1.99.1` and unexecuted on hosted CI.)*
- [~] **P1 Web-service testing:** OWASP ZAP/Burp against the update server, sync backend, and any browser-hosted pages. *(Added offline loopback service contract tests for `LoopbackFixtureServer` in [phase11_service_and_ipc_contracts.rs](src-tauri/tests/phase11_service_and_ipc_contracts.rs) and the updater client in [updater_tests.rs](src-tauri/src/updater_tests.rs); no sync backend exists in this build; external ZAP/Burp or live-endpoint assessment remains open.)*
- [ ] **P1 Clean-environment test:** install and run on fresh VMs for each OS as a standard (non-admin) user. *(Reproducible Linux/Windows/macOS standard-user runbook and evidence template documented in [docs/testing-and-verification.md](docs/testing-and-verification.md); fresh-VM execution against signed candidates remains open.)*
- [ ] **P2 Independent review:** external pentest or at least a peer review focused on the IPC and update paths. *(Independent review scope and required sign-off artifacts documented in [docs/testing-and-verification.md](docs/testing-and-verification.md); external/independent execution remains open.)*

---

## Phase 12: Release Readiness

See [`SECURITY.md`](SECURITY.md), the [emergency patch runbook](docs/emergency-patch-runbook.md), the [beta & Go/No-Go readiness review](docs/release-readiness.md), and the [Phase 12 evidence log](docs/security-review.md#phase-12-release-readiness--2026-12-20).

- [~] **P0 Publish `SECURITY.md`** with a disclosure contact (security@ address or private advisory page), supported versions, and response targets. *(Authored at [`SECURITY.md`](SECURITY.md) and linked from [`README.md`](README.md) with active contact `subayhvhan@gmail.com`, supported-version table, 24–48h acknowledgment / 48h critical / 7d standard SLAs, scope, and safe harbor; remains `[~]` until committed/pushed to `main` and GitHub Private Vulnerability Reporting — currently `enabled: false` on live repo — is enabled.)*
- [x] **P0 Write an emergency-patch runbook:** who decides, how to build, sign, and ship within hours, how to notify users.
  - **Done when:** a dry run ships a test patch end to end. *(Documented in [`docs/emergency-patch-runbook.md`](docs/emergency-patch-runbook.md); extended [`scripts/release-signing.mjs`](scripts/release-signing.mjs) with validated `disabledExtensions` kill-switch support and preservation across renewals; verified end to end with disposable Ed25519 minisign + GPG keys via [`scripts/dry-run-emergency-patch.mjs`](scripts/dry-run-emergency-patch.mjs), [`tests/emergencyPatchDryRun.test.ts`](tests/emergencyPatchDryRun.test.ts), and Rust client `phase12_emergency_patch_runbook_dry_run_end_to_end` covering baseline -> containment pause+kill-switch -> `NIMBLE_MIN_SEQUENCE` patch -> 638-component SBOM + GPG + tamper rejection -> restart -> downgrade rejection. Production signing credentials and hosted release execution remain tracked in Phase 1.2/1.3 & Phase 10.)*
- [~] **P1 Run a limited beta** (small cohort, opt-in crash reports) for at least 2-4 weeks before public launch. *(Cohort plan, zero-telemetry opt-in redacted diagnostic submission design, and entry/exit criteria documented in [`docs/release-readiness.md`](docs/release-readiness.md); actual 2–4 week calendar beta has not started yet pending a signed release candidate.)*
- [~] **P1 Consider a bug bounty** or at minimum a private reporting channel with acknowledgment SLAs. *(Evaluated in [`docs/release-readiness.md`](docs/release-readiness.md) with explicit solo-maintainer CVD policy, SLAs, and post-launch re-evaluation criteria; live GitHub Private Vulnerability Reporting activation on `ItzEvhyx/Nimble-browser` remains open.)*
- [x] **P1 Final go/no-go review** (see checklist below). *(Completed 11-gate review in [`docs/release-readiness.md`](docs/release-readiness.md) and logged explicit **NO-GO** verdict below; re-verify once remaining open P0 external/native/signing gates close.)*

---

## Go/No-Go Release Gate

All P0 items must be checked. Confirm before tagging a public release:

- [ ] Engine is at the latest stable security release *(Linux WebKitGTK 2.54.5 verified; Windows WebView2 & macOS WKWebView native captures open)*
- [x] Release config audit passes (no banned flags) *(57 files audited, 0 findings; wired into CI and release workflow)*
- [ ] Sandbox and site isolation verified on all OSes *(Linux verified live; Windows AppContainer/CFG & macOS XPC/Hardened Runtime open)*
- [ ] Updates are signed, HTTPS-only, and downgrade-protected *(Verified locally with disposable keys; live HTTPS production feed & native OS install open)*
- [ ] Binaries are signed/notarized; checksums published *(Workflow & verifiers ready; production signing credentials & hosted publication open)*
- [x] No certificate-validation bypasses in code *(All 39 production Rust sources + configs audited, 0 findings; live Linux TLS rejection & HSTS verified)*
- [x] Spoofing test suite passes *(`tests/spoofing/spoofing.test.ts` 6/6 passed + `tests/spoofing/index.html` + Rust popup-origin tests)*
- [ ] Secrets stored with OS-level encryption *(Linux Secret Service vault & encrypted cookies verified live; Windows Credential Manager/NTFS ACL & macOS Keychain open)*
- [x] IPC inventory complete and inputs validated *(`docs/ipc-inventory.md`, 108/108 caller-webview auth checks, `ipc_validation.rs`, CI drift guard, live WebKitGTK hostile-IPC test)*
- [x] Repo history scanned; no live secrets *(Full reachable Git history & working tree scanned with Gitleaks 8.30.1 + positive control; 0 confirmed secrets)*
- [ ] `SECURITY.md` published; emergency patch runbook tested *(Runbook dry run passed end to end; `SECURITY.md` uncommitted locally & GitHub PVR disabled on live repo)*

---

## Suggested Timeline

| Week | Focus |
|------|-------|
| 1 | Phase 0 (threat model, config audit), start Phase 1 (engine pinning, signing) |
| 2 | Finish Phase 1 (update pipeline), Phase 2 (sandbox/process) |
| 3 | Phases 3-4 (web model, TLS) |
| 4 | Phases 5-6 (UI spoofing, permissions/privacy) |
| 5 | Phases 7-9 (local data, extensions, IPC) |
| 6 | Phases 10-11 (supply chain, testing/fuzzing) |
| 7 | Phase 12: beta launch, runbook dry run |
| 8+ | Beta feedback, fixes, go/no-go, public release |

Adjust the pace to your team size; a solo developer should expect roughly double these durations and should prioritize P0 items first.

---

## Notes and Decisions Log

| Date | Decision | Reason |
|------|----------|--------|
| 2026-12-20 | **NO-GO** (Phases 0–12 local hardening complete; public release held) | 5 of 11 Go/No-Go gates pass locally; 6 P0 gates remain open pending: (1) committing/pushing Phases 0–12 including `SECURITY.md` and enabling GitHub Private Vulnerability Reporting / Secret Scanning / Push Protection / Dependabot Security Updates, (2) green hosted CI runs (`ci.yml`, `supply-chain.yml`, `codeql.yml`, `sanitizers.yml`, `engine-monitor.yml`), (3) provisioning production signing credentials in `release-production` (Tauri updater key, Windows Authenticode, Apple Developer ID + Notary, Linux GPG subkey) and verifying published release/attestations, (4) native Windows and macOS verification (engine runtimes, sandbox/site isolation, persisted HSTS, Credential Manager/Keychain/NTFS ACL, clean standard-user VM installs), and (5) completing the 2–4 week limited beta on a signed release candidate. See [`docs/release-readiness.md`](docs/release-readiness.md). |
