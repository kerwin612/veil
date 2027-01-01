<p align="center">
  <img src="assets/veil-256.png" alt="Veil Logo" width="88" height="88" />
</p>

<h1 align="center">Veil</h1>

<p align="center">
  <a href="README.md">English</a> · <strong>简体中文</strong>
</p>

<p align="center">
  <strong>幽灵锁屏 &amp; 面向人类与 AI 开放的可编程桌面舞台（Windows / macOS / Ubuntu Linux）</strong><br/>
  <em>物理屏幕盖幕布防窥，远程桌面与 AI Agent 全程透视不中断——同时把你的锁屏与桌面变成一块高度插件化、可自由定制、能与 AI 实时互动的活舞台。</em>
</p>

<p align="center">
  <a href="assets/product-film/veil-product-film-zh-cn-75s.mp4">
    <img src="assets/product-film/veil-product-film-preview-zh-cn.gif" alt="Veil 开放可编程屏幕空间产品片" width="900" />
  </a>
  <br/>
  <sub>
    <strong>VEIL —— 你的屏幕，由你定义。</strong>75 秒中文产品片：Veil 是什么、布局如何自由变化、真实事件如何驱动每块屏幕，以及为什么移动端只是可选入口之一。<br/>
    <a href="assets/product-film/veil-product-film-zh-cn-75s.mp4"><strong>观看中文版产品片</strong></a> · <a href="assets/product-film/veil-product-film-en-75s.mp4">Watch the English product film</a>
  </sub>
</p>

---

## Veil 到底是什么？

Veil 从解决 AI 时代最痛的日常场景切入，并在这套底座上彻底打开了桌面的可玩性：

- **🕵️ 幽灵锁屏（「物理防窥 · 远程与 AI 透视」）**
  离开工位吃饭/开会，或者在家用向日葵 / ToDesk / UU 远程 / RDP 控制公司电脑时，再也不用在办公室「现场直播」。Veil 给物理显示器盖上一层高颜值幕布，并将物理键鼠锁死在 Argon2id 密码 + 双进程看门狗之后——但你的**远程桌面和 Computer-Use Agent 看到的依然是干干净净的真实桌面，全程无遮挡、不中断**（Windows 与 macOS 均支持）。
- **💬 锁屏留言板（人 + AI 共享，互不覆盖）**
  在控制中心 GUI 里直接留大字留言（比如「去吃午饭了，13:00 回」，发留言还会自动点亮熄灭的屏幕），而你的各个 AI Agent 可以在各自的分区追加实时动态，绝不会覆盖主人的留言。
- **📌 常驻式面板（置顶 / 普通 / 桌面置底 + 告警自动上浮）**
  解锁工作时可同时开启任意多个桌面面板。把一个安静的看板或留言板**置底常驻**在普通窗口后面，写代码时完全不打扰；一旦某个 AI 卡在审批或报错，它会自动**上浮到最顶层**叫你（不抢焦点），处理完自动沉回底层。
- **⏱️ 一次性互动倒计时弹窗**
  当耗时长的自主任务跑完、或者 AI 卡在关键方案需要你拍板时，可以直接用 `veil panel push --ttl 60` 弹出一个带实时顶部倒计时条和一键 `×` 关闭按钮的临时小窗——高信噪比、阅后即焚，绝不污染你的本地配置。
- **🐾 真正活起来的 Agent 人机互动**
  不只是冰冷的日志面板。内置像素程序员小人（`busy-coder`）会根据 AI 的**真实状态**敲代码、举红牌 `!` 求助、庆祝通过（还会回应你的点击）；巡逻小猫爪（`cat-paw:roamer`）会沿着卡片外框巡逻，看到新留言或告警就飞奔过去轻拍并冒出波纹和气泡；AI 还能直接往舞台推送实时波形图、终端流和自定义动态卡片。
- **🧩 极致插件化 & 自由自定义——甚至让你的 AI 帮你造**
  零代码 TOML 就能定制主题、N 块显示器独立布局、可组合模块和 60fps 空间贴纸；任何语言都能写插件（Rust / Python / Node / Go）。更关键的是内置完整 **`SKILL.md` 能力手册**——你可以直接对 Claude / Codex / Antigravity / Cursor 说「帮我做个实时监控面板 / 换套赛博主题 / 写个桌宠插件」，让 AI 自己写、自己渲染、自己截图自检并热加载上线。

---

## 视觉展示

<table>
  <tr>
    <td width="50%" align="center" valign="top">
      <img src="assets/showcase/lock-modular.png" alt="模块化锁屏 + 离开留言板 + 像素程序员 + 巡逻小猫爪" width="100%" />
      <br/>
      <strong>幽灵锁屏 — 模块化 Bento 网格 + 活体陪伴</strong><br/>
      <sub>自由拼装 AI 任务卡片、离开留言板、实时舞台和像素小人；60fps 小猫爪乖乖停在卡片外框上，绝不遮挡文字内容。</sub>
    </td>
    <td width="50%" align="center" valign="top">
      <img src="assets/showcase/lock-cyber-stage.png" alt="Cyber Stage 赛博全屏预设" width="100%" />
      <br/>
      <strong>全屏自定义预设（<code>cyber-stage:lock</code>）</strong><br/>
      <sub>纯 TOML 零代码声明的赛博指挥中心：霓虹波形图、实时 Agent 终端控制台、焦点舞台和滚动跑马灯。</sub>
    </td>
  </tr>
  <tr>
    <td width="50%" align="center" valign="top">
      <img src="assets/showcase/panel-scoped-agents.png" alt="常驻置顶悬浮面板" width="320" />
      <br/>
      <strong>常驻置顶面板 — 按需过滤指定 Agent</strong><br/>
      <sub>只盯你关心的某几个 Agent 与硬件指标，支持毛玻璃透明度、鼠标穿透、自由拖拽缩放编辑，搭配实时像素小人。</sub>
    </td>
    <td width="50%" align="center" valign="top">
      <img src="assets/showcase/panel-notice-board.png" alt="桌面置底常驻面板 + 自动上浮" width="320" />
      <br/>
      <strong>桌面置底面板 — 平时隐身，有事自动上浮</strong><br/>
      <sub>安静沉在正常窗口后面不挡视线，一旦有 Agent 需要审批或任务失败自动浮到最前，解决后自动沉回桌面底层。</sub>
    </td>
  </tr>
</table>

---

## 开放的原子能力 — 你（和你的 AI）能玩出多少花？

Veil 不是写死几个小组件的封闭工具。上面看到的每一个玩法，都建立在一套**完全开放、可自由组合与联动的原子能力**之上——插件、脚本、CLI 和 AI Agent 都能直接调用并串起来玩：

| 原子能力 | 它解锁了什么 | 玩法灵感 |
| :--- | :--- | :--- |
| **共享实时状态总线**<br/>（`std/*` + 任意 `custom/<ns>/<key>`） | 任何插件、脚本或 AI 都可以向任意命名空间发布/订阅带 TTL 或持久化的数据。 | 股票/币价盈亏条、CI 流水线状态、番茄钟、智能家居传感器、跨插件事件联动。 |
| **零代码声明式界面**<br/>（`[[layouts]]`、`[[modules]]`） | 纯 TOML 定义整屏预设或可复用模块，支持热重载，1..N 块显示器各自独立配置。 | 竖屏副屏专属 AI 监控台、副屏极简时钟+留言板、工作室氛围大屏。 |
| **零代码原生 GUI 表单**<br/>（`[[controls]]`） | 插件只需在 `plugin.toml` 里声明输入框、开关和数字字段，Veil 自动渲染控制中心配置表单。 | 官方 `away-notice` 留言板 **0 行编译代码** 就拥有完整的图形编辑界面。 |
| **AI 动态拼装 UI 卡片**<br/>（`custom/stage/*` JSON AST） | AI 可以现场组合 `Sparkline`、`ProgressBar`、`Carousel`、`TerminalFeed`、`Ticker`、`Badge` 推到舞台。 | 实时压测延迟折线图、测试通过/失败高亮大卡、多阶段发布进度卡。 |
| **GPU `PixelCanvas` + 可点击 `ActionButton`**（可执行插件） | 任意语言（Rust `veil-sdk` / Python / Node / Go）走 stdin/stdout NDJSON 即可推送 8–60fps 像素动画，并接收用户点击回调（`ui_action`）。 | 互动桌宠（`busy-coder`）、桌面迷你小游戏、一键触发快捷动作按钮。 |
| **60fps 空间贴纸 + 实时卡片坐标**<br/>（`[[overlays]]` + `veil geometry`） | Veil 实时开放屏幕上每张卡片的几何外框坐标，空间层贴纸可以沿边巡逻、停靠在告警卡旁、冒波纹气泡或跟随鼠标。 | 测试全绿时出来撒花的吉祥物、有告警就跑去敲卡片的桌宠、对远程桌面不可见的趣味光标。 |
| **常驻面板 & 一次性弹窗编排**<br/>（`veil panel add \| push \| z-order`） | 既能配置长驻置顶/置底面板（含 `promote_on` 自动上浮和模块作用域过滤），也能随时推 45–90 秒阅后即焚倒计时弹窗。 | 自动上浮的审批监控板、构建完成/需要人工拍板时的临时倒计时提醒窗。 |
| **主动亮屏 + GPU 截图视觉自检**<br/>（`veil display wake`、`veil capture`） | 限频主动唤醒熄屏显示（绝不解锁）+ 同步截取真实 GPU 渲染帧（`--no-clipboard` 不污染剪贴板）。 | **AI 视觉闭环自研 UI**：AI 改完布局/插件 → 自己截图看效果 → 自己微调迭代！ |

### 跨插件与人机联动示例
因为所有原子能力共享同一条总线，零胶水代码就能串出连锁反应：
- **人 → 屏幕**：你在「控制中心 → Away Notice Board」敲下一句留言 → `custom/notice/owner` 更新 → 熄灭的锁屏自动点亮 → `cat-paw:roamer` 小猫爪立刻跑过去轻拍新留言并冒出波纹。
- **AI → 人（工作中）**：Claude Code 跑完 20 分钟重构或停在权限审批 → 原生 `veil hook` 更新状态 → 你的桌面置底面板自动上浮到顶层（或 AI 直接 `veil panel push` 弹一个 60 秒倒计时小窗）→ `busy-coder` 举起红色 `!` 跳起来 → 你点 `×` 关掉或确认审批，一切安静恢复原位。
- **AI → 自造插件**：你直接对 AI 说「帮我写个 Python 插件监控 GitHub PR 评审，再加个刷新按钮」→ AI 按 `SKILL.md` 写好 `plugin.toml` 和脚本 → 热重载 Veil → 跑 `veil capture panel` 截图肉眼验收 → 直接交给你用。

> **开放但守住安全红线：** 插件与 HTTP 客户端默认遵循最小权限原则（`bus.publish`、`bus.subscribe`、`layout.provide`、`display.wake`，面板操控 `panel.control` / `panel.manage` 需用户显式授权）。内核强制拦截一切高危操作（解锁、锁屏、关机、密码读写、原始按键监听、覆盖主人留言 `custom/notice/owner`）。

---

## 30 秒快速上手

### 1. 安装 Veil

**Windows 10 (20H1+) & Windows 11（`x86_64`，无需管理员权限）：**
```powershell
irm https://raw.githubusercontent.com/kerwin612/veil/main/install.ps1 | iex
```

**macOS 12+（Apple Silicon & Intel）、Ubuntu Linux 22.04/24.04+（`x86_64`）与 WSL2：**
```bash
curl -fsSL https://raw.githubusercontent.com/kerwin612/veil/main/install.sh | bash
```
- **WSL2 说明**：在 WSL2 内执行 `install.sh` 会自动走 `--cli-only`，只安装**原生 Linux 版 `veil` CLI** 到 `~/.local/bin/veil`（并清理旧的 `veil.exe` 软链）。原生 Linux `veil hook` 直接向 Windows 守护进程的 `inbox/` 原子落盘 JSON，零 WSL Interop 进程派生。如需在 WSLg 下运行完整 Linux GUI，传 `--full` 即可。
- **离线 / 代理 / 便携包**：可从 [GitHub Releases](https://github.com/kerwin612/veil/releases) 手动下载压缩包，并通过 `install.ps1 -ZipPath` 或 `install.sh --tarball` 本地安装。

### 2. 一句话接入你的 AI Coding Agent

Veil 原生支持 **12+ 主流 AI 编程工具**——**Antigravity（`agy` / IDE）、Claude Code、Codex CLI、Cursor、Gemini CLI、OpenCode、MiniMax Code（`mcode`）、Kimi Code、ZCode、WorkBuddy / CodeBuddy、Qoder、Qwen Code、Trae**——全部统一走原生 `veil hook --source <agent>`（**零 Node.js 运行时、无需开放 HTTP 端口、fail-open 永不卡死 Agent**，完整支持 WSL2 原子 Inbox）。

直接把下面这句话粘贴给你的任意 AI Agent（完整分工具提示词见 [INSTALL_PROMPTS.md](integrations/INSTALL_PROMPTS.md)）：

```text
请帮我从 GitHub 仓库 `kerwin612/veil` 的最新 Release 安装 Veil（Windows 用 `install.ps1`，macOS/Linux/WSL2 用 `install.sh`——WSL2 下会自动走 `--cli-only` 安装原生 Linux 版 `veil` CLI，切勿在 WSL2 里软链 `veil.exe`），运行 `node <veil目录>/integrations/install.mjs --agent all` 自动配置所有已安装 AI 工具的原生 `veil hook` 遥测与完整 `veil` Skill，确保宿主机后台已启动 Veil 并确认输出 `[OK] Connected`。
```

或者手动在终端运行一行命令：
```bash
node integrations/install.mjs --agent all
```

---

## 跨平台能力一览

Veil 直接调用各操作系统的原生窗口、电源、托盘与输入子系统，坦诚清晰、绝不造假：

| 核心能力 | Windows 10 / 11（旗舰体验） | macOS 12+（Apple Silicon & Intel） | Ubuntu Linux（X11 & Wayland） |
| :--- | :--- | :--- | :--- |
| **幽灵锁屏（远程桌面 & CUA 透视不遮挡）** | **原生完整支持**（零管理员权限，同屏无闪烁） | **虚拟屏隔离完整支持**（授予辅助功能 + 输入监控；物理屏盖住顶栏与 Dock，远程桌面跑在同分辨率虚拟屏） | **氛围状态大屏**（按 `Esc` 退出；X11/Wayland 协议不支持防录屏锁屏） |
| **多实例面板（置顶 / 普通 / 置底、自动上浮、一次性弹窗）** | **完整支持** | **完整支持** | **完整支持**（X11）/ 标准窗口（Wayland） |
| **防休眠 & 主动亮屏** | **完整支持** | **完整支持** | **完整支持** |
| **12+ AI Agent 原生接入 + `SKILL.md` + 插件生态** | **完整支持**（含 WSL2 原子 Inbox） | **完整支持** | **完整支持** |
| **系统隐私权限要求** | **无** | 幽灵锁屏需辅助功能 + 输入监控（面板无需权限） | **无** |

---

## 官方内置插件（100% 吃自己的狗粮）

每一个官方功能都是 `plugins/<id>/` 下的标准独立插件，和社区插件完全同构——拖进去就装好，删掉就卸载：

- **[`plugins/away-notice/`](plugins/away-notice/README.md)** — 零代码离开留言板 + 控制中心原生 GUI 表单（主人 `custom/notice/owner` 与 AI 分区留言互不覆盖）。
- **[`plugins/busy-coder/`](plugins/busy-coder/README.md)** — 8 FPS GPU 像素程序员桌宠（`veil-sdk` `PixelCanvas` + `ActionButton`），随 AI 真实状态与点击互动。
- **[`plugins/cat-paw/`](plugins/cat-paw/README.md)** — 零代码 60fps 空间贴纸（`cat-paw:cursor` 光标伴侣 + `cat-paw:roamer` 沿卡片外框巡逻的事件驱动小猫爪）。
- **[`plugins/cyber-stage/`](plugins/cyber-stage/README.md)** — 零代码赛博朋克锁屏预设（霓虹波形图、实时终端控制台、滚动跑马灯）。
- **[`plugins/agent-radar/`](plugins/agent-radar/README.md)** — Windows + WSL2 被动进程雷达，识别 18+ 编程 Agent 与本地 Ollama（有主动推送时自动退让防重）。
- **[`plugins/system-metrics/`](plugins/system-metrics/README.md)** — 宿主机 CPU、内存与分卷磁盘实时指标和历史波形。
- **[`plugins/minimal-hud/`](plugins/minimal-hud/README.md)** — 纯声明式 TOML 布局参考模板。
- **[`plugins/http-gateway/`](plugins/http-gateway/README.md)** — 可选开启的最小权限本地 HTTP/1.1 桥接（`127.0.0.1:17420`，自描述 `GET /api/v1/guide`）。

---

## 面向开发者：CLI 常用命令 & 源码编译

```bash
# 向桌面推送一个 60 秒一次性倒计时弹窗（自带 × 关闭按钮，不污染 config.toml）
veil panel push build-done --title "v0.9.3 构建完成" --z-order topmost --visibility always --click-through false --ttl 60 --module builtin:stage

# 向锁屏与面板推送带波形图的焦点舞台卡片
veil stage push claude --title "50/50 TESTS PASSED" --tone success --sparkline "24,42,65,84,100" --spotlight --ttl 300

# 创建一个桌面置底常驻面板，有审批或失败告警时自动上浮
veil panel add ops-board --title "OPS & FLEET" --z-order bottom --visibility always --promote attention,failed --module away-notice:banner --module builtin:agents

# 发布任意自定义数据、查看实时卡片坐标、或截取 GPU 渲染帧
veil channel publish trading pnl '"+$420.50"'
veil geometry
veil capture lock --no-clipboard --out preview.png
```

<details>
<summary><strong>从源码编译与打包（Rust 1.85+）</strong></summary>

```bash
# 1. 编译 CLI、GUI 守护进程与全部内置插件
cargo build --release --workspace

# 2. 可选：打包各平台发布包
# Windows (PowerShell):  .\scripts\package-windows.ps1 -SkipBuild
# macOS (Bash):          ./scripts/package-macos.sh --skip-build
# Ubuntu Linux (Bash):   ./scripts/package-linux.sh --skip-build

# 3. 可选：CLI 设置密码与自检
./target/release/veil passwd
./target/release/veil doctor --verify-watchdog
```

> **Ubuntu 编译依赖：** `sudo apt-get install -y libxdo-dev libxkbcommon-dev`（无需 GTK/AppIndicator，托盘使用纯 Rust D-Bus `ksni`）。

</details>

---

## 更多文档与开源协议

- **[integrations/README.md](integrations/README.md)** & **[integrations/INSTALL_PROMPTS.md](integrations/INSTALL_PROMPTS.md)** — 官方 AI Agent 接入指南与一句话自安装提示词
- **[PLUGIN_DEVELOPMENT.md](PLUGIN_DEVELOPMENT.md)** — 插件开发完全指南（零代码 TOML & Rust `veil-sdk` / Python / Node / Go）+ [Python 插件示例](examples/python-plugin/README.md)
- **[ARCHITECTURE.md](ARCHITECTURE.md)** — 微内核架构、GPU 渲染引擎与安全模型
- **[CHANGELOG.md](CHANGELOG.md)** · **[CONTRIBUTING.md](CONTRIBUTING.md)** · **[RELEASING.md](RELEASING.md)** · **[SECURITY.md](SECURITY.md)**
- 采用 [MIT](LICENSE-MIT) / [Apache-2.0](LICENSE-APACHE) 双协议开源。
