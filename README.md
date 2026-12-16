<p align="center">
  <img src="assets/veil-256.png" alt="Veil Logo" width="88" height="88" />
</p>

<h1 align="center">Veil</h1>

<p align="center">
  <strong>A pure-Rust Ghost Lock Screen, Multi-Instance Panel Runtime, and AI Agent Command Center for Windows, macOS, and Ubuntu Linux</strong><br/>
  <em>Keep Claude Code, Codex CLI, Cursor, Gemini CLI, Kimi Code, ZCode, and Computer-Use Agents running uninterrupted behind a live GPU lock screen — while your Remote Desktop &amp; CUA stay 100% unobstructed on Windows (DWM Ghost) and macOS (Virtual-Display Ghost).</em>
</p>

<p align="center">
  <img src="assets/showcase/lock-demo.gif" alt="Veil Live Lock Screen Demo — AI Agents, Away Notice Board, Agent Live Stage, Busy Coder Pet, and Event-Driven Cat Paw Overlay" width="900" />
  <br/>
  <sub>
    <strong>Live Lock Screen in action:</strong> AI Agent Fleet climbing in real time · Owner posts an Away Notice · Computer-Use Agent triggers <code>ATTENTION</code> · Busy Coder pixel pet reacts live · Zero-code <code>cat-paw:roamer</code> spatial overlay glides across cards, perches on the exterior border without covering content, and celebrates <code>50/50 TESTS PASSED</code>.
  </sub>
</p>

---

## Visual Showcase — Two Core Primitives: Lock Screen & Multi-Instance Panels

Veil runs two orthogonal native GPU (`iced 0.14` + `wgpu`) surface primitives from one microkernel and one live State Bus — a hardened **Lock Screen** and unlimited multi-instance **Panels** (each independently configuring Z-order `Topmost | Normal | Bottom`, visibility `Manual | Always | Auto on Activity`, declarative auto-promotion, and per-module `ModuleScope` routing):

<table>
  <tr>
    <td width="50%" align="center" valign="top">
      <img src="assets/showcase/lock-modular.png" alt="Modular Lock Screen with Cat Paw Roamer and Busy Coder" width="100%" />
      <br/>
      <strong>Lock Surface — Modular Bento + Spatial Overlays</strong><br/>
      <sub>Mix built-in &amp; plugin modules (<code>builtin:agents</code>, <code>away-notice:banner</code>, <code>builtin:stage</code>, <code>busy-coder:stage</code>) with 60fps <code>[[overlays]]</code> perched cleanly on card borders.</sub>
    </td>
    <td width="50%" align="center" valign="top">
      <img src="assets/showcase/lock-cyber-stage.png" alt="Cyber Stage Full-Screen Lock Preset" width="100%" />
      <br/>
      <strong>Lock Surface — <code>cyber-stage:lock</code> Preset</strong><br/>
      <sub>Zero-code declarative cyberpunk command center with glowing neon sparklines, <code>LIVE AGENT CONSOLE</code>, Agent Live Stage, and scrolling marquee ticker.</sub>
    </td>
  </tr>
  <tr>
    <td width="50%" align="center" valign="top">
      <img src="assets/showcase/panel-scoped-agents.png" alt="Scoped Topmost Panel (CLAUDE LIVE)" width="320" />
      <br/>
      <strong>Panel (Topmost Layer) — Scoped Agent &amp; Pixel Pet</strong><br/>
      <sub>Multi-instance floating Panel with per-module <code>ModuleScope</code> filtering (<code>claude-*,cua-*</code> agents + <code>gpu-*</code> widgets), live opacity, free drag/resize edit mode, and 8 FPS pixel pet.</sub>
    </td>
    <td width="50%" align="center" valign="top">
      <img src="assets/showcase/panel-notice-board.png" alt="Bottom-Layer Ambient Panel (NOTICE & FLEET)" width="320" />
      <br/>
      <strong>Panel (Bottom Layer) — Ambient Board with Auto-Promote</strong><br/>
      <sub>Pinned quietly behind normal windows (<code>HWND_BOTTOM</code>, zero Explorer hacks) — and automatically floats to <code>Topmost</code> when an Agent needs attention, then sinks back once resolved.</sub>
    </td>
  </tr>
</table>

Veil started as a Ghost-Overlay lock screen that keeps CLI, GUI, and Computer-Use AI agents running uninterrupted while hiding your desktop — and evolved into a clean **Microkernel + 2-Primitive Runtime (`Lock Screen` + Multi-Instance `Panels`)** with composable scoped modules (`ModuleScope`), full-screen spatial overlays (`[[overlays]]`), open live card geometry (`GET /api/v1/geometry`), opt-in capability grants (`optional_permissions`), a unified plugin SDK (`veil-sdk`), and official push integrations for Claude Code, Gemini CLI, Cursor, OpenCode, and Codex CLI.

---

## Installation & Quick Start

### Option A — One-Line macOS & Ubuntu Linux Install (Recommended)

```bash
curl -fsSL https://raw.githubusercontent.com/kerwin612/veil/main/install.sh | bash
```

- **macOS 12+ (Apple Silicon `arm64` & Intel `x86_64`, verified on macOS 15 Sequoia & macOS 26 Tahoe)**: Downloads the SHA-256 verified release tarball, installs native `/Applications/Veil.app` (with bundled `plugins/` & `integrations/`), and creates `/usr/local/bin/veil` (or `~/.local/bin/veil`).
  - *Ghost Lock setup*: grant **Accessibility** & **Input Monitoring** to `Veil.app` in **System Settings → Privacy & Security** (Control Center has one-click Grant buttons) to enable **Virtual-Display Ghost Lock** (physical monitor veiled above Menu Bar & Dock, physical HID blocked, Remote Desktop & Computer-Use Agents run unobstructed on a resolution-matched Virtual Main Display). `Lock OS + Keep Agents Awake` and Panels work immediately with zero permissions.
- **Ubuntu Linux 22.04 / 24.04+ (`x86_64`, X11 & Wayland)**: Installs into `~/.local/share/veil`, symlinks `~/.local/bin/veil`, and registers `~/.local/share/applications/veil.desktop`. **Zero input-grab hooks required.**
- **WSL2 (Linux guests on Windows)**: Running `install.sh` inside WSL2 automatically defaults to `--cli-only`, installing the **native Linux `veil` CLI** into `~/.local/bin/veil` (and removing any legacy `veil.exe` symlink). Native Linux `veil hook` writes atomic JSON batches directly to the Windows daemon's `inbox/` directory with zero WSL Interop process spawns. Pass `--full` instead to run the full Linux GUI under WSLg.
- **Windows 10 (20H1 / build 19041+) & Windows 11 (`x86_64`)**: See Option B below (zero admin rights required).
- Run `curl -fsSL https://raw.githubusercontent.com/kerwin612/veil/main/install.sh | bash -s -- --uninstall` anytime to remove cleanly (user config in `~/.config/veil` or `~/Library/Application Support/io.veil-rs.veil` is preserved).

### Option B — One-Line Windows Install (Recommended, Zero Admin)

```powershell
irm https://raw.githubusercontent.com/kerwin612/veil/main/install.ps1 | iex
```

Downloads the latest verified GitHub Release (`SHA256SUMS.txt` checked), installs into `%LOCALAPPDATA%\Veil`, adds `veil` to your user `PATH`, registers in Windows Installed Apps (zero admin), and creates a Start Menu shortcut. Run `.\install.ps1 -Uninstall` anytime to remove cleanly (user config & third-party plugins in `%APPDATA%\veil-rs\veil` are preserved).

> **Offline / Proxy / Restricted CDN install:** If you downloaded the release archive manually, pass `-ZipPath` to `install.ps1` (Windows) or `--archive ./veil-....tar.gz` to `install.sh` (macOS / Ubuntu).

### Option C — Portable Bundles (Zero-Install)

Download the archive for your OS from [GitHub Releases](https://github.com/kerwin612/veil/releases):
- `veil-vX.Y.Z-windows-x86_64.zip` — extract and launch `veil.exe`
- `veil-vX.Y.Z-macos-arm64.tar.gz` / `veil-vX.Y.Z-macos-x86_64.tar.gz` — drag `Veil.app` into `/Applications`
- `veil-vX.Y.Z-linux-x86_64.tar.gz` — extract and run `./veil`

Every official plugin lives in its own self-contained `plugins/<id>/` folder (same format as community plugins — drag in to install, delete to remove):

```text
Veil/
├── veil.exe                        # Microkernel runtime + Control Center + Lock & Panels GPU engine
├── plugins/                        # Self-contained official plugins (standard plugin.toml + isolated .exe)
│   ├── agent-radar/                # Native Windows + WSL2 process scanner
│   ├── http-gateway/               # Isolated loopback HTTP/1.1 bridge (127.0.0.1:17420)
│   ├── system-metrics/             # Host CPU / RAM / Disk telemetry
│   ├── busy-coder/                 # 8 FPS GPU PixelCanvas programmer pet
│   ├── away-notice/                # Zero-code Away Notice Board + Control Center GUI form
│   ├── cat-paw/                    # Zero-code spatial Lock overlays (`cursor` + `roamer`)
│   ├── cyber-stage/                # Zero-code cyberpunk Lock Screen preset
│   └── minimal-hud/                # Pure declarative TOML layouts
└── integrations/                   # Official Agent-side push hooks (Claude Code, Codex, Gemini, Cursor, OpenCode)
```

### Option D — 1-Line Setup Inside Your AI Coding Agent (Windows, macOS & Linux/WSL2)

Paste **one prompt** directly into **Claude Code** (or see prompts for [Gemini CLI, Cursor, OpenCode, and Codex CLI](integrations/INSTALL_PROMPTS.md)):

```text
Install Veil from the latest GitHub release of `kerwin612/veil` (using `install.ps1` on Windows, or `install.sh` on macOS/Linux/WSL2 — on WSL2 it automatically installs the native Linux `veil` CLI via `--cli-only`; NEVER symlink `veil.exe` inside WSL2), run `node <veil-dir>/integrations/install.mjs --agent claude-code` to install the official native `veil hook` telemetry hooks, ensure Veil is running on the host OS, and verify that `install.mjs` reports `[OK] Connected` so my Claude Code sessions stream live status (running / waiting for approval / done) to Veil.
```

Your coding agent will automatically download Veil, wire its own official native `veil hook` integration safely (zero Node.js, no open port), and stream live tool calls, permission prompts (`WaitingAttention`), and turn completions (`Done`) directly onto your Veil Lock Screen and Panels — including seamlessly from **WSL2** via native Linux `veil` + atomic file Inbox (zero WSL Interop spawns).

---

## Core Capabilities

### 1. Native Cross-Platform Capability Matrix

Veil speaks directly to each OS's native windowing, power, tray, and input subsystems — never faking capabilities that a display server intentionally forbids:

| Capability | Windows (Win32 + DWM — **Flagship**) | macOS (Virtual-Display Ghost Lock + AppKit + IOKit) | Ubuntu X11 (`x11rb` + D-Bus — **Zero-Permission**) | Ubuntu Wayland (`ksni` + systemd — **Zero-Permission**) |
| :--- | :--- | :--- | :--- | :--- |
| **OS Privacy Permissions Required** | None (zero admin) | Accessibility + Input Monitoring for Ghost Lock (none for Panels / `Lock OS + Keep Awake`) | **None** | **None** |
| **Ghost Lock (Remote Desktop / Agent Unobstructed)** | **Full** (`WDA_EXCLUDEFROMCAPTURE` + `WH_KEYBOARD_LL`/`WH_MOUSE_LL` `INJECTED` split + Argon2id + Dual Watchdog + `Ctrl+Alt+Del` Escalation) | **Full via Virtual-Display Isolation** (resolution-matched `CGVirtualDisplay` Main Display for Remote Desktop & Agents; physical monitor veiled above Menu Bar & Dock; `kCGAnnotatedSessionEventTap` `pid==0` vs `pid!=0` split; Dual Watchdog -> `SACLockScreenImmediate`) | **Not supported by X11/PipeWire** | **Not supported by Wayland** |
| **Full-Screen Surface** | **Ghost / Strict Lock Screen** (password-protected) | **Virtual-Display Ghost Lock** (password-protected; remote always unobstructed) + **`Lock OS + Keep Agents Awake`** | **Ambient Status Display** (instant `Esc` or HUD exit) | **Ambient Status Display** (native compositor fullscreen; instant `Esc` or HUD exit) |
| **One-Click Native OS Lock + Keep Agents Awake** | Built-in (`LockWorkStation` + Keep-Awake) | **`Lock OS + Keep Agents Awake`** (`IOPMAssertion` CPU/network awake + `SACLockScreenImmediate`) | **`Lock OS + Keep Agents Awake`** (`systemd-inhibit` + `loginctl lock-session`) | **`Lock OS + Keep Agents Awake`** (`systemd-inhibit` + `loginctl lock-session`) |
| **Background Coding Agents (Claude Code, Codex, Kimi, ZCode, Gemini, OpenCode)** | Full uninterrupted while locked | Full uninterrupted while OS-locked or in Ambient Display | Full uninterrupted while OS-locked or in Ambient Display | Full uninterrupted while OS-locked or in Ambient Display |
| **Multi-Instance Panels (Z-Order, Auto-Promote, Scoping)** | Full (`Topmost`/`Normal`/`Bottom`, click-through, capture exclusion) | Full (`NSWindowLevel`, `ignoresMouseEvents`, all Spaces) | Full (EWMH `_NET_WM_STATE`, XShape `SK::INPUT`) | Standard compositor windows |
| **Menu Bar / System Tray** | Win32 Tray (`tray-icon`) | Native macOS Menu Bar (main-thread `NSStatusItem`) | Pure-Rust D-Bus `StatusNotifierItem` (`ksni`, zero GTK) | Pure-Rust D-Bus `StatusNotifierItem` (`ksni`, zero GTK) |
| **Keep-Awake & Display Wake** | `SetThreadExecutionState` | `IOPMAssertion` (`IOKit`) | `systemd-inhibit` + `ScreenSaver` D-Bus | `systemd-inhibit` + `ScreenSaver` D-Bus |
| **Theme-Synced Titlebar** | DWM Dark Mode + Caption RGB | `NSAppearance` + Transparent Titlebar | `_GTK_THEME_VARIANT` | Native compositor chrome |
| **Launch at Login** | `HKCU\...\Run` | `~/Library/LaunchAgents/io.veil-rs.veil.plist` | `~/.config/autostart/veil.desktop` | `~/.config/autostart/veil.desktop` |

> **How Ghost Lock works across OSes & version notes:**
> - **Windows 10 (20H1+) / Windows 11**: Uses native DWM `WDA_EXCLUDEFROMCAPTURE` + `WH_KEYBOARD_LL`/`WH_MOUSE_LL` `INJECTED` splitting on the same display — zero flicker, zero admin.
> - **macOS 12+ (Apple Silicon & Intel, verified through macOS 26 Tahoe)**: Because modern macOS ScreenCaptureKit ignores `NSWindowSharingNone`, Veil uses a resolution-matched **Virtual Main Display** (`CGVirtualDisplay`) for Remote Desktop (Sunlogin/AweSun, ToDesk, UU Remote) & Computer-Use Agents while covering physical monitor(s) above Menu Bar & Dock (`CGShieldingWindowLevel`) and splitting physical HID (`pid == 0`) from remote/agent events (`pid != 0`). *(Note: `CGVirtualDisplay` is an undocumented CoreGraphics API also used by BetterDisplay & DeskPad; `Lock OS + Keep Agents Awake` uses only standard IOKit + macOS Lock as a zero-permission fallback.)*
> - **Ubuntu 22.04 / 24.04+ (X11 & Wayland)**: Focuses on zero-permission Multi-Instance Panels, frictionless `Esc`-to-exit Ambient Status Display, and one-click `Lock OS + Keep Agents Awake` (`systemd-inhibit` + `loginctl lock-session`).

### 2. Two Orthogonal Composable Primitives (`Lock Screen` & Multi-Instance `Panels`)
Both primitives share the **exact same Bus, native GPU (`iced 0.14` + `wgpu`) renderer, themes, floating hover scrollbars, and plugins**:

- **`Lock Screen` (Ghost Overlay Privacy Shield)**
  - Visual invisibility to screen capture (`WDA_EXCLUDEFROMCAPTURE`) so Computer-Use agents keep seeing your real desktop behind the veil.
  - Click-through + non-activating (`WS_EX_TRANSPARENT | WS_EX_NOACTIVATE`) paired with `WH_KEYBOARD_LL` / `WH_MOUSE_LL` **`INJECTED` flag splitting**: physical human input is blocked/captured for Argon2id password unlock while agent-simulated input passes straight through.
  - **Dual-Process Watchdog**: killing either process via Task Manager or crashing triggers an OS-level hard lock (`LockWorkStation()`) in `< 1 ms`. Optional `Ctrl+Alt+Del` Secure Desktop escalation included.
- **Multi-Instance `Panels` (Unlocked Programmable Windows)**
  - Create as many independent Panel instances as you want (`Panel 1` for Claude Code, `Panel 2` for Codex CLI, `Panel 3` as a large-print Notice Board, etc.) — each with its own **Base Z-Order** (`Topmost`, `Normal`, `Bottom`), **Visibility Lifecycle** (`Manual`, `Always On`, `Auto on Activity`), **Declarative Auto-Promote** (float a `Bottom` panel to `Topmost` without stealing focus when `Attention`/`Failed`/`Spotlight` triggers fire, then sink back after `demote_after_secs`), optional **Dedicated Global Hotkey** (alongside the global `Toggle All Panels` shortcut and dynamic per-panel system tray toggles), live glass opacity, click-through toggle, capture exclusion, and **Free Drag & Resize Edit Mode + Pin Lock**.
- **Composable Modules & Fine-Grained `ModuleScope` Routing**: Reorder (`↑`/`↓`), duplicate (`+ Dup`), and scope any built-in or plugin `[[modules]]` independently per Lock monitor or Panel by `namespace`, `key_filter` (`claude-*`, `owner`, `a*,b*`), `agent_source`, `agent_id_prefix`, `agent_tag`, or `widget_id_prefix` with instant hot-reload.

### 3. Two Clearly Separated Extension Ecosystems

| Ecosystem | Location | Runs Inside | Purpose |
| :--- | :--- | :--- | :--- |
| **Veil Plugins** | [`plugins/`](plugins/) + [`crates/veil-sdk/`](crates/veil-sdk/README.md) | Supervised by Veil's microkernel (`stdin/stdout` JSON-RPC) | Render GPU `PixelCanvas` animations, custom layouts (`[[layouts]]`), composable modules (`[[modules]]`), hardware telemetry, or passive process discovery. Any language works (see [`examples/python-plugin/`](examples/python-plugin/README.md)). |
| **Agent Integrations** | [`integrations/`](integrations/README.md) | Inside **Antigravity (`agy` / IDE), Claude Code, Gemini CLI, Cursor, OpenCode, Codex CLI, MiniMax Code (`mcode`), Kimi Code, ZCode, WorkBuddy / CodeBuddy, Qoder, Qwen Code, Trae** | Native agent hooks/plugins & Skills that **push** exact tool executions, approval prompts (`WaitingAttention`), and turn completions (`Done`) to Veil's local IPC (`veil hook`) or opt-in loopback HTTP API. |

### 4. Official Bundled Veil Plugins (100% Dogfooding, Zero Kernel Bloat)
- **[`plugins/http-gateway/`](plugins/http-gateway/README.md)** — Least-privilege loopback HTTP/1.1 bridge (`127.0.0.1:17420`, `bus.publish` + `display.wake` by default; `panel.control` & `panel.manage` declared as opt-in `optional_permissions` that stay off until explicitly user-granted in Control Center or `veil plugin grant`). Can be enabled or disabled in one click.
- **[`plugins/agent-radar/`](plugins/agent-radar/README.md)** — Passive Windows + WSL2 AI coding agent & local Ollama discovery (`veil-sdk`) covering **Antigravity (`agy` / IDE)**, Claude Code, Codex CLI, Gemini CLI, **MiniMax Code (`mcode`)**, Cursor, OpenCode, **Kimi Code (CLI & Desktop)**, **ZCode**, **WorkBuddy / CodeBuddy**, **Qoder**, **Qwen Code**, **Trae**, **Tongyi Lingma**, **Baidu Comate**, Windsurf, Kiro, and Aider — automatically yielding to richer Agent-side push integrations to prevent duplicate cards.
- **[`plugins/system-metrics/`](plugins/system-metrics/README.md)** — Host CPU, Memory, and per-volume Disk space monitoring (`std/widgets` & `custom/system-metrics`).
- **[`plugins/busy-coder/`](plugins/busy-coder/README.md)** — 8 FPS GPU pixel-art programmer/hacker pet built on `veil-sdk` (`PixelCanvas` + `ActionButton` + `[[modules]]`), reacting live to real AI Agent states and user clicks.
- **[`plugins/minimal-hud/`](plugins/minimal-hud/README.md)** — Zero-code declarative TOML layout plugin (`layout.provide`).
- **[`plugins/away-notice/`](plugins/away-notice/README.md)** — Zero-code declarative large-print Away Notice Board (`away-notice:banner` module + `away-notice:lock` layout) with a built-in Control Center GUI form (`Plugins → Away Notice Board → Configure` or `Surfaces → Input`) for human `custom/notice/owner` posts plus non-clobbering AI Agent notes on `custom/notice/<agent>`.
- **[`plugins/cat-paw/`](plugins/cat-paw/README.md)** — Zero-code Spatial Lock Screen Overlay showcase (`[[overlays]]`): ships both `cat-paw:cursor` (`pointer_sprite`, 60fps mouse/RDP/CUA companion cursor) and `cat-paw:roamer` (`spatial_actor`, zero-mouse event-driven & Bus-directed companion that patrols cards, darts to tap notices/attention alerts with ripples & bubbles, and serves as a reference template for custom mascot plugins) — 100% invisible to Remote Desktop & Computer-Use Agents.

---

## Build & Package from Source

```bash
# 1. Build daemon + all official bundled plugins (Windows / macOS / Ubuntu Linux)
cargo build --release --workspace

# 2. Optional: package native release bundles (same artifacts as GitHub Releases)
# Windows (PowerShell):  .\scripts\package-windows.ps1 -SkipBuild
# macOS (Bash):          ./scripts/package-macos.sh --skip-build
# Ubuntu Linux (Bash):   ./scripts/package-linux.sh --skip-build

# 3. Optional CLI setup & self-check
./target/release/veil passwd
./target/release/veil doctor --verify-watchdog
```

> **Ubuntu build prerequisites:** `sudo apt-get install -y libxdo-dev libxkbcommon-dev` (no GTK / AppIndicator packages required — Veil's tray uses pure-Rust D-Bus `ksni`).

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
# Multi-instance Panels with per-module ModuleScope routing
veil panel add claude-live --title "Claude Live" --z-order topmost --visibility on_activity --promote attention,spotlight --module builtin:stage --scope-key "claude-*"
veil panel z-order claude-live topmost --duration 30
veil panel list
```

Loopback HTTP API (`127.0.0.1:17420`, served by the isolated `plugins/http-gateway/` plugin):
- `GET /api/v1/health` · `GET /api/v1/guide` · `GET /api/v1/status` · `GET /api/v1/snapshot` · `GET /api/v1/layouts` · `GET /api/v1/modules` · `GET /api/v1/overlays` · `GET /api/v1/geometry` · `GET /api/v1/panels` · `GET /api/v1/plugins`
- `POST /api/v1/agents` · `POST /api/v1/widgets` · `POST /api/v1/logs` · `POST /api/v1/channels` · `POST /api/v1/stage` · `POST /api/v1/display/wake` · `POST /api/v1/rpc` (privileged kernel RPCs like `unlock`/`shutdown`/`lock` are rejected with `403 Forbidden`)
- Opt-in Panel orchestration (requires explicit user grant on `http-gateway`): `POST /api/v1/panels` (`panel.manage`) · `PATCH /api/v1/panels/:id` (`panel.control`) · `DELETE /api/v1/panels/:id` (`panel.manage`)

---

## Documentation & Community

- [ARCHITECTURE.md](ARCHITECTURE.md) — Microkernel, Lock + Multi-Instance Panels GPU engine, and security model
- [PLUGIN_DEVELOPMENT.md](PLUGIN_DEVELOPMENT.md) — Complete guide to writing Veil plugins (Rust `veil-sdk` & Python/Node/Go wire protocol)
- [integrations/README.md](integrations/README.md) & [integrations/INSTALL_PROMPTS.md](integrations/INSTALL_PROMPTS.md) — Official Claude Code, Gemini CLI, Cursor, OpenCode & Codex CLI integrations
- [CONTRIBUTING.md](CONTRIBUTING.md) · [RELEASING.md](RELEASING.md) · [CHANGELOG.md](CHANGELOG.md) · [SECURITY.md](SECURITY.md)
- Dual-licensed under [MIT](LICENSE-MIT) or [Apache-2.0](LICENSE-APACHE).
