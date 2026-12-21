# Nimble outbound network inventory

Reviewed 2026-12-20 for Phase 6. This inventory covers requests initiated by Nimble and distinguishes them from traffic initiated by websites, the web engine and the OS. It accompanies the [README policy](../README.md#privacy-policy) and the in-app privacy page. Review both before changing any destination or data field.

## Automatic requests

| Trigger | Destination | Information and controls |
| --- | --- | --- |
| Each regular browser window, about three seconds after first render | HTTPS on `github.com/ItzEvhyx/Nimble-browser/releases/latest/download/latest.json`, then `latest.json.sig` if the first fetch succeeds | [Window startup](../src/appLifecycle.ts) skips private and app windows. [Updater](../src-tauri/src/updater.rs) uses `Nimble-Updater` with no history, cookies, install ID or rollout bucket. The bucket stays local. Overlapping checks can be suppressed. |
| Update redirects | HTTPS on the same GitHub repository’s releases path, `release-assets.githubusercontent.com` or `objects.githubusercontent.com` | The native client checks the destination on each redirect. GitHub may include delivery tokens in redirect URLs. Never put those URLs in reports. |
| Regular startup with existing low-resolution Quick Sites | The recorded site’s origin, using standard touch-icon and favicon paths | [Icon upgrade code](../src-tauri/src/lib.rs) does not use a third-party favicon proxy. The [icon client](../src-tauri/src/platform/mod.rs) rejects redirects. Hosts can infer an earlier visit. |
| Session restore, configured startup URLs or web apps | The restored or configured pages and resources that they request | Websites can send their own requests, including to third parties. Previously saved site cookies may be sent by the engine. |

A new idle profile with no pages or Quick Sites should contact only the GitHub hosts above for Nimble’s own check. Every destination can observe the connection IP, time and ordinary protocol metadata. System DNS, proxies, certificate services and engine maintenance are separate from the application allowlist.

## Feature requests

| Action | Recipients and data |
| --- | --- |
| Navigate, follow links, submit forms, open media or preview PDFs | The selected site, its redirects and subresources receive normal engine traffic, which may include cookies and form data. |
| Submit a search | Google, Brave, DuckDuckGo or Bing receives the submitted query according to the selected provider. |
| Load tab icons or BetterMarks icons | Nimble’s [native lookups](../src-tauri/src/lib.rs) use same-origin page icons or standard icon paths. BetterMarks tries HTTPS on the bookmarked domain. Native lookups skip third-party favicon proxies. Websites can independently request off-site icons. Private lookups do not populate the regular icon caches. |
| Open BetterMarks or preview fonts | The [popup](../src/extensions/bettermarks/popup.html) preconnects to Google Fonts and requests Nunito CSS even before a font selection. [Font selection](../src/extensions/bettermarks/fonts.ts) can request other styles, availability checks and files from `fonts.googleapis.com` and `fonts.gstatic.com`. A system font does not guarantee zero requests. |
| Translate selected text | [Translation](../src-tauri/src/lib.rs) sends up to 4,000 characters and the target language to `translate.googleapis.com` in a GET query or to the configured LibreTranslate service in a JSON body. Query strings can appear in provider logs. |
| Import a BetterMarks background | The selected remote URL and redirects receive a download request. The background is stored locally. |
| Save a page, download a file or install an update | Windows and macOS can fetch page HTML again. Downloads contact their source. Manual update checks and signed package retrieval use the GitHub destinations above. |
| Refresh Shields filter lists (manual button or daily auto-update after web browsing starts) | HTTPS-only requests (`Nimble-Shields-Updater/1.0`, no cookies or install ID) strictly allowlisted to `easylist.to`, `raw.githubusercontent.com` (`uBlockOrigin/uAssets`, `brave/adblock-lists`), `small.oisd.nl`, `pgl.yoyo.org`, and `secure.fanboy.co.nz`. Bundled gzip snapshots are shipped in-app so fresh idle profiles make zero filter-list requests on startup; scriptlet resources remain bundled and are never fetched dynamically. |

No Nimble analytics or crash submission endpoint was identified in these paths. Private mode does not anonymize traffic. A regular window can still check for updates while a private window is open.

## Evidence and remaining checks

On Linux x86_64 with WebKitGTK 2.54.5, two completed 19-second runs of a debug Tauri build with bundled frontend assets each showed one internet connection attempt on port 443. The address in each run matched the contemporaneous DNS result for `github.com`. The first skipped onboarding. The second used default onboarding and the final redirect restrictions. An intervening run ended early with SIGKILL and was excluded. There were no other observed IPv4 or IPv6 connection attempts in the completed runs.

To repeat, use a new empty home, XDG data, state, config, cache, temporary directory and `NIMBLE_PROFILE_DIR` for each launch. Start the built binary under an isolated D-Bus session with `strace -f -qq -tt -e trace=connect`. Leave it idle, then stop only that process group. Compare internet endpoints with contemporaneous DNS results. Retain counts and destinations, never user data or signed delivery URLs.

This process trace does not inspect HTTPS contents, unconnected UDP, system services or later activity. [Updater tests](../src-tauri/src/updater_tests.rs) check request fields independently. Before release, obtain scoped packet captures on the packaged Linux, Windows and macOS builds with a fresh profile, a private window, a restored profile and each optional feature. Record OS and runtime versions, duration, observed hosts, reasons for any extra connections and reviewer sign-off.
