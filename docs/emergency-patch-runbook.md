# Nimble Browser Emergency Security Patch Runbook

This runbook defines who authorizes an emergency security response, how to contain an active threat immediately, how to build, verify, sign, and ship a security patch within hours, and how to notify users without breaking downgrade/replay protections.

> **Related policies:** [SECURITY.md](../SECURITY.md) · [Release Signing & Update Operations](signing.md) · [Engine Security & Currency Policy](engine-security.md) · [Supply Chain & Release Evidence](supply-chain.md)

---

## 1. Decision Authority and Severity Triggers

| Role | Owner (Current Solo-Maintainer Setup) | Responsibilities |
| --- | --- | --- |
| **Incident Commander (IC)** | Repository owner (`ItzEvhyx`, `subayhvhan@gmail.com`) | Confirms severity, authorizes containment (`paused` / `disabledExtensions` / release takedown), approves `release-production` deployment, publishes advisory. |
| **Release & Signing Operator** | Repository owner (`ItzEvhyx`) | Prepares hotfix branch, runs locked verification gates, updates `NIMBLE_MIN_SEQUENCE`, executes signed policy or tagged release, verifies live HTTPS artifacts and attestations. |
| **Backup / Future Co-Maintainer** | *(None provisioned yet — add a second vetted maintainer with 2FA before enabling mandatory independent PR/environment review.)* | Peer review of emergency diff and secondary release approval once appointed. |

### Severity & SLA Matrix

| Severity | Examples | Containment Target | Patch Ship Target |
| --- | --- | --- | --- |
| **SEV-0 (Critical / Active Exploit)** | Renderer-to-shell escape, RCE in IPC/BetterMarks/updater, TLS bypass, signing key exposure, actively exploited WebView vulnerability. | **<= 2 hours** (update pause, extension kill-switch, or asset removal) | **<= 48 hours** (tag with `security` + `release-blocker` labels) |
| **SEV-1 (High)** | Origin/UI spoofing, local secret exposure, SSRF/XSS in internal page, verified high-impact engine CVE. | **<= 24 hours** (if exploitability warrants) | **<= 7 days** |
| **SEV-2 (Medium / Low)** | Defense-in-depth hardening, non-exploitable boundary defect. | N/A | Next scheduled security release |

---

## 2. Immediate Containment (0–2 Hours)

Choose the narrowest containment control that stops user exposure while the permanent patch is prepared. Never overwrite an existing `latest.json` with the same or lower `sequence`.

### Option A — Halt Bad Update Rollout and/or Activate Extension Kill-Switch (Hardened Clients)

If a newly shipped build is vulnerable or a built-in extension (such as `bettermarks`) must be disabled immediately without waiting for a binary rebuild:

1. Fetch the current live signed manifest and check its `sequence`:
   ```bash
   TAG="v1.0.9"
   VERSION="${TAG#v}"
   WORK="$(mktemp -d)"
   chmod 700 "$WORK"
   gh release download "${TAG}" -p latest.json -D "$WORK"
   jq '{version, sequence, expires, rollout, paused, disabledExtensions}' "$WORK/latest.json"
   ```
2. Choose `NEXT_SEQ` strictly greater than both the current `sequence` and the latest GitHub Actions `run_number` (check `gh run list --workflow release.yml --limit 5 --json databaseId,number`).
3. Generate the updated containment manifest using `scripts/release-signing.mjs`:
   - **Pause updates AND disable `bettermarks`:**
     ```bash
     node scripts/release-signing.mjs update-manifest \
       --manifest "$WORK/latest.json" \
       --sequence "${NEXT_SEQ}" \
       --paused true \
       --rollout 0 \
       --disabled-extensions bettermarks \
       --ttl-days 30 \
       --out "$WORK/latest.json"
     ```
   - **Disable `bettermarks` only (keep current release active):**
     ```bash
     node scripts/release-signing.mjs update-manifest \
       --manifest "$WORK/latest.json" \
       --sequence "${NEXT_SEQ}" \
       --disabled-extensions bettermarks \
       --ttl-days 30 \
       --out "$WORK/latest.json"
     ```
   *(Note: subsequent `update-manifest` calls preserve existing `disabledExtensions` unless `--disabled-extensions` or `--clear-disabled-extensions` is explicitly passed.)*
4. Sign the exact final bytes with the production Tauri signing key (from offline/vault custody) and verify offline using **only** `src-tauri/tauri.conf.json`:
   ```bash
   node node_modules/@tauri-apps/cli/tauri.js signer sign --app-version "${VERSION}" "$WORK/latest.json"
   node scripts/release-signing.mjs verify-minisign \
     --file "$WORK/latest.json" \
     --sig "$WORK/latest.json.sig" \
     --app-version "${VERSION}"
   ```
5. Upload both files together and **immediately record `NEXT_SEQ` in `NIMBLE_MIN_SEQUENCE`** so the upcoming emergency patch release never regresses `sequence`:
   ```bash
   gh release upload "${TAG}" "$WORK/latest.json" "$WORK/latest.json.sig" --clobber
   gh variable set NIMBLE_MIN_SEQUENCE --env release-production --body "${NEXT_SEQ}"
   ```
6. Re-fetch `latest.json` and `latest.json.sig` from `https://github.com/ItzEvhyx/Nimble-browser/releases/latest/download/`, verify again with `verify-minisign`, and securely wipe `$WORK`.

### Option B — Legacy Unsigned Release Containment (`v1.0.9` and Earlier)

Pre-hardened builds do **not** verify `latest.json.sig` or honor signed `paused` / `disabledExtensions` switches. If an emergency affects an unsigned legacy release:

1. Convert the affected GitHub Release to draft or remove the affected downloadable assets so new users cannot download the vulnerable binary.
2. Publish a GitHub Security Advisory instructing legacy users to upgrade immediately via a verified native installer or clean source build.

### Option C — Signing Key Compromise

If `TAURI_SIGNING_PRIVATE_KEY`, Windows Authenticode, Apple Developer ID / Notary API key, or Linux GPG signing subkey is suspected compromised:

1. Immediately revoke compromised credentials in Azure / CA / Apple Developer Portal / offline GPG master key (publish GPG revocation certificate).
2. Remove any unauthorized GitHub Releases or tags and audit GitHub Actions audit logs and `release-production` environment settings.
3. For Tauri updater key rotation, follow the migration rule in [docs/signing.md](signing.md) or direct users to verify and reinstall via OS-signed installers if the old key can no longer be trusted.

---

## 3. Emergency Patch Build, Verification, and Release (2–48 Hours)

1. **Create a minimal hotfix branch** from the last known-good release tag (or `main` if clean):
   - Keep the diff tightly scoped to the security fix and regression test(s).
   - Bump the version identically in all three manifests (`src-tauri/tauri.conf.json`, `src-tauri/Cargo.toml`, and `package.json`, plus `package-lock.json` / `src-tauri/Cargo.lock` root entry).
   - If the patch fixes an upstream WebView / binding vulnerability, update `ENGINE_VERSION` and `Cargo.lock` and capture native runtime evidence.
2. **Run mandatory local pre-tag verification** (must all pass with zero warnings/findings):
   ```bash
   npm run audit:release-config
   bash scripts/check-supply-chain.sh
   cargo fmt --manifest-path src-tauri/Cargo.toml -- --check
   cargo clippy --manifest-path src-tauri/Cargo.toml --locked --all-targets -- -D warnings
   cargo test --manifest-path src-tauri/Cargo.toml --locked --lib
   npm test
   npm run build
   python3 -B -m unittest discover -s tests -p 'test_*.py'
   bash scripts/run-sanitizers.sh c
   node scripts/release-signing.mjs verify-tag --tag "vX.Y.Z"
   ```
3. **Confirm sequence floor & clear temporary containment flags:**
   - Verify `vars.NIMBLE_MIN_SEQUENCE` in `release-production` is >= the highest `sequence` ever signed (including any Step 2 manual containment manifest).
   - Ensure `vars.NIMBLE_RELEASE_PAUSED` is `false` and set `vars.NIMBLE_INITIAL_ROLLOUT` (`100` for active SEV-0 exploits, or staged `10` -> `50` -> `100` for non-critical fixes).
   - If Step 2 activated `disabledExtensions` and this patch fixes the affected extension, ensure the published patch manifest explicitly clears `disabledExtensions` (`[]`, via `--clear-disabled-extensions`).
4. **Push the release tag `vX.Y.Z`** and monitor `.github/workflows/release.yml`:
   - Confirm `supply-chain` and `release-config-audit` succeed before approving the `release-production` deployment gate.
   - Before clicking **Approve** on `release-production`, inspect the exact tagged commit SHA, diff since the previous tag, and workflow files.
   - Confirm all 6 native matrix builds pass signing, notarization/Authenticode/GPG verification, `engine-<target>.json` runtime checks, CycloneDX SBOM (`nimble.cdx.json`) checksum inclusion, `verify-release`, and GitHub provenance + SBOM attestations.
5. **Post-publish live verification (from a clean workstation):**
   - Download `latest.json`, `latest.json.sig`, `SHA256SUMS.txt`, `SHA256SUMS.txt.asc`, `nimble.cdx.json`, and platform installers over HTTPS from `releases/latest/download/`.
   - Verify `latest.json.sig` against `src-tauri/tauri.conf.json`, `SHA256SUMS.txt.asc` against the published GPG fingerprint, and run `gh attestation verify` (provenance + CycloneDX SBOM) per [docs/supply-chain.md](supply-chain.md).
   - Verify an existing hardened client upgrades smoothly to `vX.Y.Z`, clears any temporary kill-switch, and rejects rollback to the vulnerable version.

---

## 4. User Notification and Post-Incident Follow-Up

1. **In-app update prompt:** Hardened clients poll `latest.json` + `latest.json.sig` ~3 seconds after startup on regular windows and display the update banner automatically once the signed release is live.
2. **GitHub Security Advisory & CVE:** Publish the coordinated GitHub Security Advisory (crediting the reporter with permission) and request a CVE for SEV-0 / SEV-1 vulnerabilities once patched binaries are live.
3. **Release notes:** Clearly state affected versions, security impact (without releasing weaponized exploit code before users can patch), fixed version, checksum/signature verification instructions, and explicit upgrade guidance for legacy unsigned `v1.0.9` users.
4. **Post-incident review (within 7 days):** Record root cause, timeline, missed detection opportunity, and permanent regression test / CI audit addition in `docs/security-review.md`.

---

## 5. End-to-End Dry Run Verification

The emergency-patch runbook is rehearsed end to end via [`scripts/dry-run-emergency-patch.mjs`](../scripts/dry-run-emergency-patch.mjs) and verified across both publisher tooling and the real Rust updater client ([`src-tauri/src/updater_tests.rs`](../src-tauri/src/updater_tests.rs) `phase12_emergency_patch_runbook_dry_run_end_to_end` and [`tests/emergencyPatchDryRun.test.ts`](../tests/emergencyPatchDryRun.test.ts)).

### Running the Dry Run

```bash
# Standalone disposable-key publisher + containment + patch + SBOM + GPG + tamper dry run
node scripts/dry-run-emergency-patch.mjs

# Full publisher-to-Rust-client end-to-end dry run
cargo test --manifest-path src-tauri/Cargo.toml --locked --lib phase12_emergency_patch_runbook_dry_run_end_to_end -- --nocapture
```

### Latest Recorded Dry-Run Result (2026-12-20, Linux x86_64)

- **Isolation:** Fresh disposable Ed25519 minisign + Ed25519 GPG keypairs created inside a private temp directory and deleted before client verification; zero production secrets, zero git/tag mutations, zero network calls.
- **Stage 1 (Baseline `v1.0.9`, `sequence: 20`):** Signed all updater payloads, versioned standalone archives, 6 `engine-<target>.json` records, 638-component CycloneDX 1.6 SBOM (`nimble.cdx.json`), `SHA256SUMS.txt` + GPG `.asc`, and `latest.json` + `latest.json.sig`; passed `verify-release` and accepted by Rust client (`SameVersion`).
- **Stage 2 (Immediate Containment `v1.0.9`, `sequence: 21`):** Emitted signed `paused: true`, `rollout: 0`, `disabledExtensions: ["bettermarks"]`; verified subsequent renewal preserves `disabledExtensions`; Rust client latched `sequence: 21` + `bettermarks` kill-switch, returned `Paused`, and rejected replay back to `sequence: 20`.
- **Stage 3 (Emergency Patch `v1.0.10`, raw `sequence: 19` + `--min-sequence 21` -> effective `sequence: 22`):** Proved `NIMBLE_MIN_SEQUENCE` prevents sequence regression after manual containment; signed full release + SBOM + GPG; passed `verify-release`; after simulated restart, Rust client accepted `v1.0.10` (`sequence: 22`), verified payload signature, rejected old `v1.0.9` payload, and cleared `disabledExtensions` back to `[]`.
- **Stage 4 (Rollback & Tamper Rejection):** Confirmed tampering `nimble.cdx.json` fails `SHA256SUMS.txt`, tampering `nimble-linux-x64` fails minisign verification, invalid `disabledExtensions` IDs fail closed, sequence regression fails closed, and post-upgrade replay of `v1.0.9` (`sequence: 21`) is rejected by Rust client as an older-version downgrade.

> **Scope note:** This dry run validates the end-to-end publisher, containment, signing, SBOM, GPG, tamper-rejection, and Rust client upgrade/rollback pipeline locally with disposable keys. Production key custody, hosted GitHub Actions `release-production` execution, native Windows Authenticode / macOS notarization, and hosted GitHub attestations remain tracked under Phase 1.2/1.3 and Phase 10 until provisioned.
