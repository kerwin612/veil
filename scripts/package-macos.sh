#!/usr/bin/env bash
set -euo pipefail

# Stages and packages a native macOS Veil.app bundle + portable tarball.
# Usage:
#   ./scripts/package-macos.sh [--version v0.4.0] [--arch arm64|x86_64] [--target <rust-triple>] [--skip-build]

REPO_ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
cd "$REPO_ROOT"

VERSION=""
ARCH="$(uname -m)"
TARGET=""
SKIP_BUILD=0
OUTPUT_DIR="dist"

while [[ $# -gt 0 ]]; do
  case "$1" in
    --version) VERSION="$2"; shift 2 ;;
    --arch) ARCH="$2"; shift 2 ;;
    --target) TARGET="$2"; shift 2 ;;
    --skip-build) SKIP_BUILD=1; shift ;;
    --output-dir) OUTPUT_DIR="$2"; shift 2 ;;
    *) echo "Unknown arg: $1" >&2; exit 1 ;;
  esac
done

if [[ -z "$VERSION" ]]; then
  VERSION="v$(grep -m1 '^version\s*=' Cargo.toml | sed -E 's/.*"([^"]+)".*/\1/')"
fi
VERSION_PLAIN="${VERSION#v}"

case "$ARCH" in
  arm64|aarch64) ARCH="arm64" ;;
  x86_64|amd64) ARCH="x86_64" ;;
esac

if [[ "$SKIP_BUILD" -eq 0 ]]; then
  echo "[1/4] Building macOS release workspace (${ARCH})..."
  if [[ -n "$TARGET" ]]; then
    cargo build --release --workspace --target "$TARGET"
  else
    cargo build --release --workspace
  fi
fi

if [[ -n "$TARGET" ]]; then
  RELEASE_DIR="$REPO_ROOT/target/$TARGET/release"
else
  RELEASE_DIR="$REPO_ROOT/target/release"
fi

BUNDLE_NAME="veil-${VERSION}-macos-${ARCH}"
STAGE="$REPO_ROOT/$OUTPUT_DIR/$BUNDLE_NAME"
APP="$STAGE/Veil.app"

echo "[2/4] Staging native macOS Veil.app at $APP ..."
rm -rf "$STAGE"
mkdir -p "$APP/Contents/MacOS" "$APP/Contents/Resources/plugins"

cp "$RELEASE_DIR/veil" "$APP/Contents/MacOS/veil"
cp "$RELEASE_DIR/veil-gui" "$APP/Contents/MacOS/veil-gui"
chmod +x "$APP/Contents/MacOS/veil" "$APP/Contents/MacOS/veil-gui"

# Build native multi-resolution macOS App Icon (Veil.icns) for Finder, Dock & Launchpad
ICON_SRC="$REPO_ROOT/assets/veil-1024.png"
if [[ ! -f "$ICON_SRC" ]]; then
  ICON_SRC="$REPO_ROOT/assets/veil-256.png"
fi
if command -v sips >/dev/null 2>&1 && command -v iconutil >/dev/null 2>&1 && [[ -f "$ICON_SRC" ]]; then
  ICONSET_DIR="$STAGE/Veil.iconset"
  rm -rf "$ICONSET_DIR"
  mkdir -p "$ICONSET_DIR"
  for sz in 16 32 128 256 512; do
    sips -z "$sz" "$sz" "$ICON_SRC" --out "$ICONSET_DIR/icon_${sz}x${sz}.png" >/dev/null
    sz2=$((sz * 2))
    sips -z "$sz2" "$sz2" "$ICON_SRC" --out "$ICONSET_DIR/icon_${sz}x${sz}@2x.png" >/dev/null
  done
  iconutil -c icns "$ICONSET_DIR" -o "$APP/Contents/Resources/Veil.icns"
  rm -rf "$ICONSET_DIR"
fi

cat > "$APP/Contents/Info.plist" <<EOF
<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0">
<dict>
  <key>CFBundleDevelopmentRegion</key>
  <string>en</string>
  <key>CFBundleDisplayName</key>
  <string>Veil</string>
  <key>CFBundleExecutable</key>
  <string>veil-gui</string>
  <key>CFBundleIconFile</key>
  <string>Veil</string>
  <key>CFBundleIdentifier</key>
  <string>io.veil-rs.veil</string>
  <key>CFBundleInfoDictionaryVersion</key>
  <string>6.0</string>
  <key>CFBundleName</key>
  <string>Veil</string>
  <key>CFBundlePackageType</key>
  <string>APPL</string>
  <key>CFBundleShortVersionString</key>
  <string>${VERSION_PLAIN}</string>
  <key>CFBundleVersion</key>
  <string>${VERSION_PLAIN}</string>
  <key>LSMinimumSystemVersion</key>
  <string>12.0</string>
  <key>NSHighResolutionCapable</key>
  <true/>
  <key>NSSupportsAutomaticGraphicsSwitching</key>
  <true/>
  <key>NSAccessibilityUsageDescription</key>
  <string>Veil uses macOS Accessibility to block physical keyboard/mouse input during Virtual-Display Ghost Lock while letting Remote Desktop and Computer-Use AI agents work uninterrupted.</string>
  <key>NSInputMonitoringUsageDescription</key>
  <string>Veil monitors physical keyboard input while Ghost Locked so you can unlock with your password without leaking keystrokes to background apps.</string>
</dict>
</plist>
EOF

stage_plugin() {
  local id="$1"
  local bin="$2"
  shift 2
  local src="$REPO_ROOT/plugins/$id"
  local dst="$APP/Contents/Resources/plugins/$id"
  mkdir -p "$dst"
  cp "$src/plugin.toml" "$dst/"
  if [[ -n "$bin" ]]; then
    cp "$RELEASE_DIR/$bin" "$dst/$bin"
    chmod +x "$dst/$bin"
  fi
  for extra in "$@"; do
    if [[ -d "$src/$extra" ]]; then
      cp -R "$src/$extra" "$dst/$extra"
    else
      cp "$src"/$extra "$dst/" 2>/dev/null || true
    fi
  done
}

stage_plugin "agent-radar"    "veil-plugin-agent-radar"
stage_plugin "system-metrics" "veil-plugin-system-metrics"
stage_plugin "busy-coder"     "veil-plugin-busy-coder" "layouts"
stage_plugin "http-gateway"   "veil-plugin-http-gateway"
stage_plugin "minimal-hud"    "" "*.toml"
stage_plugin "away-notice"    "" "*.toml"
stage_plugin "cat-paw"        "" "*.toml"
stage_plugin "cyber-stage"    "" "layouts"

cp -R "$REPO_ROOT/integrations" "$APP/Contents/Resources/integrations"
rm -f "$APP/Contents/Resources/integrations/test-hooks.mjs"

# Apply coherent ad-hoc bundle code signature so macOS LaunchServices & Gatekeepe
# treat Veil.app and its bundled plugins as a clean, valid application bundle.
if command -v codesign >/dev/null 2>&1; then
  echo "Signing bundled plugins and Veil.app (ad-hoc bundle signature)..."
  for bin in "$APP/Contents/Resources/plugins"/*/*; do
    if [[ -f "$bin" && -x "$bin" ]]; then
      codesign --force --sign - "$bin"
    fi
  done
  codesign --force --sign - "$APP/Contents/MacOS/veil"
  codesign --force --sign - "$APP"
  codesign --verify --deep --strict --verbose=1 "$APP"
fi

cp "$REPO_ROOT/README.md" "$STAGE/"
cp "$REPO_ROOT/LICENSE-MIT" "$STAGE/"
cp "$REPO_ROOT/LICENSE-APACHE" "$STAGE/"

echo "[3/4] Creating tarball and SHA256SUMS.txt..."
TAR_PATH="$REPO_ROOT/$OUTPUT_DIR/${BUNDLE_NAME}.tar.gz"
rm -f "$TAR_PATH"
tar -C "$STAGE" -czf "$TAR_PATH" .

HASH="$(shasum -a 256 "$TAR_PATH" | awk '{print $1}')"
echo "${HASH}  ${BUNDLE_NAME}.tar.gz" > "$REPO_ROOT/$OUTPUT_DIR/SHA256SUMS-macos-${ARCH}.txt"

echo "[4/4] macOS package ready:"
echo "  Bundle : $TAR_PATH"
echo "  SHA256 : $HASH"
