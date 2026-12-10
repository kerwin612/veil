#!/usr/bin/env bash
set -euo pipefail

# Stages and packages a self-contained portable Ubuntu Linux bundle for Veil.
# Usage:
#   ./scripts/package-linux.sh [--version v0.4.0] [--arch x86_64] [--skip-build]

REPO_ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
cd "$REPO_ROOT"

VERSION=""
ARCH="$(uname -m)"
SKIP_BUILD=0
OUTPUT_DIR="dist"

while [[ $# -gt 0 ]]; do
  case "$1" in
    --version) VERSION="$2"; shift 2 ;;
    --arch) ARCH="$2"; shift 2 ;;
    --skip-build) SKIP_BUILD=1; shift ;;
    --output-dir) OUTPUT_DIR="$2"; shift 2 ;;
    *) echo "Unknown arg: $1" >&2; exit 1 ;;
  esac
done

if [[ -z "$VERSION" ]]; then
  VERSION="v$(grep -m1 '^version\s*=' Cargo.toml | sed -E 's/.*"([^"]+)".*/\1/')"
fi

case "$ARCH" in
  x86_64|amd64) ARCH="x86_64" ;;
  aarch64|arm64) ARCH="arm64" ;;
esac

if [[ "$SKIP_BUILD" -eq 0 ]]; then
  echo "[1/4] Building Linux release workspace (${ARCH})..."
  cargo build --release --workspace
fi

RELEASE_DIR="$REPO_ROOT/target/release"
BUNDLE_NAME="veil-${VERSION}-linux-${ARCH}"
STAGE="$REPO_ROOT/$OUTPUT_DIR/$BUNDLE_NAME"

echo "[2/4] Staging self-contained Ubuntu Linux bundle at $STAGE ..."
rm -rf "$STAGE"
mkdir -p "$STAGE/plugins"

cp "$RELEASE_DIR/veil" "$STAGE/veil"
cp "$RELEASE_DIR/veil-gui" "$STAGE/veil-gui"
chmod +x "$STAGE/veil" "$STAGE/veil-gui"

stage_plugin() {
  local id="$1"
  local bin="$2"
  shift 2
  local src="$REPO_ROOT/plugins/$id"
  local dst="$STAGE/plugins/$id"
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

cp -R "$REPO_ROOT/integrations" "$STAGE/integrations"
rm -f "$STAGE/integrations/test-hooks.mjs"

cat > "$STAGE/veil.desktop" <<'EOF'
[Desktop Entry]
Type=Application
Name=Veil
Comment=Ghost Surface Runtime & AI Agent Telemetry Dashboard
Exec=veil-gui
Terminal=false
Categories=Utility;Development;
StartupNotify=true
EOF

cp "$REPO_ROOT/README.md" "$STAGE/"
cp "$REPO_ROOT/LICENSE-MIT" "$STAGE/"
cp "$REPO_ROOT/LICENSE-APACHE" "$STAGE/"

echo "[3/4] Creating tarball and SHA256SUMS.txt..."
TAR_PATH="$REPO_ROOT/$OUTPUT_DIR/${BUNDLE_NAME}.tar.gz"
rm -f "$TAR_PATH"
tar -C "$STAGE" -czf "$TAR_PATH" .

HASH="$(sha256sum "$TAR_PATH" | awk '{print $1}')"
echo "${HASH}  ${BUNDLE_NAME}.tar.gz" > "$REPO_ROOT/$OUTPUT_DIR/SHA256SUMS-linux-${ARCH}.txt"

echo "[4/4] Ubuntu Linux package ready:"
echo "  Bundle : $TAR_PATH"
echo "  SHA256 : $HASH"
