#!/usr/bin/env bash
# Nimble Browser automated installer / updater / uninstaller for Linux and macOS.
# Works across Bash, Zsh, and Fish terminals.
#
# Usage:
#   Install / Update: curl -fsSL https://raw.githubusercontent.com/ItzEvhyx/Nimble-browser/main/installer.sh | bash
#   Specific version: curl -fsSL https://raw.githubusercontent.com/ItzEvhyx/Nimble-browser/main/installer.sh | bash -s -- --version v1.1.2
#   Uninstall:        curl -fsSL https://raw.githubusercontent.com/ItzEvhyx/Nimble-browser/main/installer.sh | bash -s -- --uninstall

set -euo pipefail

REPO="ItzEvhyx/Nimble-browser"
# Provisioned updater minisign public key from src-tauri/tauri.conf.json.
MINISIGN_PUBKEY="RWRNTjtudI8CnfZR69FTrWf7+/RykQCrKtTmyt9LBxcU+kbMCMSiq+PR"
PREFIX="${NIMBLE_PREFIX:-${HOME}/.local}"
BIN_DIR="${PREFIX}/bin"
BIN_PATH="${BIN_DIR}/nimble"
APPS_DIR="${XDG_DATA_HOME:-${HOME}/.local/share}/applications"
ICONS_DIR="${XDG_DATA_HOME:-${HOME}/.local/share}/icons/hicolor"

ACTION="install"
REQUESTED_VERSION=""
PURGE_DATA="0"
NO_LAUNCH="0"

die() {
    echo "error: $*" >&2
    exit 1
}

require_cmd() {
    command -v "$1" >/dev/null 2>&1 || die "required verification/install tool '$1' is not installed."
}

validate_repo() {
    local repo="$1"
    if [[ ! "${repo}" =~ ^[A-Za-z0-9._-]+/[A-Za-z0-9._-]+$ ]] || [[ "${repo}" == *".."* ]]; then
        die "invalid repository identifier: ${repo}"
    fi
}

validate_version_tag() {
    local tag="$1"
    if [[ ! "${tag}" =~ ^v[0-9]+\.[0-9]+\.[0-9]+(-[0-9A-Za-z][0-9A-Za-z.-]*)?$ ]] || [[ "${tag}" == *".."* ]]; then
        die "invalid release version tag: '${tag}' (expected format like v1.1.2)."
    fi
}

validate_https_url() {
    local url="$1"
    local required_prefix="$2"
    if [[ -z "${url}" ]] || [[ "${url}" != https://* ]]; then
        die "refusing non-HTTPS URL: ${url}"
    fi
    if [[ "${url}" == *[[:space:]]* ]] || [[ "${url}" == *".."* ]]; then
        die "refusing malformed URL: ${url}"
    fi
    local authority="${url#https://}"
    authority="${authority%%/*}"
    if [[ -z "${authority}" ]] || [[ "${authority}" == *"@"* ]]; then
        die "refusing URL with unexpected authority: ${url}"
    fi
    if [[ "${url}" != "${required_prefix}"* ]]; then
        die "refusing untrusted URL outside ${required_prefix}: ${url}"
    fi
}

fetch_https_to_file() {
    local url="$1"
    local required_prefix="$2"
    local out_file="$3"
    validate_https_url "${url}" "${required_prefix}"
    local effective_url
    effective_url="$(curl --proto '=https' --proto-redir '=https' --tlsv1.2 --max-redirs 5 --connect-timeout 15 -fsSL -A "nimble-installer" -o "${out_file}" -w '%{url_effective}' "${url}")" || return 1
    if [[ "${effective_url}" != https://* ]]; then
        rm -f "${out_file}"
        die "redirect left HTTPS (got: ${effective_url})."
    fi
}

fetch_https_text() {
    local url="$1"
    local required_prefix="$2"
    local tmp_out="$3"
    fetch_https_to_file "${url}" "${required_prefix}" "${tmp_out}" || return 1
    cat "${tmp_out}"
}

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
            if [ "$#" -lt 2 ] || [ -z "${2:-}" ]; then
                die "--version requires a release tag (e.g. v1.1.2)."
            fi
            shift
            REQUESTED_VERSION="$1"
            ;;
        --version=*)
            REQUESTED_VERSION="${1#*=}"
            if [ -z "${REQUESTED_VERSION}" ]; then
                die "--version requires a release tag (e.g. v1.1.2)."
            fi
            ;;
        -h|--help)
            cat <<'EOF'
Nimble Browser Installer

Usage:
  installer.sh [options]

Options:
  --version <tag>   Install a specific release tag (e.g. v1.1.2)
  --no-launch       Do not automatically launch Nimble after installing
  --uninstall       Remove the Nimble binary, desktop launcher, and icons
  --purge           With --uninstall, also delete local Nimble profile data
  -h, --help        Show this help message
EOF
            exit 0
            ;;
        *)
            die "Unknown option: $1"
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
                die "Unsupported Linux architecture: ${ARCH}"
                ;;
        esac
        ;;
    Darwin*)
        PLATFORM="macos"
        case "${ARCH}" in
            x86_64) ASSET_TARGET="x86_64-apple-darwin" ;;
            arm64|aarch64) ASSET_TARGET="aarch64-apple-darwin" ;;
            *)
                die "Unsupported macOS architecture: ${ARCH}"
                ;;
        esac
        ;;
    *)
        die "Unsupported OS: ${OS}. Use installer.ps1 on Windows."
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

compute_sha256() {
    local file="$1"
    local digest=""
    if command -v sha256sum >/dev/null 2>&1; then
        digest="$(sha256sum "${file}" | awk '{print tolower($1)}')"
    elif command -v shasum >/dev/null 2>&1; then
        digest="$(shasum -a 256 "${file}" | awk '{print tolower($1)}')"
    else
        die "neither sha256sum nor shasum is installed; cannot verify archive integrity."
    fi
    if [[ ! "${digest}" =~ ^[0-9a-f]{64}$ ]]; then
        die "failed to compute valid SHA-256 digest for ${file}."
    fi
    printf '%s' "${digest}"
}

verify_sha256() {
    local file="$1"
    local sha_url="$2"
    local required_prefix="$3"
    local expected_name="$4"
    local sha_file="${file}.sha256"

    if [ -z "${sha_url}" ]; then
        die "missing SHA-256 checksum URL for ${expected_name}."
    fi
    if ! fetch_https_to_file "${sha_url}" "${required_prefix}" "${sha_file}"; then
        die "failed to download required SHA-256 checksum from ${sha_url}."
    fi
    if [ ! -s "${sha_file}" ]; then
        die "downloaded SHA-256 checksum file is empty."
    fi

    local line_count=0
    local sha_line=""
    local raw_line
    while IFS= read -r raw_line || [ -n "${raw_line}" ]; do
        raw_line="${raw_line%$'\r'}"
        if [[ "${raw_line}" =~ ^[[:space:]]*$ ]]; then
            continue
        fi
        line_count=$((line_count + 1))
        sha_line="${raw_line}"
    done < "${sha_file}"

    if [ "${line_count}" -ne 1 ]; then
        die "malformed SHA-256 checksum file (expected 1 entry, found ${line_count})."
    fi

    local expected listed_name extra
    read -r expected listed_name extra <<< "${sha_line}" || true
    if [ -n "${extra:-}" ]; then
        die "malformed SHA-256 checksum line: unexpected trailing tokens."
    fi
    expected="$(printf '%s' "${expected}" | tr '[:upper:]' '[:lower:]')"
    if [[ ! "${expected}" =~ ^[0-9a-f]{64}$ ]]; then
        die "malformed SHA-256 checksum value: '${expected}'."
    fi
    if [ -n "${listed_name:-}" ]; then
        listed_name="${listed_name#\*}"
        listed_name="${listed_name#./}"
        if [ "${listed_name}" != "${expected_name}" ]; then
            die "SHA-256 checksum file is for '${listed_name}', expected '${expected_name}'."
        fi
    fi

    local actual
    actual="$(compute_sha256 "${file}")"
    if [ "${expected}" != "${actual}" ]; then
        die "checksum mismatch for ${expected_name}! Expected ${expected}, got ${actual}."
    fi
}

verify_minisign_signature() {
    local file="$1"
    local sig_url="$2"
    local required_prefix="$3"
    local expected_tag="$4"

    if [ -z "${sig_url}" ]; then
        die "missing required minisign signature URL; legacy unsigned archives are not supported."
    fi
    if [ ! -f "${file}" ] || [ ! -s "${file}" ]; then
        die "cannot verify signature of missing or empty archive: ${file}."
    fi
    validate_version_tag "${expected_tag}"
    local expected_version="${expected_tag#v}"

    require_cmd minisign

    local raw_sig="${file}.sig.raw"
    local decoded_sig="${file}.sig.decoded"
    local canonical_sig="${file}.sig"
    if ! fetch_https_to_file "${sig_url}" "${required_prefix}" "${raw_sig}"; then
        die "failed to download required minisign signature from ${sig_url}; legacy unsigned archives are not supported."
    fi
    if [ ! -s "${raw_sig}" ]; then
        die "downloaded minisign signature file is empty."
    fi

    local first_line=""
    IFS= read -r first_line < "${raw_sig}" || true
    first_line="${first_line%$'\r'}"
    if [[ "${first_line}" == "untrusted comment:"* ]]; then
        cp "${raw_sig}" "${decoded_sig}"
    else
        require_cmd base64
        local b64_clean="${file}.sig.b64"
        tr -d ' \t\r\n' < "${raw_sig}" > "${b64_clean}"
        local b64_text=""
        b64_text="$(cat "${b64_clean}")"
        if [ -z "${b64_text}" ] || [[ ! "${b64_text}" =~ ^[A-Za-z0-9+/]+=*$ ]]; then
            die "malformed published minisign signature file."
        fi
        if ! base64 -d < "${b64_clean}" > "${decoded_sig}" 2>/dev/null; then
            if ! base64 -D < "${b64_clean}" > "${decoded_sig}" 2>/dev/null; then
                die "malformed published minisign signature file."
            fi
        fi
    fi

    if [ ! -s "${decoded_sig}" ]; then
        die "decoded minisign signature file is empty."
    fi

    local line1="" line2="" line3="" line4="" extra_line=""
    local line_num=0
    local raw_line=""
    while IFS= read -r raw_line || [ -n "${raw_line}" ]; do
        raw_line="${raw_line%$'\r'}"
        line_num=$((line_num + 1))
        case "${line_num}" in
            1) line1="${raw_line}" ;;
            2) line2="${raw_line}" ;;
            3) line3="${raw_line}" ;;
            4) line4="${raw_line}" ;;
            *) extra_line="1"; break ;;
        esac
    done < "${decoded_sig}"

    if [ "${line_num}" -ne 4 ] || [ -n "${extra_line}" ]; then
        die "malformed minisign signature: expected 4 lines."
    fi
    if [[ "${line1}" != "untrusted comment:"* ]]; then
        die "malformed minisign signature: missing untrusted comment header."
    fi
    if [[ ! "${line2}" =~ ^[A-Za-z0-9+/]+=*$ ]]; then
        die "malformed minisign signature: invalid signature payload line."
    fi
    if [[ "${line3}" != "trusted comment: "* ]]; then
        die "malformed minisign signature: missing trusted comment header."
    fi
    if [[ ! "${line4}" =~ ^[A-Za-z0-9+/]+=*$ ]]; then
        die "malformed minisign signature: invalid global signature line."
    fi

    printf '%s\n%s\n%s\n%s\n' "${line1}" "${line2}" "${line3}" "${line4}" > "${canonical_sig}"

    local verify_out=""
    if ! verify_out="$(minisign -Vm "${file}" -P "${MINISIGN_PUBKEY}" -x "${canonical_sig}" 2>&1)"; then
        die "minisign signature verification failed for ${file}."
    fi

    local trusted_comment="${line3#trusted comment: }"
    local has_reported_comment=0
    local reported_comment=""
    local out_line=""
    while IFS= read -r out_line || [ -n "${out_line}" ]; do
        out_line="${out_line%$'\r'}"
        if [[ "${out_line}" == "Trusted comment: "* ]]; then
            has_reported_comment=1
            reported_comment="${out_line#Trusted comment: }"
            break
        fi
    done <<< "${verify_out}"
    if [ "${has_reported_comment}" -eq 1 ] && [ "${reported_comment}" != "${trusted_comment}" ]; then
        die "minisign reported trusted comment does not match signature file."
    fi

    local version_count=0
    local signed_version=""
    local remaining="${trusted_comment}"
    local field=""
    local has_more=1
    while [ "${has_more}" -eq 1 ]; do
        if [[ "${remaining}" == *$'\t'* ]]; then
            field="${remaining%%$'\t'*}"
            remaining="${remaining#*$'\t'}"
        else
            field="${remaining}"
            has_more=0
        fi
        if [[ "${field}" == version:* ]]; then
            version_count=$((version_count + 1))
            signed_version="${field#version:}"
        fi
    done

    if [ "${version_count}" -eq 0 ] || [ -z "${signed_version}" ]; then
        die "minisign trusted comment is missing required 'version:${expected_version}' field."
    fi
    if [ "${version_count}" -gt 1 ]; then
        die "minisign trusted comment contains duplicate 'version:' fields."
    fi
    if [ "${signed_version}" != "${expected_version}" ]; then
        die "minisign trusted comment version '${signed_version}' does not match requested release tag '${expected_tag}'."
    fi
}

verify_tar_archive() {
    local archive="$1"
    local entry_count=0
    local entry
    local entries_file="${TMP_DIR}/tar-entries.txt"
    local listing_file="${TMP_DIR}/tar-listing.txt"

    if ! tar -tzf "${archive}" > "${entries_file}" 2>/dev/null; then
        die "archive integrity check failed: invalid or corrupt gzip tar archive."
    fi
    if ! tar -tvzf "${archive}" > "${listing_file}" 2>/dev/null; then
        die "archive integrity check failed: unable to inspect tar metadata."
    fi

    while IFS= read -r entry || [ -n "${entry}" ]; do
        [ -z "${entry}" ] && continue
        entry_count=$((entry_count + 1))
        case "${entry}" in
            /*|..|../*|*/..|*/../*)
                die "refusing archive with unsafe entry path: ${entry}"
                ;;
        esac
    done < "${entries_file}"

    if [ "${entry_count}" -eq 0 ]; then
        die "refusing empty release archive."
    fi

    local line mode_char target
    while IFS= read -r line || [ -n "${line}" ]; do
        [ -z "${line}" ] && continue
        mode_char="${line:0:1}"
        case "${mode_char}" in
            -|d)
                ;;
            l)
                if [ "${PLATFORM}" = "linux" ]; then
                    die "refusing Linux archive containing symlink entry: ${line}"
                fi
                if [[ "${line}" == *" -> "* ]]; then
                    target="${line##* -> }"
                    case "${target}" in
                        /*|..|../*|*/..|*/../*)
                            die "refusing archive with unsafe symlink target: ${target}"
                            ;;
                    esac
                else
                    die "refusing archive with unreadable symlink metadata."
                fi
                ;;
            h|b|c|p)
                die "refusing archive with unsupported special entry: ${line}"
                ;;
            *)
                die "refusing archive with unexpected entry type '${mode_char}'."
                ;;
        esac
    done < "${listing_file}"
}

read_plist_short_version() {
    local plist="$1"
    if [ -x "/usr/libexec/PlistBuddy" ]; then
        /usr/libexec/PlistBuddy -c 'Print :CFBundleShortVersionString' "${plist}" 2>/dev/null || true
        return 0
    fi
    awk '
        /<key>CFBundleShortVersionString<\/key>/ { found = 1; next }
        found && /<string>/ {
            sub(/^.*<string>/, "", $0)
            sub(/<\/string>.*$/, "", $0)
            print $0
            exit
        }
    ' "${plist}" 2>/dev/null || true
}

verify_macos_app_bundle() {
    local app_path="$1"
    local expected_version="$2"

    require_cmd codesign
    require_cmd spctl

    local plist="${app_path}/Contents/Info.plist"
    if [ ! -f "${plist}" ] || [ -L "${plist}" ]; then
        die "Nimble.app is missing a valid Contents/Info.plist."
    fi

    local bundle_version
    bundle_version="$(read_plist_short_version "${plist}" | tr -d '\r\n')"
    if [ -z "${bundle_version}" ]; then
        die "unable to read CFBundleShortVersionString from Nimble.app."
    fi
    if [ "${bundle_version}" != "${expected_version}" ]; then
        die "application version '${bundle_version}' does not match release tag 'v${expected_version}'."
    fi

    if ! codesign --verify --deep --strict --verbose=2 "${app_path}" >/dev/null 2>&1; then
        die "macOS code signature verification failed (codesign --verify --deep --strict). Refusing to install."
    fi

    local sign_info
    if ! sign_info="$(codesign -dvv "${app_path}" 2>&1)"; then
        die "failed to inspect macOS code signature details."
    fi
    if printf '%s\n' "${sign_info}" | grep -q 'Signature=adhoc'; then
        die "refusing ad-hoc signed macOS application bundle."
    fi
    if ! printf '%s\n' "${sign_info}" | grep -Eq 'flags=.*runtime'; then
        die "refusing macOS application bundle without hardened runtime."
    fi

    if ! spctl --assess --type execute --verbose "${app_path}" >/dev/null 2>&1; then
        die "macOS Gatekeeper assessment failed (spctl --assess). Refusing to install unsigned or unnotarized bundle."
    fi
}

install_linux_desktop_entry() {
    local exec_path="$1"
    local stage_dir="$2"
    mkdir -p "${APPS_DIR}"

    if [ -d "${stage_dir}/icons" ] && [ ! -L "${stage_dir}/icons" ]; then
        for pair in "32x32:32x32" "64x64:64x64" "128x128:128x128" "256x256:256x256" "512x512:512x512"; do
            local src_name="${pair%%:*}"
            local dst_sz="${pair##*:}"
            local icon_src="${stage_dir}/icons/${src_name}.png"
            if [ -f "${icon_src}" ] && [ ! -L "${icon_src}" ]; then
                mkdir -p "${ICONS_DIR}/${dst_sz}/apps"
                cp "${icon_src}" "${ICONS_DIR}/${dst_sz}/apps/nimble.png"
            fi
        done
        local svg_src="${stage_dir}/icons/nimble.svg"
        if [ -f "${svg_src}" ] && [ ! -L "${svg_src}" ]; then
            mkdir -p "${ICONS_DIR}/scalable/apps"
            cp "${svg_src}" "${ICONS_DIR}/scalable/apps/nimble.svg"
        fi
    fi

    local desktop_src="${stage_dir}/nimble.desktop"
    if [ -f "${desktop_src}" ] && [ ! -L "${desktop_src}" ]; then
        local desktop_line
        : > "${APPS_DIR}/nimble.desktop"
        while IFS= read -r desktop_line || [ -n "${desktop_line}" ]; do
            printf '%s\n' "${desktop_line//__NIMBLE_BIN__/${exec_path}}" >> "${APPS_DIR}/nimble.desktop"
        done < "${desktop_src}"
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
    local api_prefix="https://api.github.com/repos/${REPO}/releases"
    local json_file="${TMP_DIR}/release.json"
    local json=""
    if [ -n "${REQUESTED_VERSION}" ]; then
        json="$(fetch_https_text "${api_prefix}/tags/${REQUESTED_VERSION}" "${api_prefix}/" "${json_file}" 2>/dev/null || true)"
    else
        json="$(fetch_https_text "${api_prefix}/latest" "${api_prefix}/" "${json_file}" 2>/dev/null || true)"
        # The releases list also includes prereleases.
        if [ -z "${json}" ] || ! printf '%s' "${json}" | grep -q '"browser_download_url"'; then
            json="$(fetch_https_text "${api_prefix}?per_page=1" "${api_prefix}" "${json_file}" 2>/dev/null || true)"
        fi
    fi
    printf '%s' "${json}"
}

extract_json_download_url() {
    local json="$1"
    local filename="$2"
    printf '%s\n' "${json}" \
        | grep -o '"browser_download_url"[[:space:]]*:[[:space:]]*"[^"]*"' \
        | sed 's/^"browser_download_url"[[:space:]]*:[[:space:]]*"//;s/"$//' \
        | grep -F "/${filename}" \
        | while IFS= read -r candidate; do
            if [ "${candidate%"/${filename}"}" != "${candidate}" ] && [ "${candidate##*/}" = "${filename}" ]; then
                printf '%s\n' "${candidate}"
                break
            fi
        done
}

validate_repo "${REPO}"
if [ -n "${REQUESTED_VERSION}" ]; then
    validate_version_tag "${REQUESTED_VERSION}"
fi
require_cmd curl
require_cmd tar
require_cmd minisign
if ! command -v sha256sum >/dev/null 2>&1 && ! command -v shasum >/dev/null 2>&1; then
    die "neither sha256sum nor shasum is installed; cannot verify archive integrity."
fi
if [ "${PLATFORM}" = "macos" ]; then
    require_cmd codesign
    require_cmd spctl
fi

echo "Installing Nimble Browser for ${OS} (${ARCH})..."
mkdir -p "${BIN_DIR}"

TMP_DIR="$(mktemp -d)"
chmod 700 "${TMP_DIR}"
trap 'rm -rf "${TMP_DIR}"' EXIT

RELEASE_JSON="$(resolve_release_json)"
VERSION_TAG=""

if [ -n "${RELEASE_JSON}" ]; then
    PARSED_TAG="$(printf '%s\n' "${RELEASE_JSON}" | grep -o '"tag_name"[[:space:]]*:[[:space:]]*"[^"]*"' | head -n 1 | sed 's/^"tag_name"[[:space:]]*:[[:space:]]*"//;s/"$//' || true)"
    if [ -n "${PARSED_TAG}" ]; then
        validate_version_tag "${PARSED_TAG}"
        if [ -n "${REQUESTED_VERSION}" ] && [ "${PARSED_TAG}" != "${REQUESTED_VERSION}" ]; then
            die "release metadata tag '${PARSED_TAG}' does not match requested version '${REQUESTED_VERSION}'."
        fi
        VERSION_TAG="${PARSED_TAG}"
    fi
fi

if [ -z "${VERSION_TAG}" ]; then
    if [ -n "${REQUESTED_VERSION}" ]; then
        VERSION_TAG="${REQUESTED_VERSION}"
    else
        die "could not resolve latest release tag from GitHub; retry later or specify --version vX.Y.Z."
    fi
fi

EXPECTED_ARCHIVE="nimble-${VERSION_TAG}-${ASSET_TARGET}.tar.gz"
EXPECTED_SHA="${EXPECTED_ARCHIVE}.sha256"
EXPECTED_SIG="${EXPECTED_ARCHIVE}.sig"
RELEASE_BASE_URL="https://github.com/${REPO}/releases/download/${VERSION_TAG}/"

ASSET_URL=""
SHA_URL=""
SIG_URL=""

if [ -n "${RELEASE_JSON}" ]; then
    ASSET_URL="$(extract_json_download_url "${RELEASE_JSON}" "${EXPECTED_ARCHIVE}" || true)"
    SHA_URL="$(extract_json_download_url "${RELEASE_JSON}" "${EXPECTED_SHA}" || true)"
    SIG_URL="$(extract_json_download_url "${RELEASE_JSON}" "${EXPECTED_SIG}" || true)"
    if [ -z "${ASSET_URL}" ]; then
        die "release ${VERSION_TAG} does not provide expected asset ${EXPECTED_ARCHIVE}."
    fi
    if [ -z "${SHA_URL}" ]; then
        die "release ${VERSION_TAG} is missing required checksum asset ${EXPECTED_SHA}."
    fi
    if [ -z "${SIG_URL}" ]; then
        die "release ${VERSION_TAG} is missing required signature asset ${EXPECTED_SIG}; legacy unsigned archives are not supported."
    fi
else
    ASSET_URL="${RELEASE_BASE_URL}${EXPECTED_ARCHIVE}"
    SHA_URL="${RELEASE_BASE_URL}${EXPECTED_SHA}"
    SIG_URL="${RELEASE_BASE_URL}${EXPECTED_SIG}"
fi

validate_https_url "${ASSET_URL}" "${RELEASE_BASE_URL}"
validate_https_url "${SHA_URL}" "${RELEASE_BASE_URL}"
validate_https_url "${SIG_URL}" "${RELEASE_BASE_URL}"

ARCHIVE_PATH="${TMP_DIR}/${EXPECTED_ARCHIVE}"

echo "Downloading Nimble ${VERSION_TAG} (${ASSET_TARGET})..."
if ! fetch_https_to_file "${ASSET_URL}" "${RELEASE_BASE_URL}" "${ARCHIVE_PATH}"; then
    die "failed to download ${ASSET_URL} (check https://github.com/${REPO}/releases)."
fi
if [ ! -s "${ARCHIVE_PATH}" ]; then
    die "downloaded release archive is empty."
fi

verify_sha256 "${ARCHIVE_PATH}" "${SHA_URL}" "${RELEASE_BASE_URL}" "${EXPECTED_ARCHIVE}"
verify_minisign_signature "${ARCHIVE_PATH}" "${SIG_URL}" "${RELEASE_BASE_URL}" "${VERSION_TAG}"
verify_tar_archive "${ARCHIVE_PATH}"

mkdir -p "${TMP_DIR}/extract"
chmod 700 "${TMP_DIR}/extract"
tar -xzf "${ARCHIVE_PATH}" -C "${TMP_DIR}/extract"

if [ "${PLATFORM}" = "macos" ]; then
    APP_SRC="$(find "${TMP_DIR}/extract" -maxdepth 2 -name "Nimble.app" -type d | head -n 1 || true)"
    if [ -z "${APP_SRC}" ] || [ -L "${APP_SRC}" ]; then
        die "Nimble.app not found in release archive."
    fi
    verify_macos_app_bundle "${APP_SRC}" "${VERSION_TAG#v}"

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
    /System/Library/Frameworks/CoreServices.framework/Frameworks/LaunchServices.framework/Support/lsregister -f "${APP_DEST}" >/dev/null 2>&1 || true

    cat > "${BIN_PATH}" <<EOF
#!/usr/bin/env bash
open -a "${APP_DEST}" --args "\$@"
EOF
    chmod 755 "${BIN_PATH}"
    LAUNCH_TARGET="${APP_DEST}"

    echo ""
    echo "✓ Nimble ${VERSION_TAG} verified (SHA-256 + minisign + codesign/Gatekeeper) and installed to ${APP_DEST}"
    echo "✓ Terminal command installed to ${BIN_PATH}"
    echo "  Uninstall anytime from Settings -> System & reset -> Uninstall Nimble, or drag Nimble.app to the Trash."
else
    BIN_SRC="$(find "${TMP_DIR}/extract" -maxdepth 2 -name "nimble" -type f | head -n 1 || true)"
    if [ -z "${BIN_SRC}" ] || [ -L "${BIN_SRC}" ] || [ ! -s "${BIN_SRC}" ]; then
        die "nimble binary not found in release archive."
    fi
    ELF_MAGIC="$(dd if="${BIN_SRC}" bs=4 count=1 2>/dev/null | od -An -tx1 | tr -d ' \n')"
    if [ "${ELF_MAGIC}" != "7f454c46" ]; then
        die "extracted nimble binary is not a valid Linux ELF executable."
    fi
    STAGE_DIR="$(dirname "${BIN_SRC}")"
    rm -f "${BIN_PATH}"
    cp "${BIN_SRC}" "${BIN_PATH}"
    chmod 755 "${BIN_PATH}"
    install_linux_desktop_entry "${BIN_PATH}" "${STAGE_DIR}"
    LAUNCH_TARGET="${BIN_PATH}"

    echo ""
    echo "✓ Nimble ${VERSION_TAG} verified (SHA-256 + minisign) and installed to ${BIN_PATH}"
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
