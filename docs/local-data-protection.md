# Phase 7 local data protection

## Verification scope

Use a disposable account or isolated home and OS credential service. Never use a real browsing profile or production credentials. The release check covers stored password values, cookies and authentication tokens. Browser history, user-saved files, bookmarks and site content are separate sensitive data. A private profile directory limits access by other accounts. It cannot protect against an attacker running as the same user while the credential store is unlocked.

### Baseline measured on 2026-12-20

Linux x86_64, WebKitGTK 2.54.5, pre-Phase 7 code in the shared tree based on 786af94. A standalone test linked to Nimble’s existing Rust library used its public vault and session-cookie methods. With a disposable D-Bus session and a new GNOME keyring, the login marker was absent from the encrypted vault but the cookie marker was readable in `session_cookies.json`. With a disconnected D-Bus address the save still succeeded and created `.vault.key` next to the encrypted vault. A separate local WebKitGTK fixture confirmed that the previous SQLite storage configuration wrote a readable persistent cookie value, including for a Secure, HttpOnly cookie. These were synthetic markers for `example.test`.

### Password vault verification on Linux

The first Phase 7 build passed a live service test using the public `PasswordVault` API in a standalone process. Each launch used a disposable home, profile, XDG paths, D-Bus session and GNOME keyring. The outage check used a disconnected bus. No personal keyring was queried.

- With no credential service, a new save failed and created neither a vault nor a fallback key.
- With a running credential service, a synthetic login survived process and keyring restarts. The encrypted vault was mode `0600` and contained no readable synthetic username or password marker.
- With the service disconnected again, a write failed and the earlier encrypted vault remained byte-for-byte unchanged. Restarting with the original service restored access. Deletion survived restart.
- A legacy fixture created by the earlier build could still be read with the service offline. The fallback file remained intact during that outage. Once the service became available, loading the fixture removed the matching fallback file. A further restart recovered the login without it.
- The live outage test used a disconnected service. It did not exercise a locked collection. Locked, conflicting and failed readback cases also require mock coverage and native checks. Rerun after changes to key resolution or cleanup.

### Browsing records and diagnostics

The first combined check on Linux passed 36 focused Rust tests covering security, history, sessions, workspaces, downloads and Quick Sites. The frontend build and all 100 frontend tests passed, including three tests for diagnostic logging. Recognized token parameters, URL user information, signed-link credentials, nested redirects and URL-like titles were covered. Controls included ordinary search terms, page cursors, anchors, local files and non-authentication uses of `code` and `state`.

This filtering applies to saved browser metadata. It cannot identify every site-specific secret or protect arbitrary text, and it does not guarantee erasure of data written by previous versions. Windows download metadata formatting was tested on Linux. Verify the actual alternate data stream on NTFS separately.

### Cookie verification on Linux

A standalone process exercised the cookie storage API with a real disposable GNOME keyring. It used the earlier build's session JSON and an unexpired Secure, HttpOnly, SameSite=None cookie from the WebKitGTK SQLite fixture. Both underlying files were unchanged after an initial disconnected-service load. With the service active the test recovered both values, confirmed the legacy files were removed and checked that the new files were mode `0600` with no readable marker. A second outage preserved the encrypted files byte-for-byte. Both records were recovered after a separate restart. Clearing the stores and restarting returned no records.

The interim combined build passed 237 Rust library tests and eight integration checks, including five profile and diagnostics tests, a WebKit cookie test, a Shields and persistence test, and a private storage comparison. The private run wrote zero site-data files compared with 15 in the persistent control. The WebKit cookie test uses a mock keyring. The separate live keyring check above tests the storage API. Repeat these checks after all changes are integrated.

### Final integrated Linux verification on 2026-12-20

After integrating all Phase 7 follow-up fixes (private atomic writes across all 10 JSON browser record stores and custom wallpapers, fail-closed startup profile-directory hardening with hard-link/symlink rejection, `respond_save_password_prompt` retry preservation and error propagation, `delete_browsing_data` persistence error propagation, post-write cookie keyring readback verification, generation-guarded stale cookie snapshot rejection, and fail-closed WebKitGTK cookie fetch/restore completeness):

- **Rust library tests:** `261 passed, 0 failed` (including new tests for keyring write-then-failed-readback, stale cookie snapshot generation after clear, symlink destination rejection on encrypted cookie files, private atomic writes + stale `.json.tmp` symlink refusal across all 10 JSON stores, and URL/diagnostic redaction).
- **Linux integration tests (9 binaries, 18 tests):** all passed — `phase7_profile_and_diagnostics` (7/7), `settings_functional_e2e` (3/3), `webkit_cookie_protection` (1/1), `webkit_private_mode_disk_diff` (1/1), `webkit_shields_and_persistence` (1/1), `batch2_link_menu_and_third_window` (2/2), `webkit_sandbox_and_isolation` (1/1), `webkit_tls_and_hsts` (1/1), `webkit_web_security_wpt` (1/1).
- **Live disposable GNOME keyring verification (unlocked, offline, and locked collection):**
  - Unlocked + offline + legacy `.vault.key` migration (`vault-check`): passed for save, restart, deletion, outage preservation, and verified legacy migration.
  - Unlocked + offline + legacy `session_cookies.json` & `cookies.sqlite` migration (`cookie-check`): passed for migration, restart, `0600` permissions, zero synthetic canary markers on disk, outage preservation, and explicit clear.
  - **Locked GNOME keyring collection (vault + cookies simultaneously):** locked the disposable `default` Secret Service collection via D-Bus (`org.freedesktop.Secret.Service.Lock`, `Locked=true`, headless without display), confirmed both `PasswordVault` and `storage` cookie stores failed closed while locked, confirmed byte-for-byte identical encrypted profile files (`diff -qr`), recovered both logins and session/persistent cookies cleanly after unlocking, and confirmed zero `P7_Only_` synthetic plaintext markers across the profile directory.
- **Release config audit, frontend tests, build & release compile:** `npm run audit:release-config` passed (56 files, 0 findings); `npm test` with PowerShell 7 passed (`100 passed, 0 failed, 0 skipped`); `npm run build` passed; `cargo check --release --locked` passed; `git diff --check` clean.

### Platform boundaries

- The [keyring backend documentation](https://docs.rs/keyring/3.6.3/keyring/) distinguishes Linux Secret Service, macOS Keychain and Windows Credential Store. Check the actual feature selection and native behavior on each OS. A mocked backend checks error handling only.
- [WebKitGTK persistent storage](https://webkitgtk.org/reference/webkit2gtk/stable/method.CookieManager.set_persistent_storage.html) controls non-session cookies separately from session recovery. Test both categories through a real restart. Inspect the engine directory as well as Nimble-owned files.
- Inspect the [WebView2 user data folder](https://learn.microsoft.com/en-us/microsoft-edge/webview2/concepts/user-data-folder) and [WKWebsiteDataStore](https://developer.apple.com/documentation/webkit/wkwebsitedatastore) on their native platforms. Pass Linux results only for Linux. Do not infer all website storage is encrypted from vault tests.

## Release verification matrix

| Scenario | Acceptance criteria |
| --- | --- |
| New profile | Launch under a permissive umask or inheritable parent ACL in a disposable account. Inspect the app root, profiles, default profile, temporary siblings and final files. Another ordinary account must lack access. |
| Existing profile | Upgrade a permissive owned directory. Reject unsafe overrides, symlinks or reparse points without altering unrelated files, parent permissions or link targets. |
| Vault write and restart | Save a unique fake login and stop the process. Search files for the synthetic password and username. Restart with the same test keyring, read through the app, update, remove, restart and verify deletion. |
| Missing or locked credential service | Exercise both an empty profile and an existing encrypted profile. The latter must remain recoverable with the original key. Reject unprotected writes, verify no fallback file is created and ensure failed saves do not appear successful in memory. |
| Legacy vault migration | Use a disposable legacy vault and fallback key. Simulate interruption, wrong key and failed readback. Preserve the only working key until the replacement is verified. Check restart with no dependency on plaintext key material. |
| Session and persistent cookies | Set different synthetic values with multiple paths, expirations, Secure, HttpOnly and SameSite settings. Check with session restore on and off. Restart the engine, verify values and scope through the cookie API, check expiration and test per-site and global deletion. |
| Legacy cookie migration | Include JSON, SQLite and legacy text sources, duplicates, expired records and corrupt data. Check missing keys and write failures. Verify no silent overwrite and no reimport of deleted cookies on the next restart. |
| Disk and diagnostics | Inspect disposable app files, database rows, WAL, journals, temporary files and logs for synthetic values while running and after close. Check direct URL credentials and token-bearing navigation records. Record marker counts only. Include OS-managed diagnostics in native testing. |
| Private windows | Confirm a private context never populates regular cookie snapshots, saved logins, history or restore records. Rerun the Phase 6 disk comparison. |
| Sync and crash reporting | No Nimble account service, cloud sync backend or crash-upload client was identified in the reviewed sources. Reassess if introduced. OS dumps, native engine diagnostics and clipboard history require separate testing. |

Release approval requires evidence for each supported platform and all earlier release gates. Do not publish raw profile dumps or key material with test results.
