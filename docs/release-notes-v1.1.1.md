# Nimble 1.1.1 release notes

Nimble 1.1.1 introduces **Shields v2**, a major upgrade to Nimble's built-in ad and tracker blocker powered by Brave's Rust `adblock-rust` engine, along with a higher-contrast text selection highlight across the browser UI and web pages.

- **Brave-class built-in adblocker (`adblock-rust`).** Replaced Nimble's legacy static domain list with Brave's compiled Rust adblocking engine backed by ~245,000+ community filter rules in Standard mode (and ~306,000+ in Strict mode) across EasyList, EasyPrivacy, uBlock Origin & Brave Filters, OISD Trackers & Telemetry, Peter Lowe's list, and Cookie Notices & Annoyances.
- **Scriptlet & redirect defenses.** Ships 127 audited uBlock Origin and Brave scriptlet and redirect resources to defeat anti-adblock checks, prune sponsored feeds, and keep pages functional without breaking CAPTCHAs or first-party logins.
- **Two-pass cosmetic & procedural filtering.** Combines native per-site CSS hiding with an isolated-world procedural and dynamic MutationObserver runner (`:has-text`, `:upward`, `:matches-css`, `:matches-attr`, `:matches-path`, `:style`, `:remove`).
- **Filter Lists controls & offline-first updates.** Manage individual filter lists, custom ABP/uBO rules, live active rule counts, and daily HTTPS-allowlisted updates in **Settings → Privacy & Shields** with zero unsolicited startup traffic.
- **Cross-platform native enforcement.** Compiled Content Blocker rule chunks on Linux (`WebKitGTK`) and macOS (`WKWebView`), native network blocking and `$redirect` substitution on Windows (`WebView2`), and FlatBuffers `.dat` disk caching for instant startup.
- **High-visibility text selection highlight (`#2563EB`).** Updated text selection styling across Nimble's UI, address bar, PDF viewer, new tab page, and web pages for clear legibility in both light and dark modes.

Report suspected security issues privately using the [security policy](../SECURITY.md).
