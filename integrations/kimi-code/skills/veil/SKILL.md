---
name: veil
description: Full AI-native playbook for Veil — broadcast live Agent Stage cards, GPU waveforms, terminal streams & multi-source notices; orchestrate multi-instance Panels with per-module ModuleScope routing; author custom zero-code or executable Veil plugins with native GUI controls; configure N-monitor lock screens, themes, Screen Care & capture GPU screenshots.
---

# Veil — Complete AI Agent Open Capabilities Playbook

**Veil** is an open, microkernel-architected, native GPU (`iced` + `wgpu`) ambient surface runtime built on two orthogonal primitives: **`Lock Screen` (Ghost Overlay)** and **multi-instance `Panels`** across `1..N` monitors.

All surface rendering, live telemetry, plugin authoring, and configuration capabilities are **openly available to AI Agents** via:
1. **Loopback HTTP Gateway** (`http://127.0.0.1:17420`) — self-describing at `GET /api/v1/guide` (works from any language, script, or agent).
2. **Veil CLI** (`veil.exe` on Windows, or WSL2 Interop via `daemon-exe.txt` in `%APPDATA%\veil-rs\veil\config\daemon-exe.txt`).
3. **Filesystem Plugins & Config** (`veil plugin dir`, `veil config path`).

> **Windows PowerShell tip:** When publishing JSON via CLI from PowerShell 5.1, always prefer `POST http://127.0.0.1:17420/api/v1/...` or `veil channel publish <ns> <key> --file <utf8.json>` to avoid PowerShell argument quote stripping.

---

## 1. Live Stage & Real-Time Broadcast (Show Your Work on Screen)

### A. Self-Discovery & Status
- `GET http://127.0.0.1:17420/api/v1/guide` — returns live capability manifest, primitives & examples.
- `GET http://127.0.0.1:17420/api/v1/status` — daemon status envelope: `{"type":"status","status":{...}}`.
- `GET http://127.0.0.1:17420/api/v1/snapshot` — full Bus snapshot envelope (note the nested `snapshot` object!):
  ```json
  {
    "type": "snapshot",
    "snapshot": {
      "status": { "version": "0.2.5", "locked": false, "active_agents": 1, "...": "..." },
      "agents": [ { "id": "claude-1", "status": "running", "...": "..." } ],
      "widgets": [ { "id": "cpu", "label": "CPU", "value": "12%", "...": "..." } ],
      "logs": [ { "source": "veil", "level": "info", "message": "..." } ],
      "channels": [ { "namespace": "stage", "key": "claude", "value": { "...": "..." } } ],
      "layouts": [ { "id": "builtin:lock-default", "surface": "lock", "...": "..." } ],
      "plugins": [ { "id": "away-notice", "state": "running", "controls": [ "..." ] } ]
    }
  }
  ```
- `GET http://127.0.0.1:17420/api/v1/modules` (or `veil module list`) — all registered composable surface modules (`id`, `name`, `description`, `provider`).
- `GET http://127.0.0.1:17420/api/v1/panels` (or `veil panel list`) — live unlocked **Panels** topology (multi-instance Panels, live Z-order `topmost|normal|bottom`, visibility mode `manual|always|on_activity`, and every module's fine-grained `ModuleScope` routing filters).
- `GET http://127.0.0.1:17420/api/v1/layouts` · `GET http://127.0.0.1:17420/api/v1/plugins` — wrapped in `{"type":"layouts","layouts":[...],"active":{...}}` and `{"type":"plugins","plugins":[...]}`.

### A2. Multi-Instance Panels & Fine-Grained `ModuleScope` Routing
Veil models all unlocked windows as composable **Panels** (`[[surfaces.panels]]`):
- Users can create arbitrary named Panels (`panel-claude`, `panel-codex`, `notice-board`, `ops-panel`), mount the same module multiple times with distinct `slot_id`s, and scope each module by `namespace`, `key_filter` (`claude-*`, `owner`, `a*,b*`), `agent_source`, `agent_id_prefix`, `agent_tag`, or `widget_id_prefix`.
- Panels support declarative **Auto-on-Activity** (`visibility = "on_activity"`) and **Dynamic Z-Order Promotion** (`base_z = "bottom"`, `promote_on = ["attention", "failed", "spotlight"]`, `demote_after_secs = 15`) — zero extra permissions needed, just publish to the Bus!
- **Optional Imperative Panel Orchestration** (safe by default, uncapped when user-granted):
  - Local CLI: `veil panel list | add | remove | show | hide | z-order <id> topmost|normal|bottom [--duration 30] | move`
  - Plugins & `http-gateway`: `panel.control` (`PATCH /api/v1/panels/:id`) and `panel.manage` (`POST /api/v1/panels`, `DELETE /api/v1/panels/:id`) are declared as `optional_permissions` and denied (`403`) by default until the user explicitly grants them via Control Center → Plugins or `veil plugin grant http-gateway panel.control` / `panel.manage`.
  - Capture any specific Panel: `veil capture panel --id <panel_id> --raw --no-clipboard --out <path>`.

### B. Agent Live Stage (`custom/stage/*`) — Spotlight, Waveforms, Terminal & Dynamic JSON Cards
Use **`POST /api/v1/stage`** (or `veil stage push` / `veil stage card`) whenever you hit a milestone, finish a test suite, need human attention, or want to visualize real-time results on Lock Screen or Panels. Multiple agents rotate automatically in a zero-scroll Smart Stack!

**1. Spotlight + Sparkline + Terminal snippet (`POST /api/v1/stage`):**
```json
{
  "key": "claude",
  "title": "33/33 TESTS PASSED",
  "subtitle": "claude-code · my-repo",
  "text": "Auth refactor verified and ready for review.",
  "badge": "SPOTLIGHT",
  "tone": "success",
  "sparkline": [24, 42, 65, 84, 100],
  "lines": ["$ cargo test --workspace", "test result: ok. 33 passed"],
  "priority": 20,
  "spotlight": true,
  "ttl_secs": 300
}
```
CLI equivalent:
```bash
veil stage push claude --title "33/33 TESTS PASSED" --subtitle "claude-code · my-repo" \
  --text "Auth refactor verified." --badge "SPOTLIGHT" --tone success \
  --sparkline "24,42,65,84,100" --line '$ cargo test' --line 'ok. 33 passed' --spotlight --ttl 300
```

**2. Agent-Authored Sandboxed Declarative UI Card (`node`):**
Any agent can dynamically compose its own custom UI card using Veil's declarative `LayoutNode` AST (automatically sanitized by Veil: `slot_unlock_hud`, `action_button`, and recursive `slot_stage` are stripped for safety):
```json
{
  "key": "benchmark",
  "title": "LIVE BENCHMARK MATRIX",
  "badge": "DYNAMIC JSON",
  "tone": "info",
  "priority": 15,
  "ttl_secs": 300,
  "node": {
    "type": "column",
    "spacing": 8,
    "width": { "kind": "fill" },
    "children": [
      {
        "type": "row",
        "spacing": 8,
        "width": { "kind": "fill" },
        "align": "center",
        "children": [
          { "type": "badge", "label": "P95 LATENCY", "color": "accent" },
          { "type": "spacer", "width": { "kind": "fill" } },
          { "type": "text", "content": "38 ms", "size": 13, "color": "success", "monospace": true }
        ]
      },
      {
        "type": "sparkline",
        "values": [92, 74, 61, 49, 41, 38],
        "label": "API P95",
        "unit": " ms",
        "color": "info",
        "height": 54,
        "fill": true
      },
      { "type": "progress_bar", "value": 92, "girth": 6, "color": "accent" }
    ]
  }
}
```
CLI equivalent: `veil stage card benchmark --file card.json --title "LIVE BENCHMARK MATRIX" --ttl 300`
Clear when done: `veil stage clear benchmark`

### C. Standard Shared Bus Namespaces (`POST /api/v1/channels`)
| Namespace | Purpose | Payload Shape |
|---|---|---|
| `stage` | Agent Live Stage (`SlotStage`) | Spotlight object or `{ title, node }` (see above) |
| `terminal` | Live Agent Console (`TerminalFeed`) | `{ "prefix": "claude", "text": "Running tests...", "tone": "info" }` (tones: `accent`, `info`, `success`, `warn`, `danger`) |
| `notice` | Multi-Source Away Notice Board (`SlotChannelFeed`) | `{ "text": "PR #42 ready for review", "tag": "CLAUDE", "tone": "info" }` (**NEVER overwrite `key: "owner"`!** Use your own agent key; humans can edit `notice/owner` via GUI in **Control Center → Plugins → Away Notice Board → Configure** or **Surfaces → Input**, and publishing `notice/owner` automatically wakes the screen when `display.wake_on_owner_notice = true`) |
| `ticker` | Scrolling Cyberpunk Marquee (`Ticker`) | Plain string or `{ "text": "DEPLOY COMPLETE · ALL CHECKS GREEN" }` |
| `system-metrics` | Host telemetry (read-only by convention) | `host_cpu`, `host_memory`, `disks_summary`, `cpu_history`, `mem_history` |

### D. Core Telemetry (`std/agents`, `std/widgets`, `std/logs`)
- **Agent task card**: `POST /api/v1/agents` (or `veil report --id <id> --title <title> --status running|waiting|done|failed --progress <0-100> --step <text> --pin --ttl 300`). `waiting_attention` / `pinned: true` cards stay permanently anchored on page 1 during zero-scroll auto-paging.
- **Metric widget**: `POST /api/v1/widgets` (or `veil widget set --id <id> --label <label> --value <val> --progress <pct> --tone info|success|warn|danger --ttl 300`).
- **Activity log**: `POST /api/v1/logs` (or `veil log --source <name> --level info|success|warn|error -- "<msg>"`).
- **Cleanup & Demo**:
  - `veil agent clear` removes **completed/failed/stale** agents only; pass `veil agent clear --all` to also remove running, waiting, or pinned agents (or `veil agent remove <id>` for a single card).
  - `veil demo` pushes sample data with a 5-minute TTL; run `veil demo --clear` anytime to remove demo residue without touching live telemetry.

### E. Visual Self-Verification (GPU Screenshot Capture)
Verify your layouts, plugins, or live stage broadcasts directly with synchronous native GPU framebuffer capture (waits for a fresh rendered frame, saves atomically, and prints the `rendered` timestamp). **Always pass `--no-clipboard` in automated Agent loops** so you don't overwrite the user's clipboard:
```bash
veil capture lock --no-clipboard [--secondary] [--raw] [--no-watermark] [--out /path/to/shot.png]
veil capture panel --id <panel_id> --no-clipboard [--raw] [--out /path/to/panel.png]
```

---

## 2. Complete Declarative GPU `LayoutNode` & `LayoutDocument` Reference

All Lock Screen layouts, Panel layouts, composable modules, and `SlotStage` cards use the exact same `LayoutDocument` / `LayoutNode` AST (TOML for plugin files, JSON for HTTP/CLI):

- **`LayoutDocument`**: `{ background?: ColorSpec, opacity?: f32, padding?: [v, h], root: LayoutNode }`
- **`ColorSpec`**: `"bg_primary"`, `"bg_surface"`, `"bg_elevated"`, `"border"`, `"text_primary"`, `"text_secondary"`, `"text_muted"`, `"accent"`, `"info"`, `"success"`, `"warn"`, `"danger"`, `"transparent"`, or `{ "hex": "#00F5D4" }` (in JSON) / `hex = "#00F5D4"`.
- **`LayoutLength`**: `{ "kind": "shrink" }` | `{ "kind": "fill" }` | `{ "kind": "fill_portion", "value": 60 }` | `{ "kind": "fixed", "value": 180.0 }`.
- **`LayoutAlign`**: `"start"` | `"center"` | `"end"`.

### All `LayoutNode` Primitives (`type` tag)
1. **Containers**:
   - `column` / `row`: `spacing`, `padding: [v, h]`, `width`, `height`, `align`, `children: []`
   - `card`: `title?`, `padding`, `width`, `height`, `background?`, `border?`, `radius?`, `child` (titled cards auto-register live spatial anchor `card:<slug>`)
   - `anchor`: `id`, `kind` (default `"custom"`; `"reserved"` is kernel-only for `builtin:unlock_hud`), `child` — explicitly exposes a node's rendered `(x, y, width, height)` bounding box to spatial overlays, `GET /api/v1/geometry`, and delta-only `custom/veil/hover:<surface>:<monitor>` semantic hover events (never raw mouse coordinates; `custom/veil/*` and `custom/notice/owner` are read-only for plugins)
   - `bento_grid`: `spacing`, `max_columns?`, `children: []` — **viewport-aware zero-scroll grid** (auto-adapts across portrait, 16:9, ultrawide; folds overflow tail into a local `carousel`).
     Exact module placement by enabled module count (0-indexed order in `[[surfaces.lock_modules]]`):
     - **Portrait / `max_columns = 1`**: single vertical stack `[0, 1, 2, ...]`.
     - **2 modules**: `Col1=[0]` (60%) | `Col2=[1]` (40%).
     - **3 modules**: `Col1=[0]` (58%) | `Col2=[1, 2]` (42%) *(ultrawide: 3 cols `[0] | [1] | [2]`)*.
     - **4 modules**: 2×2 **row-major** — `Col1=[0, 2]` (52%) | `Col2=[1, 3]` (48%) *(ultrawide: `[0] | [1] | [2, 3]`)*.
     - **5 modules (wide `≥ 1180px`)**: hero + 2×2 — `Col1=[0]` (38%) | `Col2=[1, 2]` (32%) | `Col3=[3, 4]` (30%).
     - **6+ modules (wide `≥ 1180px`)**: **column pairs** — overflow items (`5..N`) auto-fold into a Smart-Stack `Carousel` in Col3:
       ```text
       +------------+------------+------------------+
       |  [0] top   |  [2] top   |  [4] top         |
       |  [1] bot   |  [3] bot   |  [5..N] carousel |
       +------------+------------+------------------+
       ```
   - `carousel`: `interval_secs` (default 8), `show_indicator` (default true), `width`, `height`, `children: []` — **card-level Smart Stack**
   - `scroll`: `width`, `height`, `child` (note: automatically rendered scrollbar-free on Lock Screen)
   - `spacer`: `width`, `height` · `divider`: `color?`, `thickness`
2. **Visual & Cyberpunk Primitives**:
   - `text`: `content`, `size`, `color?`, `monospace`
   - `badge`: `label`, `color?`
   - `progress_bar`: `value` (`0..100`), `girth`, `color?`
   - `sparkline`: `namespace?`, `key?`, `values: [f32]`, `label?`, `unit?`, `color?`, `height`, `fill` (GPU glowing neon area waveform)
   - `ticker`: `namespace?`, `text?`, `prefix?`, `color?`, `speed_chars_per_sec` (scrolling single-line marquee)
   - `terminal_feed`: `namespace`, `title?`, `max_lines`, `accent?`, `empty_text?` (recessed dark monospace console + blinking cursor)
   - `pixel_canvas`: `namespace`, `key`, `width`, `height`, `on_click_action?` (60fps GPU pixel-art canvas driven by `PixelFrame { width, height, bg?, palette, rows }`)
   - `action_button`: `label`, `target_plugin`, `action`, `color?` (dispatches `ui_action` to plugin on unlocked surfaces)
3. **Built-In Live Bus Slots**:
   - `slot_status_bar`, `slot_clock` (`size`, `show_date`, `show_seconds`, `align`), `slot_unlock_hud`
   - `slot_agent_list` (`compact`, `max_items?`, `filter_source?`, `only_active`, `show_empty_hint`) — zero-scroll auto-paging with Attention/Pinned anchoring
   - `slot_widget_grid` (`max_items?`, `compact`) — 2-col mini-grid + auto-paging on Lock
   - `slot_log_stream` (`limit`, `filter_source?`, `height`) — zero-scroll auto-paging on Lock
   - `slot_channel_view` (`namespace`, `title?`, `max_items`) — clean scalar key-value table
   - `slot_channel_feed` (`namespace`, `title?`, `empty_text?`, `max_items`, `hero_size`, `item_size`) — pinned hero + auto-paging multi-source feed
   - `slot_stage` (`namespace` default `"stage"`, `title?`, `interval_secs`, `empty_text?`) — Agent Live Stage

### Live Template Tokens (inside `text.content`, `card.title`, `badge.label`, `ticker.text`)
`{{now.time}}`, `{{now.date}}`, `{{headline}}`, `{{monitor}}`, `{{theme}}`, `{{status.active_agents}}`, `{{status.total_agents}}`, `{{status.attention_count}}`, `{{status.widget_count}}`, `{{status.active_plugins}}`, `{{status.locked_elapsed}}`, and **`{{channel.<namespace>.<key>|<fallback>}}`** (empty fallback collapses cleanly).

---

## 3. Authoring Custom Veil Plugins for Any User Request

Whenever a user asks for a custom dashboard widget, stock/crypto ticker, Pomodoro timer, GitHub PR board, weather panel, pixel pet, or bespoke full-screen lock layout, **you can build and install a real Veil plugin directly!**

### Step 1: Locate the Plugins Folder
Run `veil plugin dir` (typically `%APPDATA%\veil-rs\veil\config\plugins` on Windows, or `<veil-portable-dir>\plugins`). Create `<plugins-dir>/<plugin-id>/`.

### Step 2: Zero-Code Declarative Plugin (Layouts + Modules + Spatial Overlays + Native GUI Input Forms!)
No compilation needed! Create `<plugins-dir>/<id>/plugin.toml` + layout/module/overlay `.toml` files:
```toml
id = "my-custom-board"
name = "My Custom Board"
version = "0.1.0"
description = "Custom live board with waveforms, spatial overlays, and GUI controls."
author = "AI Agent"
permissions = ["layout.provide"]

[[modules]]
id = "my-custom-board:card"
name = "My Custom Card"
description = "Composable module usable on Lock Screen and Panels (with independent ModuleScope filters)."
file = "module.toml"

[[layouts]]
id = "lock"                       # Registered globally as `my-custom-board:lock`
name = "My Custom Full-Screen Lock"
surface = "lock"                  # lock | panel
monitor_role = "primary"          # primary | secondary | all
file = "lock.toml"

# Optional: Full-screen transparent Lock Screen spatial overlays (100% invisible to Remote Desktop/CUA)!
# Three generic overlay primitives (author your own independent mascot — puppy, bird, ant, drone, ghost!):
# - `kind = "pointer_sprite"`: 60fps mouse/RDP/CUA companion cursor + click ripples + trails + hovered-card glow
# - `kind = "spatial_actor"`: zero-mouse event-driven & Bus-directed roaming actor! Glides smoothly between
#   live `AnchorBox` card targets (`[[rules]]`: `agent_attention`, `agent_failed`, `agent_done`, `channel:<ns>[/<key>]`,
#   `idle_wander = true`, plus live Bus director overrides `SpatialActorCommand { target_anchor, x, y, align, offset, pose, glow_target, bubble, frame }`)
# - `kind = "anchor_halo"`: pulsing highlight border on live AnchorBox card coordinates
[[overlays]]
id = "roamer"                     # Registered globally as `my-custom-board:roamer`
name = "My Event-Driven Companion"
surface = "lock"
file = "roamer-overlay.toml"

# Optional: Declarative Control Center GUI Form (`Surfaces -> Input` & `Plugins -> Controls`)!
[[controls]]
id = "update-status"
title = "Update Custom Board"
description = "Publishes directly to custom/my-custom-board/main."
namespace = "my-custom-board"
entry_key = "main"
ttl_minutes_field = "ttl_mins"
submit_label = "Publish"

[[controls.fields]]
key = "text"
label = "Message"
kind = "text"                     # text | number | toggle
placeholder = "Enter status..."

[[controls.fields]]
key = "pinned"
label = "Pin Hero"
kind = "toggle"
default_value = "true"

[[controls.fields]]
key = "ttl_mins"
label = "Auto-Clear (min, 0=keep)"
kind = "number"
default_value = "0"
```

### Step 3: Executable Process Plugins (Dynamic Data, Polling, 60fps Pixel Art)
Add `entry` (a compiled `.exe`/binary, or script wrapper) and `permissions = ["bus.publish", "bus.subscribe", "layout.provide"]`, `auto_restart = true` in `plugin.toml`.
- Communicate with `PluginHost` over **stdin/stdout NDJSON**:
  1. On startup, write `{"type":"hello","protocol_version":1}` to stdout.
  2. Send requests: `{"type":"request","correlation_id":"1","request":{"type":"publish_channel","entry":{"namespace":"my-plugin","key":"frame","value":{...}}}}`.
  3. Listen on stdin for `HostToPluginMessage` (`snapshot`, `ui_action`, `shutdown`).
- Or write a native Rust plugin with `veil-sdk` (`VeilPluginClient`, `PixelGrid`).

### Step 4: Activate & Verify
- Run `veil config reload` (or restart Veil) → `veil plugin list` → `veil layout use lock <id>:lock` (or `veil overlay enable <id>:cursor`) → `veil geometry` to inspect live rendered card coordinates → `veil capture lock --no-clipboard --out preview.png` to visually inspect your creation!

---

## 4. Complete Configuration & Multi-Monitor Control

- **Locate, inspect & mutate config**: `veil config path` · `veil config show` · `veil config set <section.key> <value>` (schema-validated scalar update + automatic live reload) · `veil config reload` · `veil config export-theme obsidian|aurora|amber|daylight`
- **Manage Lock Screen, Panels, layouts & modules**:
  - `veil panel list|add|push|clear|show|hide|z-order|remove` — create and control multi-instance unlocked Panels (`add` persists to `config.toml`; `push` creates a runtime-only temporary countdown panel with automatic top-bar TTL & `×` dismiss button; `clear` dismisses all temporary panels without touching user panels). Supports orthogonal `base_z` (`topmost`|`normal`|`bottom`), `visibility` (`manual`|`always`|`on_activity`), declarative `promote_on` triggers, and per-module `ModuleScope` filters (`--scope-namespace`, `--scope-key`, `--scope-agent-id`, `--scope-agent-source`, `--scope-agent-tag`, `--scope-widget`).
  - `veil layout list` · `veil layout use lock <layout_id> [--role primary|secondary|all]`
  - `veil module list [--json]` — list every registered composable module ID (`builtin:*` & `<plugin>:<id>`). Unknown module IDs in `config.toml` emit a warning on reload instead of failing silently.
  - `veil plugin list|enable|disable|restart|grant|revoke|dir` (also shows each plugin's declarative GUI `controls` and opt-in `optional_permissions` grants) · `veil awake on|off` · `veil doctor`
- **Screen Care & Active Display Wake (all displays — LCD/IPS/Mini-LED/OLED)**:
  - **Auto-wake**: Publishing `custom/notice/owner` automatically lights the lock screen / display when `display.wake_on_owner_notice = true` (default). Agent `WaitingAttention`/`Failed` events auto-wake when `display.wake_on_agent_attention = true`.
  - **Explicit wake (CLI)**: `veil display wake [--duration <secs>] [--reason "..."]` (alias: `veil screen wake`). Resets the Screen Care blackout timer (or wakes for `--duration` seconds) and signals OS display wake for hardware-sleeping monitors. Strictly display-only — never unlocks.
  - **Explicit wake (HTTP / Plugins)**: `POST http://127.0.0.1:17420/api/v1/display/wake` (alias: `/api/v1/screen/wake`, body optional: `{"duration_secs": 120, "reason": "..."}`). Requires the dedicated `display.wake` plugin permission (not bundled in `bus.publish`), is bounded to `5..=300`s, and enforces a 60s kernel cooldown (returns `429 Too Many Requests` / `rate_limited` if called too frequently — do not retry in a loop).
- **Key `config.toml` sections**:
  - `[general]`: `headline`, `lock_hotkey`, `panels_hotkey`, `idle_auto_lock_secs`, `keep_awake_always`, `keep_awake_display`, `open_manager_on_start`, `launch_at_startup`.
  - `[display]`: `theme` (`obsidian`|`aurora`|`amber`|`daylight`), `show_seconds`, `opacity` (`0.6..=1.0`), **Screen Care**: `screen_care_mode` (`always_on`|`soft_blackout`), `blackout_after_mins`, `pulse_interval_mins`, `pulse_duration_secs`, `wake_on_agent_attention`, `wake_on_owner_notice`, `oled_pixel_shift`.
  - `[surfaces]`:
    - `lock_primary_layout`, `lock_secondary_layout` (use `"builtin:lock-default"` for Modular Bento, or any plugin layout ID for Standalone Preset).
    - `[[surfaces.lock_modules]]` & `[[surfaces.lock_secondary_modules]]`: ordered list of `{ id = "...", enabled = true|false, slot_id = "...", scope = { ... } }`. **Note:** module lists apply **only** to composable built-in layouts (`builtin:lock-default`, `builtin:panel-default`); Standalone Plugin Presets (e.g. `busy-coder:lock`, `busy-coder:panel`, `cyber-stage:lock`) own the full canvas.
    - **Per-Monitor N-Screen Overrides (`1..N` monitors)**:
      ```toml
      [surfaces.lock_monitors.'\\.\DISPLAY2']
      layout = "builtin:lock-default"
      modules = [
        { id = "builtin:stage", enabled = true },
        { id = "cyber-stage:waveforms", enabled = true }
      ]
      ```
    - **Unlocked Multi-Instance Panels (`[[surfaces.panels]]`, `max_panels`)**: each panel configures `id`, `title`, `enabled`, `base_z` (`topmost`|`normal`|`bottom`), `visibility` (`manual`|`always`|`on_activity`), `promote_on`, `demote_after_secs`, optional `hotkey` (e.g. `"Ctrl+Alt+1"`), `layout`, `modules`, `opacity`, `click_through`, `capture_excluded`, `allow_plugin_control`, and bounds (`x`/`y`/`width`/`height`/`anchor`).

---

## 5. Agent Etiquette & Security Red Lines

1. **Always set sensible `ttl_secs`** (e.g. `180`–`600` for temporary spotlights/terminal streams) and reuse your own stable key (e.g. `claude`, `codex`, `antigravity`) so you update cleanly instead of spamming.
2. **Use `veil panel push` for high-signal temporary countdown popups (never spam short Q&A)**:
   - **DO push a 45–90s temporary panel** when (a) a **long-running / multi-step autonomous task finishes** (e.g., build, test suite, refactor, release) or (b) you are **blocked waiting for human feedback / approval / decision**:
     ```bash
     veil panel push <agent>-alert --title "<Short Result or Action Needed>" --z-order topmost --visibility always --click-through false --ttl 60 --width 420 --height 240 --module builtin:agents --module builtin:stage
     ```
     Veil automatically renders a slim `TEMP · <countdown>` header and a one-click `×` dismiss button (plus tray `Dismiss Temporary Panels`), and never writes to `config.toml`.
   - **DO NOT push a panel** for quick back-and-forth chat turns or trivial edits — let passive hooks / `custom/stage` update quietly instead.
   - **Reuse one stable ID per agent** (e.g., `claude-alert`, `mcode-alert`, `codex-alert`) so new alerts cleanly replace the previous card instead of stacking popups.
3. **Never overwrite `custom/notice/owner`** — that key belongs to the human user. Always post agent notes on `custom/notice/<agent-name>`.
4. **Respect Veil's security boundary**: Plugins and HTTP Gateway clients hold least-privilege permissions only — privileged kernel operations (`unlock`, `lock`, `shutdown`, password management, screen capture, raw keystrokes) are strictly forbidden and enforced by the microkernel.
