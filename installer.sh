#!/usr/bin/env bash
# Nimble Browser automated installer / updater / uninstaller for Linux and macOS.
# Works across Bash, Zsh, and Fish terminals.
#
# Usage:
#   Install / Update: curl -fsSL https://raw.githubusercontent.com/ItzEvhyx/Nimble-browser/main/installer.sh | bash
#   Specific version: curl -fsSL https://raw.githubusercontent.com/ItzEvhyx/Nimble-browser/main/installer.sh | bash -s -- --version v1.0.5
#   Uninstall:        curl -fsSL https://raw.githubusercontent.com/ItzEvhyx/Nimble-browser/main/installer.sh | bash -s -- --uninstall

set -euo pipefail

REPO="ItzEvhyx/Nimble-browser"
FALLBACK_VERSION="v1.0.5"
PREFIX="${NIMBLE_PREFIX:-${HOME}/.local}"
BIN_DIR="${PREFIX}/bin"
BIN_PATH="${BIN_DIR}/nimble"
APPS_DIR="${XDG_DATA_HOME:-${HOME}/.local/share}/applications"
ICONS_DIR="${XDG_DATA_HOME:-${HOME}/.local/share}/icons/hicolor"

ACTION="install"
REQUESTED_VERSION=""
PURGE_DATA="0"
NO_LAUNCH="0"

while [ "$#" -gt 0 ]; do
    case "$1" in
        --uninstall|uninstall)
            ACTION="uninstall"
            ;;
        --purge)
            PURGE_DATA="1"
            ;;
        --no-launch)
            NO_LAUNCH="1"
            ;;
        --version)
            shift
            REQUESTED_VERSION="${1:-}"
            ;;
        --version=*)
            REQUESTED_VERSION="${1#*=}"
            ;;
        -h|--help)
            cat <<'EOF'
Nimble Browser Installer

Usage:
  installer.sh [options]

Options:
  --version <tag>   Install a specific release tag (e.g. v1.0.5)
  --no-launch       Do not automatically launch Nimble after installing
  --uninstall       Remove the Nimble binary, desktop launcher, and icons
  --purge           With --uninstall, also delete local Nimble profile data
  -h, --help        Show this help message
EOF
            exit 0
            ;;
        *)
            echo "Unknown option: $1" >&2
            exit 1
            ;;
    esac
    shift || true
done

OS="$(uname -s)"
ARCH="$(uname -m)"

case "${OS}" in
    Linux*)
        PLATFORM="linux"
        case "${ARCH}" in
            x86_64|amd64) ASSET_TARGET="x86_64-unknown-linux-gnu" ;;
            aarch64|arm64) ASSET_TARGET="aarch64-unknown-linux-gnu" ;;
            *)
                echo "Unsupported Linux architecture: ${ARCH}" >&2
                exit 1
                ;;
        esac
        ;;
    Darwin*)
        PLATFORM="macos"
        case "${ARCH}" in
            x86_64) ASSET_TARGET="x86_64-apple-darwin" ;;
            arm64|aarch64) ASSET_TARGET="aarch64-apple-darwin" ;;
            *)
                echo "Unsupported macOS architecture: ${ARCH}" >&2
                exit 1
                ;;
        esac
        ;;
    *)
        echo "Unsupported OS: ${OS}. Use installer.ps1 on Windows." >&2
        exit 1
        ;;
esac

uninstall_nimble() {
    echo "Uninstalling Nimble Browser..."
    if [ "${PLATFORM}" = "macos" ]; then
        rm -rf "/Applications/Nimble.app" "${HOME}/Applications/Nimble.app" 2>/dev/null || true
        rm -f "${BIN_PATH}"
        if [ "${PURGE_DATA}" = "1" ]; then
            rm -rf "${HOME}/Library/Application Support/io.github.itzevhyx.nimble" \
                   "${HOME}/Library/Caches/io.github.itzevhyx.nimble"
        fi
    else
        rm -f "${BIN_PATH}"
        rm -f "${APPS_DIR}/nimble.desktop"
        for sz in 32x32 64x64 128x128 256x256 512x512; do
            rm -f "${ICONS_DIR}/${sz}/apps/nimble.png"
        done
        rm -f "${ICONS_DIR}/scalable/apps/nimble.svg"
        if command -v update-desktop-database >/dev/null 2>&1; then
            update-desktop-database "${APPS_DIR}" >/dev/null 2>&1 || true
        fi
        if command -v gtk-update-icon-cache >/dev/null 2>&1; then
            gtk-update-icon-cache -q -f -t "${ICONS_DIR}" >/dev/null 2>&1 || true
        fi
        if [ "${PURGE_DATA}" = "1" ]; then
            rm -rf "${XDG_DATA_HOME:-${HOME}/.local/share}/io.github.itzevhyx.nimble" \
                   "${XDG_CONFIG_HOME:-${HOME}/.config}/io.github.itzevhyx.nimble" \
                   "${XDG_CACHE_HOME:-${HOME}/.cache}/io.github.itzevhyx.nimble"
        fi
    fi

    echo ""
    echo "Nimble Browser has been uninstalled."
    if [ "${PURGE_DATA}" != "1" ]; then
        echo "Your browsing profile was kept intact. Re-run with --uninstall --purge to remove profile data too."
    fi
    exit 0
}

if [ "${ACTION}" = "uninstall" ]; then
    uninstall_nimble
fi

verify_sha256() {
    local file="$1"
    local sha_url="$2"
    local sha_file="${file}.sha256"
    if [ -n "${sha_url}" ] && curl -fsSL "${sha_url}" -o "${sha_file}" 2>/dev/null; then
        local expected actual
        expected="$(awk '{print $1}' "${sha_file}")"
        if command -v sha256sum >/dev/null 2>&1; then
            actual="$(sha256sum "${file}" | awk '{print $1}')"
        elif command -v shasum >/dev/null 2>&1; then
            actual="$(shasum -a 256 "${file}" | awk '{print $1}')"
        else
            actual="${expected}"
        fi
        if [ -n "${expected}" ] && [ "${expected}" != "${actual}" ]; then
            echo "Checksum mismatch for ${file}! Expected ${expected}, got ${actual}." >&2
            exit 1
        fi
    fi
}

install_linux_desktop_entry() {
    local exec_path="$1"
    local stage_dir="$2"
    mkdir -p "${APPS_DIR}"

    if [ -d "${stage_dir}/icons" ]; then
        for pair in "32x32:32x32" "64x64:64x64" "128x128:128x128" "256x256:256x256" "512x512:512x512"; do
            local src_name="${pair%%:*}"
            local dst_sz="${pair##*:}"
            if [ -f "${stage_dir}/icons/${src_name}.png" ]; then
                mkdir -p "${ICONS_DIR}/${dst_sz}/apps"
                cp "${stage_dir}/icons/${src_name}.png" "${ICONS_DIR}/${dst_sz}/apps/nimble.png"
            fi
        done
        if [ -f "${stage_dir}/icons/nimble.svg" ]; then
            mkdir -p "${ICONS_DIR}/scalable/apps"
            cp "${stage_dir}/icons/nimble.svg" "${ICONS_DIR}/scalable/apps/nimble.svg"
        fi
    fi

    if [ -f "${stage_dir}/nimble.desktop" ]; then
        sed "s|__NIMBLE_BIN__|${exec_path}|g" "${stage_dir}/nimble.desktop" > "${APPS_DIR}/nimble.desktop"
    else
        cat > "${APPS_DIR}/nimble.desktop" <<EOF
[Desktop Entry]
Type=Application
Version=1.0
Name=Nimble
GenericName=Web Browser
Comment=Lightweight standalone personal desktop browser
Exec=${exec_path} %U
Icon=nimble
Terminal=false
Categories=Network;WebBrowser;
MimeType=text/html;text/xml;application/xhtml+xml;application/pdf;image/svg+xml;image/png;image/jpeg;image/webp;image/gif;text/plain;application/json;x-scheme-handler/http;x-scheme-handler/https;x-scheme-handler/about;x-scheme-handler/unknown;
Keywords=browser;web;internet;development;localhost;
StartupNotify=true
StartupWMClass=nimble
EOF
    fi
    chmod 644 "${APPS_DIR}/nimble.desktop"

    if command -v update-desktop-database >/dev/null 2>&1; then
        update-desktop-database "${APPS_DIR}" >/dev/null 2>&1 || true
    fi
    if command -v gtk-update-icon-cache >/dev/null 2>&1; then
        gtk-update-icon-cache -q -f -t "${ICONS_DIR}" >/dev/null 2>&1 || true
    fi
}

resolve_release_json() {
    local json=""
    if [ -n "${REQUESTED_VERSION}" ]; then
        json="$(curl -fsSL "https://api.github.com/repos/${REPO}/releases/tags/${REQUESTED_VERSION}" 2>/dev/null || true)"
    else
        json="$(curl -fsSL "https://api.github.com/repos/${REPO}/releases/latest" 2>/dev/null || true)"
        # The releases list also includes prereleases.
        if [ -z "${json}" ] || ! printf '%s' "${json}" | grep -q '"browser_download_url"'; then
            json="$(curl -fsSL "https://api.github.com/repos/${REPO}/releases?per_page=1" 2>/dev/null || true)"
        fi
    fi
    printf '%s' "${json}"
}

echo "Installing Nimble Browser for ${OS} (${ARCH})..."
mkdir -p "${BIN_DIR}"

TMP_DIR="$(mktemp -d)"
trap 'rm -rf "${TMP_DIR}"' EXIT

RELEASE_JSON="$(resolve_release_json)"
ASSET_URL=""
SHA_URL=""
VERSION_TAG="${REQUESTED_VERSION:-${FALLBACK_VERSION}}"

if [ -n "${RELEASE_JSON}" ]; then
    PARSED_TAG="$(printf '%s\n' "${RELEASE_JSON}" | grep '"tag_name"' | head -n 1 | cut -d '"' -f 4 || true)"
    if [ -n "${PARSED_TAG}" ]; then
        VERSION_TAG="${PARSED_TAG}"
    fi
    ASSET_URL="$(printf '%s\n' "${RELEASE_JSON}" | grep '"browser_download_url"' | grep -v '\.sha256"' | grep "nimble-[^/]*${ASSET_TARGET}\.tar\.gz" | head -n 1 | cut -d '"' -f 4 || true)"
    SHA_URL="$(printf '%s\n' "${RELEASE_JSON}" | grep '"browser_download_url"' | grep "nimble-[^/]*${ASSET_TARGET}\.tar\.gz\.sha256" | head -n 1 | cut -d '"' -f 4 || true)"
fi

if [ -z "${ASSET_URL}" ]; then
    ASSET_URL="https://github.com/${REPO}/releases/download/${VERSION_TAG}/nimble-${VERSION_TAG}-${ASSET_TARGET}.tar.gz"
    SHA_URL="${ASSET_URL}.sha256"
fi

echo "Downloading Nimble ${VERSION_TAG} (${ASSET_TARGET})..."
if ! curl -fL --progress-bar "${ASSET_URL}" -o "${TMP_DIR}/nimble.tar.gz"; then
    echo "error: failed to download ${ASSET_URL}" >&2
    echo "Check available releases at https://github.com/${REPO}/releases" >&2
    exit 1
fi

verify_sha256 "${TMP_DIR}/nimble.tar.gz" "${SHA_URL}"

mkdir -p "${TMP_DIR}/extract"
tar -xzf "${TMP_DIR}/nimble.tar.gz" -C "${TMP_DIR}/extract"

if [ "${PLATFORM}" = "macos" ]; then
    APP_SRC="$(find "${TMP_DIR}/extract" -maxdepth 2 -name "Nimble.app" -type d | head -n 1 || true)"
    if [ -z "${APP_SRC}" ]; then
        echo "error: Nimble.app not found in release archive." >&2
        exit 1
    fi
    if [ -w "/Applications" ]; then
        APP_DEST="/Applications/Nimble.app"
    else
        mkdir -p "${HOME}/Applications"
        APP_DEST="${HOME}/Applications/Nimble.app"
    fi
    osascript -e 'tell application "Nimble" to quit' >/dev/null 2>&1 || true
    sleep 0.25 2>/dev/null || true
    rm -rf "${APP_DEST}"
    mv "${APP_SRC}" "${APP_DEST}"
    xattr -dr com.apple.quarantine "${APP_DEST}" >/dev/null 2>&1 || true
    /System/Library/Frameworks/CoreServices.framework/Frameworks/LaunchServices.framework/Support/lsregister -f "${APP_DEST}" >/dev/null 2>&1 || true

    cat > "${BIN_PATH}" <<EOF
#!/usr/bin/env bash
open -a "${APP_DEST}" --args "\$@"
EOF
    chmod +x "${BIN_PATH}"
    LAUNCH_TARGET="${APP_DEST}"

    echo ""
    echo "✓ Nimble ${VERSION_TAG} installed to ${APP_DEST}"
    echo "✓ Terminal command installed to ${BIN_PATH}"
    echo "  Uninstall anytime from Settings -> System & reset -> Uninstall Nimble, or drag Nimble.app to the Trash."
else
    BIN_SRC="$(find "${TMP_DIR}/extract" -maxdepth 2 -name "nimble" -type f | head -n 1 || true)"
    if [ -z "${BIN_SRC}" ]; then
        echo "error: nimble binary not found in release archive." >&2
        exit 1
    fi
    STAGE_DIR="$(dirname "${BIN_SRC}")"
    rm -f "${BIN_PATH}"
    cp "${BIN_SRC}" "${BIN_PATH}"
    chmod +x "${BIN_PATH}"
    install_linux_desktop_entry "${BIN_PATH}" "${STAGE_DIR}"
    LAUNCH_TARGET="${BIN_PATH}"

    echo ""
    echo "✓ Nimble ${VERSION_TAG} installed to ${BIN_PATH}"
    echo "✓ Desktop launcher installed to ${APPS_DIR}/nimble.desktop"
fi

case ":${PATH}:" in
    *:"${BIN_DIR}":*) ;;
    *)
        echo ""
        echo "NOTE: ${BIN_DIR} is not currently in your PATH."
        echo "Add it with:"
        echo "  • Bash:  echo 'export PATH=\"\$HOME/.local/bin:\$PATH\"' >> ~/.bashrc && source ~/.bashrc"
        echo "  • Zsh:   echo 'export PATH=\"\$HOME/.local/bin:\$PATH\"' >> ~/.zshrc && source ~/.zshrc"
        echo "  • Fish:  set -Ua fish_user_paths ~/.local/bin"
        ;;
esac

if [ "${PLATFORM}" = "linux" ]; then
    if command -v ldd >/dev/null 2>&1 && ldd "${BIN_PATH}" 2>/dev/null | grep -q "not found"; then
        echo ""
        echo "NOTE: Some shared libraries are missing (typically WebKitGTK 4.1):"
        ldd "${BIN_PATH}" 2>/dev/null | grep "not found" || true
        echo "Install WebKitGTK 4.1 for your distro:"
        echo "  • Arch / CachyOS:  sudo pacman -S webkit2gtk-4.1 gtk3"
        echo "  • Ubuntu / Debian: sudo apt install libwebkit2gtk-4.1-0 libgtk-3-0"
        echo "  • Fedora:          sudo dnf install webkit2gtk4.1 gtk3"
    fi
fi

echo ""
if [ "${NO_LAUNCH}" != "1" ] && [ -n "${LAUNCH_TARGET:-}" ]; then
    if [ "${PLATFORM}" = "macos" ] && [ -z "${SSH_CONNECTION:-}" ]; then
        echo "Launching Nimble..."
        open -a "${LAUNCH_TARGET}" >/dev/null 2>&1 || true
    elif [ "${PLATFORM}" = "linux" ] && { [ -n "${DISPLAY:-}" ] || [ -n "${WAYLAND_DISPLAY:-}" ]; }; then
        echo "Launching Nimble..."
        nohup "${LAUNCH_TARGET}" >/dev/null 2>&1 &
    else
        echo "Run 'nimble' from your terminal or open Nimble from your app launcher."
    fi
else
    echo "Run 'nimble' from your terminal or open Nimble from your app launcher."
fi
