#!/usr/bin/env bash
set -euo pipefail

ROOT_DIR="$(cd "$(dirname "$0")/../.." && pwd)"
VERSION="${1:-0.0.10}"
ARCH="${2:-$(uname -m)}"
BIN_PATH="${3:-$ROOT_DIR/target/release/verre-remote}"
OUT_DIR="$ROOT_DIR/dist"

APP_NAME="Verre Remote.app"
STAGE_DIR="$(mktemp -d)"
trap 'rm -rf "$STAGE_DIR"' EXIT

APP_DIR="$STAGE_DIR/$APP_NAME"
mkdir -p "$APP_DIR/Contents/MacOS" "$APP_DIR/Contents/Resources" "$OUT_DIR"

cp "$BIN_PATH" "$APP_DIR/Contents/MacOS/verre-remote"
chmod +x "$APP_DIR/Contents/MacOS/verre-remote"
cp "$ROOT_DIR/packaging/icons/icon.icns" "$APP_DIR/Contents/Resources/icon.icns"
sed "s/__VERSION__/$VERSION/g" "$ROOT_DIR/packaging/macos/Info.plist" > "$APP_DIR/Contents/Info.plist"

# Ad-hoc sign locally so macOS notifications & Gatekeeper local launch work smoothly
if command -v codesign >/dev/null 2>&1; then
  SIGN_ID="${APPLE_SIGNING_IDENTITY:--}"
  codesign --force --deep --sign "$SIGN_ID" "$APP_DIR"
fi

ln -s /Applications "$STAGE_DIR/Applications"

DMG_PATH="$OUT_DIR/Verre-Remote-${VERSION}-macos-${ARCH}.dmg"
rm -f "$DMG_PATH"
hdiutil create \
  -volname "Verre Remote" \
  -srcfolder "$STAGE_DIR" \
  -ov \
  -format UDZO \
  "$DMG_PATH"

echo "Built $DMG_PATH"
