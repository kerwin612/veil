# Official Plugin Template: `agent-radar`

An ordinary, least-privilege Veil plugin (`permissions = ["bus.publish", "bus.subscribe"]`) that scans native host and WSL2 processes for local AI coding agents and inference servers (**Antigravity (`agy` / IDE), Claude Code, OpenCode, Codex CLI, Gemini CLI, MiniMax Code (`mcode`), Cursor, Kimi Code CLI & Desktop, ZCode, WorkBuddy / CodeBuddy, Qoder, Qwen Code, Trae, Tongyi Lingma, Baidu Comate, Windsurf, Kiro, Aider, Computer-Use workers, Ollama / llama.cpp**) and publishes them to Veil's unified Bus (`std/agents`, `std/widgets`, and `custom/agent-radar`), automatically yielding whenever an official Agent-side push hook is active.

## Why This Matters Architecturally

`agent-radar` has **zero** internal imports from `veil-core` or `veil-ui` — it depends only on `veil-protocol` and communicates strictly over stdin/stdout JSON-RPC. Any developer can copy this folder (or write an equivalent script in Python / Node / Go) to build custom integrations with 100% parity.

## Install into Your Local Veil Plugins Directory

```powershell
veil plugin install-official
```
Or copy `plugins/agent-radar/` alongside the compiled `veil-plugin-agent-radar.exe` into your Veil `plugins/` folder.
