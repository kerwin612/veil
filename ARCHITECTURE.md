# Veil Microkernel Architecture

Veil is designed as a **clean, minimal security microkernel** with a **unified capability-based plugin host**, **2 orthogonal OS surface primitives (`Lock` + multi-instance `Panel`)**, and a **universal declarative GPU `LayoutDocument` renderer (`iced` + `wgpu`)**.

Protocol bridges such as the loopback HTTP/1.1 telemetry gateway run as ordinary, least-privilege plugins (`plugins/http-gateway/`) over Veil's unified `veil-sdk` stdio JSON-RPC bus.

```text
   External AI Coding Agents (Push rich session/tool/approval state via HTTP)
   ┌─────────────────────────────────────────────────────────────────────────┐
   │  integrations/: Claude Code · Gemini CLI · Cursor · OpenCode · Codex    │
   └────────────────────────────────────┬────────────────────────────────────┘
                                        │ POST http://127.0.0.1:17420/api/v1/*
                                        ▼
               ┌─────────────────────────────────────────────────────┐
               │       Official Veil-Side Plugins (User-Space)       │
               │  plugins/http-gateway   (127.0.0.1:17420, opt-in)   │
               │  plugins/agent-radar    (passive PID + auto-yield)  │
               │  plugins/system-metrics (CPU, RAM & Disk volumes)   │
               │  plugins/busy-coder     (GPU PixelCanvas pet)       │
               │  plugins/minimal-hud    (declarative TOML layout)   │
               └────────────────────────┬────────────────────────────┘
                                        │ Public stdio JSON-RPC (`veil-sdk`)
                                        ▼
                    ┌──────────────────────────────────────────┐
                    │         veil (Core Microkernel)          │
                    │        daemon | --watchdog | cli         │
                    └──────┬─────────────┬──────────────┬──────┘
                           │             │              │
              ┌────────────▼───┐   ┌─────▼──────┐   ┌───▼──────────┐
              │    veil-ui     │   │veil-plugin │   │   veil-ipc   │
              │ Lock & Panels  │   │Supervisor &│   │ OS Local IPC │
              │ GPU Layout &   │   │Perm/Grant  │   │ Named Pipe / │
              │ Overlay Engine │   │ui_action   │   │ Unix Socket  │
              └───┬───────┬────┘   └─────┬──────┘   └──────┬───────┘
                  │       │              │                 │
       ┌──────────▼──┐  ┌─▼──────────────▼─────────────────▼─┐
       │veil-watchdog│  │             veil-core              │
       └──────┬──────┘  │ Unified Bus (std/* + custom/*)     │
              │         │ Panels Engine & ModuleScope Router │
       ┌──────▼─────────┴─┐  Argon2id AuthGate · Config/Theme│
       │  veil-platform   │                                  │
       │ Lock & Panel Z   │                                  │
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

1. **Clean Kernel / Plugin Separation & Mechanism-vs-Policy Grants**: Veil's core exposes OS-local IPC (Windows Named Pipe / Unix Domain Socket) for CLI & single-instance focus and has **zero HTTP knowledge**. External HTTP ingestion runs isolated in `plugins/http-gateway/` with least-privilege default permissions (`bus.publish`, `display.wake`), while high-capability panel orchestration (`panel.control`, `panel.manage`) is declared under `optional_permissions` and stays **denied (`403`) by default** until explicitly user-granted in `[plugins.grants]` — activating immediately with zero restart.
2. **Clear Separation: Veil Plugins (`plugins/`) vs Agent Integrations (`integrations/`)**:
   - **Veil-side plugins (`plugins/`)** extend Veil itself and communicate via the unified Bus (`veil-sdk` / stdio JSON-RPC).
   - **Agent-side integrations (`integrations/`)** live inside Claude Code, Gemini CLI, Cursor, OpenCode, and Codex CLI, pushing exact tool/approval/completion events into `plugins/http-gateway/`.
3. **Cooperation Over Duplication**: Using Veil's unified Bus (`bus.subscribe` + `get_snapshot`), `agent-radar` automatically yields whenever an official push integration is actively reporting for that same coding agent — zero duplicate cards.
4. **100% Native Layout, ModuleScope & Overlay Parity**: Both core primitives (**`Lock`** and multi-instance **`Panel`**) are dynamically composed from the exact same `LayoutDocument` / `LayoutNode` AST (`BentoGrid`, `Carousel`, `Sparkline`, `TerminalFeed`, `Ticker`, `PixelCanvas`, `ActionButton`, `Anchor`, `Slot*`) available to third-party plugins via `[[layouts]]`, scoped `[[modules]]` (`ModuleScope`), and full-screen spatial `[[overlays]]`.
5. **Immutable Security Red Lines**: No plugin can ever intercept raw keystrokes, access password plaintext, unlock the session, disarm the Watchdog, grant itself permissions, write to kernel-owned `custom/veil/*` or human `custom/notice/owner`, or shut down Veil.
