# ![Nimble Browser](assets/readme/nimble-banner.svg)

<p align="center">
  <strong>A keyboard-first desktop browser for Linux.</strong><br>
  Everyday browsing and localhost development in one window.
</p>

<p align="center">
  <a href="#about">About</a> ·
  <a href="#goals">Goals</a> ·
  <a href="#showcase">Showcase</a> ·
  <a href="#run-locally">Run locally</a>
</p>

## About

Nimble is a standalone browser built with Tauri 2, Rust, and WebKitGTK, starting with CachyOS and other Arch-based Linux systems. It pairs a monochrome glass interface with keyboard-driven controls. Double-press `/` or `Super` to bring up the browser tools, then jump to a site, search, or open a local development server.

## Goals

- **Keep browsing lightweight.** Open quickly, load restored background tabs on demand, and measure memory use with realistic browsing sessions.
- **Make localhost easy to reach.** Support explicit ports, project shortcuts, and Web Inspector so a local app can sit in the next tab alongside its documentation.
- **Build for privacy.** Keep browsing data on the device, aim for zero telemetry, and keep the new-tab page free of ads, sponsored content, and feeds.
- **Keep website access separate from app controls.** Run the browser interface and web pages in separate webviews, with native app commands scoped to the interface.

See the [project requirements](requirements.md) for the full scope.

## Showcase

These illustrations mark where live screenshots will go.

| New tab | Browser tools |
| :-- | :-- |
| ![Illustrated Nimble new tab with the squirrel mark over a monochrome wallpaper](assets/readme/new-tab.svg) | ![Illustrated browser tools with a floating address bar pointed at localhost](assets/readme/browser-tools.svg) |
| Start with a quiet page and bring up the tools from the keyboard. | Open a URL, search, or jump straight to a local development server. |

| Tabs and sidebar | Downloads |
| :-- | :-- |
| ![Illustrated sidebar listing a local app, documentation, and a new tab](assets/readme/tabs.svg) | ![Illustrated downloads page with recent files and a search field](assets/readme/downloads.svg) |
| Move between an app, its documentation, and the rest of your tabs. | Find recent downloads in a dedicated history view. |

## Run locally

Install stable Rust and Node.js 22.12 or later, plus WebKitGTK 4.1 and the native libraries listed for your distribution in the [Tauri Linux prerequisites](https://v2.tauri.app/start/prerequisites/#linux).

```sh
git clone https://github.com/ItzEvhyx/Nimble-browser.git
cd Nimble-browser
npm ci
npm run tauri -- dev
```

## License

[MIT](LICENSE)
