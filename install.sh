#!/usr/bin/env bash
set -euo pipefail

# Official one-line Veil installer for macOS (Apple Silicon & Intel) and Ubuntu Linux / WSL2 (x86_64).
# Usage:
#   curl -fsSL https://raw.githubusercontent.com/kerwin612/veil/main/install.sh | bash
#   curl -fsSL https://raw.githubusercontent.com/kerwin612/veil/main/install.sh | bash -s -- --version v0.9.1
#   curl -fsSL https://raw.githubusercontent.com/kerwin612/veil/main/install.sh | bash -s -- --cli-only   # WSL2 default

REPO="kerwin612/veil"
VERSION="latest"
TARBALL_PATH=""
CLI_ONLY=0
FORCE_FULL=0

while [[ $# -gt 0 ]]; do
  case "$1" in
    --version|-v) VERSION="$2"; shift 2 ;;
    --tarball) TARBALL_PATH="$2"; shift 2 ;;
    --cli-only) CLI_ONLY=1; shift ;;
    --full) FORCE_FULL=1; CLI_ONLY=0; shift ;;
    *) echo "Unknown option: $1" >&2; exit 1 ;;
  esac
done

IS_WSL=0
if [[ -n "${WSL_DISTRO_NAME:-}" || -n "${WSL_INTEROP:-}" ]] || grep -qiE 'microsoft|wsl' /proc/sys/kernel/osrelease 2>/dev/null; then
  IS_WSL=1
  if [[ "$FORCE_FULL" -eq 0 ]]; then
    CLI_ONLY=1
  fi
fi

OS="$(uname -s)"
ARCH="$(uname -m)"

if [[ "$OS" == "Darwin" && "$CLI_ONLY" -eq 1 ]]; then
  echo "[WARN] --cli-only is intended for Linux/WSL2; installing standard Veil.app bundle on macOS." >&2
  CLI_ONLY=0
fi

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

find_existing_veil_cli() {
  local cand
  for cand in \
    "/Applications/Veil.app/Contents/MacOS/veil" \
    "$HOME/Applications/Veil.app/Contents/MacOS/veil" \
    "$HOME/.local/share/veil/veil"
  do
    if [[ -x "$cand" ]]; then
      printf '%s\n' "$cand"
      return 0
    fi
  done
  if command -v veil >/dev/null 2>&1; then
    command -v veil
    return 0
  fi
  return 1
}

is_veil_running() {
  pgrep -x veil-gui >/dev/null 2>&1 || pgrep -x veil >/dev/null 2>&1
}

ensure_not_locked() {
  if [[ "$CLI_ONLY" -eq 1 ]]; then
    return 0
  fi
  if ! is_veil_running; then
    return 0
  fi
  local veil_cli
  veil_cli="$(find_existing_veil_cli || true)"
  if [[ -n "$veil_cli" ]]; then
    local status_out
    status_out="$("$veil_cli" status 2>/dev/null || true)"
    if printf '%s\n' "$status_out" | grep -Eqi '^[[:space:]]*Locked:[[:space:]]*true'; then
      echo "[ERR] Veil is currently locked. Please unlock Veil before upgrading." >&2
      echo "      (Force-stopping a locked Veil daemon intentionally triggers OS hard lock via Watchdog.)" >&2
      exit 1
    fi
  fi
}

stop_existing_veil() {
  ensure_not_locked
  if ! is_veil_running; then
    return 0
  fi
  local veil_cli
  veil_cli="$(find_existing_veil_cli || true)"
  if [[ -n "$veil_cli" ]]; then
    if ! "$veil_cli" quit >/dev/null 2>&1; then
      # Re-check in case Veil refused quit because it was locked.
      ensure_not_locked
    fi
    local i
    for i in $(seq 1 12); do
      if ! is_veil_running; then
        return 0
      fi
      sleep 0.25
    done
  fi
  pkill -x veil-gui 2>/dev/null || true
  pkill -x veil 2>/dev/null || true
}

if [[ "$CLI_ONLY" -eq 0 ]]; then
  ensure_not_locked
fi

if [[ -n "$TARBALL_PATH" ]]; then
  ARCHIVE="$TARBALL_PATH"
  echo "[1/4] Using local archive: $ARCHIVE"
else
  echo "[1/4] Resolving Veil release (${VERSION}) for ${PLATFORM}-${ARCH}..."
  if [[ "$VERSION" == "latest" ]]; then
    EFFECTIVE_URL="$(curl -fsSLI --retry 3 --retry-delay 2 -o /dev/null -w '%{url_effective}' "https://github.com/${REPO}/releases/latest" 2>/dev/null || true)"
    if [[ "$EFFECTIVE_URL" == *"/releases/tag/"* ]]; then
      TAG="${EFFECTIVE_URL##*/releases/tag/}"
      TAG="${TAG%%[?#]*}"
    else
      RELEASE_JSON="$(curl -fsSL --retry 3 --retry-delay 2 "https://api.github.com/repos/${REPO}/releases/latest")"
      TAG="$(printf '%s' "$RELEASE_JSON" | grep -m1 '"tag_name"' | sed -E 's/.*"tag_name"[[:space:]]*:[[:space:]]*"([^"]+)".*/\1/')"
    fi
  else
    TAG="$VERSION"
  fi
  if [[ -z "${TAG:-}" ]]; then
    echo "[ERR] Failed to resolve release tag for version '${VERSION}'." >&2
    exit 1
  fi
  ASSET_NAME="veil-${TAG}-${PLATFORM}-${ARCH}.tar.gz"
  DOWNLOAD_URL="https://github.com/${REPO}/releases/download/${TAG}/${ASSET_NAME}"
  SUMS_URL="https://github.com/${REPO}/releases/download/${TAG}/SHA256SUMS.txt"

  ARCHIVE="$TMP_DIR/$ASSET_NAME"
  echo "[2/4] Downloading ${ASSET_NAME}..."
  curl -fL --retry 3 --retry-delay 2 --progress-bar "$DOWNLOAD_URL" -o "$ARCHIVE"

  if curl -fsSL --retry 3 --retry-delay 2 "$SUMS_URL" -o "$TMP_DIR/SHA256SUMS.txt" 2>/dev/null; then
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
  WAS_UPGRADE=0
  if [[ -d "$APP_DST" ]]; then
    WAS_UPGRADE=1
  fi
  echo "[3/4] Installing Veil.app -> $APP_DST ..."
  stop_existing_veil
  rm -rf "$APP_DST"
  cp -R "$EXTRACT_DIR/Veil.app" "$APP_DST"
  # Remove quarantine attribute if downloaded via curl/browse
  xattr -dr com.apple.quarantine "$APP_DST" 2>/dev/null || true
  # Ensure a coherent bundle signature exists for Veil.app
  if command -v codesign >/dev/null 2>&1; then
    codesign --verify --deep --strict "$APP_DST" >/dev/null 2>&1 || codesign --force --deep --sign - "$APP_DST" >/dev/null 2>&1 || true
  fi
  # Ad-hoc signed builds bind TCC grants to a per-build CDHash; clear stale entries on upgrade
  # so System Settings does not show a misleading ghost "ON" toggle for the deleted binary.
  # (Skipped automatically if future releases are signed with a stable Developer ID requirement.)
  TCC_RESET_ON_UPGRADE=0
  if [[ "$WAS_UPGRADE" -eq 1 ]] && command -v tccutil >/dev/null 2>&1; then
    if codesign -d -r- "$APP_DST" 2>&1 | grep -q 'cdhash'; then
      tccutil reset Accessibility io.veil-rs.veil >/dev/null 2>&1 || true
      tccutil reset ListenEvent io.veil-rs.veil >/dev/null 2>&1 || true
      TCC_RESET_ON_UPGRADE=1
    fi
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
  echo "  Permissions : Panels & Keep-Awake work immediately (zero permissions)."
  echo "                Ghost Lock requires Accessibility + Input Monitoring (guided on first use)."
  if [[ "$TCC_RESET_ON_UPGRADE" -eq 1 ]]; then
    echo ""
    echo "  [!] macOS Upgrade Notice: ad-hoc signed builds change code signature on upgrade,"
    echo "      so stale Accessibility & Input Monitoring entries were cleared."
    echo "      Re-grant Veil in System Settings -> Privacy & Security (Accessibility & Input Monitoring)."
    echo "      Until re-granted, Ghost Lock is paused (idle auto-lock falls back to native OS Lock)."
    echo ""
  fi
  echo "  Launch App  : open \"$APP_DST\"   (or simply run: veil)"
  echo "  Verify CLI  : veil doctor"
  echo "  Agent Hooks : node \"$APP_DST/Contents/Resources/integrations/install.mjs\" --agent all"
else
  INSTALL_DIR="$HOME/.local/share/veil"
  BIN_DIR="$HOME/.local/bin"
  mkdir -p "$INSTALL_DIR" "$BIN_DIR"

  if [[ "$CLI_ONLY" -eq 1 ]]; then
    echo "[3/4] Installing native Linux veil CLI (--cli-only) -> $BIN_DIR/veil ..."
    # Remove any legacy WSL2 symlink pointing to Windows veil.exe (causes Interop thread leaks).
    if [[ -L "$BIN_DIR/veil" ]]; then
      rm -f "$BIN_DIR/veil"
    fi
    install -m 0755 "$EXTRACT_DIR/veil" "$BIN_DIR/veil"
    if [[ -d "$EXTRACT_DIR/integrations" ]]; then
      rm -rf "$INSTALL_DIR/integrations"
      cp -R "$EXTRACT_DIR/integrations" "$INSTALL_DIR/integrations"
    fi

    echo "[4/4] Native Linux veil CLI installed successfully!"
    echo "  CLI Binary  : $BIN_DIR/veil"
    echo "  Integrations: $INSTALL_DIR/integrations"
    if [[ "$IS_WSL" -eq 1 ]]; then
      echo "  WSL2 Mode   : \`veil hook\` writes atomic batches directly to the Windows daemon Inbox"
      echo "                (zero Windows veil.exe spawns, zero Interop thread leaks)."
    fi
    echo "  Agent Hooks : node \"$INSTALL_DIR/integrations/install.mjs\" --agent all"
    if [[ ":$PATH:" != *":$BIN_DIR:"* ]]; then
      echo "  Note: add 'export PATH=\"\$HOME/.local/bin:\$PATH\"' to your ~/.bashrc or ~/.zshrc"
    fi
  else
    APPS_DIR="$HOME/.local/share/applications"
    mkdir -p "$APPS_DIR"

    echo "[3/4] Installing Veil -> $INSTALL_DIR ..."
    stop_existing_veil
    rm -rf "$INSTALL_DIR"/*
    cp -R "$EXTRACT_DIR"/* "$INSTALL_DIR/"
    chmod +x "$INSTALL_DIR/veil"
    if [[ -f "$INSTALL_DIR/veil-gui" ]]; then
      chmod +x "$INSTALL_DIR/veil-gui"
    fi
    ln -sf "$INSTALL_DIR/veil" "$BIN_DIR/veil"

    sed "s|^Exec=veil-gui|Exec=$INSTALL_DIR/veil-gui|; s|^Exec=veil$|Exec=$INSTALL_DIR/veil-gui|" "$INSTALL_DIR/veil.desktop" > "$APPS_DIR/veil.desktop"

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
fi
