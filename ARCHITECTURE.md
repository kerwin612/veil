# Veil Microkernel Architecture

Veil is designed as a **security-first microkernel** with a **unified capability-based plugin host**, **3 OS surface modes (`Lock`, `Hud`, `Desktop`)**, and a **universal declarative GPU `LayoutDocument` renderer**.

```
                   ┌──────────────────────────────────────────┐
                   │        veil (unified single binary)      │
                   │      daemon | --watchdog | cli           │
                   └──────┬─────────────┬──────────────┬──────┘
                          │             │              │
             ┌────────────▼───┐   ┌─────▼──────┐   ┌───▼──────────┐
             │    veil-ui     │   │veil-plugin │   │   veil-ipc   │
             │ 3-Surface GPU  │   │Supervisor &│   │ Named Pipe + │
             │ Layout Engine  │   │Perm Gate   │   │ Loopback HTTP│
             └───┬───────┬────┘   └─────┬──────┘   └──────┬───────┘
                 │       │              │                 │
      ┌──────────▼──┐  ┌─▼──────────────▼─────────────────▼─┐
      │veil-watchdog│  │             veil-core              │
      └──────┬──────┘  │ Unified Bus (std/* + custom/*)     │
             │         │ Layout Registry & User Arbitration │
      ┌──────▼─────────┴─┐  Argon2id AuthGate · Config/Theme│
      │  veil-platform   │                                  │
      │ Lock/Hud/Desktop │                                  │
      └──────┬───────────┴──────────────┬───────────────────┘
             │                          │
      ┌──────▼──────────────────────────▼───────────────────┐
      │                    veil-protocol                    │
      │  Versioned v1 Contracts · LayoutDocument · PluginRPC│
      └──────────────────────────▲──────────────────────────┘
                                 │  (strictly public protocol only)
              ┌──────────────────┴──────────────────┐
              │       Official Template Plugins     │
              │  plugins/agent-radar (stdio RPC)    │
              │  plugins/minimal-hud (declarative)  │
              └─────────────────────────────────────┘
```

## Architectural Principles

1. **No Business-Semantic Plugin Buckets**: Core does not distinguish "collectors" from "reactors". Every plugin is a uniform unit declaring least-privilege `PluginPermission` capabilities (`bus.publish`, `bus.subscribe`, `layout.provide`, `theme.provide`, `session.lock`, `session.keep_awake`).
2. **Well-Known Contracts + Generic Bus**: `std/agents`, `std/widgets`, and `std/logs` provide shared semantic contracts so any telemetry producer works out of the box with any Layout plugin, while `custom/<namespace>/<key>` allows plugins to introduce bespoke data schemas freely.
3. **100% Native Layout Parity**: Official built-in layouts (`builtin:lock-default`, `builtin:hud-default`, `builtin:desktop-default`, etc.) are constructed with the exact same `LayoutDocument` AST as third-party Layout plugins.
4. **Explicit User Arbitration for Singletons**: Multiple plugins can publish to the Bus concurrently, whereas screen surface ownership (`lock_primary`, `lock_secondary`, `hud`, `desktop`) is explicitly arbitrated by user config (`veil layout use ...`).
5. **Immutable Security Kernel**: Plugins execute out-of-process (or as pure declarative TOML/JSON) and are strictly barred from physical keystrokes, password verification, unlocking, Watchdog control, and daemon shutdown. Primary `Lock` surfaces automatically enforce a kernel fallback `SlotUnlockHud` if a custom layout omits it.
