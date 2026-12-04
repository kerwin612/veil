# Veil Architecture

Veil is structured as a strict, acyclic Cargo Workspace separating protocol contracts, state management, OS-specific guards, process supervision, transport, and GPU UI rendering.

```
                   ┌──────────────────────────────┐
                   │   veil (single binary CLI)   │
                   │  daemon | --watchdog | cli   │
                   └──────┬──────────┬────────────┘
                          │          │
             ┌────────────▼───┐  ┌───▼────────────┐
             │    veil-ui     │  │    veil-ipc    │
             │ (Iced + Tray)  │  │ (Pipe + HTTP)  │
             └───┬───────┬────┘  └───────┬────────┘
                 │       │               │
      ┌──────────▼──┐  ┌─▼──────────┐    │
      │veil-watchdog│  │ veil-core  ◄────┘
      └──────┬──────┘  │(Hub/Config)│
             │         └─────┬──────┘
      ┌──────▼──────────┐    │
      │  veil-platform  │    │
      │ (OS Trait Impl) │    │
      └──────┬──────────┘    │
             │               │
      ┌──────▼───────────────▼──────┐
      │        veil-protocol        │
      │   (Versioned v1 Schema)     │
      └─────────────────────────────┘
```

## Crate Responsibilities

| Crate | Purpose |
| :--- | :--- |
| `veil-protocol` | Versioned v1 wire types (`AgentReport`, `WidgetItem`, `LogEntry`, `IpcRequest`, `IpcResponse`, `PlatformCapabilitiesDto`). Zero OS or UI dependencies. |
| `veil-core` | `StateHub` (thread-safe telemetry store, TTL heartbeat expiration, broadcast events), Argon2id `AuthGate`, TOML config & theme engine. |
| `veil-platform` | Cross-platform `PlatformBackend` trait + `WindowsBackend` (Ghost Overlay, `WH_*_LL` `INJECTED` split, persistent `SetThreadExecutionState` thread, multi-monitor enumeration, Secure Desktop detection) + structured Unix/macOS backend scaffolding. |
| `veil-watchdog` | Dual-process bidirectional watchdog using an un-spoofable anonymous OS pipe + symmetric process wait (`WaitForSingleObject` on Windows). |
| `veil-ipc` | Windows Named Pipe / Unix Domain Socket IPC server & client, plus a lightweight loopback HTTP/1.1 JSON API (`127.0.0.1`). |
| `veil-ui` | `iced 0.14` headless `daemon` multi-monitor dashboard renderer, programmatic tray icon, global hotkey listener, and `notify` hot-reload config watcher. |
| `veil` | Unified single-binary CLI entrypoint combining daemon startup, `--watchdog` mode, telemetry reporting commands, and `veil doctor` diagnostics. |

## Adding a New Platform Backend (macOS / Linux)

Implement `veil_platform::PlatformBackend` and return accurate runtime flags from `capabilities()`:
- **macOS**: `IOPMAssertionCreateWithName` (keep-awake), `NSWindow.sharingType = .none` + `ignoresMouseEvents` (Ghost Overlay), `CGEventTap` with `eventSourceStateID` (human vs agent input split), `SACLockScreenImmediate` (hard lock).
- **Linux**: D-Bus `ScreenSaver.Inhibit` (keep-awake), `XShape` / empty `wl_region` (click-through), `evdev` vs `uinput` (input split), `loginctl lock-session` (hard lock). Unsupported capabilities (e.g., capture exclusion on certain Wayland compositors) must report `false` in `PlatformCapabilitiesDto` so the UI degrades cleanly.
