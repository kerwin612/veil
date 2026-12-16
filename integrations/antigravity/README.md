# Antigravity (`agy` / Antigravity 2.0 / IDE) Integration

Native **Antigravity Plugin** (`plugin.json` + root `hooks.json` + bundled `skills/veil/SKILL.md`) that streams Antigravity lifecycle events into Veil through Veil's zero-dependency `veil hook --source antigravity --stdout-json` reporter.

- **No Node.js, no Python, no wrapper script** — every hook invokes the native `veil` CLI directly.
- **No open port** — `veil hook` communicates with the running daemon over native local IPC (Windows Named Pipe / Unix Domain Socket). The opt-in `http-gateway` plugin is **not** required.
- **Strict protojson compliant & fail-open** — `--stdout-json` guarantees `{}` is printed to stdout and exit code is `0` on every path (even if the daemon is unreachable, stdin is empty, or JSON is malformed), so Antigravity never logs deserialization errors or blocks a turn.
- **Interactive question spotlights** — `PreToolUse` on `ask_question` automatically surfaces a pinned **ATTENTION** spotlight on Veil's Lock Screen and Panels (auto-waking displays when enabled), and clears it as soon as `PostToolUse` completes.

## Requirements

| Requirement | Notes |
| :--- | :--- |
| **Veil >= 0.9.1** | Native Antigravity camelCase / `toolCall` mapping, `PreInvocation` / `ask_question` / `Stop.terminationReason` handling, `--stdout-json`, and WSL2 atomic Inbox delivery in `veil hook`. |
| **`veil` on `PATH`** | `install.ps1` / `install.sh` add it automatically on Windows, macOS, and Linux. On **WSL2**, install the **native Linux `veil` CLI** via `curl -fsSL https://raw.githubusercontent.com/kerwin612/veil/main/install.sh \| bash -s -- --cli-only` (do **not** symlink `~/.local/bin/veil` to Windows `veil.exe` — native Linux `veil hook` drops atomic JSON files into the Windows daemon's `inbox/` with zero WSL Interop spawns). |

## Install

### Option 1 — One-Command Installer (Recommended, works on Windows, macOS, Linux & WSL2)

```bash
node integrations/install.mjs --agent antigravity
# Pass --without-hooks (or --skill-only) to install only SKILL.md without lifecycle hooks.
```

This copies `veil-telemetry/` into Antigravity's global discovery directory (`~/.gemini/config/plugins/veil-telemetry/`) — automatically picked up across **Antigravity CLI (`agy`)**, **Antigravity 2.0**, and **Antigravity IDE** — and on WSL2 removes any legacy `veil.exe` symlink and checks for the native Linux `veil` CLI.

### Option 2 — Manual Copy

Copy `integrations/antigravity/veil-telemetry/` directly into `~/.gemini/config/plugins/veil-telemetry/`:

```powershell
# Windows
Copy-Item -Recurse -Force "$env:LOCALAPPDATA\Veil\integrations\antigravity\veil-telemetry" "$env:USERPROFILE\.gemini\config\plugins\veil-telemetry"
```

```bash
# macOS
cp -R /Applications/Veil.app/Contents/Resources/integrations/antigravity/veil-telemetry ~/.gemini/config/plugins/

# Linux / WSL2
cp -R ~/.local/share/veil/integrations/antigravity/veil-telemetry ~/.gemini/config/plugins/
```

Verify the plugin manifest and hooks with Antigravity CLI:

```bash
agy plugin validate --strict ~/.gemini/config/plugins/veil-telemetry
agy plugin list
```

## Uninstall

Delete `~/.gemini/config/plugins/veil-telemetry/` (or run `agy plugin disable veil-telemetry`). Nothing else is modified.

## What gets streamed

| Antigravity event | Veil canonical event | Resulting card / channel |
| :--- | :--- | :--- |
| `SessionStart` | `session.started` | `running` — `"Session started"` |
| `PreInvocation` (`invocationNum == 0`) | `turn.started` | `running` — `"Prompt: <lastUserInput>"` + info log |
| `PreInvocation` (`invocationNum > 0`) | `thinking` | `running` — `"Thinking…"` (refreshes card without log spam) |
| `PreToolUse` (`ask_question`) | `approval.requested` | `waiting_attention`, pinned, TTL 600s + pinned `stage` **ATTENTION** spotlight with the question text + warn log |
| `PreToolUse` (other tools) | `tool.started` | `running` — `"Running <tool>: <detail>"` + `terminal` channel |
| `PostToolUse` | `tool.finished` | `running` — `"Finished ..."` (or `failed` when non-empty `error` is present) + clears **ATTENTION** spotlight + `terminal` channel |
| `Stop` | `turn.finished` | `done` (progress 100, TTL 180s) on `NO_TOOL_CALL` / normal finish; `failed` on `ERROR`, `USER_CANCELED`, `MAX_INVOCATIONS`, `MAX_TOKEN_BUDGET_EXCEEDED`, or non-empty `error` + log |

- Cards are titled `Antigravity · <project>` (derived from `cwd` or `workspacePaths[0]`), keyed by `conversationId`, and tagged `antigravity`, `project:<name>`, and `model:<modelName>` when present.
- `PostInvocation` is intentionally not registered in `hooks.json` to keep synchronous hook overhead minimal on the model loop.

## Verify

```bash
echo '{"hookEventName":"SessionStart","conversationId":"probe-1234","cwd":"."}' | veil hook --source antigravity --stdout-json
# Expected stdout: {}
veil status --json
```
