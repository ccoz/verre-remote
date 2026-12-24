#!/usr/bin/env bash
set -euo pipefail

ROOT_DIR="$(cd "$(dirname "$0")/../.." && pwd)"
VERSION="${1:-0.0.10}"
DEB_ARCH="${2:-$(dpkg --print-architecture 2>/dev/null || uname -m)}"
BIN_PATH="${3:-$ROOT_DIR/target/release/verre-remote}"
OUT_DIR="$ROOT_DIR/dist"
mkdir -p "$OUT_DIR"

# Portable tar.gz
TAR_PATH="$OUT_DIR/verre-remote-${VERSION}-linux-${DEB_ARCH}.tar.gz"
STAGE_TAR="$(mktemp -d)"
cp "$BIN_PATH" "$STAGE_TAR/verre-remote"
cp "$ROOT_DIR/LICENSE" "$STAGE_TAR/LICENSE"
tar -czf "$TAR_PATH" -C "$STAGE_TAR" verre-remote LICENSE
rm -rf "$STAGE_TAR"
echo "Built $TAR_PATH"

# Debian .deb package
if command -v dpkg-deb >/dev/null 2>&1; then
  STAGE_DEB="$(mktemp -d)"
  chmod 0755 "$STAGE_DEB"
  trap 'rm -rf "$STAGE_DEB"' EXIT
  mkdir -p \
    "$STAGE_DEB/DEBIAN" \
    "$STAGE_DEB/usr/bin" \
    "$STAGE_DEB/usr/share/applications" \
    "$STAGE_DEB/usr/share/icons/hicolor/256x256/apps" \
    "$STAGE_DEB/usr/share/icons/hicolor/128x128/apps"

  cp "$BIN_PATH" "$STAGE_DEB/usr/bin/verre-remote"
  chmod 0755 "$STAGE_DEB/usr/bin/verre-remote"
  cp "$ROOT_DIR/packaging/linux/io.verre.remote.desktop" \
     "$STAGE_DEB/usr/share/applications/io.verre.remote.desktop"
  cp "$ROOT_DIR/packaging/icons/256x256.png" \
     "$STAGE_DEB/usr/share/icons/hicolor/256x256/apps/io.verre.remote.png"
  cp "$ROOT_DIR/packaging/icons/128x128.png" \
     "$STAGE_DEB/usr/share/icons/hicolor/128x128/apps/io.verre.remote.png"

  cat > "$STAGE_DEB/DEBIAN/control" <<EOF
Package: verre-remote
Version: ${VERSION}
Section: devel
Priority: optional
Architecture: ${DEB_ARCH}
Maintainer: Verre Contributors
Description: Lightweight native CPUI remote client for Verre
 Control remote Verre coding agents directly over Tailscale Serve,
 HTTPS reverse proxy, or private LAN without a browser or WebView.
EOF

  DEB_PATH="$OUT_DIR/verre-remote_${VERSION}_${DEB_ARCH}.deb"
  dpkg-deb --build --root-owner-group "$STAGE_DEB" "$DEB_PATH"
  echo "Built $DEB_PATH"
fi
