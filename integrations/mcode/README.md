# MiniMax Code (MCode) Integration

Native **MiniMax Code local Plugin** (`.minimax-plugin/plugin.json` + `hooks/hooks.json`) that streams every MiniMax Code lifecycle event into Veil through Veil's own zero-dependency `veil hook --source mcode` reporter.

- **No Node.js, no Python, no wrapper script** - the plugin invokes the native `veil` CLI directly.
- **No open port** - `veil hook` talks to the running daemon over native local IPC (Windows Named Pipe / Unix Domain Socket). The opt-in `http-gateway` plugin is **not** required.
- **Fail-open** - a missing `veil` binary, an unreachable daemon, empty stdin, and malformed JSON all end in exit code `0` with empty stdout, so a turn is never blocked and no model context is ever injected.

## Requirements

| Requirement | Notes |
| :--- | :--- |
| **Veil >= 0.8.1** | `veil hook` with built-in MiniMax Code event mapping landed in `0.8.0`; `0.8.1` adds automatic Windows `owner_pid` detection, so a card is pruned as soon as its owning process exits. On `0.8.0` (Windows) cards only expire by TTL. |
| **`veil` on `PATH`** | `install.ps1` / `install.sh` add it (Windows: `%LOCALAPPDATA%\Veil`, Linux: `~/.local/bin`). Restart MiniMax Code after installing Veil so the app picks up the updated `PATH`. |
| **MiniMax Code with local Plugin support** | The package uses the `.minimax-plugin` manifest format. |

## Install

Copy the `veil-telemetry/` package into the `plugins/` folder of your MiniMax Code **data directory** and keep the folder name (the manifest `name` must match the directory):

```powershell
# Windows (default data directory)
Copy-Item -Recurse "$env:LOCALAPPDATA\Veil\integrations\mcode\veil-telemetry" "$env:USERPROFILE\.minimax\plugins\"
```

```bash
# macOS (default data directory)
cp -R /Applications/Veil.app/Contents/Resources/integrations/mcode/veil-telemetry ~/.minimax/plugins/

# Linux (default data directory)
cp -R ~/.local/share/veil/integrations/mcode/veil-telemetry ~/.minimax/plugins/
```

MiniMax Code rescans local plugins automatically. Confirm **Veil Telemetry** appears in **Settings -> Plugins** without scan diagnostics, then start a new conversation.

> If your MiniMax Code profile uses a different data directory, copy into that directory's `plugins/` folder instead. `integrations/install.mjs` does not manage MiniMax Code; this package is installed by copying.

## Uninstall

Delete `<data dir>/plugins/veil-telemetry/`. Nothing else is touched: the plugin keeps no state, and `veil hook` writes no local files.

## What gets streamed

All 11 MiniMax Code hook events are registered **without a `matcher`**, so every occurrence is reported.

| MiniMax Code event | Veil canonical event | Resulting card / channel |
| :--- | :--- | :--- |
| `SessionStart` | `session.started` | `running` - "Session started" |
| `UserPromptSubmit` | `turn.started` | `running` - "Prompt: ..." + info log |
| `PreToolUse` | `tool.started` | `running` - "Running `<tool>`: `<detail>`" + `terminal` channel |
| `PermissionRequest` | `approval.requested` | `waiting_attention`, pinned, TTL 600s + pinned `stage` **ATTENTION** spotlight + warn log |
| `PostToolUse` | `tool.finished` | `running` - "Finished ..." (or `failed` - "Tool error: ..." when `tool_response.is_error` is set) + `terminal` channel |
| `SubagentStart` / `SubagentStop` | subagent start / stop | `running` - "Subagent started/finished: `<agent_type>`" |
| `Stop` | `turn.finished` | `done`, progress 100, TTL 180s + log |
| `PreCompact` / `PostCompact` | compacting | `running` - "Compacting context..." / "Context compacted" |
| `SessionEnd` | `session.ended` | One round trip removes the agent card plus its `stage`, `terminal`, and `ticker` entries |

- Cards are titled `MiniMax Code - <project>` and tagged `mcode`, `project:<cwd basename>`, and `model:<model>` when those payload fields are present.
- A pinned **ATTENTION** spotlight is cleared automatically by the next `turn.started`, `tool.finished`, `turn.finished`, or `approval.resolved` event.
- `owner_pid` is resolved automatically. Because agents run hook commands through a short-lived shell, `veil hook` walks up past shell / exec wrappers (`cmd`, `sh`, `bash`, `powershell`, `pwsh`, `env`, `nohup`, `nice`, `timeout`, `stdbuf`, `setsid`) to the first non-wrapper ancestor, so cards follow the real agent host process. When the chain cannot be read, cards fall back to TTL-only lifetime.

## Hook contract

- Handler shape: `type: "command"`, `command: "veil hook --source mcode"`, `timeout: 5` (`SessionEnd`: `3`, which also matches MiniMax Code's shared 3-second `SessionEnd` budget).
- **One `command` for every platform.** The string is shell-neutral and was verified under both `cmd.exe` and `powershell.exe` on Windows, so `commandWindows` is intentionally omitted.
- **Side-effect only.** `veil hook` writes nothing to stdout and always exits `0`; `veil hook` also caps its own IPC round trip at 800 ms.
- If `veil` is not on `PATH`, the handler simply fails to start and MiniMax Code fails open - no telemetry, no error. Restore `PATH`, or point `command` at an absolute `veil` / `veil.exe` path.

## Verify

```bash
echo '{"hook_event_name":"SessionStart","session_id":"probe","cwd":"."}' | veil hook --source mcode
veil status --json
```

`active_agents` should include the new `mcode-*` card. `veil doctor` reports the resolved IPC endpoint if the daemon is not running.

**Card never appears, but logs and the `terminal` channel do?** Older `veil hook` builds tie the card to the short-lived shell that runs the hook, so `StateHub::sweep_expired()` prunes it on the next daemon sweep. Workaround until the wrapper-aware `owner_pid` resolution ships: change the command to `veil hook --source mcode --owner-pid 0`, which opts out of process-scoped pruning (TTL-only lifetime; `SessionEnd` still tears the card down).

## Notes

- Do **not** enable this plugin and a hand-written `<data dir>/hooks.json` entry for the same events at the same time - every event would be reported twice.
- The bundled `skills/veil/SKILL.md` is the same shared Veil Skill the other integrations install (Live Stage cards, multi-instance Panels, plugin authoring).
- Telemetry stays on the local machine: events travel over local IPC to the Veil daemon and nowhere else.
