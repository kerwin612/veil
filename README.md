# Veil

**A pure-Rust Ghost-Overlay lock screen and AI Agent telemetry dashboard.**

Keep your desktop visually shielded from passersby while **CLI agents, background clients, AND visual Computer-Use Agents (CUA)** continue running uninterrupted behind the veil — with a dual-process Watchdog that falls back to a true OS lock (`Win + L`) if anything crashes or tries to tamper with it.

---

## Why Veil?

Locking Windows (`Win + L`) suspends or disrupts many local AI workflows (CLI coding agents, headless/headed browsers, local LLM workers, and GUI Computer-Use agents). Tools like PowerToys Awake keep the machine awake, but leave your workspace wide open on screen when you step away from your desk.

**Veil** solves both problems in one lightweight, zero-Chromium Rust binary:

- **Ghost Overlay Mode (Computer-Use Friendly)**
  - Uses `WDA_EXCLUDEFROMCAPTURE` so the lock screen is **opaque to human eyes** on your monitor, yet **invisible to screen-capture APIs** used by Computer-Use agents.
  - Uses `WS_EX_TRANSPARENT | WS_EX_NOACTIVATE` + low-level `WH_KEYBOARD_LL` / `WH_MOUSE_LL` **`INJECTED` flag splitting**: physical human mouse/keyboard events are blocked/captured for password entry, while software-injected agent input (`SendInput`, PyAutoGUI, UIA) passes straight through to underlying windows without stealing focus.
- **Built-in Keep-Awake** — Replaces PowerToys Awake with a persistent `SetThreadExecutionState` thread.
- **Dual-Process Watchdog Fallback** — Spawns a symmetric watchdog child connected over an anonymous OS pipe. Normal password unlock disarms cleanly; killing either process via Task Manager or crashing triggers an OS-level hard lock (`LockWorkStation()`) in `< 1 ms`. Optional `Ctrl+Alt+Del` Secure Desktop detection escalates immediately too.
- **Live Agent Telemetry Dashboard** — Native GPU-rendered (`iced` + `wgpu`) multi-monitor lock screen displaying real-time Agent task cards, progress bars, attention alerts, custom widgets, and activity logs pushed over Named Pipe IPC or loopback HTTP (`127.0.0.1:17420`).
- **Extensible & Cross-Platform by Design** — Clean Cargo Workspace with a `PlatformBackend` trait and `PlatformCapabilities` discovery, ready for macOS and Linux backends.

---

## Quick Start

### 1. Build
```powershell
cargo build --release
```
The single binary is produced at `target/release/veil.exe`.

### 2. Set Your Lock Password (Argon2id)
```powershell
veil passwd
```

### 3. Run Diagnostics
```powershell
veil doctor --verify-watchdog
```

### 4. Start the Tray Daemon
```powershell
veil
```
Veil sits silently in your system tray (with 0 windows open until locked) and listens on:
- Global hotkey: `Ctrl+Alt+L` (configurable in `config.toml`)
- Local IPC: `\\.\pipe\veil-daemon-v1` (Windows) / `/tmp/veil-daemon-v1.sock` (Unix)
- Loopback HTTP API: `http://127.0.0.1:17420`

### 5. Preview the Dashboard & Lock
```powershell
veil demo
veil lock
```
Type your password directly on your physical keyboard and press `Enter` to unlock (`Esc` clears input).

---

## Reporting Agent Progress (CLI & HTTP)

Any CLI tool, Python/Node script, Coding Agent, Computer-Use Agent, or MCP server can push live status to the lock screen:

### Via `veil` CLI
```powershell
# Update an agent task card
veil report --id "claude-1" --title "Claude Code" --source cli --status running --progress 65 --step "Running unit tests..."

# Highlight an agent needing human approval
veil report --id "cua-qa" --title "Computer-Use QA" --source computer-use --status waiting --progress 90 --step "Ready to submit order"

# Push custom metrics/widgets
veil widget set --id "gpu" --label "GPU VRAM" --value "14.2 / 24 GB" --progress 59.2 --tone info

# Stream an activity log line
veil log --source "claude-1" --level success "All 48 tests passed"
```

### Via Loopback HTTP API (`127.0.0.1:17420`)
```bash
curl -X POST http://127.0.0.1:17420/api/v1/agents \
  -H "Content-Type: application/json" \
  -d '{
    "id": "agent-1",
    "title": "Nightly Refactor",
    "source": "python",
    "status": "running",
    "progress": 42.0,
    "step": "Applying AST transforms"
  }'
```

Endpoints:
- `GET /api/v1/health`
- `GET /api/v1/status`
- `GET /api/v1/snapshot`
- `POST /api/v1/agents`
- `POST /api/v1/widgets`
- `POST /api/v1/logs`
- `POST /api/v1/lock`
- `POST /api/v1/rpc`

---

## Customization & Themes

View your config path and export a theme to customize:
```powershell
veil config path
veil config export-theme obsidian   # presets: obsidian, aurora, amber
```
Editing `config.toml` or `theme.toml` hot-reloads automatically while Veil is running.
Secondary monitor modes (`config.toml -> [display] secondary_mode`): `clock`, `logs`, `blackout`, `mirror`.

---

## Security & Threat Model

Please read [SECURITY.md](SECURITY.md) for the exact threat model, Ghost Overlay caveats, and Watchdog guarantees.

## License

Dual-licensed under [MIT](LICENSE-MIT) or [Apache-2.0](LICENSE-APACHE), at your option.
