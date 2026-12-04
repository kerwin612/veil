# Veil Microkernel Architecture

Veil is designed as a **strictly minimal, zero-TCP-port security microkernel** with a **unified capability-based plugin host**, **3 composable OS surfaces (`Lock`, `Hud`, `Desktop`)**, and a **universal declarative GPU `LayoutDocument` renderer (`iced` + `wgpu`)**.

External network listeners (like the loopback HTTP/1.1 telemetry bridge) do **not** live inside the kernel — they run as ordinary, least-privilege user-space plugins (`plugins/http-gateway/`) over Veil's unified `veil-sdk` stdio JSON-RPC bus.

```text
   External AI Coding Agents (Push rich session/tool/approval state via HTTP)
   ┌─────────────────────────────────────────────────────────────────────────┐
   │  integrations/: Claude Code · Gemini CLI · Cursor · OpenCode · Codex    │
   └────────────────────────────────────┬────────────────────────────────────┘
                                        │ POST http://127.0.0.1:17420/api/v1/*
                                        ▼
               ┌─────────────────────────────────────────────────────┐
               │       Official Veil-Side Plugins (User-Space)       │
               │  plugins/http-gateway   (127.0.0.1:17420, bus.pub)  │
               │  plugins/agent-radar    (passive PID + auto-yield)  │
               │  plugins/system-metrics (CPU, RAM & Disk volumes)   │
               │  plugins/busy-coder     (GPU PixelCanvas pet)       │
               │  plugins/minimal-hud    (declarative TOML layout)   │
               └────────────────────────┬────────────────────────────┘
                                        │ Public stdio JSON-RPC (`veil-sdk`)
                                        ▼
                    ┌──────────────────────────────────────────┐
                    │   veil (Zero-TCP-Port Microkernel)       │
                    │        daemon | --watchdog | cli         │
                    └──────┬─────────────┬──────────────┬──────┘
                           │             │              │
              ┌────────────▼───┐   ┌─────▼──────┐   ┌───▼──────────┐
              │    veil-ui     │   │veil-plugin │   │   veil-ipc   │
              │ 3-Surface GPU  │   │Supervisor &│   │ OS Local IPC │
              │ Layout & Pixel │   │Perm Gate   │   │ Named Pipe / │
              │ Canvas Engine  │   │ui_action   │   │ Unix Socket  │
              └───┬───────┬────┘   └─────┬──────┘   └──────┬───────┘
                  │       │              │                 │
       ┌──────────▼──┐  ┌─▼──────────────▼─────────────────▼─┐
       │veil-watchdog│  │             veil-core              │
       └──────┬──────┘  │ Unified Bus (std/* + custom/*)     │
              │         │ Layout & Module Registry/Composer  │
       ┌──────▼─────────┴─┐  Argon2id AuthGate · Config/Theme│
       │  veil-platform   │                                  │
       │ Lock/Hud/Desktop │                                  │
       │ Drag/Pin/Opacity │                                  │
       └──────┬───────────┴──────────────┬───────────────────┘
              │                          │
       ┌──────▼──────────────────────────▼───────────────────┐
       │             veil-protocol  +  veil-sdk              │
       │ Versioned v1 Contracts · LayoutNode · PixelFrame    │
       │ Language-Agnostic Stdio JSON-RPC · ui_action Events │
       └─────────────────────────────────────────────────────┘
```

## Architectural Principles

1. **Zero TCP Ports in the Security Kernel**: Veil's core only exposes OS-local IPC (Windows Named Pipe / Unix Domain Socket) for CLI & single-instance focus. External HTTP ingestion runs isolated in `plugins/http-gateway/` with **only `bus.publish` permission** — any privileged RPC (`unlock`, `shutdown`, `lock`, `set_active_layout`) is automatically rejected by `PluginHost`.
2. **Clear Separation: Veil Plugins (`plugins/`) vs Agent Integrations (`integrations/`)**:
   - **Veil-side plugins (`plugins/`)** extend Veil itself and communicate via the unified Bus (`veil-sdk` / stdio JSON-RPC).
   - **Agent-side integrations (`integrations/`)** live inside Claude Code, Gemini CLI, Cursor, OpenCode, and Codex CLI, pushing exact tool/approval/completion events into `plugins/http-gateway/`.
3. **Cooperation Over Duplication**: Using Veil's unified Bus (`bus.subscribe` + `get_snapshot`), `agent-radar` automatically yields whenever an official push integration is actively reporting for that same coding agent — zero duplicate cards.
4. **100% Native Layout & Module Parity**: Built-in surfaces (`Lock`, `Hud`, `Desktop`) are dynamically composed from the exact same `LayoutDocument` / `LayoutNode` AST (`PixelCanvas`, `ActionButton`, `Scroll`, `Slot*`) available to third-party plugins via `[[layouts]]` and composable `[[modules]]`.
5. **Immutable Security Red Lines**: No plugin can ever intercept raw keystrokes, access password plaintext, unlock the session, disarm the Watchdog, or shut down Veil.
