# Veil Microkernel Architecture

Veil is designed as a **security-first microkernel** with a **unified capability-based plugin host**, **3 composable OS surfaces (`Lock`, `Hud`, `Desktop`)**, a **universal declarative GPU `LayoutDocument` renderer (`iced` + `wgpu`)**, and an **open push telemetry API** for external AI coding agent integrations.

```text
   External AI Coding Agents (Push rich session/tool/approval state via HTTP/CLI)
   ┌─────────────────────────────────────────────────────────────────────────┐
   │  integrations/: Claude Code · Gemini CLI · Cursor · OpenCode · Codex    │
   └────────────────────────────────────┬────────────────────────────────────┘
                                        │ POST http://127.0.0.1:17420/api/v1/*
                                        ▼
                    ┌──────────────────────────────────────────┐
                    │        veil (unified single binary)      │
                    │       daemon | --watchdog | cli          │
                    └──────┬─────────────┬──────────────┬──────┘
                           │             │              │
              ┌────────────▼───┐   ┌─────▼──────┐   ┌───▼──────────┐
              │    veil-ui     │   │veil-plugin │   │   veil-ipc   │
              │ 3-Surface GPU  │   │Supervisor &│   │ Named Pipe + │
              │ Layout & Pixel │   │Perm Gate   │   │ Loopback HTTP│
              │ Canvas Engine  │   │ui_action   │   │ Telemetry API│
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
       └──────────────────────────▲──────────────────────────┘
                                  │  (strictly public protocol only)
               ┌──────────────────┴─────────────────────────────────┐
               │             Official Veil-Side Plugins             │
               │  plugins/agent-radar     (AI process & Ollama)     │
               │  plugins/system-metrics  (CPU, RAM & Disk volumes) │
               │  plugins/busy-coder      (GPU PixelCanvas pet)     │
               │  plugins/minimal-hud     (declarative TOML layout) │
               └────────────────────────────────────────────────────┘
```

## Architectural Principles

1. **Clear Separation: Veil Plugins (`plugins/`) vs Agent Integrations (`integrations/`)**
   - **Veil-side plugins (`plugins/`)** run inside Veil's supervised `PluginHost` under least-privilege permissions (`bus.publish`, `bus.subscribe`, `layout.provide`, `theme.provide`, `session.lock`, `session.keep_awake`).
   - **Agent-side integrations (`integrations/`)** live inside external coding agents (Claude Code hooks, Gemini CLI hooks, Cursor hooks, OpenCode plugins, Codex notify) and push exact tool calls, approval prompts (`WaitingAttention`), and turn completions (`Done`) directly to Veil's loopback HTTP API.
2. **No Business-Semantic Plugin Buckets**: Core does not hardcode "collectors" vs "reactors" vs "pets". Every plugin uses the same public stdio JSON-RPC protocol (`veil-sdk` for Rust, or plain JSON lines for Python/Node/Go).
3. **100% Native Layout & Module Parity**: Built-in surfaces (`builtin:lock-default`, `builtin:hud-default`, `builtin:desktop-default`) are dynamically composed from the exact same `LayoutDocument` / `LayoutNode` AST (`PixelCanvas`, `ActionButton`, `Scroll`, `Slot*`) available to third-party plugins via `[[layouts]]` and composable `[[modules]]`.
4. **Explicit User Arbitration**: Plugins only register candidate layouts and modules; only the user selects active layouts, reorders modules (`↑`/`↓`), and toggles visibility per surface.
5. **Immutable Security Kernel**: Plugins are strictly barred from raw physical keystrokes, password verification, unlocking, Watchdog control, and daemon shutdown. Primary `Lock` surfaces automatically enforce a kernel fallback `SlotUnlockHud` if any layout omits it.
