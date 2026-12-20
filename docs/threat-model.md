# Nimble Browser Threat Model

**Architecture:** Tauri 2 + Rust host (`src-tauri`) running a privileged shell (`shell-topbar`, `shell-topbar-*`) and untrusted tab/popup WebViews (`content-*`, `popup-*`) on **WebKitGTK 4.1** (Linux), **WebView2/Chromium** (Windows), and **WKWebView** (macOS).

## Assets
- **Credentials & vault key:** `passwords.vault.json` (AES-256-GCM) keyed via OS keyring (Secret Service / Credential Manager / Keychain), with legacy `.vault.key` as a migration input only. A leftover local key alongside the vault remains sensitive.
- **Profile and session data** — Profile directory (`io.github.itzevhyx.nimble` / `NIMBLE_PROFILE_DIR`), engine stores, history, session, preferences, site permissions and BetterMarks data. Linux stores encrypted cookies in `session_cookies.enc` and `persistent_cookies.enc` with a separate keyring entry. Legacy JSON, SQLite, database sidecars and text files can still contain readable credentials during a failed or interrupted migration. Site databases and browser metadata can also contain sensitive text.
- **Private mode:** Linux ephemeral `WebsiteDataManager`, Windows/macOS `.incognito(true)`, in-memory `PrivateSession`.
- **Host & release integrity:** Local files (`file://`, downloads, OS URI handoff), Rust host privileges, release artifacts, updater channel.

## Attackers
- **Malicious website:** Untrusted content in `content-*`/`popup-*` attempting sandbox escape, shell/IPC access, UI spoofing, or scheme/download abuse.
- **Malicious/compromised extension:** Only built-in **BetterMarks** currently runs in a same-origin shell `<iframe>` over `postMessage` RPC; future or compromised extensions could target shell privileges or internal pages.
- **Network attacker:** MITM/DNS tampering against web traffic, `ureq`+`rustls` fetches, installer downloads, or unsigned update metadata.
- **Local malware / local user:** Reads profile files or `.vault.key`, or injects env vars (`LD_PRELOAD`, `NIMBLE_PROFILE_DIR`, `WEBVIEW2_ADDITIONAL_BROWSER_ARGUMENTS`).
- **Supply-chain / release attacker:** Injects insecure config flags, compromised dependencies, or tampered releases/manifests.

## Trust Boundaries & What Crosses Them

| Boundary | What Crosses | Controls & Tracked Gaps |
|---|---|---|
| **Web content ↔ Engine & host bridges** | Untrusted origins, subresources, popups, downloads, permissions, TLS; Linux isolated-world `nimbleAuth`/`nimbleSpell`/`nimbleZoom`/`nimbleShields` + `libnimble_procname.so` WebExtension; Windows `WebMessageReceived` (`__nimble_shields__:`, `__nimble_find__:`), `WebResourceRequested`, `WEBVIEW2_ADDITIONAL_BROWSER_ARGUMENTS`; macOS `WKUIDelegate` & AppKit snapshots. | Content WebViews have zero Tauri capabilities (`withGlobalTauri: false`); `security.rs` gates schemes/popups/URIs; Linux TLS interstitial. **Gaps (Phases 2–5, 9):** WebView2 `WebMessageReceived` shares page channel; `devtools` enabled; cross-OS sandbox/TLS/HSTS/spoofing checks pending. |
| **Privileged shell ↔ Rust host (Tauri IPC)** | ~110 allowlisted commands (tabs, downloads, history, permissions, vault reveal/autofill, PDF, updater, uninstall, BetterMarks) and `nimble://update-progress` events. | `capabilities/shell.json` (`local: true`) targets only `shell-topbar*`; Rust enforces `ensure_trusted_shell_owner`; shell locked to `tauri://localhost`/`tauri.localhost` with CSP (`default-src 'self'`). **Gaps (Phase 9):** Full IPC inventory & hostile-input tests. |
| **Privileged shell ↔ Extensions** | Same-origin `postMessage` RPC (`nimble-ext-rpc`) for BetterMarks state, assets, favicons, JSON import/export, tabs. | Built-in registry only; checks `event.origin` and `event.source`; internal pages excluded; `is_safe_asset_id`. **Gaps (Phase 8):** No iframe `sandbox`; third-party model unbuilt. |
| **Rust host ↔ Profile, keyring & OS** | Profile I/O, OS keyring, clipboard, OS URI/file open (`LD_PRELOAD` stripped on Linux), Linux `LD_PRELOAD` of `libnimble_procname.so`. | AES-256-GCM vault, `0600` Unix perms on vault/key/cookies, ephemeral/incognito private mode. Check legacy cookie stores and vault key cleanup, user-only permissions and private storage against the [local data matrix](local-data-protection.md) and [Phase 6 results](security-review.md#phase-6-permissions-and-privacy). |
| **Build / Releases / Updater ↔ Host** | Locked inputs, workflow tokens, signing keys, manifests, installers and runtime evidence. | The local workflow checks dependency advisories, pins external actions, signs release checksums including the SBOM and requests attestations. GitHub restricts the production environment to approved version tags. Verify the deployed feed, packages, native signatures and attestation subjects using [signing operations](signing.md) and [supply chain checks](supply-chain.md). |
