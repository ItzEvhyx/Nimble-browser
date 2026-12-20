# Nimble 1.1.0 release notes

Nimble 1.1.0 is a security-focused update for Linux, Windows and macOS. It strengthens how the browser handles updates, stores sensitive data and keeps websites separate from browser controls.

- **Authenticated updates.** Nimble verifies signed update instructions and packages and rejects stale or altered updates. Signed release checksums and a software bill of materials support independent verification.
- **Safer browsing and downloads.** Nimble tightened the rules for external apps, downloads and navigation to browser-only pages. The address display makes the active site easier to identify. Permission decisions are scoped to the site's exact origin.
- **Local data protection.** New password saves use the operating system's credential store. Linux cookie snapshots are encrypted. Private windows use separate storage, and diagnostic redaction removes recognized credentials from logs.
- **Browser and release isolation.** Nimble narrowed the APIs available to web content and built-in extensions. Release checks cover engine versions, dependency advisories, pinned workflow actions and security regression tests.

On the first run after upgrading, unlock your operating system's credential store to allow migration of saved logins and Linux cookies. Keep any legacy key and profile backup until migration succeeds. Some sites may request permission or sign-in again. Nimble can require confirmation before opening a risky download or handing a link to an external app.

Report suspected security issues privately using the [security policy](../SECURITY.md).
