//! Windows implementation of `PlatformBackend` featuring Ghost Overlay,
//! `INJECTED` human-vs-agent input splitting, persistent Keep-Awake thread,
//! multi-monitor enumeration, and Secure Desktop (`Ctrl+Alt+Del`) detection.

use crate::traits::{
    AppWindowTheme, DesktopSessionKind, InputGateGuard, MonitorRect, PhysicalKeyEvent,
    PlatformBackend, PlatformError, SessionMonitorGuard, SurfaceWindowPolicy,
    format_launch_at_startup_command,
};
use raw_window_handle::RawWindowHandle;
use std::ffi::c_void;
use std::mem::{size_of, zeroed};
use std::path::Path;
use std::process::Command;
use std::sync::atomic::{AtomicBool, AtomicU8, AtomicU64, Ordering};
use std::sync::{Arc, Mutex, OnceLock};
use std::thread::{self, JoinHandle};
use std::time::Duration;
use tokio::sync::mpsc;
use tracing::{debug, info, warn};
use veil_protocol::{LockMode, PanelZOrder, PlatformCapabilitiesDto, SurfaceKind};
use windows_sys::Win32::Foundation::{
    ERROR_FILE_NOT_FOUND, ERROR_SUCCESS, GetLastError, GlobalFree, HWND, LPARAM, LRESULT, POINT,
    RECT, TRUE, WPARAM,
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
use windows_sys::Win32::System::Threading::GetCurrentThreadId;
use windows_sys::Win32::UI::HiDpi::{GetDpiForMonitor, GetDpiForWindow, MDT_EFFECTIVE_DPI};
use windows_sys::Win32::UI::Input::KeyboardAndMouse::{
    GetAsyncKeyState, GetKeyState, GetKeyboardLayout, GetLastInputInfo, LASTINPUTINFO,
    MAPVK_VK_TO_VSC, MapVirtualKeyW, ToUnicodeEx, VK_BACK, VK_CAPITAL, VK_CONTROL, VK_ESCAPE,
    VK_F4, VK_LBUTTON, VK_LCONTROL, VK_LMENU, VK_LSHIFT, VK_LWIN, VK_MENU, VK_RCONTROL, VK_RETURN,
    VK_RMENU, VK_RSHIFT, VK_RWIN, VK_SHIFT, VK_TAB,
};
use windows_sys::Win32::UI::WindowsAndMessaging::{
    CallNextHookEx, CreateWindowExW, DefWindowProcW, DestroyWindow, DispatchMessageW, GW_HWNDPREV,
    GWL_EXSTYLE, GWL_STYLE, GetCursorPos, GetMessageW, GetSystemMetrics, GetWindow,
    GetWindowLongPtrW, GetWindowRect, GetWindowThreadProcessId, HHOOK, HWND_BOTTOM, HWND_NOTOPMOST,
    HWND_TOP, HWND_TOPMOST, IsWindowVisible, KBDLLHOOKSTRUCT, LLKHF_INJECTED,
    LLKHF_LOWER_IL_INJECTED, LWA_ALPHA, MSG, MSLLHOOKSTRUCT, PostThreadMessageW, RegisterClassW,
    SM_REMOTESESSION, SWP_FRAMECHANGED, SWP_NOACTIVATE, SWP_NOMOVE, SWP_NOSIZE, SWP_NOZORDER,
    SWP_SHOWWINDOW, SetLayeredWindowAttributes, SetWindowDisplayAffinity, SetWindowLongPtrW,
    SetWindowPos, SetWindowsHookExW, TranslateMessage, UnhookWindowsHookEx, WDA_EXCLUDEFROMCAPTURE,
    WDA_NONE, WH_KEYBOARD_LL, WH_MOUSE_LL, WM_KEYDOWN, WM_KEYUP, WM_QUIT, WM_SYSKEYDOWN,
    WM_SYSKEYUP, WM_WTSSESSION_CHANGE, WNDCLASSW, WS_EX_APPWINDOW, WS_EX_LAYERED, WS_EX_NOACTIVATE,
    WS_EX_NOREDIRECTIONBITMAP, WS_EX_TOOLWINDOW, WS_EX_TOPMOST, WS_EX_TRANSPARENT, WS_POPUP,
    WS_THICKFRAME, WTS_CONSOLE_CONNECT, WTS_CONSOLE_DISCONNECT, WTS_REMOTE_CONNECT,
    WTS_REMOTE_DISCONNECT, WTS_SESSION_LOCK, WTS_SESSION_UNLOCK,
};

const MONITORINFOF_PRIMARY_FLAG: u32 = 1;
const LLMHF_INJECTED_FLAG: u32 = 0x0000_0001;
const LLMHF_LOWER_IL_INJECTED_FLAG: u32 = 0x0000_0002;
/// `ToUnicodeEx` flag (Win10 1607+): do not alter keyboard dead-key state.
const TO_UNICODE_NO_STATE_CHANGE: u32 = 0x0000_0004;
const ERROR_CLASS_ALREADY_EXISTS_CODE: u32 = 1410;
const WTS_DOWN_STATE: i32 = 8;
const WTS_RESET_STATE: i32 = 7;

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

struct ActiveHookContext {
    mode: LockMode,
    tx: mpsc::UnboundedSender<PhysicalKeyEvent>,
    shift_down: AtomicBool,
    ctrl_down: AtomicBool,
    alt_down: AtomicBool,
    last_activity_ms: AtomicU64,
}

impl ActiveHookContext {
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
                    style &= !WS_THICKFRAME;
                    ex_style |= WS_EX_TOPMOST;
                    if policy.click_through {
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
        let ctx = Arc::new(ActiveHookContext {
            mode,
            tx,
            shift_down: AtomicBool::new(false),
            ctrl_down: AtomicBool::new(false),
            alt_down: AtomicBool::new(false),
            last_activity_ms: AtomicU64::new(0),
        });

        {
            let mut slot = hook_slot().lock().expect("hook mutex");
            *slot = Some(Arc::clone(&ctx));
        }

        let (ready_tx, ready_rx) = std::sync::mpsc::channel::<Result<u32, String>>();
        let active_flag = Arc::new(AtomicBool::new(true));
        let active_clone = Arc::clone(&active_flag);

        let join = thread::Builder::new()
            .name("veil-input-gate".into())
            .spawn(move || {
                let tid = unsafe { GetCurrentThreadId() };
                let kb_hook: HHOOK = unsafe {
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

                let ms_hook: HHOOK = unsafe {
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

                let _ = ready_tx.send(Ok(tid));
                info!(?mode, tid, "Windows LL input gate hooks installed");

                let mut msg: MSG = unsafe { zeroed() };
                while unsafe { GetMessageW(&mut msg, std::ptr::null_mut(), 0, 0) } > 0 {
                    unsafe {
                        TranslateMessage(&msg);
                        DispatchMessageW(&msg);
                    }
                }

                unsafe {
                    UnhookWindowsHookEx(ms_hook);
                    UnhookWindowsHookEx(kb_hook);
                }
                active_clone.store(false, Ordering::SeqCst);
                info!("Windows LL input gate hooks uninstalled");
            })
            .map_err(|e| PlatformError::HookInitFailed(e.to_string()))?;

        let thread_id = ready_rx
            .recv_timeout(Duration::from_secs(3))
            .map_err(|_| PlatformError::HookInitFailed("hook thread timed out".into()))?
            .map_err(PlatformError::HookInitFailed)?;

        Ok(Box::new(WindowsInputGateGuard {
            thread_id,
            active: active_flag,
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
    join: Mutex<Option<JoinHandle<()>>>,
}

impl InputGateGuard for WindowsInputGateGuard {
    fn is_active(&self) -> bool {
        self.active.load(Ordering::SeqCst)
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
        let maybe_ctx = hook_slot().lock().ok().and_then(|g| g.clone());
        if let Some(ctx) = maybe_ctx {
            let kb = unsafe { &*(lparam as *const KBDLLHOOKSTRUCT) };
            let is_injected = (kb.flags & (LLKHF_INJECTED | LLKHF_LOWER_IL_INJECTED)) != 0;

            if ctx.mode == LockMode::Ghost && is_injected {
                // Computer-Use Agent simulated keyboard input passes cleanly through!
                return unsafe { CallNextHookEx(std::ptr::null_mut(), code, wparam, lparam) };
            }

            let vk = kb.vkCode as u16;
            let msg = wparam as u32;
            let is_down = msg == WM_KEYDOWN || msg == WM_SYSKEYDOWN;
            let is_up = msg == WM_KEYUP || msg == WM_SYSKEYUP;

            // Track physical modifier keys in our isolated context.
            match vk {
                VK_SHIFT | VK_LSHIFT | VK_RSHIFT => {
                    ctx.shift_down.store(is_down, Ordering::Relaxed);
                    if is_down {
                        ctx.notify_physical_activity();
                    }
                    return 1;
                }
                VK_CONTROL | VK_LCONTROL | VK_RCONTROL => {
                    ctx.ctrl_down.store(is_down, Ordering::Relaxed);
                    if is_down {
                        ctx.notify_physical_activity();
                    }
                    return 1;
                }
                VK_MENU | VK_LMENU | VK_RMENU => {
                    ctx.alt_down.store(is_down, Ordering::Relaxed);
                    if is_down {
                        ctx.notify_physical_activity();
                    }
                    return 1;
                }
                _ => {}
            }

            if is_down && !is_up {
                let alt = ctx.alt_down.load(Ordering::Relaxed);
                let ctrl = ctx.ctrl_down.load(Ordering::Relaxed);
                let shift = ctx.shift_down.load(Ordering::Relaxed);

                if vk == VK_LWIN || vk == VK_RWIN {
                    let _ = ctx.tx.send(PhysicalKeyEvent::BlockedShortcut("Win".into()));
                    return 1;
                }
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
                        let _ = ctx.tx.send(PhysicalKeyEvent::Backspace);
                    }
                    VK_ESCAPE => {
                        let _ = ctx.tx.send(PhysicalKeyEvent::Clear);
                    }
                    _ if !ctrl && !alt => {
                        if let Some(ch) = translate_physical_key(vk, kb.scanCode, shift) {
                            let _ = ctx.tx.send(PhysicalKeyEvent::Char(ch));
                        }
                    }
                    _ => {}
                }
            }

            // Swallow ALL physical keyboard events so nothing leaks to underlying apps.
            return 1;
        }
    }
    unsafe { CallNextHookEx(std::ptr::null_mut(), code, wparam, lparam) }
}

fn translate_physical_key(vk: u16, scan_code: u32, shift_down: bool) -> Option<char> {
    let mut key_state = [0u8; 256];
    if shift_down {
        key_state[VK_SHIFT as usize] = 0x80;
    }
    let caps_on = unsafe { (GetKeyState(VK_CAPITAL as i32) & 1) != 0 };
    if caps_on {
        key_state[VK_CAPITAL as usize] = 0x01;
    }

    let mut buf = [0u16; 8];
    let sc = if scan_code != 0 {
        scan_code
    } else {
        unsafe { MapVirtualKeyW(vk as u32, MAPVK_VK_TO_VSC) }
    };

    let len = unsafe {
        let layout = GetKeyboardLayout(0);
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
        let ch = s.chars().next()?;
        if !ch.is_control() {
            return Some(ch);
        }
    }
    None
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
}
