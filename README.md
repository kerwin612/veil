<p align="center">
  <img src="assets/veil-256.png" alt="Veil Logo" width="88" height="88" />
</p>

<h1 align="center">Veil</h1>

<p align="center">
  <strong>English</strong> · <a href="README.zh-CN.md">简体中文</a>
</p>

<p align="center">
  <strong>Ghost Lock Screen &amp; AI-Programmable Live Desktop Stage for Windows, macOS, and Ubuntu Linux</strong><br/>
  <em>Lock your physical screen while keeping Remote Desktop &amp; AI agents running unobstructed — and turn your Lock Screen and Desktop into an open, plugin-driven playground where humans and AI agents actually interact.</em>
</p>

<p align="center">
  <a href="assets/product-film/veil-product-film-en-75s.mp4">
    <img src="assets/product-film/veil-product-film-preview-en.gif" alt="Veil — Open, Programmable Surfaces Product Film" width="900" />
  </a>
  <br/>
  <sub>
    <strong>VEIL — Make Your Screens Yours.</strong> A 75-second product film: what Veil is, how layouts transform, how real events drive every surface, and why mobile is only one optional input.<br/>
    <a href="assets/product-film/veil-product-film-en-75s.mp4"><strong>Watch the English product film</strong></a> · <a href="assets/product-film/veil-product-film-zh-cn-75s.mp4">观看中文版产品片</a>
  </sub>
</p>

---

## What Is Veil?

Veil starts by solving a daily pain point of the AI era — and then opens up an entire creative playground on top of it:

- **🕵️ Ghost Lock Screen ("Physical Veil, Remote & AI Pass-Through")**
  Step away from your desk or remote-control your office machine from home (Sunlogin / ToDesk / UU Remote / RDP) without broadcasting your screen to passersby. Veil veils your physical monitor(s) and locks physical keyboard & mouse behind an Argon2id password + dual-process watchdog — while your **Remote Desktop and Computer-Use Agents see straight through to your real desktop, 100% unobstructed** (Windows & macOS).
- **💬 Shared Human + AI Away Notice Board**
  Leave a large-print note on your Lock Screen via Control Center GUI (*"Out for lunch, back at 13:00"* — even waking a dimmed screen automatically), while your AI agents append their own live status notes in separate slots without ever overwriting yours.
- **📌 Persistent Panels (Topmost, Normal, or Desktop-Bottom with Auto-Float)**
  Pin as many floating or desktop-bottom boards as you want while you work. Keep a calm status/notice panel quietly **behind your normal windows** (`Bottom` layer) so it never gets in your way — the moment an AI needs approval or hits an error, it **automatically floats to Topmost** to catch your eye, then sinks back once resolved.
- **⏱️ One-Shot Ephemeral Countdown Popups**
  When a long autonomous task finishes or an agent needs your decision, it can push a temporary countdown popup (`veil panel push --ttl 60`) with a live header timer and a one-click `×` dismiss button. High-signal, zero clutter, never pollutes your saved config.
- **🐾 Living Human–Agent Interaction**
  Not a cold log viewer. The bundled pixel programmer pet (`busy-coder`) codes, panics with a red `!`, and celebrates based on your agents' **real** states (and reacts to your clicks); the roaming cat paw (`cat-paw:roamer`) patrols card borders and darts to tap new notices and alerts with ripples and bubbles; agents can push live sparklines, terminal streams, and custom interactive cards right onto your screen.
- **🧩 Deeply Plugin-Driven & Infinitely Customizable — Even by Your AI**
  Zero-code TOML themes, N-monitor independent layouts, composable modules, 60fps spatial overlays, and multi-language plugins (Rust, Python, Node, Go). Better yet, Veil ships a complete **`SKILL.md` playbook** so you can simply tell Claude, Codex, Antigravity, or Cursor *"build me a live GPU + deploy ticker panel"* and watch your AI build, render, screenshot-verify, and install it on the spot.

---

## Visual Showcase

<table>
  <tr>
    <td width="50%" align="center" valign="top">
      <img src="assets/showcase/lock-modular.png" alt="Modular Lock Screen with Away Notice Board, Busy Coder, and Cat Paw Roamer" width="100%" />
      <br/>
      <strong>Ghost Lock Screen — Modular Bento + Living Companions</strong><br/>
      <sub>Mix AI agent cards, Away Notice Board, Live Stage spotlights, and pixel pets — with a 60fps cat paw perched cleanly on card borders without covering text.</sub>
    </td>
    <td width="50%" align="center" valign="top">
      <img src="assets/showcase/lock-cyber-stage.png" alt="Cyber Stage Full-Screen Lock Preset" width="100%" />
      <br/>
      <strong>Full-Screen Custom Presets (<code>cyber-stage:lock</code>)</strong><br/>
      <sub>Zero-code declarative cyberpunk command center with glowing neon sparklines, live agent console, stage spotlights, and a scrolling marquee ticker.</sub>
    </td>
  </tr>
  <tr>
    <td width="50%" align="center" valign="top">
      <img src="assets/showcase/panel-scoped-agents.png" alt="Scoped Topmost Floating Panel" width="320" />
      <br/>
      <strong>Persistent Topmost Panel — Scoped to Specific Agents</strong><br/>
      <sub>Dedicated floating HUD filtered to just your chosen agents and metrics, with adjustable glass opacity, click-through mode, free drag/resize, and live pixel pet.</sub>
    </td>
    <td width="50%" align="center" valign="top">
      <img src="assets/showcase/panel-notice-board.png" alt="Desktop-Bottom Ambient Panel with Auto-Promote" width="320" />
      <br/>
      <strong>Desktop-Bottom Ambient Panel — Auto-Floats on Alerts</strong><br/>
      <sub>Stays quietly behind your active windows while you work, then floats to the front without stealing focus whenever an agent needs approval or fails.</sub>
    </td>
  </tr>
</table>

---

## Open Atomic Primitives — What Can You (and Your AI) Build?

Veil isn't a closed set of hardcoded widgets. Every feature you see above is built on **open, composable atomic capabilities** that plugins, scripts, CLI tools, and AI agents can freely combine and chain together:

| Atomic Capability | What It Unlocks | Example Ideas |
| :--- | :--- | :--- |
| **Shared Live State Bus** (`std/*` + any `custom/<ns>/<key>`) | Any plugin, script, or AI can publish & subscribe to arbitrary typed channels with TTLs and optional persistence. | Stock/crypto PnL ticker, CI pipeline status, Pomodoro timer, smart-home sensors, cross-plugin event choreography. |
| **Zero-Code Declarative Surfaces** (`[[layouts]]`, `[[modules]]`) | Define entire full-screen presets or reusable Bento modules in pure TOML — hot-reloaded live, independent per monitor (`1..N`). | Portrait side-monitor AI cockpit, minimalist clock + notice board on monitor 2, custom studio dashboard. |
| **Zero-Code Native GUI Controls** (`[[controls]]`) | Any plugin can declare text fields, toggles, and number inputs in `plugin.toml` — Veil renders a native Control Center form automatically. | `away-notice` gives humans a full GUI notice editor with **zero lines of compiled code**. |
| **Dynamic Agent-Authored UI Cards** (`custom/stage/*` JSON AST) | AI agents can compose live cards on the fly using `Sparkline`, `ProgressBar`, `Carousel`, `TerminalFeed`, `Ticker`, `Badge`, and flex layouts. | Benchmark latency charts, test-suite pass/fail spotlights, multi-step deployment progress cards. |
| **GPU `PixelCanvas` + `ActionButton`** (Executable Plugins) | Any language (Rust `veil-sdk`, Python, Node, Go) over stdin/stdout NDJSON can stream 8–60fps pixel art and receive user click events (`ui_action`). | Interactive desk pets (`busy-coder`), mini-games on your panel, clickable quick-action buttons. |
| **Spatial Overlays + Live Card Geometry** (`[[overlays]]` + `veil geometry`) | Veil exposes the real-time bounding boxes of every rendered card so 60fps overlays can patrol borders, perch on alerts, emit ripples & speech bubbles, or follow your cursor. | Mascots that react when tests pass, pets that dart over to tap an `ATTENTION` card, cursor companions invisible to RDP. |
| **Persistent & Ephemeral Panels** (`veil panel add \| push \| z-order`) | Orchestrate long-lived Topmost/Bottom panels (with `promote_on` rules and `ModuleScope` filtering) OR push 45–90s one-shot countdown popups (`veil panel push`). | Auto-floating approval monitor, temporary build-complete toast with live countdown & `×` dismiss. |
| **Display Wake & Visual Self-Verification** (`veil display wake`, `veil capture`) | Rate-limited screen wake (never unlocks) + synchronous GPU framebuffer screenshot capture (`--no-clipboard`). | **Closed-loop AI UI creation**: your AI edits a layout/plugin, captures a live screenshot, visually inspects its own result, and iterates! |

### Cross-Plugin & Human–Agent Linkages in Action
Because every primitive talks through the same Bus, capabilities compose naturally with zero glue code:
- **Human → Screen**: You type a message in *Control Center → Away Notice Board* → `custom/notice/owner` updates → Display auto-wakes → `cat-paw:roamer` darts over to tap the new notice with a ripple.
- **AI → Human (Unlocked)**: A 20-minute Claude Code refactor finishes or hits a permission prompt → native `veil hook` updates `std/agents` + `custom/stage` → your Desktop-Bottom panel auto-floats to Topmost (or the agent pushes a 60s countdown popup via `veil panel push`) → `busy-coder` jumps with a red `!` → you click `×` or approve, and everything settles back down.
- **AI → Custom Plugin**: You tell your AI agent *"create a Python plugin that shows my GitHub PR reviews and lets me click a refresh button"* → guided by `SKILL.md`, the agent writes `plugin.toml` + script, reloads Veil, runs `veil capture panel` to verify the rendering, and hands you a working native plugin.

> **Safe by Design:** Openness never compromises security. Plugins and HTTP clients run with least-privilege permissions (`bus.publish`, `bus.subscribe`, `layout.provide`, `display.wake`, plus explicit user-granted `panel.control` / `panel.manage`). Privileged kernel operations (`unlock`, `lock`, `shutdown`, password management, raw keystrokes, `custom/notice/owner` overwrite) are strictly enforced and blocked by the kernel.

---

## 30-Second Quick Start

### 1. Install Veil

**Windows 10 (20H1+) & Windows 11 (`x86_64`, zero admin):**
```powershell
irm https://raw.githubusercontent.com/kerwin612/veil/main/install.ps1 | iex
```

**macOS 12+ (`arm64` & `x86_64`), Ubuntu Linux 22.04/24.04+ (`x86_64`), & WSL2:**
```bash
curl -fsSL https://raw.githubusercontent.com/kerwin612/veil/main/install.sh | bash
```
- **WSL2 Note**: Running `install.sh` inside WSL2 automatically defaults to `--cli-only`, installing the **native Linux `veil` CLI** into `~/.local/bin/veil` (and removing any legacy `veil.exe` symlink). Native Linux `veil hook` writes atomic JSON batches directly to the Windows daemon's `inbox/` with zero WSL Interop spawns. Pass `--full` if you want the full Linux GUI under WSLg.
- **Offline / Proxy / Portable**: Download archives directly from [GitHub Releases](https://github.com/kerwin612/veil/releases), or pass `-ZipPath` to `install.ps1` / `--tarball` to `install.sh`.

### 2. Connect Your AI Coding Agents (1-Line Self-Install)

Veil natively integrates with **12+ AI coding agents** — **Antigravity (`agy` / IDE), Claude Code, Codex CLI, Cursor, Gemini CLI, OpenCode, MiniMax Code (`mcode`), Kimi Code, ZCode, WorkBuddy / CodeBuddy, Qoder, Qwen Code, and Trae** — all using native `veil hook --source <agent>` (**zero Node.js runtime, no open HTTP port, fail-open**, plus full WSL2 atomic Inbox support).

Just paste **one prompt** into your coding agent (see [all agent prompts in `INSTALL_PROMPTS.md`](integrations/INSTALL_PROMPTS.md)):

```text
Install Veil from the latest GitHub release of `kerwin612/veil` (using `install.ps1` on Windows, or `install.sh` on macOS/Linux/WSL2 — on WSL2 it automatically installs the native Linux `veil` CLI via `--cli-only`; NEVER symlink `veil.exe` inside WSL2), run `node <veil-dir>/integrations/install.mjs --agent all` to auto-configure native `veil hook` live telemetry AND the complete `veil` Skill for every supported coding agent on this machine, ensure Veil is running on the host OS, and verify `[OK] Connected`.
```

Or run manually from your terminal:
```bash
node integrations/install.mjs --agent all
```

---

## Platform Support at a Glance

Veil speaks directly to each OS's native windowing, power, tray, and input subsystems — staying honest about what each OS allows:

| Feature | Windows 10 / 11 (Flagship) | macOS 12+ (Apple Silicon & Intel) | Ubuntu Linux (X11 & Wayland) |
| :--- | :--- | :--- | :--- |
| **Ghost Lock (Remote Desktop & CUA Unobstructed)** | **Full native** (zero admin, same display, instant) | **Full via Virtual-Display Isolation** (grant Accessibility + Input Monitoring; physical screen veiled above Menu Bar & Dock, remote runs on resolution-matched Virtual Display) | **Ambient Status Display** (`Esc` to exit; X11/Wayland do not support capture-excluded locks) |
| **Multi-Instance Panels (Topmost / Normal / Bottom, Auto-Promote, One-Shot Popups)** | **Full** | **Full** | **Full** (X11) / Standard windows (Wayland) |
| **Keep-Awake & Active Display Wake** | **Full** | **Full** | **Full** |
| **12+ Coding Agent Hooks + `SKILL.md` + Plugins** | **Full** (+ WSL2 atomic Inbox) | **Full** | **Full** |
| **Privacy Permissions Required** | **None** | Accessibility + Input Monitoring for Ghost Lock (none for Panels) | **None** |

---

## Bundled Official Plugins (100% Dogfooding)

Every official feature ships as a standard, self-contained folder under `plugins/<id>/` using the exact same plugin format available to the community — drag in to install, delete to remove:

- **[`plugins/away-notice/`](plugins/away-notice/README.md)** — Zero-code Away Notice Board + native Control Center GUI editor (`custom/notice/owner` + non-clobbering agent notes).
- **[`plugins/busy-coder/`](plugins/busy-coder/README.md)** — 8 FPS GPU pixel-art programmer pet (`veil-sdk` `PixelCanvas` + `ActionButton`) reacting live to your AI agents and clicks.
- **[`plugins/cat-paw/`](plugins/cat-paw/README.md)** — Zero-code 60fps Spatial Overlays (`cat-paw:cursor` pointer companion + `cat-paw:roamer` event-driven mascot patrolling card borders).
- **[`plugins/cyber-stage/`](plugins/cyber-stage/README.md)** — Zero-code cyberpunk Lock Screen preset with neon waveforms, live console, and scrolling ticker.
- **[`plugins/agent-radar/`](plugins/agent-radar/README.md)** — Passive Windows + WSL2 process scanner for 18+ coding agents & local Ollama (auto-yields to push hooks).
- **[`plugins/system-metrics/`](plugins/system-metrics/README.md)** — Host CPU, RAM, and per-volume Disk telemetry widgets & history waveforms.
- **[`plugins/minimal-hud/`](plugins/minimal-hud/README.md)** — Pure declarative TOML layout reference.
- **[`plugins/http-gateway/`](plugins/http-gateway/README.md)** — Opt-in least-privilege loopback HTTP/1.1 bridge (`127.0.0.1:17420`, self-describing `GET /api/v1/guide`).

---

## For Builders: CLI, API & Build from Source

```bash
# Push a one-shot 60s countdown popup to your desktop (one-click × dismiss, never touches config.toml)
veil panel push build-done --title "Release v0.9.3 Ready" --z-order topmost --visibility always --click-through false --ttl 60 --module builtin:stage

# Push a live spotlight + sparkline card to Lock Screen & Panels
veil stage push claude --title "50/50 TESTS PASSED" --tone success --sparkline "24,42,65,84,100" --spotlight --ttl 300

# Create a persistent desktop-bottom panel that auto-floats on Attention/Failed
veil panel add ops-board --title "OPS & FLEET" --z-order bottom --visibility always --promote attention,failed --module away-notice:banner --module builtin:agents

# Publish arbitrary custom data, inspect live card geometry, or capture a GPU screenshot
veil channel publish trading pnl '"+$420.50"'
veil geometry
veil capture lock --no-clipboard --out preview.png
```

<details>
<summary><strong>Build &amp; Package from Source (Rust 1.85+)</strong></summary>

```bash
# 1. Build CLI, GUI daemon, and all bundled plugins
cargo build --release --workspace

# 2. Optional: package native release bundles
# Windows (PowerShell):  .\scripts\package-windows.ps1 -SkipBuild
# macOS (Bash):          ./scripts/package-macos.sh --skip-build
# Ubuntu Linux (Bash):   ./scripts/package-linux.sh --skip-build

# 3. Optional CLI setup & self-check
./target/release/veil passwd
./target/release/veil doctor --verify-watchdog
```

> **Ubuntu build prerequisites:** `sudo apt-get install -y libxdo-dev libxkbcommon-dev` (zero GTK/AppIndicator dependencies — tray uses pure-Rust D-Bus `ksni`).

</details>

---

## Documentation & Community

- **[integrations/README.md](integrations/README.md)** & **[integrations/INSTALL_PROMPTS.md](integrations/INSTALL_PROMPTS.md)** — Official agent hooks & 1-line self-install prompts
- **[PLUGIN_DEVELOPMENT.md](PLUGIN_DEVELOPMENT.md)** — Complete guide to authoring zero-code TOML & executable plugins (Rust `veil-sdk`, Python, Node, Go) + [Python example](examples/python-plugin/README.md)
- **[ARCHITECTURE.md](ARCHITECTURE.md)** — Microkernel runtime, GPU surface engine, and security model
- **[CHANGELOG.md](CHANGELOG.md)** · **[CONTRIBUTING.md](CONTRIBUTING.md)** · **[RELEASING.md](RELEASING.md)** · **[SECURITY.md](SECURITY.md)**
- Dual-licensed under [MIT](LICENSE-MIT) or [Apache-2.0](LICENSE-APACHE).
