#!/usr/bin/env bash
set -euo pipefail

# Official one-line Veil installer for macOS (Apple Silicon & Intel) and Ubuntu Linux (x86_64).
# Usage:
#   curl -fsSL https://raw.githubusercontent.com/kerwin612/veil/main/install.sh | bash
#   curl -fsSL https://raw.githubusercontent.com/kerwin612/veil/main/install.sh | bash -s -- --version v0.4.0

REPO="kerwin612/veil"
VERSION="latest"
TARBALL_PATH=""

while [[ $# -gt 0 ]]; do
  case "$1" in
    --version|-v) VERSION="$2"; shift 2 ;;
    --tarball) TARBALL_PATH="$2"; shift 2 ;;
    *) echo "Unknown option: $1" >&2; exit 1 ;;
  esac
done

OS="$(uname -s)"
ARCH="$(uname -m)"

case "$OS" in
  Darwin) PLATFORM="macos" ;;
  Linux)  PLATFORM="linux" ;;
  *) echo "Unsupported OS: $OS (use install.ps1 on Windows)" >&2; exit 1 ;;
esac

case "$ARCH" in
  arm64|aarch64) ARCH="arm64" ;;
  x86_64|amd64)  ARCH="x86_64" ;;
  *) echo "Unsupported architecture: $ARCH" >&2; exit 1 ;;
esac

TMP_DIR="$(mktemp -d)"
trap 'rm -rf "$TMP_DIR"' EXIT

if [[ -n "$TARBALL_PATH" ]]; then
  ARCHIVE="$TARBALL_PATH"
  echo "[1/4] Using local archive: $ARCHIVE"
else
  if [[ "$VERSION" == "latest" ]]; then
    API_URL="https://api.github.com/repos/${REPO}/releases/latest"
  else
    API_URL="https://api.github.com/repos/${REPO}/releases/tags/${VERSION}"
  fi
  echo "[1/4] Resolving Veil release (${VERSION}) for ${PLATFORM}-${ARCH}..."
  RELEASE_JSON="$(curl -fsSL "$API_URL")"
  TAG="$(printf '%s' "$RELEASE_JSON" | grep -m1 '"tag_name"' | sed -E 's/.*"tag_name"\s*:\s*"([^"]+)".*/\1/')"
  ASSET_NAME="veil-${TAG}-${PLATFORM}-${ARCH}.tar.gz"
  DOWNLOAD_URL="https://github.com/${REPO}/releases/download/${TAG}/${ASSET_NAME}"
  SUMS_URL="https://github.com/${REPO}/releases/download/${TAG}/SHA256SUMS.txt"

  ARCHIVE="$TMP_DIR/$ASSET_NAME"
  echo "[2/4] Downloading ${ASSET_NAME}..."
  curl -fL --progress-bar "$DOWNLOAD_URL" -o "$ARCHIVE"

  if curl -fsSL "$SUMS_URL" -o "$TMP_DIR/SHA256SUMS.txt" 2>/dev/null; then
    EXPECTED="$(grep "  ${ASSET_NAME}$" "$TMP_DIR/SHA256SUMS.txt" | awk '{print $1}' || true)"
    if [[ -n "$EXPECTED" ]]; then
      if command -v shasum >/dev/null 2>&1; then
        ACTUAL="$(shasum -a 256 "$ARCHIVE" | awk '{print $1}')"
      else
        ACTUAL="$(sha256sum "$ARCHIVE" | awk '{print $1}')"
      fi
      if [[ "$ACTUAL" != "$EXPECTED" ]]; then
        echo "[ERR] SHA-256 mismatch! expected=$EXPECTED actual=$ACTUAL" >&2
        exit 1
      fi
      echo "[OK] SHA-256 verified (${ACTUAL:0:12}...)"
    fi
  fi
fi

EXTRACT_DIR="$TMP_DIR/extract"
mkdir -p "$EXTRACT_DIR"
tar -xzf "$ARCHIVE" -C "$EXTRACT_DIR"

if [[ "$PLATFORM" == "macos" ]]; then
  if [[ -w "/Applications" ]]; then
    APP_DST="/Applications/Veil.app"
  else
    mkdir -p "$HOME/Applications"
    APP_DST="$HOME/Applications/Veil.app"
  fi
  echo "[3/4] Installing Veil.app -> $APP_DST ..."
  pkill -x veil 2>/dev/null || true
  rm -rf "$APP_DST"
  cp -R "$EXTRACT_DIR/Veil.app" "$APP_DST"
  # Remove quarantine attribute if downloaded via curl/browse
  xattr -dr com.apple.quarantine "$APP_DST" 2>/dev/null || true
  # Ensure a coherent bundle signature exists for macOS TCC permission binding
  if command -v codesign >/dev/null 2>&1; then
    codesign --verify --deep --strict "$APP_DST" >/dev/null 2>&1 || codesign --force --deep --sign - "$APP_DST" >/dev/null 2>&1 || true
  fi
  # Clear stale ad-hoc TCC entries from previous Veil builds so System Settings does not show
  # a ghost "ON" toggle bound to a deleted binary's CDHash.
  if command -v tccutil >/dev/null 2>&1; then
    tccutil reset Accessibility io.veil-rs.veil >/dev/null 2>&1 || true
    tccutil reset ListenEvent io.veil-rs.veil >/dev/null 2>&1 || true
  fi
  # Refresh Launchpad/Finder icon cache
  touch "$APP_DST"
  /System/Library/Frameworks/CoreServices.framework/Frameworks/LaunchServices.framework/Support/lsregister -f "$APP_DST" >/dev/null 2>&1 || true

  if [[ -w "/usr/local/bin" ]]; then
    BIN_LINK="/usr/local/bin/veil"
  else
    mkdir -p "$HOME/.local/bin"
    BIN_LINK="$HOME/.local/bin/veil"
  fi
  # Install a smart CLI wrapper instead of a raw symlink: launching GUI (`veil` or `veil daemon`)
  # delegates to LaunchServices (`open -a Veil.app`) so macOS attributes TCC permissions to
  # Veil.app (`io.veil-rs.veil`) rather than the calling Terminal / IDE process.
  rm -f "$BIN_LINK"
  cat > "$BIN_LINK" <<EOF
#!/usr/bin/env bash
APP_BUNDLE="$APP_DST"
if [[ \$# -eq 0 ]]; then
  exec open -a "\$APP_BUNDLE"
elif [[ "\$1" == "daemon" ]]; then
  shift
  if [[ \$# -eq 0 ]]; then
    exec open -a "\$APP_BUNDLE"
  else
    exec open -a "\$APP_BUNDLE" --args daemon "\$@"
  fi
else
  exec "\$APP_BUNDLE/Contents/MacOS/veil" "\$@"
fi
EOF
  chmod +x "$BIN_LINK"

  echo "[4/4] Veil installed successfully on macOS!"
  echo "  App Bundle  : $APP_DST"
  echo "  CLI Wrapper : $BIN_LINK"
  echo "  Launch App  : open \"$APP_DST\"   (or simply run: veil)"
  echo "  Verify CLI  : veil doctor"
  echo "  Agent Hooks : node \"$APP_DST/Contents/Resources/integrations/install.mjs\" --agent all"
  echo "  Note        : Previous ad-hoc Accessibility/Input Monitoring cache was reset cleanly; re-approve Veil on first lock."
else
  INSTALL_DIR="$HOME/.local/share/veil"
  BIN_DIR="$HOME/.local/bin"
  APPS_DIR="$HOME/.local/share/applications"
  mkdir -p "$INSTALL_DIR" "$BIN_DIR" "$APPS_DIR"

  echo "[3/4] Installing Veil -> $INSTALL_DIR ..."
  pkill -x veil 2>/dev/null || true
  rm -rf "$INSTALL_DIR"/*
  cp -R "$EXTRACT_DIR"/* "$INSTALL_DIR/"
  chmod +x "$INSTALL_DIR/veil"
  ln -sf "$INSTALL_DIR/veil" "$BIN_DIR/veil"

  sed "s|^Exec=veil|Exec=$INSTALL_DIR/veil|" "$INSTALL_DIR/veil.desktop" > "$APPS_DIR/veil.desktop"

  echo "[4/4] Veil installed successfully on Ubuntu Linux!"
  echo "  Install Dir : $INSTALL_DIR"
  echo "  CLI Symlink : $BIN_DIR/veil"
  echo "  Desktop App : $APPS_DIR/veil.desktop"
  echo "  Verify CLI  : veil doctor"
  echo "  Agent Hooks : node \"$INSTALL_DIR/integrations/install.mjs\" --agent all"
  if [[ ":$PATH:" != *":$BIN_DIR:"* ]]; then
    echo "  Note: add 'export PATH=\"\$HOME/.local/bin:\$PATH\"' to your ~/.bashrc or ~/.zshrc"
  fi
fi
