# Security Policy

Nimble Browser takes user security and privacy seriously. If you discover a security vulnerability in Nimble Browser, its native shell, IPC layer, signed updater, installers, built-in extensions, or release infrastructure, please report it privately so we can investigate and ship a fix before public disclosure.

> **Do not open public GitHub issues, pull requests, or discussions for unpatched security vulnerabilities.**

## Reporting a Vulnerability

Please use one of the following private channels:

1. **Direct security contact (active now):** Email **[subayhvhan@gmail.com](mailto:subayhvhan@gmail.com)** with the subject prefix `[SECURITY]` and a concise description of the issue.
2. **GitHub Private Vulnerability Reporting (planned before public launch):** Once enabled on the repository, submit a private draft advisory at [GitHub Security Advisories](https://github.com/ItzEvhyx/Nimble-browser/security/advisories/new). *(Maintainer note: live repository check on 2026-12-20 reported Private Vulnerability Reporting as disabled; enable it before public launch and treat email as the guaranteed active fallback.)*

### What to Include

To help us reproduce and fix the issue quickly, please include:

- **Affected version and platform:** Nimble version, OS and version, architecture, and native webview runtime version (WebKitGTK, WebView2, or WKWebView) if known.
- **Vulnerability summary and impact:** What security boundary is crossed (for example, renderer-to-shell escape, IPC validation bypass, TLS/origin spoofing, local secret exposure, updater verification bypass, or extension privilege escalation).
- **Minimal reproduction steps or proof of concept:** Step-by-step instructions, sample HTML/URL/input, or minimal test case.
- **Redacted diagnostics (optional):** If attaching logs, ensure you do not include personal passwords, cookies, tokens, or sensitive URLs.

## Supported Versions

Security fixes are delivered to the latest signed stable release line only. Users should keep automatic updates enabled and keep their operating system webview engine updated (see [Engine Security & Currency Policy](docs/engine-security.md)).

| Version | Supported | Notes |
| --- | --- | --- |
| Latest signed stable release (`1.0.x+` after hardened release publication) | **Yes** | Receives security updates, signed update manifests (`latest.json` + `latest.json.sig`), and upstream engine requalification. |
| Unsigned legacy releases (including pre-hardened `v1.0.9`) | **No** | Pre-hardened releases lack mandatory signature/sequence/expiry verification and cannot receive signed emergency pause or extension kill-switch policies. Upgrade to the latest signed release. |
| Development / unsigned CI test builds | **No** | Not intended for production browsing. |

## Response and Remediation Targets

We track security reports against the following target timelines (aligned with [docs/engine-security.md](docs/engine-security.md)):

| Milestone | Critical / Actively Exploited (SEV-0) | High / Standard Security Issue (SEV-1 / SEV-2) |
| --- | --- | --- |
| **Initial acknowledgment** | Within **24 hours** (maximum 48 hours) | Within **48 hours** |
| **Initial triage & severity confirmation** | Within **24 hours** | Within **3 business days** |
| **Containment (update pause / extension kill-switch) & patch release** | Within **48 hours** | Within **7 days** (or next scheduled security release for low-severity hardening) |
| **Coordinated public disclosure** | After a patched release is available (default **90-day** ceiling, or earlier by mutual agreement once users can update) | Default **90-day** disclosure window from report date |

If an upstream webview engine vulnerability has no vendor fix available within the SLA, we will document the limitation and, for critical issues, suspend distribution for the affected platform until a patched runtime is available.

## Scope

### In Scope

- Nimble Browser shell, Tauri/Wry integration, and process/sandbox configuration ([docs/threat-model.md](docs/threat-model.md))
- IPC commands, isolated-world native script handlers, and internal pages (`nimble://`, `about:settings`, internal loopback fixture; [docs/ipc-inventory.md](docs/ipc-inventory.md))
- Web security model enforcement (URL/scheme handling, popups, downloads, TLS interstitials, HSTS, UI spoofing defenses)
- Local data protection (OS keyring password vault, encrypted Linux cookie stores, profile permissions, private browsing isolation, diagnostic redaction; [docs/local-data-protection.md](docs/local-data-protection.md))
- Built-in extensions (`BetterMarks` permission enforcement, sandboxed iframe bridge, Linux `libnimble_procname.so`; [docs/extensions-security.md](docs/extensions-security.md))
- Signed updater client/publisher, standalone installers (`installer.sh`, `installer.ps1`), and release CI/supply-chain integrity ([docs/signing.md](docs/signing.md), [docs/supply-chain.md](docs/supply-chain.md))

### Out of Scope

- Vulnerabilities purely in third-party websites visited inside Nimble
- Upstream vulnerabilities solely inside WebKitGTK, Apple WebKit/WKWebView, or Microsoft Edge WebView2 that do not involve Nimble's integration or configuration (please also report those to the upstream vendor, though you may notify us if Nimble-specific mitigation is needed)
- Volumetric denial-of-service against GitHub Releases or third-party infrastructure
- Social engineering, phishing, or physical-access attacks against an already-unlocked user session
- Automated scanner output without a concrete, reproducible impact

## Safe Harbor and Recognition

We welcome good-faith security research. If you act in good faith, avoid accessing or modifying data belonging to other users, avoid degrading third-party services, and give us a reasonable opportunity to remediate before public disclosure, we will not pursue legal action against your research.

Nimble Browser is currently a solo-maintained open-source project and does **not** yet offer a cash bug bounty program (see [docs/release-readiness.md](docs/release-readiness.md) for our bug-bounty evaluation criteria). With your permission, we are glad to credit valid security disclosures in release notes and GitHub Security Advisories (and request a CVE where appropriate).

## Related Security Documentation

- [Threat Model](docs/threat-model.md)
- [Engine Security & Currency Policy](docs/engine-security.md)
- [Release Signing & Update Operations](docs/signing.md)
- [Emergency Patch Runbook](docs/emergency-patch-runbook.md)
- [Supply Chain & Release Evidence](docs/supply-chain.md)
- [Privacy Policy](README.md#privacy-policy)
