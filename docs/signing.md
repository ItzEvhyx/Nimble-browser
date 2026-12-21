# Nimble Browser Release Signing & Update Operations

This guide defines the production signing, update manifest publishing, key custody, and verification procedures for Nimble Browser (Phase 1.2 publisher and Phase 1.3 code signing).

## 1. Release Channels and Isolation

`.github/workflows/release.yml` enforces strict separation between production publishing and manual unsigned testing:

- **Production signed releases (`push` on tag `v*`)**:
  - The [supply chain workflow](supply-chain.md) must pass before the release audit. Publication includes the dependency SBOM in the signed checksums and requires GitHub provenance and SBOM attestations.
  - `release-config-audit` runs Phase 0 config audits, signing unit tests, and tag-to-version verification (`src-tauri/tauri.conf.json`, `src-tauri/Cargo.toml`, and `package.json` must all match `vX.Y.Z` without the `v` prefix).
  - `build-release` and `publish-release` run only in the protected GitHub Actions environment `release-production`.
  - Workflow root permissions are `permissions: {}`; only `publish-release` receives `contents: write`.
  - Publishing **fails closed** on tag mismatch, missing credentials or signing tools, missing/unsigned targets, missing engine runtime evidence (`engine-<target>.json`), invalid signatures, or checksum mismatches.
  - All validation steps verify artifacts using only public trust anchors (`src-tauri/tauri.conf.json` updater pubkey, `vars.GPG_PUBLIC_KEY`, `vars.GPG_KEY_FINGERPRINT`, and OS verification tools) and read **zero** production secrets.
- **Manual unsigned test builds (`workflow_dispatch`)**:
  - Run only `release-config-audit` and `build-unsigned-test`.
  - `build-unsigned-test` does **not** attach to `release-production`, references zero `secrets.*`, passes `--no-sign`, labels outputs with `UNSIGNED-TEST-BUILD.txt`, and uploads short-lived workflow artifacts (`unsigned-test-<target>`, 7-day retention).
  - `publish-release` cannot run on `workflow_dispatch` and never depends on `build-unsigned-test`. Never upload a temporary test key or unsigned test build to GitHub Releases.

## 2. Signed Update Manifest (`latest.json` and `latest.json.sig`)

Production clients poll:

- Manifest: `https://github.com/ItzEvhyx/Nimble-browser/releases/latest/download/latest.json`
- Detached signature: `https://github.com/ItzEvhyx/Nimble-browser/releases/latest/download/latest.json.sig`

### Required Schema

`scripts/release-signing.mjs build-manifest` generates `latest.json` with all current Tauri static updater platforms plus mandatory policy fields:

```json
{
  "version": "1.0.9",
  "notes": "Nimble v1.0.9",
  "pub_date": "2026-12-20T12:00:00Z",
  "sequence": 42,
  "expires": 1799999999,
  "rollout": 100,
  "paused": false,
  "platforms": {
    "windows-x86_64": { "signature": "...", "url": "https://github.com/ItzEvhyx/Nimble-browser/releases/download/v1.0.9/Nimble-Setup-x64.exe" },
    "windows-x86_64-nsis": { "signature": "...", "url": "https://github.com/ItzEvhyx/Nimble-browser/releases/download/v1.0.9/Nimble-Setup-x64.exe" },
    "darwin-aarch64": { "signature": "...", "url": "https://github.com/ItzEvhyx/Nimble-browser/releases/download/v1.0.9/Nimble-macOS-AppleSilicon.app.tar.gz" },
    "darwin-x86_64": { "signature": "...", "url": "https://github.com/ItzEvhyx/Nimble-browser/releases/download/v1.0.9/Nimble-macOS-Intel.app.tar.gz" },
    "linux-x86_64": { "signature": "...", "url": "https://github.com/ItzEvhyx/Nimble-browser/releases/download/v1.0.9/nimble-linux-x64" },
    "linux-aarch64": { "signature": "...", "url": "https://github.com/ItzEvhyx/Nimble-browser/releases/download/v1.0.9/nimble-linux-arm64" },
    "linux-x86_64-deb": { "signature": "...", "url": "https://github.com/ItzEvhyx/Nimble-browser/releases/download/v1.0.9/Nimble-Linux-x64.deb" },
    "linux-aarch64-deb": { "signature": "...", "url": "https://github.com/ItzEvhyx/Nimble-browser/releases/download/v1.0.9/Nimble-Linux-arm64.deb" }
  }
}
```

- `sequence`: strictly positive integer populated from `github.run_number` on release publication; must strictly increase on every manifest update to block rollback/replay attacks.
- `expires`: Unix epoch seconds (`int64`), defaulting to `now + 30 days` (`vars.NIMBLE_MANIFEST_TTL_DAYS`, bounded to `1..90` days). Bounds freeze/replay attacks.
- `rollout`: integer `0..100` controlling staged rollout percentage (`vars.NIMBLE_INITIAL_ROLLOUT`, default `100`).
- `paused`: boolean emergency stop switch (`vars.NIMBLE_RELEASE_PAUSED`, default `false`).

### Version-Bound Final-Byte Signing

1. Every individual updater payload **and** standalone installer archive is signed **after** final platform packaging and OS code signing with:
   ```bash
   npx tauri signer sign --app-version X.Y.Z <artifact>
   ```
   This includes final Linux (`nimble-linux-x64`, `nimble-linux-arm64`, `Nimble-Linux-x64.deb`, `Nimble-Linux-arm64.deb`, `nimble-vX.Y.Z-*-unknown-linux-gnu.tar.gz`), final macOS (`Nimble-macOS-AppleSilicon.app.tar.gz`, `Nimble-macOS-Intel.app.tar.gz`, `nimble-vX.Y.Z-*-apple-darwin.tar.gz`), and final Authenticode-signed Windows (`Nimble-Setup-x64.exe`, `nimble-vX.Y.Z-x86_64-pc-windows-msvc.zip`). Signing the versioned `.tar.gz` and `.zip` archives ensures `installer.sh` and `installer.ps1` verify them against the same embedded Tauri minisign public key.
2. `latest.json` is written once, never edited afterward, and its exact final bytes are signed with:
   ```bash
   npx tauri signer sign --app-version X.Y.Z artifacts/latest.json
   ```
   producing `artifacts/latest.json.sig`.
3. Every signature is cryptographically verified against the embedded public key in `src-tauri/tauri.conf.json` (`plugins.updater.pubkey`), verifying both the Ed25519 payload signature and the global signature over the trusted comment containing `version:X.Y.Z`.

### Updating Rollout, Immediate Halt (Kill Switch), and Expiry Renewal

To modify rollout percentage, immediately halt a release, or renew `expires` without rebuilding binaries, publish a re-signed `latest.json` + `latest.json.sig` with a **strictly higher `sequence`**:

1. Download the active release's `latest.json`:
   ```bash
   TAG="v1.0.9"
   VERSION="${TAG#v}"
   gh release download "${TAG}" -p latest.json -D /tmp/nimble-policy
   ```
2. Check current `sequence` and pick `NEXT_SEQ` strictly greater than both the current `sequence` and the latest `github.run_number` (or increment `sequence` cleanly when no newer workflow run exists):
   - **Advance staged rollout** (e.g., 5% -> 25% -> 100%):
     ```bash
     node scripts/release-signing.mjs update-manifest \
       --manifest /tmp/nimble-policy/latest.json \
       --sequence "${NEXT_SEQ}" \
       --rollout 25 \
       --paused false \
       --ttl-days 30
     ```
   - **Immediate emergency halt (kill switch)**:
     ```bash
     node scripts/release-signing.mjs update-manifest \
       --manifest /tmp/nimble-policy/latest.json \
       --sequence "${NEXT_SEQ}" \
       --rollout 0 \
       --paused true \
       --ttl-days 30
     ```
   - **Renew manifest before `expires`** (schedule renewal at least 7 days prior to expiry, e.g., every 21 days for a 30-day TTL):
     ```bash
     node scripts/release-signing.mjs update-manifest \
       --manifest /tmp/nimble-policy/latest.json \
       --sequence "${NEXT_SEQ}" \
       --ttl-days 30
     ```
3. Re-sign the exact final bytes of `latest.json` with the production Tauri signing key (from offline/vault custody) and verify using ONLY `src-tauri/tauri.conf.json`:
   ```bash
   npx tauri signer sign --app-version "${VERSION}" /tmp/nimble-policy/latest.json
   node scripts/release-signing.mjs verify-minisign \
     --file /tmp/nimble-policy/latest.json \
     --sig /tmp/nimble-policy/latest.json.sig \
     --app-version "${VERSION}"
   ```
4. Upload both files together to the release (`--clobber` replaces `latest.json` and `latest.json.sig`; clients reject any transient mismatch until both match):
   ```bash
   gh release upload "${TAG}" /tmp/nimble-policy/latest.json /tmp/nimble-policy/latest.json.sig --clobber
   ```
5. **Preserve sequence continuity for the next release:** Whenever a manual policy re-sign advances `sequence` to `NEXT_SEQ`, immediately record `NEXT_SEQ` in the `release-production` environment variable `vars.NIMBLE_MIN_SEQUENCE` (e.g., `gh variable set NIMBLE_MIN_SEQUENCE --env release-production --body "${NEXT_SEQ}"`). Because manual policy updates do not increment `github.run_number`, `publish-release` passes `--sequence "${GITHUB_RUN_NUMBER}" --min-sequence "${MIN_SEQUENCE:-0}"` so the next tagged release uses `max(github.run_number, NIMBLE_MIN_SEQUENCE + 1)` and never regresses `sequence` below what clients have already accepted.
6. Wipe `/tmp/nimble-policy` after confirming `latest.json` and `latest.json.sig` verify when fetched over HTTPS from `releases/latest/download/`.

> **Feed / key migration rule:** Before rotating the Tauri signing key or retiring the existing update endpoint, ship a signed migration release authenticated by the current embedded key.

### Legacy Client Migration & Interrupted Upload Recovery

- **Legacy clients (pre-hardened releases such as `v1.0.9`):** Clients built before the hardened updater do not verify `latest.json.sig` or enforce `sequence`, `expires`, `rollout`, or `paused`. Do **not** assume a signed stop switch (`paused: true`) or `rollout: 0` will halt legacy clients. If an emergency halt must stop legacy installs as well, unpublish/draft the affected GitHub Release or remove the affected release asset while keeping a signed `paused: true` policy for hardened clients. Ship a signed migration release to move users onto the hardened updater before relying solely on signed policy toggles.
- **Interrupted manifest/signature uploads:** Because `latest.json` and `latest.json.sig` are uploaded to GitHub Releases as separate assets, a partial upload can briefly expose a mismatched pair. Hardened clients fail closed on signature verification without advancing `last_accepted_sequence`. To recover cleanly:
  1. Re-verify the local pair offline against `src-tauri/tauri.conf.json` using `node scripts/release-signing.mjs verify-minisign --file latest.json --sig latest.json.sig --app-version <X.Y.Z>`.
  2. Re-upload both files together with `gh release upload <tag> latest.json latest.json.sig --clobber`.
  3. Fetch `latest.json` and `latest.json.sig` from `https://github.com/ItzEvhyx/Nimble-browser/releases/latest/download/` and verify them again before closing the incident.

## 3. Per-OS Code Signing and Verification

### Windows (`x86_64-pc-windows-msvc`)

- **Pre-bundle and installer signing:** `release.yml` passes a CI-only audited config (`release-ci.json`) setting `bundle.windows.signCommand` to `scripts/windows-authenticode.ps1 -Mode sign -TargetPath %1`. Tauri invokes this on `nimble.exe` **before** packaging NSIS and MSI bundles and again on the resulting NSIS setup `.exe` and `.msi` installers. The standalone `nimble.exe` archived into `nimble-<tag>-x86_64-pc-windows-msvc.zip` is also Authenticode-signed.
- **Supported providers:**
  1. **Azure Trusted Signing (recommended, HSM-backed):** Uses `Microsoft.Trusted.Signing.Client` (`Azure.CodeSigning.Dlib.dll`) with `signtool.exe` SHA-256 + RFC 3161 timestamp (`http://timestamp.acs.microsoft.com`).
  2. **Authenticode PFX certificate (fallback):** Decoded into a runner temp path for signing with `signtool.exe` SHA-256 + RFC 3161 timestamp (`http://timestamp.digicert.com`) and removed in a `finally` block.
- **Verification (`scripts/windows-authenticode.ps1 -Mode verify`, zero secrets):** Runs `signtool.exe verify /pa /v` and `Get-AuthenticodeSignature` on `nimble.exe`, `Nimble-Setup-x64.exe`, versioned NSIS `.exe`, and `.msi`, asserting `Status == Valid`, valid `SignerCertificate`, RFC 3161 `TimeStamperCertificate`, and optional pinned `vars.WINDOWS_SIGNING_THUMBPRINT` / `vars.WINDOWS_SIGNING_SUBJECT`.
- **Updater signature:** After Authenticode signing completes, `Nimble-Setup-x64.exe` is signed with `npx tauri signer sign --app-version X.Y.Z` and verified against `src-tauri/tauri.conf.json`.

### macOS (`aarch64-apple-darwin`, `x86_64-apple-darwin`, `universal-apple-darwin`)

- **Signing & Hardened Runtime:** Built with `bundle.macOS.hardenedRuntime: true` and an Apple `Developer ID Application` certificate (`APPLE_CERTIFICATE`, `APPLE_CERTIFICATE_PASSWORD`, `APPLE_SIGNING_IDENTITY`).
- **Notarization & stapling:** Uses App Store Connect API key (`APPLE_API_KEY`, `APPLE_API_ISSUER`, `APPLE_API_KEY_BASE64`, preferred) or Apple ID app-specific password (`APPLE_ID`, `APPLE_PASSWORD`, `APPLE_TEAM_ID`). `Nimble.app` is notarized and stapled by Tauri; every shipping `.dmg` is explicitly signed with Developer ID, submitted via `xcrun notarytool submit --wait`, and stapled via `xcrun stapler staple` before final `.sha256` computation.
- **Verification (zero secrets):**
  - `codesign --verify --deep --strict --verbose=2 Nimble.app`
  - `codesign -dvv Nimble.app` must report `Authority=Developer ID Application:` and `flags=...runtime`
  - Entitlements check blocks `com.apple.security.get-task-allow`, `com.apple.security.cs.disable-library-validation`, `com.apple.security.cs.allow-dyld-environment-variables`, `com.apple.security.cs.disable-executable-page-protection`, and `com.apple.security.cs.allow-unsigned-executable-memory`
  - `spctl -a -vv -t exec Nimble.app` and `xcrun stapler validate Nimble.app`
  - `codesign --verify --strict`, `spctl -a -vv -t open --context context:primary-signature`, and `xcrun stapler validate` on every `.dmg`
  - Gatekeeper quarantine (`com.apple.quarantine`) is preserved; do not instruct users to run `xattr -cr` on signed releases.

### Linux (`x86_64-unknown-linux-gnu`, `aarch64-unknown-linux-gnu`)

- **Updater signing:** `nimble-linux-{x64,arm64}` and `Nimble-Linux-{x64,arm64}.deb` are signed with `npx tauri signer sign --app-version X.Y.Z` and verified against `src-tauri/tauri.conf.json`.
- **GPG package & checksum signing:** All `.deb` packages, `.tar.gz` archives, stable Linux binaries, and `SHA256SUMS.txt` are detach-signed (`*.asc`, ASCII-armored SHA-256) in an ephemeral `0700` `GNUPGHOME`.
- **Verification (zero secrets):** Verified in a fresh `0700` `GNUPGHOME` populated solely with `vars.GPG_PUBLIC_KEY`, asserting `[GNUPG:] VALIDSIG` matches `vars.GPG_KEY_FINGERPRINT`, plus `sha256sum -c`.

### Engine Evidence

Every production matrix target runs the pinned `actions/setup-python` action before packaging and captures runtime evidence with `--check`:

```bash
python3 scripts/engine-version.py --check --output dist-release/engine-${{ matrix.target }}.json
```

`--check` fails the target job immediately if the native runtime version cannot be detected. `publish-release` runs `verify-release` across all six `engine-<target>.json` files, requiring `schema_version == 1`, matching `os_family`, non-empty `runtime.runtime_version`, matching `app_version`, and `cargo_lock_bindings` matching `src-tauri/Cargo.lock`, before including them in `SHA256SUMS.txt` and attaching them to the GitHub Release.

## 4. Protected Secrets, Key Storage, and Access Control

All production signing material MUST live in the GitHub Actions environment **`release-production`**, never as repository-wide secrets:

- **Environment protection rules for `release-production`:**
  - Deployment branches and tags: **Selected branches and tags -> Tag rule `v*` only**.
  - Required reviewers: repository owner (`ItzEvhyx`) and designated release security approver(s); require 2FA with phishing-resistant credentials (hardware security key / passkey).
  - Prevent self-review if multiple maintainers exist.
- **Key custody and offline backups:**
  - **Tauri updater signing key (`TAURI_SIGNING_PRIVATE_KEY`)**: Primary backup stored offline in an encrypted password manager / hardware-backed vault; passphrase stored in `TAURI_SIGNING_PRIVATE_KEY_PASSWORD`. Only the release owner has export access.
  - **Windows Authenticode key**: Prefer Azure Trusted Signing (HSM-backed, no exportable private key, short-lived certificates, RBAC-scoped service principal with least privilege). If using an OV/EV PFX, store the master PFX offline in hardware/encrypted vault and rotate annually.
  - **Apple Developer ID Application & App Store Connect API key**: Managed by the Apple Developer Account Holder; scope App Store Connect API key to Notary/Developer role only; retain revocation capability in Apple Developer Portal.
  - **Linux GPG signing key**: Keep the GPG certifying master key strictly offline (YubiKey / air-gapped storage) and export **only a dedicated signing subkey** into `secrets.GPG_PRIVATE_KEY` with expiration (1–2 years). Publish the corresponding public key and fingerprint in `vars.GPG_PUBLIC_KEY` and `vars.GPG_KEY_FINGERPRINT` (and release documentation).

| Key / Credential | Custody & Access | Rotation / Revocation |
| --- | --- | --- |
| Tauri updater key | Release owner (offline vault) + `release-production` | Requires signed migration release before retiring old pubkey |
| Windows Authenticode | Release owner (Azure Trusted Signing HSM / offline PFX) + `release-production` | Revoke via Azure / CA immediately on suspected compromise |
| Apple Developer ID & Notary API key | Apple Developer Account Holder + `release-production` | Revoke cert/key in Apple Developer Portal; issue replacement |
| Linux GPG signing subkey | Release owner (offline master key) + `release-production` | Revoke subkey with offline master, publish revocation cert, issue new subkey |

## 5. Required `release-production` Secrets, Variables, and Missing-Credential Guidance

If any required credential or verification tool is absent, the workflow fails closed during preflight (before building or publishing) with an error naming the missing item.

### Environment Secrets (`release-production`)

| Secret | Required For | Notes |
| --- | --- | --- |
| `TAURI_SIGNING_PRIVATE_KEY` | All targets + publish | Minisign private key matching `src-tauri/tauri.conf.json` `plugins.updater.pubkey` |
| `TAURI_SIGNING_PRIVATE_KEY_PASSWORD` | Optional | Required if `TAURI_SIGNING_PRIVATE_KEY` is passphrase-protected |
| `GPG_PRIVATE_KEY` | Linux + publish | ASCII-armored GPG signing subkey matching `vars.GPG_KEY_FINGERPRINT` |
| `GPG_PASSPHRASE` | Optional | Required if `GPG_PRIVATE_KEY` is passphrase-protected |
| `APPLE_CERTIFICATE` | macOS | Base64-encoded Developer ID Application `.p12` |
| `APPLE_CERTIFICATE_PASSWORD` | macOS | Password for `APPLE_CERTIFICATE` |
| `APPLE_SIGNING_IDENTITY` | macOS | Exact identity string (`Developer ID Application: ... (TEAMID)`) |
| `APPLE_API_KEY`, `APPLE_API_ISSUER`, `APPLE_API_KEY_BASE64` | macOS (preferred notary auth) | App Store Connect API Key ID, Issuer UUID, and base64-encoded `.p8` key |
| `APPLE_ID`, `APPLE_PASSWORD`, `APPLE_TEAM_ID` | macOS (fallback notary auth) | Used only if API key secrets are not configured |
| `AZURE_TRUSTED_SIGNING_ENDPOINT`, `AZURE_TRUSTED_SIGNING_ACCOUNT`, `AZURE_TRUSTED_SIGNING_PROFILE`, `AZURE_CLIENT_ID`, `AZURE_TENANT_ID`, `AZURE_CLIENT_SECRET` | Windows (preferred) | Complete Azure Trusted Signing configuration |
| `WINDOWS_CERT_BASE64`, `WINDOWS_CERT_PASSWORD` | Windows (fallback) | Used only if Azure Trusted Signing is not configured |

### Environment Variables (`release-production`, Non-Secret Public Configuration)

| Variable | Required? | Default / Purpose |
| --- | --- | --- |
| `GPG_PUBLIC_KEY` | Required | ASCII-armored GPG public key used by secret-free verification steps |
| `GPG_KEY_FINGERPRINT` | Required | 40-hex uppercase fingerprint of the expected GPG release key |
| `WINDOWS_SIGNING_THUMBPRINT` | Recommended | Expected Windows Authenticode signer certificate SHA-1 thumbprint |
| `WINDOWS_SIGNING_SUBJECT` | Recommended | Expected substring in Windows Authenticode signer certificate Subject |
| `NIMBLE_MANIFEST_TTL_DAYS` | Optional | Default `30` (allowed `1..90`) for `latest.json` `expires` |
| `NIMBLE_INITIAL_ROLLOUT` | Optional | Default `100` (allowed `0..100`) for initial `latest.json` `rollout` |
| `NIMBLE_RELEASE_PAUSED` | Optional | Default `false` (`true`/`false`) for initial `latest.json` `paused` |
| `NIMBLE_MIN_SEQUENCE` | Optional (required after manual policy re-sign) | Default `0`; sets a floor so the next tagged release emits `max(github.run_number, NIMBLE_MIN_SEQUENCE + 1)` |

### Troubleshooting Missing Credentials

- **Missing Tauri key (`secrets.TAURI_SIGNING_PRIVATE_KEY`):** Confirm the workflow ran on a `v*` tag push (not `workflow_dispatch`), that the `release-production` environment exists with `v*` tag policy, and that the private key corresponds to the public key in `src-tauri/tauri.conf.json`.
- **Key ID mismatch during verification:** The `TAURI_SIGNING_PRIVATE_KEY` secret does not match `src-tauri/tauri.conf.json` `plugins.updater.pubkey`. Never overwrite `tauri.conf.json` with a temporary test key.
- **Missing Windows credentials:** Configure all six Azure Trusted Signing secrets (recommended) or both PFX secrets. Partial configurations fail closed.
- **Missing macOS credentials:** Configure `APPLE_CERTIFICATE`, `APPLE_CERTIFICATE_PASSWORD`, `APPLE_SIGNING_IDENTITY`, and either the three `APPLE_API_*` secrets or all three `APPLE_ID`/`APPLE_PASSWORD`/`APPLE_TEAM_ID` secrets.
- **Missing Linux GPG configuration:** Configure `secrets.GPG_PRIVATE_KEY` plus non-secret `vars.GPG_PUBLIC_KEY` and `vars.GPG_KEY_FINGERPRINT`.

## 6. Clean-Account Verification Checklist

Before declaring a public release verified on clean standard-user accounts:

- **Windows:** Verify `Get-AuthenticodeSignature Nimble-Setup-x64.exe` (`Status: Valid`, valid timestamp), install as a standard user with no SmartScreen "Unknown publisher" warning, and confirm installed `nimble.exe` is also validly signed.
- **macOS:** Download `.dmg` via a browser (preserving `com.apple.quarantine`), run `spctl -a -vv -t open --context context:primary-signature Nimble-macOS.dmg`, copy `Nimble.app`, run `codesign --verify --deep --strict Nimble.app` and `spctl -a -vv -t exec Nimble.app`, and launch without quarantine workarounds.
- **Linux:** Import the release GPG public key, verify `gpg --verify SHA256SUMS.txt.asc SHA256SUMS.txt`, verify `sha256sum -c --ignore-missing SHA256SUMS.txt`, and verify `gpg --verify Nimble-Linux-x64.deb.asc Nimble-Linux-x64.deb`.
- **In-app updater:** Verify `latest.json` + `latest.json.sig` against `src-tauri/tauri.conf.json` pubkey and test an upgrade from an older signed build, plus rollback/paused/tampered rejection.

### Upgrading from the v1.0 series

Nimble v1.0.2 through v1.0.9 pin key `531EA08CDFB0C037`. The v1.1.0
manifest and packages were signed with `9D028F746E3B4E4D`. Those older
installations cannot authenticate this update. Quit Nimble and install the
matching package from the [official v1.1.0 release](https://github.com/ItzEvhyx/Nimble-browser/releases/tag/v1.1.0)
manually over the previous installation. Keep the profile directory.
On Windows the verified `Nimble-Setup-x64.exe` SHA-256 is
`f75ae36fc81dbcf4ba3e8cf9eba28dd0c3bfb822ced7383a38f1145a5ffdb03b`.
Never disable verification or accept a replacement key from a failed update.

The release audit pins the full updater key across the base config and
platform overrides. Before changing that pin, ship and test a transition
signed by the currently trusted key that prepares clients for the next key.
If the previous key is unavailable, publish explicit manual upgrade guidance.
