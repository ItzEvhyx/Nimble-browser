#!/usr/bin/env bash
set -euo pipefail

REPO_ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
RELEASE_BIN="$REPO_ROOT/src-tauri/target/release/nimble"
PREFIX="${NIMBLE_PREFIX:-$HOME/.local}"
BIN_DIR="$PREFIX/bin"
APPS_DIR="$PREFIX/share/applications"
ICONS_DIR="$PREFIX/share/icons/hicolor"

if [[ ! -x "$RELEASE_BIN" ]]; then
  echo "error: release binary not found at $RELEASE_BIN" >&2
  echo "run 'npm run tauri build' first." >&2
  exit 1
fi

install -Dm755 "$RELEASE_BIN" "$BIN_DIR/nimble"

install -Dm644 "$REPO_ROOT/src-tauri/icons/32x32.png" "$ICONS_DIR/32x32/apps/nimble.png"
install -Dm644 "$REPO_ROOT/src-tauri/icons/64x64.png" "$ICONS_DIR/64x64/apps/nimble.png"
install -Dm644 "$REPO_ROOT/src-tauri/icons/128x128.png" "$ICONS_DIR/128x128/apps/nimble.png"
install -Dm644 "$REPO_ROOT/src-tauri/icons/128x128@2x.png" "$ICONS_DIR/256x256/apps/nimble.png"
install -Dm644 "$REPO_ROOT/src-tauri/icons/icon.png" "$ICONS_DIR/512x512/apps/nimble.png"
install -Dm644 "$REPO_ROOT/src/assets/brand/nimble-app-icon.svg" "$ICONS_DIR/scalable/apps/nimble.svg"

mkdir -p "$APPS_DIR"
sed "s|__NIMBLE_BIN__|$BIN_DIR/nimble|g" \
  "$REPO_ROOT/packaging/nimble.desktop" > "$APPS_DIR/nimble.desktop"
chmod 644 "$APPS_DIR/nimble.desktop"

if command -v desktop-file-validate >/dev/null 2>&1; then
  desktop-file-validate "$APPS_DIR/nimble.desktop"
fi
if command -v update-desktop-database >/dev/null 2>&1; then
  update-desktop-database "$APPS_DIR" || true
fi
if command -v gtk-update-icon-cache >/dev/null 2>&1; then
  gtk-update-icon-cache -f -t "$ICONS_DIR" || true
fi

echo "Installed Nimble release:"
echo "  Binary:  $BIN_DIR/nimble"
echo "  Desktop: $APPS_DIR/nimble.desktop"
echo "  Icons:   $ICONS_DIR/{32x32,64x64,128x128,256x256,512x512,scalable}/apps/nimble.*"
