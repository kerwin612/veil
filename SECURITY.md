# Security Policy & Threat Model

Transparency is critical for any lock screen tool. Veil is intentionally designed as a **user-mode privacy & anti-tamper overlay with OS-level hard-lock escalation**, NOT a replacement for Windows BitLocker or kernel-level Winlogon authentication.

## What Veil Protects Against

1. **Shoulder surfing & casual workstation access** when stepping away from your desk while AI agents continue running.
2. **Accidental or casual physical input** — low-level keyboard and mouse hooks block physical mouse clicks and system escape shortcuts (`Alt+Tab`, `Win`, `Alt+F4`, `Ctrl+Esc`).
3. **Process termination / Task Manager bypass** — while locked, Veil arms a **dual-process Watchdog** connected over an anonymous pipe. Killing either process via Task Manager (`TerminateProcess`) or crashing triggers an OS-level `LockWorkStation()` (`Win + L`) in `< 1 ms`.
4. **`Ctrl+Alt+Del` escalation (enabled by default)** — Windows does not allow user-mode apps to block `Ctrl+Alt+Del`. Instead, Veil detects the switch to the `Winlogon` Secure Desktop (`OpenInputDesktop`) and immediately escalates to a true OS lock (`LockWorkStation()`). This also serves as an emergency escape hatch if you ever forget your Veil password (unlock with Windows Hello / Windows PIN).
5. **Password brute-force** — passwords are stored strictly as **Argon2id** salted hashes (`config.toml`), protected by exponential cooldown backoff and automatic OS hard-lock escalation after `max_failed_attempts_before_hard_lock` failures (default: 5).
6. **Plugin isolation & hard security red lines** — plugins run out-of-process (or as declarative data) with explicit least-privilege permissions in `plugin.toml`. Veil's `authorize_plugin_request` gate unconditionally blocks ALL plugins from unlocking, accessing raw physical keystrokes, reading password plaintext, disarming the Watchdog, shutting down Veil, or hijacking active layouts without explicit user selection. If a third-party Lock layout omits `SlotUnlockHud`, the kernel automatically injects a safety unlock bar.

## Known Limitations (By Design on Windows User-Mode)

- **Ghost Mode & Elevated Windows / System Flyouts**: If a background Computer-Use agent opens an elevated (Admin) window while Veil runs non-elevated, or triggers the Windows 11 Start Menu / UAC prompt, Windows renders higher Z-order bands above standard `HWND_TOPMOST` windows. Run Veil elevated if your agents control elevated apps.
- **Hardware Mouse Cursor**: In Ghost Mode, when a Computer-Use agent moves the cursor, the hardware pointer arrow remains visible above the overlay (though underlying screen contents remain hidden).
- **Local Telemetry Auth**: By default, the loopback HTTP API (`127.0.0.1:17420`) and Named Pipe accept reports from local processes in the same user session. Set `ipc.auth_token` in `config.toml` if you want Bearer token authentication on local telemetry calls.
- **Physical Machine Attacks**: For untrusted physical environments (e.g., leaving a laptop unattended in public), always use native OS locking (`Win + L`) + full-disk encryption.
