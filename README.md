<p align="center">
  <img src="assets/veil-256.png" alt="Veil Logo" width="88" height="88" />
</p>

# Veil

**A pure-Rust Ghost-Surface runtime, AI Agent telemetry dashboard, and composable desktop HUD for Windows (with cross-platform microkernel architecture for macOS & Linux).**

Veil started as a Ghost-Overlay lock screen that keeps CLI, GUI, and Computer-Use AI agents running uninterrupted while hiding your desktop — and evolved into a clean **Microkernel + 3-Surface Runtime (`Lock`, `Hud`, `Desktop`)** with composable modules, a unified plugin SDK (`veil-sdk`), and official push integrations for Claude Code, Gemini CLI, Cursor, OpenCode, and Codex CLI.

---

## Installation & Quick Start

### Option A — One-Line Windows Install (Recommended, Zero Admin)

```powershell
irm https://raw.githubusercontent.com/kerwin612/veil/main/install.ps1 | iex
```

Downloads the latest verified GitHub Release (`SHA256SUMS.txt` checked), installs into `%LOCALAPPDATA%\Veil`, adds `veil` to your user `PATH`, and creates a Start Menu shortcut. Run `.\install.ps1 -Uninstall` anytime to remove cleanly (user config & third-party plugins in `%APPDATA%\veil-rs\veil` are preserved).

> **Offline / Proxy / Restricted CDN install:** If you downloaded the release ZIP manually (or are on a network where GitHub release-asset CDNs are blocked), pass `-ZipPath` directly to `install.ps1`:
> ```powershell
> .\install.ps1 -ZipPath .\veil-vX.Y.Z-windows-x86_64.zip
> ```

### Option B — Portable ZIP Bundle (Zero-Install)

Download `veil-vX.Y.Z-windows-x86_64.zip` from [GitHub Releases](https://github.com/kerwin612/veil/releases), extract to any folder, and double-click `veil.exe`. Every official plugin lives in its own self-contained `plugins/<id>/` folder (same format as community plugins — drag in to install, delete to remove):

```text
Veil/
├── veil.exe                        # Microkernel runtime + Control Center + 3-surface GPU engine
├── plugins/                        # Self-contained official plugins (standard plugin.toml + isolated .exe)
│   ├── agent-radar/                # Native Windows + WSL2 process scanner
│   ├── http-gateway/               # Isolated loopback HTTP/1.1 bridge (127.0.0.1:17420)
│   ├── system-metrics/             # Host CPU / RAM / Disk telemetry
│   ├── busy-coder/                 # 8 FPS GPU PixelCanvas programmer pet
│   └── minimal-hud/                # Pure declarative TOML layouts
└── integrations/                   # Official Agent-side push hooks (Claude Code, Codex, Gemini, Cursor, OpenCode)
```

### Option C — 1-Line Setup Inside Your AI Coding Agent (Windows & WSL2)

Paste **one prompt** directly into **Claude Code** (or see prompts for [Gemini CLI, Cursor, OpenCode, and Codex CLI](integrations/INSTALL_PROMPTS.md)):

```text
Install Veil from the latest GitHub release of `kerwin612/veil` (using `install.ps1` on Windows or extracting the release zip into `~/.veil/app` if not already installed), run `node <veil-dir>/integrations/install.mjs --agent claude-code` to install the official Claude Code telemetry hooks, ensure Windows `veil.exe` is running in the background, and verify that `install.mjs` reports `[OK] Connected` (via HTTP loopback or WSL Interop) so my Claude Code sessions stream live status (running / waiting for approval / done) to Veil.
```

Your coding agent will automatically download Veil, wire its own official hook integration safely, and stream live tool calls, permission prompts (`WaitingAttention`), and turn completions (`Done`) directly onto your Veil HUD, Desktop Board, and Lock Screen — including seamlessly from **WSL2 NAT mode** via Windows Named Pipe Interop.

---

## Core Capabilities

### 1. Three Composable Desktop Surfaces (`Lock`, `Hud`, `Desktop`)
All three surfaces share the **exact same Bus, native GPU (`iced 0.14` + `wgpu`) renderer, themes, floating hover scrollbars, and plugins**:

- **`Lock` Surface (Ghost Overlay Lock Screen)**
  - Visual invisibility to screen capture (`WDA_EXCLUDEFROMCAPTURE`) so Computer-Use agents keep seeing your real desktop behind the veil.
  - Click-through + non-activating (`WS_EX_TRANSPARENT | WS_EX_NOACTIVATE`) paired with `WH_KEYBOARD_LL` / `WH_MOUSE_LL` **`INJECTED` flag splitting**: physical human input is blocked/captured for Argon2id password unlock while agent-simulated input passes straight through.
  - **Dual-Process Watchdog**: killing either process via Task Manager or crashing triggers an OS-level hard lock (`LockWorkStation()`) in `< 1 ms`. Optional `Ctrl+Alt+Del` Secure Desktop escalation included.
- **`Hud` Surface (Floating HUD while Unlocked)**
  - Always-on-top floating card with click-through (`WS_EX_TRANSPARENT | WS_EX_NOACTIVATE`), live glass opacity slider (`LWA_ALPHA`), and **Free Drag & Resize Edit Mode + Pin Lock** (multi-monitor bounds clamped). Visible over Remote Desktop by default; optional screen-capture exclusion per surface.
- **`Desktop` Surface (Ambient Board Behind Windows)**
  - Pinned quietly behind normal windows (`HWND_BOTTOM`) without fragile Explorer `WorkerW` hacks — also supports **Free Drag & Resize Edit Mode + Pin Lock** and live glass opacity.
- **Composable Surface Modules**: Reorder (`↑`/`↓`) and toggle visibility of built-in modules (`AI Agents`, `Metrics & Disks`, `Activity Log`) and plugin-provided `[[modules]]` (like `Busy Coder Pixel Pet`) independently per surface with instant hot-reload.

### 2. Two Clearly Separated Extension Ecosystems

| Ecosystem | Location | Runs Inside | Purpose |
| :--- | :--- | :--- | :--- |
| **Veil Plugins** | [`plugins/`](plugins/) + [`crates/veil-sdk/`](crates/veil-sdk/README.md) | Supervised by Veil's microkernel (`stdin/stdout` JSON-RPC) | Render GPU `PixelCanvas` animations, custom layouts (`[[layouts]]`), composable modules (`[[modules]]`), hardware telemetry, or passive process discovery. Any language works (see [`examples/python-plugin/`](examples/python-plugin/README.md)). |
| **Agent Integrations** | [`integrations/`](integrations/README.md) | Inside **Claude Code, Gemini CLI, Cursor, OpenCode, Codex CLI** | Native agent hooks/plugins that **push** exact tool executions, approval prompts (`WaitingAttention`), and turn completions (`Done`) to Veil's loopback HTTP API. |

### 3. Official Bundled Veil Plugins (100% Dogfooding, Zero Kernel Bloat)
- **[`plugins/http-gateway/`](plugins/http-gateway/README.md)** — Least-privilege loopback HTTP/1.1 bridge (`127.0.0.1:17420`, `bus.publish` only) receiving external Agent hooks and `curl` calls. Can be enabled or disabled in one click from Control Center.
- **[`plugins/agent-radar/`](plugins/agent-radar/README.md)** — Passive AI coding agent & local Ollama discovery (`veil-sdk`) that automatically yields to richer Agent-side push integrations to prevent duplicate cards.
- **[`plugins/system-metrics/`](plugins/system-metrics/README.md)** — Host CPU, Memory, and per-volume Disk space monitoring (`std/widgets` & `custom/system-metrics`).
- **[`plugins/busy-coder/`](plugins/busy-coder/README.md)** — 8 FPS GPU pixel-art programmer/hacker pet built on `veil-sdk` (`PixelCanvas` + `ActionButton` + `[[modules]]`), reacting live to real AI Agent states and user clicks.
- **[`plugins/minimal-hud/`](plugins/minimal-hud/README.md)** — Zero-code declarative TOML layout plugin (`layout.provide`).
- **[`plugins/away-notice/`](plugins/away-notice/README.md)** — Zero-code declarative large-print Away Notice Board (`away-notice:banner` module + `away-notice:lock` layout) with a built-in Control Center GUI form (`Plugins → Away Notice Board → Configure` or `Surfaces → Input`) for human `custom/notice/owner` posts plus non-clobbering AI Agent notes on `custom/notice/<agent>`.
- **[`plugins/cat-paw/`](plugins/cat-paw/README.md)** — Zero-code Spatial Lock Screen Overlay showcase (`[[overlays]]`): ships both `cat-paw:cursor` (`pointer_sprite`, 60fps mouse/RDP/CUA companion cursor) and `cat-paw:roamer` (`spatial_actor`, zero-mouse event-driven & Bus-directed companion that patrols cards, darts to tap notices/attention alerts with ripples & bubbles, and serves as a reference template for custom mascot plugins) — 100% invisible to Remote Desktop & Computer-Use Agents.

---

## Build & Package from Source

```powershell
# 1. Build daemon + all official bundled plugins
cargo build --release --workspace

# 2. Launch Veil (single-instance guard + auto-discovers bundled plugins/)
Start-Process .\target\release\veil.exe

# 3. Optional: package the exact same portable ZIP + SHA256SUMS.txt used by GitHub Releases
.\scripts\package-windows.ps1 -SkipBuild

# 4. Optional CLI setup & self-check
.\target\release\veil.exe passwd
.\target\release\veil.exe doctor --verify-watchdog
```

Produces:
- `target/release/veil.exe` (microkernel daemon, Watchdog, Control Center, GPU renderer, and CLI)
- `target/release/veil-plugin-http-gateway.exe` (least-privilege loopback HTTP telemetry bridge)
- `target/release/veil-plugin-agent-radar.exe`
- `target/release/veil-plugin-system-metrics.exe`
- `target/release/veil-plugin-busy-coder.exe`

---

## Reporting Telemetry (CLI & Loopback HTTP API)

```powershell
# Standard semantic channels (`std/agents`, `std/widgets`, `std/logs`)
veil report --id "claude-1" --title "Claude Code" --source cli --status running --progress 65 --step "Running tests..."
veil widget set --id "gpu" --label "GPU VRAM" --value "14.2 / 24 GB" --progress 59.2 --tone info
veil log --source "claude-1" --level success "All tests passed"

# Generic custom Bus channel (`custom/<namespace>/<key>`)
veil channel publish trading pnl '"+$420.50"'
```

Loopback HTTP API (`127.0.0.1:17420`, served by the isolated `plugins/http-gateway/` plugin with `bus.publish` least-privilege):
- `GET /api/v1/health` · `GET /api/v1/guide` · `GET /api/v1/status` · `GET /api/v1/snapshot` · `GET /api/v1/layouts` · `GET /api/v1/modules` · `GET /api/v1/overlays` · `GET /api/v1/geometry` · `GET /api/v1/plugins`
- `POST /api/v1/agents` · `POST /api/v1/widgets` · `POST /api/v1/logs` · `POST /api/v1/channels` · `POST /api/v1/stage` · `POST /api/v1/display/wake` · `POST /api/v1/rpc` (privileged kernel RPCs like `unlock`/`shutdown`/`lock` are rejected with `403 Forbidden`)

---

## Documentation & Community

- [ARCHITECTURE.md](ARCHITECTURE.md) — Microkernel, 3-surface GPU engine, and security model
- [PLUGIN_DEVELOPMENT.md](PLUGIN_DEVELOPMENT.md) — Complete guide to writing Veil plugins (Rust `veil-sdk` & Python/Node/Go wire protocol)
- [integrations/README.md](integrations/README.md) & [integrations/INSTALL_PROMPTS.md](integrations/INSTALL_PROMPTS.md) — Official Claude Code, Gemini CLI, Cursor, OpenCode & Codex CLI integrations
- [CONTRIBUTING.md](CONTRIBUTING.md) · [RELEASING.md](RELEASING.md) · [CHANGELOG.md](CHANGELOG.md) · [SECURITY.md](SECURITY.md)
- Dual-licensed under [MIT](LICENSE-MIT) or [Apache-2.0](LICENSE-APACHE).
