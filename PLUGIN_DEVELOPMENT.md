# Veil Plugin Development Guide

This guide covers building **Veil-side plugins** (installed under `plugins/` and supervised by Veil's microkernel).

> **Not looking for Veil-side plugins?**
> If you want an AI coding agent (**Claude Code, Gemini CLI, Cursor, OpenCode, Codex CLI**) to push rich session progress, tool calls, and approval prompts *into* Veil, see **[integrations/README.md](integrations/README.md)** — those are **Agent-side integrations** that run inside the coding agent, completely separate from Veil plugins.

---

## 1. Microkernel Mental Model

Veil does **not** force plugins into artificial buckets ("collectors" vs "themes" vs "widgets"). Every plugin is simply a folder containing a `plugin.toml` manifest declaring **least-privilege permissions**:

| Permission | Kind | Capability Granted |
| :--- | :--- | :--- |
| `bus.publish` | Standard | Publish to `std/agents`, `std/widgets`, `std/logs`, and `custom/<namespace>/<key>` (excluding protected `custom/veil/*` & `custom/notice/owner`) |
| `bus.subscribe` | Standard | Receive live `snapshot_changed` and `lock_requested` events via `stdin` |
| `layout.provide` | Standard | Register whole-surface layouts (`[[layouts]]`), composable modules (`[[modules]]`), and spatial Lock overlays (`[[overlays]]`) |
| `theme.provide` | Standard | Register or hot-reload theme palettes |
| `display.wake` | Standard | Request rate-limited, bounded (`5..=300`s) Screen Care / OS display wake (never unlocks) |
| `session.lock` | Standard | Request engaging the soft lock screen (can never unlock) |
| `session.keep_awake` | Standard | Toggle OS Keep-Awake state |
| `panel.control` | **Opt-in (`optional_permissions`)** | Dynamically show/hide, re-layer (`topmost`/`normal`/`bottom`), or move/resize existing Panels with `allow_plugin_control = true` — **denied by default** until user-granted in Control Center → Plugins or `veil plugin grant` |
| `panel.manage` | **Opt-in (`optional_permissions`)** | Create, update, or remove Panels (including ephemeral `ttl_secs` boards, bounded by `max_panels`) — **denied by default** until user-granted |

### Hard Security Red Lines (Never Grantable)
No plugin can ever:
- Intercept raw physical keystrokes or read password plaintext
- Silently unlock the screen or disarm the Dual-Process Watchdog
- Hijack active layouts without explicit user selection
- Shut down the Veil daemon, grant itself permissions, or control other plugins

---

## 2. Self-Contained Plugin Package Standard

Every Veil plugin — whether official bundled (`<veil-dir>/plugins/<id>/`) or community third-party (`%APPDATA%/veil-rs/veil/plugins/<id>/`, opened via **Control Center → Plugins → Open Plugins Folder**) — uses the **exact same self-contained folder standard**:

```text
my-plugin/
├── plugin.toml          # Required manifest (id, version, permissions, entry/layouts/modules)
├── my-plugin(.exe|.py)  # Optional executable placed right inside the plugin folder (omit for pure TOML plugins)
└── layouts/
    ├── panel.toml       # Optional whole-surface layout (`[[layouts]]`)
    └── module.toml      # Optional composable module fragment (`[[modules]]`)
```

**Distribution convention for community plugin authors:**
- Host your plugin in its own GitHub repository and publish a `.zip` archive whose root contains `plugin.toml` + any binary/script/TOML assets (matching the folder above).
- Users can install any plugin offline by unzipping it into `%APPDATA%/veil-rs/veil/plugins/<id>/` and clicking **Restart / Reload** in Control Center (and upcoming `veil plugin install <owner/repo>` + registry support will consume this exact same package layout with upfront permission review).

### Example `plugin.toml`

```toml
id = "my-plugin"
name = "My Awesome Plugin"
version = "0.1.0"
description = "Publishes custom telemetry and a composable GPU module."
author = "Your Name"
permissions = ["bus.publish", "bus.subscribe", "layout.provide"]
# Optional high-capability permissions stay OFF by default until explicitly user-granted:
# optional_permissions = ["panel.control", "panel.manage"]

# Optional executable (any language: Rust binary, python3, node, etc.)
entry = "python3"
args = ["main.py"]
auto_restart = true

# Optional: Composable module users can mount, duplicate, reorder, and scope (`ModuleScope`) on Lock Screen & Panels
[[modules]]
id = "my-plugin:card"
name = "My Live Card"
description = "Composable card showing live custom telemetry."
file = "layouts/module.toml"

# Optional: Whole-surface layout candidate users can select on Lock Screen (`lock`) or Panels (`panel`)
[[layouts]]
id = "my-plugin:panel"
name = "My Custom Panel"
surface = "panel"
monitor_role = "primary"
file = "layouts/panel.toml"
```

---

## 3. Declarative GPU Layout & Module Reference (`LayoutNode`)

Both whole-surface layouts (`[[layouts]]`, wrapped in a `LayoutDocument` with `root = ...`) and composable modules (`[[modules]]`, directly a `LayoutNode`) share the exact same GPU-accelerated AST rendered natively by `iced + wgpu`.

### Supported Nodes (`type = "..."`)

| Node `type` | Purpose & Key Fields |
| :--- | :--- |
| `column` / `row` | Flex containers (`spacing`, `padding`, `width`, `height`, `align`, `children`) |
| `card` | Styled elevated container (`title`, `padding`, `background`, `border`, `radius`, `child`) |
| `scroll` | macOS-style floating hover-reveal vertical scroll container (`width`, `height`, `child`) |
| `spacer` | Flexible or fixed space (`width`, `height`) |
| `divider` | Hairline divider (`color`, `thickness`) |
| `text` | Static or template text (`content`, `size`, `color`, `monospace = true/false`) |
| `badge` | Pill badge (`label`, `color`) |
| `progress_bar` | Smooth progress bar (`value`, `girth`, `color`) |
| `bento_grid` / `carousel` | Viewport-aware zero-scroll grid (`spacing`, `max_columns`) and Smart-Stack card carousel (`interval_secs`, `show_indicator`) |
| `anchor` | Explicitly exposes a node's rendered `(x, y, width, height)` bounding box to spatial overlays & `GET /api/v1/geometry` |
| `sparkline` / `ticker` / `terminal_feed` | GPU glowing area waveform, horizontal scrolling marquee, and recessed monospace console |
| `pixel_canvas` | **Generic GPU pixel-art / sparkline / sprite stage** bound to `custom/<namespace>/<key>` (`namespace`, `key`, `width`, `height`, `on_click_action`) |
| `action_button` | **Interactive button** dispatching `ui_action` back to `target_plugin` (`label`, `target_plugin`, `action`, `color`) |
| `slot_status_bar` | Built-in Lock top status bar |
| `slot_clock` | Live local clock (`size`, `show_date`, `show_seconds`, `align`) |
| `slot_agent_list` | Live `std/agents` feed (`compact`, `max_items`, `filter_source`, `filter_id_prefix`, `filter_tag`, `only_active`, `show_empty_hint`) |
| `slot_widget_grid` | Live `std/widgets` cards (`max_items`, `compact`, `filter_id_prefix`) |
| `slot_log_stream` | Live `std/logs` stream (`limit`, `filter_source`, `height`) |
| `slot_channel_view` / `slot_channel_feed` | Key/value table or pinned-hero multi-source feed of `custom/<namespace>` (supports `key_filter`) |
| `slot_stage` | Agent Live Stage (`namespace`, `key_filter`, `title`, `interval_secs`, `empty_text`) |
| `slot_unlock_hud` | Desensitized password unlock bar (auto-injected by kernel if a Lock layout omits it) |

### Template Variables in `text` & `badge`
- `{{now.time}}`, `{{now.date}}`
- `{{headline}}`, `{{monitor}}`
- `{{status.active_agents}}`, `{{status.total_agents}}`, `{{status.attention_count}}`, `{{status.widget_count}}`, `{{status.locked_elapsed}}`
- `{{channel.<namespace>.<key>}}` — live interpolated value from any plugin's custom Bus channel (`—` when unset).
- `{{channel.<namespace>.<key>|<fallback>}}` — same as above, using `<fallback>` when unset or empty (empty fallback `|` collapses the text/badge cleanly).

### GPU `PixelCanvas` Frame Schema (`PixelFrame`)
Publish a JSON object to `custom/<namespace>/<key>`:
```json
{
  "width": 16,
  "height": 8,
  "bg": "#070B14",
  "palette": { "g": "#34D399", "c": "#38BDF8" },
  "rows": [
    "................",
    "....gggggggg....",
    "...gccccccccg...",
    "....gggggggg...."
  ]
}
```
`.` and spaces are transparent. Runs of identical pixels are batched automatically on the GPU.

---

## 4. Building Plugins in Rust (`veil-sdk`)

Add `veil-sdk` to your `Cargo.toml` — see [crates/veil-sdk/README.md](crates/veil-sdk/README.md) and the full official reference plugin [plugins/busy-coder/src/main.rs](plugins/busy-coder/src/main.rs).

```rust
use std::time::Duration;
use veil_sdk::{PluginEvent, VeilPluginClient};

fn main() {
    let client = VeilPluginClient::connect("my-plugin").expect("connect");
    loop {
        while let Some(ev) = client.try_recv_event() {
            match ev {
                PluginEvent::SnapshotChanged { .. } => {
                    if let Ok(snap) = client.get_snapshot(Duration::from_millis(300)) {
                        let _ = client.publish_channel(
                            "my-plugin",
                            "agents",
                            serde_json::json!(snap.status.active_agents),
                            Some(30),
                        );
                    }
                }
                PluginEvent::UiAction { action, .. } => {
                    let _ = client.publish_channel(
                        "my-plugin",
                        "status",
                        serde_json::json!(format!("Clicked: {action}")),
                        Some(30),
                    );
                }
                PluginEvent::Shutdown => return,
                _ => {}
            }
        }
        std::thread::sleep(Duration::from_millis(250));
    }
}
```

---

## 5. Building Plugins in Python, Node.js, or Go (Wire Protocol)

Veil's plugin transport is **one JSON object per line** over `stdin` (Host → Plugin) and `stdout` (Plugin → Host).

1. **Handshake (Plugin → Host on stdout)**:
   ```json
   {"kind":"hello","protocol_version":1}
   ```
2. **Host Welcome (Host → Plugin on stdin)**:
   ```json
   {"kind":"welcome","veil_version":"0.1.0","protocol_version":1,"granted_permissions":["bus_publish","bus_subscribe"]}
   ```
3. **Publish a Widget or Channel (Plugin → Host on stdout)**:
   ```json
   {"kind":"request","correlation_id":"1","request":{"type":"publish_channel","entry":{"namespace":"my-plugin","key":"mood","value":"happy","ttl_secs":30,"updated_at":"2026-01-01T00:00:00Z"}}}
   ```
4. **Receive Bus Events & UI Clicks (Host → Plugin on stdin)**:
   ```json
   {"kind":"event","event":"snapshot_changed","payload":{"revision":42}}
   {"kind":"event","event":"ui_action","payload":{"action":"ping","payload":{}}}
   ```

See the complete zero-dependency Python example in **[examples/python-plugin/](examples/python-plugin/README.md)**!

---

## 6. Debugging & Verification

```powershell
# Inspect discovered plugins, state, permissions, and last_error
veil plugin list

# Inspect registered layouts and active bindings
veil layout list

# Inspect live Bus snapshot (agents, widgets, channels, logs)
curl http://127.0.0.1:17420/api/v1/snapshot
```
