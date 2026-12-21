# Nimble 1.1.2 release notes

Nimble 1.1.2 focuses on stability, scrolling responsiveness, and site compatibility on Linux alongside cross-platform UI refinements.

- **Yield wheel smoothing to page-owned smooth scrolling.** Stops Nimble's isolated-world wheel smoother from fighting libraries like Lenis or Locomotive (such as on `trythocci.app`), and hands scrolling back to the page after repeated external scroll writes mid-animation (ignoring clamped edges).
- **Drain delayed wheel motion & fall back to native scrolling.** Finishes claimed wheel notches on sustained slow frames and leaves the rest of the burst to WebKit so scrolling never queues up behind the pointer on heavy pages.
- **Reduce UI stalls during page loads & redirects.** Defers Shields block-counter matching to failed subresources instead of checking every loading request, and reuses attached Content Rule List chunks across cross-host navigations and OAuth redirects instead of re-uploading them over IPC.
- **Fix Linux WebRTC/librice crash and process-exit UAF.** Scopes WebRTC per URL so third-party login/fraud-fingerprinting iframes (such as on Vercel) do not trigger `librice` panics while keeping calling/meeting platforms, `localhost`, and permitted camera/mic sites working. Defers WebView teardown and error-page loads during `web-process-terminated` and popup `close` signals to avoid use-after-free crashes.
- **Fix Comix reload loop.** Exempts only the conflicting `comix.li` interval scriptlet while keeping popup, cosmetic, and network Shields blocking active.
- **Outlook Web compatibility.** Scopes the desktop Safari user agent to Outlook mail hosts so Exchange does not fall back to the retired basic OWA client.
- **UI polish.** Refines compact mode tab scrolling, widens the omnibox, and improves liquid glass clarity.

Report suspected security issues privately using the [security policy](../SECURITY.md).
