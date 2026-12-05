# Contributing to Veil

Thank you for your interest in contributing to **Veil**! Veil is dual-licensed under MIT and Apache-2.0 and welcomes contributions across core platform backends, UI polish, official plugins, and AI coding agent integrations.

## Prerequisites
- **Rust**: `1.85+` (MSRV enforced by CI and `clippy::incompatible_msrv`)
- **Windows**: MSVC toolchain (`x86_64-pc-windows-msvc`) — primary supported OS for full Ghost Overlay + InputGate + Watchdog features
- **Linux**: `libgtk-3-dev libayatana-appindicator3-dev libxdo-dev libxkbcommon-dev`
- **macOS**: Xcode Command Line Tools

## Development Workflow

```powershell
# Build entire workspace (daemon + all official plugins)
cargo build --workspace

# Format code (required by CI)
cargo fmt --all

# Lint with strict warnings-as-errors (required by CI)
cargo clippy --workspace --all-targets -- -D warnings

# Run all unit & E2E tests
cargo test --workspace
```

## Workspace Structure
- `crates/veil-protocol/` — Versioned v1 IPC/HTTP/Layout/Plugin wire protocol
- `crates/veil-sdk/` — Public Rust SDK for third-party and official Veil plugins
- `crates/veil-core/` — StateHub Bus, Argon2id AuthGate, config, themes, composable layout engine
- `crates/veil-platform/` — Cross-platform trait + Windows Ghost Overlay / InputGate / Keep-Awake backend (macOS & Linux native implementations welcome!)
- `crates/veil-watchdog/` — Dual-process crash/kill hard-lock Watchdog
- `crates/veil-plugin/` — Unified least-privilege plugin supervisor
- `crates/veil-ipc/` — OS-native local IPC server & client (Windows Named Pipe / Unix Domain Socket)
- `crates/veil-ui/` — Iced 0.14 + wgpu 3-Surface renderer, Control Center, and Tray/Hotkeys
- `crates/veil/` — Unified `veil` CLI + daemon + watchdog entry binary
- `plugins/` — Official bundled Veil-side plugins (`http-gateway`, `agent-radar`, `system-metrics`, `busy-coder`, `minimal-hud`)
- `integrations/` — Official **Agent-side** hooks & plugins (`claude-code`, `gemini-cli`, `cursor`, `opencode`, `codex-cli`)

## Great Ways to Contribute
1. **New Veil-side Plugins (`plugins/` or community repos)** — See [PLUGIN_DEVELOPMENT.md](PLUGIN_DEVELOPMENT.md).
2. **New Agent-side Integrations (`integrations/`)** — Add native lifecycle hooks for more coding agents / IDEs / MCP orchestrators.
3. **macOS & Linux Platform Backends (`crates/veil-platform/src/unix_impl.rs`)** — Implement native screen-capture exclusion, input gating, global hotkeys, and startup registration on macOS/Wayland/X11.
4. **Themes & Composable Layouts** — Contribute clean dark/light themes or minimalist layouts.

## Security & Release Process
- Please **do not** open public issues for security vulnerabilities (especially around InputGate bypasses, Watchdog evasion, or Argon2id unlock handling). See [SECURITY.md](SECURITY.md).
- For versioning, tagging, and release procedures, see [RELEASING.md](RELEASING.md).
