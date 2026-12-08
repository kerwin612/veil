# `busy-coder` — Official Veil Pixel Pet Plugin

An official pixel-art "Busy Coder / Hacker" pet plugin built **100% on Veil's public `veil-sdk`** — zero internal kernel access, zero special privileges.

## What It Demonstrates for Plugin Developers
- **Unified Bidirectional SDK (`veil-sdk`)**: Subscribes to `bus.subscribe` events (`SnapshotChanged`, `LockRequested`) and calls `client.get_snapshot(...)` to react live to real AI Agents reported by `agent-radar`, CLI, or HTTP API.
- **Generic GPU `PixelCanvas`**: Publishes 52×24 pixel frames at 8 FPS via `client.publish_pixel_frame("busy-coder", "frame", ...)` rendered hardware-accelerated on `wgpu`.
- **Interactive `ui_action` Callbacks**: Clicking the pixel stage (`pet`) or the `Feed Coffee` / `Next Pose` `ActionButton`s dispatches `PluginEvent::UiAction` straight back to this plugin (active in Safe Lock Preview and on any Panel with `Click-Through When Pinned` turned OFF).

## Included Layouts & Modules
- **`busy-coder:panel`** — Standalone Panel pixel workstation + live fake-busy command + interactive buttons + live CPU/RAM widgets (usable on any Topmost, Normal, or Bottom Panel).
- **`busy-coder:lock`** — Fullscreen Hacker Workstation Lock Screen with large pixel stage, scrolling kernel terminal, real AI Agent status, and Veil's native Argon2id Unlock HUD.
- **`busy-coder:stage`** — Composable `[[modules]]` fragment mountable alongside other modules inside `builtin:lock-default` or `builtin:panel-default`.
