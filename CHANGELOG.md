# Changelog

All notable changes to **Veil** will be documented in this file.

## [Unreleased]

## [0.9.13] - 2026-12-30

### Fixed
- **Windows IME Interception on First Password Keystroke (`crates/veil-platform/src/windows_impl.rs`)**:
  - Fixed a deterministic IME interception bug where `VeilInputFocusSink` at `(0, 0)` retained a default Win32 `HIMC` input context and pumped `TranslateMessage`, causing third-party IMEs such as WeChat IME (`WeType` / 微信输入法), Sogou IME, and Microsoft Pinyin to treat the lock focus anchor as an editable text field, pop up a floating candidate bar at `(0, 0)`, and consume the very first password character into `VK_PROCESSKEY` (`0xE5`) before `focus_sink_wnd_proc` triggered hook recovery for the remaining characters.
  - Disabled IMM32 & TSF across the entire `veil-input-gate` thread prior to window creation (`ImmDisableIME(0)` -> `TIF_DISABLEIME`), explicitly detached IME contexts (`ImmAssociateContext(hwnd, 0)` -> `HIMC == NULL`, matching native Win32 password controls) on `VeilInputFocusSink`, `VeilTrayFocusAnchor`, and all `SurfaceKind::Lock` HWNDs, and removed `TranslateMessage` from `veil-input-gate`'s raw message loop so `ImmTranslateMessage` can never trigger IME composition UI.
  - Added a 550ms post-surface late hook-head settle to outlast asynchronous `ctfmon.exe` ALPC focus callbacks, and added lossless `VK_PROCESSKEY` (`0xE5`) hardware scan-code recovery (`ImmGetVirtualKey` + `MapVirtualKeyW(..., MAPVK_VSC_TO_VK_EX)`) merged with internal `Shift`/`Ctrl`/`Alt` state in `focus_sink_wnd_proc` so even a non-compliant IME can never drop the first character.

## [0.9.12] - 2026-12-30

### Fixed
- **Unified 3-Channel Windows Lock Input Architecture (`crates/veil-platform/src/windows_impl.rs`, `lib.rs`, `crates/veil-ui/src/tray.rs`)**:
  - Replaced piecemeal `WH_KEYBOARD_LL` workarounds with a unified, zero-polling 3-channel Windows lock input engine that eliminates dead-keyboard lockouts across all privilege tiers, remote-control clients, and lock triggers (hotkey, tray, Control Center, CLI, and idle auto-lock):
    1. **Unconditional Multi-Stage Lock-Entry Foreground Ownership**: Veil now synchronously captures `WM_HOTKEY` / tray foreground rights (`preclaim_lock_foreground`) and unconditionally claims `GetForegroundWindow()` onto its invisible `(0, 0, 1, 1)` `Medium-IL` focus anchor (`VeilInputFocusSink`) at lock entry, upon Lock HWND GPU/surface readiness, on post-surface settle, and on starvation recovery — using hung-safe `AttachThreadInput` to defeat `SPI_GETFOREGROUNDLOCKTIMEOUT = INT_MAX` and cleanly deactivate `Medium-IL` remote-desktop/VM keyboard grabbers (`mstsc.exe`, Sunlogin/向日葵, UU Remote/UU远程, ToDesk, VMware, games) via `WM_ACTIVATE(WA_INACTIVE)` without minimizing windows or flashing the taskbar (while restoring focus to the user's previous window on unlock and leaving mid-lock Ghost Mode CUA agent window focus undisturbed).
    2. **Kernel `WM_HOTKEY` Keyboard Bridge (`RegisterHotKey` Above UIPI)**: Whenever an Elevated (`High-IL` / `SYSTEM` / `UIAccess=1`, e.g. Task Manager, Admin Terminal/IDE, system overlays) or protected foreground window refuses Win32 `SetForegroundWindow`, Veil immediately arms a kernel-level `RegisterHotKey` bridge covering ~119 unlock & control key combinations (`A–Z`, `0–9`, shifted symbols, Numpad, Space, `Enter`, `Backspace`, `Ctrl+Backspace`, `Esc`, `Tab`) directly in `win32k` *before* UIPI target-queue filtering — guaranteeing 100% physical keyboard password entry & unlock with zero leaked keys, zero mouse click required, and zero `Win+D` workaround, then disarming automatically once normal `Medium-IL` focus is held.
    3. **Direct Focus-Sink `WM_KEYDOWN` Fallback & Resurrection**: `VeilInputFocusSink` implements a custom `WndProc` (filtering Ghost `LLKHF_INJECTED` pass-throughs and deduplicating across channels) that captures physical keystrokes without loss and immediately resurrects `WH_KEYBOARD_LL` if Windows ever silently evicts the low-level hook (`LowLevelHooksTimeout`).

## [0.9.11] - 2026-12-30

### Fixed
- **Stuck `Ctrl+Alt` Modifiers After Global Shortcut Lock + Unlock (`crates/veil-platform/src/windows_impl.rs`, `macos_impl/ghost.rs`)**:
  - Fixed a kernel key-state desynchronization on both Windows (`win32k` `gafAsyncKeyState`) and macOS (`CGEventTap` `FlagsChanged` / `KeyUp`) when engaging Lock Screen via a global hotkey such as `Ctrl+Alt+L`: installing `WH_KEYBOARD_LL` / `CGEventTap` while the user's fingers were still holding `Ctrl+Alt+L` previously swallowed the subsequent `WM_KEYUP` / `FlagsChanged` release events, leaving the OS convinced `Ctrl` and `Alt` were permanently held down even after unlocking until manually tapped again.
  - Veil now snapshots pre-held physical keys and modifiers upon input-gate activation, passes through their single matching key-up / modifier-release event to the OS while suppressing pre-lock hotkey auto-repeat, and synthesizes a clean `KEYUP` on teardown if any pre-held modifier remained stuck across a desktop transition.
- **Unresponsive Password Typing Under Elevated Windows (UIPI), Stale Modifiers & Numpad/Dead-Key Layouts (`crates/veil-platform/src/windows_impl.rs`, `traits.rs`, `crates/veil-ui/src/daemon.rs`)**:
  - **Windows UIPI Foreground Defense**: Under Windows User Interface Privilege Isolation, `win32k` silently skips Medium-IL `WH_KEYBOARD_LL` hooks whenever an Elevated (`High-IL` / Administrator / `UIAccess`) window holds foreground focus (or inherits focus when Veil's Control Center closes), previously causing dead keyboard input on the Lock Screen unless focus shifted (`Tab`) or unlocked via Remote Desktop. Veil now detects UIPI-isolated foreground/underlying windows via process token integrity & `TokenUIAccess` checks (leaving normal Medium-IL app focus untouched for Ghost Mode CUA agents), automatically parks foreground on an invisible Medium-IL focus sink, and arms a temporary click-to-focus Lock Screen shield with clear HUD guidance if an elevated popup resists background `SetForegroundWindow`.
  - **Self-Healing Modifier State & `AltGr` Support**: Replaced single-boolean `ctrl_down`/`alt_down` flags (which permanently silenced all printable password typing if a modifier `WM_KEYUP` was lost across UIPI or Secure Desktop) with per-side modifier bitmasks, zero-delay OS async release reconciliation, focus-discontinuity cleanup, international `AltGr` (`LCtrl+RAlt`) symbol support, and explicit HUD feedback on blocked modifier chords (`Ctrl+...` / `Alt+...`) and `Tab`.
  - **Bulletproof Key Translation & Hardware Lock Toggles**: Fixed Numpad `0–9` and operators (previously broken because `VK_NUMLOCK` was omitted from `ToUnicodeEx` key state), queried the active foreground thread's `HKL`, handled dead-key spacing glyphs (`'`, `"`, `^`, `` ` ``, `~`), added a complete ANSI US `VK_*` hardware fallback, and allowed `CapsLock`/`NumLock` hardware toggles through `win32k` with live HUD status hints (`Caps Lock ON/OFF`, `Num Lock ON/OFF`).

## [0.9.10] - 2026-12-29

### Fixed
- **Windows RDP Tray Feedback & Armed-State Parity (`crates/veil-core/src/hub.rs`, `crates/veil-ui/src/tray.rs`, `daemon.rs`)**:
  - Aligned the Windows system tray icon, tooltip, and context menu 1:1 with `rdp_lock_suspended`: when Ghost Lock is armed/yielded during a Windows RDP session, the tray immediately switches to the armed shield badge, updates its tooltip (`Veil · Ghost Lock Armed (RDP Yielded · Re-locks on Console)`), replaces `Lock Screen` with `[RDP YIELDED] Ghost Lock Armed (Re-locks on Console)` + `Unlock & Disarm Lock...`, and marks `Quit Veil (Unlock First)`.
  - Clicking Lock (via tray or hotkey) while inside an active Windows RDP session under `Yield & Re-Lock` or `Auto-Unlock` now surfaces Control Center on `Overview` with a clear toast notice instead of silently doing nothing when Control Center is closed, and uses tailored disarm copy in the unlock dialog.

## [0.9.9] - 2026-12-29

### Fixed
- **Faithful Lock Preview Canvas Sizing for Pinned-`scale` Layouts (`crates/veil-ui/src/daemon.rs`, #26)**:
  - Fixed unlocked Safe Lock Preview and `veil capture lock` rendering layouts into a shrunk `1440×810` layout viewport instead of the target monitor's real Lock Screen canvas (which clipped layouts hand-tuned with `scale = 1.0` for `2560×1440` or `3840×2160` monitors, and shrank the preview window when lowering `scale`).
  - Lock Preview now computes the exact same logical canvas size (`logical_monitor / lock_surface_scale_factor`) as the real Lock Screen and applies `scale_factor = preview_window / canvas` (matching `iced 0.14`'s `inner_size = size * scale_factor`), so the OS preview window stays capped to `1440×900` preserving aspect ratio while downscaling the true full-resolution composition cleanly with zero clipping.
  - Aligned `ViewContext` viewport dimensions, `sync_surface_geometries` anchor bounds, `SetPreviewRole` / `CaptureSurface` monitor switches, and interactive SAFE PREVIEW toolbar typography scaling to match the unified preview metrics.

## [0.9.8] - 2026-12-28

### Fixed
- **Windows Input Gate Hook-Chain Hijack & Plaintext Keystroke Leak (`crates/veil-platform/src/windows_impl.rs`, `traits.rs`, `crates/veil-ui/src/daemon.rs`)**:
  - Fixed a Windows OS LIFO `WH_KEYBOARD_LL` race where remote desktop clients (`mstsc.exe`, Parsec, Moonlight, RustDesk), VM consoles (VMware, VirtualBox, Hyper-V), keyboard remappers, or games re-registering their low-level keyboard hook after Veil engages Lock Screen (e.g. when Control Center closes and hands focus back) could jump ahead of Veil in the hook chain, causing unlock lockout and leaking physical keystrokes into the remote session.
  - Added a **zero-idle-churn** three-layer Windows input-gate defense: (1) pure event-driven `SetWinEventHook(EVENT_SYSTEM_FOREGROUND)` with 250ms burst cooldown + 120ms self-cancelling trailing follow-up timer, (2) a single self-cancelling 200ms post-lock settle re-hook, and (3) passive zero-cost starvation recovery (`InputGateGuard::ensure_healthy`) comparing `GetLastInputInfo().dwTime` against Veil's hook timestamps to detect silent hijacks or `LowLevelHooksTimeout` evictions without any periodic polling timer.
  - All re-hooks swap atomically (`install new -> unhook old`) for zero coverage gaps, zero duplicate keystrokes, and clean resource teardown on unlock.
- **Control Center Save Actions & Cross-Platform Copy Bugs (`crates/veil-ui/src/manager.rs`, `daemon.rs`)**:
  - Split `SaveLockBehavior` into independent `SaveHeadline` and `SaveIdleAutoLock` actions (with explicit numeric validation on Idle Auto-Lock instead of silently reverting).
  - Replaced hardcoded `"Windows display & DWM"` wording in Screen Care and `"invisible to Remote Desktop"` overlay toasts with platform-accurate copy for macOS and Linux.

### Changed
- **Holistic Control Center Information Architecture Overhaul (`crates/veil-ui/src/manager.rs`, `daemon.rs`)**:
  - Consolidated the sidebar into two clear groups (**Workspace**: Overview, Lock Screen / Ambient Display, Panels, Plugins; **System**: Settings, Activity Log) and removed the orphaned top-level `Appearance` tab.
  - Unified 100% of Lock Screen configuration inside **Lock Screen** with two balanced sub-tabs: **Layout & Visuals** (Preview/Capture, Display Content, Style & Overlays) and **Security & Behavior** (Unlock Password, Lock Triggers & Protection, Screen Care & Display Wake).
  - Reordered **Panels** to put Content & Modules first (matching Lock Screen), split the monolithic 12-row settings card into focused cards (`Placement & Visibility`, `Interaction & Shortcut`), and added progressive disclosure so `Bring to Front On` and `Return Delay` only appear when applicable.
  - Scoped **Settings** strictly to app-wide preferences: **Appearance & Clock** (Themes + Show Live Seconds), **Startup & Power**, **Global Shortcuts**, **Screenshots & Export** (rescuing global Share Card Frame & Watermark controls from Lock Screen so they govern both Lock and Panel captures), and **Configuration File**.
  - Cleaned up Overview (moved `Load Demo Data` out of the header into the empty Telemetry state) and scrubbed internal developer jargon (`Microkernel`, `Base Z-Order Layer`, `Live Glass Opacity`, `EPHEMERAL`, `Shot Options`, `std/agents`, `0 GPU`) plus 360 lines of dead code.

## [0.9.7] - 2026-12-28

### Added
- **Platform-Level Orientation Safeguards for Custom & Plugin Lock Layouts (`crates/veil-ui/src/view.rs`, `daemon.rs`)**:
  - Decoupled live display orientation & resolution adaptation completely from remote desktop — local monitor rotations, hot-plugs, and cross-orientation RDP sessions all reconcile Lock surfaces and open Panels uniformly across Windows, macOS, and Linux.
  - Added kernel-level safety guarantees for arbitrary custom / plugin Lock layouts (`busy-coder`, `away-notice`, `cyber-stage`, and user/AI-authored TOML):
    - **Pinned Unlock HUD**: always extracts `SlotUnlockHud` from the custom body, clips the body inside a bounded `Length::Fill` stage, and pins the kernel Unlock HUD at the bottom so oversized or rotated custom layouts can never push the unlock bar off-screen.
    - **Automatic Portrait / Narrow Row Reflow**: structural multi-pane horizontal `Row` containers (e.g. 58/42 split dashboards or clock+meta headers) automatically reflow into vertical full-width `Column`s on portrait or narrow (`< 780px`) viewports while preserving lightweight inline micro-rows.
    - **Viewport-Safe Fixed Dimensions, Padding & Clock Scaling**: clamps oversized `Fixed` widths/heights (`PixelCanvas`, `Sparkline`, fixed-width columns like `780px`), shrinks outer padding, and scales `SlotClock` smoothly so narrow/portrait screens never clip.
    - **Responsive Status Bar & Unlock HUD**: automatically switches `SlotStatusBar` (`< 920px`) and `SlotUnlockHud` (`< 760px`) into clean 2-line compact layouts on portrait screens, and clips every BentoGrid tile to prevent overflow bleed.

### Changed
- **Control Center Information Architecture & Settings Overhaul (`crates/veil-ui/src/manager.rs`, `daemon.rs`)**:
  - Replaced internal `"Surfaces"` jargon and nested sub-tabs with clear top-level sidebar destinations: **Overview**, **Lock Screen** (or **Ambient Display** on Linux), **Panels**, **Appearance**, **Plugins**, **Settings**, and **Activity Log**.
  - Replaced the mismatched `"Security & Hotkeys"` / `"Security, Startup & Hotkeys"` tab with **Settings**, cleanly organized into four cohesive sections: **Unlock Password**, **Lock Protection & Automation** (reuniting *Idle Auto-Lock* right below Unlock Password alongside Watchdog, Ctrl+Alt+Del, Windows RDP Policy, and OS Permissions), **Startup & Power** (reuniting *Keep Workstation Awake* and *Allow OS Hardware Display Sleep*), and **Global Shortcuts**.
  - Focused **Lock Screen** strictly on per-display layouts/modules, spatial overlays, headline & opacity, and Screen Care / OLED protection.

## [0.9.6] - 2026-12-28

### Added
- **Windows Remote Desktop (RDP) Native Ghost Session Yielding (`crates/veil-platform`, `crates/veil-core`, `crates/veil-ui`, `crates/veil`)**:
  - Added an authoritative Win32 WTS session classifier (`WTSQuerySessionInformationW` + `SM_REMOTESESSION`) and an event-driven `WTSRegisterSessionNotification` (`WM_WTSSESSION_CHANGE`) listener that distinguishes `Console`, `RemoteDesktop`, and `Disconnected` states in real time.
  - Added `security.rdp_session_policy` (`suspend` [default] | `unlock` | `keep_locked`) in `config.toml`, Control Center → Security, and `veil config set`. Under the default `suspend` policy, `Ghost` mode automatically yields its overlay, input gate, and watchdog when an authenticated Windows RDP session attaches (since Windows natively locks the physical console via LogonUI), stays yielded while disconnected, and immediately re-engages Ghost Lock upon returning to the physical console (with post-attach multi-monitor reconciliation). `Strict` mode always remains strictly locked.
  - Suppressed false `Ctrl+Alt+Del` Secure Desktop escalations and RDP-interrupting idle auto-locks during non-console RDP/Disconnected transitions, and surfaced `desktop_session` / `rdp_lock_suspended` in `DaemonStatus`, `veil status`, and Control Center Overview.
  - Added live display orientation & resolution reconciliation for both locked Lock surfaces (updating logical/physical bounds and Bento layout when a display switches between landscape and portrait, e.g. landscape Host A accessed from a portrait RDP client under `Strict` / `keep_locked` or monitor rotation) and open unlocked Panels (auto-reclamping panels back onscreen when monitor geometry shrinks or rotates).

### Fixed
- **Portrait / Vertical Monitor Safe Preview & Physical Lock Bounds (#25)**:
  - Use one shared scale factor for both width and height when sizing Lock Preview windows, viewports, and geometry snapshots, preserving the physical monitor aspect ratio (and allowing portrait widths down to `320×240`) instead of clamping portrait monitors into a landscape frame.
  - Enforce exact physical Win32 lock-window bounds via `SetWindowPos(..., SWP_NOZORDER | SWP_NOACTIVATE | SWP_SHOWWINDOW)` after surface configuration in `WindowOpened` while keeping `iced::window::Settings` in logical coordinates so Retina/HiDPI macOS and mixed-DPI Windows displays both size accurately.

## [0.9.5] - 2026-12-25

### Fixed
- **macOS Upgrade TCC Fail-Safe & Idle Auto-Lock Protection (`install.sh`, `crates/veil-ui/src/daemon.rs`, #21)**:
  - On macOS upgrades of ad-hoc (`cdhash`) signed builds, `install.sh` now detects the existing `Veil.app` install, clears stale `Accessibility` and `ListenEvent` TCC entries via `tccutil reset` (automatically skipped if a build is signed with a stable Developer ID requirement), and prints an explicit post-upgrade re-grant notice.
  - When idle auto-lock triggers while OS permissions are missing, the daemon no longer spams `enter_lock()` / System Settings every second or leaves the Mac unlocked and awake: it logs one clear warning, pauses display keep-awake, and immediately falls back to native OS lock (`SACLockScreenImmediate`). Once the user returns, display keep-awake is restored and Control Center opens once to guide re-granting.
- **Accurate Activity Log & Direct Output for `veil capture --out` / `--no-save` (`crates/veil-protocol`, `crates/veil-core`, `crates/veil-ipc`, `crates/veil-ui/src/share.rs`, `daemon.rs`, `crates/veil/src/main.rs`, #22)**:
  - Added backward-compatible `save` and `out_path` fields to `IpcRequest::CaptureSurface`. `--out <path>` now writes atomically straight to the requested destination and logs the real path; `--no-save` skips disk writes completely and logs `Captured (not saved)` / `Copied to clipboard (..., not saved)`.
- **Stale Ghost Virtual Display Role After macOS Unlock (`crates/veil-ui/src/daemon.rs`, #23)**:
  - Tracked asynchronously tearing-down Ghost virtual displays across `exit_lock_with_intent` so `effective_monitors()`, `hub.set_monitors()`, and `veil status` immediately filter the removed virtual display and keep the physical display as `role=primary`, then reconcile automatically on `handle_tick` once macOS finishes removing it.
- **macOS Installer Completion Message (`install.sh`, #24)**:
  - Removed the stale `'Lock OS + Keep Awake'` reference (removed in `v0.8.8`) from the macOS install summary.

## [0.9.4] - 2026-12-25

### Fixed
- **Lock Screen `slot_agent_list` Intrinsic Sizing Regression (`crates/veil-ui/src/view.rs`, `crates/veil-protocol/src/layout.rs`, #20)**:
  - Fixed a `v0.9.2` regression where `slot_agent_list` on `SurfaceKind::Lock` unconditionally claimed `Length::Fill` via `responsive()`, breaking layouts that place `slot_agent_list` inside `shrink`-height containers — including the bundled `busy-coder:lock` layout (which pushed `slot_widget_grid` to the bottom with a blank gap) and third-party lock layouts (`column(shrink) → row(shrink)`).
  - `render_node` now propagates ancestor vertical height constraints (`RenderFlow`), so `slot_agent_list` automatically uses `responsive(...).height(Length::Fill)` only inside bounded Lock containers (`Fill`/`FillPortion`/`Fixed`) and sizes to intrinsic card content (`Length::Shrink`) inside `Shrink` containers or scrollable Panels — including the non-compact empty state (`compact = false`).
  - Added optional `fit = "auto" | "content" | "fill"` (default `"auto"`) on `LayoutNode::SlotAgentList` so layout authors can also explicitly override vertical sizing behavior.

## [0.9.3] - 2026-12-18

### Improved
- **Password Change Verification & Show/Hide Eye Toggles (`crates/veil-ui/src/design.rs`, `manager.rs`, `daemon.rs`)**:
  - Changing an already-configured Veil lock password in Control Center (`Security`) now requires verifying the **current lock password** (Argon2id) first; first-time password setup continues to ask only for New + Confirm Password. Terminal `veil passwd` remains available as the local recovery path.
  - Added crisp vector **eye / eye-off** visibility toggle buttons inside the trailing edge of all password inputs (Control Center Current / New / Confirm password fields and the Remote Desktop Unlock dialog). Visibility automatically resets to masked on save, close, or unlock.

### Fixed
- **Windows `install.ps1` Single-Entry User `PATH` Corruption (`install.ps1`, `.github/workflows/ci.yml`, #19)**:
  - Forced explicit `@(...)` array coercion in `Join-UserPathEntry` / `Remove-UserPathEntry` (and generated `uninstall.ps1`) so PowerShell single-item pipeline unrolling never concatenates `...\Microsoft\WindowsApps` and `...\Veil` without a `;` separator on fresh Windows installations. Added Windows CI regression tests covering `0`, `1`, `2+` PATH entries, idempotency, and removal.

## [0.9.2] - 2026-12-16

### Fixed
- **WSL2 Cross-OS `owner_pid` Namespace Regression (`crates/veil/src/hook.rs`, `crates/veil-ipc/src/inbox.rs`, #18)**:
  - In `v0.9.1`, native Linux `veil hook` inside WSL2 resolved the Linux VM process PID via `/proc` and included `owner_pid: Some(linux_pid)` inside `AgentReport` before dropping it into the Windows daemon's `inbox/`. On the next 1-second `StateHub::sweep_expired()` tick, Windows `veil-gui.exe` probed that Linux PID on the Windows host, found no matching Windows process, and immediately pruned every WSL2 agent card (<1s).
  - Fixed with defense-in-depth on both producer and consumer: `veil hook` skips `effective_owner_pid()` (and strips `owner_pid` inside `deliver_wsl_inbox_batch_with`) when targeting the Windows Inbox (while preserving local PID tracking under `install.sh --full` / WSLg), and `drain_inbox_once()` unconditionally clears `agent.owner_pid = None` so older WSL2 CLI binaries cannot inject foreign Linux PIDs either.

### Improved
- **Dynamic Lock Screen `AgentList` Row Capacity & CJK-Safe 1-Line Compact Steps (`crates/veil-ui/src/view.rs`, #18)**:
  - Replaced hardcoded 3/4/5-row Lock Screen thresholds with container-measured dynamic sizing via `iced::widget::responsive()` (while keeping `SurfaceKind::Panel` free of `Length::Fill`-inside-`Scroll` and respecting explicit `max_items`).
  - Compact-mode agent `title` and `step` are now normalized and truncated to a guaranteed single display line each (`Wrapping::None`) using CJK/wide-character display-column widths (2 cols for CJK/fullwidth/emoji, 1 col for ASCII), making compact card heights exact and preventing both CJK bottom clipping and page-count jitter as tool steps or long project names change. Non-compact height estimation also uses display-column widths.
  - Softened ambient agent page rotation cadence from `8s` → `12s`.
  - *Layout note for third-party Lock layouts*: `SlotAgentList` on `SurfaceKind::Lock` now fills its parent container (`Length::Fill`) via `responsive()`; place it inside bounded/proportional containers (such as `BentoGrid` or fixed/fill-portion tiles) rather than shrink-height columns above sibling widgets.

## [0.9.1] - 2026-12-16

### Fixed — Critical Windows 11 / WSL2 Stability (#16, #17)
- **Eliminated WSL2 Interop `veil.exe` Thread-Leak Freezes (`crates/veil/src/hook.rs`, `crates/veil-ipc/src/inbox.rs`, `integrations/`)**:
  - In `v0.9.0`, JS agent hooks running inside WSL2 spawned parallel `veil.exe` processes via WSL Interop with `timeout: 1500` kill-on-timeout and no stopped-daemon backoff, which under WSL2 `2.4.13.0` could leak hundreds of spinning kernel threads inside `wsl.exe` and freeze the Windows host (#16).
  - **File-based Atomic Inbox (`crates/veil-ipc/src/inbox.rs`, `crates/veil-ui/src/daemon.rs`)**: Added a zero-interop atomic file drop directory (`<config_dir>/inbox/*.json`, `.tmp` → rename) watched by the Windows daemon with strict payload validation (`256 KiB` cap, 32 items/batch, `custom/veil/*` and `custom/notice/owner` rejected, no privileged kernel actions) and `daemon-runtime.json` liveness metadata.
  - **Windows `veil.exe` CLI-Wide WSL2 Interop Hard Guard (`crates/veil/src/main.rs`, `crates/veil/src/hook.rs`)**: Windows `veil.exe` now detects direct invocation from WSL2 across **all** CLI subcommands (blocking both `veil.exe hook` and legacy v0.9.0 JS hooks spawning `veil.exe report/log/channel`) via WSL environment variables, `\\wsl$` / `\\wsl.localhost` working directories, or `wslrelay`/`wslhost`/`wsl` ancestor processes — printing an upgrade hint to stderr (and `{}` for `hook --stdout-json`). Single-hop interactive commands forwarded by native Linux `veil` are explicitly allow-listed via `VEIL_WSL_FORWARDED=1` (while `veil.exe hook` is always blocked from WSL2).
  - **Idle Resource & DWM Hardening (#17 + review fixes in `crates/veil-ui/src/daemon.rs`, `crates/veil-core/src/hub.rs`)**: Stopped refreshing/cloning full UI snapshots when zero Veil windows are visible, dropped unnecessary `wgpu`/DWM redraw loops when hidden, read fresh `hub.status().attention_count` on lock entry, and added a read-lock fast-path to `StateHub::set_ui_visible()`.

> **Upgrade Note for WSL2 Users (from v0.9.0 or earlier):** v0.9.0 copied JS hook scripts into `~/.veil/integrations/`, so upgrading Windows Veil alone leaves those copies in place. Windows `veil.exe` now refuses every direct WSL2 invocation, so they can no longer pile up `veil.exe` processes, but WSL2 telemetry stays dark until you run, inside WSL2, `curl -fsSL https://raw.githubusercontent.com/kerwin612/veil/main/install.sh | bash -s -- --cli-only` followed by `node ~/.local/share/veil/integrations/install.mjs --agent all`. That switches every agent config to native Linux `veil hook` and upgrades the legacy copies to compatibility shims.

### Changed — Unified Native `veil hook` Across All Agents & Native Linux CLI on WSL2
- **All Coding Agents Converged on Native `veil hook` (`crates/veil/src/hook.rs`, `crates/veil/src/main.rs`, `integrations/`)**:
  - Switched **all** supported agents (**Antigravity, Claude Code, Gemini CLI, Cursor, Codex CLI, MiniMax Code, Kimi Code, ZCode, WorkBuddy/CodeBuddy, Qoder, Qwen Code, Trae**) to invoke `veil hook --source <agent>` directly — zero Node.js runtime, zero duplicated JS transport scripts, no open HTTP port required. Bumped all official plugin manifests to `0.9.1`.
  - Added `--payload <JSON>` and trailing positional `[PAYLOAD]` support to `veil hook` (for Codex CLI `notify` and OpenCode), plus full event parity for Codex (`agent-turn-complete`, `thread-id`), Cursor (`beforeShellExecution` top-level `command`, `generation_id`), Kimi (`TurnStarted`/`TaskStarted`), and OpenCode (`session.*`, `tool.execute.*`, `permission.*`).
  - Slimmed `integrations/opencode/veil-opencode-plugin.js` into a ~70-line fire-and-forget serialized adapter calling `veil hook --source opencode --payload <json>`.
  - Replaced all 7 legacy `.mjs` hook scripts with small compatibility shims that forward each event once to native `veil hook --source <agent>` (stdin passed through, Codex payload taken from argv, `{}` printed for strict-JSON agents, no kill-on-timeout, always exit 0), so un-migrated configs keep working. `integrations/install.mjs` now auto-migrates legacy entries, upgrades every stale `~/.veil/integrations/**/<known>.mjs` copy to *its own* agent's shim (unknown files untouched, no cross-agent breakage), preserves trailing Kimi TOML tables (`[mcp_servers.*]` / `[ui]`), and inserts Codex `notify` at TOML top-level without colliding with an existing custom `notify`.
- **WSL2 Native Linux `veil` CLI (`install.sh`, `crates/veil/src/hook.rs`, `crates/veil/src/main.rs`, `integrations/install.mjs`)**:
  - Added `--cli-only` (WSL2 default; pass `--full` to install the full Linux GUI under WSLg instead) to `install.sh` to install the native Linux `veil` binary into `~/.local/bin/veil` and remove any legacy symlink to Windows `veil.exe`. When a local Linux Veil daemon socket exists inside WSL (`--full`), both `veil hook` and the CLI talk to it; otherwise they target the Windows daemon.
  - Native Linux `veil hook` inside WSL2 writes atomic `InboxBatch` JSON files directly into the Windows daemon's `inbox/` directory (auto-reading `[ipc].auth_token` from the Windows `config.toml`; override discovery path with `VEIL_CONFIG_DIR`) with a 15-second stopped-daemon circuit breaker (zero WSL Interop spawns).
  - Low-frequency non-hook CLI commands (`veil status`, `veil panel push`, `veil capture`, etc.) inside WSL2 seamlessly forward once synchronously to Windows `veil.exe` (translating `--out`/`--file` Linux paths via `wslpath -w`, without kill-on-timeout).

## [0.9.0] - 2026-12-14

### Added
- **Official Native Antigravity Plugin (`integrations/antigravity/veil-telemetry/`, `crates/veil/src/hook.rs`, `integrations/install.mjs`)**:
  - Added a self-contained native Antigravity plugin (`plugin.json` + root `hooks.json` + logo + bundled Veil Skill) streaming `SessionStart`, `PreInvocation`, `PreToolUse` (including `ask_question` → pinned `ATTENTION` spotlight), `PostToolUse`, and `Stop` directly over local IPC via `veil hook --source antigravity --stdout-json` (zero Node.js, zero open port, passes `agy plugin validate --strict`).
  - Added `--stdout-json` to `veil hook` so strict JSON / protojson hook consumers (Antigravity, Gemini CLI, Cursor) always receive `{}` on stdout even on fail-open exits.
  - Added native Antigravity camelCase payload mapping (`conversationId`, `workspacePaths`, `modelName`, `toolCall.{name,args}` with PascalCase tool args, `PreInvocation.invocationNum` quiet mid-turn updates, `ask_question` / `AskUserQuestion` approval spotlights, and `Stop.terminationReason` status mapping).
  - Upgraded `integrations/install.mjs --agent antigravity` (alias `agy`, and `--agent all`) to install the full native plugin into `~/.gemini/config/plugins/veil-telemetry/` and maintain a fast `~/.local/bin/veil` → `veil.exe` symlink on WSL2 for all agents.
- **`agent-radar` Discovery Coverage (`plugins/agent-radar/src/main.rs`)**:
  - Extended passive host + WSL2 detection to recognize Antigravity CLI (`agy` / `agy.exe`) and MiniMax Code (`mcode` / `minimax-code`), with automatic push-source yielding.

### Fixed
- **Cross-Platform Local IPC Fallback Across All Agent Hook Scripts & Installer (`integrations/`)**:
  - Upgraded all 5 JS hook reporters (`veil-agent-hook.mjs` + synced Kimi/ZCode plugin copies, `veil-claude-hook.mjs`, `veil-gemini-hook.mjs`, `veil-cursor-hook.mjs`, `veil-codex-notify.mjs`) and `integrations/install.mjs` `checkVeilHealth()` to fall back to Veil's local CLI IPC (`veil` / `veil.exe`) on **Windows, macOS, Linux, and WSL2** whenever the opt-in `http-gateway` plugin is disabled (the default since `v0.8.0`).
- **`veil hook` Silent `terminal` & `stage` Schema Mismatches (`crates/veil/src/hook.rs`, `crates/veil-ui/src/view.rs`)**:
  - Fixed `veil hook` publishing `"line"` instead of `"text"` on `custom/terminal/*` (previously ignored by `render_terminal_feed`) and `"headline"` without `"spotlight": true` / `"pinned": true` on `custom/stage/*` ATTENTION cards (previously missing body text and spotlight pinning). Added backward-compatible fallback reads in `view.rs`.
- **`veil hook` Empty Error String & WSL2 `owner_pid` Hardening (`crates/veil/src/hook.rs`)**:
  - Treated empty `"error": ""` / `"error": false` as non-error in `PostToolUse` and `Stop`.
  - Stopped `resolve_owner_pid()` at WSL2 interop bridges (`wslrelay.exe`, `wslhost.exe`, `wsl.exe`) so cards pushed from WSL2 agents fall back to TTL-only lifetime instead of being pruned when an ephemeral interop relay exits; normalized `--owner-pid 0` to explicit `None` opt-out.
- **Standalone `veil-core` / `veil` Build Without Workspace Feature Unification (`Cargo.toml`)**:
  - Enabled `argon2`'s `std` feature explicitly so `argon2::password_hash::rand_core::OsRng` compiles cleanly when building `-p veil` or `-p veil-core` in isolation (previously relied on `veil-ui`/`iced` pulling in `rand_core/getrandom`).
- **Canonical `SKILL.md` Under 24 KB Body Cap (`integrations/skills/veil/SKILL.md`)**:
  - Tightened JSON/ASCII formatting in `SKILL.md` so its body fits cleanly under Antigravity's 24,000-byte skill body limit without truncating Section 5 (Agent Etiquette & Security Red Lines).

## [0.8.9] - 2026-12-11

### Fixed
- **macOS 1Hz TCC / `CGEventTap` Polling Storm Causing Remote Desktop Freezes (`crates/veil-ui/src/daemon.rs`)**:
  - `handle_tick()` previously called `backend.check_permissions()` every 1 second unconditionally — even after all macOS permissions were granted and while locked — sending `TCCAccessRequest()` IPCs and probing `CGEventTapCreate` Mach ports 3,600 times/hour, which could stall `tccd` / `WindowServer` and freeze remote desktop video capture after long sessions.
  - Background permission polling now runs **only** when permissions are still missing, Veil is unlocked, and the Control Center window is open (explicit checks on startup, lock entry, and Grant/Recheck/Reset remain intact).
- **macOS `CGVirtualDisplayDescriptor` Hardening (`crates/veil-platform/src/macos_impl/ghost.rs`)**:
  - Switched `CGVirtualDisplayDescriptor` from the global concurrent queue to a dedicated serial `dispatch_queue_t` (released cleanly on drop).
  - Populated standard sRGB chromaticity coordinates (`whitePoint`, `redPrimary`, `greenPrimary`, `bluePrimary`) so ColorSync and WindowServer no longer fall back on degenerate `(0, 0)` primaries.

## [0.8.8] - 2026-12-11

### Changed
- **Focused Lock Screen UX Across All Platforms (`crates/veil-ui/src/tray.rs`, `manager.rs`, `view.rs`, `daemon.rs`)**:
  - Removed redundant `Strict Mode` (Windows) and `Lock OS + Keep Agents Awake` (macOS / Linux) entries from the System Tray and Control Center to eliminate cognitive overhead and focus on Veil's core Lock Screen / Ambient Display experience.

### Added
- **Live Locked-State Tray Icon Badge (`crates/veil-ui/src/design.rs`, `tray.rs`)**:
  - Added a high-contrast amber rim and bottom-right status badge dot (`#F59E0B` with dark cutout ring) to the tray / Menu Bar icon whenever Veil Lock is active across Windows, macOS, and Ubuntu Linux, so Remote Desktop users can tell at a glance whether Veil Lock is engaged.

## [0.8.7] - 2026-12-10

### Fixed
- **macOS Headless / External-Monitor-Off Ghost Lock Handling (`crates/veil-ui/src/daemon.rs`)**:
  - Added `select_physical_lock_monitors()` and 1Hz display-topology reconciliation (`sync_ghost_lock_monitors`) during Ghost Lock so Veil **never** falls back to covering the `CGVirtualDisplay` when all physical monitors are powered off or disconnected (e.g. Mac mini with external monitor turned off), and automatically covers/uncovers physical displays on hotplug.
- **macOS Lock Window Level & WindowServer Stability (`crates/veil-platform/src/macos_impl.rs`)**:
  - Lowered macOS Lock windows from legacy `CGShieldingWindowLevel` (`2147483628`) to standard `NS_SCREEN_SAVER_WINDOW_LEVEL` (`1000`, with `RemoteUnlock` at `1001`) while keeping full Menu Bar & Dock coverage via `constrainFrameRect:` / `setLevel:` hooks, avoiding `ScreenCaptureKit` shield-layer conflicts.
  - Stopped 1Hz `reassert_panel_z_order` (`orderFrontRegardless`) calls on tracked macOS Lock windows.
- **`veil diag cover` Missing `AppKit` Framework Link (`crates/veil-platform/src/macos_impl/diag.rs`)**:
  - Explicitly linked `AppKit` so the split lightweight `veil` CLI binary can instantiate `NSWindow` during cover diagnostics.

## [0.8.6] - 2026-12-10

### Added
- **CLI Layout Registration & Panel Opacity (`crates/veil/src/main.rs`, #14)**:
  - `veil layout register <ID> --file <path> [--name <NAME>] [--surface lock|panel] [--role primary|secondary|all]` registers a declarative `LayoutDocument` (`.toml` or `.json`) over local IPC, so a one-off custom surface no longer needs a `layout.provide` plugin directory. `builtin:*` IDs are refused, and registrations are runtime-only: they are dropped when the daemon restarts and must be re-registered.
  - `veil layout unregister <ID>` removes a runtime-registered layout (built-in layouts stay protected).
  - `veil panel add` / `veil panel push` gained `--opacity <0.4..1.0>`; `PanelControlPatch::opacity`, `StateHub::control_panel()`, and the Control Center slider already supported it, but the CLI had no way to set it.

### Fixed
- **Panels Could Never Cover a Whole Display (`crates/veil-platform/src/traits.rs`, #13)**:
  - `clamp_bounds_to_monitors()` capped every panel at `1400x1200` logical pixels before its window was opened - narrower than `PanelSpec::normalized()`'s own `2400x1600` ceiling and narrower than a 1440x900 logical display. A full-screen panel (`--x 0 --y 0 --width 1440 --height 900`) was silently shrunk to `1400x900`, leaving a 40-logical-pixel strip of desktop uncovered on the right while `veil panel list` still reported the requested `1440x900`.
  - Panel sizes are now bounded by the host monitor instead of a hardcoded constant: a panel may fill a display edge to edge, but never spills past the monitor it opens on. Minimums (`220x140`) and off-screen snapping behaviour are unchanged.
- **Temporary Panel `×` Was Not Vertically Centered (`crates/veil-ui/src/daemon.rs`, #13)**:
  - The ephemeral panel header bar drew its dismiss button with a font `×` glyph (`text("×").size(13)`), which sits on the font's math axis: the ink rendered ~1.5 logical pixels below the button box while the status dot, `TEMP` label, and countdown in the same row were centered.
  - It now uses the shared vector `close_icon()` (the icon every other close button already uses), inside a fixed `13x13` box so the button and header bar keep their previous height. Hover feedback stays the danger-tinted background; the icon colour itself is static, matching the Control Center close buttons.

## [0.8.5] - 2026-12-10

### Improved
- **Temporary Panel Header Bar & Live Countdown (`crates/veil-ui/src/daemon.rs`)**:
  - Replaced the floating corner `×` overlay with a slim non-overlapping top header bar showing `TEMP · <countdown>` (updated live every second) and a clean hover-tinted `×` button when not click-through.
- **Cleaner System Tray Menu (`crates/veil-ui/src/tray.rs`)**:
  - Removed redundant per-panel `Hide [Temp]` entries from the tray menu: Show/Hide toggles now apply exclusively to user-persisted panels, while temporary panels have a single clean **`Dismiss Temporary Panels (N)`** action across Windows, macOS, and Ubuntu Linux.
- **Shared Agent Skill Guidance (`integrations/skills/veil/SKILL.md` & bundled plugin skills)**:
  - Documented `veil panel push` / `veil panel clear` and added a restrained guideline for pushing a 45–90s temporary countdown panel when long-running autonomous tasks finish or human feedback/approval is needed (reusing one stable ID per agent and never spamming short Q&A).

## [0.8.4] - 2026-12-10

### Added — Platform-Level Ephemeral vs. User Panel Ownership & Unified Dismiss
- **Two Clear Panel Lifetimes (`crates/veil-core`, `veil-protocol`, `veil-ipc`, `veil-ui`, `veil`)**:
  - Clearly distinguished **User Panels** (`ephemeral = false`, persisted in `config.toml`) from **Temporary / AI-pushed Panels** (`ephemeral = true`, runtime-only, optional TTL).
  - Added `IpcRequest::ClearEphemeralPanels` and `StateHub::clear_ephemeral_panels()` to dismiss all temporary panels in one operation without ever touching user-persisted panels.
- **Unified Platform Dismiss Entry Points**:
  - **Window-level `×` button**: Non-click-through temporary panels automatically receive a subtle platform-owned top-right `×` close button (user-persisted panels remain clean so they aren't accidentally dismissed).
  - **System Tray (Windows / macOS / Ubuntu Linux)**: Temporary panels are tagged `[Temp]` and a **`Dismiss Temporary Panels (N)`** action appears automatically whenever any temporary panel is active.
  - **Control Center (`Surfaces -> Panels`)**: Temporary panels display a `TEMP` badge, a header **`Dismiss Temporary (N)`** bulk-dismiss button, and a one-click **`Save as User Panel`** action to promote a temporary panel into `config.toml`.
- **CLI (`veil panel push` & `veil panel clear`)**:
  - Added `veil panel push` (always `ephemeral = true`, defaults to 300s TTL, never writes to `config.toml`) and `veil panel clear` (dismisses all temporary panels), plus `[USER]` / `[TEMP]` tags in `veil panel list`.

## [0.8.3] - 2026-12-10

### Fixed
- **`veil hook` Automatic `owner_pid` vs. Shell Wrappers (`crates/veil/src/hook.rs`, #12)**:
  - Agents normally launch hook commands through a short-lived shell (`cmd /c ...`, `/bin/sh -c ...`, `powershell -Command ...`). `veil hook` used the immediate parent PID, so `StateHub::sweep_expired()` pruned the agent card as soon as that shell exited: cards vanished within one daemon tick while channels and logs survived.
  - `veil hook` now walks up past known shell / exec wrappers (`sh`, `bash`, `zsh`, `dash`, `ash`, `ksh`, `mksh`, `fish`, `csh`, `tcsh`, `cmd`, `command`, `powershell`, `pwsh`, `env`, `nohup`, `nice`, `timeout`, `stdbuf`, `setsid`) to the first non-wrapper ancestor, and falls back to `None` (TTL-only card lifetime) whenever the chain cannot be classified, so a failed lookup can never prune a live card.
  - Windows resolves the chain with `OpenProcess` + `NtQueryInformationProcess` + `QueryFullProcessImageNameW`, Linux reads `/proc/<pid>/stat` + `/proc/<pid>/comm`, and other Unix platforms shell out to `ps -o ppid=,comm=`.

## [0.8.2] - 2026-12-10

### Integrations
- **MiniMax Code (MCode)** (`integrations/mcode/`): Added a native MiniMax Code local Plugin (`.minimax-plugin/plugin.json` + `hooks/hooks.json` + bundled Veil Skill) that streams all 11 MiniMax Code lifecycle events through the native `veil hook --source mcode` reporter over local IPC - no Node.js, no hook script, no open port, fail-open. `integrations/test-hooks.mjs` now statically validates the package contract in CI (#11).

### Fixed
- **Batched `wake_display` & `/api/v1/guide` Batch Contract (`crates/veil-plugin/src/host.rs`, `plugins/http-gateway/src/main.rs`)**:
  - Moved `IpcRequest::WakeDisplay` inside `apply_authorized_request` (forwarding `plugin_id`) so `wake_display` works inside `POST /api/v1/batch` with the same kernel cooldown and rate-limit enforcement as `POST /api/v1/display/wake`.
  - Clarified all-or-nothing batch authorization vs. per-item runtime results and documented `schemas.Batch.item_shapes` in `GET /api/v1/guide`.

## [0.8.1] - 2026-12-10

### Fixed
- **macOS `RemoteUnlock` Virtual Main Display Regression (`crates/veil-ui/src/daemon.rs`)**:
  - `open_remote_unlock()` now queries `backend.list_monitors()` directly (preferring active Ghost virtual displays / OS primary) instead of reading `self.monitors` (which filters out virtual displays for Lock Screen role assignment since `v0.7.0`), restoring `RemoteUnlock` centering on the Virtual Main Display instead of floating over the physical Lock Screen.
- **`POST /api/v1/batch` 403 for Authorized Plugin Requests (`crates/veil-plugin/src/host.rs`)**:
  - Added the missing `IpcRequest::Batch` arm in `dispatch_authorized_plugin_request()` so `http-gateway` batches of authorized `bus.publish` / `display.wake` / granted `panel.*` requests execute properly instead of falling through to `403 forbidden`.
- **Windows Automatic `owner_pid` in `veil hook` (`crates/veil/src/hook.rs`)**:
  - Implemented zero-dependency Windows parent PID detection via `ntdll::NtQueryInformationProcess` (`ProcessBasicInformation`), matching Unix `getppid()` so Windows hooks automatically get process-scoped card lifetime without requiring `--owner-pid`.
- **`GET /api/v1/guide` Batch Item Schema (`plugins/http-gateway/src/main.rs`)**:
  - Added the complete `type` enum to `schemas.Batch` in `/api/v1/guide`.
- **`agent-radar` Manifest (`plugins/agent-radar/plugin.toml`)**:
  - Updated version (`0.3.0`) and description to reflect generic `owner_pid` / `source` auto-yield.
- **`busy-coder` Case-Safe Pixel Palette (`plugins/busy-coder/src/main.rs`)**:
  - Replaced `"B"` with `"l"` so `GET /api/v1/snapshot` has zero case-colliding JSON object keys (fixing PowerShell `ConvertFrom-Json` / `Invoke-RestMethod`).

## [0.8.0] - 2026-12-10

### Architecture — Lightweight `veil` CLI + `veil-gui` Daemon Split & Zero-Port Default
- **Two-Binary Split (`crates/veil` + `crates/veil-gui`)**:
  - Split Veil into a lightweight native console CLI (`veil`, zero `iced`/`wgpu`/`tray-icon` dependencies, ~5ms startup, true Windows console subsystem stdout/stderr) and a dedicated GUI/Lock daemon (`veil-gui`, `windows_subsystem = "windows"` on Windows, `CFBundleExecutable = veil-gui` in macOS `Veil.app`).
  - Running `veil` or `veil daemon` automatically focuses or spawns sibling `veil-gui`; `daemon-exe.txt` points WSL2 hooks to fast console `veil.exe`.
- **IPC Hardening (`crates/veil-ipc`)**:
  - Windows Named Pipe server enables `reject_remote_clients(true)`.
  - macOS/Linux Unix Domain Sockets now bind inside a `0700` user-private runtime directory (`$XDG_RUNTIME_DIR/veil` or `~/.cache/veil`) with `0600` socket permissions.
- **Zero Open TCP Ports by Default (`plugins/http-gateway`, `crates/veil-plugin`, `crates/veil-core`)**:
  - Added `default_enabled: bool` on `PluginManifest` and `plugins.enabled_opt_in` in `config.toml`.
  - `http-gateway` now sets `default_enabled = false` (opt-in via Control Center or `veil plugin enable http-gateway`) for WSL2/Docker/curl HTTP integrations, while local hooks use `veil hook` directly over native OS IPC.

### Core Protocol & Agent Integration Ergonomics (Issue #10)
- **Process-Scoped Card Lifetime (`owner_pid`)**:
  - Added optional `owner_pid: Option<u32>` on `AgentReport` (`veil report --owner-pid`, `veil hook`). `StateHub::sweep_expired()` immediately prunes cards whose owning host process has exited instead of waiting for TTL expiry.
- **Single-Round-Trip Batch IPC (`IpcRequest::Batch`)**:
  - Added `IpcRequest::Batch` / `IpcResponse::Batch` (capped at 32 requests, no nesting, per-item authorization in `authorize_plugin_request`).
- **Native Canonical `veil hook` Command (`crates/veil/src/hook.rs`)**:
  - Zero-dependency canonical lifecycle event contract (`session.started`, `turn.started`, `tool.started`, `tool.finished`, `approval.requested`, `approval.resolved`, `turn.finished`, `session.ended`) with built-in mappings for Claude Code, **MiniMax Code (MCode)**, Gemini CLI, Cursor, Codex CLI, OpenCode, and generic agents.
  - Automatically clears pinned `ATTENTION` stage spotlights on `approval.resolved` / `turn.started` / `tool.finished` / `turn.finished` and performs `session.ended` teardown in a single IPC `Batch` round trip.

### Plugins
- **`plugins/http-gateway`**: Added `POST /api/v1/batch`, `DELETE /api/v1/agents/:id`, and structured JSON Schemas (`AgentReport`, `ChannelEntry`, `Batch`) in `GET /api/v1/guide`.
- **`plugins/agent-radar`**: Yields automatically to any active push-reported agent claiming the same `owner_pid` or matching `source` slug (no longer limited to a hardcoded 5-agent list).

## [0.7.0] - 2026-12-09

### Core (Standards, Lifecycle & CLI)
- **Ghost Lock Physical Monitor Role Preservation (`crates/veil-ui/src/daemon.rs`, `veil-core`, `veil-protocol`, `veil`)**:
  - Excluded macOS Ghost Lock virtual displays from Lock role assignment so the physical monitor keeps the `primary` Lock role and renders the configured `lock_primary` layout instead of downgrading to `lock_secondary`.
  - Surfaced effective per-monitor roles (`primary`, `secondary`, `virtual`) and active layout IDs in `veil status`.
- **Layout Standard — `SlotModule`, `scale`, & Unclamped Waveforms (`crates/veil-protocol`, `veil-core`, `veil-ui`)**:
  - Added `LayoutNode::SlotModule { id, scope }` so any standalone layout can embed registered `[[modules]]` fragments by ID with optional `ModuleScope` overrides and automatic `Anchor { id, kind: "module" }` registration for spatial overlays (`cat-paw:roamer`, `GET /api/v1/geometry`).
  - Added `LayoutDocument::scale` (per-layout UI scale multiplier clamped `0.5..=2.5`) plus gentle automatic scaling on large logical Lock viewports (`>= 1200px` height) via `iced::daemon::scale_factor`, keeping `GeometryCollector` and pointer overlay coordinates aligned.
  - Raised `Sparkline` max canvas height from `220px` to `640px`.
- **Plugin Hot-Discovery & Manifest Reload (`crates/veil-plugin/src/host.rs`)**:
  - `PluginHost::rescan()` now discovers newly added plugin directories AND refreshes edited `plugin.toml` manifests/layouts/modules/overlays/controls on `veil plugin restart`, `veil plugin enable`, and `veil reload` without restarting Veil.
- **Generic Opt-In Channel Persistence (`crates/veil-protocol`, `veil-core`, `veil-ui`, `veil`)**:
  - Added `persist: bool` on `ChannelEntry` and `PluginControlDecl`, plus `--persist` on `veil channel publish`.
  - `StateHub` atomically persists `persist = true` entries to `persisted-channels.json` (TTL-aware, completely namespace-agnostic) and restores non-expired entries on daemon startup.
- **`veil capture --out` & `--no-save` (`crates/veil/src/main.rs`)**:
  - `--out <path>` now removes the duplicate default file in `~/Pictures/Veil`.
  - Added `--no-save` (mutually exclusive with `--out`) for probe-only captures that leave no PNG on disk.

### Plugins
- **`plugins/cyber-stage/layouts/lock.toml`**: Adopted taller waveforms (`136px`), `max_items = 4` on `slot_agent_list`, and `max_lines = 10` on `terminal_feed` for balanced density on 1440p+ canvases.
- **`plugins/away-notice/plugin.toml`**: Opted into core channel persistence (`persist = true`) on the `owner-note` control so away notices survive daemon restarts.

### Installer
- **`install.sh`**:
  - Resolved `latest` via `https://github.com/kerwin612/veil/releases/latest` HTTP redirect (`curl -fsSLI -w '%{url_effective}'`) with GitHub API fallback and `--retry 3 --retry-delay 2` across all `curl` calls.
  - Replaced blind `pkill -x veil` with locked-state preflight (`veil status`) + graceful `veil quit`: refuses to terminate a locked Veil daemon (preventing Watchdog OS hard lock) and prompts the user to unlock first.
  - Updated macOS post-install copy to accurately note that Panels & `Lock OS + Keep Awake` need zero permissions while Ghost Lock guides Accessibility + Input Monitoring on first use.

## [0.6.3] - 2026-12-09

### Fixed
- **macOS Lock Window `setLevel:` Guard (`crates/veil-platform/src/macos_impl.rs`, `ghost.rs`, `daemon.rs`)**:
  - Tracked active Lock `NSWindow` instances and added a scoped `setLevel:` guard alongside `constrainFrameRect:toScreen:` so `winit`/`iced` cannot downgrade Lock windows back to `NSFloatingWindowLevel (3)` below the macOS Menu Bar (`24`), and removed the post-open `window::resize` call that could re-trigger AppKit frame clamping.

## [0.6.2] - 2026-12-09

### Fixed
- **macOS `RemoteUnlock` Dialog Always Visible on Virtual Main Display (`crates/veil-ui/src/daemon.rs`, `macos_impl.rs`)**:
  - Explicitly centered `RemoteUnlock` on the Virtual Main Display (`Position::Specific`) and elevated it to `CGShieldingWindowLevel() + 1` with `makeKeyAndOrderFront:` + `gain_focus`, so clicking Veil's Menu Bar → `Unlock Veil` is never hidden behind the physical Lock Screen.
- **macOS Opaque Shielding Lock Window (`crates/veil-platform/src/macos_impl.rs`, `daemon.rs`)**:
  - Disabled window transparency on macOS Lock windows (`transparent: false`, `setOpaque: YES`, dark background backing), elevated Lock windows to `CGShieldingWindowLevel()`, and synchronized `iced` framebuffer size (`window::resize`) on re-assertion so no transparent 25px Menu Bar strip can leak or accept clicks.

## [0.6.1] - 2026-12-09

### Fixed
- **Full Menu Bar Coverage on macOS Lock Screen (`crates/veil-platform/src/macos_impl.rs`)**:
  - Installed a scoped `constrainFrameRect:toScreen:` override for `NSWindow` instances at `level >= NSScreenSaverWindowLevel (1000)` so AppKit no longer clamps Veil's full-screen Lock window ~25px below the macOS Menu Bar & status icons (normal Control Center / Panel windows remain unaffected).

## [0.6.0] - 2026-12-09

### Added (macOS Virtual-Display Ghost Lock — Hardware-Verified)
- **Virtual Main Display Isolation (`crates/veil-platform/src/macos_impl/ghost.rs`, `traits.rs`, `daemon.rs`)**:
  - Engaging Ghost Lock on macOS now automatically creates a resolution-matched (`NSUInteger` + exact mode + HiDPI matching + unique per-resolution `serialNum`) `CGVirtualDisplay` and promotes it to the system Main Display (`kCGConfigureForAppOnly` — automatically reverts if Veil exits or crashes).
  - Veil places its full-screen Lock Screen **only** on physical monitor(s) at `NSScreenSaverWindowLevel` (`1000`, borderless `styleMask = 0`, covering Menu Bar & Dock with post-open re-assertion), leaving the Virtual Main Display 100% unobstructed for Remote Desktop tools (Sunlogin/AweSun, ToDesk, UU Remote) and Computer-Use Agents.
- **Physical vs. Remote/Agent Input Splitting (`kCGAnnotatedSessionEventTap`)**:
  - Intercepts physical HID input (`src_pid == 0`) for Argon2id password unlock while passing all Remote Desktop & Agent synthetic events (`src_pid != 0`) through untouched — eliminating remote lockout risk structurally.
  - Restored Dual-Process Watchdog (`SACLockScreenImmediate` in `<1ms` if Veil crashes while locked) and Control Center / Menu Bar Accessibility & Input Monitoring setup flows, alongside one-click `Lock OS + Keep Agents Awake`.
- **Windows & Ubuntu Linux Unchanged**:
  - Windows retains native DWM `WDA_EXCLUDEFROMCAPTURE` Ghost Lock; Ubuntu retains zero-permission Ambient Status Display + `Lock OS + Keep Agents Awake`.

## [0.5.2] - 2026-12-09

### Improved
- **`veil diag input` (macOS)**:
  - Switched listen-only event tap to `kCGAnnotatedSessionEventTap` so injected events from remote desktop daemons are captured cleanly.
  - Prints the full ancestor process chain, live `CGPreflightListenEventAccess()` permission status, and total callback count so host-app TCC mismatches (e.g. running inside an IDE/Agent terminal) are immediately visible.
- **`veil diag vdisplay` (macOS)**:
  - Automatically matches the physical main display's exact logical resolution and HiDPI flag instead of hardcoding 1920×1080, preventing window resizing / Dock overlap when migrating desktops to the virtual screen.

## [0.5.1] - 2026-12-09

### Added
- **macOS feasibility diagnostics (`veil diag`)** — observe-only, self-reverting probes for the planned "virtual display + physical cover" architecture:
  - `veil diag input`: listen-only event tap reporting the source process of every mouse/keyboard event (verifies whether a remote desktop tool's injected input can be distinguished from physical HID input). Never blocks input.
  - `veil diag vdisplay [--cover] [--no-main]`: creates a temporary virtual display, optionally makes it the main display (app-only, auto-reverted) and covers physical displays, then removes everything after `--secs` or Ctrl+C.
  - `veil diag cover`: temporary mouse-transparent full-screen windows at screen-saver and shielding levels to verify menu bar & Dock coverage.

### Fixed
- `Lock OS + Keep Agents Awake` no longer keeps the display lit behind the native OS lock screen (CPU/network stay awake, display may sleep).

## [0.5.0] - 2026-12-09

### Changed (Zero-Permission AI Agent Command Center on macOS & Ubuntu; Windows Ghost Lock Unchanged)
- **Zero macOS Privacy Permissions Required (`crates/veil-platform/src/macos_impl.rs`, `scripts/package-macos.sh`, `install.sh`)**:
  - Completely removed `CGEventTap`, `AXIsProcessTrusted*`, `CGRequestListenEventAccess`, TCC reset plumbing, and `NSAccessibilityUsageDescription` / `NSInputMonitoringUsageDescription` plist keys.
  - Upgrading or installing Veil on macOS now requires **zero** Accessibility or Input Monitoring approvals and works immediately out of the box.
- **Zero Input Grabs on Ubuntu Linux (`crates/veil-platform/src/linux_impl.rs`)**:
  - Removed X11 keyboard grab loop and aligned Ubuntu X11 & Wayland with macOS as zero-permission AI Agent Command Centers.
- **Frictionless `Ambient Status Display` on macOS & Ubuntu (`crates/veil-ui/src/daemon.rs`, `view.rs`, `tray.rs`, `manager.rs`)**:
  - On platforms without kernel capture exclusion (macOS & Ubuntu), Veil's full-screen surface now runs as a password-free **Ambient Status Display** with all modular Bento layouts, Away Notice Board, Busy Coder pixel pet, Spatial Overlays, and OLED Screen Care — exiting instantly on **`Esc`**, the bottom HUD **`Exit Display (Esc)`** button, the tray menu, or toggling the global hotkey (eliminating Remote Desktop keyboard-translation lockouts permanently).
  - Fixed a Wayland Panel bug where unlocked Panels could accidentally inherit `window::Mode::Fullscreen`.
- **One-Click `Lock OS + Keep Agents Awake` (`crates/veil-core/src/hub.rs`, `daemon.rs`, `tray.rs`, `view.rs`, `manager.rs`)**:
  - Added `HubEvent::SystemLockRequested` and one-click **`Lock OS + Keep Agents Awake`** controls in the macOS Menu Bar, Ubuntu D-Bus tray, Ambient Display HUD, Overview hero banner, and Security tab: arms Keep-Awake (keeping CPU & network active for background Claude Code, Codex, Kimi, ZCode, Gemini, and OpenCode sessions) and immediately invokes native OS hardware lock (`SACLockScreenImmediate` on macOS / `loginctl lock-session` on Ubuntu).
- **Windows Flagship Ghost Lock 100% Preserved**:
  - Windows retains full `WDA_EXCLUDEFROMCAPTURE` Ghost Lock, `WH_KEYBOARD_LL`/`WH_MOUSE_LL` physical-vs-injected input splitting, Argon2id unlock, Dual-Process Watchdog, and `Ctrl+Alt+Del` Secure Desktop escalation unchanged.

## [0.4.3] - 2026-12-09

### Fixed & Changed (Honest Capability-Driven Lock & Unlock across macOS & Ubuntu)
- **Honest Platform Boundary Alignment (macOS 15+ & Ubuntu)**:
  - Updated `MacOsBackend::capabilities()` to honestly report `ghost_capture_exclusion: false` / `ghost_input_passthrough: false` / `human_vs_agent_input_split: false`, reflecting Apple's official deprecation of `NSWindowSharingNone` under modern ScreenCaptureKit & Remote Desktop pipelines.
  - Unified capability-driven Lock behavior in `VeilDaemon::enter_lock`: on all platforms without OS capture exclusion (**both macOS and Ubuntu Linux**), Lock Screen cleanly uses `LockMode::Strict` (non-click-through, direct password+Enter unlock from both local and Remote Desktop keyboards) instead of enabling phantom click-through or key passthrough behind a visible opaque Lock Screen.
- **True Full-Screen Lock Coverage (macOS & Ubuntu Wayland)**:
  - In `MacOsBackend::configure_surface_window`, expanded Lock windows to full `NSScreen.frame` bounds *after* elevating to `NSScreenSaverWindowLevel` (`1000`), fixing AppKit's `constrainFrameRect` clamping that previously left the macOS Menu Bar and Dock exposed above the Lock Screen.
  - On Ubuntu Wayland, Lock windows now request native compositor `Fullscreen` mode to cleanly cover the GNOME top bar and Ubuntu Dock.
- **Visible `RemoteUnlock` Dialog Above Lock Screen (macOS & Ubuntu X11/Wayland)**:
  - Added `PlatformBackend::configure_unlock_window(handle, above_lock)` so on platforms without capture exclusion (macOS & Ubuntu), `RemoteUnlock` floats strictly above the Lock Screen (`NS_SCREEN_SAVER_WINDOW_LEVEL + 1` on macOS; `_NET_WM_STATE_ABOVE` + `StackMode::ABOVE` on Ubuntu X11; `AlwaysOnTop` on Wayland), while keeping Windows's hidden-behind-Lock Remote Desktop behavior intact.
  - Fixed `VeilDaemon::subscription()` Wayland keyboard fallback to avoid duplicating or intercepting input when a native input gate or `RemoteUnlock` dialog is active, and mirrored `PhysicalKeyEvent` into `RemoteUnlock` with full `UnlockIntent` preservation.
- **Honest Tray, Control Center & Documentation Copy**:
  - macOS Menu Bar tray now shows a clean single `Lock Screen` action (matching Ubuntu) while Windows retains `Ghost Mode` + `Strict Mode`; Control Center shows `Lock Screen Ready` and marks Panel capture exclusion clearly as `Windows Only` on macOS/Ubuntu; updated `README.md` 3-OS Capability Matrix.

## [0.4.2] - 2026-12-08

### Fixed (macOS TCC Accessibility Reliability)
- **Coherent macOS `.app` Bundle Code Signing (`scripts/package-macos.sh`)**:
  - Signed all bundled plugin executables, `Veil.app/Contents/MacOS/veil`, and `Veil.app` itself with `codesign --force --sign -` followed by `codesign --verify --deep --strict`, ensuring macOS TCC can reliably match and trust `io.veil-rs.veil`.
- **Automatic Stale TCC Cache Cleanup & Smart LaunchServices CLI Wrapper (`install.sh`)**:
  - On macOS upgrades, `install.sh` now automatically runs `tccutil reset Accessibility io.veil-rs.veil` and `tccutil reset ListenEvent io.veil-rs.veil` to clear ghost "already ON" toggles bound to older ad-hoc build CDHashes.
  - Replaced the raw macOS CLI symlink (`/usr/local/bin/veil`) with a LaunchServices-aware wrapper script so running `veil` or `veil daemon` from a terminal launches `/Applications/Veil.app` via `open -a` under Veil's own bundle identity instead of inheriting Terminal/IDE TCC attribution.
- **Live Active EventTap Probe, Terminal Launch Diagnostics & One-Click Reset (`macos_impl.rs`, `manager.rs`, `daemon.rs`)**:
  - Added a non-intrusive 1-shot `CGEventTapCreate` probe once `AXIsProcessTrusted()` is granted so stale per-process `CGPreflightListenEventAccess()` caches never falsely block Ghost Lock.
  - Added parent-process diagnostics when Veil is launched outside `launchd`/`Veil.app`, plus a one-click **`Reset Stale Entry`** button in Control Center's Permissions card (`tccutil reset` + fresh system prompt).

## [0.4.1] - 2026-12-08

### Fixed & Improved (Native macOS Polish)
- **Native macOS App Icon (`Veil.icns`) in Launchpad, Finder & Dock**:
  - Generated a supersampled `1024×1024` Retina source icon (`assets/veil-1024.png`), updated `scripts/package-macos.sh` to compile multi-resolution `Veil.icns` (`16`..`512@2x`) via `sips` + `iconutil` and declare `CFBundleIconFile` in `Veil.app/Contents/Info.plist`.
  - Updated `install.sh` to touch `/Applications/Veil.app` and refresh LaunchServices (`lsregister -f`) after install, and added runtime `NSApplication.setApplicationIconImage:` in `MacOsBackend` so CLI/dev launches also display the Veil icon in Dock and Command-Tab.
- **Mathematically Centered Single-Line Typography on macOS & Linux**:
  - Bundled official static **Inter v4.1** weights (`Light`, `Regular`, `SemiBold`, `Bold`, SIL OFL 1.1) as the default UI font on macOS & Linux (`top_gap == descent`, `0.000em` vertical drift — fixing the `+0.186em` upward baseline shift of macOS `.SF NS` / `Helvetica` in `cosmic-text`) and switched macOS monospace font to `Menlo`.
  - Tightened single-line `line_height(1.15)` and vertical centering across buttons, badges, chips, hotkey keycaps, sidebar items, and segmented tabs (`design.rs`, `manager.rs`, `view.rs`).
- **Active & Passive Native macOS System Permission Flows**:
  - Implemented `AXIsProcessTrustedWithOptions(kAXTrustedCheckOptionPrompt = true)` and `CGRequestListenEventAccess()` in `MacOsBackend::request_permission`, triggering Apple's native system authorization prompts and automatically registering `Veil.app` in **System Settings → Privacy & Security → Accessibility / Input Monitoring** (plus direct navigation to the exact missing pane).
  - Added `[NSApp activateIgnoringOtherApps:YES]` (`PlatformBackend::activate_app`) so clicking Menu Bar items reliably brings Control Center, Lock Preview, and Remote Unlock windows to the foreground.
  - **Passive flow**: Clicking Lock Screen (from Menu Bar tray, Hotkey, or Control Center) when permissions are missing now immediately triggers macOS's native authorization prompt, opens Privacy & Security, brings Control Center to front on `Overview`, and shows clear actionable guidance instead of failing silently with a corner error toast.
  - **Active flow**: Added a prominent **System Permissions Required for Ghost Lock** setup checklist card at the top of `Overview` with independent live status badges and one-click `Grant Accessibility` / `Grant Input Monitoring` / `Re-check` controls, plus a `[!] Grant Permissions Required...` top entry in the macOS Menu Bar dropdown whenever permissions are pending.

## [0.4.0] - 2026-12-08

### Added
- **Native macOS Support (`arm64` Apple Silicon & `x86_64` Intel)**:
  - Implemented `MacOsBackend` (`crates/veil-platform/src/macos_impl.rs`) via `objc2` AppKit + CoreGraphics / ApplicationServices / IOKit FFI:
    - **Ghost Surface Windowing**: `NSWindow.setSharingType(NSWindowSharingNone)` capture exclusion, dynamic `NSWindowLevel` (`ScreenSaver` / `Floating` / `Normal` / `Desktop`), `ignoresMouseEvents` click-through, live `alphaValue`, cross-Space `NSWindowCollectionBehavior`, and no-focus-steal `orderFrontRegardless` / `orderBack:`.
    - **Physical vs. Agent Input Splitting**: CoreGraphics `CGEventTap` separating kernel HID hardware events (`src_pid == 0`) from user-space Computer-Use Agent synthetic events, automatic timeout re-enable, and Unicode key translation.
    - **Permission Diagnostics**: Live `AXIsProcessTrusted()` + `CGPreflightListenEventAccess()` inspection with a one-click **Open System Settings** button in Control Center (`Privacy & Security → Accessibility / Input Monitoring`).
    - **Native Desktop Integration**: `IOPMAssertion` Keep-Awake & `IOPMAssertionDeclareUserActivity` display wake, `NSAppearance` (`Aqua` / `DarkAqua`) + transparent titlebar theme sync, `NSPasteboard` PNG clipboard copy, `~/Library/LaunchAgents/io.veil-rs.veil.plist` login auto-start, `SACLockScreenImmediate` instant hard lock (with `pmset displaysleepnow` fallback), and `Veil.app/Contents/Resources/plugins` auto-discovery.
  - Implemented main-thread **`MainThreadTrayHost`** (`crates/veil-ui/src/tray.rs` & `daemon.rs`) polled inside `VeilDaemon` so AppKit `NSStatusItem` + `NSMenu` runs safely on the macOS main thread alongside `iced`/`winit`.
- **Native Ubuntu Linux Support (`x86_64`, X11 & Wayland)**:
  - Implemented `LinuxBackend` (`crates/veil-platform/src/linux_impl.rs`) with automatic X11 vs. Wayland session detection:
    - **X11 (`x11rb`)**: XRandR multi-monitor enumeration, EWMH `_NET_WM_STATE` dynamic Z-order (`ABOVE` / `BELOW` / `STICKY` / `SKIP_TASKBAR` / `FULLSCREEN`), `_NET_WM_WINDOW_OPACITY`, XShape `SK::INPUT` true click-through panels, `_GTK_THEME_VARIANT` light/dark titlebar sync, live bounds/cursor queries, MIT-SCREEN-SAVER idle duration, and X11 keyboard grab lock gate.
    - **Wayland**: Honest `PlatformCapabilitiesDto` reporting, clean non-blocking fallback paired with Iced keyboard unlock listener in `VeilDaemon`, and `wl-copy` PNG clipboard support.
    - **Shared Ubuntu Desktop Integration**: `systemd-inhibit` RAII Keep-Awake, `org.freedesktop.ScreenSaver.SimulateUserActivity` display wake, `~/.config/autostart/veil.desktop` auto-start, `xdg-open`, and `loginctl lock-session` hard lock.
  - Replaced GTK-based tray dependency on Linux with pure-Rust D-Bus **`StatusNotifierItem`** (`ksni 0.3`, zero GTK / `libayatana-appindicator3` dependency), working out of the box on both Ubuntu GNOME and KDE across X11 and Wayland.
- **Cross-Platform Packaging, One-Line Installer & Multi-OS Release Pipeline**:
  - Added `scripts/package-macos.sh` (native `Veil.app` bundle + `Info.plist` + bundled plugins & integrations), `scripts/package-linux.sh` (Ubuntu `.tar.gz` + `veil.desktop`), and unified `install.sh` (one-line curl installer for macOS `arm64`/`x86_64` & Ubuntu `x86_64` with SHA-256 verification and `--uninstall` / `--archive` offline mode).
  - Upgraded `.github/workflows/release.yml` to build and publish all 4 native bundles (`windows-x86_64.zip`, `macos-arm64.tar.gz`, `macos-x86_64.tar.gz`, `linux-x86_64.tar.gz`) with a unified `SHA256SUMS.txt`, and simplified `.github/workflows/ci.yml` Ubuntu deps by removing GTK.
- **Platform-Aware Control Center UX**:
  - Control Center dynamically adapts labels for Windows, macOS, and Ubuntu Linux, hides Windows-only `Ctrl+Alt+Del Secure Desktop Escalation` on non-Windows platforms, displays macOS `Permission Required` guidance with `Open System Settings`, and honestly distinguishes `Ghost Mode Ready` vs. `Soft Lock Ready`.

## [0.3.2] - 2026-12-08

### Added
- **Native ZCode Plugin, Local Marketplace & Spec-Accurate Hooks**:
  - Added self-contained native ZCode plugin (`integrations/zcode/veil-telemetry/.zcode-plugin/plugin.json`, `hooks/hooks.json`, bundled `veil-agent-hook.mjs` & `SKILL.md`) plus ready-to-add local `integrations/zcode/marketplace.json` for one-click install in ZCode Desktop (**Plugin Marketplace → Add → Add Plugin Marketplace**), verified with ZCode's official `validate-plugin.mjs` preflight checker (0 errors).
  - Rewrote `integrations/install.mjs --agent zcode` to conform strictly to ZCode's official `~/.zcode/cli/config.json` schema (`hooks.enabled: true`, `hooks.events` with the exact 7 supported events, portable `type: "process"` + `timeoutMs: 3000`, omitted `matcher` instead of invalid regex `"*"`, legacy key cleanup, and native plugin duplicate-telemetry guard).
  - Updated `veil-agent-hook.mjs` (shared, Kimi Code, and ZCode plugins) to clear stale `ATTENTION` Stage/Notice spotlights on `PostToolUse` and `UserPromptSubmit` as well as `PermissionResult`, and capture ZCode `Stop.response_preview` / `last_assistant_message`.

### Changed & Fixed
- **Control Center Visual & Ergonomic Polish**:
  - Upgraded the left sidebar into a floating rounded card (`pal.radius` + unified `card_shadow`) and matched the Windows native titlebar caption color to `pal.canvas` for seamless top-to-bottom framing.
  - Refactored the `Overview` page into a balanced full-width stack (`Lock Screen` action banner → 3 equal-height KPI tiles → full-width `Panels` card → full-width `Live Agent Telemetry` card) so 0, 1, or many panels never create jagged side-by-side gaps.
  - Enforced minimum window sizes (`980 × 640` for Control Center, `900 × 560` for Safe Lock Preview) and refined `Surfaces → Panels` and `Surfaces → Lock Screen` header rows so action buttons never clip horizontally.
  - Moved scroll padding inside `scroll_pane` so the floating scrollbar hugs the right window edge cleanly with symmetrical outer/inner margins and smooth edge-to-edge scrolling.
  - Added automatic scroll-to-top (`operation::snap_to`) when switching sidebar tabs, `Lock Screen` / `Panels` sub-tabs, or jumping to panel settings while preserving in-page scroll stability.

## [0.3.1] - 2026-12-08

### Added
- **Native Kimi Code Plugin & Default Lifecycle Telemetry** (#8):
  - Added self-contained `integrations/kimi-code/kimi.plugin.json` with 16 native lifecycle hooks and the bundled Veil Skill, covering session/turn starts, prompts, tool success/failure, permission request/result, notifications, tasks, subagents, completion/failure/interrupt, and session cleanup.
  - `integrations/install.mjs --agent kimi-code` now installs TOML lifecycle hooks by default (opt out with `--without-hooks` or `--skill-only`), supports both `~/.kimi-code/` and `~/.kimi/`, upgrades older Veil hook configurations idempotently (CRLF-safe), preserves unrelated Kimi hooks, and automatically skips TOML hooks when the native `veil-telemetry` plugin is already installed to prevent duplicate telemetry.
  - Kimi `Stop` events now surface `response_text`, while `PermissionResult` and `SubagentStart` / `SubagentStop` accurately track live status.

### Fixed
- **Subagent & Permission Lifecycle Accuracy** (`integrations/shared/veil-agent-hook.mjs`, `integrations/kimi-code/hooks/veil-agent-hook.mjs`, `integrations/claude-code/hooks/veil-claude-hook.mjs`):
  - `SubagentStop` now keeps the parent session in `running` state (`Subagent task finished · continuing`) instead of prematurely marking the parent session `done` (`100%`).
  - `PermissionResult` now distinguishes approved vs. denied responses and immediately clears stale `ATTENTION` spotlight Stage/Notice channels instead of leaving them lingering for 240s.
  - `SessionEnd` now clears the `terminal` channel cleanly alongside `agent`, `stage`, and `notice`.
- **Rust 1.100 Lint & Manifest Cleanliness**:
  - Satisfied Rust 1.100 `clippy::useless_conversion` in `veil-core/src/hub.rs` and inherited `[workspace.package]` metadata in `crates/veil/Cargo.toml` to eliminate `cargo::unused_workspace_package_fields` warnings.

## [0.3.0] - 2026-12-08

### Added
- **Unified Multi-Instance Panels Platform (`Lock Screen` + `Panels`)**:
  - Converged Veil's surface architecture to two orthogonal primitives: **`Lock`** (privacy shield) and multi-instance **`Panel`** (`[[surfaces.panels]]`, `SurfaceKind::Lock | SurfaceKind::Panel`).
  - Each Panel independently configures `base_z` (`topmost | normal | bottom`), `visibility` (`manual | always | on_activity`), declarative `promote_on` triggers (`attention | failed | spotlight | any_activity`) with `demote_after_secs`, optional per-panel global `hotkey` (e.g. `Ctrl+Alt+1`), `opacity`, `click_through`, `capture_excluded`, `allow_plugin_control`, and optional ephemeral `ttl_secs`.
  - Added flicker-free, no-focus-stealing OS Z-order hot-switching (`reassert_panel_z_order`) so `Bottom` panels can dynamically promote to `Topmost` when attention triggers fire and sink back to `Bottom` once resolved.
  - Published live Panel topology (state, Z-order, and module scopes) via `IpcRequest::ListPanels` and read-only kernel Bus channel `custom/veil/panels`.
- **Fine-Grained Per-Module `ModuleScope` Routing (Lock & Panels)**:
  - Every mounted module (`SurfaceModuleConfig` / `PanelModuleSpec`) supports optional `slot_id` (allowing the same module such as `builtin:stage` to be mounted multiple times without `AnchorBox` collisions) and `ModuleScope` (`title`, `namespace`, `key_filter`, `agent_source`, `agent_id_prefix`, `agent_tag`, `widget_id_prefix`) with case-insensitive wildcard and comma-separated OR matching (`claude-*`, `a*,b*`, `owner`).
  - Recursively injected `ModuleScope` into both built-in and plugin `LayoutNode` fragments across `SlotAgentList`, `SlotWidgetGrid`, `SlotLogStream`, `SlotChannelView`, `SlotChannelFeed`, `SlotStage`, `TerminalFeed`, and `Ticker`.
- **Mechanism-vs-Policy Plugin Capability Model (`optional_permissions` + User Grants)**:
  - Separated declared high-capability permissions (`optional_permissions` in `plugin.toml`) from explicit user grants (`[plugins.grants]` in `config.toml`), so `panel.control` and `panel.manage` remain **off by default** and activate immediately without restart once granted by the user (via Control Center → Plugins or `veil plugin grant <id> <perm>`).
  - Updated `plugins/http-gateway` as a pure thin opt-in bridge declaring `optional_permissions = ["panel.control", "panel.manage"]` and exposing `GET/POST/PATCH/DELETE /api/v1/panels` (enforced strictly by Veil's kernel permission gate).
- **Control Center, Tray & CLI**:
  - Converged Overview into a clean 2-card **`Lock Screen` + `Panels`** layout with unified card elevation, dynamic per-panel system tray show/hide items (plus `Show/Hide All Panels`), and Surfaces into **`Lock Screen` | `Panels`** with a single `+ New Panel` button, per-panel Move/Resize pin mode, optional per-panel hotkey, inline `ModuleScope` editor, duplicate module mounting (`+ Dup`), and per-plugin capability grant toggles.
  - Added `veil panel list|add|remove|show|hide|z-order|move`, `veil plugin grant|revoke`, `veil stage push --namespace`, and `veil capture panel --id <panel_id>`.
- **New `Daylight` Light Theme (Non-Dark Editorial Palette)**:
  - Added built-in **`Daylight`** theme (`display.theme = "daylight"` / Control Center → Appearance 2×2 gallery) featuring an alabaster canvas, pure white cards, sapphire cobalt accents, theme-synced Windows native titlebar chrome (`DWMWA_USE_IMMERSIVE_DARK_MODE` / `DWMWA_CAPTION_COLOR` / `DWMWA_TEXT_COLOR` updated live on switch), and full luminance-aware contrast adaptation across Control Center, Lock Screen, Panels (`compose_panel_document` now uses semantic `BgSurface`/`Border` tokens), buttons, inputs, toggles, and Share Cards.
- **Expanded Domestic & Global AI Coding Agent Support (fixes #7)**:
  - Expanded `plugins/agent-radar` (native Windows + WSL2) to passively discover **Kimi Code (CLI & Desktop)**, **Zhipu ZCode**, **Tencent WorkBuddy / CodeBuddy**, **Alibaba Qoder**, **Qwen Code**, **ByteDance Trae**, **Tongyi Lingma**, **Baidu Comate**, **Windsurf**, **Kiro**, and **Aider** (all yielding cleanly to active push hooks with zero duplicate cards).
  - Added universal zero-dependency push hook reporter `integrations/shared/veil-agent-hook.mjs` and expanded `integrations/install.mjs` to support `--agent kimi-code` (installing `SKILL.md` to `~/.agents/skills/veil/SKILL.md` & `~/.kimi-code/skills/veil/SKILL.md`, with opt-in `--with-hooks` for newer Kimi Code TOML hooks), `zcode`, `workbuddy`/`codebuddy`, `qoder`, `qwen-code`, and `trae`.

### Changed (0.x Architecture Cleanup)
- Removed legacy `Hud` / `Desktop` split across protocol, platform, config, UI, CLI, and official plugins:
  - `SurfaceKind` now has only `Lock` and `Panel`.
  - Replaced legacy `hud_*` / `desktop_*` keys in `config.toml` with `general.panels_hotkey` (default `Ctrl+Alt+P`) and `[[surfaces.panels]]` (with optional per-panel `hotkey`).
  - Replaced `builtin:hud-default` / `builtin:desktop-default` with `builtin:panel-default`, `busy-coder:hud` / `busy-coder:desktop` with `busy-coder:panel`, and `minimal-hud:hud` with `minimal-hud:panel`.
  - Removed `veil surface hud|desktop` and `IpcRequest::SetSurfaceEnabled` in favor of `veil panel ...` and `ControlPanel` / `UpsertPanel`.

## [0.2.10] - 2026-12-07

### Fixed
- **Stage Spotlight Card Header & Long Session Key Overflow (fixes #6)**:
  - Refactored `builtin:stage` (`SlotStage`) card headers into a dedicated two-row layout: Row 1 displays the status dot, flexible wrapping title (`Length::Fill`), and right-aligned status badge; Row 2 displays the subtitle (or cleanly ellipsized session key via UTF-8-safe `truncate_ellipsis`) on the left and a non-wrapping right-aligned timestamp (plus compact key when a subtitle is present) on the right.
  - Enabled `.clip(true)` containment and non-wrapping right-aligned metadata on `SlotStage`, `SlotChannelFeed` (`Away Notice Board`), and `SlotAgentList` cards so long UUID session IDs (such as Claude Code hooks' `claude-<uuid>`) never overflow outside narrow Bento grid columns.
  - Added unit coverage for UTF-8-safe ellipsis truncation (`truncate_ellipsis_handles_long_uuids_and_unicode_cleanly`) and verified narrow 3-column rendering via GPU capture.

## [0.2.9] - 2026-12-07

### Improved
- **Exterior Border-Perch Geometry for `SpatialActor` Overlays**:
  - `SpatialActor` companions (`TopLeft`, `TopCenter`, `TopRight`, `BottomLeft`, `BottomRight`) now perch cleanly **on top of / outside** the target card's glowing `AnchorBox` border (computed from each sprite's actual rendered footprint), with smart edge-flipping near the top of the screen or `builtin:unlock_hud`, so companions and their floating micro-bubbles **never obscure the target card's title or interior content**.
  - Updated `plugins/cat-paw/roamer-overlay.toml` to perch flush on the card border (`offset = [0.0, 0.0]`), and ensured cold-start capture retries warm up `SpatialActor` frames reliably.
- **Idle Auto-Lock Presets & Post-Unlock Grace Timer**:
  - Added instant one-click Idle Auto-Lock preset buttons (**Off / 3m / 5m / 10m / 15m / 30m**) plus a missing-password hint in Control Center → Surfaces → Lock → **LOCK BEHAVIOR**.
  - Tracked `last_unlocked_at` in `VeilDaemon` so unlocking via CLI (`veil unlock`) or Remote Desktop resets the idle countdown instead of re-locking on the next tick.
- **Zero-Admin Windows Installed Apps Registration (`install.ps1`)**:
  - `install.ps1` now registers user-scoped `HKCU\Software\Microsoft\Windows\CurrentVersion\Uninstall\Veil` (with an offline `uninstall.ps1` and `SHChangeNotify` shell refresh) so Veil appears cleanly in Windows Settings → Installed Apps and Start Menu indexing without requiring administrator privileges.

## [0.2.8] - 2026-12-06

### Added
- **Generic Event-Driven & Bus-Directed Spatial Actor Overlay Primitive (`OverlaySpec::SpatialActor`, fixes #5)**:
  - Added `OverlaySpec::SpatialActor` alongside `PointerSprite` and `AnchorHalo` so any third-party or zero-code plugin (puppy, bird, ant, drone, mascot) can animate a full-screen Lock Screen companion **completely independent of OS mouse movement** — with zero hardcoded creature logic in Veil Core or `veil-sdk`.
  - **Three-Tier Priority Steering**:
    1. **Live Bus Director Command (`SpatialActorCommand` on `custom/<actor_namespace>/<actor_key>`)**: any external process plugin, CLI command, or AI Agent can send a single JSON payload (`target_anchor`, `x`/`y`, `align`, `offset`, `pose`, `glow_target`, `bubble`, optional `frame`) while Core interpolates at 60fps on the GPU (zero 60fps IPC spam).
    2. **Declarative Event Rules (`[[rules]]`, max 16, sorted by `priority`)**: zero-code TOML triggers (`agent_failed`, `agent_attention`, `agent_done`, `channel:<ns>`, `channel:<ns>/<key>`) with comma-separated fallback `target_anchor` lists and floating micro-bubbles.
    3. **Autonomous Idle Patrol (`idle_wander = true`)**: gently wanders across non-reserved live `AnchorBox` cards with fading trail stamps.
  - **Zero-Mouse Capture Support**: `SpatialActor` steps on both real Lock windows and Safe Lock Preview windows (including cold-start capture warmup in `veil capture lock`), so automated recordings & captures render the actor, approach footprints, tap ripples, glowing target border, and bubble with zero human mouse input.
  - **Unchanged Security Posture**: Requires only `layout.provide`; inherits all `1..=64` sprite bounds, `<= 256px` drawn extent, `<= 4` active overlays, and strict `builtin:unlock_hud` reserved-zone exclusion.
- **Complete Official Zero-Code Showcase (`plugins/cat-paw/`)**:
  - Added `cat-paw:roamer` (`roamer-overlay.toml`) alongside `cat-paw:cursor` (`cursor-overlay.toml`) demonstrating idle/move/tap frames, 9×9 paw-print trails, 5 declarative event rules (`agent_failed`, `agent_attention`, `channel:notice/owner`, `channel:notice`, `agent_done`), autonomous idle patrol, and live Bus director steering on `custom/cat-paw/actor`.
  - Updated `integrations/skills/veil/SKILL.md`, `GET /api/v1/guide`, `plugins/cat-paw/README.md`, and `README.md`.

## [0.2.7] - 2026-12-06

### Added
- **Spatial Lock Screen Overlay Ecosystem (`[[overlays]]`)**:
  - Plugins with `layout.provide` permission can now declare full-screen transparent Lock Screen overlays orthogonal to `[[layouts]]` and `[[modules]]`, rendered on the GPU inside Veil's `WDA_EXCLUDEFROMCAPTURE` Lock surface — **100% invisible to Remote Desktop (RDP/Parsec/RustDesk/ToDesk) and Computer-Use Agents**, without hiding or modifying the OS hardware cursor.
  - Supports `OverlaySpec::PointerSprite` (60fps pointer companion sprite, click-press animation, click ripples, fading trail stamps, hovered-card reactive border glow, and live dynamic sprite override via Bus channel) and `OverlaySpec::AnchorHalo` (pulsing border highlights on specific or hovered anchors).
  - Strictly user-arbitrated (`surfaces.lock_overlays`, Control Center → Surfaces → Lock → **SPATIAL LOCK OVERLAYS**, and `veil overlay list|enable|disable`) and strictly excluded from the reserved `builtin:unlock_hud` safe zone.
- **Open Live Card & Module Spatial Geometry (`AnchorBox` & `geometry`)**:
  - Transparent Iced `AnchorBox` wrapper captures exact rendered `(x, y, width, height)` bounding boxes across Lock, HUD, and Desktop surfaces (`builtin:agents`, `builtin:widgets`, `builtin:logs`, `builtin:stage`, `builtin:clock`, `builtin:unlock_hud`, plugin modules, titled cards `card:<slug>`, and explicit `LayoutNode::Anchor`).
  - Exposed via zero-lag in-memory feed to `OverlayCanvasProgram`, plus delta-only Bus channel `custom/veil/geometry:<surface>:<monitor>`, `veil geometry [--json]`, and `GET /api/v1/geometry` (alongside `GET /api/v1/overlays`).
  - Emits privacy-preserving, debounced (`>= 80ms`) semantic hover change events onto `custom/veil/hover:lock:<monitor>` (`anchor_id`, `anchor_kind`, `pressed` — never raw mouse coordinates) so external process plugins can react to hovered cards.
- **Official Zero-Code `plugins/cat-paw/` Plugin**:
  - Pure TOML plugin (`cat-paw:cursor`) featuring a 16×16 cream & sakura-pink pixel-art cat paw (idle + pressed squish frames), 9×9 fading pink paw-print trails, click ripples, interactive hovered-card `#FF8FAB` border glow, and live sprite override via `custom/cat-paw/sprite`.

### Security & Guardrails
- **Strict Static Asset Namespace Ownership**: Static `[[layouts]]`, `[[modules]]`, and `[[overlays]]` declarations in `plugin.toml` now enforce ownership (`<plugin_id>:*` or bare local ID only) and reject `builtin:*`, `veil:*`, or foreign plugin namespaces.
- **Kernel-Only Protected Channels & Safe Zones**: Plugins and HTTP clients are blocked (`403 Forbidden`) from writing/removing `custom/veil/*` and `custom/notice/owner`, and plugin-authored `LayoutNode::Anchor` nodes cannot claim `kind = "reserved"` or `id = "builtin:unlock_hud"`.
- **Overlay Resource Bounds**: Enforced `1..=64 × 1..=64` sprite dimensions, `0.5..=8.0` scale clamping (max `256px` drawn extent), `1.0..=8.0` halo thickness, `<= 5000ms` trail TTL, and at most 4 simultaneous active overlays per surface.

## [0.2.6] - 2026-12-06

### Added
- **Platform-Level Active Display Wake Primitive (fixes #4)**:
  - Works across **all display types** (LCD / IPS / Mini-LED / OLED): clears Veil's `#000000` Screen Care software blackout veil AND signals Windows (`SetThreadExecutionState(ES_DISPLAY_REQUIRED)`) to wake hardware-sleeping monitors when `keep_awake_display = false` — strictly display-only (never unlocks or injects fake input).
  - **CLI**: `veil display wake [--duration <secs>] [--reason "..."]` (with `veil screen wake` alias). Resets the Screen Care blackout timer by default, or lights the screen for a specific `--duration` (`5..=3600`s).
  - **Dedicated `display.wake` Plugin Permission & Kernel Rate-Limiting**: Added `PluginPermission::DisplayWake` (`display.wake`, never bundled into `bus.publish`). Plugin & HTTP wake calls are capped to `5..=300`s (default `pulse_duration_secs.max(60)`, never resetting `blackout_after_mins`) and enforce a 60-second kernel cooldown (`429 Too Many Requests` / `rate_limited`).
  - **HTTP Gateway**: Added `POST /api/v1/display/wake` (and `/api/v1/screen/wake` alias) to `http-gateway` (with `permissions = ["bus.publish", "display.wake"]`), returning `200 OK`, `403 Forbidden`, or `429 Too Many Requests`.
  - **SDK**: Added `VeilPluginClient::wake_display(duration_secs, reason, timeout)` in `veil-sdk`.
- **Auto-Wake on Owner Notice (`display.wake_on_owner_notice = true`)**:
  - Publishing to `custom/notice/owner` (via Control Center GUI, CLI, or HTTP) now wakes the lock screen & OS display automatically by default (with a 15s light debounce) so passing colleagues immediately see away notices.
  - Added the **`Auto-Wake on Owner Notice`** toggle to Control Center → Screen Care and generalized Screen Care wording for all monitors (keeping `OLED Pixel Shift` specifically labeled for OLED).

## [0.2.5] - 2026-12-06

### Fixed
- **Synchronous Fresh GPU Captures & Zero Off-by-One Shift (fixes #3)**:
  - `IpcRequest::CaptureSurface` now awaits exact GPU capture completion synchronously (via `StateHub` capture waiters) and returns `IpcResponse::CaptureResult { path, width, height, rendered_at, copied_to_clipboard }`, eliminating `Pictures/Veil` directory-polling guesses and consecutive-capture off-by-one shifts.
  - Forces fresh clock, TTL expiry, and Bus snapshot refresh before rendering the capture frame, avoids mutating text glyphs in the same update turn as `window::screenshot`, writes PNGs atomically (`.tmp` → rename) with millisecond + monotonic sequence filenames, and immediately reports errors (e.g. disabled HUD/Desktop) instead of timing out.
- **Debounced Config Reloads & Clean Activity Log**: Added a 250ms trailing debounce in `watcher.rs` to coalesce Windows `ReadDirectoryChangesW` multi-event bursts, coalesced duplicate reload log entries within 600ms, and stopped logging redundant `Keep-Awake` entries when `keep_awake_always` did not change.
- **Finite TTLs for Demo Data**: `veil demo` and GUI `Load Demo Data` now assign a uniform 5-minute (`300s`) TTL to all demo agents and widgets so demo residue never persists indefinitely.

### Added
- **Module Discoverability & Non-Silent Config Validation**: Added `veil module list [--json]`, `GET /api/v1/modules`, and non-fatal `config.toml` validation warnings when unknown module IDs appear in `lock_modules`, `lock_secondary_modules`, `lock_monitors`, `hud_modules`, or `desktop_modules`.
- **Schema-Validated `veil config set <section.key> <value>`**: Validates section, key name, value type, and enum variants against `VeilConfig` before saving and triggers live daemon hot-reload.
- **Agent & Demo Cleanup Ergonomics**: Added `veil demo --clear`, `veil agent clear --all` (keeping completed-only as the safe default with explicit `--help` docs), `--no-clipboard` for `veil capture`, and GUI `controls` summaries in `veil plugin list`.
- **Expanded Agent Playbook, `/api/v1/guide`, and Offline Install Docs**: Documented exact `bento_grid` module packing rules (2/3/4/5/6+ modules + ASCII diagram), exact `/api/v1/snapshot` & `/api/v1/status` JSON response envelopes, standalone preset vs modular `*_modules` rules, the existing `away-notice` Control Center GUI form for `custom/notice/owner`, and `install.ps1 -ZipPath` offline installs in `README.md`.

## [0.2.4] - 2026-12-06

### Fixed
- **Reconcile `launch_at_startup` Autostart on Boot & Config Reload (fixes #2)**: `VeilDaemon::boot()` and `VeilDaemon::reload_config()` (triggered by `veil config reload`, Tray "Reload Config", and the live `config.toml` watcher) now reconcile Windows logon autostart (`HKCU\Software\Microsoft\Windows\CurrentVersion\Run\Veil` → `"<veil.exe>" daemon --minimized`) against `general.launch_at_startup`, automatically registering, updating moved executable paths, or removing the entry, and surfacing any OS registry error in Activity Log / Control Center notices instead of swallowing it.
- **Native Win32 Registry API for Windows Autostart**: Replaced `reg.exe` subprocess invocation with direct Win32 Registry APIs (`RegCreateKeyExW` / `RegOpenKeyExW` / `RegSetValueExW` / `RegQueryValueExW` / `RegDeleteValueW`) for zero-spawn, Unicode-safe, idempotent Run key reads and writes.
- **Keep-Awake Hub Sync on Reload**: `reload_config()` now also updates `hub.set_keep_awake(...)` so `veil status` immediately reflects changes to `keep_awake_always`.

### Added
- **`veil doctor` Autostart Diagnostics**: `veil doctor` now displays both the configured `launch_at_startup` boolean and the live OS registry registration status (`Launch at login: config=... · OS=...`).

## [0.2.3] - 2026-12-06

### Fixed
- **Control Center Config Sync on Reload & Reopen (fixes #1)**: `VeilDaemon::reload_config()` (triggered by `veil config reload`, Tray "Reload Config", and the live `config.toml` file watcher) and `open_manager_window()` now re-sync all config-backed form fields (`blackout_after_mins`, `pulse_interval_mins`, `pulse_duration_secs`, `headline`, `idle_auto_lock_secs`, and global hotkeys) via `ManagerFormState::sync_from_config(&cfg)`, and hot-reload updated hotkeys — preventing stale defaults from showing in Screen Care or overwriting `config.toml` on Save.
- **Safe Fallbacks on Form Save**: `SaveScreenCare` and `SaveLockBehavior` now fall back to the current effective `self.config` values instead of hardcoded defaults (`5/0/20` or `0`) if an input is temporarily invalid.
- **Clean `veil quit` Exit Synchronization**: `veil quit` now waits until the daemon's IPC pipe closes (up to 3s) before returning, preventing an immediate restart (`veil quit` → `veil.exe`) from racing the single-instance guard against the exiting daemon.

## [0.2.2] - 2026-12-06

### Added — Full AI-Native Open Agent Ecosystem
- **Self-Discoverable `http-gateway` (`GET /api/v1/guide` & `POST /api/v1/stage`)**: Any AI agent or script can query `/api/v1/guide` to discover all HTTP endpoints, all 24 declarative `LayoutNode` primitives, standard Bus namespaces (`stage`, `terminal`, `notice`, `ticker`), plugin authoring manifests (`[[layouts]]`, `[[modules]]`, `[[controls]]`), and CLI commands; `POST /api/v1/stage` provides a zero-boilerplate Live Stage broadcast shortcut (still strictly least-privilege `bus.publish`).
- **Complete AI-Native Veil Skill (`integrations/skills/veil/SKILL.md`)**: Openly teaches every AI agent how to broadcast Live Stage spotlights & dynamic sandboxed JSON cards, author custom zero-code or executable Veil plugins with native GUI `[[controls]]`, and configure N-monitor lock screens, HUD, Desktop boards, themes, and OLED Screen Care.
- **Upgraded All 5 Official Agent Hooks (`claude-code`, `codex-cli`, `cursor`, `gemini-cli`, `opencode`) + `install.mjs`**:
  - Hooks now automatically stream live tool invocations to `custom/terminal/*` (`LIVE AGENT CONSOLE`), publish `WaitingAttention` / `Done` / `Error` spotlights onto `custom/stage/<agent>`, post polite multi-source notes on `custom/notice/<agent>` (never touching `notice/owner`), clean up on `SessionEnd`, and support `/api/v1/channels` & `/api/v1/stage` over WSL2 Interop.
  - `integrations/install.mjs` now auto-installs the full `veil` Skill (`SKILL.md`) into Claude Code, Codex CLI, Cursor, Gemini CLI, OpenCode, and Antigravity (`--agent antigravity`).

## [0.2.1] - 2026-12-05

### Fixed & Improved
- Fixed `veil capture lock --secondary` reusing an already-open Primary Safe Lock Preview window with a stale primary `monitor_name` (which caused Secondary captures to display the Primary layout).
- Filtered structured visual/series payloads (`PixelFrame`, `Sparkline` `values` arrays, Stage `node` objects) out of scalar `SlotChannelView` key-value tables (fixing raw JSON leak of `cpu_history`/`mem_history` in `minimal-hud:lock`), added `.spacing(12)` + `.clip(true)` guard, and switched `system-metrics` history rounding to clean 1-decimal `f64`.
- Tightened vertical rhythm in `plugins/cyber-stage/layouts/lock.toml` so tall Agent-authored dynamic JSON cards never clip pagination indicators on `AUTONOMOUS AGENT FLEET`.
- Added `--file <path>` option to `veil channel publish` so Windows PowerShell scripts can publish complex UTF-8 JSON without shell quote mangling.

## [0.2.0] - 2026-12-05

### Added — Programmable Ambient Live Stage
- **Zero-Scroll Viewport-Aware `BentoGrid` & Automatic Slot Micro-Paging**:
  - Eliminated non-interactive scrollbars across Lock Screen — built-in `compose_lock_document` now uses `LayoutNode::BentoGrid`, automatically adapting column counts & proportions across portrait, 16:9, and ultrawide monitors (folding overflow tail modules into a local Smart-Stack `Carousel`).
  - Built-in dynamic slots (`SlotAgentList`, `SlotWidgetGrid`, `SlotLogStream`, `SlotChannelFeed`) now compute per-viewport page capacities and smoothly auto-page on a timer (`1/N` + `+K cycling` indicators) while keeping `Pinned` and `WaitingAttention` / `Failed` items permanently anchored on top — zero scrollbars and zero lost information across Lock, HUD, and Desktop.
  - `SlotWidgetGrid` automatically upgrades to a crisp 2-column mini-grid on Lock Screen to double visible telemetry density.
- **Cyberpunk GPU Visual & Motion Primitives (Open to All Plugins & Agents)**:
  - **`LayoutNode::Carousel`**: Card-level local Smart-Stack container rotating through child frames on a timer anywhere inside a card or layout (no forced full-screen slides).
  - **`LayoutNode::Sparkline`**: GPU-accelerated glowing neon waveform/area chart (`Canvas`) bound to static data or live numeric channel arrays (`custom/<namespace>/<key>`).
  - **`LayoutNode::Ticker`**: Single-line scrolling cyberpunk marquee bar streaming entries from `custom/<namespace>/*` or templated text with zero vertical overflow.
  - **`LayoutNode::TerminalFeed`**: Recessed dark monospace console stream displaying the latest lines from `custom/<namespace>/*` with colored prefixes and a pulsing cursor.
- **Agent Live Stage (`LayoutNode::SlotStage`, `builtin:stage`, & `veil stage` CLI)**:
  - Background AI Agents (Claude Code, Codex, OpenClaw, scripts, HTTP Gateway clients) can now broadcast live milestone spotlights, waveforms, terminal output, OR sandboxed declarative `LayoutNode` JSON cards directly onto `custom/stage/*` (with TTL auto-expiry, priority sorting, and automatic multi-agent rotation).
  - Built-in security sanitizer strips `SlotUnlockHud`, `ActionButton`, recursive `SlotStage`, and excessive nesting depth so agents can express rich live visuals without ever crossing security boundaries.
  - New CLI commands: `veil stage push`, `veil stage card --file <node.json>`, and `veil stage clear`.
- **Official `plugins/cyber-stage/` Showcase Plugin & Live Waveform Telemetry**:
  - Added zero-code declarative `plugins/cyber-stage/` bundling the **`Cyber Mission Control (Live Stage)`** Lock preset plus 3 composable modules (`Live Telemetry Waveforms`, `Cyber Smart Stack (Carousel)`, `Cyber Event Ticker`) and native Control Center `[[controls]]`.
  - Upgraded `plugins/system-metrics` to publish rolling 24-sample `cpu_history` and `mem_history` series onto `custom/system-metrics` for live host GPU Sparklines out of the box.

## [0.1.5] - 2026-12-05

### Added & Improved
- **Automatic N-Monitor Lock Screen Support (`1..N` Displays) & 100% Symmetric `Modular` / `Standalone Preset` per Display**:
  - Automatically detects all connected physical monitors (`Display 1 · Primary`, `Display 2`, `Display 3`, `Display 4`, …) — or shows `Display 1 · Primary` + `Extra Monitors (Default)` on single-display PCs.
  - Every monitor is now 100% symmetric and supports both **`Modular`** (independent per-monitor module visibility & ordering) and **`Standalone Preset`** (full-screen preset), stored cleanly under `[surfaces.lock_monitors."<monitor_name>"]` with automatic fallback to `lock_secondary_layout` / `lock_secondary_modules` (zero breaking changes to existing configs).
  - Live Safe Lock Preview toolbar now dynamically switches across all detected physical displays (`Display 1..N`), and `Capture Shot` captures the currently selected monitor.
- **Decluttered Surfaces UI (Slim Top Action Strip + 3 Cohesive Cards)**:
  - Reorganized `Surfaces → Lock Screen` into a crisp top-to-bottom hierarchy: **1 slim top action strip** (`Preview <Display>`, `All Screens (N)`, uniform-height `Open Shots`, collapsible `Shot Options` drawer for Share Card / Raw PNG & Watermark, and `Capture Shot`) followed by **3 logical cards**: `DISPLAY CONTENT` → `LOCK BEHAVIOR` → `SCREEN CARE & OLED PROTECTION`.
  - Applied the same compact top action strip to `Floating HUD` and `Desktop Board`, replacing the bulky bottom `CAPTURE & SHARE` card.

## [0.1.4] - 2026-12-05

### Added
- **`veil capture <lock|hud|desktop> [--secondary] [--raw] [--no-watermark] [--out <path>]` CLI Command**: Trigger GPU surface capture directly from scripts or AI agents (works both while unlocked via temporary Safe Lock Preview and while actively locked) and prints the saved PNG path.
- **Generic Declarative Plugin Controls (`[[controls]]`) & Multi-Source `SlotChannelFeed`**:
  - Any plugin can now declare native Control Center input forms (`text`, `number`, `toggle`, optional TTL) in `plugin.toml` bound to `custom/<namespace>/<entry_key>` — zero plugin-specific business logic in the Veil kernel. Includes live active-entry inspection and per-entry / clear-all controls, plus a one-click **`Input →`** shortcut on enabled plugin modules in `Surfaces`.
  - New generic `LayoutNode::SlotChannelFeed` renders multi-source entries under `custom/<namespace>/*` sorted by `pinned` first (large hero print) then newest `updated_at` desc, so human notices and multiple AI Agents never overwrite each other.
  - Upgraded official **`plugins/away-notice/`** (`v0.2.0`) to use both primitives: post/pin/clear your own notice directly from the Veil GUI while multiple Agents independently post notes on their own keys (`custom/notice/claude`, `custom/notice/codex`, etc.).
- **Lock Screen Care & OLED Protection (`Always On` / `Soft Blackout`)**: Pure `#000000` software blackout after configurable physical inactivity (default off; 100% agent-safe — Windows display, DWM, Computer-Use agents, and Remote Desktop stay awake while OLED pixels turn off), instant wake on physical mouse/keyboard touch (ignoring `INJECTED` agent/RDP input), optional **Periodic Pulse** wake schedule, **Auto-Wake on Agent Attention**, **OLED Pixel Shift** (±12px micro-drift every minute), and an opt-in **Allow OS Hardware Display Sleep (CLI Agents Only)** toggle.

### Fixed
- **Unified `Modular` vs `Standalone Preset` Surface Content IA**: Eliminated the confusing overlap between module toggles and whole-surface layouts across Lock, HUD, and Desktop — switching to a Standalone Preset cleanly hides inactive module toggles (and exposes a direct **`Input`** button on presets whose plugin declares controls), while `Modular` mode balances 4+ enabled modules across both Lock Screen columns.
- Replaced the layout-shifting top notice banner in Control Center with an auto-dismissing **floating bottom-right Toast overlay** (`0px` layout jump when toggling settings or saving forms) and fixed Iced `Scrollable` state preservation with permanent `Stack` slots.
- Exempted Veil's Windows Lock window from DWM Aero Peek (`DWMWA_EXCLUDED_FROM_PEEK` + `DWMWA_DISALLOW_PEEK`) so hovering over taskbar thumbnails in a remote session cannot fade or hide the physical lock shield.

## [0.1.3] - 2026-12-05

### Added & Improved
- **Lock-Aware Tray Menu & Remote Desktop Unlock Dialog**: While the physical screen is Ghost-Locked (hidden from screen capture/Remote Desktop via `WDA_EXCLUDEFROMCAPTURE`), the system tray menu and tooltip now dynamically switch to show `[LOCKED] Ghost Mode Active` and `Unlock Veil (Enter Password)...`. Clicking the tray, `Open Control Center (Unlock First)`, or `Quit Veil (Unlock First)` opens a sleek non-topmost **Remote Unlock** password dialog (stays behind the physical `HWND_TOPMOST` lock shield for passersby, while 100% visible & interactive in Remote Desktop) so you immediately see why actions are blocked and can unlock (or unlock & open / unlock & quit) directly from Remote Desktop without walking to the physical PC.

## [0.1.2] - 2026-12-05

### Fixed & Changed
- Removed the redundant **Quit Veil** button from the Control Center sidebar footer so the sidebar stays clean (Quit remains available from the system tray and `veil quit`).

## [0.1.1] - 2026-12-05

### Added
- **Native Surface Capture & Share (`Lock`, `Hud`, `Desktop`)**: One-click GPU framebuffer capture (`iced::window::screenshot`, works even when `WDA_EXCLUDEFROMCAPTURE` is enabled and over RDP) with Raycast-style **Share Card** framing (theme-matched gradient backdrop, soft shadow, rounded frame, optional `VEIL  GITHUB.COM/KERWIN612/VEIL` footer watermark) or **1:1 Raw PNG**, automatic Windows clipboard image copy (`CF_DIB`, `Ctrl+V` ready), and PNG archive under `Pictures\Veil\`.
- **Real-Time Multi-Screen Safe Lock Preview**: Live `Primary` / `Secondary` switcher pills right in the preview toolbar, **`All Screens (N)`** multi-monitor preview launch across all physical monitors, live `Shield Opacity` visualization over a simulated desktop backdrop, instant live `Headline` typing sync, and a clean toolbar-free **`Capture Shot`** button inside the preview window.
- **Official `plugins/away-notice/` Declarative Plugin**: Zero-code large-print Away Notice Board (`away-notice:banner` composable module + `away-notice:lock` full-screen layout) driven live via `custom/notice/*`.
- Generic `{{channel.<namespace>.<key>|<fallback>}}` template default-value syntax (with empty-string collapse) for declarative layouts & modules.
- Dedicated **Quit Veil** button in Control Center sidebar footer.

### Fixed & Changed
- Fixed tray **Quit Veil** reliability: cleanly stops all `PluginHost` child processes, releases Keep-Awake, closes all open windows before `iced::exit()`, and adds a shutdown failsafe for RDP/DX12 teardown; when locked, displays clear lock-screen feedback instead of failing silently.
- Audited and eliminated silent no-op UI actions: trying to lock without a password now automatically opens Control Center on the **Security & Hotkeys** tab with a warning banner; config reload errors, Keep-Awake toggles, input-gate errors, and plugins-folder open errors all surface visible feedback.
- Fixed cross-platform CI (`ubuntu-latest` / `macos-latest` clippy warnings and `windows-latest` Cargo test binary plugin staging).
- Refined README, repo metadata, and docs to focus on core Ghost-Surface & AI Agent value proposition.
- Added [RELEASING.md](RELEASING.md) release SOP, versioning contract, and evolution roadmap.

## [0.1.0] - 2026-12-05

### Core Runtime & Security
- **3 Composable Desktop Surfaces (`Lock`, `Hud`, `Desktop`)** sharing one native GPU (`iced 0.14` + `wgpu`) layout engine, Bus, and theme system.
- **Ghost Overlay Lock Screen (Windows)**: `WDA_EXCLUDEFROMCAPTURE` + `WS_EX_TRANSPARENT | WS_EX_NOACTIVATE` + `WH_KEYBOARD_LL`/`WH_MOUSE_LL` `INJECTED` human-vs-agent input splitting so CLI, GUI, and Computer-Use AI agents keep working uninterrupted behind the veil.
- **Hard Security Guarantees**: Argon2id password unlock, Dual-Process Watchdog (`<1ms` `LockWorkStation()` fallback on kill/crash), `Ctrl+Alt+Del` Secure Desktop escalation, persistent Keep-Awake thread, and kernel-enforced `SlotUnlockHud`.
- **Single-Instance Guard** & Explorer console auto-detach for clean double-click desktop usage.

### Control Center & Surface UX
- Linear/Raycast-inspired dark design system with 3 hot-reloadable built-in themes (`obsidian`, `aurora`, `amber`).
- 6-tab Control Center (`Overview`, 3-sub-tab `Surfaces`, `Appearance`, `Plugins`, `Security & Hotkeys`, `Activity Log`) + RDP-safe Lock Preview.
- **Free Drag & Resize Edit Mode + Pin Lock** for both Floating HUD and Desktop Board with multi-monitor bounds clamping and live glass opacity sliders (`LWA_ALPHA`).
- **Composable Surface Modules**: per-surface module reordering (`↑`/`↓`) and visibility toggles across Lock, HUD, and Desktop — mixing built-in modules (`AI Agents`, `Metrics & Disks`, `Activity Log`) with plugin-provided `[[modules]]`.
- **macOS-Style Floating Hover Scrollbars**, instant hot-reloadable global hotkeys with live Active/Conflict badges, Windows Startup (HKCU Run) toggle, and reversible `Push Demo Data` ↔ `Clear Demo Data`.

### Microkernel Plugin System & `veil-sdk`
- Unified capability-based `PluginHost` (`bus.publish`, `bus.subscribe`, `layout.provide`, `theme.provide`, `session.lock`, `session.keep_awake`) over language-agnostic stdio JSON-RPC.
- **`crates/veil-sdk/`**: Official Rust plugin SDK with bidirectional RPC, event stream, `ui_action` callbacks, and `PixelGrid` GPU canvas builder.
- Generic `LayoutNode::PixelCanvas`, `LayoutNode::ActionButton`, `LayoutNode::Scroll`, and `Text.monospace`.
- 5 Official Bundled Plugins (isolated out-of-process / declarative):
  - `plugins/http-gateway/` — Least-privilege loopback HTTP/1.1 telemetry bridge (`127.0.0.1:17420`, `bus.publish` only)
  - `plugins/agent-radar/` — Passive AI coding agent & Ollama discovery built on `veil-sdk` with automatic yielding to push integrations
  - `plugins/system-metrics/` — Host CPU, Memory, and per-volume Disk space monitoring
  - `plugins/busy-coder/` — 8 FPS GPU pixel-art programmer/hacker pet reacting to real AI Agents and clicks
  - `plugins/minimal-hud/` — Zero-code declarative TOML layout plugin

### Agent-Side Integrations (`integrations/`)
- Official push-based hooks/plugins for **Claude Code**, **Gemini CLI**, **Cursor**, **OpenCode**, and **Codex CLI** streaming live tool execution, permission prompts (`WaitingAttention`), and turn completions (`Done`) directly to Veil's loopback HTTP API.
- One-line **Agent Self-Install Prompts** (`integrations/INSTALL_PROMPTS.md`) allowing coding agents to download Veil and wire their own official integration automatically.
