# Nimble Browser

<p align="center">
  <strong>A lightweight, keyboard-first desktop browser built for speed, privacy, and local development.</strong><br>
  Clear glass controls, isolated workspaces, built-in ad blocking, and native performance for Linux, macOS, and Windows.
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
  <a href="#privacy-policy">Privacy</a>
</p>

---

## About

**Nimble Browser** is a standalone desktop browser built with **Tauri 2**, **Rust**, and native system webviews (**WebKitGTK 4.1** on Linux, **WKWebView** on macOS, **WebView2** on Windows). Designed from day one to stay lean and stay out of your way, Nimble pairs a monochrome Clear Glass interface with keyboard-driven navigation so everyday browsing and `localhost` development live comfortably in one window.

![Nimble local-first architecture pillars: Lightweight & Fast, Shields & Local Vault, Keyboard & Dev Ready](.github/assets/readme/nimble-monochrome-pillars.svg)

## Showcase

### Edge-to-edge browsing with Clear Glass controls

![Nimble Browser new tab over a custom wallpaper with floating Clear Glass command bar](.github/assets/readme/nimble-home-dark.jpg)

Start on a quiet, ad-free canvas with custom wallpapers. Press `Alt+S` (`Cmd+S` on macOS) or `Ctrl+L` to summon the floating Clear Glass command bar, jump to a site, search with Google, Brave, DuckDuckGo, or Bing, or open a `localhost` port directly.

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

![Nimble Settings Appearance screen with Clear Glass Dark and Light theme previews](.github/assets/readme/nimble-settings-appearance.png)

Configure **On startup**, **Appearance** (Clear Glass Dark & Light previews, with Frosted Glass and Liquid Glass planned), **Search engines**, **Shields & Custom Filter Rules**, **Privacy & Site Permissions**, **Performance & Tab Sleep**, **Passwords**, **Spellcheck & Translation**, **Downloads**, **Accessibility & Fonts**, and **Custom Keyboard Shortcuts** — all saved locally on your device.

## Features

- **Clear Glass Chrome & Theme Modes** — Crisp Dark and Light themes with translucent floating controls; **Private windows** always stay in dark mode with isolated ephemeral sessions.
- **Workspaces & Quick Sites** — Group tabs into named workspaces (including a Disposable mode) and keep pinned Quick Sites one click away.
- **Nimble Shields & Custom Filter Rules** — Built-in on-device EasyList-style ad/tracker blocking compiled natively into the content blocker, plus per-site toggles and EasyList/cosmetic CSS custom rules (`||domain^`, `##.selector`, `@@||allow^`).
- **Customizable Keyboard Shortcuts** — Remap browser shortcuts directly in **Settings → Shortcuts** with conflict detection, `Ctrl+Tab` / `Ctrl+Shift+Tab` fast tab cycling, instant Quick Settings hint sync, and one-click reset.
- **Built-in BetterMarks** — Visual category-based bookmark manager with custom backgrounds, typography, JSON import/export, and remappable shortcuts.
- **Local Spellcheck & Highlight Translation** — Built-in offline spellcheck with red squiggly underlines and top-of-context-menu spelling corrections, plus right-click translation for highlighted text (or your own local LibreTranslate endpoint).
- **Persistent PDF Reader** — Built-in dark/light PDF viewer that remembers your exact page, scroll position, and zoom level when switching tabs.
- **Encrypted Password Vault** — Locally encrypted AES-256-GCM credentials protected by your operating system's keyring.
- **Performance & Developer Tools** — Automatic idle tab sleeping with host exclusions, live CPU/RAM **Task Manager**, Split View, docked/detached **Web Inspector**, and first-class `localhost` / port support.

## Goals

1. **Keep browsing lightweight.** Launch quickly, restore background tabs lazily on demand, sleep idle tabs automatically, and expose live memory/CPU telemetry in the Task Manager.
2. **Make local development effortless.** Jump directly to `localhost:PORT`, run web apps side by side in Split View, and inspect pages with native Web Inspector.
3. **Stay local-first and private.** Zero telemetry, zero sponsored new-tab feeds, on-device content blocking, and OS-keyring encrypted credential storage.
4. **Separate browser controls from untrusted web pages.** Run the trusted browser shell and webpage content in isolated webviews with tightly scoped native commands.

## Installation

Prebuilt desktop installers and archives are published on [GitHub Releases](https://github.com/ItzEvhyx/Nimble-browser/releases) — no Rust, Node.js, or terminal required.

### Download installer (recommended — no terminal required)

Direct downloads always point to the latest release and include a graphical setup experience, first-launch welcome & Floating Mode setup guide, and signed in-app updates.

| Platform | Direct download | Notes |
| --- | --- | --- |
| **Windows** (x64) | [**Nimble-Setup-x64.exe**](https://github.com/ItzEvhyx/Nimble-browser/releases/latest/download/Nimble-Setup-x64.exe) | Per-user installation wizard for Windows 10 & 11 (no admin prompt required; automatically installs WebView2 Runtime if missing, and includes native built-in PDF viewing). Adds a Start Menu shortcut and registers **Nimble** in **Settings → Apps → Installed apps**, **Control Panel**, and **Default apps**. |
| **macOS** (Apple Silicon & Intel) | [**Nimble-macOS.dmg**](https://github.com/ItzEvhyx/Nimble-browser/releases/latest/download/Nimble-macOS.dmg) | Universal `.dmg` (or download [Apple Silicon](https://github.com/ItzEvhyx/Nimble-browser/releases/latest/download/Nimble-macOS-AppleSilicon.dmg) / [Intel](https://github.com/ItzEvhyx/Nimble-browser/releases/latest/download/Nimble-macOS-Intel.dmg)). Open the disk image and drag **Nimble** into **Applications** so it appears in Launchpad, Spotlight, and **System Settings**. See [macOS Gatekeeper troubleshooting](#macos-unverified-developer-or-gatekeeper-warning) if blocked on first launch. |
| **Linux** (Debian / Ubuntu) | [**Nimble-Linux-x64.deb**](https://github.com/ItzEvhyx/Nimble-browser/releases/latest/download/Nimble-Linux-x64.deb) · [**Nimble-Linux-arm64.deb**](https://github.com/ItzEvhyx/Nimble-browser/releases/latest/download/Nimble-Linux-arm64.deb) | Double-click to install via your Software Center (or run `sudo apt install ./Nimble-Linux-x64.deb` — pulls WebKitGTK 4.1, GTK 3, and recommended PDF/media packages automatically). Arch, Fedora, and other distros can use the one-line terminal installer below. |

### Install via terminal (optional)

The terminal installers download prebuilt archives from [GitHub Releases](https://github.com/ItzEvhyx/Nimble-browser/releases) and verify their SHA-256 checksums.

#### Linux (x86_64 & ARM64)

Run the one-line installer in Bash, Zsh, or Fish:

```bash
curl -fsSL https://raw.githubusercontent.com/ItzEvhyx/Nimble-browser/main/installer.sh | bash
```

This downloads the latest Nimble release binary, verifies its SHA-256 checksum, installs `nimble` into `~/.local/bin`, registers hicolor app icons, and adds a **Nimble** desktop launcher (`~/.local/share/applications/nimble.desktop`).

**Runtime library prerequisites (if not already installed on your distro):**

| Distribution | Command |
| --- | --- |
| **Arch / CachyOS / Manjaro** | `sudo pacman -S webkit2gtk-4.1 gtk3 poppler` |
| **Ubuntu / Debian / Pop!_OS** | `sudo apt install libwebkit2gtk-4.1-0 libgtk-3-0 poppler-utils` |
| **Fedora** | `sudo dnf install webkit2gtk4.1 gtk3 poppler-utils` |

#### macOS (Apple Silicon & Intel)

Open Terminal and run:

```bash
curl -fsSL https://raw.githubusercontent.com/ItzEvhyx/Nimble-browser/main/installer.sh | bash
```

This installs `Nimble.app` to `/Applications` (or `~/Applications` if `/Applications` is not writable), clears the download quarantine attribute, registers it with LaunchServices, and installs a `nimble` CLI launcher into `~/.local/bin`.

#### Windows (x64)

Open PowerShell and run:

```powershell
irm https://raw.githubusercontent.com/ItzEvhyx/Nimble-browser/main/installer.ps1 | iex
```

This installs `nimble.exe` into `%USERPROFILE%\.local\bin`, adds that directory to your user `PATH`, creates a **Nimble** Start Menu shortcut, and registers **Nimble** in Windows **Settings → Apps → Installed apps**, **Control Panel**, and **Default apps**.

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

You can also update via the direct installers above or by re-running the terminal installer (all profiles, workspaces, bookmarks, passwords, and settings are preserved):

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

- **Password Vault:** Nimble stores its vault master key in your OS keyring (Secret Service / `gnome-keyring` / KWallet on Linux, Keychain on macOS, Credential Manager on Windows). On minimal Linux window managers without a keyring daemon, Nimble falls back to a `0600` user-only key file inside your local profile directory.
- **Camera, Microphone, Location, Notifications, Autoplay & Popups:** Websites must request access explicitly; all per-site rules can be reviewed or revoked anytime under **Settings → Privacy & security**.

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

### macOS: "Unverified developer" or Gatekeeper warning

Because beta builds are not yet notarized with an Apple Developer certificate, macOS may block first launch:

1. Try opening **Nimble** once from **Applications**, then click **Done** (do not move to Trash).
2. Open **System Settings → Privacy & Security**, scroll to **Security**, and click **Open Anyway**.
3. If macOS says the app is *"damaged and can't be opened"*, clear the quarantine attribute in Terminal:
   ```bash
   xattr -cr /Applications/Nimble.app
   ```

### Windows: SmartScreen ("Windows protected your PC") or PowerShell script policy

- **Why SmartScreen may appear:** Microsoft Defender SmartScreen flags newly released indie `.exe` installers until they are signed with a paid Authenticode certificate (such as Azure Trusted Signing or an EV Code Signing certificate) and establish download reputation. Every official release is built transparently in public GitHub Actions and ships with matching `.sha256` / `SHA256SUMS.txt` checksums so you can verify file integrity before running:
  ```powershell
  Get-FileHash .\Nimble-Setup-x64.exe -Algorithm SHA256
  ```
- To proceed past SmartScreen on an unsigned build, click **More info → Run anyway** (or install via the PowerShell one-liner above).
- If PowerShell blocks running a downloaded `.ps1` file, run:
  ```powershell
  powershell -ExecutionPolicy Bypass -File .\installer.ps1
  ```

## Privacy Policy

Nimble Browser is built as a **local-first desktop browser**:

- **Zero Telemetry:** No analytics, crash beacons, or background usage tracking.
- **Local Storage Only:** Tabs, workspaces, history, Quick Sites, BetterMarks collections, downloads, and preferences stay strictly inside your local profile directory.
- **Encrypted Credentials:** Saved website logins are encrypted locally with AES-256-GCM backed by your OS keyring.
- **Direct Network Requests Only:** Nimble only contacts external servers when you navigate to a website, submit a search query to your chosen engine, or explicitly translate highlighted text (configurable to a local LibreTranslate endpoint in **Settings → Languages**).
- **Full Data Control:** Delete history, cookies, cached files, download records, site permissions, and uploaded wallpapers anytime via **Settings → Privacy & security** (`Ctrl+Shift+Del`).

Read the full Privacy Policy and Legal Terms anytime inside Nimble under **Settings → About Nimble**. For privacy inquiries, security reports, or feedback, contact **[subayhvhan@gmail.com](mailto:subayhvhan@gmail.com)**.

## License

[MIT License](LICENSE)
