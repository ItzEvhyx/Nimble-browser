# Nimble Browser

<p align="center">
  <strong>A lightweight, keyboard-first desktop browser built for speed, privacy, and local development.</strong><br>
  Floating glass controls, isolated workspaces, built-in ad blocking, and native performance for Linux, macOS, and Windows.
</p>

<p align="center">
  <strong>Latest stable release: v1.0.9</strong>
</p>

<p align="center">
  <a href="#about">About</a> ·
  <a href="#showcase">Showcase</a> ·
  <a href="#features">Features</a> ·
  <a href="#goals">Goals</a> ·
  <a href="#installation">Install</a> ·
  <a href="#updating">Update</a> ·
  <a href="#uninstalling">Uninstall</a> ·
  <a href="#permissions">Permissions</a> ·
  <a href="#troubleshooting">Troubleshooting</a> ·
  <a href="#privacy-policy">Privacy</a> ·
  <a href="SECURITY.md">Security</a>
</p>

---

## About

**Nimble Browser** is a standalone desktop browser built with **Tauri 2**, **Rust**, and native system webviews (**WebKitGTK 4.1** on Linux, **WKWebView** on macOS, **WebView2** on Windows). Designed from day one to stay lean and stay out of your way, Nimble pairs a monochrome interface with keyboard-driven navigation so everyday browsing and `localhost` development live comfortably in one window.

![Nimble local-first architecture pillars: Lightweight & Fast, Shields & Local Vault, Keyboard & Dev Ready](.github/assets/readme/nimble-monochrome-pillars.svg)

## Showcase

### Edge-to-edge browsing with floating glass controls

![Nimble Browser new tab over a custom wallpaper with floating command bar](.github/assets/readme/nimble-home-dark.jpg)

Start on a quiet, ad-free canvas with custom wallpapers. Press `Alt+S` (`Cmd+S` on macOS) or `Ctrl+L` to summon the floating command bar, jump to a site, search with Google, Brave, DuckDuckGo, or Bing, or open a `localhost` port directly.

### Workspaces, Quick Sites, and visual bookmarks

<table>
  <tr>
    <td width="34%" valign="top">
      <img src=".github/assets/readme/nimble-sidebar-workspaces.png" alt="Nimble sidebar showing Quick Sites and Personal, Dev, and Disposable Workspaces" />
      <p><strong>Quick Sites &amp; Workspaces</strong><br>Pin favorite sites and separate Personal, Dev, and Disposable tab sessions.</p>
    </td>
    <td width="66%" valign="top">
      <img src=".github/assets/readme/nimble-bettermarks.jpg" alt="BetterMarks visual bookmark manager inside Nimble Browser" />
      <p><strong>Built-in BetterMarks</strong><br>Organize bookmarks into visual categories with custom backgrounds, fonts, import/export, and global keyboard shortcuts.</p>
    </td>
  </tr>
</table>

### Focused floating popups

<table>
  <tr>
    <td width="33%" valign="top">
      <img src=".github/assets/readme/nimble-quick-settings.png" alt="Nimble Quick Settings menu with zoom, private window, task manager, and inspector" />
      <p><strong>Quick Settings</strong><br>One-click access to Private windows, Zoom, Save page, QR sharing, Task Manager, and Web Inspector.</p>
    </td>
    <td width="33%" valign="top">
      <img src=".github/assets/readme/nimble-downloads-popup.png" alt="Nimble recent download history floating popup" />
      <p><strong>Live Downloads</strong><br>Track active progress, speed, and ETA in a compact popover or full 7-day history view.</p>
    </td>
    <td width="33%" valign="top">
      <img src=".github/assets/readme/nimble-extensions-popup.png" alt="Nimble Extensions popover showing BetterMarks and its shortcut" />
      <p><strong>Extensions</strong><br>Built-in extension host starting with BetterMarks, with instant keyboard triggers.</p>
    </td>
  </tr>
</table>

### Clean, local-first Settings

![Nimble Settings Appearance screen with Dark and Light theme previews](.github/assets/readme/nimble-settings-appearance.png)

Configure **On startup**, **Appearance**, **Search engines**, **Shields & Custom Filter Rules**, **Privacy & Site Permissions**, **Performance & Tab Sleep**, **Passwords**, **Spellcheck & Translation**, **Downloads**, **Accessibility & Fonts**, and **Custom Keyboard Shortcuts** — all saved locally on your device.

## Features

- **Floating controls** — Nimble Floating uses Liquid Glass by default for a clearer view with reflective edges. Choose Frosted Glass for a softer blur. Both work with light and dark themes. Private windows stay dark.
- **Vertical tabs** — Use the button to the left of **New tab** to hide tab names. Use the same button above the plus icon to bring them back.
- **Linux appearance** — In **Settings → Appearance → General**, request dark mode on websites that follow the system theme.
- **Workspaces & Quick Sites** — Group tabs into named workspaces (including a Disposable mode) and keep pinned Quick Sites one click away.
- **Nimble Shields & Custom Filter Rules** — Built-in on-device EasyList-style ad/tracker blocking compiled natively into the content blocker, plus per-site toggles and EasyList/cosmetic CSS custom rules (`||domain^`, `##.selector`, `@@||allow^`).
- **Customizable Keyboard Shortcuts** — Remap browser shortcuts directly in **Settings → Shortcuts** with conflict detection, `Ctrl+Tab` / `Ctrl+Shift+Tab` fast tab cycling, instant Quick Settings hint sync, and one-click reset.
- **Built-in BetterMarks** — Visual category-based bookmark manager with custom backgrounds, typography, JSON import/export, and remappable shortcuts.
- **Local Spellcheck & Highlight Translation** — Built-in offline spellcheck with red squiggly underlines and top-of-context-menu spelling corrections, plus right-click translation for highlighted text (or your own local LibreTranslate endpoint).
- **Persistent PDF Reader** — Built-in dark/light PDF viewer that remembers your exact page, scroll position, and zoom level when switching tabs. Use Ctrl+F (⌘F on Mac) to search embedded text, then Enter or Shift+Enter to move between results. Search runs locally on the first 2,000 pages of PDFs up to 128 MiB. Image-only scans require OCR.
- **Encrypted Password Vault** — Local AES-256-GCM encryption. See the keyring and migration guidance below.
- **Performance & Developer Tools** — Automatic idle tab sleeping with host exclusions, live CPU/RAM **Task Manager**, Split View, docked/detached **Web Inspector**, and first-class `localhost` / port support.

## Goals

1. **Keep browsing lightweight.** Launch quickly, restore background tabs lazily on demand, sleep idle tabs automatically, and expose live memory/CPU telemetry in the Task Manager.
2. **Make local development effortless.** Jump directly to `localhost:PORT`, run web apps side by side in Split View, and inspect pages with native Web Inspector.
3. **Stay local-first and private.** Zero telemetry, zero sponsored new-tab feeds, on-device content blocking, and local credential encryption.
4. **Separate browser controls from untrusted web pages.** Run the trusted browser shell and webpage content in isolated webviews with tightly scoped native commands.

## Installation

Prebuilt desktop installers and archives are published on [GitHub Releases](https://github.com/ItzEvhyx/Nimble-browser/releases) — no Rust, Node.js, or terminal required.

### Download native installer (recommended — no terminal or `minisign` required)

Direct downloads always point to the latest release and provide a trusted native installation path with a graphical setup experience, OS-native signature/package verification, first-launch welcome & Floating Mode setup guide, and cryptographically signed in-app updates via the embedded Tauri updater public key.

| Platform | Direct download | Notes |
| --- | --- | --- |
| **Windows** (x64) | [**Nimble-Setup-x64.exe**](https://github.com/ItzEvhyx/Nimble-browser/releases/latest/download/Nimble-Setup-x64.exe) | Per-user installation wizard for Windows 10 & 11 (no admin prompt required; automatically installs WebView2 Runtime if missing, and includes native built-in PDF viewing). Adds a Start Menu shortcut and registers **Nimble** in **Settings → Apps → Installed apps**, **Control Panel**, and **Default apps**. Verify with `Get-FileHash` and `Get-AuthenticodeSignature` before running. |
| **macOS** (Apple Silicon & Intel) | [**Nimble-macOS.dmg**](https://github.com/ItzEvhyx/Nimble-browser/releases/latest/download/Nimble-macOS.dmg) | Universal `.dmg` (or download [Apple Silicon](https://github.com/ItzEvhyx/Nimble-browser/releases/latest/download/Nimble-macOS-AppleSilicon.dmg) / [Intel](https://github.com/ItzEvhyx/Nimble-browser/releases/latest/download/Nimble-macOS-Intel.dmg)). Open the disk image and drag **Nimble** into **Applications** so it appears in Launchpad, Spotlight, and **System Settings**. Keep macOS Gatekeeper enabled; see [macOS verification](#macos-code-signing-and-gatekeeper-verification) for signing status and verification commands. |
| **Linux** (Debian / Ubuntu) | [**Nimble-Linux-x64.deb**](https://github.com/ItzEvhyx/Nimble-browser/releases/latest/download/Nimble-Linux-x64.deb) · [**Nimble-Linux-arm64.deb**](https://github.com/ItzEvhyx/Nimble-browser/releases/latest/download/Nimble-Linux-arm64.deb) | Double-click to install via your Software Center (or run `sudo apt install ./Nimble-Linux-x64.deb` — pulls WebKitGTK 4.1, GTK 3, and recommended PDF/media packages automatically). Verify against the published `.sha256` / `SHA256SUMS.txt` and release GPG signatures. Arch, Fedora, and other distros can use the verified terminal installer below. |

### Install via terminal (optional — requires `minisign`)

The terminal installers download versioned standalone archives (`.tar.gz` / `.zip`) from [GitHub Releases](https://github.com/ItzEvhyx/Nimble-browser/releases) over HTTPS (including redirects), validate repository and release-tag metadata, and **mandatorily require** both a `.sha256` checksum and a version-bound detached `.sig` signature (produced by `tauri signer sign --app-version`) before extraction. Both `installer.sh` and `installer.ps1` verify the `.sig` with `minisign` against the provisioned updater public key and require the authenticated trusted comment's `version:` field to match the exact requested release tag — failing closed if the signature, `minisign`, checksum, or OS signature approval is unavailable or mismatched (including on the explicit `--version` / `-Version` path when GitHub API metadata lookup fails). You can also download the installer script first to inspect it before running.

#### Required verification dependencies

Install **`minisign`** before running `installer.sh` or `installer.ps1`:

| Platform | Required verification tools | Install `minisign` |
| --- | --- | --- |
| **Linux** | `curl`, `tar`, `sha256sum` (or `shasum`), `base64`, **`minisign`** | Arch: `sudo pacman -S minisign` · Debian/Ubuntu: `sudo apt install minisign` · Fedora: `sudo dnf install minisign` |
| **macOS** | `curl`, `tar`, `shasum`, `base64`, **`minisign`**, `codesign`, `spctl` | Homebrew: `brew install minisign` |
| **Windows** | PowerShell 5.1+ / 7+ (`Get-FileHash`, `Get-AuthenticodeSignature`), **`minisign`** on `PATH` | `winget install jedisct1.minisign` · `scoop install minisign` · `choco install minisign` |

#### Linux (x86_64 & ARM64)

Run the one-line installer in Bash, Zsh, or Fish:

```bash
curl -fsSL https://raw.githubusercontent.com/ItzEvhyx/Nimble-browser/main/installer.sh | bash
```

This downloads the latest Nimble release archive over HTTPS, requires a valid `.sha256` checksum and a mandatory version-bound `.sig` verified with `minisign` against the provisioned updater public key (checking that the authenticated trusted `version:` matches the release tag), checks archive safety and ELF format before installation, installs `nimble` into `~/.local/bin`, registers hicolor app icons, and adds a **Nimble** desktop launcher (`~/.local/share/applications/nimble.desktop`).

**Runtime library prerequisites (if not already installed on your distro):**

| Distribution | Command |
| --- | --- |
| **Arch / CachyOS / Manjaro** | `sudo pacman -S webkit2gtk-4.1 gtk3 poppler minisign` |
| **Ubuntu / Debian / Pop!_OS** | `sudo apt install libwebkit2gtk-4.1-0 libgtk-3-0 poppler-utils minisign` |
| **Fedora** | `sudo dnf install webkit2gtk4.1 gtk3 poppler-utils minisign` |

#### macOS (Apple Silicon & Intel)

Open Terminal (with `minisign` installed) and run:

```bash
curl -fsSL https://raw.githubusercontent.com/ItzEvhyx/Nimble-browser/main/installer.sh | bash
```

This downloads the release archive over HTTPS, requires a valid `.sha256` checksum and a mandatory version-bound `.sig` verified with `minisign` against the provisioned updater public key (exact trusted `version:` match), checks archive entries before extraction, verifies `Nimble.app` with `codesign --verify --deep --strict`, hardened runtime inspection, `Info.plist` version matching, and `spctl --assess --type execute` while preserving macOS quarantine attributes, then installs `Nimble.app` to `/Applications` (or `~/Applications` if `/Applications` is not writable), registers it with LaunchServices, and installs a `nimble` CLI launcher into `~/.local/bin`.

#### Windows (x64)

Open PowerShell (with `minisign` on `PATH`) and run:

```powershell
irm https://raw.githubusercontent.com/ItzEvhyx/Nimble-browser/main/installer.ps1 | iex
```

This downloads the release ZIP over TLS 1.2+ HTTPS (enforcing HTTPS on redirects), requires a valid `.sha256` checksum and a mandatory version-bound `.sig` verified with `minisign` against the provisioned updater public key (exact trusted `version:` match), inspects ZIP entries before extraction, verifies the PE header, binary version, and Windows Authenticode signature on `nimble.exe` (and on the Microsoft WebView2 bootstrapper if needed), installs `nimble.exe` into `%USERPROFILE%\.local\bin`, adds that directory to your user `PATH`, creates a **Nimble** Start Menu shortcut, and registers **Nimble** in Windows **Settings → Apps → Installed apps**, **Control Panel**, and **Default apps**.

#### Verification, legacy release limitation, and current signing status

- **Mandatory version-bound archive signatures (no legacy unsigned fallback):** Both `installer.sh` and `installer.ps1` require a matching `.sig` file (signed with `tauri signer sign --app-version`) alongside `.sha256` for every `.tar.gz` and `.zip` archive, verify it with `minisign` against the provisioned updater public key, and require the authenticated trusted comment's `version:` field to match the exact requested release tag. Older/legacy releases published without version-bound `.tar.gz.sig` / `.zip.sig` assets are **intentionally rejected** and cannot be installed via `installer.sh` or `installer.ps1` — even when passing `--version` / `-Version` or when GitHub API metadata lookup fails.
- **Trusted native installation recommended:** For most users (and on machines where installing `minisign` is undesirable), use the native platform installers above (`Nimble-Setup-x64.exe`, `Nimble-macOS.dmg`, or `.deb`), which rely on native OS trust verification (Authenticode, Apple Developer ID / notarization / Gatekeeper, or APT/dpkg with release checksums and GPG signatures) and receive signed in-app updates automatically.
- **OS signing not yet provisioned in public CI:** Until production Apple Developer / notarization certificates and a Windows Authenticode certificate are provisioned in release CI, `installer.sh` (on macOS) and `installer.ps1` (on Windows) will fail closed on unsigned builds rather than bypassing Gatekeeper or Authenticode. Do not clear quarantine attributes or bypass OS security prompts; build from source locally if you need to test before signed releases are published.
- **Bootstrap script trust:** Piping a remote script directly into a shell trusts the HTTPS origin serving that script. For higher assurance, inspect the script from a pinned release tag, use a verified native installer, or build from source.

### Build from source

Requires stable **Rust**, **Node.js 22+**, and the [Tauri v2 prerequisites](https://v2.tauri.app/start/prerequisites/) for your OS:

```bash
git clone https://github.com/ItzEvhyx/Nimble-browser.git
cd Nimble-browser
npm ci
npm run tauri -- dev
```

To build and install a local Linux release binary directly:

```bash
npm run tauri -- build --no-bundle
./scripts/install-local-release.sh
```

## Updating

Nimble automatically checks for signed updates in the background and shows an **in-app update banner** whenever a new version is available — click **Update & Restart** to upgrade immediately or **Later** to skip. You can also check manually anytime under **Settings → About Nimble → Check for updates**.

You can also update via the direct native installers above or by re-running the terminal installer (requires `minisign`), which applies the same HTTPS, SHA-256, mandatory version-bound `.sig`, archive safety, and OS signature checks while preserving local profiles, workspaces, bookmarks, passwords, and settings:

- **Linux & macOS:**
  ```bash
  curl -fsSL https://raw.githubusercontent.com/ItzEvhyx/Nimble-browser/main/installer.sh | bash
  ```
- **Windows (PowerShell):**
  ```powershell
  irm https://raw.githubusercontent.com/ItzEvhyx/Nimble-browser/main/installer.ps1 | iex
  ```

To install or pin a specific version tag:

```bash
curl -fsSL https://raw.githubusercontent.com/ItzEvhyx/Nimble-browser/main/installer.sh | bash -s -- --version v1.0.9
```
```powershell
.\installer.ps1 -Version v1.0.9
```

## Uninstalling

No terminal is required on Windows, macOS, or user-space Linux installs. You can also uninstall directly from inside Nimble via **Settings → System & reset → Uninstall Nimble…** (with an option to keep or remove your local browsing profile).

- **Windows:** Open **Settings → Apps → Installed apps** (or **Control Panel → Programs and Features**), select **Nimble**, and click **Uninstall**. Works whether you installed via `Nimble-Setup-x64.exe`, `.msi`, `installer.ps1`, or the portable archive.
- **macOS:** Quit Nimble (`Cmd + Q`), open **Finder → Applications**, and drag **Nimble** to the **Trash** (or remove it from **System Settings → General → Storage → Applications**), or use **Settings → System & reset → Uninstall Nimble…**.
- **Linux:** For `.deb` installs, remove Nimble from your Software Center or run `sudo apt remove nimble`. For `installer.sh` installs, use **Settings → System & reset → Uninstall Nimble…** or run:
  ```bash
  curl -fsSL https://raw.githubusercontent.com/ItzEvhyx/Nimble-browser/main/installer.sh | bash -s -- --uninstall
  ```
  *(Pass `--purge` to also delete local browsing profile data.)*

## Permissions

### Making Nimble your default browser

- **Linux:** Open **Settings → System & reset → Set as default** inside Nimble, or run:
  ```bash
  xdg-settings set default-web-browser nimble.desktop
  ```
  *(Requires `~/.local/share/applications/nimble.desktop`, created automatically by `installer.sh`.)*
- **macOS:** Open **System Settings → Desktop & Dock → Default web browser** and choose **Nimble**.
- **Windows:** Open **Settings → Apps → Default apps**, select **Nimble**, and assign `.html`, `HTTP`, and `HTTPS`.

### OS keyring & site permissions

- **Password vault** — Saving logins requires an available OS credential store. Nimble uses Secret Service on Linux, Keychain on macOS and Credential Manager on Windows. If the vault appears empty after an upgrade, unlock your original keyring and restart Nimble. Keep both the vault and any existing `.vault.key` file until migration succeeds. Deleting the only working key can permanently lock you out.
- **Site permissions** — Review and reset saved decisions in **Settings → Privacy & security**. Rules are scoped to scheme, host and port. Support for camera, microphone, location, notifications and clipboard prompts varies by engine. Autoplay and popups have separate controls.

## Troubleshooting

### `nimble: command not found` after installing

Make sure `~/.local/bin` (Linux/macOS) is on your `PATH`, then open a new terminal:

- **Bash:** `echo 'export PATH="$HOME/.local/bin:$PATH"' >> ~/.bashrc && source ~/.bashrc`
- **Zsh:** `echo 'export PATH="$HOME/.local/bin:$PATH"' >> ~/.zshrc && source ~/.zshrc`
- **Fish:** `set -Ua fish_user_paths ~/.local/bin`

On **Windows**, close and reopen PowerShell after installing so the updated user `PATH` takes effect.

### Linux: missing `libwebkit2gtk-4.1.so.0` or blank window on NVIDIA / Wayland

- If launching `nimble` prints a missing shared library error, install WebKitGTK 4.1 using the distro command in [Installation](#linux-x86_64--arm64).
- On certain NVIDIA + Wayland setups where WebKitGTK's DMABUF renderer flickers or shows a blank pane, launch with:
  ```bash
  WEBKIT_DISABLE_DMABUF_RENDERER=1 nimble
  ```

### macOS: code signing and Gatekeeper verification

Nimble's standalone macOS installer preserves `com.apple.quarantine` and requires a valid code signature, hardened runtime, and Gatekeeper approval (`spctl`). You can verify an installed or extracted bundle manually:

```bash
codesign --verify --deep --strict --verbose=2 /Applications/Nimble.app
spctl --assess --type execute --verbose /Applications/Nimble.app
```

Do not strip quarantine attributes or bypass Gatekeeper warnings to run an unverified binary. Until signed and notarized macOS production releases are published, build from source locally instead.

### Windows: checksum and Authenticode verification

Official releases publish matching `.sha256` / `SHA256SUMS.txt` checksums, and `installer.ps1` verifies both the archive SHA-256 checksum and the Windows Authenticode signature on `nimble.exe` before installing. You can verify a downloaded installer or binary manually:

```powershell
Get-FileHash .\Nimble-Setup-x64.exe -Algorithm SHA256
Get-AuthenticodeSignature .\Nimble-Setup-x64.exe
```

Do not override SmartScreen warnings or disable PowerShell script execution policies to run unsigned builds. Until production Authenticode signing is provisioned in release CI, build from source locally instead.

## Privacy Policy

Nimble does not send usage analytics, installation identifiers or crash reports. Websites and services can see your IP address, request time and standard headers. They apply their own privacy policies.

- **On this device** — Nimble stores regular browsing history, tabs, workspaces, Quick Sites, BetterMarks, settings and download records locally. These records and website storage such as IndexedDB can contain readable personal data. Nimble removes recognized credentials from saved URLs, but sites can put sensitive information in other parts of a URL or page title.
- **Cookies** — On Linux, Nimble encrypts saved cookies using a separate key in the OS keyring. It saves session cookies only when session recovery is enabled. If the keyring is unavailable, sites may ask you to sign in again. Unlock the original keyring and restart Nimble. Older JSON, SQLite or text cookie files can remain readable until migration succeeds. Windows and macOS use their native web engines for cookie storage.
- **Saved logins** — Nimble encrypts saved logins locally and requires the OS keyring for new saves. Earlier versions could store a plaintext key in `.vault.key`. Nimble checks that the key opens the vault and verifies the keyring copy before removing the matching file. An old key file can remain if migration fails. Anyone who can read both files may recover your logins.
- **Automatic connections** — About three seconds after each regular window starts, Nimble checks GitHub Releases for a signed manifest and its signature. The check sends no browsing history or installation ID. Private and app windows skip it. Startup can also restore sites and refresh Quick Sites icons.
- **Browsing** — Websites may load third-party resources. Nimble’s own icon requests go directly to sites. Submitted searches go to your chosen provider. Translate sends up to 4,000 selected characters and the target language to Google Translate in the request URL or to your LibreTranslate endpoint in the request body. BetterMarks can load Google Fonts, fetch bookmark icons and download backgrounds you select. Downloads, PDF viewing and saving pages can contact the source again.
- **Private windows** — These share a separate session. Nimble excludes private visits from regular history, Quick Sites and session restore. The session’s site data, permissions and download list are discarded on normal close of the last private window. Downloads and bookmark edits can remain. Linux PDF previews use temporary files that can survive a crash. Websites, networks and OS records such as DNS caches and crash dumps can still reveal activity.
- **Controls** — Review permissions under **Settings → Privacy & security**. Use `Ctrl+Shift+Del` to clear browsing data. Clearing download records leaves saved files on disk.

See the [network inventory and verification limits](docs/network-inventory.md).

Read the full Privacy Policy and Legal Terms anytime inside Nimble under **Settings → About Nimble**. To report a security vulnerability privately, see [SECURITY.md](SECURITY.md). For privacy inquiries, security reports, or feedback, contact **[subayhvhan@gmail.com](mailto:subayhvhan@gmail.com)**.

## License

[MIT License](LICENSE)
