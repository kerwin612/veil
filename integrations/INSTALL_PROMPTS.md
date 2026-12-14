# One-Line Agent Self-Install Prompts

Copy and paste **one single prompt** into your AI coding agent (**Claude Code**, **Gemini CLI**, **Cursor**, **OpenCode**, or **Codex CLI**). Works on **native Windows** AND inside **WSL2** (auto-falls back to Windows Named Pipe via WSL Interop when WSL2 NAT isolates `127.0.0.1`).

Your agent will automatically:
1. Download and install the latest portable **Veil** release from `kerwin612/veil` (or reuse an existing installation in `%LOCALAPPDATA%\Veil` / `~/.veil/app`);
2. Install its own official **Agent-side hook/plugin** safely (backing up existing config before merging) — streaming live status, **Live Agent Console (`custom/terminal/*`)**, **Agent Live Stage Spotlights (`custom/stage/*`)**, and polite **Multi-Source Notices (`custom/notice/*`)**;
3. Install the complete **`veil` Skill (`SKILL.md`)** so your agent knows how to broadcast dynamic JSON cards (`Sparkline`, `Carousel`, `TerminalFeed`, `Ticker`), orchestrate multi-instance **Panels** with per-module `ModuleScope` routing, author custom Veil plugins with native GUI `[[controls]]`, and configure N-monitor setups & themes;
4. Launch `veil.exe` in the background and verify live connectivity via `install.mjs` (HTTP loopback `127.0.0.1:17420` + self-describing `/api/v1/guide`, or WSL2 Interop Named Pipe).

> Replace `kerwin612/veil` below with your repository slug if you are hosting a fork.

---

## Antigravity (`agy` / Antigravity 2.0 / IDE)

**English:**
```text
Install Veil from the latest GitHub release of `kerwin612/veil` (using `install.ps1` on Windows or `install.sh` on macOS/Linux if not already installed), run `node <veil-dir>/integrations/install.mjs --agent antigravity` to install the official native Antigravity plugin (`~/.gemini/config/plugins/veil-telemetry/`), validate it with `agy plugin validate --strict ~/.gemini/config/plugins/veil-telemetry`, ensure Veil is running in the background, and verify that `install.mjs` reports `[OK] Connected`.
```

**中文：**
```text
请帮我从 GitHub 仓库 `kerwin612/veil` 的最新 Release 安装 Veil（若已安装则跳过），运行 `node <veil目录>/integrations/install.mjs --agent antigravity` 安装官方 Antigravity 原生插件（`~/.gemini/config/plugins/veil-telemetry/`，WSL2 会自动建好 `~/.local/bin/veil` 软链），用 `agy plugin validate --strict ~/.gemini/config/plugins/veil-telemetry` 校验通过，确保后台启动 Veil 并确认 `install.mjs` 输出 `[OK] Connected`。
```

---

## Claude Code

**English:**
```text
Install Veil from the latest GitHub release of `kerwin612/veil` (using `install.ps1` on Windows or extracting the release zip into `~/.veil/app` if not already installed), run `node <veil-dir>/integrations/install.mjs --agent claude-code` to install the official Claude Code telemetry hooks, ensure Windows `veil.exe` is running in the background, and verify that `install.mjs` reports `[OK] Connected` (via HTTP loopback or WSL Interop) so my Claude Code sessions stream live status (running / waiting for approval / done) to Veil.
```

**中文：**
```text
请帮我从 GitHub 仓库 `kerwin612/veil` 的最新 Release 安装 Veil（Windows 可直接跑 `install.ps1`，或下载便携 zip 解压到 `~/.veil/app`，若已安装则跳过），然后运行 `node <veil目录>/integrations/install.mjs --agent claude-code` 安装官方 Claude Code 遥测钩子，确保后台启动 Windows 的 `veil.exe`，并确认 `install.mjs` 输出 `[OK] Connected`（原生走本地 HTTP，WSL2 自动走 Interop Named Pipe），让我的 Claude Code 会话状态（运行中 / 等待授权 / 已完成）实时推送到 Veil。
```

---

## Gemini CLI

**English:**
```text
Install Veil from the latest GitHub release of `kerwin612/veil` (if not already installed), run `node <veil-dir>/integrations/install.mjs --agent gemini-cli` to configure the official Gemini CLI telemetry hooks, ensure `veil.exe` is running in the background, and verify `[OK] Connected` (HTTP loopback or WSL Interop).
```

**中文：**
```text
请帮我从 GitHub 仓库 `kerwin612/veil` 的最新 Release 安装 Veil（若已安装则跳过），运行 `node <veil目录>/integrations/install.mjs --agent gemini-cli` 配置官方 Gemini CLI 钩子，后台启动 `veil.exe` 并确认 `install.mjs` 输出 `[OK] Connected`（原生 HTTP 或 WSL2 Interop 均可）。
```

---

## Cursor

**English:**
```text
Install Veil from the latest GitHub release of `kerwin612/veil` (if not already installed), run `node <veil-dir>/integrations/install.mjs --agent cursor` to install the official Cursor Agent hooks into `~/.cursor/hooks.json`, ensure `veil.exe` is running in the background, and verify `[OK] Connected`.
```

**中文：**
```text
请从 GitHub `kerwin612/veil` 最新 Release 安装 Veil（若已存在则跳过），运行 `node <veil目录>/integrations/install.mjs --agent cursor` 安装官方 Cursor Agent Hooks，后台启动 `veil.exe` 并确认 `install.mjs` 输出 `[OK] Connected`。
```

---

## OpenCode

**English:**
```text
Install Veil from the latest GitHub release of `kerwin612/veil` (if not already installed), run `node <veil-dir>/integrations/install.mjs --agent opencode` to install the official OpenCode telemetry plugin into `~/.config/opencode/plugins/`, ensure `veil.exe` is running in the background, and verify `[OK] Connected` (HTTP loopback or WSL Interop).
```

**中文：**
```text
请从 GitHub `kerwin612/veil` 最新 Release 安装 Veil（若已存在则跳过），运行 `node <veil目录>/integrations/install.mjs --agent opencode` 安装官方 OpenCode 插件，后台启动 `veil.exe` 并确认 `install.mjs` 输出 `[OK] Connected`（支持原生与 WSL2）。
```

---

## Codex CLI

**English:**
```text
Install Veil from the latest GitHub release of `kerwin612/veil` (if not already installed), run `node <veil-dir>/integrations/install.mjs --agent codex-cli` to configure the official Codex CLI notify hook in `~/.codex/config.toml`, ensure `veil.exe` is running in the background, and verify `[OK] Connected` (HTTP loopback or WSL Interop).
```

**中文：**
```text
请从 GitHub `kerwin612/veil` 最新 Release 安装 Veil（若已存在则跳过），运行 `node <veil目录>/integrations/install.mjs --agent codex-cli` 配置官方 Codex CLI 通知钩子，后台启动 `veil.exe` 并确认 `install.mjs` 输出 `[OK] Connected`（支持原生与 WSL2）。
```

---

## Universal Multi-Agent Prompt (Auto-Detect All Installed Agents + Full Veil Skill)

```text
Install Veil from the latest GitHub release of `kerwin612/veil` (if not already installed), run `node <veil-dir>/integrations/install.mjs --agent all` to auto-configure live telemetry/terminal/stage hooks AND the complete `veil` Skill (Live Stage dynamic JSON cards, plugin authoring with `[[controls]]`, and N-monitor configuration) for every supported coding agent on this machine, ensure `veil.exe` is running in the background, and verify `[OK] Connected` (and inspect `GET http://127.0.0.1:17420/api/v1/guide` if available).
```
