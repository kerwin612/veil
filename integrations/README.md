# Official AI Agent Integrations (`integrations/`)

> **Important Distinction**
> - **`plugins/`** are **Veil-side plugins** that run *inside* Veil (e.g. `agent-radar`, `system-metrics`, `busy-coder`).
> - **`integrations/`** are **Agent-side hooks & plugins** installed *inside your AI coding agent* (Claude Code, Gemini CLI, Cursor, OpenCode, Codex CLI). They **push** exact, real-time session events back into Veil's loopback HTTP API (`http://127.0.0.1:17420/api/v1/agents`).

Why use Agent-side integrations instead of passive process sniffing alone?
- Passive sniffing (`agent-radar`) only knows that a `claude` or `cursor` process is alive.
- **Agent-side integrations** push the **exact tool call**, **current prompt/step**, **instant `WaitingAttention` alerts** when your agent pauses for permission/approval (lighting up Veil Lock Screen & auto-promoting Panels, and making `busy-coder` jump with a red `!`), and **`Done` completions** the moment a turn finishes.
- Installing via `integrations/install.mjs` also installs the up-to-date **`veil` Skill (`SKILL.md`)**, giving your coding agent full instructions for Live Stage broadcasts, multi-instance Panels & `ModuleScope` routing, opt-in `http-gateway` Panel grants, and plugin authoring.

---

## Supported AI Coding Agents

| Agent | Integration Path | Native Mechanism | Events Streamed to Veil |
| :--- | :--- | :--- | :--- |
| **Claude Code** | [`claude-code/`](claude-code/) | `.claude-plugin` & `~/.claude/settings.json` Hooks | `SessionStart`, `UserPromptSubmit`, `PreToolUse`, `PostToolUse`, `PostToolUseFailure`, `PermissionRequest`, `Notification`, `Stop`, `SessionEnd` |
| **Gemini CLI** | [`gemini-cli/`](gemini-cli/) | `~/.gemini/settings.json` Hooks | `SessionStart`, `BeforeAgent`, `BeforeTool`, `AfterTool`, `Notification`, `AfterAgent`, `SessionEnd` |
| **Cursor** | [`cursor/`](cursor/) | `~/.cursor/hooks.json` Agent Hooks | `beforeSubmitPrompt`, `preToolUse`, `postToolUse`, `beforeShellExecution`, `stop` |
| **OpenCode** | [`opencode/`](opencode/) | `~/.config/opencode/plugins/` Plugin | `session.status`, `session.idle`, `session.error`, `permission.updated`, `tool.execute.before/after` |
| **Codex CLI** | [`codex-cli/`](codex-cli/) | `~/.codex/config.toml` `notify` | `agent-turn-complete`, approval/error notifications |
| **Kimi Code (CLI & Desktop)** | [`kimi-code/`](kimi-code/) + [`shared/`](shared/) + Skill | Native `kimi.plugin.json` Hooks, or default `~/.kimi-code/config.toml` `[[hooks]]` | `SessionStart`, prompts/turns, tool success/failure, permission request/result, notifications, subagents/tasks, completion/failure/interrupt, and `SessionEnd` (plus Windows/WSL2 passive discovery in `agent-radar`) |
| **ZCode (Zhipu AI)** | [`zcode/`](zcode/) + [`shared/`](shared/) + Skill | Native `.zcode-plugin/plugin.json` (`hooks/hooks.json` + local Marketplace), or `~/.zcode/cli/config.json` (`hooks.enabled: true` + `hooks.events`) | All 7 ZCode lifecycle events (`SessionStart`, `UserPromptSubmit`, `PreToolUse`, `PermissionRequest`, `PostToolUse`, `PostToolUseFailure`, `Stop`) via portable `type: "process"` hooks + bundled Skill |
| **MiniMax Code (MCode)** | [`mcode/`](mcode/) | Native `.minimax-plugin/plugin.json` local Plugin (`hooks/hooks.json`) | All 11 MiniMax Code lifecycle events (`SessionStart`, `UserPromptSubmit`, `PreToolUse`, `PermissionRequest`, `PostToolUse`, `SubagentStart`, `SubagentStop`, `Stop`, `PreCompact`, `PostCompact`, `SessionEnd`) via native `veil hook --source mcode` — no Node.js, no open port |
| **WorkBuddy / CodeBuddy (Tencent)** | [`shared/`](shared/) | `~/.codebuddy/settings.json` / `~/.workbuddy/settings.json` Hooks + Skill | Full tool, approval, notification, and turn lifecycle |
| **Qoder (Alibaba)** | [`shared/`](shared/) | `~/.qoder/settings.json` Hooks + Skill | Full tool, approval, notification, and turn lifecycle |
| **Qwen Code (Alibaba)** | [`shared/`](shared/) | `~/.qwen/settings.json` Hooks + Skill | Full tool, approval, notification, and turn lifecycle |
| **Trae (ByteDance)** | [`shared/`](shared/) | `~/.trae-cn/hooks.json` / `~/.trae/hooks.json` Hooks + Skill | Full tool, approval, notification, and turn lifecycle |

---

## Fastest Setup: One-Line Self-Install Prompts

Just paste a single prompt directly into Claude Code, Gemini CLI, Cursor, OpenCode, or Codex CLI — the agent will download Veil from GitHub Releases, install its own official hook integration safely, launch Veil, and verify live telemetry automatically:

👉 **[See all One-Line Self-Install Prompts (`INSTALL_PROMPTS.md`)](INSTALL_PROMPTS.md)**

---

## Manual Setup (One Command)

All integrations are **zero-dependency** (Node.js 18+ built-in `fetch`), **fail-open** (`<800ms` timeout — never blocks or breaks your agent if Veil is closed), and automatically back up existing config files (`*.veil.bak`) before merging:

```powershell
# Install for a specific coding agent:
node integrations/install.mjs --agent claude-code
node integrations/install.mjs --agent gemini-cli
node integrations/install.mjs --agent cursor
node integrations/install.mjs --agent opencode
node integrations/install.mjs --agent codex-cli
node integrations/install.mjs --agent kimi-code        # Lifecycle hooks + Skill + passive radar (--without-hooks to skip hooks)
node integrations/install.mjs --agent zcode            # ZCode process hooks (hooks.enabled=true) + Skill (--without-hooks to skip)
node integrations/install.mjs --agent workbuddy        # or --agent codebuddy
node integrations/install.mjs --agent qoder
node integrations/install.mjs --agent qwen-code
node integrations/install.mjs --agent trae

# Or auto-detect and install for every supported agent on this machine (+ ~/.agents/skills/veil/SKILL.md):
node integrations/install.mjs --agent all
```

### Claude Code Native Plugin Mode (Alternative)
`integrations/claude-code/` is also packaged as a standard Claude Code plugin (`.claude-plugin/plugin.json` + `hooks/hooks.json`), so you can test or load it directly via:
```bash
claude --plugin-dir /path/to/veil/integrations/claude-code
```

### Kimi Code Native Plugin Mode (Alternative)
`integrations/kimi-code/` is a self-contained native Kimi Code plugin (`kimi.plugin.json` + lifecycle hooks + Veil Skill). Install it from Kimi Code, then reload:

```text
/plugins install /path/to/veil/integrations/kimi-code
/plugins reload
```

The TOML installer and native plugin are alternatives: **do not enable both**, or the same lifecycle event will be reported twice. Existing TOML installations can be brought up to date by rerunning `node integrations/install.mjs --agent kimi-code`; only missing Veil hook events are appended.

### ZCode Native Plugin Mode (Recommended for ZCode Desktop)
`integrations/zcode/` includes both a self-contained native ZCode plugin (`veil-telemetry/.zcode-plugin/plugin.json` + `hooks/hooks.json` + bundled Veil Skill) and a ready-to-add local `marketplace.json`:

1. In ZCode Desktop, open **Plugin Marketplace → Add → Add Plugin Marketplace**.
2. Paste the absolute path to `integrations/zcode` (e.g. `C:\Users\<you>\AppData\Local\Veil\integrations\zcode`).
3. Open **Personal → `veil-zcode-plugins` → Veil Telemetry** and click **Install**.
4. Start a new ZCode task — ZCode automatically activates plugin hooks and registers the Veil Skill with zero CLI commands required.

As with Kimi Code, **do not enable both** the native ZCode plugin and `~/.zcode/cli/config.json` hooks at the same time (or the same event will be reported twice).

### MiniMax Code Native Plugin Mode (Recommended for MiniMax Code)
`integrations/mcode/veil-telemetry/` is a self-contained native MiniMax Code local Plugin (`.minimax-plugin/plugin.json` + `hooks/hooks.json` + bundled Veil Skill). Copy it into the `plugins/` folder of your MiniMax Code data directory (default `~/.minimax/plugins/`):

```powershell
# Windows
Copy-Item -Recurse "$env:LOCALAPPDATA\Veil\integrations\mcode\veil-telemetry" "$env:USERPROFILE\.minimax\plugins\"
```

```bash
# macOS
cp -R /Applications/Veil.app/Contents/Resources/integrations/mcode/veil-telemetry ~/.minimax/plugins/

# Linux
cp -R ~/.local/share/veil/integrations/mcode/veil-telemetry ~/.minimax/plugins/
```

Unlike every other integration, this one ships **no hook script**: all 11 events call Veil's native `veil hook --source mcode` reporter directly, so it needs no Node.js and no `http-gateway` port. `install.mjs` does not manage MiniMax Code — see [`mcode/README.md`](mcode/README.md) for requirements (Veil >= 0.8.1, `veil` on `PATH`), the full event mapping, and verification steps.

### Environment Variables (Optional)
- `VEIL_HTTP_URL`: Override Veil's loopback HTTP API address (default: `http://127.0.0.1:17420`).
- `VEIL_AUTH_TOKEN`: Bearer token if you configured `ipc.auth_token` in Veil's `config.toml`.
