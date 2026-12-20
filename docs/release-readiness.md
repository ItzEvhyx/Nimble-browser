# Nimble Browser Release Readiness, Limited Beta Plan, and Go/No-Go Review

**Current Release Decision:** **NO-GO** *(reviewed 2026-12-20 against Nimble `1.0.9` working tree, base `786af94c6d00b51133b72b9bc59950ecfa9d74bc`)*.

This document covers the remaining Phase 12 Release Readiness pillars:
1. The **2–4 week limited beta plan** (preserving Nimble's zero-telemetry, opt-in-only privacy guarantee).
2. The **private vulnerability reporting & bug-bounty assessment** (including live GitHub repository checks).
3. The **complete 11-gate Go/No-Go Release Gate review** mapped 1:1 to [`security-implementation.md`](../security-implementation.md).

---

## 1. Limited Beta Program Plan (2–4 Weeks)

**Status:** **Not yet started** *(blocked until all P0 pre-beta gates — hosted CI, production signing credentials, native Windows/macOS verification, and published `SECURITY.md` + GitHub PVR — are closed on a single signed release candidate).*

### Entry Criteria (Required Before Inviting Beta Cohort)

1. All Phases 0–12 security changes are committed and pushed to `main` with all hosted GitHub Actions workflows passing (`ci.yml`, `supply-chain.yml`, `codeql.yml`, `sanitizers.yml`, `engine-monitor.yml`, `release.yml`).
2. A single **signed beta release candidate** (e.g., `v1.1.0-beta.1`) is built, signed, notarized (macOS), Authenticode-signed (Windows), GPG-signed (Linux), and attested via the protected `release-production` environment.
3. Fresh standard-user VM checks pass on Linux, Windows, and macOS (per [docs/testing-and-verification.md](testing-and-verification.md)).
4. [`SECURITY.md`](../SECURITY.md) is live on `main` and GitHub Private Vulnerability Reporting is enabled on `ItzEvhyx/Nimble-browser`.

### Cohort Scope & Duration

- **Duration:** Minimum **14 calendar days**, target **28 calendar days** (2–4 weeks) before tagging a public GA release.
- **Target Cohort Size:** 15–30 opted-in external testers across:
  - **Linux** (Debian/Ubuntu `.deb` and Arch/Fedora `installer.sh`, Wayland + X11, GNOME Keyring & KWallet)
  - **Windows 10 & 11** (`Nimble-Setup-x64.exe` standard non-admin user, SmartScreen + Credential Manager + WebView2 Evergreen)
  - **macOS Apple Silicon & Intel** (`Nimble-macOS.dmg` with Gatekeeper quarantine preserved, Keychain + WKWebView)
- **Rollout Control:** Start beta feed / release notes with cohort-only distribution; exercise at least one live signed beta-to-beta update (e.g., `v1.1.0-beta.1` -> `v1.1.0-beta.2`) during the beta window to verify real-world updater reliability and profile preservation across all three OSes.

### Opt-In Crash & Diagnostic Reporting (Zero-Telemetry Preserved)

Nimble Browser sends **zero automatic telemetry, analytics, installation identifiers, or background crash uploads** (see [README.md#privacy-policy](../README.md#privacy-policy) and [docs/network-inventory.md](network-inventory.md)). To honor that privacy commitment during beta:

- **No silent crash uploader is included in this build.**
- **Opt-in local diagnostic submission:** Beta testers who encounter a crash or bug opt in explicitly by reproducing the issue and voluntarily submitting a redacted bug report via a private beta issue or `[SECURITY]` email (`subayhvhan@gmail.com`).
- **Scrubbing guardrails:** Nimble's panic hook and diagnostic logger (`src-tauri/src/diagnostics.rs`, `src-tauri/src/security.rs`) automatically redact recognized credentials, tokens, cookies, and sensitive URL query parameters before logging. Testers are still reminded to inspect any attached terminal output before sending.
- **Future automated opt-in crash reporting gate:** If an automated opt-in crash-upload endpoint is ever designed in a future release, it MUST remain strictly opt-in (disabled by default), strip URLs/cookies/tokens/machine IDs before transmission, update [docs/network-inventory.md](network-inventory.md) and [README.md#privacy-policy](../README.md#privacy-policy), and pass Phase 6, 7, and 11 verification before shipping.

### Beta Exit Criteria & Tracking Record

| Field | Status / Record |
| --- | --- |
| Beta release candidate tag | *(Pending signed candidate)* |
| Beta start date | *(Not started)* |
| Target end date (>= 14–28 days) | *(Not started)* |
| Platforms verified by cohort | Linux: `pending` · Windows: `pending` · macOS: `pending` |
| Signed in-app update tested in cohort | `pending` |
| Open SEV-0 / SEV-1 / P0 blockers at exit | Must be `0` |
| Beta summary appended to `docs/security-review.md` | `pending` |

---

## 2. Private Vulnerability Reporting & Bug Bounty Assessment

### Live GitHub Security Configuration Audit (2026-12-20, Read-Only)

Read-only inspection of `ItzEvhyx/Nimble-browser` via the GitHub API on `2026-12-20` recorded:

| GitHub Setting | Observed Live State | Required Action Before Public Launch |
| --- | --- | --- |
| `private-vulnerability-reporting` | `enabled: false` | Enable via GitHub Settings -> Code security -> Private vulnerability reporting (or `gh api -X PUT repos/ItzEvhyx/Nimble-browser/private-vulnerability-reporting`) |
| `security_and_analysis.secret_scanning` | `disabled` | Enable GitHub Secret Scanning for public repository |
| `security_and_analysis.secret_scanning_push_protection` | `disabled` | Enable Push Protection to block accidental credential pushes |
| `security_and_analysis.dependabot_security_updates` | `disabled` | Enable Dependabot security updates alongside `.github/dependabot.yml` |
| `main` ruleset (deletion + force-push block) | **Active** (verified in Phase 10) | Keep active; add required status checks once hosted CI check names are observed |
| `release-production` environment (`v*` tags + owner approval) | **Active** (verified in Phase 10) | Provision production signing secrets/vars per [docs/signing.md](signing.md) and verify owner 2FA |

### Private Reporting Channel & Acknowledgment SLAs

Published in [`SECURITY.md`](../SECURITY.md):
- **Active private contact:** `subayhvhan@gmail.com` (`[SECURITY]` subject prefix).
- **Private web advisory intake:** GitHub Private Vulnerability Reporting once enabled above.
- **SLAs:** Acknowledgment within **24–48 hours**, initial triage within **24 hours (critical) / 3 business days (standard)**, containment/patch within **48 hours (critical/in-the-wild)** or **7 days (high/standard)**, and coordinated **90-day** disclosure window.

### Bug Bounty Decision

- **Current decision (pre-GA / solo maintainer):** Operate a **coordinated vulnerability disclosure (CVD) program without cash bounties** during the limited beta and initial public launch, backed by `SECURITY.md`, GitHub Private Vulnerability Reporting, explicit good-faith safe harbor, public researcher credit (with permission), and CVE assignment for qualifying flaws.
- **Rationale:** As a solo-maintained open-source browser without commercial funding or dedicated triage staffing, launching an unbudgeted cash bounty program risks low-signal spam and unsustainable response obligations.
- **Re-evaluation trigger:** Revisit a funded micro-bounty or managed platform (e.g., GitHub Sponsors security pool, Huntr, or HackerOne) once Nimble reaches sustained post-launch active adoption and dedicated funding/co-maintainer triage capacity.

---

## 3. Final Go/No-Go Release Gate Review (2026-12-20)

Every P0 gate in [`security-implementation.md`](../security-implementation.md#gono-go-release-gate) is evaluated below against verified evidence across Phases 0–12.

| # | Go/No-Go Release Gate | Local / Linux Status | Evidence | Open Blockers Preventing Closure | Gate Status |
| --- | --- | --- | --- | --- | --- |
| 1 | **Engine is at the latest stable security release** | **Partial (Linux only)** | [`ENGINE_VERSION`](../ENGINE_VERSION), [`docs/engine-security.md`](engine-security.md), `scripts/engine-version.py --check` (`WebKitGTK 2.54.5` verified locally), 15 Python engine tests | Native Windows WebView2 Evergreen and macOS WKWebView runtime versions unmeasured on native hosts; hosted `engine-monitor.yml` unexecuted on default branch. | **OPEN** |
| 2 | **Release config audit passes (no banned flags)** | **Passed** | [`scripts/audit-release-config.mjs`](../scripts/audit-release-config.mjs) (57 files checked, 0 findings), `tests/releaseConfigAudit.test.ts`, wired in `ci.yml` & `release.yml` | None locally (confirm green run on hosted CI after push). | **PASS** |
| 3 | **Sandbox and site isolation verified on all OSes** | **Partial (Linux only)** | [`src-tauri/tests/webkit_sandbox_and_isolation.rs`](../src-tauri/tests/webkit_sandbox_and_isolation.rs) (`NoNewPrivs=1`, `Seccomp=2`, isolated namespaces, zero `__TAURI__`), `src-tauri/Entitlements.plist`, `src-tauri/build.rs` | Native Windows (WebView2 AppContainer/CFG) and macOS (WKWebView XPC / Hardened Runtime / entitlements) runtime verification unperformed on native OS hosts. | **OPEN** |
| 4 | **Updates are signed, HTTPS-only, and downgrade-protected** | **Partial (Disposable keys)** | [`src-tauri/src/updater.rs`](../src-tauri/src/updater.rs), `updater_tests.rs` (20+ tests incl. disposable publisher & emergency dry run), `tests/releaseSigning.test.ts`, `tests/installerVerification.test.ts` | Live signed HTTPS production feed (`latest.json` + `latest.json.sig`) not yet published; native OS in-app update/restart/profile-preservation check pending on Linux/Windows/macOS. | **OPEN** |
| 5 | **Binaries are signed/notarized; checksums published** | **Partial (Workflow & verifier ready)** | [`.github/workflows/release.yml`](../.github/workflows/release.yml), [`scripts/release-signing.mjs`](../scripts/release-signing.mjs), [`scripts/windows-authenticode.ps1`](../scripts/windows-authenticode.ps1), [`docs/signing.md`](signing.md) | Production signing credentials (Tauri updater key, Windows Authenticode / Azure Trusted Signing, Apple Developer ID + Notary API key, Linux GPG subkey) not provisioned in `release-production`; hosted release & clean OS Gatekeeper/SmartScreen/GPG verification pending. | **OPEN** |
| 6 | **No certificate-validation bypasses in code** | **Passed** | [`scripts/audit-release-config.mjs`](../scripts/audit-release-config.mjs) scans all 39 production Rust sources + configs (0 bypasses); [`src-tauri/tests/webkit_tls_and_hsts.rs`](../src-tauri/tests/webkit_tls_and_hsts.rs) verified live self-signed rejection & persisted HSTS on Linux | None for the codebase bypass gate (Windows/macOS persisted HSTS native check remains tracked under Phase 4). | **PASS** |
| 7 | **Spoofing test suite passes** | **Passed** | [`tests/spoofing/spoofing.test.ts`](../tests/spoofing/spoofing.test.ts) (6/6 passed), [`tests/spoofing/index.html`](../tests/spoofing/index.html), [`src/addressDisplay.ts`](../src/addressDisplay.ts), Rust popup-origin unit tests | Automated suite passes; native Windows/macOS interactive fullscreen & pointer-lock visual checks remain tracked under Phase 5 P1. | **PASS** |
| 8 | **Secrets stored with OS-level encryption** | **Partial (Linux only)** | [`docs/local-data-protection.md`](local-data-protection.md), `src-tauri/src/passwords.rs`, `src-tauri/src/storage/cookie_crypto.rs`, `phase7_profile_and_diagnostics.rs`, `webkit_cookie_protection.rs` (live unlocked/offline/locked GNOME keyring verified) | Native Windows (Credential Manager, Win32 NTFS DACL, WebView2 user data) and macOS (Keychain, `WKWebsiteDataStore`) verification remain open on native hosts. | **OPEN** |
| 9 | **IPC inventory complete and inputs validated** | **Passed** | [`docs/ipc-inventory.md`](ipc-inventory.md) (108 commands, 4 script handlers, 2 WebKitUserMessages, 13 events, 14 extension RPCs), [`src-tauri/src/ipc_validation.rs`](../src-tauri/src/ipc_validation.rs), [`tests/ipcSecurity.test.ts`](../tests/ipcSecurity.test.ts), [`src-tauri/tests/webkit_internal_pages_and_ipc.rs`](../src-tauri/tests/webkit_internal_pages_and_ipc.rs) | None for inventory & validation (native Windows/macOS `on_navigation` internal-fixture verification remains tracked in Phase 9 notes). | **PASS** |
| 10 | **Repo history scanned; no live secrets** | **Passed** | Phase 10 Gitleaks 8.30.1 scan (203 commits, 985 blobs, 12 annotated tags, working tree + positive control; 0 confirmed secrets), [`.gitleaks.toml`](../.gitleaks.toml), [`scripts/check-supply-chain.sh`](../scripts/check-supply-chain.sh) | Re-run hosted `supply-chain.yml` after committing/pushing all local changes; enable GitHub Secret Scanning + Push Protection. | **PASS** |
| 11 | **`SECURITY.md` published; emergency patch runbook tested** | **Partial (Runbook dry run passed; `SECURITY.md` local only)** | [`SECURITY.md`](../SECURITY.md), [`docs/emergency-patch-runbook.md`](emergency-patch-runbook.md), [`scripts/dry-run-emergency-patch.mjs`](../scripts/dry-run-emergency-patch.mjs), `tests/emergencyPatchDryRun.test.ts`, Rust `phase12_emergency_patch_runbook_dry_run_end_to_end` | `SECURITY.md` is uncommitted locally (not yet pushed to `main`); GitHub Private Vulnerability Reporting is currently `disabled` on `ItzEvhyx/Nimble-browser`. | **OPEN** |

**Summary:** **5 of 11** Go/No-Go gates currently pass; **6 of 11** remain **OPEN** due to uncommitted local work, live GitHub repository toggles, production signing provisioning, hosted CI execution, and native Windows/macOS verification. Additional P1 launch items (2–4 week limited beta, clean-VM standard-user installs, packaged idle network capture, coverage-guided fuzzing, and independent peer review) also remain open.

---

## 4. Prioritized Action Plan to Move from NO-GO to GO

Execute these steps in order before tagging a public GA release:

1. **Review, commit, and push Phases 0–12 to `main`:**
   - Review `git status` and combined diff across the working tree, commit cleanly, and push to `main`.
   - Enable GitHub **Private Vulnerability Reporting**, **Secret Scanning**, **Push Protection**, and **Dependabot Security Updates** on `ItzEvhyx/Nimble-browser`; verify maintainer 2FA.
2. **Verify all hosted GitHub Actions workflows on `main`:**
   - Confirm green hosted runs of `ci.yml`, `supply-chain.yml`, `codeql.yml`, `sanitizers.yml` (including Rust nightly `rust-asan` and `rust-tsan`), and `engine-monitor.yml`.
   - Attach observed hosted check names to the `main` branch ruleset.
3. **Provision production signing credentials in `release-production`:**
   - Add `TAURI_SIGNING_PRIVATE_KEY`, Windows Authenticode (Azure Trusted Signing or OV/EV PFX), Apple Developer ID + App Store Connect Notary API key, and Linux GPG signing subkey + `vars.GPG_PUBLIC_KEY` / `vars.GPG_KEY_FINGERPRINT` per [docs/signing.md](signing.md).
4. **Cut a signed beta candidate (`v1.1.0-beta.1`) and close all native OS gates:**
   - Before the beta update exercise, verify a signed beta channel end to end. The client currently checks the stable GitHub Releases `latest` endpoint, which excludes prereleases. See the pre-commit verification below.
   - Verify `engine-<target>.json` runtimes for Windows WebView2, macOS WKWebView, and Linux WebKitGTK and update `ENGINE_VERSION`.
   - Run clean standard-user VM tests on Windows, macOS, and Linux covering: installation without Gatekeeper/SmartScreen warnings, sandbox/site isolation, persisted HSTS & invalid-cert interstitials, fullscreen/pointer-lock, per-origin prompts, private-mode disk diff, packaged idle network capture, OS keyring/Credential Manager/Keychain + ACL verification, GPG + `gh attestation verify` (provenance & CycloneDX SBOM), and live signed in-app update (`beta.1` -> `beta.2`).
5. **Run the 2–4 week limited beta & independent review:**
   - Operate the limited beta for >= 14–28 days, resolve any SEV-0/SEV-1 findings, complete independent IPC/updater peer review and coverage-guided fuzzing where feasible, and re-run this 11-gate Go/No-Go checklist against the exact final GA release candidate.

## 5. Pre-commit security regression run

2026-12-20. Nimble 1.0.9 with the working-tree changes through Phase 12, based on `786af94`. The test host was Linux x86_64 with WebKitGTK 2.54.5. Tests used disposable profiles, loopback fixtures, synthetic credentials and disposable signing keys.

| Check | Evidence |
| --- | --- |
| Shared browser logic | 276 Rust library tests, 116 frontend tests and 38 Python tests passed. Coverage includes address and prompt handling, URL and IPC validation, extension restrictions, dependency policy and signature verification. |
| Linux runtime and service contracts | 23 integration checks passed. These cover the WebKit sandbox, internal page and IPC isolation, TLS rejection and persisted HSTS, browser-hosted headers, regular and private storage, cookie migration and deletion, and selected settings behavior. One live Google Translate test was filtered out. |
| Repeatability | Cookie protection, internal-page isolation and the private disk comparison each passed three additional runs in fresh profiles. Each private-mode comparison wrote zero site-data files. Each regular control wrote 15 with 13 synthetic marker hits. |
| OS keyring | The disposable GNOME keyring checks passed for save, restart, deletion, legacy migration, disconnection and locked collection recovery. During lockout the encrypted files remained byte-for-byte identical. The final profile scan found no synthetic plaintext markers. |
| App launch | The debug binary with embedded frontend assets launched in app mode, executed a loopback page and created the app and default profile directories with mode `0700`. Signed package installation remains open. |
| Signed update rehearsal | The emergency patch fixture passed through the publisher and Rust client. It verified containment, a later valid update, and rejection of invalid signatures, altered artifacts and stale update state using disposable keys. |
| Build and supply chain | Clean npm install and frontend build, locked release check, formatting, strict Clippy, release configuration audit, C ASan/UBSan/LSan and TSan, and the supply-chain audit passed. No confirmed secrets or dependency vulnerabilities were reported. Seven previously recorded Rust maintenance warnings remain. |

The Windows installer tests ran under PowerShell on Linux. The Windows DACL test verifies the generated policy string. Both native Windows WebView2 and macOS WKWebView runtime checks remain open. Use the [native evidence matrix](testing-and-verification.md#54-clean-vm-evidence-record-template) to verify installer signatures, engine versions, sandboxing, certificate behavior, permission and storage isolation, keychain access and updates on the corresponding OS. Run the regular-user workflows on those same signed candidates, including browsing, downloads, private windows and preserving a profile through an upgrade.

The version guard rejects `v1.1.0` and `v1.1.0-beta.1` against the current 1.0.9 manifests. Update the app manifests and both lockfiles together when preparing the candidate. The [published prerelease behavior](https://docs.github.com/en/rest/releases/releases#get-the-latest-release) also means a prerelease tag cannot by itself provide beta-to-beta updates through Nimble's stable endpoint. Establish and verify the beta delivery path before scoring that check.

**Release decision remains NO-GO.** Source review and the pre-commit checks can precede a review branch push for hosted CI. Final approval requires testing the exact signed candidate on each platform, confirming the beta update path and completing the remaining release gates.

## 6. Regular-user end-to-end acceptance (`1.1.0` release binary)

2026-12-20. Executed against the optimized Linux x86_64 release binary (`src-tauri/target/release/nimble`, built with `--release --locked --features tauri/custom-protocol`, version `1.1.0`) inside an isolated disposable user profile and loopback test server (leaving the user's real browser profile untouched):

- **All 18 regular-user checks passed:**
  - Regular launch, live page title rendering, and page JavaScript execution
  - Address-bar navigation (`Ctrl+L`), Back (`Ctrl+Left`), Forward (`Ctrl+Right`), and Reload (`Ctrl+R`)
  - Opening a second tab (`Ctrl+T`) and closing it (`Ctrl+W`) back to the prior tab
  - Opening Settings (`Ctrl+,`) and returning to normal browsing
  - Saving an ordinary text download (`fixture-download.txt`) with byte-exact content
  - Opening a Private window (`Ctrl+Shift+N`), loading a page inside it, closing it, and confirming the regular window survived intact
  - Clean browser quit, relaunching the release binary, restoring the regular browsing tab (`Nimble fixture two`), and confirming the downloaded file persisted across restart

**Cross-OS parity note:** Windows and macOS native builds and test suites run via `.github/workflows/ci.yml` (`ubuntu-latest`, `windows-latest`, `macos-latest`) on push to `main`. Signed production distribution for `v1.1.0` still requires provisioning signing credentials in the protected `release-production` environment before approving the `build-release` / `publish-release` jobs.
