//! Windows implementation of `PlatformBackend` featuring Ghost Overlay,
//! `INJECTED` human-vs-agent input splitting, persistent Keep-Awake thread,
//! multi-monitor enumeration, and Secure Desktop (`Ctrl+Alt+Del`) detection.

use crate::traits::{
    AppWindowTheme, DesktopSessionKind, InputGateGuard, MonitorRect, PhysicalKeyEvent,
    PlatformBackend, PlatformError, SessionMonitorGuard, SurfaceWindowPolicy,
    format_launch_at_startup_command,
};
use raw_window_handle::RawWindowHandle;
use std::cell::Cell;
use std::ffi::c_void;
use std::mem::{size_of, zeroed};
use std::path::Path;
use std::process::Command;
use std::sync::atomic::{AtomicBool, AtomicIsize, AtomicU8, AtomicU32, AtomicU64, Ordering};
use std::sync::{Arc, Mutex, OnceLock};
use std::thread::{self, JoinHandle};
use std::time::Duration;
use tokio::sync::mpsc;
use tracing::{debug, info, warn};
use veil_protocol::{LockMode, PanelZOrder, PlatformCapabilitiesDto, SurfaceKind};
use windows_sys::Win32::Foundation::{
    CloseHandle, ERROR_ACCESS_DENIED, ERROR_FILE_NOT_FOUND, ERROR_SUCCESS, GetLastError,
    GlobalFree, HANDLE, HWND, LPARAM, LRESULT, POINT, RECT, TRUE, WPARAM,
};
use windows_sys::Win32::Graphics::Dwm::{
    DWMWA_BORDER_COLOR, DWMWA_CAPTION_COLOR, DWMWA_DISALLOW_PEEK, DWMWA_EXCLUDED_FROM_PEEK,
    DWMWA_TEXT_COLOR, DWMWA_USE_IMMERSIVE_DARK_MODE, DWMWA_WINDOW_CORNER_PREFERENCE,
    DWMWCP_DONOTROUND, DWMWCP_ROUND, DwmSetWindowAttribute,
};
use windows_sys::Win32::Graphics::Gdi::{
    BI_RGB, BITMAPINFOHEADER, BitBlt, CreateCompatibleBitmap, CreateCompatibleDC, DeleteDC,
    DeleteObject, EnumDisplayMonitors, GetDC, GetMonitorInfoW, GetPixel, HDC, HMONITOR,
    MONITORINFOEXW, ReleaseDC, SRCCOPY, SelectObject,
};
use windows_sys::Win32::Security::{
    GetSidSubAuthority, GetSidSubAuthorityCount, GetTokenInformation, TOKEN_MANDATORY_LABEL,
    TOKEN_QUERY, TokenIntegrityLevel, TokenUIAccess,
};
use windows_sys::Win32::System::DataExchange::{
    CloseClipboard, EmptyClipboard, OpenClipboard, SetClipboardData,
};
use windows_sys::Win32::System::Memory::{GMEM_MOVEABLE, GlobalAlloc, GlobalLock, GlobalUnlock};
use windows_sys::Win32::System::Power::{
    ES_CONTINUOUS, ES_DISPLAY_REQUIRED, ES_SYSTEM_REQUIRED, SetThreadExecutionState,
};
use windows_sys::Win32::System::Registry::{
    HKEY, HKEY_CURRENT_USER, KEY_QUERY_VALUE, KEY_SET_VALUE, REG_OPTION_NON_VOLATILE, REG_SZ,
    RegCloseKey, RegCreateKeyExW, RegDeleteValueW, RegOpenKeyExW, RegQueryValueExW, RegSetValueExW,
};
use windows_sys::Win32::System::RemoteDesktop::{
    NOTIFY_FOR_THIS_SESSION, WTS_CURRENT_SERVER_HANDLE, WTS_CURRENT_SESSION,
    WTS_PROTOCOL_TYPE_CONSOLE, WTSClientProtocolType, WTSConnectState, WTSDisconnected,
    WTSFreeMemory, WTSQuerySessionInformationW, WTSRegisterSessionNotification,
    WTSUnRegisterSessionNotification,
};
use windows_sys::Win32::System::Shutdown::LockWorkStation;
use windows_sys::Win32::System::StationsAndDesktops::{CloseDesktop, OpenInputDesktop};
const DESKTOP_READOBJECTS: u32 = 0x0001;
use windows_sys::Win32::System::SystemInformation::GetTickCount64;
use windows_sys::Win32::System::Threading::{
    AttachThreadInput, GetCurrentProcessId, GetCurrentThreadId, OpenProcess, OpenProcessToken,
    PROCESS_QUERY_LIMITED_INFORMATION,
};
use windows_sys::Win32::UI::Accessibility::{HWINEVENTHOOK, SetWinEventHook, UnhookWinEvent};
use windows_sys::Win32::UI::HiDpi::{GetDpiForMonitor, GetDpiForWindow, MDT_EFFECTIVE_DPI};
use windows_sys::Win32::UI::Input::KeyboardAndMouse::{
    GetAsyncKeyState, GetKeyState, GetKeyboardLayout, GetLastInputInfo, INPUT, INPUT_0,
    INPUT_KEYBOARD, KEYBDINPUT, KEYEVENTF_EXTENDEDKEY, KEYEVENTF_KEYUP, LASTINPUTINFO,
    MAPVK_VK_TO_VSC, MOD_ALT, MOD_CONTROL, MOD_NOREPEAT, MOD_SHIFT, MapVirtualKeyW, RegisterHotKey,
    SendInput, SetFocus, ToUnicodeEx, UnregisterHotKey, VK_ADD, VK_BACK, VK_CAPITAL, VK_CONTROL,
    VK_DECIMAL, VK_DIVIDE, VK_ESCAPE, VK_F4, VK_LBUTTON, VK_LCONTROL, VK_LMENU, VK_LSHIFT, VK_LWIN,
    VK_MBUTTON, VK_MENU, VK_MULTIPLY, VK_NUMLOCK, VK_NUMPAD0, VK_NUMPAD9, VK_OEM_1, VK_OEM_2,
    VK_OEM_3, VK_OEM_4, VK_OEM_5, VK_OEM_6, VK_OEM_7, VK_OEM_102, VK_OEM_COMMA, VK_OEM_MINUS,
    VK_OEM_PERIOD, VK_OEM_PLUS, VK_RBUTTON, VK_RCONTROL, VK_RETURN, VK_RMENU, VK_RSHIFT, VK_RWIN,
    VK_SHIFT, VK_SPACE, VK_SUBTRACT, VK_TAB, VK_XBUTTON1, VK_XBUTTON2,
};
use windows_sys::Win32::UI::WindowsAndMessaging::{
    AllowSetForegroundWindow, BringWindowToTop, CallNextHookEx, CreateWindowExW, DefWindowProcW,
    DestroyWindow, DispatchMessageW, EVENT_SYSTEM_FOREGROUND, GW_HWNDPREV, GWL_EXSTYLE, GWL_STYLE,
    GetCursorPos, GetForegroundWindow, GetMessageW, GetShellWindow, GetSystemMetrics, GetWindow,
    GetWindowLongPtrW, GetWindowRect, GetWindowThreadProcessId, HHOOK, HWND_BOTTOM, HWND_NOTOPMOST,
    HWND_TOP, HWND_TOPMOST, IsHungAppWindow, IsWindow, IsWindowVisible, KBDLLHOOKSTRUCT, KillTimer,
    LLKHF_INJECTED, LLKHF_LOWER_IL_INJECTED, LWA_ALPHA, MSG, MSLLHOOKSTRUCT, PM_NOREMOVE,
    PeekMessageW, PostThreadMessageW, RegisterClassW, SM_REMOTESESSION, SW_SHOWNOACTIVATE,
    SWP_FRAMECHANGED, SWP_NOACTIVATE, SWP_NOMOVE, SWP_NOSIZE, SWP_NOZORDER, SWP_SHOWWINDOW,
    SetForegroundWindow, SetLayeredWindowAttributes, SetTimer, SetWindowDisplayAffinity,
    SetWindowLongPtrW, SetWindowPos, SetWindowsHookExW, ShowWindow, TranslateMessage,
    UnhookWindowsHookEx, WDA_EXCLUDEFROMCAPTURE, WDA_NONE, WH_KEYBOARD_LL, WH_MOUSE_LL,
    WINEVENT_OUTOFCONTEXT, WM_APP, WM_HOTKEY, WM_KEYDOWN, WM_KEYUP, WM_QUIT, WM_SYSKEYDOWN,
    WM_SYSKEYUP, WM_TIMER, WM_WTSSESSION_CHANGE, WNDCLASSW, WS_EX_APPWINDOW, WS_EX_LAYERED,
    WS_EX_NOACTIVATE, WS_EX_NOREDIRECTIONBITMAP, WS_EX_TOOLWINDOW, WS_EX_TOPMOST,
    WS_EX_TRANSPARENT, WS_POPUP, WS_THICKFRAME, WTS_CONSOLE_CONNECT, WTS_CONSOLE_DISCONNECT,
    WTS_REMOTE_CONNECT, WTS_REMOTE_DISCONNECT, WTS_SESSION_LOCK, WTS_SESSION_UNLOCK,
};

const MONITORINFOF_PRIMARY_FLAG: u32 = 1;
const LLMHF_INJECTED_FLAG: u32 = 0x0000_0001;
const LLMHF_LOWER_IL_INJECTED_FLAG: u32 = 0x0000_0002;
/// `ToUnicodeEx` flag (Win10 1607+): do not alter keyboard dead-key state.
const TO_UNICODE_NO_STATE_CHANGE: u32 = 0x0000_0004;
const ERROR_CLASS_ALREADY_EXISTS_CODE: u32 = 1410;
const WTS_DOWN_STATE: i32 = 8;
const WTS_RESET_STATE: i32 = 7;
/// Thread message posted to `veil-input-gate` when foreground window ownership changes
/// (`wParam == 0`) or passive starvation recovery detects bypassed OS input (`wParam == 1`),
/// reclaiming the head of Windows' LIFO `WH_KEYBOARD_LL` / `WH_MOUSE_LL` hook chain ahead of
/// any competing low-level hook (`mstsc.exe`, VMware, VirtualBox, Parsec, games, remappers, etc.).
const WM_APP_REHOOK_INPUT_GATE: u32 = WM_APP + 1;
/// One-shot post-lock settle delay (ms) covering focus handoff right after Control Center closes.
const INPUT_GATE_SETTLE_REHOOK_MS: u32 = 200;
/// Late one-shot post-surface hook-head settle (ms) after Lock HWNDs finish GPU init, ensuring
/// Veil's `WH_KEYBOARD_LL` lands above third-party IMEs (e.g. WeChat IME `WeType`) that install or
/// refresh hooks asynchronously via `ctfmon.exe` ALPC notifications (~250-450ms after focus change).
const INPUT_GATE_LATE_SURFACE_SETTLE_MS: u32 = 550;
/// One-shot follow-up delay (ms) after `EVENT_SYSTEM_FOREGROUND` to beat apps that install their
/// `WH_KEYBOARD_LL` hook asynchronously inside `WM_ACTIVATE` / `WM_SETFOCUS`.
const INPUT_GATE_FOREGROUND_FOLLOWUP_MS: u32 = 120;
const VK_PROCESSKEY_U16: u16 = 0x00E5;
const MAPVK_VSC_TO_VK_EX_MODE: u32 = 3;

#[link(name = "imm32")]
unsafe extern "system" {
    fn ImmDisableIME(id_thread: u32) -> i32;
    fn ImmAssociateContext(hwnd: HWND, himc: isize) -> isize;
    fn ImmGetVirtualKey(hwnd: HWND) -> u32;
    #[cfg(test)]
    fn ImmGetContext(hwnd: HWND) -> isize;
    #[cfg(test)]
    fn ImmReleaseContext(hwnd: HWND, himc: isize) -> i32;
}
/// Minimum interval (ms) between immediate re-hooks so rapid foreground switching bursts coalesce
/// into leading + trailing re-hooks instead of churning `SetWindowsHookExW`.
const INPUT_GATE_REHOOK_COOLDOWN_MS: u64 = 250;
/// Maximum duration (ms) a pre-lock hotkey modifier (`Ctrl+Alt` from `Ctrl+Alt+L`) may remain
/// logically asserted inside Veil without fresh `WM_KEYDOWN` events before auto-clearing.
const PRE_HELD_MODIFIER_STALE_MS: u64 = 2_500;
/// Default Windows Medium Integrity Level RID (`SECURITY_MANDATORY_MEDIUM_RID`).
const SECURITY_MANDATORY_MEDIUM_RID_FALLBACK: u32 = 0x2000;

const MOD_LSHIFT: u8 = 1 << 0;
const MOD_RSHIFT: u8 = 1 << 1;
const MOD_LCTRL: u8 = 1 << 2;
const MOD_RCTRL: u8 = 1 << 3;
const MOD_LALT: u8 = 1 << 4;
const MOD_RALT: u8 = 1 << 5;
const MOD_LWIN: u8 = 1 << 6;
const MOD_RWIN: u8 = 1 << 7;
const MOD_SHIFT_ANY: u8 = MOD_LSHIFT | MOD_RSHIFT;
const MOD_CTRL_ANY: u8 = MOD_LCTRL | MOD_RCTRL;
const MOD_ALT_ANY: u8 = MOD_LALT | MOD_RALT;

static INPUT_GATE_TID: AtomicU32 = AtomicU32::new(0);
static INPUT_GATE_REHOOK_PENDING: AtomicBool = AtomicBool::new(false);
static INPUT_GATE_LAST_HOOK_TICK: AtomicU32 = AtomicU32::new(0);
static INPUT_GATE_REHOOK_COUNT: AtomicU64 = AtomicU64::new(0);
static INPUT_GATE_FOCUS_SINK_HWND: AtomicIsize = AtomicIsize::new(0);
static TRAY_FOCUS_ANCHOR_HWND: AtomicIsize = AtomicIsize::new(0);
static INPUT_GATE_UIPI_SHIELD_ACTIVE: AtomicBool = AtomicBool::new(false);
static LAST_INJECTED_PASS_TICK_MS: AtomicU64 = AtomicU64::new(0);

const KERNEL_BRIDGE_HOTKEY_BASE_ID: i32 = 0x5600;

fn session_tx_slot() -> &'static Mutex<Option<mpsc::UnboundedSender<DesktopSessionKind>>> {
    static SLOT: OnceLock<Mutex<Option<mpsc::UnboundedSender<DesktopSessionKind>>>> =
        OnceLock::new();
    SLOT.get_or_init(|| Mutex::new(None))
}

/// Pure classifier translating Win32 WTS session queries and `SM_REMOTESESSION` into a
/// platform-independent `DesktopSessionKind`.
fn classify_windows_session(
    connect_state: Option<i32>,
    protocol_type: Option<u16>,
    sm_remote: bool,
) -> DesktopSessionKind {
    if matches!(
        connect_state,
        Some(s) if s == WTSDisconnected || s == WTS_DOWN_STATE || s == WTS_RESET_STATE
    ) {
        return DesktopSessionKind::Disconnected;
    }
    if protocol_type.is_some_and(|p| u32::from(p) != WTS_PROTOCOL_TYPE_CONSOLE) || sm_remote {
        return DesktopSessionKind::RemoteDesktop;
    }
    DesktopSessionKind::Console
}

fn query_current_windows_session() -> DesktopSessionKind {
    let connect_state = unsafe {
        let mut buf: *mut u16 = std::ptr::null_mut();
        let mut bytes: u32 = 0;
        let ok = WTSQuerySessionInformationW(
            WTS_CURRENT_SERVER_HANDLE,
            WTS_CURRENT_SESSION,
            WTSConnectState,
            &mut buf,
            &mut bytes,
        );
        let val = if ok != 0 && !buf.is_null() && bytes as usize >= size_of::<i32>() {
            Some(*(buf as *const i32))
        } else {
            None
        };
        if !buf.is_null() {
            WTSFreeMemory(buf as *mut c_void);
        }
        val
    };

    let protocol_type = unsafe {
        let mut buf: *mut u16 = std::ptr::null_mut();
        let mut bytes: u32 = 0;
        let ok = WTSQuerySessionInformationW(
            WTS_CURRENT_SERVER_HANDLE,
            WTS_CURRENT_SESSION,
            WTSClientProtocolType,
            &mut buf,
            &mut bytes,
        );
        let val = if ok != 0 && !buf.is_null() && bytes as usize >= size_of::<u16>() {
            Some(*buf)
        } else {
            None
        };
        if !buf.is_null() {
            WTSFreeMemory(buf as *mut c_void);
        }
        val
    };

    let sm_remote = unsafe { GetSystemMetrics(SM_REMOTESESSION) != 0 };
    classify_windows_session(connect_state, protocol_type, sm_remote)
}

unsafe extern "system" fn session_listener_wnd_proc(
    hwnd: HWND,
    msg: u32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> LRESULT {
    if msg == WM_WTSSESSION_CHANGE {
        let event = wparam as u32;
        if matches!(
            event,
            WTS_CONSOLE_CONNECT
                | WTS_CONSOLE_DISCONNECT
                | WTS_REMOTE_CONNECT
                | WTS_REMOTE_DISCONNECT
                | WTS_SESSION_LOCK
                | WTS_SESSION_UNLOCK
        ) {
            let kind = query_current_windows_session();
            debug!(event, ?kind, "received WM_WTSSESSION_CHANGE");
            if let Ok(guard) = session_tx_slot().lock()
                && let Some(tx) = guard.as_ref()
            {
                let _ = tx.send(kind);
            }
        }
    }
    unsafe { DefWindowProcW(hwnd, msg, wparam, lparam) }
}

struct WindowsSessionMonitorGuard {
    thread_id: u32,
    join: Mutex<Option<JoinHandle<()>>>,
}

impl SessionMonitorGuard for WindowsSessionMonitorGuard {}

impl Drop for WindowsSessionMonitorGuard {
    fn drop(&mut self) {
        if let Ok(mut guard) = session_tx_slot().lock() {
            *guard = None;
        }
        unsafe {
            PostThreadMessageW(self.thread_id, WM_QUIT, 0, 0);
        }
        if let Ok(mut guard) = self.join.lock()
            && let Some(handle) = guard.take()
        {
            let _ = handle.join();
        }
    }
}

// ---- Global hook state (Win32 LL hooks require extern "system" callbacks) ----

fn modifier_bit_for_vk(vk: u16) -> u8 {
    match vk {
        VK_LSHIFT => MOD_LSHIFT,
        VK_RSHIFT => MOD_RSHIFT,
        VK_SHIFT => MOD_SHIFT_ANY,
        VK_LCONTROL => MOD_LCTRL,
        VK_RCONTROL => MOD_RCTRL,
        VK_CONTROL => MOD_CTRL_ANY,
        VK_LMENU => MOD_LALT,
        VK_RMENU => MOD_RALT,
        VK_MENU => MOD_ALT_ANY,
        VK_LWIN => MOD_LWIN,
        VK_RWIN => MOD_RWIN,
        _ => 0,
    }
}

fn live_async_modifier_mask() -> u8 {
    let mut mask = 0u8;
    for (vk, bit) in [
        (VK_LSHIFT, MOD_LSHIFT),
        (VK_RSHIFT, MOD_RSHIFT),
        (VK_LCONTROL, MOD_LCTRL),
        (VK_RCONTROL, MOD_RCTRL),
        (VK_LMENU, MOD_LALT),
        (VK_RMENU, MOD_RALT),
        (VK_LWIN, MOD_LWIN),
        (VK_RWIN, MOD_RWIN),
    ] {
        if unsafe { (GetAsyncKeyState(vk as i32) as u16 & 0x8000) != 0 } {
            mask |= bit;
        }
    }
    mask
}

/// Pure self-healing modifier reconciler preventing stuck `Ctrl`/`Alt` from poisoning password
/// entry:
/// 1. Any modifier bit originating *before* lock (`pre_held_mod_mask`) whose OS async key state
///    (`live_async_mask`) is already `0` was released in `win32k` — clear immediately (`0ms`).
/// 2. Any pre-held modifier bit still remaining after `PRE_HELD_MODIFIER_STALE_MS` without fresh
///    `WM_KEYDOWN` events (e.g. `WM_KEYUP` lost across UIPI / Secure Desktop) is cleared so
///    typing works immediately (while post-lock held `Shift` on non-repeating keyboards stays
///    intact!).
fn reconcile_modifier_mask(
    stored_mask: u8,
    last_mod_down_ms: u64,
    now_ms: u64,
    live_async_mask: u8,
    pre_held_mod_mask: u8,
) -> u8 {
    let released_in_os = pre_held_mod_mask & !live_async_mask;
    let mut mask = stored_mask & !released_in_os;
    if (mask & pre_held_mod_mask) != 0
        && now_ms.saturating_sub(last_mod_down_ms) >= PRE_HELD_MODIFIER_STALE_MS
    {
        mask &= !pre_held_mod_mask;
    }
    mask
}

struct ActiveHookContext {
    mode: LockMode,
    tx: mpsc::UnboundedSender<PhysicalKeyEvent>,
    modifier_mask: AtomicU8,
    last_modifier_down_ms: AtomicU64,
    /// Keys physically held down at the instant `WH_KEYBOARD_LL` installed (e.g. `Ctrl + Alt + L`).
    /// Passing their single matching `WM_KEYUP` / `WM_SYSKEYUP` through `CallNextHookEx` lets
    /// `win32k` clear `gafAsyncKeyState` naturally so modifiers never stick after unlock.
    pre_held_keys: [AtomicBool; 256],
    last_activity_ms: AtomicU64,
    /// Packed `((tick_ms & 0x00FF_FFFF_FFFF_FFFF) << 8) | (vk & 0xFF)` deduplicating across
    /// Veil's 3 input channels (`WH_KEYBOARD_LL`, `WM_HOTKEY` bridge, `VeilInputFocusSink`).
    last_dispatched_vk_ms: AtomicU64,
}

impl ActiveHookContext {
    fn new(mode: LockMode, tx: mpsc::UnboundedSender<PhysicalKeyEvent>) -> Self {
        Self {
            mode,
            tx,
            modifier_mask: AtomicU8::new(0),
            last_modifier_down_ms: AtomicU64::new(0),
            pre_held_keys: std::array::from_fn(|_| AtomicBool::new(false)),
            last_activity_ms: AtomicU64::new(0),
            last_dispatched_vk_ms: AtomicU64::new(0),
        }
    }

    fn record_dispatched_key(&self, vk: u16, now_ms: u64) {
        let packed = ((now_ms & 0x00FF_FFFF_FFFF_FFFF) << 8) | u64::from(vk & 0xFF);
        self.last_dispatched_vk_ms.store(packed, Ordering::Release);
    }

    fn was_just_dispatched(&self, vk: u16, now_ms: u64) -> bool {
        let packed = self.last_dispatched_vk_ms.load(Ordering::Acquire);
        if packed == 0 {
            return false;
        }
        let prev_vk = (packed & 0xFF) as u16;
        let prev_ms = packed >> 8;
        prev_vk == (vk & 0xFF) && now_ms.saturating_sub(prev_ms) < 25
    }

    fn snapshot_pre_held_keys(&self) {
        let now_ms = unsafe { GetTickCount64() };
        let mut init_mods = 0u8;
        for vk in 1u16..256 {
            if matches!(
                vk,
                VK_LBUTTON | VK_RBUTTON | VK_MBUTTON | VK_XBUTTON1 | VK_XBUTTON2
            ) {
                continue;
            }
            let down = unsafe { (GetAsyncKeyState(vk as i32) as u16 & 0x8000) != 0 };
            self.pre_held_keys[vk as usize].store(down, Ordering::Release);
            if down {
                init_mods |= match vk {
                    VK_LSHIFT => MOD_LSHIFT,
                    VK_RSHIFT => MOD_RSHIFT,
                    VK_LCONTROL => MOD_LCTRL,
                    VK_RCONTROL => MOD_RCTRL,
                    VK_LMENU => MOD_LALT,
                    VK_RMENU => MOD_RALT,
                    VK_LWIN => MOD_LWIN,
                    VK_RWIN => MOD_RWIN,
                    _ => 0,
                };
            }
        }
        // Fallback if a driver asserted generic VK_SHIFT/VK_CONTROL/VK_MENU without L/R bit yet.
        for (generic, left, right, lbit, rbit) in [
            (VK_SHIFT, VK_LSHIFT, VK_RSHIFT, MOD_LSHIFT, MOD_RSHIFT),
            (VK_CONTROL, VK_LCONTROL, VK_RCONTROL, MOD_LCTRL, MOD_RCTRL),
            (VK_MENU, VK_LMENU, VK_RMENU, MOD_LALT, MOD_RALT),
        ] {
            if self.pre_held_keys[generic as usize].load(Ordering::Relaxed)
                && !self.pre_held_keys[left as usize].load(Ordering::Relaxed)
                && !self.pre_held_keys[right as usize].load(Ordering::Relaxed)
            {
                self.pre_held_keys[left as usize].store(true, Ordering::Release);
                self.pre_held_keys[right as usize].store(true, Ordering::Release);
                init_mods |= lbit | rbit;
            }
        }
        self.modifier_mask.store(init_mods, Ordering::Release);
        if init_mods != 0 {
            self.last_modifier_down_ms.store(now_ms, Ordering::Release);
        }
    }

    fn pre_held_modifier_mask(&self) -> u8 {
        let mut mask = 0u8;
        for (vk, bit) in [
            (VK_LSHIFT, MOD_LSHIFT),
            (VK_RSHIFT, MOD_RSHIFT),
            (VK_LCONTROL, MOD_LCTRL),
            (VK_RCONTROL, MOD_RCTRL),
            (VK_LMENU, MOD_LALT),
            (VK_RMENU, MOD_RALT),
            (VK_LWIN, MOD_LWIN),
            (VK_RWIN, MOD_RWIN),
        ] {
            if self.pre_held_keys[vk as usize].load(Ordering::Acquire) {
                mask |= bit;
            }
        }
        mask
    }

    fn is_pre_held(&self, vk: u16) -> bool {
        (vk as usize) < 256 && self.pre_held_keys[vk as usize].load(Ordering::Acquire)
    }

    fn take_pre_held_release(&self, vk: u16) -> bool {
        if (vk as usize) >= 256 {
            return false;
        }
        let was_pre_held = self.pre_held_keys[vk as usize].swap(false, Ordering::AcqRel);
        if was_pre_held {
            match vk {
                VK_LSHIFT | VK_RSHIFT
                    if !self.is_pre_held(VK_LSHIFT) && !self.is_pre_held(VK_RSHIFT) =>
                {
                    self.pre_held_keys[VK_SHIFT as usize].store(false, Ordering::Release);
                }
                VK_LCONTROL | VK_RCONTROL
                    if !self.is_pre_held(VK_LCONTROL) && !self.is_pre_held(VK_RCONTROL) =>
                {
                    self.pre_held_keys[VK_CONTROL as usize].store(false, Ordering::Release);
                }
                VK_LMENU | VK_RMENU
                    if !self.is_pre_held(VK_LMENU) && !self.is_pre_held(VK_RMENU) =>
                {
                    self.pre_held_keys[VK_MENU as usize].store(false, Ordering::Release);
                }
                _ => {}
            }
        }
        was_pre_held
    }

    fn update_modifier(&self, vk: u16, is_down: bool, now_ms: u64) {
        let bit = modifier_bit_for_vk(vk);
        if bit == 0 {
            return;
        }
        if is_down {
            // Once we receive a fresh post-lock KEYDOWN on a modifier that isn't pre-held, update timestamp.
            if !self.is_pre_held(vk) {
                self.last_modifier_down_ms.store(now_ms, Ordering::Release);
            }
            self.modifier_mask.fetch_or(bit, Ordering::AcqRel);
        } else {
            self.modifier_mask.fetch_and(!bit, Ordering::AcqRel);
        }
    }

    /// Reconciles internal modifier bits across focus / UIPI / Secure Desktop discontinuities
    /// where an external process or desktop could have consumed a physical `WM_KEYUP`.
    fn on_focus_discontinuity(&self) {
        let live = live_async_modifier_mask();
        let pre = self.pre_held_modifier_mask();
        // Post-lock modifiers swallowed by Veil won't appear in `live`; clear any modifier that
        // is no longer held in OS async state during a focus/rehook boundary.
        let keep = live & pre;
        self.modifier_mask.fetch_and(keep, Ordering::AcqRel);
        for (vk, bit) in [
            (VK_LSHIFT, MOD_LSHIFT),
            (VK_RSHIFT, MOD_RSHIFT),
            (VK_LCONTROL, MOD_LCTRL),
            (VK_RCONTROL, MOD_RCTRL),
            (VK_LMENU, MOD_LALT),
            (VK_RMENU, MOD_RALT),
            (VK_LWIN, MOD_LWIN),
            (VK_RWIN, MOD_RWIN),
        ] {
            if (live & bit) == 0 {
                let _ = self.take_pre_held_release(vk);
            }
        }
    }

    /// Returns `(shift, ctrl, alt, altgr)` after self-healing any stale pre-held modifier bits.
    fn effective_modifiers(&self, now_ms: u64) -> (bool, bool, bool, bool) {
        let stored = self.modifier_mask.load(Ordering::Acquire);
        if stored == 0 {
            return (false, false, false, false);
        }
        let pre = self.pre_held_modifier_mask();
        let mask = if pre != 0 {
            let live = live_async_modifier_mask();
            let last_ms = self.last_modifier_down_ms.load(Ordering::Acquire);
            let next = reconcile_modifier_mask(stored, last_ms, now_ms, live, pre);
            if next != stored {
                self.modifier_mask.store(next, Ordering::Release);
                let cleared = (stored & !next) & pre;
                for (vk, bit) in [
                    (VK_LSHIFT, MOD_LSHIFT),
                    (VK_RSHIFT, MOD_RSHIFT),
                    (VK_LCONTROL, MOD_LCTRL),
                    (VK_RCONTROL, MOD_RCTRL),
                    (VK_LMENU, MOD_LALT),
                    (VK_RMENU, MOD_RALT),
                    (VK_LWIN, MOD_LWIN),
                    (VK_RWIN, MOD_RWIN),
                ] {
                    if (cleared & bit) != 0 && (live & bit) == 0 {
                        let _ = self.take_pre_held_release(vk);
                    }
                }
            }
            next
        } else {
            stored
        };

        let shift = (mask & MOD_SHIFT_ANY) != 0;
        let lctrl = (mask & MOD_LCTRL) != 0;
        let rctrl = (mask & MOD_RCTRL) != 0;
        let lalt = (mask & MOD_LALT) != 0;
        let ralt = (mask & MOD_RALT) != 0;
        let ctrl = lctrl || rctrl;
        let alt = lalt || ralt;
        let altgr = lctrl && ralt && !rctrl && !lalt;
        (shift, ctrl, alt, altgr)
    }

    fn notify_physical_activity(&self) {
        let now = unsafe { GetTickCount64() };
        let prev = self.last_activity_ms.load(Ordering::Relaxed);
        if now.saturating_sub(prev) >= 250
            && self
                .last_activity_ms
                .compare_exchange(prev, now, Ordering::Relaxed, Ordering::Relaxed)
                .is_ok()
        {
            let _ = self.tx.send(PhysicalKeyEvent::PhysicalActivity);
        }
    }
}

fn release_orphaned_pre_held_modifiers(ctx: &ActiveHookContext) {
    for vk in [
        VK_LCONTROL,
        VK_RCONTROL,
        VK_LMENU,
        VK_RMENU,
        VK_LSHIFT,
        VK_RSHIFT,
        VK_LWIN,
        VK_RWIN,
    ] {
        let had_pre_held = ctx.take_pre_held_release(vk);
        let os_still_down = unsafe { (GetAsyncKeyState(vk as i32) as u16 & 0x8000) != 0 };
        if had_pre_held && os_still_down {
            let is_extended = matches!(vk, VK_RCONTROL | VK_RMENU | VK_LWIN | VK_RWIN);
            let flags = KEYEVENTF_KEYUP
                | if is_extended {
                    KEYEVENTF_EXTENDEDKEY
                } else {
                    0
                };
            let scan = unsafe { MapVirtualKeyW(vk as u32, MAPVK_VK_TO_VSC) as u16 };
            let input = INPUT {
                r#type: INPUT_KEYBOARD,
                Anonymous: INPUT_0 {
                    ki: KEYBDINPUT {
                        wVk: vk,
                        wScan: scan,
                        dwFlags: flags,
                        time: 0,
                        dwExtraInfo: 0,
                    },
                },
            };
            unsafe {
                let _ = SendInput(1, &input, size_of::<INPUT>() as i32);
            }
            debug!(
                vk,
                "synthesized KEYUP for orphaned pre-lock modifier on unlock"
            );
        }
    }
}

// ---- Windows UIPI (User Interface Privilege Isolation) foreground defense ----

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct ProcessUipiProfile {
    integrity_rid: u32,
    ui_access: bool,
}

impl Default for ProcessUipiProfile {
    fn default() -> Self {
        Self {
            integrity_rid: SECURITY_MANDATORY_MEDIUM_RID_FALLBACK,
            ui_access: false,
        }
    }
}

/// Pure UIPI isolation classifier: returns `true` when `win32k` will suppress a Medium-IL
/// `WH_KEYBOARD_LL` / `WH_MOUSE_LL` hook while `target` owns `GetForegroundWindow()`.
fn is_target_uipi_isolated(
    self_profile: ProcessUipiProfile,
    target: Result<ProcessUipiProfile, u32>,
) -> bool {
    match target {
        Ok(t) => {
            t.integrity_rid > self_profile.integrity_rid || (t.ui_access && !self_profile.ui_access)
        }
        // `ERROR_ACCESS_DENIED` means a protected / SYSTEM / elevated process blocked token query.
        // Dead PIDs (`ERROR_INVALID_PARAMETER`) return `false`.
        Err(code) => code == ERROR_ACCESS_DENIED,
    }
}

fn query_process_uipi_profile(pid: u32) -> Result<ProcessUipiProfile, u32> {
    unsafe {
        let proc_handle: HANDLE = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, 0, pid);
        if proc_handle.is_null() {
            return Err(GetLastError());
        }
        let mut token: HANDLE = std::ptr::null_mut();
        let opened = OpenProcessToken(proc_handle, TOKEN_QUERY, &mut token);
        let open_err = if opened == 0 { GetLastError() } else { 0 };
        CloseHandle(proc_handle);
        if opened == 0 || token.is_null() {
            return Err(open_err);
        }

        let mut needed: u32 = 0;
        let _ = GetTokenInformation(
            token,
            TokenIntegrityLevel,
            std::ptr::null_mut(),
            0,
            &mut needed,
        );
        let mut integrity_rid = SECURITY_MANDATORY_MEDIUM_RID_FALLBACK;
        if needed > 0 && needed <= 512 {
            let mut buf = vec![0u8; needed as usize];
            if GetTokenInformation(
                token,
                TokenIntegrityLevel,
                buf.as_mut_ptr() as *mut c_void,
                needed,
                &mut needed,
            ) != 0
            {
                let label = &*(buf.as_ptr() as *const TOKEN_MANDATORY_LABEL);
                let sid = label.Label.Sid;
                if !sid.is_null() {
                    let count_ptr = GetSidSubAuthorityCount(sid);
                    if !count_ptr.is_null() && *count_ptr > 0 {
                        let rid_ptr = GetSidSubAuthority(sid, u32::from(*count_ptr) - 1);
                        if !rid_ptr.is_null() {
                            integrity_rid = *rid_ptr;
                        }
                    }
                }
            }
        }

        let mut ui_access_raw: u32 = 0;
        let mut ret_len: u32 = 0;
        let ui_access = GetTokenInformation(
            token,
            TokenUIAccess,
            &mut ui_access_raw as *mut _ as *mut c_void,
            size_of::<u32>() as u32,
            &mut ret_len,
        ) != 0
            && ui_access_raw != 0;

        CloseHandle(token);
        Ok(ProcessUipiProfile {
            integrity_rid,
            ui_access,
        })
    }
}

fn is_pid_uipi_blocked(pid: u32, self_profile: ProcessUipiProfile) -> bool {
    is_target_uipi_isolated(self_profile, query_process_uipi_profile(pid))
}

#[derive(Clone, Copy)]
struct LockSurfaceEntry {
    hwnd: isize,
    wants_click_through: bool,
}

fn lock_surface_hwnds() -> &'static Mutex<Vec<LockSurfaceEntry>> {
    static LOCK_HWNDS: OnceLock<Mutex<Vec<LockSurfaceEntry>>> = OnceLock::new();
    LOCK_HWNDS.get_or_init(|| Mutex::new(Vec::new()))
}

fn register_lock_surface_hwnd(hwnd: HWND, wants_click_through: bool) -> bool {
    let raw = hwnd as isize;
    if let Ok(mut list) = lock_surface_hwnds().lock() {
        list.retain(|entry| unsafe { IsWindow(entry.hwnd as HWND) != 0 });
        if let Some(existing) = list.iter_mut().find(|e| e.hwnd == raw) {
            existing.wants_click_through = wants_click_through;
        } else {
            list.push(LockSurfaceEntry {
                hwnd: raw,
                wants_click_through,
            });
        }
    }
    wants_click_through && !INPUT_GATE_UIPI_SHIELD_ACTIVE.load(Ordering::Acquire)
}

fn set_lock_hwnds_uipi_shield(shield_active: bool) -> bool {
    let prev = INPUT_GATE_UIPI_SHIELD_ACTIVE.swap(shield_active, Ordering::AcqRel);
    if prev == shield_active {
        return false;
    }
    if let Ok(mut list) = lock_surface_hwnds().lock() {
        list.retain(|entry| unsafe { IsWindow(entry.hwnd as HWND) != 0 });
        for entry in list.iter().copied() {
            if !entry.wants_click_through {
                continue;
            }
            let hwnd = entry.hwnd as HWND;
            unsafe {
                let mut ex_style = GetWindowLongPtrW(hwnd, GWL_EXSTYLE) as u32;
                let uses_direct_comp = (ex_style & WS_EX_NOREDIRECTIONBITMAP) != 0;
                if shield_active {
                    ex_style &= !(WS_EX_TRANSPARENT | WS_EX_NOACTIVATE);
                } else {
                    ex_style |= WS_EX_TRANSPARENT | WS_EX_NOACTIVATE;
                    if !uses_direct_comp {
                        ex_style |= WS_EX_LAYERED;
                    }
                }
                SetWindowLongPtrW(hwnd, GWL_EXSTYLE, ex_style as isize);
                if !shield_active && (ex_style & WS_EX_LAYERED) != 0 && !uses_direct_comp {
                    SetLayeredWindowAttributes(hwnd, 0, 255, LWA_ALPHA);
                }
                SetWindowPos(
                    hwnd,
                    HWND_TOPMOST,
                    0,
                    0,
                    0,
                    0,
                    SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE | SWP_FRAMECHANGED,
                );
            }
        }
    }
    true
}

fn clear_lock_hwnds_uipi_state() {
    INPUT_GATE_UIPI_SHIELD_ACTIVE.store(false, Ordering::Release);
    if let Ok(mut list) = lock_surface_hwnds().lock() {
        list.clear();
    }
}

/// Synchronously captures Win32 foreground activation right on the thread that just received
/// `WM_HOTKEY` (`Ctrl+Alt+L`) or a system-tray lock click before async channel dispatch.
pub(crate) fn preclaim_lock_foreground() {
    thread_local! {
        static ANCHOR_HWND: Cell<isize> = const { Cell::new(0) };
    }
    let self_pid = unsafe { GetCurrentProcessId() };
    unsafe {
        let _ = AllowSetForegroundWindow(self_pid);
    }
    if current_foreground_pid() == self_pid {
        return;
    }
    ANCHOR_HWND.with(|slot| {
        let mut raw = slot.get();
        if raw == 0 || unsafe { IsWindow(raw as HWND) == 0 } {
            let class_name: Vec<u16> = "VeilTrayFocusAnchorClass\0".encode_utf16().collect();
            let wc = WNDCLASSW {
                style: 0,
                lpfnWndProc: Some(DefWindowProcW),
                cbClsExtra: 0,
                cbWndExtra: 0,
                hInstance: std::ptr::null_mut(),
                hIcon: std::ptr::null_mut(),
                hCursor: std::ptr::null_mut(),
                hbrBackground: std::ptr::null_mut(),
                lpszMenuName: std::ptr::null(),
                lpszClassName: class_name.as_ptr(),
            };
            unsafe {
                if RegisterClassW(&wc) != 0 || GetLastError() == ERROR_CLASS_ALREADY_EXISTS_CODE {
                    let hwnd = CreateWindowExW(
                        WS_EX_TOOLWINDOW | WS_EX_LAYERED | WS_EX_TRANSPARENT,
                        class_name.as_ptr(),
                        class_name.as_ptr(),
                        WS_POPUP,
                        0,
                        0,
                        1,
                        1,
                        std::ptr::null_mut(),
                        std::ptr::null_mut(),
                        std::ptr::null_mut(),
                        std::ptr::null(),
                    );
                    if !hwnd.is_null() {
                        let _ = ImmAssociateContext(hwnd, 0);
                        SetLayeredWindowAttributes(hwnd, 0, 0, LWA_ALPHA);
                        ShowWindow(hwnd, SW_SHOWNOACTIVATE);
                        raw = hwnd as isize;
                        slot.set(raw);
                        TRAY_FOCUS_ANCHOR_HWND.store(raw, Ordering::Release);
                    }
                }
            }
        }
        if raw != 0 {
            let hwnd = raw as HWND;
            unsafe {
                ShowWindow(hwnd, SW_SHOWNOACTIVATE);
                let _ = SetForegroundWindow(hwnd);
            }
        }
    });
}

fn current_foreground_pid() -> u32 {
    let fg = unsafe { GetForegroundWindow() };
    if fg.is_null() {
        return 0;
    }
    let mut pid: u32 = 0;
    unsafe {
        GetWindowThreadProcessId(fg, &mut pid);
    }
    pid
}

/// Recovers the true hardware virtual key when an IME mutates `WM_KEYDOWN`'s `wParam` into
/// `VK_PROCESSKEY` (`0xE5`), querying `ImmGetVirtualKey` first and falling back to deterministic
/// hardware scan-code translation (`MapVirtualKeyW(..., MAPVK_VSC_TO_VK_EX)`).
fn recover_keydown_vk(hwnd: HWND, raw_vk: u16, lparam: LPARAM) -> u16 {
    if raw_vk != VK_PROCESSKEY_U16 {
        return raw_vk;
    }
    if !hwnd.is_null() {
        let imm_vk = (unsafe { ImmGetVirtualKey(hwnd) } & 0xFFFF) as u16;
        if imm_vk != 0 && imm_vk != VK_PROCESSKEY_U16 {
            return imm_vk;
        }
    }
    let raw_lp = lparam as usize;
    let scan = ((raw_lp >> 16) & 0xFF) as u32;
    let is_extended = ((raw_lp >> 24) & 1) != 0;
    if scan != 0 {
        let vsc = if is_extended { 0xE000 | scan } else { scan };
        let mapped = (unsafe { MapVirtualKeyW(vsc, MAPVK_VSC_TO_VK_EX_MODE) } & 0xFFFF) as u16;
        if mapped != 0 && mapped != VK_PROCESSKEY_U16 {
            return mapped;
        }
    }
    raw_vk
}

unsafe extern "system" fn focus_sink_wnd_proc(
    hwnd: HWND,
    msg: u32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> LRESULT {
    if matches!(msg, WM_KEYDOWN | WM_SYSKEYDOWN) {
        let now_ms = unsafe { GetTickCount64() };
        // Ignore keystrokes injected by Ghost Mode Computer-Use Agents that `low_level_keyboard_proc`
        // intentionally passed through `CallNextHookEx`.
        if now_ms.saturating_sub(LAST_INJECTED_PASS_TICK_MS.load(Ordering::Acquire)) >= 80
            && let Some(ctx) = hook_slot().lock().ok().and_then(|g| g.clone())
        {
            let raw_vk = (wparam & 0xFFFF) as u16;
            let vk = recover_keydown_vk(hwnd, raw_vk, lparam);
            if modifier_bit_for_vk(vk) == 0 && !matches!(vk, VK_CAPITAL | VK_NUMLOCK) {
                let scan_code = ((lparam as usize >> 16) & 0xFF) as u32;
                let (ctx_shift, ctx_ctrl, ctx_alt, _) = ctx.effective_modifiers(now_ms);
                let os_shift = unsafe { (GetKeyState(VK_SHIFT as i32) as u16 & 0x8000) != 0 };
                let os_ctrl = unsafe { (GetKeyState(VK_CONTROL as i32) as u16 & 0x8000) != 0 };
                let os_alt = unsafe { (GetKeyState(VK_MENU as i32) as u16 & 0x8000) != 0 };
                dispatch_non_hook_keydown(
                    &ctx,
                    vk,
                    scan_code,
                    ctx_shift || os_shift,
                    ctx_ctrl || os_ctrl,
                    ctx_alt || os_alt,
                    now_ms,
                );
                // Resurrect `WH_KEYBOARD_LL` immediately if Windows or a third-party IME bypassed it.
                let tid = INPUT_GATE_TID.load(Ordering::Acquire);
                if tid != 0 {
                    unsafe {
                        let _ = PostThreadMessageW(tid, WM_APP_REHOOK_INPUT_GATE, 1, 0);
                    }
                }
            }
        }
        return 0;
    }
    unsafe { DefWindowProcW(hwnd, msg, wparam, lparam) }
}

fn create_input_focus_sink_window() -> HWND {
    let class_name: Vec<u16> = "VeilInputFocusSinkClass\0".encode_utf16().collect();
    let wc = WNDCLASSW {
        style: 0,
        lpfnWndProc: Some(focus_sink_wnd_proc),
        cbClsExtra: 0,
        cbWndExtra: 0,
        hInstance: std::ptr::null_mut(),
        hIcon: std::ptr::null_mut(),
        hCursor: std::ptr::null_mut(),
        hbrBackground: std::ptr::null_mut(),
        lpszMenuName: std::ptr::null(),
        lpszClassName: class_name.as_ptr(),
    };
    unsafe {
        if RegisterClassW(&wc) == 0 && GetLastError() != ERROR_CLASS_ALREADY_EXISTS_CODE {
            return std::ptr::null_mut();
        }
        // On-screen (0, 0) 1x1 alpha-0 click-through tool window WITHOUT WS_EX_NOACTIVATE and
        // WITH IME strictly detached (`ImmDisableIME(0)` + `ImmAssociateContext(hwnd, 0)`):
        // treated by Windows IMM32 & TSF (WeChat IME, Sogou IME, Microsoft Pinyin) identically to
        // a native password field so no IME candidate bar can ever attach or intercept keystrokes.
        let hwnd = CreateWindowExW(
            WS_EX_TOOLWINDOW | WS_EX_LAYERED | WS_EX_TRANSPARENT,
            class_name.as_ptr(),
            class_name.as_ptr(),
            WS_POPUP,
            0,
            0,
            1,
            1,
            std::ptr::null_mut(),
            std::ptr::null_mut(),
            std::ptr::null_mut(),
            std::ptr::null(),
        );
        if !hwnd.is_null() {
            let _ = ImmAssociateContext(hwnd, 0);
            SetLayeredWindowAttributes(hwnd, 0, 0, LWA_ALPHA);
            ShowWindow(hwnd, SW_SHOWNOACTIVATE);
        }
        hwnd
    }
}

/// Multi-stage Win32 foreground focus acquisition onto `focus_sink_hwnd`:
/// 1. Direct `AllowSetForegroundWindow` + `SetForegroundWindow` + `SetFocus` (succeeds whenever
///    Veil holds `WM_HOTKEY`, Tray, or Control Center foreground permission).
/// 2. Hung-safe `AttachThreadInput` against the current foreground thread (or `GetShellWindow()`
///    if foreground is `NULL`), overcoming `SPI_GETFOREGROUNDLOCKTIMEOUT = 2147483647` during
///    Idle Auto-Lock / CLI lock and cleanly deactivating remote-control viewers (`mstsc.exe`,
///    Sunlogin, UU Remote, ToDesk, VMware) without minimizing any window or flashing the taskbar.
fn claim_foreground_focus(focus_sink_hwnd: HWND, self_pid: u32) -> bool {
    if focus_sink_hwnd.is_null() {
        return false;
    }
    unsafe {
        let _ = AllowSetForegroundWindow(self_pid);
        ShowWindow(focus_sink_hwnd, SW_SHOWNOACTIVATE);
        let _ = BringWindowToTop(focus_sink_hwnd);
        let _ = SetForegroundWindow(focus_sink_hwnd);
        let _ = SetFocus(focus_sink_hwnd);
    }
    if unsafe { GetForegroundWindow() } == focus_sink_hwnd {
        return true;
    }

    let fg = unsafe { GetForegroundWindow() };
    let attach_hwnd = if !fg.is_null() {
        fg
    } else {
        unsafe { GetShellWindow() }
    };
    if !attach_hwnd.is_null() && unsafe { IsHungAppWindow(attach_hwnd) == 0 } {
        let cur_tid = unsafe { GetCurrentThreadId() };
        let mut target_pid: u32 = 0;
        let target_tid = unsafe { GetWindowThreadProcessId(attach_hwnd, &mut target_pid) };
        if target_tid != 0 && target_tid != cur_tid {
            let attached = unsafe { AttachThreadInput(cur_tid, target_tid, TRUE) != 0 };
            if attached {
                unsafe {
                    ShowWindow(focus_sink_hwnd, SW_SHOWNOACTIVATE);
                    let _ = BringWindowToTop(focus_sink_hwnd);
                    let _ = SetForegroundWindow(focus_sink_hwnd);
                    let _ = SetFocus(focus_sink_hwnd);
                    let _ = AttachThreadInput(cur_tid, target_tid, 0);
                }
            }
        }
    }

    current_foreground_pid() == self_pid
}

fn build_kernel_hotkey_bridge_table() -> Vec<(u32, u16)> {
    let mut pairs = Vec::with_capacity(124);
    for vk in u16::from(b'A')..=u16::from(b'Z') {
        pairs.push((0, vk));
        pairs.push((MOD_SHIFT, vk));
    }
    for vk in u16::from(b'0')..=u16::from(b'9') {
        pairs.push((0, vk));
        pairs.push((MOD_SHIFT, vk));
    }
    for vk in [
        VK_OEM_MINUS,
        VK_OEM_PLUS,
        VK_OEM_4,
        VK_OEM_6,
        VK_OEM_5,
        VK_OEM_102,
        VK_OEM_1,
        VK_OEM_7,
        VK_OEM_COMMA,
        VK_OEM_PERIOD,
        VK_OEM_2,
        VK_OEM_3,
        VK_SPACE,
    ] {
        pairs.push((0, vk));
        pairs.push((MOD_SHIFT, vk));
    }
    for vk in VK_NUMPAD0..=VK_NUMPAD9 {
        pairs.push((0, vk));
    }
    for vk in [VK_MULTIPLY, VK_ADD, VK_SUBTRACT, VK_DECIMAL, VK_DIVIDE] {
        pairs.push((0, vk));
    }
    pairs.push((0, VK_RETURN));
    pairs.push((MOD_SHIFT, VK_RETURN));
    pairs.push((0, VK_BACK));
    pairs.push((MOD_SHIFT, VK_BACK));
    pairs.push((MOD_CONTROL, VK_BACK));
    pairs.push((0, VK_ESCAPE));
    pairs.push((0, VK_TAB));
    pairs.push((MOD_SHIFT, VK_TAB));
    pairs.push((MOD_ALT, VK_TAB));
    pairs
}

/// Channel-2 Kernel Keyboard Bridge (`RegisterHotKey` -> `WM_HOTKEY`):
/// Armed ONLY when an Elevated (`High-IL` / `SYSTEM` / `UIAccess=1`) or unyielding foreground
/// window prevents `claim_foreground_focus` from moving `GetForegroundWindow()` to Veil (or on
/// persistent hook starvation). Because `win32kfull!IsHotKey` runs BEFORE UIPI target-queue
/// routing, this guarantees 100% physical keyboard password entry & unlock with zero leaked keys,
/// zero mouse click required, and zero `Win+D` workaround — then disarms immediately once normal
/// Medium-IL focus returns.
struct KernelHotkeyKeyboardBridge {
    armed_ids: Vec<i32>,
}

impl KernelHotkeyKeyboardBridge {
    fn new() -> Self {
        Self {
            armed_ids: Vec::new(),
        }
    }

    fn is_armed(&self) -> bool {
        !self.armed_ids.is_empty()
    }

    fn arm(&mut self) -> usize {
        if self.is_armed() {
            return self.armed_ids.len();
        }
        let table = build_kernel_hotkey_bridge_table();
        self.armed_ids.reserve(table.len());
        for (idx, (mods, vk)) in table.into_iter().enumerate() {
            let id = KERNEL_BRIDGE_HOTKEY_BASE_ID + idx as i32;
            let ok = unsafe {
                RegisterHotKey(std::ptr::null_mut(), id, mods | MOD_NOREPEAT, u32::from(vk))
            };
            if ok != 0 {
                self.armed_ids.push(id);
            }
        }
        debug!(
            registered = self.armed_ids.len(),
            "armed Windows kernel WM_HOTKEY keyboard bridge against UIPI/foreground block"
        );
        self.armed_ids.len()
    }

    fn disarm(&mut self) {
        if self.armed_ids.is_empty() {
            return;
        }
        let count = self.armed_ids.len();
        for id in self.armed_ids.drain(..) {
            unsafe {
                let _ = UnregisterHotKey(std::ptr::null_mut(), id);
            }
        }
        debug!(
            unregistered = count,
            "disarmed Windows kernel WM_HOTKEY keyboard bridge"
        );
    }

    fn owns_hotkey_id(&self, id: i32) -> bool {
        self.armed_ids.contains(&id)
    }
}

impl Drop for KernelHotkeyKeyboardBridge {
    fn drop(&mut self) {
        self.disarm();
    }
}

fn dispatch_non_hook_keydown(
    ctx: &ActiveHookContext,
    vk: u16,
    scan_code: u32,
    shift: bool,
    ctrl: bool,
    alt: bool,
    now_ms: u64,
) {
    INPUT_GATE_LAST_HOOK_TICK.store((now_ms & 0xFFFF_FFFF) as u32, Ordering::Relaxed);
    ctx.notify_physical_activity();
    if ctx.was_just_dispatched(vk, now_ms) {
        return;
    }
    ctx.record_dispatched_key(vk, now_ms);

    if alt && vk == VK_TAB {
        let _ = ctx
            .tx
            .send(PhysicalKeyEvent::BlockedShortcut("Alt+Tab".into()));
        return;
    }
    if alt && vk == VK_F4 {
        let _ = ctx
            .tx
            .send(PhysicalKeyEvent::BlockedShortcut("Alt+F4".into()));
        return;
    }
    if ctrl && vk == VK_ESCAPE {
        let _ = ctx
            .tx
            .send(PhysicalKeyEvent::BlockedShortcut("Ctrl+Esc".into()));
        return;
    }

    match vk {
        VK_RETURN => {
            let _ = ctx.tx.send(PhysicalKeyEvent::Enter);
        }
        VK_BACK => {
            let ev = if ctrl {
                PhysicalKeyEvent::Clear
            } else {
                PhysicalKeyEvent::Backspace
            };
            let _ = ctx.tx.send(ev);
        }
        VK_ESCAPE => {
            let _ = ctx.tx.send(PhysicalKeyEvent::Clear);
        }
        VK_TAB => {
            let _ = ctx.tx.send(PhysicalKeyEvent::InputHint(
                "Password prompt ready · type password and press Enter".into(),
            ));
        }
        vk if (VK_NUMPAD0..=VK_NUMPAD9).contains(&vk) && !shift && !ctrl && !alt => {
            let digit = (b'0' + (vk - VK_NUMPAD0) as u8) as char;
            let _ = ctx.tx.send(PhysicalKeyEvent::Char(digit));
        }
        VK_DECIMAL if !shift && !ctrl && !alt => {
            let _ = ctx.tx.send(PhysicalKeyEvent::Char('.'));
        }
        _ if !ctrl && !alt => match translate_physical_key(vk, scan_code, shift, false) {
            PhysicalKeyTranslation::Char(ch) => {
                let _ = ctx.tx.send(PhysicalKeyEvent::Char(ch));
            }
            PhysicalKeyTranslation::NumLockOffHint => {
                let _ = ctx.tx.send(PhysicalKeyEvent::InputHint(
                    "Num Lock is OFF · press Num Lock to type numpad digits".into(),
                ));
            }
            PhysicalKeyTranslation::None => {}
        },
        _ => {
            let _ = ctx
                .tx
                .send(PhysicalKeyEvent::BlockedShortcut(format_modifier_shortcut(
                    ctrl, alt, shift, vk,
                )));
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum FocusClaimPolicy {
    /// Unconditionally claim `GetForegroundWindow()` onto `focus_sink_hwnd` (used at lock entry,
    /// Lock HWND ready, 200ms post-lock settle, starvation recovery, and throughout `Strict` mode).
    ForceClaim,
    /// Mid-lock `Ghost` mode foreground change: leave normal Medium-IL windows focused for CUA
    /// agents, and intervene only when the new foreground window is UIPI-isolated.
    DefendOnly,
}

fn reconcile_focus_and_input_bridge(
    focus_sink_hwnd: HWND,
    self_pid: u32,
    self_profile: ProcessUipiProfile,
    policy: FocusClaimPolicy,
    hotkey_bridge: &mut KernelHotkeyKeyboardBridge,
    starved_while_self_focused: bool,
) {
    let fg = unsafe { GetForegroundWindow() };
    let mut fg_pid: u32 = 0;
    if !fg.is_null() {
        unsafe {
            GetWindowThreadProcessId(fg, &mut fg_pid);
        }
    }

    if fg_pid == self_pid {
        if !focus_sink_hwnd.is_null()
            && fg != focus_sink_hwnd
            && (policy == FocusClaimPolicy::ForceClaim
                || INPUT_GATE_UIPI_SHIELD_ACTIVE.load(Ordering::Acquire))
        {
            unsafe {
                ShowWindow(focus_sink_hwnd, SW_SHOWNOACTIVATE);
                let _ = SetForegroundWindow(focus_sink_hwnd);
                let _ = SetFocus(focus_sink_hwnd);
            }
        }
        let _ = set_lock_hwnds_uipi_shield(false);
        if starved_while_self_focused {
            let _ = hotkey_bridge.arm();
        } else {
            hotkey_bridge.disarm();
        }
        return;
    }

    let uipi_blocked = fg_pid != 0 && is_pid_uipi_blocked(fg_pid, self_profile);
    let should_claim = policy == FocusClaimPolicy::ForceClaim || uipi_blocked;

    if !should_claim {
        hotkey_bridge.disarm();
        let _ = set_lock_hwnds_uipi_shield(false);
        return;
    }

    if claim_foreground_focus(focus_sink_hwnd, self_pid) {
        debug!(
            prev_fg_pid = fg_pid,
            ?policy,
            "claimed Windows foreground focus onto Medium-IL Veil focus sink"
        );
        let _ = set_lock_hwnds_uipi_shield(false);
        if starved_while_self_focused {
            let _ = hotkey_bridge.arm();
        } else {
            hotkey_bridge.disarm();
        }
    } else {
        // An Elevated (High-IL / SYSTEM / UIAccess=1) or protected foreground window refused to
        // yield `GetForegroundWindow()`. Arm Channel-2 kernel `WM_HOTKEY` bridge immediately so
        // physical keyboard typing & Enter unlock still work 100% without mouse or `Win+D`.
        let _ = hotkey_bridge.arm();
        let _ = set_lock_hwnds_uipi_shield(true);
    }
}

static ACTIVE_HOOK: OnceLock<Mutex<Option<Arc<ActiveHookContext>>>> = OnceLock::new();

fn hook_slot() -> &'static Mutex<Option<Arc<ActiveHookContext>>> {
    ACTIVE_HOOK.get_or_init(|| Mutex::new(None))
}

struct KeepAwakeState {
    /// 0 = disabled, 1 = system only, 2 = system + display
    level: AtomicU8,
}

/// Full Windows backend implementing Ghost Overlay, Input Gate, and Keep-Awake.
pub struct WindowsBackend {
    keep_awake: Arc<KeepAwakeState>,
}

impl Default for WindowsBackend {
    fn default() -> Self {
        Self::new()
    }
}

impl WindowsBackend {
    pub fn new() -> Self {
        let keep_awake = Arc::new(KeepAwakeState {
            level: AtomicU8::new(0),
        });

        // Dedicated persistent OS thread for SetThreadExecutionState because Windows
        // scopes execution state flags to the calling thread's lifetime.
        let state_ref = Arc::clone(&keep_awake);
        let _ = thread::Builder::new()
            .name("veil-keep-awake".into())
            .spawn(move || {
                let mut last_applied = 255u8;
                loop {
                    let desired = state_ref.level.load(Ordering::Relaxed);
                    if desired != last_applied || desired != 0 {
                        let flags = match desired {
                            1 => ES_CONTINUOUS | ES_SYSTEM_REQUIRED,
                            2 => ES_CONTINUOUS | ES_SYSTEM_REQUIRED | ES_DISPLAY_REQUIRED,
                            _ => ES_CONTINUOUS,
                        };
                        unsafe {
                            SetThreadExecutionState(flags);
                        }
                        last_applied = desired;
                    }
                    thread::sleep(Duration::from_secs(20));
                }
            });

        Self { keep_awake }
    }
}

impl PlatformBackend for WindowsBackend {
    fn capabilities(&self) -> PlatformCapabilitiesDto {
        PlatformCapabilitiesDto {
            platform: "windows".into(),
            keep_awake: true,
            ghost_capture_exclusion: true,
            ghost_input_passthrough: true,
            human_vs_agent_input_split: true,
            secure_desktop_detection: true,
            system_hard_lock_fallback: true,
            dual_process_watchdog: true,
            panel_surfaces: true,
            panel_bottom_layer: true,
            notes: vec![
                "Ghost mode uses WDA_EXCLUDEFROMCAPTURE + WS_EX_TRANSPARENT + WH_*_LL INJECTED split."
                    .into(),
                "Ctrl+Alt+Del Secure Desktop cannot be blocked in user mode; Veil detects it and can trigger LockWorkStation()."
                    .into(),
            ],
        }
    }

    fn list_monitors(&self) -> Vec<MonitorRect> {
        let mut results: Vec<MonitorRect> = Vec::new();
        let ptr = &mut results as *mut Vec<MonitorRect> as LPARAM;

        unsafe {
            EnumDisplayMonitors(
                std::ptr::null_mut(),
                std::ptr::null(),
                Some(enum_monitors_proc),
                ptr,
            );
        }

        // Put primary monitor first for deterministic index 0.
        results.sort_by_key(|m| (!m.is_primary, m.x, m.y));
        for (idx, m) in results.iter_mut().enumerate() {
            m.index = idx;
        }

        if results.is_empty() {
            results.push(MonitorRect {
                index: 0,
                name: "DISPLAY1".into(),
                x: 0,
                y: 0,
                width: 1920,
                height: 1080,
                is_primary: true,
                scale_factor: 1.0,
            });
        }
        results
    }

    fn set_keep_awake(&self, enabled: bool, keep_display_on: bool) -> Result<(), PlatformError> {
        let level = if !enabled {
            0
        } else if keep_display_on {
            2
        } else {
            1
        };
        self.keep_awake.level.store(level, Ordering::Relaxed);

        // Apply immediately on current thread as well for zero latency.
        let flags = match level {
            1 => ES_CONTINUOUS | ES_SYSTEM_REQUIRED,
            2 => ES_CONTINUOUS | ES_SYSTEM_REQUIRED | ES_DISPLAY_REQUIRED,
            _ => ES_CONTINUOUS,
        };
        unsafe {
            SetThreadExecutionState(flags);
        }
        debug!(enabled, keep_display_on, "updated Windows keep-awake state");
        Ok(())
    }

    fn wake_display(&self) -> Result<(), PlatformError> {
        // Non-continuous ES_DISPLAY_REQUIRED wakes a DPMS-sleeping monitor and resets the
        // Windows display idle timer without pinning display awake, injecting input, or unlocking.
        unsafe {
            SetThreadExecutionState(ES_DISPLAY_REQUIRED);
        }
        debug!("signaled Windows OS display wake (ES_DISPLAY_REQUIRED)");
        Ok(())
    }

    fn configure_surface_window(
        &self,
        handle: RawWindowHandle,
        policy: SurfaceWindowPolicy,
    ) -> Result<(), PlatformError> {
        let hwnd = extract_hwnd(handle)?;

        unsafe {
            let affinity = if policy.capture_excluded {
                WDA_EXCLUDEFROMCAPTURE
            } else {
                WDA_NONE
            };
            if SetWindowDisplayAffinity(hwnd, affinity) == 0 {
                let code = GetLastError();
                warn!(code, ?policy, "SetWindowDisplayAffinity returned error");
            }

            let mut style = GetWindowLongPtrW(hwnd, GWL_STYLE) as u32;
            let mut ex_style =
                (GetWindowLongPtrW(hwnd, GWL_EXSTYLE) as u32 | WS_EX_TOOLWINDOW) & !WS_EX_APPWINDOW;

            let uses_direct_comp = (ex_style & WS_EX_NOREDIRECTIONBITMAP) != 0;

            match policy.surface {
                SurfaceKind::Lock => {
                    // Detach IMM32/TSF IME context from Lock Screen HWNDs as well so no IME
                    // floating bar can ever attach even during click-to-focus transitions.
                    let _ = ImmAssociateContext(hwnd, 0);
                    style &= !WS_THICKFRAME;
                    ex_style |= WS_EX_TOPMOST;
                    let effective_click_through =
                        register_lock_surface_hwnd(hwnd, policy.click_through);
                    if effective_click_through {
                        ex_style |= WS_EX_TRANSPARENT | WS_EX_NOACTIVATE;
                        if !uses_direct_comp {
                            ex_style |= WS_EX_LAYERED;
                        }
                    } else {
                        ex_style &= !(WS_EX_TRANSPARENT | WS_EX_NOACTIVATE);
                    }
                }
                SurfaceKind::Panel => {
                    if policy.z_order == PanelZOrder::Topmost {
                        ex_style |= WS_EX_TOPMOST;
                    } else {
                        ex_style &= !WS_EX_TOPMOST;
                    }
                    if !uses_direct_comp {
                        ex_style |= WS_EX_LAYERED;
                    }
                    if policy.editable {
                        style |= WS_THICKFRAME;
                        ex_style &= !(WS_EX_TRANSPARENT | WS_EX_NOACTIVATE);
                    } else {
                        style &= !WS_THICKFRAME;
                        ex_style |= WS_EX_NOACTIVATE;
                        if policy.click_through {
                            ex_style |= WS_EX_TRANSPARENT;
                        } else {
                            ex_style &= !WS_EX_TRANSPARENT;
                        }
                    }
                }
            }

            // Do NOT call ShowWindow(SW_HIDE) here: hiding a live winit/wgpu DirectComposition
            // window breaks Iced's surface presentation. Taskbar suppression is already handled
            // natively at creation time via `winit`'s `skip_taskbar: true` (`ITaskbarList::DeleteTab`),
            // while `WS_EX_TOOLWINDOW & !WS_EX_APPWINDOW` keeps overlays out of Alt-Tab.
            SetWindowLongPtrW(hwnd, GWL_STYLE, style as isize);
            SetWindowLongPtrW(hwnd, GWL_EXSTYLE, ex_style as isize);

            if (ex_style & WS_EX_LAYERED) != 0 && !uses_direct_comp {
                let alpha: u8 = if policy.surface == SurfaceKind::Lock {
                    255
                } else {
                    (policy.opacity.clamp(0.35, 1.0) * 255.0).round() as u8
                };
                SetLayeredWindowAttributes(hwnd, 0, alpha, LWA_ALPHA);
            }

            let z_after = match (policy.surface, policy.z_order, policy.editable) {
                (SurfaceKind::Lock, _, _) | (_, PanelZOrder::Topmost, _) => HWND_TOPMOST,
                (_, PanelZOrder::Normal, _) => HWND_TOP,
                (_, PanelZOrder::Bottom, true) => HWND_TOP,
                (_, PanelZOrder::Bottom, false) => HWND_BOTTOM,
            };

            let dark: i32 = 1;
            let _ = DwmSetWindowAttribute(
                hwnd,
                DWMWA_USE_IMMERSIVE_DARK_MODE as u32,
                &dark as *const _ as *const c_void,
                size_of::<i32>() as u32,
            );
            let corner_pref = match policy.surface {
                SurfaceKind::Panel => DWMWCP_ROUND,
                SurfaceKind::Lock => DWMWCP_DONOTROUND,
            };
            let _ = DwmSetWindowAttribute(
                hwnd,
                DWMWA_WINDOW_CORNER_PREFERENCE as u32,
                &corner_pref as *const _ as *const c_void,
                size_of::<u32>() as u32,
            );
            if policy.surface == SurfaceKind::Lock {
                // Prevent DWM Aero Peek / Taskbar Live Preview (e.g. when a remote session hovers
                // over a taskbar thumbnail) from fading or hiding the physical Lock shield.
                let enabled: i32 = 1;
                let _ = DwmSetWindowAttribute(
                    hwnd,
                    DWMWA_EXCLUDED_FROM_PEEK as u32,
                    &enabled as *const _ as *const c_void,
                    size_of::<i32>() as u32,
                );
                let _ = DwmSetWindowAttribute(
                    hwnd,
                    DWMWA_DISALLOW_PEEK as u32,
                    &enabled as *const _ as *const c_void,
                    size_of::<i32>() as u32,
                );
            }
            if policy.surface == SurfaceKind::Panel {
                // Bright accent border (#60A5FA) while unlocked for drag/resize; subtle slate (#3B5278) when pinned.
                let border_rgb: u32 = if policy.editable {
                    0x00FA_A560
                } else {
                    0x0078_523B
                };
                let _ = DwmSetWindowAttribute(
                    hwnd,
                    DWMWA_BORDER_COLOR as u32,
                    &border_rgb as *const _ as *const c_void,
                    size_of::<u32>() as u32,
                );
            }

            let swp_flags = if policy.editable {
                SWP_NOMOVE | SWP_NOSIZE | SWP_FRAMECHANGED | SWP_SHOWWINDOW
            } else {
                SWP_NOMOVE | SWP_NOSIZE | SWP_FRAMECHANGED | SWP_NOACTIVATE | SWP_SHOWWINDOW
            };
            if policy.surface != SurfaceKind::Lock && policy.z_order != PanelZOrder::Topmost {
                // Explicitly clear WS_EX_TOPMOST first; Win32 ignores HWND_BOTTOM / HWND_TOP demotion from the topmost band.
                SetWindowPos(hwnd, HWND_NOTOPMOST, 0, 0, 0, 0, swp_flags);
            }
            SetWindowPos(hwnd, z_after, 0, 0, 0, 0, swp_flags);
        }

        if policy.surface == SurfaceKind::Lock {
            let tid = INPUT_GATE_TID.load(Ordering::Acquire);
            if tid != 0 {
                unsafe {
                    let _ = PostThreadMessageW(tid, WM_APP_REHOOK_INPUT_GATE, 2, 0);
                }
            }
        }

        info!(?policy, "configured Windows surface HWND");
        Ok(())
    }

    fn get_window_bounds(&self, handle: RawWindowHandle) -> Option<(i32, i32, u32, u32)> {
        let hwnd = extract_hwnd(handle).ok()?;
        unsafe {
            let mut rc: RECT = zeroed();
            if GetWindowRect(hwnd, &mut rc) != 0 {
                let dpi = GetDpiForWindow(hwnd);
                let scale = if dpi >= 96 { dpi as f32 / 96.0 } else { 1.0 };
                let x = (rc.left as f32 / scale).round() as i32;
                let y = (rc.top as f32 / scale).round() as i32;
                let w = ((rc.right - rc.left).max(1) as f32 / scale)
                    .round()
                    .max(1.0) as u32;
                let h = ((rc.bottom - rc.top).max(1) as f32 / scale)
                    .round()
                    .max(1.0) as u32;
                return Some((x, y, w, h));
            }
        }
        None
    }

    fn set_window_bounds(
        &self,
        handle: RawWindowHandle,
        x: i32,
        y: i32,
        width: u32,
        height: u32,
    ) -> Result<(), PlatformError> {
        let hwnd = extract_hwnd(handle)?;
        let ok = unsafe {
            SetWindowPos(
                hwnd,
                HWND_TOP,
                x,
                y,
                width as i32,
                height as i32,
                SWP_NOACTIVATE | SWP_NOZORDER | SWP_SHOWWINDOW,
            )
        };
        if ok == 0 {
            let code = unsafe { GetLastError() };
            return Err(PlatformError::OsError {
                api: "SetWindowPos",
                code,
            });
        }
        Ok(())
    }

    fn get_cursor_state(&self) -> Option<(i32, i32, bool)> {
        unsafe {
            let mut pt: POINT = zeroed();
            if GetCursorPos(&mut pt) == 0 {
                return None;
            }
            let pressed = (GetAsyncKeyState(VK_LBUTTON as i32) as u16 & 0x8000) != 0;
            Some((pt.x, pt.y, pressed))
        }
    }

    fn set_launch_at_startup(&self, enabled: bool, exe_path: &Path) -> Result<(), PlatformError> {
        let cmd = format_launch_at_startup_command(exe_path);
        set_run_key_value("Veil", enabled, &cmd)
    }

    fn query_launch_at_startup(&self) -> Result<Option<String>, PlatformError> {
        query_run_key_value("Veil")
    }

    fn open_directory(&self, path: &Path) -> Result<(), PlatformError> {
        let _ = Command::new("explorer.exe").arg(path).spawn();
        Ok(())
    }

    fn style_app_window(
        &self,
        handle: RawWindowHandle,
        theme: AppWindowTheme,
    ) -> Result<(), PlatformError> {
        let hwnd = extract_hwnd(handle)?;
        unsafe {
            let dark: i32 = if theme.is_light { 0 } else { 1 };
            let _ = DwmSetWindowAttribute(
                hwnd,
                DWMWA_USE_IMMERSIVE_DARK_MODE as u32,
                &dark as *const _ as *const c_void,
                size_of::<i32>() as u32,
            );
            let (cr, cg, cb) = theme.caption_rgb;
            let caption_rgb: u32 = (cr as u32) | ((cg as u32) << 8) | ((cb as u32) << 16);
            let _ = DwmSetWindowAttribute(
                hwnd,
                DWMWA_CAPTION_COLOR as u32,
                &caption_rgb as *const _ as *const c_void,
                size_of::<u32>() as u32,
            );
            let (tr, tg, tb) = theme.text_rgb;
            let text_rgb: u32 = (tr as u32) | ((tg as u32) << 8) | ((tb as u32) << 16);
            let _ = DwmSetWindowAttribute(
                hwnd,
                DWMWA_TEXT_COLOR as u32,
                &text_rgb as *const _ as *const c_void,
                size_of::<u32>() as u32,
            );
            let corner_pref = DWMWCP_ROUND;
            let _ = DwmSetWindowAttribute(
                hwnd,
                DWMWA_WINDOW_CORNER_PREFERENCE as u32,
                &corner_pref as *const _ as *const c_void,
                size_of::<u32>() as u32,
            );
        }
        Ok(())
    }

    fn copy_image_to_clipboard(
        &self,
        rgba: &[u8],
        width: u32,
        height: u32,
    ) -> Result<(), PlatformError> {
        const CF_DIB: u32 = 8;

        let expected = (width as usize)
            .checked_mul(height as usize)
            .and_then(|n| n.checked_mul(4))
            .unwrap_or(0);
        if width == 0 || height == 0 || rgba.len() < expected {
            return Err(PlatformError::InvalidWindowHandle);
        }

        let header_size = size_of::<BITMAPINFOHEADER>();
        let total_bytes = header_size + expected;

        unsafe {
            let hmem = GlobalAlloc(GMEM_MOVEABLE, total_bytes);
            if hmem.is_null() {
                return Err(PlatformError::OsError {
                    api: "GlobalAlloc",
                    code: GetLastError(),
                });
            }

            let ptr = GlobalLock(hmem) as *mut u8;
            if ptr.is_null() {
                GlobalFree(hmem);
                return Err(PlatformError::OsError {
                    api: "GlobalLock",
                    code: GetLastError(),
                });
            }

            let header = BITMAPINFOHEADER {
                biSize: header_size as u32,
                biWidth: width as i32,
                biHeight: height as i32, // Positive = bottom-up DIB (universal CF_DIB compatibility)
                biPlanes: 1,
                biBitCount: 32,
                biCompression: BI_RGB,
                biSizeImage: expected as u32,
                biXPelsPerMeter: 0,
                biYPelsPerMeter: 0,
                biClrUsed: 0,
                biClrImportant: 0,
            };
            std::ptr::copy_nonoverlapping(&header as *const _ as *const u8, ptr, header_size);

            let dst = std::slice::from_raw_parts_mut(ptr.add(header_size), expected);
            let row_bytes = width as usize * 4;
            for y in 0..(height as usize) {
                let src_row = &rgba[(height as usize - 1 - y) * row_bytes..][..row_bytes];
                let dst_row = &mut dst[y * row_bytes..][..row_bytes];
                for (s, d) in src_row.chunks_exact(4).zip(dst_row.chunks_exact_mut(4)) {
                    // Convert RGBA -> BGRA (pre-flattened over opaque canvas).
                    d[0] = s[2];
                    d[1] = s[1];
                    d[2] = s[0];
                    d[3] = 255;
                }
            }
            GlobalUnlock(hmem);

            let mut opened = false;
            for _ in 0..4 {
                if OpenClipboard(std::ptr::null_mut()) != 0 {
                    opened = true;
                    break;
                }
                thread::sleep(Duration::from_millis(25));
            }
            if !opened {
                GlobalFree(hmem);
                return Err(PlatformError::OsError {
                    api: "OpenClipboard",
                    code: GetLastError(),
                });
            }

            EmptyClipboard();
            let set_res = SetClipboardData(CF_DIB, hmem);
            CloseClipboard();
            if set_res.is_null() {
                GlobalFree(hmem);
                return Err(PlatformError::OsError {
                    api: "SetClipboardData",
                    code: GetLastError(),
                });
            }
        }
        Ok(())
    }

    fn reassert_panel_z_order(
        &self,
        handle: RawWindowHandle,
        z_order: PanelZOrder,
    ) -> Result<(), PlatformError> {
        let hwnd = extract_hwnd(handle)?;
        let flags = SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE;
        unsafe {
            match z_order {
                PanelZOrder::Topmost => {
                    // Avoid slamming DWM with redundant `SetWindowPos(HWND_TOPMOST)` calls every
                    // second (and stop multi-monitor Veil surfaces from fighting each other for
                    // Z-order #1): only reassert when `hwnd` lacks `WS_EX_TOPMOST` or an external
                    // visible window sits above it.
                    let ex = GetWindowLongPtrW(hwnd, GWL_EXSTYLE) as u32;
                    let is_topmost = (ex & WS_EX_TOPMOST) != 0;
                    if is_topmost && !has_external_visible_window_above(hwnd) {
                        return Ok(());
                    }
                    SetWindowPos(hwnd, HWND_TOPMOST, 0, 0, 0, 0, flags);
                }
                PanelZOrder::Normal => {
                    let ex = GetWindowLongPtrW(hwnd, GWL_EXSTYLE) as u32;
                    if (ex & WS_EX_TOPMOST) != 0 {
                        SetWindowPos(hwnd, HWND_NOTOPMOST, 0, 0, 0, 0, flags);
                        SetWindowPos(hwnd, HWND_TOP, 0, 0, 0, 0, flags);
                    }
                }
                PanelZOrder::Bottom => {
                    let ex = GetWindowLongPtrW(hwnd, GWL_EXSTYLE) as u32;
                    if (ex & WS_EX_TOPMOST) != 0 {
                        SetWindowPos(hwnd, HWND_NOTOPMOST, 0, 0, 0, 0, flags);
                    }
                    SetWindowPos(hwnd, HWND_BOTTOM, 0, 0, 0, 0, flags);
                }
            }
        }
        Ok(())
    }

    fn start_input_gate(
        &self,
        mode: LockMode,
        tx: mpsc::UnboundedSender<PhysicalKeyEvent>,
    ) -> Result<Box<dyn InputGateGuard>, PlatformError> {
        let ctx = Arc::new(ActiveHookContext::new(mode, tx));
        let ctx_for_thread = Arc::clone(&ctx);

        {
            let mut slot = hook_slot().lock().expect("hook mutex");
            *slot = Some(Arc::clone(&ctx));
        }

        let self_pid = unsafe { GetCurrentProcessId() };
        let self_uipi = query_process_uipi_profile(self_pid).unwrap_or_default();

        let (ready_tx, ready_rx) = std::sync::mpsc::channel::<Result<u32, String>>();
        let active_flag = Arc::new(AtomicBool::new(true));
        let active_clone = Arc::clone(&active_flag);

        let join = thread::Builder::new()
            .name("veil-input-gate".into())
            .spawn(move || {
                let tid = unsafe { GetCurrentThreadId() };
                // Disable IMM32 & TSF (WeChat IME, Sogou IME, Microsoft Pinyin, etc.) for the
                // entire `veil-input-gate` GUI thread BEFORE any window is created on this thread
                // (`TIF_DISABLEIME` in kernel `THREADINFO`).
                unsafe {
                    let _ = ImmDisableIME(0);
                }
                let mut kb_hook: HHOOK = unsafe {
                    SetWindowsHookExW(
                        WH_KEYBOARD_LL,
                        Some(low_level_keyboard_proc),
                        std::ptr::null_mut(),
                        0,
                    )
                };
                if kb_hook.is_null() {
                    let err = unsafe { GetLastError() };
                    active_clone.store(false, Ordering::SeqCst);
                    let _ = ready_tx.send(Err(format!("SetWindowsHookExW(KB) failed: {err}")));
                    return;
                }
                // Snapshot pre-held physical keys (e.g. `Ctrl + Alt + L`) immediately upon
                // installing `WH_KEYBOARD_LL` so their matching `WM_KEYUP` passes cleanly to `win32k`.
                ctx_for_thread.snapshot_pre_held_keys();

                let mut ms_hook: HHOOK = unsafe {
                    SetWindowsHookExW(
                        WH_MOUSE_LL,
                        Some(low_level_mouse_proc),
                        std::ptr::null_mut(),
                        0,
                    )
                };
                if ms_hook.is_null() {
                    let err = unsafe { GetLastError() };
                    unsafe { UnhookWindowsHookEx(kb_hook) };
                    active_clone.store(false, Ordering::SeqCst);
                    let _ = ready_tx.send(Err(format!("SetWindowsHookExW(MOUSE) failed: {err}")));
                    return;
                }

                // Force Win32 thread message queue creation before publishing `tid` so
                // `PostThreadMessageW` (both `WM_QUIT` and `WM_APP_REHOOK_INPUT_GATE`) never races.
                let mut msg: MSG = unsafe { zeroed() };
                unsafe {
                    PeekMessageW(&mut msg, std::ptr::null_mut(), 0, 0, PM_NOREMOVE);
                }

                // Save pre-lock external foreground HWND so unlocking seamlessly restores focus
                // back to the user's active editor/browser if no Ghost agent changed focus.
                let pre_lock_fg = unsafe { GetForegroundWindow() };
                let saved_pre_lock_fg_hwnd: HWND = if !pre_lock_fg.is_null() {
                    let mut pre_pid: u32 = 0;
                    unsafe {
                        GetWindowThreadProcessId(pre_lock_fg, &mut pre_pid);
                    }
                    if pre_pid != 0
                        && pre_pid != self_pid
                        && unsafe { IsWindowVisible(pre_lock_fg) != 0 }
                    {
                        pre_lock_fg
                    } else {
                        std::ptr::null_mut()
                    }
                } else {
                    std::ptr::null_mut()
                };

                let focus_sink_hwnd = create_input_focus_sink_window();
                INPUT_GATE_FOCUS_SINK_HWND.store(focus_sink_hwnd as isize, Ordering::Release);
                let mut hotkey_bridge = KernelHotkeyKeyboardBridge::new();
                // Unconditionally claim foreground focus onto Veil's invisible Medium-IL focus sink
                // at lock entry (deactivating remote-desktop/VM keyboard grabbers like mstsc.exe,
                // Sunlogin, UU Remote, ToDesk, VMware, and clearing UIPI; if an Elevated High-IL /
                // UIAccess window refuses to yield focus, arms Channel-2 kernel WM_HOTKEY bridge
                // immediately). Executed before `SetWinEventHook` for zero self-echo.
                reconcile_focus_and_input_bridge(
                    focus_sink_hwnd,
                    self_pid,
                    self_uipi,
                    FocusClaimPolicy::ForceClaim,
                    &mut hotkey_bridge,
                    false,
                );

                INPUT_GATE_REHOOK_PENDING.store(false, Ordering::Release);
                let init_tick = (unsafe { GetTickCount64() } & 0xFFFF_FFFF) as u32;
                INPUT_GATE_LAST_HOOK_TICK.store(init_tick, Ordering::Relaxed);
                INPUT_GATE_TID.store(tid, Ordering::SeqCst);

                // Pure event-driven foreground observer (0 CPU / 0 timers when idle): whenever any
                // top-level window becomes foreground, keep Veil's LL hooks at the LIFO head and
                // defend against UIPI-isolated windows.
                let win_event_hook: HWINEVENTHOOK = unsafe {
                    SetWinEventHook(
                        EVENT_SYSTEM_FOREGROUND,
                        EVENT_SYSTEM_FOREGROUND,
                        std::ptr::null_mut(),
                        Some(foreground_win_event_proc),
                        0,
                        0,
                        WINEVENT_OUTOFCONTEXT,
                    )
                };
                if win_event_hook.is_null() {
                    debug!(
                        err = unsafe { GetLastError() },
                        "SetWinEventHook(EVENT_SYSTEM_FOREGROUND) unavailable; relying on settle & passive starvation check"
                    );
                }

                // Single one-shot post-lock settle timer (auto-killed on first fire). No periodic
                // polling timer is ever armed — idle locked sessions incur zero hook churn.
                let mut settle_timer_id: usize = unsafe {
                    SetTimer(std::ptr::null_mut(), 0, INPUT_GATE_SETTLE_REHOOK_MS, None)
                };
                let mut late_surface_timer_id: usize = 0;
                let mut delayed_timer_id: usize = 0;
                let mut last_rehook_ms: u64 = 0;
                let mut bridge_latched_by_self_starvation = false;
                let mid_lock_policy = if mode == LockMode::Strict {
                    FocusClaimPolicy::ForceClaim
                } else {
                    FocusClaimPolicy::DefendOnly
                };

                let _ = ready_tx.send(Ok(tid));
                info!(
                    ?mode,
                    tid,
                    hotkey_bridge_armed = hotkey_bridge.is_armed(),
                    "Windows 3-channel input gate installed"
                );

                while unsafe { GetMessageW(&mut msg, std::ptr::null_mut(), 0, 0) } > 0 {
                    if msg.hwnd.is_null() {
                        if msg.message == WM_HOTKEY {
                            let hk_id = msg.wParam as i32;
                            if hotkey_bridge.owns_hotkey_id(hk_id) {
                                let now_ms = unsafe { GetTickCount64() };
                                let raw_lp = msg.lParam as usize;
                                let mods = (raw_lp & 0xFFFF) as u32;
                                let vk = ((raw_lp >> 16) & 0xFFFF) as u16;
                                dispatch_non_hook_keydown(
                                    &ctx_for_thread,
                                    vk,
                                    0,
                                    (mods & MOD_SHIFT) != 0,
                                    (mods & MOD_CONTROL) != 0,
                                    (mods & MOD_ALT) != 0,
                                    now_ms,
                                );
                                // `win32k` grants fresh foreground activation rights upon delivering
                                // `WM_HOTKEY`: opportunistically promote to `focus_sink_hwnd` and
                                // disarm the hotkey bridge if foreground acquisition now succeeds.
                                if !bridge_latched_by_self_starvation
                                    && claim_foreground_focus(focus_sink_hwnd, self_pid)
                                {
                                    hotkey_bridge.disarm();
                                    let _ = set_lock_hwnds_uipi_shield(false);
                                }
                            }
                            continue;
                        }
                        if msg.message == WM_APP_REHOOK_INPUT_GATE {
                            INPUT_GATE_REHOOK_PENDING.store(false, Ordering::Release);
                            let kind = msg.wParam;
                            let from_starvation = kind == 1;
                            let from_surface_ready = kind == 2;
                            let was_self_fg = current_foreground_pid() == self_pid;
                            if from_starvation && was_self_fg {
                                bridge_latched_by_self_starvation = true;
                            }
                            ctx_for_thread.on_focus_discontinuity();
                            let claim_policy = if from_starvation || from_surface_ready {
                                FocusClaimPolicy::ForceClaim
                            } else {
                                mid_lock_policy
                            };
                            reconcile_focus_and_input_bridge(
                                focus_sink_hwnd,
                                self_pid,
                                self_uipi,
                                claim_policy,
                                &mut hotkey_bridge,
                                bridge_latched_by_self_starvation,
                            );
                            let now_ms = unsafe { GetTickCount64() };
                            if now_ms.saturating_sub(last_rehook_ms)
                                >= INPUT_GATE_REHOOK_COOLDOWN_MS
                            {
                                let reason = if from_starvation {
                                    "starvation-recovery"
                                } else if from_surface_ready {
                                    "lock-surface-ready"
                                } else {
                                    "foreground-change"
                                };
                                if atomic_rehook_input_gate(&mut kb_hook, &mut ms_hook, reason) {
                                    last_rehook_ms = now_ms;
                                }
                            }
                            if from_surface_ready {
                                // Re-anchor the one-shot post-lock `ForceClaim` settle to 200ms
                                // *after* each Lock surface HWND finishes GPU creation, plus a
                                // 550ms hook-only settle to beat slow ALPC TSF/IME hookers (e.g.
                                // WeChat IME `WeType`) without touching `SetForegroundWindow`.
                                settle_timer_id = unsafe {
                                    SetTimer(
                                        std::ptr::null_mut(),
                                        settle_timer_id,
                                        INPUT_GATE_SETTLE_REHOOK_MS,
                                        None,
                                    )
                                };
                                late_surface_timer_id = unsafe {
                                    SetTimer(
                                        std::ptr::null_mut(),
                                        late_surface_timer_id,
                                        INPUT_GATE_LATE_SURFACE_SETTLE_MS,
                                        None,
                                    )
                                };
                            } else if !from_starvation {
                                // Apps like `mstsc.exe` / VM consoles often install their own
                                // `WH_KEYBOARD_LL` hook asynchronously inside `WM_ACTIVATE` /
                                // `WM_SETFOCUS` shortly after `EVENT_SYSTEM_FOREGROUND`. Arm a
                                // single self-cancelling follow-up timer (also acts as the
                                // trailing edge if a rapid foreground burst hit cooldown).
                                delayed_timer_id = unsafe {
                                    SetTimer(
                                        std::ptr::null_mut(),
                                        delayed_timer_id,
                                        INPUT_GATE_FOREGROUND_FOLLOWUP_MS,
                                        None,
                                    )
                                };
                            }
                            continue;
                        }
                        if msg.message == WM_TIMER {
                            let fired_id = msg.wParam;
                            if settle_timer_id != 0 && fired_id == settle_timer_id {
                                unsafe {
                                    KillTimer(std::ptr::null_mut(), settle_timer_id);
                                }
                                settle_timer_id = 0;
                                ctx_for_thread.on_focus_discontinuity();
                                reconcile_focus_and_input_bridge(
                                    focus_sink_hwnd,
                                    self_pid,
                                    self_uipi,
                                    FocusClaimPolicy::ForceClaim,
                                    &mut hotkey_bridge,
                                    bridge_latched_by_self_starvation,
                                );
                                if atomic_rehook_input_gate(&mut kb_hook, &mut ms_hook, "post-lock")
                                {
                                    last_rehook_ms = unsafe { GetTickCount64() };
                                }
                                continue;
                            }
                            if late_surface_timer_id != 0 && fired_id == late_surface_timer_id {
                                unsafe {
                                    KillTimer(std::ptr::null_mut(), late_surface_timer_id);
                                }
                                late_surface_timer_id = 0;
                                if atomic_rehook_input_gate(
                                    &mut kb_hook,
                                    &mut ms_hook,
                                    "post-surface-late-settle",
                                ) {
                                    last_rehook_ms = unsafe { GetTickCount64() };
                                }
                                continue;
                            }
                            if delayed_timer_id != 0 && fired_id == delayed_timer_id {
                                unsafe {
                                    KillTimer(std::ptr::null_mut(), delayed_timer_id);
                                }
                                delayed_timer_id = 0;
                                reconcile_focus_and_input_bridge(
                                    focus_sink_hwnd,
                                    self_pid,
                                    self_uipi,
                                    mid_lock_policy,
                                    &mut hotkey_bridge,
                                    bridge_latched_by_self_starvation,
                                );
                                if atomic_rehook_input_gate(
                                    &mut kb_hook,
                                    &mut ms_hook,
                                    "foreground-followup",
                                ) {
                                    last_rehook_ms = unsafe { GetTickCount64() };
                                }
                                continue;
                            }
                        }
                    }
                    // Intentionally omit `TranslateMessage(&msg)`: `veil-input-gate` handles raw
                    // virtual keys directly and must NEVER invoke `ImmTranslateMessage` / IME UI.
                    unsafe {
                        DispatchMessageW(&msg);
                    }
                }

                hotkey_bridge.disarm();
                let _ = INPUT_GATE_TID.compare_exchange(tid, 0, Ordering::SeqCst, Ordering::SeqCst);
                INPUT_GATE_REHOOK_PENDING.store(false, Ordering::Release);
                INPUT_GATE_FOCUS_SINK_HWND.store(0, Ordering::Release);
                clear_lock_hwnds_uipi_state();

                unsafe {
                    if settle_timer_id != 0 {
                        KillTimer(std::ptr::null_mut(), settle_timer_id);
                    }
                    if late_surface_timer_id != 0 {
                        KillTimer(std::ptr::null_mut(), late_surface_timer_id);
                    }
                    if delayed_timer_id != 0 {
                        KillTimer(std::ptr::null_mut(), delayed_timer_id);
                    }
                    if !win_event_hook.is_null() {
                        UnhookWinEvent(win_event_hook);
                    }
                    UnhookWindowsHookEx(ms_hook);
                    UnhookWindowsHookEx(kb_hook);
                }
                release_orphaned_pre_held_modifiers(&ctx_for_thread);
                if !focus_sink_hwnd.is_null() {
                    unsafe {
                        if GetForegroundWindow() == focus_sink_hwnd
                            && !saved_pre_lock_fg_hwnd.is_null()
                            && IsWindow(saved_pre_lock_fg_hwnd) != 0
                            && IsWindowVisible(saved_pre_lock_fg_hwnd) != 0
                            && IsHungAppWindow(saved_pre_lock_fg_hwnd) == 0
                        {
                            let _ = SetForegroundWindow(saved_pre_lock_fg_hwnd);
                        }
                        DestroyWindow(focus_sink_hwnd);
                    }
                }
                active_clone.store(false, Ordering::SeqCst);
                info!("Windows 3-channel input gate uninstalled");
            })
            .map_err(|e| PlatformError::HookInitFailed(e.to_string()))?;

        let thread_id = ready_rx
            .recv_timeout(Duration::from_secs(3))
            .map_err(|_| PlatformError::HookInitFailed("hook thread timed out".into()))?
            .map_err(PlatformError::HookInitFailed)?;

        let now32 = (unsafe { GetTickCount64() } & 0xFFFF_FFFF) as u32;
        let initial_os_input_tick = query_last_input_tick().unwrap_or(now32);

        Ok(Box::new(WindowsInputGateGuard {
            thread_id,
            active: active_flag,
            last_checked_os_tick: AtomicU32::new(initial_os_input_tick),
            join: Mutex::new(Some(join)),
        }))
    }

    fn is_secure_desktop_active(&self) -> bool {
        unsafe {
            let desktop = OpenInputDesktop(0, 0, DESKTOP_READOBJECTS);
            if desktop.is_null() {
                // Access denied / null when Winlogon Secure Desktop (Ctrl+Alt+Del / UAC) is active.
                true
            } else {
                CloseDesktop(desktop);
                false
            }
        }
    }

    fn desktop_session_kind(&self) -> DesktopSessionKind {
        query_current_windows_session()
    }

    fn start_session_monitor(
        &self,
        tx: mpsc::UnboundedSender<DesktopSessionKind>,
    ) -> Result<Option<Box<dyn SessionMonitorGuard>>, PlatformError> {
        if let Ok(mut guard) = session_tx_slot().lock() {
            *guard = Some(tx);
        }

        let (ready_tx, ready_rx) = std::sync::mpsc::sync_channel::<Result<u32, String>>(1);
        let join = thread::Builder::new()
            .name("veil-win-wts-monitor".into())
            .spawn(move || {
                let tid = unsafe { GetCurrentThreadId() };
                let class_name: Vec<u16> = "VeilWtsSessionMonitorClass\0".encode_utf16().collect();
                let wc = WNDCLASSW {
                    style: 0,
                    lpfnWndProc: Some(session_listener_wnd_proc),
                    cbClsExtra: 0,
                    cbWndExtra: 0,
                    hInstance: std::ptr::null_mut(),
                    hIcon: std::ptr::null_mut(),
                    hCursor: std::ptr::null_mut(),
                    hbrBackground: std::ptr::null_mut(),
                    lpszMenuName: std::ptr::null(),
                    lpszClassName: class_name.as_ptr(),
                };
                unsafe {
                    if RegisterClassW(&wc) == 0 && GetLastError() != ERROR_CLASS_ALREADY_EXISTS_CODE
                    {
                        let code = GetLastError();
                        let _ = ready_tx.send(Err(format!("RegisterClassW failed: {code}")));
                        return;
                    }
                    // WTSRegisterSessionNotification requires a top-level window (not HWND_MESSAGE).
                    let hwnd = CreateWindowExW(
                        WS_EX_TOOLWINDOW | WS_EX_NOACTIVATE,
                        class_name.as_ptr(),
                        class_name.as_ptr(),
                        WS_POPUP,
                        0,
                        0,
                        0,
                        0,
                        std::ptr::null_mut(),
                        std::ptr::null_mut(),
                        std::ptr::null_mut(),
                        std::ptr::null(),
                    );
                    if hwnd.is_null() {
                        let code = GetLastError();
                        let _ = ready_tx.send(Err(format!("CreateWindowExW failed: {code}")));
                        return;
                    }
                    if WTSRegisterSessionNotification(hwnd, NOTIFY_FOR_THIS_SESSION) == 0 {
                        let code = GetLastError();
                        DestroyWindow(hwnd);
                        let _ = ready_tx.send(Err(format!(
                            "WTSRegisterSessionNotification failed: {code}"
                        )));
                        return;
                    }
                    info!("Windows WTS session notification listener active");
                    let _ = ready_tx.send(Ok(tid));

                    let mut msg: MSG = zeroed();
                    while GetMessageW(&mut msg, std::ptr::null_mut(), 0, 0) > 0 {
                        TranslateMessage(&msg);
                        DispatchMessageW(&msg);
                    }
                    WTSUnRegisterSessionNotification(hwnd);
                    DestroyWindow(hwnd);
                    info!("Windows WTS session notification listener stopped");
                }
            })
            .map_err(|e| PlatformError::OsError {
                api: "spawn_wts_monitor",
                code: e.raw_os_error().unwrap_or(1) as u32,
            })?;

        match ready_rx.recv_timeout(Duration::from_secs(3)) {
            Ok(Ok(thread_id)) => Ok(Some(Box::new(WindowsSessionMonitorGuard {
                thread_id,
                join: Mutex::new(Some(join)),
            }))),
            Ok(Err(reason)) => {
                warn!(%reason, "Windows WTS session listener unavailable; falling back to tick polling");
                Ok(None)
            }
            Err(_) => {
                warn!("Windows WTS session listener timed out; falling back to tick polling");
                Ok(None)
            }
        }
    }

    fn idle_duration_secs(&self) -> u64 {
        unsafe {
            let mut info = LASTINPUTINFO {
                cbSize: size_of::<LASTINPUTINFO>() as u32,
                dwTime: 0,
            };
            if GetLastInputInfo(&mut info) == 0 {
                return 0;
            }
            let now_ms = GetTickCount64();
            let last_ms = info.dwTime as u64;
            let now32 = (now_ms & 0xFFFF_FFFF) as u32;
            let elapsed_ms = now32.wrapping_sub(last_ms as u32) as u64;
            elapsed_ms / 1000
        }
    }

    fn trigger_system_hard_lock(&self) -> Result<(), PlatformError> {
        unsafe {
            if LockWorkStation() == 0 {
                return Err(PlatformError::OsError {
                    api: "LockWorkStation",
                    code: GetLastError(),
                });
            }
        }
        Ok(())
    }

    fn capture_screen_pixel(&self, x: i32, y: i32) -> Result<(u8, u8, u8), PlatformError> {
        unsafe {
            let screen_dc = GetDC(std::ptr::null_mut());
            if screen_dc.is_null() {
                return Err(PlatformError::OsError {
                    api: "GetDC",
                    code: GetLastError(),
                });
            }
            let mem_dc = CreateCompatibleDC(screen_dc);
            let bmp = CreateCompatibleBitmap(screen_dc, 1, 1);
            let old = SelectObject(mem_dc, bmp);
            let ok = BitBlt(mem_dc, 0, 0, 1, 1, screen_dc, x, y, SRCCOPY);
            let color = if ok != 0 {
                GetPixel(mem_dc, 0, 0)
            } else {
                u32::MAX
            };

            SelectObject(mem_dc, old);
            DeleteObject(bmp);
            DeleteDC(mem_dc);
            ReleaseDC(std::ptr::null_mut(), screen_dc);

            if ok == 0 || color == u32::MAX {
                return Err(PlatformError::OsError {
                    api: "BitBlt/GetPixel",
                    code: GetLastError(),
                });
            }

            let r = (color & 0xFF) as u8;
            let g = ((color >> 8) & 0xFF) as u8;
            let b = ((color >> 16) & 0xFF) as u8;
            Ok((r, g, b))
        }
    }
}

struct WindowsInputGateGuard {
    thread_id: u32,
    active: Arc<AtomicBool>,
    last_checked_os_tick: AtomicU32,
    join: Mutex<Option<JoinHandle<()>>>,
}

fn query_last_input_tick() -> Option<u32> {
    unsafe {
        let mut info = LASTINPUTINFO {
            cbSize: size_of::<LASTINPUTINFO>() as u32,
            dwTime: 0,
        };
        if GetLastInputInfo(&mut info) == 0 {
            None
        } else {
            Some(info.dwTime)
        }
    }
}

/// Pure passive starvation detector comparing Windows' kernel input timestamp
/// (`GetLastInputInfo().dwTime`) against the latest tick observed inside Veil's own
/// `WH_KEYBOARD_LL` / `WH_MOUSE_LL` callbacks.
///
/// Returns `(should_advance_checked_tick, starved)`:
/// - Idle (`os_input_tick == last_checked_os_tick`) -> `(false, false)` (zero churn).
/// - Brand-new event (`< 150ms` old) -> `(false, false)` (avoids cross-thread stamp race).
/// - Event observed by Veil (`os_input_tick - last_hook_tick < 250ms`) -> `(true, false)`.
/// - OS input bypassed Veil (`os_input_tick - last_hook_tick >= 250ms`) -> `(true, true)`.
fn detect_input_gate_starvation(
    now_tick: u32,
    os_input_tick: u32,
    last_checked_os_tick: u32,
    last_hook_tick: u32,
) -> (bool, bool) {
    if os_input_tick == last_checked_os_tick {
        return (false, false);
    }
    let event_age_ms = now_tick.wrapping_sub(os_input_tick) as i32;
    if event_age_ms < 150 {
        return (false, false);
    }
    let hook_lag_ms = os_input_tick.wrapping_sub(last_hook_tick) as i32;
    (true, hook_lag_ms >= 250)
}

/// Atomically moves Veil's `WH_KEYBOARD_LL` and `WH_MOUSE_LL` hooks back to the head of Windows'
/// LIFO low-level hook chain (`install new -> unhook old`).
///
/// Installing the replacement before unhooking the predecessor guarantees zero coverage gap AND
/// zero duplicate events during the microsecond overlap:
/// - Physical input is swallowed (`return 1`) by the new head hook before the old hook is reached.
/// - Agent-injected input in `Ghost` mode passes cleanly through both hooks once via `CallNextHookEx`.
/// - If `SetWindowsHookExW` transiently fails (e.g. Secure Desktop active), the existing hook stays intact.
fn atomic_rehook_input_gate(kb_hook: &mut HHOOK, ms_hook: &mut HHOOK, reason: &str) -> bool {
    let mut swapped_any = false;

    let new_kb = unsafe {
        SetWindowsHookExW(
            WH_KEYBOARD_LL,
            Some(low_level_keyboard_proc),
            std::ptr::null_mut(),
            0,
        )
    };
    if !new_kb.is_null() {
        let old_kb = *kb_hook;
        *kb_hook = new_kb;
        if !old_kb.is_null() {
            unsafe {
                UnhookWindowsHookEx(old_kb);
            }
        }
        swapped_any = true;
    } else {
        debug!(
            reason,
            err = unsafe { GetLastError() },
            "atomic WH_KEYBOARD_LL re-hook failed; retaining existing hook"
        );
    }

    let new_ms = unsafe {
        SetWindowsHookExW(
            WH_MOUSE_LL,
            Some(low_level_mouse_proc),
            std::ptr::null_mut(),
            0,
        )
    };
    if !new_ms.is_null() {
        let old_ms = *ms_hook;
        *ms_hook = new_ms;
        if !old_ms.is_null() {
            unsafe {
                UnhookWindowsHookEx(old_ms);
            }
        }
        swapped_any = true;
    } else {
        debug!(
            reason,
            err = unsafe { GetLastError() },
            "atomic WH_MOUSE_LL re-hook failed; retaining existing hook"
        );
    }

    if swapped_any {
        INPUT_GATE_REHOOK_COUNT.fetch_add(1, Ordering::Relaxed);
    }
    swapped_any
}

unsafe extern "system" fn foreground_win_event_proc(
    _hook: HWINEVENTHOOK,
    event: u32,
    hwnd: HWND,
    _id_object: i32,
    _id_child: i32,
    _id_event_thread: u32,
    _event_time_ms: u32,
) {
    if event != EVENT_SYSTEM_FOREGROUND {
        return;
    }
    let sink = INPUT_GATE_FOCUS_SINK_HWND.load(Ordering::Acquire);
    let tray_anchor = TRAY_FOCUS_ANCHOR_HWND.load(Ordering::Acquire);
    if !hwnd.is_null() {
        let raw = hwnd as isize;
        if (sink != 0 && raw == sink) || (tray_anchor != 0 && raw == tray_anchor) {
            // Ignore self-echo when Veil parks foreground on its own Medium-IL focus anchors.
            return;
        }
    }
    if !INPUT_GATE_REHOOK_PENDING.swap(true, Ordering::AcqRel) {
        let tid = INPUT_GATE_TID.load(Ordering::Acquire);
        if tid != 0 {
            let posted = unsafe { PostThreadMessageW(tid, WM_APP_REHOOK_INPUT_GATE, 0, 0) };
            if posted == 0 {
                INPUT_GATE_REHOOK_PENDING.store(false, Ordering::Release);
            }
        } else {
            INPUT_GATE_REHOOK_PENDING.store(false, Ordering::Release);
        }
    }
}

impl InputGateGuard for WindowsInputGateGuard {
    fn is_active(&self) -> bool {
        self.active.load(Ordering::SeqCst)
    }

    fn ensure_healthy(&self) {
        if !self.is_active() {
            return;
        }
        let Some(os_input_tick) = query_last_input_tick() else {
            return;
        };
        let now_tick = (unsafe { GetTickCount64() } & 0xFFFF_FFFF) as u32;
        let prev_checked = self.last_checked_os_tick.load(Ordering::Relaxed);
        let last_hook_tick = INPUT_GATE_LAST_HOOK_TICK.load(Ordering::Relaxed);
        let (advance, starved) =
            detect_input_gate_starvation(now_tick, os_input_tick, prev_checked, last_hook_tick);
        if advance {
            self.last_checked_os_tick
                .store(os_input_tick, Ordering::Relaxed);
        }
        if starved {
            debug!(
                os_input_tick,
                last_hook_tick,
                "Windows input gate detected OS input bypassing hooks; triggering demand-driven atomic re-hook"
            );
            unsafe {
                PostThreadMessageW(self.thread_id, WM_APP_REHOOK_INPUT_GATE, 1, 0);
            }
        }
    }
}

impl Drop for WindowsInputGateGuard {
    fn drop(&mut self) {
        if let Ok(mut slot) = hook_slot().lock() {
            *slot = None;
        }
        unsafe {
            PostThreadMessageW(self.thread_id, WM_QUIT, 0, 0);
        }
        if let Ok(mut j) = self.join.lock() {
            if let Some(handle) = j.take() {
                let _ = handle.join();
            }
        }
    }
}

/// Returns `true` if any visible window belonging to a different process currently sits above
/// `hwnd` in Z-order. Used by `reassert_panel_z_order(Topmost)` to skip no-op `SetWindowPos`
/// churn (especially across multiple Veil lock-screen windows on multi-monitor setups).
unsafe fn has_external_visible_window_above(hwnd: HWND) -> bool {
    let mut self_pid: u32 = 0;
    unsafe {
        GetWindowThreadProcessId(hwnd, &mut self_pid);
    }
    let mut cur = unsafe { GetWindow(hwnd, GW_HWNDPREV) };
    let mut steps = 0usize;
    while !cur.is_null() && steps < 64 {
        steps += 1;
        if unsafe { IsWindowVisible(cur) } != 0 {
            let mut pid: u32 = 0;
            unsafe {
                GetWindowThreadProcessId(cur, &mut pid);
            }
            if pid != 0 && pid != self_pid {
                return true;
            }
        }
        cur = unsafe { GetWindow(cur, GW_HWNDPREV) };
    }
    false
}

fn extract_hwnd(handle: RawWindowHandle) -> Result<HWND, PlatformError> {
    match handle {
        RawWindowHandle::Win32(win32) => Ok(win32.hwnd.get() as *mut c_void),
        _ => Err(PlatformError::InvalidWindowHandle),
    }
}

unsafe extern "system" fn enum_monitors_proc(
    hmonitor: HMONITOR,
    _hdc: HDC,
    _rect: *mut RECT,
    lparam: LPARAM,
) -> i32 {
    let list = unsafe { &mut *(lparam as *mut Vec<MonitorRect>) };
    let mut info: MONITORINFOEXW = unsafe { zeroed() };
    info.monitorInfo.cbSize = size_of::<MONITORINFOEXW>() as u32;

    if unsafe { GetMonitorInfoW(hmonitor, &mut info.monitorInfo) } != 0 {
        let rc = info.monitorInfo.rcMonitor;
        let width = (rc.right - rc.left).max(1) as u32;
        let height = (rc.bottom - rc.top).max(1) as u32;
        let is_primary = (info.monitorInfo.dwFlags & MONITORINFOF_PRIMARY_FLAG) != 0;
        let name_len = info
            .szDevice
            .iter()
            .position(|&c| c == 0)
            .unwrap_or(info.szDevice.len());
        let name = String::from_utf16_lossy(&info.szDevice[..name_len]);

        let mut dpi_x: u32 = 96;
        let mut dpi_y: u32 = 96;
        let scale_factor = if unsafe {
            GetDpiForMonitor(hmonitor, MDT_EFFECTIVE_DPI, &mut dpi_x, &mut dpi_y)
        } == 0
            && dpi_x >= 96
        {
            dpi_x as f32 / 96.0
        } else {
            1.0
        };

        list.push(MonitorRect {
            index: list.len(),
            name,
            x: rc.left,
            y: rc.top,
            width,
            height,
            is_primary,
            scale_factor,
        });
    }
    TRUE
}

unsafe extern "system" fn low_level_mouse_proc(
    code: i32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> LRESULT {
    if code >= 0 {
        INPUT_GATE_LAST_HOOK_TICK.store(
            (unsafe { GetTickCount64() } & 0xFFFF_FFFF) as u32,
            Ordering::Relaxed,
        );
        let maybe_ctx = hook_slot().lock().ok().and_then(|g| g.clone());
        if let Some(ctx) = maybe_ctx {
            let ms = unsafe { &*(lparam as *const MSLLHOOKSTRUCT) };
            let is_injected =
                (ms.flags & (LLMHF_INJECTED_FLAG | LLMHF_LOWER_IL_INJECTED_FLAG)) != 0;

            if ctx.mode == LockMode::Ghost && is_injected {
                // Computer-Use Agent simulated mouse input passes cleanly through!
                return unsafe { CallNextHookEx(std::ptr::null_mut(), code, wparam, lparam) };
            }
            // Real physical mouse movement/click: wake Soft Blackout (throttled) and swallow.
            ctx.notify_physical_activity();
            return 1;
        }
    }
    unsafe { CallNextHookEx(std::ptr::null_mut(), code, wparam, lparam) }
}

unsafe extern "system" fn low_level_keyboard_proc(
    code: i32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> LRESULT {
    if code >= 0 {
        let now_ms = unsafe { GetTickCount64() };
        INPUT_GATE_LAST_HOOK_TICK.store((now_ms & 0xFFFF_FFFF) as u32, Ordering::Relaxed);
        let maybe_ctx = hook_slot().lock().ok().and_then(|g| g.clone());
        if let Some(ctx) = maybe_ctx {
            let kb = unsafe { &*(lparam as *const KBDLLHOOKSTRUCT) };
            let is_injected = (kb.flags & (LLKHF_INJECTED | LLKHF_LOWER_IL_INJECTED)) != 0;

            if ctx.mode == LockMode::Ghost && is_injected {
                // Computer-Use Agent simulated keyboard input passes cleanly through!
                LAST_INJECTED_PASS_TICK_MS.store(now_ms, Ordering::Release);
                return unsafe { CallNextHookEx(std::ptr::null_mut(), code, wparam, lparam) };
            }

            let vk = kb.vkCode as u16;
            let msg = wparam as u32;
            let is_down = msg == WM_KEYDOWN || msg == WM_SYSKEYDOWN;
            let is_up = msg == WM_KEYUP || msg == WM_SYSKEYUP;

            if is_down {
                ctx.notify_physical_activity();
            }

            // Track physical modifier keys per left/right key and pass through the single matching
            // `WM_KEYUP` of any modifier that was already held BEFORE lock (e.g. `Ctrl+Alt` from
            // `Ctrl+Alt+L`), so `win32k` clears `gafAsyncKeyState` naturally.
            if modifier_bit_for_vk(vk) != 0 {
                ctx.update_modifier(vk, is_down, now_ms);
                if is_down && matches!(vk, VK_LWIN | VK_RWIN) && !ctx.is_pre_held(vk) {
                    let _ = ctx.tx.send(PhysicalKeyEvent::BlockedShortcut("Win".into()));
                }
                if is_up && ctx.take_pre_held_release(vk) {
                    return unsafe { CallNextHookEx(std::ptr::null_mut(), code, wparam, lparam) };
                }
                return 1;
            }

            // Allow CapsLock & NumLock hardware toggle keys through `win32k` so users are never
            // trapped in accidental uppercase or disabled numpad digits while locked.
            if matches!(vk, VK_CAPITAL | VK_NUMLOCK) {
                let _ = ctx.take_pre_held_release(vk);
                if is_down {
                    let currently_on = unsafe { (GetKeyState(vk as i32) & 1) != 0 };
                    let next_on = !currently_on;
                    let label = if vk == VK_CAPITAL {
                        if next_on {
                            "Caps Lock ON"
                        } else {
                            "Caps Lock OFF"
                        }
                    } else if next_on {
                        "Num Lock ON"
                    } else {
                        "Num Lock OFF"
                    };
                    let _ = ctx.tx.send(PhysicalKeyEvent::InputHint(label.into()));
                }
                return unsafe { CallNextHookEx(std::ptr::null_mut(), code, wparam, lparam) };
            }

            if is_up {
                if ctx.take_pre_held_release(vk) {
                    return unsafe { CallNextHookEx(std::ptr::null_mut(), code, wparam, lparam) };
                }
                return 1;
            }

            if is_down {
                // Suppress hardware auto-repeat of non-modifier keys held across lock entry
                // (e.g. holding `'L'` in `Ctrl+Alt+L` for 300ms while locking).
                if ctx.is_pre_held(vk) {
                    return 1;
                }
                ctx.record_dispatched_key(vk, now_ms);

                let (shift, ctrl, alt, altgr) = ctx.effective_modifiers(now_ms);

                if alt && vk == VK_TAB {
                    let _ = ctx
                        .tx
                        .send(PhysicalKeyEvent::BlockedShortcut("Alt+Tab".into()));
                    return 1;
                }
                if alt && vk == VK_F4 {
                    let _ = ctx
                        .tx
                        .send(PhysicalKeyEvent::BlockedShortcut("Alt+F4".into()));
                    return 1;
                }
                if ctrl && vk == VK_ESCAPE {
                    let _ = ctx
                        .tx
                        .send(PhysicalKeyEvent::BlockedShortcut("Ctrl+Esc".into()));
                    return 1;
                }

                match vk {
                    VK_RETURN => {
                        let _ = ctx.tx.send(PhysicalKeyEvent::Enter);
                    }
                    VK_BACK => {
                        let ev = if ctrl {
                            PhysicalKeyEvent::Clear
                        } else {
                            PhysicalKeyEvent::Backspace
                        };
                        let _ = ctx.tx.send(ev);
                    }
                    VK_ESCAPE => {
                        let _ = ctx.tx.send(PhysicalKeyEvent::Clear);
                    }
                    VK_TAB => {
                        let _ = ctx.tx.send(PhysicalKeyEvent::InputHint(
                            "Password prompt ready · type password and press Enter".into(),
                        ));
                    }
                    _ if !ctrl && !alt => {
                        match translate_physical_key(vk, kb.scanCode, shift, false) {
                            PhysicalKeyTranslation::Char(ch) => {
                                let _ = ctx.tx.send(PhysicalKeyEvent::Char(ch));
                            }
                            PhysicalKeyTranslation::NumLockOffHint => {
                                let _ = ctx.tx.send(PhysicalKeyEvent::InputHint(
                                    "Num Lock is OFF · press Num Lock to type numpad digits".into(),
                                ));
                            }
                            PhysicalKeyTranslation::None => {}
                        }
                    }
                    _ if altgr => match translate_physical_key(vk, kb.scanCode, shift, true) {
                        PhysicalKeyTranslation::Char(ch) => {
                            let _ = ctx.tx.send(PhysicalKeyEvent::Char(ch));
                        }
                        _ => {
                            let _ = ctx.tx.send(PhysicalKeyEvent::BlockedShortcut(
                                format_modifier_shortcut(ctrl, alt, shift, vk),
                            ));
                        }
                    },
                    _ => {
                        let _ = ctx.tx.send(PhysicalKeyEvent::BlockedShortcut(
                            format_modifier_shortcut(ctrl, alt, shift, vk),
                        ));
                    }
                }
            }

            // Swallow ALL physical keyboard events so nothing leaks to underlying apps.
            return 1;
        }
    }
    unsafe { CallNextHookEx(std::ptr::null_mut(), code, wparam, lparam) }
}

fn format_modifier_shortcut(ctrl: bool, alt: bool, shift: bool, vk: u16) -> String {
    let mut parts: Vec<&'static str> = Vec::with_capacity(4);
    if ctrl {
        parts.push("Ctrl");
    }
    if alt {
        parts.push("Alt");
    }
    if shift {
        parts.push("Shift");
    }
    let mut out = parts.join("+");
    if let Some(ch) = translate_vk_fallback(vk, false, true)
        && !ch.is_whitespace()
    {
        if !out.is_empty() {
            out.push('+');
        }
        out.push(ch);
    }
    out
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum PhysicalKeyTranslation {
    Char(char),
    NumLockOffHint,
    None,
}

/// Deterministic ANSI US hardware virtual-key fallback ensuring letters, digits, space, and
/// standard punctuation ALWAYS translate even when an IME, dead-key state, or non-Latin keyboard
/// layout causes `ToUnicodeEx` to return `<= 0`.
fn translate_vk_fallback(vk: u16, shift_down: bool, caps_on: bool) -> Option<char> {
    match vk {
        0x41..=0x5A => {
            let upper = shift_down ^ caps_on;
            let offset = (vk as u8) - b'A';
            let ch = if upper { b'A' + offset } else { b'a' + offset };
            Some(ch as char)
        }
        0x30..=0x39 => {
            if !shift_down {
                Some((vk as u8) as char)
            } else {
                Some(match vk as u8 {
                    b'1' => '!',
                    b'2' => '@',
                    b'3' => '#',
                    b'4' => '$',
                    b'5' => '%',
                    b'6' => '^',
                    b'7' => '&',
                    b'8' => '*',
                    b'9' => '(',
                    b'0' => ')',
                    _ => unreachable!(),
                })
            }
        }
        VK_SPACE => Some(' '),
        VK_MULTIPLY => Some('*'),
        VK_ADD => Some('+'),
        VK_SUBTRACT => Some('-'),
        VK_DIVIDE => Some('/'),
        VK_OEM_MINUS => Some(if shift_down { '_' } else { '-' }),
        VK_OEM_PLUS => Some(if shift_down { '+' } else { '=' }),
        VK_OEM_4 => Some(if shift_down { '{' } else { '[' }),
        VK_OEM_6 => Some(if shift_down { '}' } else { ']' }),
        VK_OEM_5 | VK_OEM_102 => Some(if shift_down { '|' } else { '\\' }),
        VK_OEM_1 => Some(if shift_down { ':' } else { ';' }),
        VK_OEM_7 => Some(if shift_down { '"' } else { '\'' }),
        VK_OEM_COMMA => Some(if shift_down { '<' } else { ',' }),
        VK_OEM_PERIOD => Some(if shift_down { '>' } else { '.' }),
        VK_OEM_2 => Some(if shift_down { '?' } else { '/' }),
        VK_OEM_3 => Some(if shift_down { '~' } else { '`' }),
        _ => None,
    }
}

fn translate_physical_key(
    vk: u16,
    scan_code: u32,
    shift_down: bool,
    altgr_down: bool,
) -> PhysicalKeyTranslation {
    let numlock_on = unsafe { (GetKeyState(VK_NUMLOCK as i32) & 1) != 0 };

    // Handle dedicated Numpad digits & operators deterministically (fixes `key_state[VK_NUMLOCK]`
    // omission where `ToUnicodeEx` previously treated `VK_NUMPAD0..9` as navigation keys!).
    if !altgr_down {
        match vk {
            VK_MULTIPLY => return PhysicalKeyTranslation::Char('*'),
            VK_ADD => return PhysicalKeyTranslation::Char('+'),
            VK_SUBTRACT => return PhysicalKeyTranslation::Char('-'),
            VK_DIVIDE => return PhysicalKeyTranslation::Char('/'),
            vk if (VK_NUMPAD0..=VK_NUMPAD9).contains(&vk) => {
                return if numlock_on && !shift_down {
                    let digit = (b'0' + (vk - VK_NUMPAD0) as u8) as char;
                    PhysicalKeyTranslation::Char(digit)
                } else if !numlock_on {
                    PhysicalKeyTranslation::NumLockOffHint
                } else {
                    PhysicalKeyTranslation::None
                };
            }
            VK_DECIMAL if !numlock_on => return PhysicalKeyTranslation::NumLockOffHint,
            _ => {}
        }
    }

    let mut key_state = [0u8; 256];
    if shift_down {
        key_state[VK_SHIFT as usize] = 0x80;
        key_state[VK_LSHIFT as usize] = 0x80;
    }
    let caps_on = unsafe { (GetKeyState(VK_CAPITAL as i32) & 1) != 0 };
    if caps_on {
        key_state[VK_CAPITAL as usize] = 0x01;
    }
    if numlock_on {
        key_state[VK_NUMLOCK as usize] = 0x01;
    }
    if altgr_down {
        key_state[VK_CONTROL as usize] = 0x80;
        key_state[VK_LCONTROL as usize] = 0x80;
        key_state[VK_MENU as usize] = 0x80;
        key_state[VK_RMENU as usize] = 0x80;
    }

    let mut buf = [0u16; 8];
    let sc = if scan_code != 0 {
        scan_code
    } else {
        unsafe { MapVirtualKeyW(vk as u32, MAPVK_VK_TO_VSC) }
    };

    let len = unsafe {
        let fg_hwnd = GetForegroundWindow();
        let fg_tid = if !fg_hwnd.is_null() {
            GetWindowThreadProcessId(fg_hwnd, std::ptr::null_mut())
        } else {
            0
        };
        let mut layout = GetKeyboardLayout(fg_tid);
        if layout.is_null() {
            layout = GetKeyboardLayout(0);
        }
        ToUnicodeEx(
            vk as u32,
            sc,
            key_state.as_ptr(),
            buf.as_mut_ptr(),
            buf.len() as i32,
            TO_UNICODE_NO_STATE_CHANGE,
            layout,
        )
    };

    if len > 0 {
        let s = String::from_utf16_lossy(&buf[..len as usize]);
        if let Some(ch) = s.chars().find(|c| !c.is_control()) {
            return PhysicalKeyTranslation::Char(ch);
        }
    } else if len < 0 {
        // Dead key on US-International / European layouts (e.g. `'`, `"`, `^`, `` ` ``, `~`):
        // `buf[0]` holds the spacing dead-key glyph when available; otherwise fall back to VK map.
        if buf[0] != 0
            && let Some(ch) = char::from_u32(u32::from(buf[0]))
            && ch.is_ascii_graphic()
        {
            return PhysicalKeyTranslation::Char(ch);
        }
    }

    if !altgr_down {
        if vk == VK_DECIMAL && numlock_on && !shift_down {
            return PhysicalKeyTranslation::Char('.');
        }
        if let Some(ch) = translate_vk_fallback(vk, shift_down, caps_on) {
            return PhysicalKeyTranslation::Char(ch);
        }
    }
    PhysicalKeyTranslation::None
}

const WINDOWS_RUN_SUBKEY: &str = r"Software\Microsoft\Windows\CurrentVersion\Run";

fn to_wide_nul(s: &str) -> Vec<u16> {
    s.encode_utf16().chain(std::iter::once(0)).collect()
}

fn set_run_key_value(value_name: &str, enabled: bool, command: &str) -> Result<(), PlatformError> {
    let subkey_w = to_wide_nul(WINDOWS_RUN_SUBKEY);
    let value_w = to_wide_nul(value_name);

    if enabled {
        let mut hkey: HKEY = std::ptr::null_mut();
        let rc = unsafe {
            RegCreateKeyExW(
                HKEY_CURRENT_USER,
                subkey_w.as_ptr(),
                0,
                std::ptr::null(),
                REG_OPTION_NON_VOLATILE,
                KEY_SET_VALUE,
                std::ptr::null(),
                &mut hkey,
                std::ptr::null_mut(),
            )
        };
        if rc != ERROR_SUCCESS {
            return Err(PlatformError::OsError {
                api: "RegCreateKeyExW",
                code: rc,
            });
        }

        let data_w = to_wide_nul(command);
        let byte_len = (data_w.len() * size_of::<u16>()) as u32;
        let set_rc = unsafe {
            RegSetValueExW(
                hkey,
                value_w.as_ptr(),
                0,
                REG_SZ,
                data_w.as_ptr() as *const u8,
                byte_len,
            )
        };
        unsafe {
            RegCloseKey(hkey);
        }
        if set_rc != ERROR_SUCCESS {
            return Err(PlatformError::OsError {
                api: "RegSetValueExW",
                code: set_rc,
            });
        }
        Ok(())
    } else {
        let mut hkey: HKEY = std::ptr::null_mut();
        let rc = unsafe {
            RegOpenKeyExW(
                HKEY_CURRENT_USER,
                subkey_w.as_ptr(),
                0,
                KEY_SET_VALUE,
                &mut hkey,
            )
        };
        if rc == ERROR_FILE_NOT_FOUND {
            return Ok(());
        }
        if rc != ERROR_SUCCESS {
            return Err(PlatformError::OsError {
                api: "RegOpenKeyExW",
                code: rc,
            });
        }
        let del_rc = unsafe { RegDeleteValueW(hkey, value_w.as_ptr()) };
        unsafe {
            RegCloseKey(hkey);
        }
        if del_rc == ERROR_SUCCESS || del_rc == ERROR_FILE_NOT_FOUND {
            Ok(())
        } else {
            Err(PlatformError::OsError {
                api: "RegDeleteValueW",
                code: del_rc,
            })
        }
    }
}

fn query_run_key_value(value_name: &str) -> Result<Option<String>, PlatformError> {
    let subkey_w = to_wide_nul(WINDOWS_RUN_SUBKEY);
    let value_w = to_wide_nul(value_name);

    let mut hkey: HKEY = std::ptr::null_mut();
    let rc = unsafe {
        RegOpenKeyExW(
            HKEY_CURRENT_USER,
            subkey_w.as_ptr(),
            0,
            KEY_QUERY_VALUE,
            &mut hkey,
        )
    };
    if rc == ERROR_FILE_NOT_FOUND {
        return Ok(None);
    }
    if rc != ERROR_SUCCESS {
        return Err(PlatformError::OsError {
            api: "RegOpenKeyExW",
            code: rc,
        });
    }

    let mut value_type: u32 = 0;
    let mut byte_len: u32 = 0;
    let size_rc = unsafe {
        RegQueryValueExW(
            hkey,
            value_w.as_ptr(),
            std::ptr::null_mut(),
            &mut value_type,
            std::ptr::null_mut(),
            &mut byte_len,
        )
    };
    if size_rc == ERROR_FILE_NOT_FOUND {
        unsafe {
            RegCloseKey(hkey);
        }
        return Ok(None);
    }
    if size_rc != ERROR_SUCCESS {
        unsafe {
            RegCloseKey(hkey);
        }
        return Err(PlatformError::OsError {
            api: "RegQueryValueExW",
            code: size_rc,
        });
    }

    let u16_len = (byte_len as usize).div_ceil(size_of::<u16>());
    let mut buf = vec![0u16; u16_len.max(1)];
    let mut read_len = (buf.len() * size_of::<u16>()) as u32;
    let read_rc = unsafe {
        RegQueryValueExW(
            hkey,
            value_w.as_ptr(),
            std::ptr::null_mut(),
            &mut value_type,
            buf.as_mut_ptr() as *mut u8,
            &mut read_len,
        )
    };
    unsafe {
        RegCloseKey(hkey);
    }
    if read_rc == ERROR_FILE_NOT_FOUND {
        return Ok(None);
    }
    if read_rc != ERROR_SUCCESS {
        return Err(PlatformError::OsError {
            api: "RegQueryValueExW",
            code: read_rc,
        });
    }

    let actual_u16s = (read_len as usize) / size_of::<u16>();
    let slice = &buf[..actual_u16s.min(buf.len())];
    let trimmed = match slice.iter().position(|&c| c == 0) {
        Some(pos) => &slice[..pos],
        None => slice,
    };
    Ok(Some(String::from_utf16_lossy(trimmed)))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn windows_registry_run_key_round_trip_supports_spaces_and_unicode() {
        let test_val = format!("VeilAutostartTest_{}", std::process::id());
        // Ensure clean slate before and after test.
        let _ = set_run_key_value(&test_val, false, "");

        let cmd = format_launch_at_startup_command(Path::new(
            r"\\?\C:\Users\测试 User\AppData\Local\Veil\veil.exe",
        ));
        assert_eq!(
            cmd,
            r#""C:\Users\测试 User\AppData\Local\Veil\veil.exe" daemon --minimized"#
        );

        set_run_key_value(&test_val, true, &cmd).expect("write HKCU Run test value");
        let queried = query_run_key_value(&test_val).expect("query HKCU Run test value");
        assert_eq!(queried.as_deref(), Some(cmd.as_str()));

        // Update existing value in place.
        let cmd2 = r#""C:\Program Files\Veil\veil.exe" daemon --minimized"#;
        set_run_key_value(&test_val, true, cmd2).expect("update HKCU Run test value");
        assert_eq!(
            query_run_key_value(&test_val)
                .expect("query updated value")
                .as_deref(),
            Some(cmd2)
        );

        // Delete & verify idempotence.
        set_run_key_value(&test_val, false, "").expect("delete HKCU Run test value");
        assert_eq!(
            query_run_key_value(&test_val).expect("query after delete"),
            None
        );
        set_run_key_value(&test_val, false, "").expect("idempotent second delete");
    }

    #[test]
    fn windows_session_classifier_distinguishes_console_rdp_and_disconnected() {
        // Active physical console (including third-party remote tools like Sunlogin / UU Remote)
        assert_eq!(
            classify_windows_session(Some(0), Some(0), false),
            DesktopSessionKind::Console
        );
        // Active Windows RDP session (protocol 2 = RDP)
        assert_eq!(
            classify_windows_session(Some(0), Some(2), true),
            DesktopSessionKind::RemoteDesktop
        );
        // RemoteFX / vGPU RDP where SM_REMOTESESSION may be false but WTS protocol is RDP
        assert_eq!(
            classify_windows_session(Some(0), Some(2), false),
            DesktopSessionKind::RemoteDesktop
        );
        // Fallback when WTS queries fail but SM_REMOTESESSION is true
        assert_eq!(
            classify_windows_session(None, None, true),
            DesktopSessionKind::RemoteDesktop
        );
        // Disconnected RDP session (physical screen is locked at Winlogon)
        assert_eq!(
            classify_windows_session(Some(WTSDisconnected), Some(2), true),
            DesktopSessionKind::Disconnected
        );
        assert_eq!(
            classify_windows_session(Some(WTSDisconnected), Some(0), false),
            DesktopSessionKind::Disconnected
        );
    }

    #[test]
    fn windows_live_wts_session_query_and_monitor_lifecycle_work_cleanly() {
        let backend = WindowsBackend::new();
        let kind = backend.desktop_session_kind();
        assert!(matches!(
            kind,
            DesktopSessionKind::Console
                | DesktopSessionKind::RemoteDesktop
                | DesktopSessionKind::Disconnected
        ));

        let (tx, _rx) = mpsc::unbounded_channel();
        let guard = backend
            .start_session_monitor(tx)
            .expect("start_session_monitor should succeed");
        assert!(
            guard.is_some(),
            "Windows WTS session monitor should register cleanly"
        );
        // Dropping the guard must post WM_QUIT, unregister WTS notification, destroy the hidden
        // window, and join the thread without hanging.
        drop(guard);
    }

    #[test]
    fn windows_input_gate_starvation_detector_avoids_false_positives_and_catches_hijack() {
        // 1. Idle (OS input tick unchanged) -> no-op, zero churn.
        assert_eq!(
            detect_input_gate_starvation(20_000, 10_000, 10_000, 10_000),
            (false, false)
        );
        // 2. Healthy input (hook observed the same event) -> advance checked tick, not starved.
        assert_eq!(
            detect_input_gate_starvation(20_500, 20_000, 10_000, 20_002),
            (true, false)
        );
        // 3. Cross-thread race right as an event arrives (<150ms old) -> defer, zero false positive.
        assert_eq!(
            detect_input_gate_starvation(20_005, 20_000, 10_000, 10_000),
            (false, false)
        );
        // 4. Competing hook swallowed input (or Windows evicted hook) -> starved!
        assert_eq!(
            detect_input_gate_starvation(20_500, 20_000, 10_000, 10_000),
            (true, true)
        );
        // 5. 32-bit GetTickCount wraparound safety.
        let prev = u32::MAX - 500;
        let os_tick = 100;
        let now = 400;
        assert_eq!(
            detect_input_gate_starvation(now, os_tick, prev, prev),
            (true, true)
        );
        assert_eq!(
            detect_input_gate_starvation(now, os_tick, prev, 102),
            (true, false)
        );
    }

    #[test]
    fn windows_input_gate_rehooks_atomically_with_zero_idle_churn_and_drops_cleanly() {
        let backend = WindowsBackend::new();
        let before = INPUT_GATE_REHOOK_COUNT.load(Ordering::Relaxed);
        let (tx, _rx) = mpsc::unbounded_channel();

        let guard = backend
            .start_input_gate(LockMode::Ghost, tx)
            .expect("start_input_gate should succeed on Windows");
        assert!(guard.is_active(), "input gate should report active");

        let tid = INPUT_GATE_TID.load(Ordering::SeqCst);
        assert_ne!(tid, 0, "input gate thread id should be published");

        // Wait past the 200ms one-shot post-lock settle timer and confirm it fired once.
        thread::sleep(Duration::from_millis(280));
        let after_settle = INPUT_GATE_REHOOK_COUNT.load(Ordering::Relaxed);
        assert_eq!(
            after_settle,
            before + 1,
            "expected exactly one post-lock settle re-hook (before={before}, after={after_settle})"
        );

        // Wait past the cooldown window with no foreground changes -> verify ZERO idle churn!
        thread::sleep(Duration::from_millis(280));
        let after_idle = INPUT_GATE_REHOOK_COUNT.load(Ordering::Relaxed);
        assert_eq!(
            after_idle, after_settle,
            "idle locked session must perform zero periodic re-hooks (settle={after_settle}, idle={after_idle})"
        );
        assert!(
            guard.is_active(),
            "input gate must remain active across atomic re-hook"
        );

        // Simulate a foreground change notification (`EVENT_SYSTEM_FOREGROUND` -> `WM_APP_REHOOK_INPUT_GATE`)
        // and confirm both the immediate re-hook and the 120ms trailing follow-up fire once each.
        unsafe {
            PostThreadMessageW(tid, WM_APP_REHOOK_INPUT_GATE, 0, 0);
        }
        thread::sleep(Duration::from_millis(220));
        let after_fg = INPUT_GATE_REHOOK_COUNT.load(Ordering::Relaxed);
        assert_eq!(
            after_fg,
            after_idle + 2,
            "expected leading + trailing foreground re-hooks (idle={after_idle}, after_fg={after_fg})"
        );

        // Dropping the guard must kill timers, unhook WinEvent + LL hooks, clear tid, and join cleanly.
        drop(guard);
        assert_eq!(
            INPUT_GATE_TID.load(Ordering::SeqCst),
            0,
            "input gate thread id should be cleared on clean teardown"
        );
        assert_eq!(
            INPUT_GATE_FOCUS_SINK_HWND.load(Ordering::SeqCst),
            0,
            "focus sink HWND should be destroyed and cleared on clean teardown"
        );
        assert!(
            !INPUT_GATE_UIPI_SHIELD_ACTIVE.load(Ordering::SeqCst),
            "UIPI click shield should be reset on clean teardown"
        );
    }

    #[test]
    fn windows_vk_fallback_covers_all_ascii_letters_digits_and_shifted_punctuation() {
        // Letters obey `shift_down ^ caps_on`.
        assert_eq!(translate_vk_fallback(b'A' as u16, false, false), Some('a'));
        assert_eq!(translate_vk_fallback(b'A' as u16, true, false), Some('A'));
        assert_eq!(translate_vk_fallback(b'A' as u16, false, true), Some('A'));
        assert_eq!(translate_vk_fallback(b'A' as u16, true, true), Some('a'));
        assert_eq!(translate_vk_fallback(b'Z' as u16, false, false), Some('z'));
        assert_eq!(translate_vk_fallback(b'Z' as u16, true, false), Some('Z'));

        // Number row unshifted and shifted symbols.
        let shifted_digits = [
            (b'1', '!'),
            (b'2', '@'),
            (b'3', '#'),
            (b'4', '$'),
            (b'5', '%'),
            (b'6', '^'),
            (b'7', '&'),
            (b'8', '*'),
            (b'9', '('),
            (b'0', ')'),
        ];
        for (vk, shifted) in shifted_digits {
            assert_eq!(
                translate_vk_fallback(vk as u16, false, false),
                Some(vk as char)
            );
            assert_eq!(
                translate_vk_fallback(vk as u16, true, true),
                Some(shifted),
                "CapsLock must not affect shifted top-row digits"
            );
        }

        // Standard ANSI US punctuation & Numpad operators.
        let oem_pairs = [
            (VK_OEM_MINUS, '-', '_'),
            (VK_OEM_PLUS, '=', '+'),
            (VK_OEM_4, '[', '{'),
            (VK_OEM_6, ']', '}'),
            (VK_OEM_5, '\\', '|'),
            (VK_OEM_102, '\\', '|'),
            (VK_OEM_1, ';', ':'),
            (VK_OEM_7, '\'', '"'),
            (VK_OEM_COMMA, ',', '<'),
            (VK_OEM_PERIOD, '.', '>'),
            (VK_OEM_2, '/', '?'),
            (VK_OEM_3, '`', '~'),
        ];
        for (vk, unshifted, shifted) in oem_pairs {
            assert_eq!(translate_vk_fallback(vk, false, false), Some(unshifted));
            assert_eq!(translate_vk_fallback(vk, true, false), Some(shifted));
        }
        assert_eq!(translate_vk_fallback(VK_SPACE, false, false), Some(' '));
        assert_eq!(translate_vk_fallback(VK_MULTIPLY, false, false), Some('*'));
        assert_eq!(translate_vk_fallback(VK_ADD, false, false), Some('+'));
        assert_eq!(translate_vk_fallback(VK_SUBTRACT, false, false), Some('-'));
        assert_eq!(translate_vk_fallback(VK_DIVIDE, false, false), Some('/'));
    }

    #[test]
    fn windows_translate_physical_key_handles_numpad_and_printable_keys_deterministically() {
        // Numpad operators work regardless of NumLock state.
        assert_eq!(
            translate_physical_key(VK_MULTIPLY, 0, false, false),
            PhysicalKeyTranslation::Char('*')
        );
        assert_eq!(
            translate_physical_key(VK_ADD, 0, false, false),
            PhysicalKeyTranslation::Char('+')
        );
        assert_eq!(
            translate_physical_key(VK_SUBTRACT, 0, false, false),
            PhysicalKeyTranslation::Char('-')
        );
        assert_eq!(
            translate_physical_key(VK_DIVIDE, 0, false, false),
            PhysicalKeyTranslation::Char('/')
        );

        let numlock_on = unsafe { (GetKeyState(VK_NUMLOCK as i32) & 1) != 0 };
        for i in 0u16..=9 {
            let vk = VK_NUMPAD0 + i;
            let got = translate_physical_key(vk, 0, false, false);
            if numlock_on {
                let expected = (b'0' + i as u8) as char;
                assert_eq!(
                    got,
                    PhysicalKeyTranslation::Char(expected),
                    "Numpad {i} must translate to '{expected}' when NumLock is ON"
                );
            } else {
                assert_eq!(
                    got,
                    PhysicalKeyTranslation::NumLockOffHint,
                    "Numpad {i} must emit NumLockOffHint (never silent None) when NumLock is OFF"
                );
            }
        }
    }

    #[test]
    fn windows_modifier_reconciler_heals_pre_held_ctrl_alt_without_dropping_post_lock_shift() {
        let pre_ctrl_alt = MOD_LCTRL | MOD_LALT;

        // 1. OS async key state already shows Left Ctrl released -> cleared in 0ms!
        assert_eq!(
            reconcile_modifier_mask(pre_ctrl_alt, 1_000, 1_020, MOD_LALT, pre_ctrl_alt),
            MOD_LALT
        );
        assert_eq!(
            reconcile_modifier_mask(pre_ctrl_alt, 1_000, 1_020, 0, pre_ctrl_alt),
            0
        );

        // 2. Pre-held Ctrl+Alt missed WM_KEYUP across UIPI/Secure Desktop -> auto-cleared after timeout
        //    so password characters are never silently blocked.
        assert_eq!(
            reconcile_modifier_mask(
                pre_ctrl_alt,
                1_000,
                1_000 + PRE_HELD_MODIFIER_STALE_MS,
                pre_ctrl_alt,
                pre_ctrl_alt
            ),
            0
        );

        // 3. Post-lock Shift (`pre_held_mod_mask == 0`) held for 10s on a non-repeating laptop keyboard
        //    must NOT be cleared prematurely.
        assert_eq!(
            reconcile_modifier_mask(MOD_LSHIFT, 1_000, 11_000, 0, 0),
            MOD_LSHIFT
        );
    }

    #[test]
    fn windows_pre_held_hotkey_lifecycle_passes_single_keyup_and_suppresses_autorepeat() {
        let (tx, _rx) = mpsc::unbounded_channel();
        let ctx = ActiveHookContext::new(LockMode::Ghost, tx);

        // Simulate `Ctrl + Alt + L` held down at lock entry.
        let vk_l = b'L' as u16;
        ctx.pre_held_keys[VK_LCONTROL as usize].store(true, Ordering::Release);
        ctx.pre_held_keys[VK_CONTROL as usize].store(true, Ordering::Release);
        ctx.pre_held_keys[VK_LMENU as usize].store(true, Ordering::Release);
        ctx.pre_held_keys[VK_MENU as usize].store(true, Ordering::Release);
        ctx.pre_held_keys[vk_l as usize].store(true, Ordering::Release);
        ctx.modifier_mask
            .store(MOD_LCTRL | MOD_LALT, Ordering::Release);

        // Pre-lock `'L'` is still marked pre-held (suppresses auto-repeat KEYDOWN).
        assert!(ctx.is_pre_held(vk_l));

        // First physical KEYUP for `'L'`, `Alt`, `Ctrl` returns `true` (pass through to `win32k`).
        assert!(ctx.take_pre_held_release(vk_l));
        assert!(!ctx.is_pre_held(vk_l));
        assert!(
            !ctx.take_pre_held_release(vk_l),
            "post-lock L KEYUP must be swallowed"
        );

        ctx.update_modifier(VK_LMENU, false, 100);
        assert!(ctx.take_pre_held_release(VK_LMENU));
        assert!(
            !ctx.is_pre_held(VK_MENU),
            "generic VK_MENU must clear when L/R clear"
        );
        assert!(!ctx.take_pre_held_release(VK_LMENU));

        ctx.update_modifier(VK_LCONTROL, false, 110);
        assert!(ctx.take_pre_held_release(VK_LCONTROL));
        assert!(
            !ctx.is_pre_held(VK_CONTROL),
            "generic VK_CONTROL must clear when L/R clear"
        );
        assert!(!ctx.take_pre_held_release(VK_LCONTROL));

        assert_eq!(ctx.effective_modifiers(120), (false, false, false, false));

        // AltGr (`LCtrl + RAlt`) is recognized cleanly for international password symbols.
        ctx.update_modifier(VK_LCONTROL, true, 200);
        ctx.update_modifier(VK_RMENU, true, 200);
        assert_eq!(ctx.effective_modifiers(210), (false, true, true, true));
    }

    #[test]
    fn windows_uipi_isolation_classifier_and_live_process_profile_work_cleanly() {
        let medium = ProcessUipiProfile {
            integrity_rid: 0x2000,
            ui_access: false,
        };
        // Low & standard Medium-IL windows do NOT block WH_KEYBOARD_LL (leave focus untouched for Ghost Mode).
        assert!(!is_target_uipi_isolated(
            medium,
            Ok(ProcessUipiProfile {
                integrity_rid: 0x1000,
                ui_access: false
            })
        ));
        assert!(!is_target_uipi_isolated(medium, Ok(medium)));

        // Medium+UIAccess (osk.exe / Magnifier), High-IL (Admin), and System-IL DO block Medium-IL WH_KEYBOARD_LL.
        assert!(is_target_uipi_isolated(
            medium,
            Ok(ProcessUipiProfile {
                integrity_rid: 0x2000,
                ui_access: true
            })
        ));
        assert!(is_target_uipi_isolated(
            medium,
            Ok(ProcessUipiProfile {
                integrity_rid: 0x3000,
                ui_access: false
            })
        ));
        assert!(is_target_uipi_isolated(
            medium,
            Ok(ProcessUipiProfile {
                integrity_rid: 0x4000,
                ui_access: false
            })
        ));

        // Access-denied protected processes count as UIPI-isolated; exited PIDs (87) do not.
        assert!(is_target_uipi_isolated(medium, Err(ERROR_ACCESS_DENIED)));
        assert!(!is_target_uipi_isolated(medium, Err(87)));

        // Live Windows token query on current process + hidden focus-sink window lifecycle.
        let self_pid = unsafe { GetCurrentProcessId() };
        let profile = query_process_uipi_profile(self_pid)
            .expect("query_process_uipi_profile on current process must succeed");
        assert!(
            profile.integrity_rid >= 0x2000,
            "expected at least Medium-IL (0x2000), got {:#x}",
            profile.integrity_rid
        );

        let sink = create_input_focus_sink_window();
        assert!(!sink.is_null(), "focus sink HWND should create cleanly");
        unsafe {
            assert_ne!(
                IsWindow(sink),
                0,
                "focus sink HWND must be a valid Win32 window"
            );
            DestroyWindow(sink);
        }
    }

    #[test]
    fn windows_kernel_hotkey_bridge_arms_dispatches_and_disarms_cleanly() {
        let mut bridge = KernelHotkeyKeyboardBridge::new();
        assert!(!bridge.is_armed());

        let count = bridge.arm();
        assert!(
            count >= 100,
            "expected >= 100 kernel hotkeys armed for UIPI bypass, got {count}"
        );
        assert!(bridge.is_armed());
        assert!(bridge.owns_hotkey_id(KERNEL_BRIDGE_HOTKEY_BASE_ID));

        bridge.disarm();
        assert!(!bridge.is_armed());

        // Re-arming must succeed identically (proving every hotkey ID unregistered cleanly).
        let count_rearm = bridge.arm();
        assert_eq!(count_rearm, count);
        bridge.disarm();
        assert!(!bridge.is_armed());

        // Verify Channel-2 / Channel-3 non-hook dispatcher & cross-channel deduplication.
        let (tx, mut rx) = mpsc::unbounded_channel();
        let ctx = ActiveHookContext::new(LockMode::Ghost, tx);

        let caps_on = unsafe { (GetKeyState(VK_CAPITAL as i32) & 1) != 0 };
        let expected_a = if caps_on { 'a' } else { 'A' };

        // Drain initial PhysicalActivity notification when validating key events.
        dispatch_non_hook_keydown(&ctx, u16::from(b'A'), 0, true, false, false, 1_000);
        // Duplicate arrival on another channel 5ms later must be suppressed!
        dispatch_non_hook_keydown(&ctx, u16::from(b'A'), 0, true, false, false, 1_005);
        // Distinct key + control keys + numpad work immediately.
        dispatch_non_hook_keydown(&ctx, VK_NUMPAD0 + 7, 0, false, false, false, 1_040);
        dispatch_non_hook_keydown(&ctx, VK_TAB, 0, false, false, false, 1_080);
        dispatch_non_hook_keydown(&ctx, VK_BACK, 0, false, true, false, 1_120);
        dispatch_non_hook_keydown(&ctx, VK_RETURN, 0, false, false, false, 1_160);

        let mut events = Vec::new();
        while let Ok(ev) = rx.try_recv() {
            if ev != PhysicalKeyEvent::PhysicalActivity {
                events.push(ev);
            }
        }
        assert_eq!(
            events,
            vec![
                PhysicalKeyEvent::Char(expected_a),
                PhysicalKeyEvent::Char('7'),
                PhysicalKeyEvent::InputHint(
                    "Password prompt ready · type password and press Enter".into()
                ),
                PhysicalKeyEvent::Clear,
                PhysicalKeyEvent::Enter,
            ]
        );
    }

    #[test]
    fn windows_focus_sink_disables_ime_context_and_recovers_vk_processkey_losslessly() {
        // 1. Verify on a fresh Win32 GUI thread (matching `veil-input-gate`) that `ImmDisableIME(0)`
        //    + `create_input_focus_sink_window()` leaves ZERO active IMM32/TSF context (`HIMC == 0`),
        //    preventing WeChat IME / Sogou IME / Microsoft Pinyin from ever attaching or popping up
        //    a candidate bar at `(0, 0)`.
        let himc_observed = thread::spawn(|| unsafe {
            let _ = ImmDisableIME(0);
            let sink = create_input_focus_sink_window();
            assert!(!sink.is_null(), "focus sink must create cleanly");
            let himc = ImmGetContext(sink);
            if himc != 0 {
                let _ = ImmReleaseContext(sink, himc);
            }
            DestroyWindow(sink);
            himc
        })
        .join()
        .expect("IME probe thread must finish cleanly");
        assert_eq!(
            himc_observed, 0,
            "focus sink HWND must have NULL HIMC (IME strictly disabled)"
        );

        // 2. Even if a buggy third-party IME ever mutated `wParam` into `VK_PROCESSKEY (0xE5)` for
        //    `Shift + Z` (hardware scan code `0x2C` in `lParam` bits 16..23), verify `recover_keydown_vk`
        //    and `focus_sink_wnd_proc` recover `'Z'` (`0x5A`) without losing the first character!
        let lparam_z: LPARAM = (0x2Cisize) << 16;
        let recovered = recover_keydown_vk(std::ptr::null_mut(), VK_PROCESSKEY_U16, lparam_z);
        assert_eq!(
            recovered,
            u16::from(b'Z'),
            "VK_PROCESSKEY with scan code 0x2C must recover physical VK 'Z' (0x5A)"
        );
    }
}
