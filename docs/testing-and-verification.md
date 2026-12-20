# Nimble Browser Testing and Verification Runbook (Phase 11)

This runbook documents Nimble Browser's Phase 11 automated static analysis, deterministic parser/boundary regression suites, sanitizer harnesses, offline service contract tests, clean-VM standard-user qualification procedures, and independent peer-review scope.

**Release status:** **NO-GO.** Local checks establish code-level defensive behavior on Linux x86_64 only. Hosted CI runs, continuous coverage-guided fuzzing, Rust nightly sanitizer CI runs, clean native VM installs across Linux/Windows/macOS, and independent peer review remain **open**.

---

## 1. CI Static Analysis (CodeQL)

Configured in [`.github/workflows/codeql.yml`](../.github/workflows/codeql.yml) with [`.github/codeql/codeql-config.yml`](../.github/codeql/codeql-config.yml) and [`scripts/check-sarif.py`](../scripts/check-sarif.py).

- **Action & bundle pin:** `github/codeql-action/{init,analyze}@536ab0cf61cdc964bbc218ac93b5274e7c297b2c` (`v4.39.7`, bundling `codeql-bundle-v2.27.7` / CodeQL CLI `2.27.7`).
- **Query suite:** Standard GitHub `security-extended`.
- **Permissions, public-repo log safety & SARIF gate:** Workflow root is `permissions: {}`; job permissions are strictly read-only (`contents: read`, `actions: read`). `github/codeql-action/analyze` runs with `upload: never` and writes SARIF 2.1.0 files to `sarif-results/` on the ephemeral runner only. Because this is a **public repository**, raw SARIF artifacts are **not** uploaded via `actions/upload-artifact` and untrusted finding messages, raw file paths, and workflow commands (`::...`) are never printed to public CI logs. Instead, `python3 scripts/check-sarif.py sarif-results` prints sanitized aggregate rule/level/severity counts only and enforces a fail-closed gate:
  - **Structural & execution checks (exit `2`):** Requires SARIF `2.1.0`, non-empty `runs`, a valid `tool.driver.name`, an explicit `results` array of JSON objects, valid `invocations` when present (`executionSuccessful: true`, `exitCode == 0` when present, and zero `error`-level `toolExecutionNotifications` or `toolConfigurationNotifications`), and valid suppression/severity fields. Legitimate zero-result CodeQL reports (`results: []`) pass.
  - **Severity & suppression checks (exit `1`):** Resolves `result.level` with SARIF 2.1.0 inheritance (`result.level` → `rule.defaultConfiguration.level` → `"warning"`) and `security-severity` (`result.properties` → `rule.properties`), resolving rules by `ruleId`, `rule.id`, or `ruleIndex`. Only explicitly approved suppressions (`status: "accepted"` with valid `kind: "inSource" | "external"`) suppress a finding; `rejected`, `underReview`, or status-less suppressions remain unsuppressed and block according to normal severity (`error`, `warning`, or `security-severity >= 4.0`). No PR receives secrets or `write` permissions.

### Local Private Reproduction & Triage

When CI reports a blocking rule ID in the safe summary, reproduce and inspect full SARIF details **locally in a private directory outside the repository** (never paste raw SARIF or exploit details into public issues or CI logs):

```bash
PRIVATE_SARIF_DIR="$(mktemp -d)"
chmod 700 "$PRIVATE_SARIF_DIR"
# Run CodeQL CLI locally for the failing language (example: python or javascript-typescript):
codeql database create "$PRIVATE_SARIF_DIR/db" --language=python --source-root=.
codeql database analyze "$PRIVATE_SARIF_DIR/db" \
  codeql/python-queries:codeql-suites/python-security-extended.qls \
  --format=sarif-latest --output="$PRIVATE_SARIF_DIR/python.sarif"
# Verify with the same CI gate and inspect full locations/messages locally only:
python3 scripts/check-sarif.py "$PRIVATE_SARIF_DIR"
jq '.runs[].results[] | {ruleId, level, message: .message.text, locations}' "$PRIVATE_SARIF_DIR/python.sarif"
rm -rf -- "$PRIVATE_SARIF_DIR"
```

### Exact Language Coverage & Exclusions

| Language | CodeQL Identifier | Build Mode | Covered Scope | Known Exclusions / Notes |
| --- | --- | --- | --- | --- |
| TypeScript / JavaScript | `javascript-typescript` | `none` | `src/**/*.ts`, `scripts/**/*.mjs`, `tests/**/*.ts` | `dist/`, `node_modules/`, `tests/fixtures/`, `tests/spoofing/` excluded via `paths-ignore` |
| Rust | `rust` | `none` | `src-tauri/src/**/*.rs`, `src-tauri/build.rs` | Runs on `ubuntu-24.04` with pinned Rust `1.99.1`; Windows/macOS `#[cfg(target_os = ...)]` branches are not fully compiled on Linux |
| Linux C WebExtension | `c-cpp` | `manual` | `src-tauri/webext/procname.c` (compiled with `webkit2gtk-4.1` and `gstreamer-webrtc-1.0` headers, `-DNIMBLE_HAS_GST_WEBRTC=1`) | Covers full Linux extension including WebRTC ICE token decoding |
| Python | `python` | `none` | `scripts/*.py` (`engine-version.py`, `engine-monitor.py`, `release-sbom.py`, `smoke-release-window.py`, `check-sarif.py`) | No third-party Python packages exist in the repository |
| Shell / PowerShell | *Not covered by CodeQL* | N/A | `installer.sh`, `scripts/*.sh`, `installer.ps1`, `scripts/windows-authenticode.ps1` | Covered instead by `bash -n`, PowerShell parser CI check, `scripts/audit-release-config.mjs`, and `tests/installerVerification.test.ts` |

**Gate status:** Configured and unit-tested locally (`tests/test_phase11_verification.py`); **hosted GitHub Actions execution remains open** until pushed to the repository.

---

## 2. Deterministic Parser & Boundary Regression Tests vs. Fuzzing

Phase 11 adds deterministic functional/property regression tests using harmless synthetic fixtures across all four requested parser surfaces:

| Surface | Test Files | Verified Properties |
| --- | --- | --- |
| URL handling | [`src-tauri/src/phase11_parser_tests.rs`](../src-tauri/src/phase11_parser_tests.rs), [`tests/parserContracts.test.ts`](../tests/parserContracts.test.ts) | Ordinary valid URLs, loopback/IPv6/port preservation, scheme allow/reject matrix, public vs non-public IPv4/IPv6 boundaries (RFC1918/CGNAT/link-local/ULA/mapped IPv6), IDN punycode, host/path truncation boundaries, credential-stripping persistence |
| Custom HTML/JS/CSS & filenames | [`src-tauri/src/phase11_parser_tests.rs`](../src-tauri/src/phase11_parser_tests.rs), [`tests/parserContracts.test.ts`](../tests/parserContracts.test.ts) | Interstitial HTML entity escaping, hash-locked CSP, zero `onclick=`/bypass buttons, Google Fonts CSS2 URL exact `512`-char and family `64`-char boundaries, BetterMarks SVG/CSS-delimiter rejection & `100`-category cap, Bidi/traversal download filename sanitization |
| IPC validation | [`src-tauri/src/phase11_parser_tests.rs`](../src-tauri/src/phase11_parser_tests.rs), [`src-tauri/tests/phase11_service_and_ipc_contracts.rs`](../src-tauri/tests/phase11_service_and_ipc_contracts.rs), [`tests/parserContracts.test.ts`](../tests/parserContracts.test.ts) | Exact byte/char/batch boundaries for `nimbleSpell`, `nimbleZoom`, `nimbleAuth`, `nimbleShields`, `validate_ipc_text_bound`, and extension RPC envelopes (`requestId <= 128`, `method <= 80`) |
| Update-manifest parsing | [`src-tauri/src/updater_tests.rs`](../src-tauri/src/updater_tests.rs) | Malformed JSON/UTF-8, wrong JSON root types, exact `expires` boundary (`now >= expires`), `sequence` (`0` vs `1..=u64::MAX`), `rollout` (`0..=100` vs `101`) across buckets, invalid target keys/`pub_date`/`disabledExtensions`, exact `MAX_MANIFEST_BYTES` (256 KiB) & `MAX_SIGNATURE_BYTES` (16 KiB) |

> [!IMPORTANT]
> **Distinction from fuzzing:** Deterministic boundary and schema regression tests verify documented behavior on known edge cases, but they do **not** replace coverage-guided fuzzing (`cargo-fuzz` / `libFuzzer` / `AFL++`) with persistent corpora and extended crash-finding campaigns. The Phase 11 **fuzzing** gate therefore remains explicitly **open** (`[~]` / pending dedicated fuzzing).

---

## 3. Sanitizer Builds & Test Automation

Automated via [`scripts/run-sanitizers.sh`](../scripts/run-sanitizers.sh), [`tests/c/test_procname_sanitizers.c`](../tests/c/test_procname_sanitizers.c), and [`.github/workflows/sanitizers.yml`](../.github/workflows/sanitizers.yml).

### Coverage, Instrumentation Verification, and Exclusions

| Target | Sanitizers | Instrumentation Verified | Local Execution (Linux host) | CI Execution (`.github/workflows/sanitizers.yml`) | Exclusions & Limits |
| --- | --- | --- | --- | --- | --- |
| Linux C WebExtension (`src-tauri/webext/procname.c`) | ASan + UBSan + LSan (`-fsanitize=address,undefined -fno-sanitize-recover=all`, `detect_leaks=1`) | `nm` (temp-file capture, SIGPIPE-safe) requires `__asan_init` and `__ubsan_handle_` | **Executed & Passed** (standalone harness + shared `.so` compile) | Configured (`c-webext-sanitizers`), **unexecuted on hosted CI** | Exercises `nimble_decode_nbl1_token`, `nimble_decode_candidate_ufrag`, `nimble_read_proc_kb_field`, `nimble_on_send_request` (mock callbacks), and `nimble_wrapped_*` hooks; live WebKitGTK/GStreamer runtime integration is covered separately without ASan preloading |
| Linux C WebExtension (`src-tauri/webext/procname.c`) | ThreadSanitizer (`-fsanitize=thread`) | `nm` (temp-file capture, SIGPIPE-safe) requires `__tsan_init` | **Executed & Passed** (8 threads × 200 concurrent iterations over `nimble_ice_hook_mutex` & atomic counters) | Configured (`c-webext-sanitizers`), **unexecuted on hosted CI** | Separate binary from ASan/UBSan (incompatible runtimes) |
| Rust native code (`phase11_service_and_ipc_contracts`, plus 53 library tests matching `phase11_`, `ipc_validation::`, `security::`, `navigation::`, `updater::`) | Rust ASan (`-Z sanitizer=address`) | `nm` (temp-file capture, SIGPIPE-safe) requires `__asan_init` on both integration and library test binaries | **Unavailable locally** (host has stable `rustc 1.99.1` only; script fails closed with explicit error; non-sanitizer filter verified 53/53 pure-Rust tests) | Configured (`rust-sanitizers` matrix `rust-asan`, pinned `nightly-2026-12-20` verified available on `static.rust-lang.org`), **unexecuted on hosted CI** | Runs with `ASAN_OPTIONS=detect_leaks=0` because transitively linked system GTK/GLib/OpenSSL libraries are uninstrumented; deletes `target-asan` immediately after completion |
| Rust native code (`phase11_service_and_ipc_contracts`) | Rust TSan (`-Z sanitizer=thread -Z build-std`) | `nm` (temp-file capture, SIGPIPE-safe) requires `__tsan_init` | **Unavailable locally** (requires nightly + `rust-src`) | Configured (`rust-sanitizers` matrix `rust-tsan`, pinned `nightly-2026-12-20` + `rust-src`), **unexecuted on hosted CI** | Exercises concurrent loopback HTTP fixture & validator threads; runs in its own matrix runner and deletes `target-tsan` immediately after completion; GTK/WebKit UI tests are excluded from TSan |
| Release profile & signing | *Isolated* | N/A | Verified isolated (`tests/test_phase11_verification.py`) | Verified isolated | `src-tauri/Cargo.toml` `[profile.release]`, `src-tauri/build.rs`, and `.github/workflows/release.yml` never enable sanitizers or disable hardening flags |

### Local Commands

```bash
# Run C ASan+UBSan+LSan and TSan suites locally (requires gcc, webkit2gtk-4.1, gstreamer-webrtc-1.0)
bash scripts/run-sanitizers.sh c

# Run Rust ASan or TSan individually (or `rust` sequentially with immediate target cleanup between phases).
# Set SANITIZER_TMPDIR to a disk-backed directory if /tmp is a small tmpfs.
SANITIZER_TMPDIR=/var/tmp RUST_SANITIZER_TOOLCHAIN=nightly-2026-12-20 bash scripts/run-sanitizers.sh rust-asan
SANITIZER_TMPDIR=/var/tmp RUST_SANITIZER_TOOLCHAIN=nightly-2026-12-20 bash scripts/run-sanitizers.sh rust-tsan
```

---

## 4. Offline Loopback Service Contract Tests vs. Web-Service Assessment

- **Browser-hosted pages (`LoopbackFixtureServer`):** [`src-tauri/tests/phase11_service_and_ipc_contracts.rs`](../src-tauri/tests/phase11_service_and_ipc_contracts.rs) starts an ephemeral `127.0.0.1:0` server and verifies `/new-tab`, `/new-tab.js`, `/`, `/wallpaper/0`, `/wallpaper/999999` (404), non-numeric traversal path rejection, `/download-small`, `/download-pdf`, security headers (`Content-Security-Policy`, `X-Frame-Options: DENY`, `X-Content-Type-Options: nosniff`, `Cross-Origin-Resource-Policy: same-origin`, `Cache-Control: no-store`), internal-origin web-blocking, and 6-thread concurrent requests.
- **Updater client HTTP contract:** [`src-tauri/src/updater_tests.rs`](../src-tauri/src/updater_tests.rs) (`phase11_offline_loopback_updater_service_contract_headers_and_rejection` plus existing HTTPS/redirect/signature tests) verifies exact `MAX_MANIFEST_BYTES` (256 KiB) and `MAX_SIGNATURE_BYTES` (16 KiB) limits, HTTP `204`/`404`/`500`/empty-body rejection, HTTPS-only enforcement, allowed redirect hosts, and fixed non-identifying request headers (`User-Agent: Nimble-Updater`, `Accept`, `Cache-Control: no-cache`).
- **Sync backend:** **Not applicable** — Nimble Browser ships **no account or sync backend** in this build (confirmed in Phase 7 and [`docs/network-inventory.md`](network-inventory.md)).
- **Assessment boundary:** These offline loopback fixtures test local client/server contracts only. They do **not** represent an external OWASP ZAP/Burp assessment or live server test against GitHub Releases or any future hosted service.

---

## 5. Clean-VM Standard-User Install & Run Procedure

Execute on **fresh OS VMs** logged in as a **standard (non-root / non-admin) user** against the exact signed release candidate artifacts. Reuse existing helpers (`scripts/engine-version.py`, `scripts/smoke-release-window.py`, `scripts/windows-authenticode.ps1`). Never test against personal profiles, personal keyrings, or unsigned dev artifacts when closing release gates.

### 5.1 Linux (WebKitGTK — x86_64 & arm64)

1. **Pre-install signature & checksum verification (standard user):**
   ```bash
   gpg --import nimble-release-pubkey.asc
   gpg --verify SHA256SUMS.txt.asc SHA256SUMS.txt
   sha256sum -c --ignore-missing SHA256SUMS.txt
   gpg --verify Nimble-Linux-x64.deb.asc Nimble-Linux-x64.deb
   ```
2. **Standard-user installation:** Install via `installer.sh` into user-local prefix (no `sudo` required for user install) or install the verified `.deb` as a separate admin step and run solely as the standard user.
3. **Engine runtime capture:**
   ```bash
   python3 scripts/engine-version.py --check --output engine-linux-clean-vm.json
   ```
4. **Isolated smoke, sandbox & profile checks:**
   - Launch with an isolated profile (`NIMBLE_PROFILE_DIR="$(mktemp -d)" nimble`) or clean standard-user home.
   - Confirm main window loads a local HTTP fixture, an HTTPS site, and rejects an untrusted self-signed HTTPS cert with no bypass control.
   - Verify profile directory permissions (`stat -c '%a' "$NIMBLE_PROFILE_DIR"` -> `700`) and file permissions (`600`).
   - Inspect live `WebKitWebProcess` children: `grep -E '^(Name|NoNewPrivs|Seccomp):' /proc/<pid>/status` -> `NoNewPrivs: 1`, `Seccomp: 2`.
   - Open a Private window, visit a local test page setting cookies/storage, close Private window, confirm zero site-data persistence.
   - Exercise updater check against signed manifest (verify upgrade or up-to-date status) and clean uninstall.

### 5.2 Windows (WebView2 Evergreen — x86_64)

1. **Pre-install signature & checksum verification (standard user PowerShell):**
   ```powershell
   Get-FileHash Nimble-Setup-x64.exe -Algorithm SHA256
   powershell -NoProfile -ExecutionPolicy Bypass -File scripts/windows-authenticode.ps1 -Mode verify -TargetPath .\Nimble-Setup-x64.exe
   ```
2. **Standard-user install:** Run `Nimble-Setup-x64.exe` (or `installer.ps1`) as a **non-admin standard user**. Confirm no SmartScreen "Unknown publisher" warning and no unexpected UAC elevation prompt for per-user installation. Verify installed `nimble.exe` also passes `windows-authenticode.ps1 -Mode verify`.
3. **Engine & native window smoke checks:**
   ```powershell
   python scripts/engine-version.py --check --output engine-windows-clean-vm.json
   python scripts/smoke-release-window.py "$env:LOCALAPPDATA\Nimble\nimble.exe"
   ```
4. **Security controls verification:**
   - Confirm profile directory NTFS ACL restricts access to the current user (no `Users` or `Everyone` read ACE via `icacls`).
   - Confirm WebView2 renderer runs in AppContainer sandbox (Process Explorer / `Get-Process` integrity level `AppContainer`) and `dumpbin /headers /loadconfig nimble.exe` shows ASLR (`DYNAMICBASE`, `HIGHENTROPYVA`), DEP (`NXCOMPAT`), and `GUARD_CF`.
   - Confirm downloads receive NTFS `:Zone.Identifier` (`Get-Content <file> -Stream Zone.Identifier` -> `ZoneId=3`).
   - Confirm password save uses Windows Credential Manager (no plaintext credentials in profile files), private window leaves no site data, and clean uninstall completes.

### 5.3 macOS (WKWebView — arm64, x86_64, universal)

1. **Download with quarantine preserved (standard user):** Download `.dmg` via a browser so `com.apple.quarantine` is present. Do **not** run `xattr -cr`.
2. **Signature, notarization & Gatekeeper verification:**
   ```bash
   shasum -a 256 -c --ignore-missing SHA256SUMS.txt
   spctl -a -vv -t open --context context:primary-signature Nimble-macOS.dmg
   xcrun stapler validate Nimble-macOS.dmg
   ```
   Copy `Nimble.app` to `~/Applications/` (standard user, non-admin), then verify:
   ```bash
   codesign --verify --deep --strict --verbose=2 ~/Applications/Nimble.app
   codesign -dvv ~/Applications/Nimble.app
   codesign -d --entitlements :- ~/Applications/Nimble.app
   spctl -a -vv -t exec ~/Applications/Nimble.app
   xcrun stapler validate ~/Applications/Nimble.app
   ```
3. **Engine & native window smoke checks:**
   ```bash
   python3 scripts/engine-version.py --check --output engine-macos-clean-vm.json
   python3 scripts/smoke-release-window.py ~/Applications/Nimble.app/Contents/MacOS/nimble
   ```
4. **Security controls verification:**
   - Confirm Hardened Runtime (`flags=...runtime`) and minimal entitlements only (`network.client`, `audio-input`, `camera`).
   - Confirm `com.apple.WebKit.WebContent` XPC processes run sandboxed, profile permissions are `0700`/`0600`, saved passwords reside in macOS Keychain, private window leaves no `WKWebsiteDataStore` artifacts, and clean uninstall works.

### 5.4 Clean-VM Evidence Record Template

Copy and complete one row per target before closing the Phase 11 clean-environment gate:

| Target OS / Arch | VM Image & Standard User | Candidate Tag & SHA | Engine Runtime (`engine-version.py`) | Signature / Gatekeeper / SmartScreen | Smoke & Window Check | Profile ACL / Sandbox / Keyring | Update / Restart / Uninstall | Reviewer & Date | Result |
| --- | --- | --- | --- | --- | --- | --- | --- | --- | --- |
| Linux x86_64 (WebKitGTK) | _TBD_ | _TBD_ | _TBD_ | _TBD_ | _TBD_ | _TBD_ | _TBD_ | _TBD_ | **OPEN** |
| Linux arm64 (WebKitGTK) | _TBD_ | _TBD_ | _TBD_ | _TBD_ | _TBD_ | _TBD_ | _TBD_ | _TBD_ | **OPEN** |
| Windows x86_64 (WebView2) | _TBD_ | _TBD_ | _TBD_ | _TBD_ | _TBD_ | _TBD_ | _TBD_ | _TBD_ | **OPEN** |
| macOS arm64 (WKWebView) | _TBD_ | _TBD_ | _TBD_ | _TBD_ | _TBD_ | _TBD_ | _TBD_ | _TBD_ | **OPEN** |
| macOS x86_64 (WKWebView) | _TBD_ | _TBD_ | _TBD_ | _TBD_ | _TBD_ | _TBD_ | _TBD_ | _TBD_ | **OPEN** |

---

## 6. Independent Peer Review Scope & Required Evidence (IPC & Update Paths)

An independent reviewer (someone who did **not** author the Phase 1–11 hardening changes) or external security assessor must review the highest-privilege trust boundaries before closing the Phase 11 P2 gate. Self-review by the author or AI assistant does **not** close this gate.

### Required Review Scope

1. **IPC & Internal-Page Trust Boundaries:**
   - Complete inventory and drift checks: [`docs/ipc-inventory.md`](ipc-inventory.md), [`tests/ipcSecurity.test.ts`](../tests/ipcSecurity.test.ts), [`src-tauri/capabilities/shell.json`](../src-tauri/capabilities/shell.json), [`src-tauri/build.rs`](../src-tauri/build.rs).
   - Caller webview authentication and privilege enforcement across all 108 Tauri commands in [`src-tauri/src/lib.rs`](../src-tauri/src/lib.rs) (`trusted_caller_window`, `require_regular`, `ensure_extension_authorized`, `can_access_document`).
   - Hostile-renderer validation for all 4 isolated-world channels (`nimbleSpell`, `nimbleZoom`, `nimbleAuth`, `nimbleShields`) in [`src-tauri/src/ipc_validation.rs`](../src-tauri/src/ipc_validation.rs).
   - Native Linux C extension (`WebKitUserMessage` & WebRTC hooks) in [`src-tauri/webext/procname.c`](../src-tauri/webext/procname.c) and verified directory loading (`prepare_verified_webext_dir`).
   - Extension `postMessage` bridge in [`src/extensions/bridge.ts`](../src/extensions/bridge.ts) / [`src/extensions/host.ts`](../src/extensions/host.ts) and internal-page isolation (`is_internal_browser_url`, `LoopbackFixtureServer` CSP/framing).
2. **Update, Installer, and Signing Paths:**
   - In-app updater client in [`src-tauri/src/updater.rs`](../src-tauri/src/updater.rs): pre-parse byte authentication, `requireSignedVersion`, HTTPS-only & redirect allowlist, monotonic `sequence` + SHA-256 digest pinning, `expires`, `rollout`, `paused`, `disabledExtensions` kill-switch, and install-time offer re-verification.
   - Release publisher & signing scripts: [`scripts/release-signing.mjs`](../scripts/release-signing.mjs), [`scripts/windows-authenticode.ps1`](../scripts/windows-authenticode.ps1), [`scripts/release-sbom.py`](../scripts/release-sbom.py), [`.github/workflows/release.yml`](../.github/workflows/release.yml), [`docs/signing.md`](signing.md).
   - Standalone bootstrap installers: [`installer.sh`](../installer.sh) and [`installer.ps1`](../installer.ps1) (checksum + mandatory version-bound `.sig` verification, fail-closed missing-tool handling, atomic replacement).

### Evidence Required to Close the Independent Review Gate

| Artifact | Requirement | Status |
| --- | --- | --- |
| Reviewer attestation | Independent reviewer name/handle/organization confirming no authorship of reviewed changes | **OPEN** |
| Reviewed revision | Exact Git commit SHA and list of files/boundaries inspected | **OPEN** |
| Findings & disposition log | Every finding with severity, affected file/line, remediation commit SHA or accepted-risk rationale | **OPEN** |
| Re-verification sign-off | Independent confirmation that all P0/P1 findings are resolved prior to release tag | **OPEN** |
