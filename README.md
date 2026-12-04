# Veil

**A pure-Rust Ghost-Surface runtime and AI Agent telemetry dashboard for Windows (with cross-platform microkernel architecture for macOS & Linux).**

Veil started as a Ghost-Overlay lock screen that keeps CLI, client, and Computer-Use AI agents running while hiding your desktop — and evolved into a clean **Microkernel + 3-Surface Runtime (`Lock`, `Hud`, `Desktop`)** with a unified, least-privilege plugin architecture.

---

## Core Capabilities

### 1. Three Composable Desktop Surfaces (`SurfaceKind`)
All three surfaces share the **exact same telemetry Bus, `LayoutDocument` GPU renderer (`iced` + `wgpu`), themes, and plugins**:

- **`Lock` Surface (Ghost Overlay Lock Screen)**
  - Visual invisibility to screen capture (`WDA_EXCLUDEFROMCAPTURE`) so Computer-Use agents keep seeing your real desktop behind the veil.
  - Click-through + non-activating (`WS_EX_TRANSPARENT | WS_EX_NOACTIVATE`) paired with `WH_KEYBOARD_LL` / `WH_MOUSE_LL` **`INJECTED` flag splitting**: physical human input is blocked/captured for Argon2id password unlock while agent-simulated input passes straight through.
  - **Dual-Process Watchdog**: killing either process via Task Manager or crashing triggers an OS-level hard lock (`LockWorkStation()`) in `< 1 ms`. Optional `Ctrl+Alt+Del` Secure Desktop escalation included.
- **`Hud` Surface (Floating HUD while Unlocked)**
  - Always-on-top floating overlay (`veil surface hud on`) with click-through (`WS_EX_TRANSPARENT | WS_EX_NOACTIVATE`), live glass opacity slider (`LWA_ALPHA`), and **Unlock & Drag / Resize Edit Mode** (unlock to freely drag and resize anywhere across monitors, then Pin & Lock to persist `(x, y, width, height)` and restore click-through). Visible over Remote Desktop by default; optional screen-capture exclusion (`WDA_EXCLUDEFROMCAPTURE`) can be toggled per surface.
- **`Desktop` Surface (Bottom-Most Ambient Board while Unlocked)**
  - Pinned behind normal windows (`HWND_BOTTOM`, `veil surface desktop on`) for ambient desktop telemetry without fragile Explorer `WorkerW` hacks — also supports **Unlock & Drag / Resize Edit Mode + Pin Lock** and live glass opacity.

### 2. Microkernel Unified Plugin System (Zero Artificial Categories)
- Veil's kernel does **not** hardcode "collector" vs "reactor" buckets — every plugin is simply a plugin declaring least-privilege permissions in `plugin.toml` (`bus.publish`, `bus.subscribe`, `layout.provide`, `theme.provide`, `session.lock`, `session.keep_awake`).
- **100% Capability Parity**: Even Veil's own default `Lock`, `Hud`, and `Desktop` layouts are rendered from the exact same `LayoutDocument` AST available to third-party Layout plugins.
- **Full Orthogonality**: Replacing the Lock or HUD layout via a Layout plugin (`veil layout use lock minimal-hud:lock`) has **zero impact** on any other plugin, CLI, or HTTP client publishing to `std/agents`, `std/widgets`, `std/logs`, or `custom/<namespace>`.
- **Explicit User Arbitration**: Plugins only register candidate layouts; only the user selects which layout owns each surface.
- **Hard Security Red Lines**: No plugin can ever read raw physical keystrokes, access password plaintext, silently unlock, or disarm the Watchdog. Even if a third-party Lock layout omits `SlotUnlockHud`, Veil's kernel automatically overlays a safety Unlock bar.

### 3. Official Template Plugins & Unified SDK (100% Dogfooding)
- **[`crates/veil-sdk/`](crates/veil-sdk/README.md)** — Official Rust plugin SDK over Veil's language-agnostic stdio JSON-RPC protocol (bidirectional pub/sub, `get_snapshot`, `ui_action` callbacks, and `PixelGrid` GPU canvas builder).
- **[`plugins/agent-radar/`](plugins/agent-radar/README.md)** — An ordinary `bus.publish` plugin (zero internal Veil imports) focused purely on auto-discovering running Claude Code, OpenCode, Codex CLI, Gemini CLI, Antigravity, Cursor, Computer-Use workers, and local Ollama models, publishing live telemetry to `std/agents`, `std/widgets`, and `custom/agent-radar`.
- **[`plugins/system-metrics/`](plugins/system-metrics/README.md)** — A standalone `bus.publish` plugin publishing host CPU, Memory, and per-volume Disk space (`C:\`, `D:\`, etc.) to `std/widgets` and `custom/system-metrics`.
- **[`plugins/busy-coder/`](plugins/busy-coder/README.md)** — An animated GPU pixel-art "Busy Coder / Hacker" pet plugin built on `veil-sdk` (`bus.publish` + `bus.subscribe` + `layout.provide`), rendering live 8 FPS pixel workstations onto `PixelCanvas` for `Lock`, `Hud`, and `Desktop` while reacting to real AI Agent activity and interactive `ActionButton` / stage clicks (`ui_action`).
- **[`plugins/minimal-hud/`](plugins/minimal-hud/README.md)** — A zero-code declarative TOML layout plugin (`layout.provide`) that completely replaces both `Lock` and `Hud` surfaces while rendering live data from `agent-radar`, `system-metrics`, and CLI reports.

### 4. Control Center GUI & Ergonomics
- **Segmented Surface Controls**: Dedicated `Lock Screen`, `Floating HUD`, and `Desktop Board` sub-tabs plus a separate `Appearance` tab, live hot-reloadable global hotkeys with Active/Conflict status badges, Windows Startup toggle, and Safe Lock Preview.
- **Single-Instance Guard**: Launching `veil.exe` while already running brings the existing Control Center window straight to the foreground.

---

## Quick Start

### 1. Build Workspace (Daemon + Official Plugins)
```powershell
cargo build --release --workspace
```
Produces:
- `target/release/veil.exe` (unified tray daemon, Watchdog, Control Center, GPU renderer, and CLI)
- `target/release/veil-plugin-agent-radar.exe` (official AI agent & Ollama discovery plugin)
- `target/release/veil-plugin-system-metrics.exe` (official host CPU, Memory & Disk telemetry plugin)
- `target/release/veil-plugin-busy-coder.exe` (official pixel-art Busy Coder pet plugin built on `veil-sdk`)

### 2. Set Lock Password & Run Self-Check
```powershell
veil passwd
veil doctor --verify-watchdog
```

### 3. Start Veil (with Official Plugins Enabled)
```powershell
$env:VEIL_PLUGINS_DIR = "C:\path\to\veil\plugins"
Start-Process .\target\release\veil.exe
```

### 4. Try All 3 Surfaces & Plugin Orthogonality
```powershell
# Inspect loaded plugins and available layouts
veil plugin list
veil layout list

# Push demo telemetry & custom channel data
veil demo
veil channel publish my-app status '"healthy"'

# Turn on the click-through, capture-excluded floating Ghost HUD
veil surface hud on

# Swap Lock & HUD layouts completely to the official minimal-hud template plugin
veil layout use lock minimal-hud:lock
veil layout use hud minimal-hud:hud

# Engage Ghost Lock Screen (or press Ctrl+Alt+L)
veil lock
```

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

Loopback HTTP API (`127.0.0.1:17420`):
- `GET /api/v1/health` · `GET /api/v1/status` · `GET /api/v1/snapshot`
- `GET /api/v1/layouts` · `GET /api/v1/plugins`
- `POST /api/v1/agents` · `POST /api/v1/widgets` · `POST /api/v1/logs` · `POST /api/v1/channels` · `POST /api/v1/layouts` · `POST /api/v1/lock` · `POST /api/v1/rpc`

---

## Documentation & License

- [ARCHITECTURE.md](ARCHITECTURE.md) — Microkernel, 3-surface engine, and plugin protocol details
- [SECURITY.md](SECURITY.md) — Threat model, Ghost Overlay caveats, and plugin security red lines
- Dual-licensed under [MIT](LICENSE-MIT) or [Apache-2.0](LICENSE-APACHE).
