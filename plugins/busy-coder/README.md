# `busy-coder` — Official Veil Pixel Pet Plugin

An official pixel-art "Busy Coder / Hacker" pet plugin built **100% on Veil's public `veil-sdk`** — zero internal kernel access, zero special privileges.

## What It Demonstrates for Plugin Developers
- **Unified Bidirectional SDK (`veil-sdk`)**: Subscribes to `bus.subscribe` events (`SnapshotChanged`, `LockRequested`) and calls `client.get_snapshot(...)` to react live to real AI Agents reported by `agent-radar`, CLI, or HTTP API.
- **Generic GPU `PixelCanvas`**: Publishes 52×24 pixel frames at 8 FPS via `client.publish_pixel_frame("busy-coder", "frame", ...)` rendered hardware-accelerated on `wgpu`.
- **Interactive `ui_action` Callbacks**: Clicking the pixel stage (`pet`) or the `Feed Coffee` / `Next Pose` `ActionButton`s dispatches `PluginEvent::UiAction` straight back to this plugin (active in Safe Lock Preview and whenever HUD `Click-Through When Pinned` is OFF).

## Included Layouts
- **`busy-coder:hud`** — Floating HUD pixel workstation + live fake-busy command + interactive buttons + live CPU/RAM widgets.
- **`busy-coder:lock`** — Fullscreen Hacker Workstation Lock Screen with large pixel stage, scrolling kernel terminal, real AI Agent status, and Veil's native Argon2id Unlock HUD.
