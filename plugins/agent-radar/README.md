# Official Plugin Template: `agent-radar`

An ordinary, least-privilege Veil plugin (`permissions = ["bus.publish"]`) that actively scans for running local AI agents and inference servers (Claude Code, OpenCode, Codex CLI, Gemini CLI, Antigravity, Cursor, Computer-Use workers, Ollama) and publishes them to Veil's unified Bus (`std/agents`, `std/widgets`, and `custom/agent-radar`).

## Why This Matters Architecturally

`agent-radar` has **zero** internal imports from `veil-core` or `veil-ui` — it depends only on `veil-protocol` and communicates strictly over stdin/stdout JSON-RPC. Any developer can copy this folder (or write an equivalent script in Python / Node / Go) to build custom integrations with 100% parity.

## Install into Your Local Veil Plugins Directory

```powershell
veil plugin install-official
```
Or copy `plugins/agent-radar/` alongside the compiled `veil-plugin-agent-radar.exe` into your Veil `plugins/` folder.
