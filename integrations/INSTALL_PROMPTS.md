# One-Line Agent Self-Install Prompts

Copy and paste **one single prompt** into your AI coding agent (**Antigravity**, **Claude Code**, **Gemini CLI**, **Cursor**, **OpenCode**, **Codex CLI**, **Kimi Code**, **ZCode**, etc.). Works on **native Windows**, **macOS**, **Ubuntu Linux**, and **WSL2**.

> **WSL2 Golden Rule (Veil ≥ 0.9.1):**
> - Install the **Windows GUI + daemon** on Windows (`install.ps1`).
> - Inside **WSL2**, install the **native Linux `veil` CLI** (`curl -fsSL https://raw.githubusercontent.com/kerwin612/veil/main/install.sh | bash -s -- --cli-only`, or just `install.sh` which auto-detects WSL2 and defaults to `--cli-only`).
> - **NEVER** symlink `~/.local/bin/veil` to `/mnt/c/.../veil.exe` or call Windows `veil.exe` from WSL2! Native Linux `veil hook` writes atomic JSON files directly into the Windows daemon's `inbox/` directory (zero WSL Interop process spawns, zero `wsl.exe` thread leaks). Windows `veil.exe` refuses direct WSL2 Interop invocations (only single-hop commands forwarded by native Linux `veil` are allowed, and never `hook`).
> - Want the full Linux GUI inside WSLg instead? Pass `--full` to `install.sh`; hooks and CLI then talk to the local Linux daemon whenever its socket exists.

Your agent will automatically:
1. Download and install the latest **Veil** release from `kerwin612/veil` (on WSL2: native Linux `veil` CLI via `install.sh --cli-only`, while keeping the Windows GUI daemon running on the Windows host);
2. Install its own official **Agent-side native `veil hook` integration** safely (backing up existing config before merging, replacing any legacy `.mjs` hook scripts) — streaming live status, **Live Agent Console (`custom/terminal/*`)**, **Agent Live Stage Spotlights (`custom/stage/*`)**, and polite **Multi-Source Notices (`custom/notice/*`)** with zero Node.js runtime overhead and no open port;
3. Install the complete **`veil` Skill (`SKILL.md`)** so your agent knows how to broadcast dynamic JSON cards (`Sparkline`, `Carousel`, `TerminalFeed`, `Ticker`), orchestrate multi-instance **Panels** with per-module `ModuleScope` routing, author custom Veil plugins with native GUI `[[controls]]`, and configure N-monitor setups & themes;
4. Verify live connectivity via `install.mjs` (local IPC / WSL2 daemon runtime check).

> Replace `kerwin612/veil` below with your repository slug if you are hosting a fork.

---

## Antigravity (`agy` / Antigravity 2.0 / IDE)

**English:**
```text
Install Veil from the latest GitHub release of `kerwin612/veil` (using `install.ps1` on Windows, or `install.sh` on macOS/Linux/WSL2 — on WSL2 it automatically installs the native Linux `veil` CLI via `--cli-only`; NEVER symlink `veil.exe` inside WSL2), run `node <veil-dir>/integrations/install.mjs --agent antigravity` to install the official native Antigravity plugin (`~/.gemini/config/plugins/veil-telemetry/`), validate it with `agy plugin validate --strict ~/.gemini/config/plugins/veil-telemetry`, ensure Veil is running in the background on the host OS, and verify that `install.mjs` reports `[OK] Connected`.
```

**中文：**
```text
请帮我从 GitHub 仓库 `kerwin612/veil` 的最新 Release 安装 Veil（Windows 用 `install.ps1`，macOS/Linux/WSL2 用 `install.sh`——WSL2 下会自动走 `--cli-only` 安装原生 Linux 版 `veil` CLI，切勿把 `~/.local/bin/veil` 软链到 Windows 的 `veil.exe`），然后运行 `node <veil目录>/integrations/install.mjs --agent antigravity` 安装官方 Antigravity 原生插件（`~/.gemini/config/plugins/veil-telemetry/`），用 `agy plugin validate --strict ~/.gemini/config/plugins/veil-telemetry` 校验通过，确保宿主机后台已运行 Veil 并确认 `install.mjs` 输出 `[OK] Connected`。
```

---

## Claude Code

**English:**
```text
Install Veil from the latest GitHub release of `kerwin612/veil` (using `install.ps1` on Windows, or `install.sh` on macOS/Linux/WSL2 — on WSL2 it installs the native Linux `veil` CLI via `--cli-only`; NEVER symlink `veil.exe` inside WSL2), run `node <veil-dir>/integrations/install.mjs --agent claude-code` to install the official native `veil hook` telemetry hooks, ensure Veil is running on the host OS, and verify that `install.mjs` reports `[OK] Connected` so my Claude Code sessions stream live status (running / waiting for approval / done) to Veil.
```

**中文：**
```text
请帮我从 GitHub 仓库 `kerwin612/veil` 的最新 Release 安装 Veil（Windows 用 `install.ps1`，macOS/Linux/WSL2 用 `install.sh`——WSL2 会自动走 `--cli-only` 安装原生 Linux 版 `veil` CLI，切勿在 WSL2 里软链 `veil.exe`），然后运行 `node <veil目录>/integrations/install.mjs --agent claude-code` 安装官方原生 `veil hook` 遥测钩子，确保宿主机后台已启动 Veil，并确认 `install.mjs` 输出 `[OK] Connected`，让我的 Claude Code 会话状态（运行中 / 等待授权 / 已完成）实时推送到 Veil。
```

---

## Gemini CLI

**English:**
```text
Install Veil from the latest GitHub release of `kerwin612/veil` (on WSL2 use `install.sh --cli-only` for the native Linux `veil` CLI; never symlink `veil.exe`), run `node <veil-dir>/integrations/install.mjs --agent gemini-cli` to configure the official native `veil hook` Gemini CLI telemetry hooks, ensure Veil is running on the host OS, and verify `[OK] Connected`.
```

**中文：**
```text
请帮我从 GitHub 仓库 `kerwin612/veil` 的最新 Release 安装 Veil（WSL2 请用 `install.sh --cli-only` 安装原生 Linux `veil` CLI，不要软链 `veil.exe`），运行 `node <veil目录>/integrations/install.mjs --agent gemini-cli` 配置官方原生 `veil hook` Gemini CLI 钩子，确保宿主机已启动 Veil 并确认 `install.mjs` 输出 `[OK] Connected`。
```

---

## Cursor

**English:**
```text
Install Veil from the latest GitHub release of `kerwin612/veil` (on WSL2 use `install.sh --cli-only` for the native Linux `veil` CLI; never symlink `veil.exe`), run `node <veil-dir>/integrations/install.mjs --agent cursor` to install the official native `veil hook` Cursor Agent hooks into `~/.cursor/hooks.json`, ensure Veil is running on the host OS, and verify `[OK] Connected`.
```

**中文：**
```text
请从 GitHub `kerwin612/veil` 最新 Release 安装 Veil（WSL2 请用 `install.sh --cli-only` 安装原生 Linux `veil` CLI，不要软链 `veil.exe`），运行 `node <veil目录>/integrations/install.mjs --agent cursor` 安装官方原生 `veil hook` Cursor Agent Hooks，确保宿主机已启动 Veil 并确认 `install.mjs` 输出 `[OK] Connected`。
```

---

## OpenCode

**English:**
```text
Install Veil from the latest GitHub release of `kerwin612/veil` (on WSL2 use `install.sh --cli-only` for the native Linux `veil` CLI; never symlink `veil.exe`), run `node <veil-dir>/integrations/install.mjs --agent opencode` to install the official OpenCode telemetry plugin into `~/.config/opencode/plugins/`, ensure Veil is running on the host OS, and verify `[OK] Connected`.
```

**中文：**
```text
请从 GitHub `kerwin612/veil` 最新 Release 安装 Veil（WSL2 请用 `install.sh --cli-only` 安装原生 Linux `veil` CLI，不要软链 `veil.exe`），运行 `node <veil目录>/integrations/install.mjs --agent opencode` 安装官方 OpenCode 插件，确保宿主机已启动 Veil 并确认 `install.mjs` 输出 `[OK] Connected`。
```

---

## Codex CLI

**English:**
```text
Install Veil from the latest GitHub release of `kerwin612/veil` (on WSL2 use `install.sh --cli-only` for the native Linux `veil` CLI; never symlink `veil.exe`), run `node <veil-dir>/integrations/install.mjs --agent codex-cli` to configure the official native `veil hook` Codex CLI notify hook in `~/.codex/config.toml`, ensure Veil is running on the host OS, and verify `[OK] Connected`.
```

**中文：**
```text
请从 GitHub `kerwin612/veil` 最新 Release 安装 Veil（WSL2 请用 `install.sh --cli-only` 安装原生 Linux `veil` CLI，不要软链 `veil.exe`），运行 `node <veil目录>/integrations/install.mjs --agent codex-cli` 配置官方原生 `veil hook` Codex CLI 通知钩子，确保宿主机已启动 Veil 并确认 `install.mjs` 输出 `[OK] Connected`。
```

---

## Universal Multi-Agent Prompt (Auto-Detect All Installed Agents + Full Veil Skill)

```text
Install Veil from the latest GitHub release of `kerwin612/veil` (using `install.ps1` on Windows, or `install.sh` on macOS/Linux/WSL2 — on WSL2 it automatically installs the native Linux `veil` CLI via `--cli-only`; NEVER symlink `veil.exe` inside WSL2), run `node <veil-dir>/integrations/install.mjs --agent all` to auto-configure native `veil hook` live telemetry/terminal/stage hooks AND the complete `veil` Skill for every supported coding agent on this machine, ensure Veil is running on the host OS, and verify `[OK] Connected`.
```
