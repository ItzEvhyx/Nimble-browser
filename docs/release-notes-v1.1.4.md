# Nimble 1.1.4 release notes

Nimble 1.1.4 adds tab bar ergonomics, customizable glass contrast, faster tab switching and search loads, Linux GPU/memory reductions, and Windows preferences save hardening.

- **Manual tab width resizing with `Ctrl+Z` revert.** Hover either side edge of a horizontal tab to resize its width using your OS resize cursor (`100–420px`); widths remain until the tab is closed and reopened, or press `Ctrl+Z` (`Cmd+Z` on macOS) right after resizing to revert.
- **Glass gradient contrast control.** New Settings slider (`0–200%`) adjusts gradient highlight and shadow contrast live across both Frosted Glass and Liquid Glass in Dark and Light modes.
- **Sleeping tab indicator.** Sleeping tabs now display a grayed-out favicon/icon mask with a crisp top-right `Zzz` badge on the tab bar.
- **Multi-digit tab switching shortcuts.** Press `Ctrl+1..9` to switch directly to tabs 1–9, and `Ctrl+1 0`, `Ctrl+1 1`, `Ctrl+1 2`, etc. when 10 or more tabs are open (works from both the browser shell and focused webpages while keeping `Ctrl+0` for zoom reset).
- **Faster new-tab searches and page loads.** Enables WebKit DNS prefetching, eagerly warms the regular `WebContext` and active search engine DNS after startup and on new tab / address bar focus, and caches static WebKit `UserScript` objects across tabs.
- **Linux memory & AMD/Intel APU GPU reductions.** Bounds per-process Skia GPU/CPU painting threads, disables 4× MSAA / dynamic MSAA overhead and redundant `mesa_glthread` contexts, tightens per-WebProcess memory pressure budgets on 10–24 GiB machines, extends eager JSC code jettisoning to 16 GiB, and aligns Linux Task Manager and tab preview accounting (`Pss` + resident DRM GTT/system GPU memory).
- **Fix Windows `Access is denied (os error 5)` when saving layout/preferences.** Ships private atomic temp-file creation with creation-time NTFS DACL (`CreateFileW` + `SECURITY_ATTRIBUTES`) and hardens atomic replacement against read-only destination flags, stale ACLs from older updates, and transient antivirus/Defender file locks.

Report suspected security issues privately using the [security policy](../SECURITY.md).
