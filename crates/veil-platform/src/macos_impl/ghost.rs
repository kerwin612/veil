//! macOS Virtual-Display Ghost Lock engine:
//! 1. Resolution-matched `CGVirtualDisplay` Main Display isolation (so Remote Desktop &
//!    Computer-Use Agents operate unobstructed on the virtual screen while Veil covers
//!    only the physical monitor(s) above Menu Bar & Dock).
//! 2. `kCGAnnotatedSessionEventTap` physical (`src_pid == 0`) vs remote/agent (`src_pid != 0`)
//!    input splitting — verified 100% clean on real macOS hardware.
//! 3. Live TCC permission checks & native prompt helpers for Accessibility + Input Monitoring.

use super::{
    CFRelease, CGDisplayBounds, CGDisplayCopyDisplayMode, CGDisplayModeGetPixelWidth,
    CGDisplayModeRelease, CGGetActiveDisplayList, CGMainDisplayID, CGPoint, CGRect, CGSize,
};
use crate::traits::{
    GhostDisplayIsolation, InputGateGuard, PermissionKind, PhysicalKeyEvent, PlatformError,
    PlatformPermissionStatus, VirtualDisplayGuard,
};
use objc2::rc::autoreleasepool;
use objc2::runtime::{AnyClass, AnyObject, Bool};
use objc2::{msg_send, sel};
use std::ffi::{CStr, c_ulong, c_void};
use std::process::Command;
use std::ptr::null_mut;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicPtr, AtomicU64, Ordering};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};
use tokio::sync::mpsc;
use tracing::{info, warn};
use veil_protocol::LockMode;

type CGEventRef = *mut c_void;
type CFArrayRef = *const c_void;
type CFDictionaryRef = *const c_void;
type TapCallback = extern "C" fn(*mut c_void, u32, CGEventRef, *mut c_void) -> CGEventRef;

const K_CG_ANNOTATED_SESSION_EVENT_TAP: u32 = 2;
const K_CG_HEAD_INSERT_EVENT_TAP: u32 = 0;
const K_CG_EVENT_TAP_OPTION_DEFAULT: u32 = 0;
const K_CG_EVENT_TAP_OPTION_LISTEN_ONLY: u32 = 1;
const K_CG_EVENT_SOURCE_STATE_HID_SYSTEM: i32 = 1;
const K_CG_EVENT_SOURCE_UNIX_PROCESS_ID: u32 = 41;
const K_CG_KEYBOARD_EVENT_AUTOREPEAT: u32 = 8;
const K_CG_KEYBOARD_EVENT_KEYCODE: u32 = 9;
const K_CG_EVENT_TAP_DISABLED_BY_TIMEOUT: u32 = 0xFFFF_FFFE;
const K_CG_EVENT_TAP_DISABLED_BY_USER_INPUT: u32 = 0xFFFF_FFFF;
const K_CG_CONFIGURE_FOR_APP_ONLY: u32 = 0;

const K_CG_EVENT_FLAG_MASK_ALPHASHIFT: u64 = 0x0001_0000;
const K_CG_EVENT_FLAG_MASK_SHIFT: u64 = 0x0002_0000;
const K_CG_EVENT_FLAG_MASK_CONTROL: u64 = 0x0004_0000;
const K_CG_EVENT_FLAG_MASK_ALTERNATE: u64 = 0x0008_0000;
const K_CG_EVENT_FLAG_MASK_COMMAND: u64 = 0x0010_0000;
/// Generic + device-dependent Shift/Ctrl/Option/Command modifier bits (excluding CapsLock).
const PRE_HELD_MODIFIER_MASK: u64 = K_CG_EVENT_FLAG_MASK_SHIFT
    | K_CG_EVENT_FLAG_MASK_CONTROL
    | K_CG_EVENT_FLAG_MASK_ALTERNATE
    | K_CG_EVENT_FLAG_MASK_COMMAND
    | 0x0000_FFFF;

#[link(name = "CoreFoundation", kind = "framework")]
unsafe extern "C" {
    static kCFRunLoopDefaultMode: *const c_void;
    static kCFRunLoopCommonModes: *const c_void;
    static kCFBooleanTrue: *const c_void;
    fn CFRunLoopGetCurrent() -> *mut c_void;
    fn CFRunLoopRun();
    fn CFRunLoopRunInMode(mode: *const c_void, seconds: f64, return_after_source: u8) -> i32;
    fn CFRunLoopStop(rl: *mut c_void);
    fn CFMachPortCreateRunLoopSource(
        alloc: *const c_void,
        port: *mut c_void,
        order: isize,
    ) -> *mut c_void;
    fn CFRunLoopAddSource(rl: *mut c_void, source: *mut c_void, mode: *const c_void);
    fn CFDictionaryCreate(
        allocator: *const c_void,
        keys: *const *const c_void,
        values: *const *const c_void,
        num_values: isize,
        key_callbacks: *const c_void,
        value_callbacks: *const c_void,
    ) -> CFDictionaryRef;
    fn CFArrayGetCount(array: CFArrayRef) -> isize;
    fn CFArrayGetValueAtIndex(array: CFArrayRef, idx: isize) -> *const c_void;
}

#[link(name = "ApplicationServices", kind = "framework")]
unsafe extern "C" {
    static kAXTrustedCheckOptionPrompt: *const c_void;
    fn AXIsProcessTrusted() -> bool;
    fn AXIsProcessTrustedWithOptions(options: CFDictionaryRef) -> bool;
}

#[link(name = "CoreGraphics", kind = "framework")]
unsafe extern "C" {
    fn CGEventTapCreate(
        tap: u32,
        place: u32,
        options: u32,
        events_of_interest: u64,
        callback: TapCallback,
        user_info: *mut c_void,
    ) -> *mut c_void;
    fn CGEventTapEnable(tap: *mut c_void, enable: bool);
    fn CGEventGetFlags(event: CGEventRef) -> u64;
    fn CGEventSourceFlagsState(state_id: i32) -> u64;
    fn CGEventGetIntegerValueField(event: CGEventRef, field: u32) -> i64;
    fn CGEventKeyboardGetUnicodeString(
        event: CGEventRef,
        max_len: c_ulong,
        actual_len: *mut c_ulong,
        buf: *mut u16,
    );
    fn CGPreflightListenEventAccess() -> bool;
    fn CGRequestListenEventAccess() -> bool;

    fn CGBeginDisplayConfiguration(config: *mut *mut c_void) -> i32;
    fn CGConfigureDisplayOrigin(config: *mut c_void, display: u32, x: i32, y: i32) -> i32;
    fn CGCompleteDisplayConfiguration(config: *mut c_void, option: u32) -> i32;
    fn CGCancelDisplayConfiguration(config: *mut c_void) -> i32;

    fn CGDisplayCopyAllDisplayModes(display: u32, options: CFDictionaryRef) -> CFArrayRef;
    fn CGDisplayModeGetWidth(mode: *const c_void) -> usize;
    fn CGDisplayModeGetHeight(mode: *const c_void) -> usize;
    fn CGDisplaySetDisplayMode(display: u32, mode: *const c_void, options: CFDictionaryRef) -> i32;
}

unsafe extern "C" {
    fn dispatch_queue_create(label: *const std::ffi::c_char, attr: *const c_void) -> *mut c_void;
    fn dispatch_release(object: *mut c_void);
}

fn ns_string(s: &CStr) -> *mut AnyObject {
    match AnyClass::get(c"NSString") {
        Some(cls) => unsafe { msg_send![cls, stringWithUTF8String: s.as_ptr()] },
        None => null_mut(),
    }
}

// ============================================================================
// 1. Live Permissions & Native Prompts (Accessibility + Input Monitoring)
// ============================================================================

extern "C" fn probe_tap_cb(
    _proxy: *mut c_void,
    _ty: u32,
    event: CGEventRef,
    _user: *mut c_void,
) -> CGEventRef {
    event
}

fn can_create_active_tap() -> bool {
    unsafe {
        let mask: u64 = 1u64 << 10;
        let port = CGEventTapCreate(
            K_CG_ANNOTATED_SESSION_EVENT_TAP,
            K_CG_HEAD_INSERT_EVENT_TAP,
            K_CG_EVENT_TAP_OPTION_LISTEN_ONLY,
            mask,
            probe_tap_cb,
            null_mut(),
        );
        if !port.is_null() {
            CFRelease(port);
            true
        } else {
            false
        }
    }
}

pub fn check_permissions() -> PlatformPermissionStatus {
    let ax_ok = unsafe { AXIsProcessTrusted() };
    let preflight_im = unsafe { CGPreflightListenEventAccess() };
    let im_ok = preflight_im || (ax_ok && can_create_active_tap());
    let all_granted = ax_ok && im_ok;
    let guidance = if all_granted {
        None
    } else if !ax_ok && !im_ok {
        Some(
            "Lock Screen requires Accessibility & Input Monitoring permissions so Veil can block physical HID input while passing Remote Desktop & AI Agent input through to the Virtual Display. Click Grant below to enable.".into(),
        )
    } else if !ax_ok {
        Some(
            "Accessibility permission is pending — approve Veil in System Settings → Privacy & Security → Accessibility to enable Ghost Lock.".into(),
        )
    } else {
        Some(
            "Input Monitoring permission is pending — approve Veil in System Settings → Privacy & Security → Input Monitoring, then relaunch Veil.".into(),
        )
    };
    PlatformPermissionStatus {
        all_granted,
        accessibility_granted: ax_ok,
        input_monitoring_granted: im_ok,
        guidance,
    }
}

pub fn open_permission_settings_pane(pane: &str) -> Result<(), PlatformError> {
    let url = format!("x-apple.systempreferences:com.apple.preference.security?{pane}");
    let _ = Command::new("open").arg(url).spawn();
    Ok(())
}

pub fn request_permission(kind: PermissionKind) -> Result<(), PlatformError> {
    let status = check_permissions();
    match kind {
        PermissionKind::Accessibility => {
            prompt_accessibility();
            open_permission_settings_pane("Privacy_Accessibility")
        }
        PermissionKind::InputMonitoring => {
            unsafe {
                let _ = CGRequestListenEventAccess();
            }
            open_permission_settings_pane("Privacy_ListenEvent")
        }
        PermissionKind::AllMissing => {
            if !status.accessibility_granted {
                prompt_accessibility();
            }
            if !status.input_monitoring_granted {
                unsafe {
                    let _ = CGRequestListenEventAccess();
                }
            }
            if !status.accessibility_granted {
                open_permission_settings_pane("Privacy_Accessibility")
            } else {
                open_permission_settings_pane("Privacy_ListenEvent")
            }
        }
    }
}

pub fn reset_permissions() -> Result<(), PlatformError> {
    let _ = Command::new("tccutil")
        .args(["reset", "Accessibility", "io.veil-rs.veil"])
        .status();
    let _ = Command::new("tccutil")
        .args(["reset", "ListenEvent", "io.veil-rs.veil"])
        .status();
    request_permission(PermissionKind::AllMissing)
}

fn prompt_accessibility() {
    unsafe {
        let keys = [kAXTrustedCheckOptionPrompt];
        let values = [kCFBooleanTrue];
        let dict = CFDictionaryCreate(
            null_mut(),
            keys.as_ptr(),
            values.as_ptr(),
            1,
            null_mut(),
            null_mut(),
        );
        let _ = AXIsProcessTrustedWithOptions(dict);
        if !dict.is_null() {
            CFRelease(dict);
        }
    }
}

// ============================================================================
// 2. Virtual Main Display Isolation (CGVirtualDisplay)
// ============================================================================

struct MacOsVirtualDisplayGuard {
    display: *mut AnyObject,
    queue: *mut c_void,
    id: u32,
}

// SAFETY: `CGVirtualDisplay` and its serial `dispatch_queue_t` are reference-counted CoreGraphics /
// libdispatch objects that only need to stay alive until unlock and be released on drop.
unsafe impl Send for MacOsVirtualDisplayGuard {}

impl VirtualDisplayGuard for MacOsVirtualDisplayGuard {}

impl Drop for MacOsVirtualDisplayGuard {
    fn drop(&mut self) {
        super::clear_tracked_lock_windows();
        if !self.display.is_null() {
            info!(
                display_id = self.id,
                "tearing down macOS Ghost virtual display"
            );
            unsafe {
                let _: () = msg_send![self.display, release];
            }
            self.display = null_mut();
        }
        if !self.queue.is_null() {
            unsafe {
                dispatch_release(self.queue);
            }
            self.queue = null_mut();
        }
    }
}

fn primary_display_geometry() -> (u32, u32, bool) {
    let main = unsafe { CGMainDisplayID() };
    let bounds = unsafe { CGDisplayBounds(main) };
    let logical_w = (bounds.size.width.round() as u32).clamp(1024, 7680);
    let logical_h = (bounds.size.height.round() as u32).clamp(720, 4320);
    let hidpi = unsafe {
        let mode = CGDisplayCopyDisplayMode(main);
        if !mode.is_null() {
            let px_w = CGDisplayModeGetPixelWidth(mode) as f64;
            CGDisplayModeRelease(mode);
            px_w >= bounds.size.width * 1.5
        } else {
            false
        }
    };
    (logical_w, logical_h, hidpi)
}

fn active_display_ids() -> Vec<u32> {
    let mut ids = [0u32; 32];
    let mut count = 0u32;
    if unsafe { CGGetActiveDisplayList(ids.len() as u32, ids.as_mut_ptr(), &mut count) } != 0 {
        return Vec::new();
    }
    ids.into_iter().take(count as usize).collect()
}

fn enforce_exact_display_mode(display_id: u32, target_w: usize, target_h: usize, want_hidpi: bool) {
    unsafe {
        let modes = CGDisplayCopyAllDisplayModes(display_id, null_mut());
        if modes.is_null() {
            return;
        }
        let count = CFArrayGetCount(modes);
        let mut best: *const c_void = null_mut();
        for i in 0..count {
            let mode = CFArrayGetValueAtIndex(modes, i);
            if mode.is_null() {
                continue;
            }
            let w = CGDisplayModeGetWidth(mode);
            let h = CGDisplayModeGetHeight(mode);
            if w == target_w && h == target_h {
                let px_w = CGDisplayModeGetPixelWidth(mode);
                let is_hidpi = px_w >= w.saturating_mul(2);
                best = mode;
                if is_hidpi == want_hidpi {
                    break;
                }
            }
        }
        if !best.is_null() {
            let rc = CGDisplaySetDisplayMode(display_id, best, null_mut());
            if rc != 0 {
                warn!(display_id, rc, "CGDisplaySetDisplayMode returned non-zero");
            }
        }
        CFRelease(modes);
    }
}

fn set_virtual_display_as_main(virtual_id: u32, virtual_w: u32) -> Result<(), PlatformError> {
    let physical: Vec<(u32, CGRect)> = active_display_ids()
        .into_iter()
        .filter(|&id| id != virtual_id)
        .map(|id| (id, unsafe { CGDisplayBounds(id) }))
        .collect();
    let min_x = physical
        .iter()
        .map(|(_, b)| b.origin.x)
        .fold(f64::INFINITY, f64::min);
    let min_x = if min_x.is_finite() { min_x } else { 0.0 };
    let shift = f64::from(virtual_w) - min_x;

    unsafe {
        let mut cfg: *mut c_void = null_mut();
        if CGBeginDisplayConfiguration(&mut cfg) != 0 || cfg.is_null() {
            return Err(PlatformError::OsError {
                api: "CGBeginDisplayConfiguration",
                code: 1,
            });
        }
        let mut rc = CGConfigureDisplayOrigin(cfg, virtual_id, 0, 0);
        for &(id, b) in &physical {
            if rc != 0 {
                break;
            }
            rc = CGConfigureDisplayOrigin(
                cfg,
                id,
                (b.origin.x + shift).round() as i32,
                b.origin.y.round() as i32,
            );
        }
        if rc != 0 {
            CGCancelDisplayConfiguration(cfg);
            return Err(PlatformError::OsError {
                api: "CGConfigureDisplayOrigin",
                code: rc as u32,
            });
        }
        // `kCGConfigureForAppOnly`: macOS automatically restores the original display arrangement
        // whenever Veil exits or crashes.
        let rc = CGCompleteDisplayConfiguration(cfg, K_CG_CONFIGURE_FOR_APP_ONLY);
        if rc != 0 {
            return Err(PlatformError::OsError {
                api: "CGCompleteDisplayConfiguration",
                code: rc as u32,
            });
        }
    }
    Ok(())
}

pub fn prepare_ghost_display() -> Result<GhostDisplayIsolation, PlatformError> {
    let (Some(desc_cls), Some(disp_cls), Some(settings_cls), Some(mode_cls), Some(array_cls)) = (
        AnyClass::get(c"CGVirtualDisplayDescriptor"),
        AnyClass::get(c"CGVirtualDisplay"),
        AnyClass::get(c"CGVirtualDisplaySettings"),
        AnyClass::get(c"CGVirtualDisplayMode"),
        AnyClass::get(c"NSArray"),
    ) else {
        return Err(PlatformError::Unsupported("CGVirtualDisplay"));
    };

    let (logical_w, logical_h, hidpi) = primary_display_geometry();
    let max_px_w = if hidpi {
        logical_w.saturating_mul(2)
    } else {
        logical_w
    };
    let max_px_h = if hidpi {
        logical_h.saturating_mul(2)
    } else {
        logical_h
    };
    // Unique serial per resolution so WindowServer never applies a stale cached mode.
    let serial_num = (logical_w << 16) ^ logical_h ^ 0x5606;

    let guard = autoreleasepool(|_| unsafe {
        let desc: *mut AnyObject = msg_send![desc_cls, new];
        if desc.is_null() {
            return Err(PlatformError::OsError {
                api: "CGVirtualDisplayDescriptor",
                code: 1,
            });
        }
        // Dedicated serial queue per Apple's CGVirtualDisplayDescriptor contract.
        let queue_raw = dispatch_queue_create(c"io.veil-rs.veil.vdisplay".as_ptr(), null_mut());
        let queue = queue_raw as *mut AnyObject;
        let has_dispatch: Bool = msg_send![desc, respondsToSelector: sel!(setDispatchQueue:)];
        let has_queue: Bool = msg_send![desc, respondsToSelector: sel!(setQueue:)];
        if !queue.is_null() {
            if has_dispatch.as_bool() {
                let _: () = msg_send![desc, setDispatchQueue: queue];
            } else if has_queue.as_bool() {
                let _: () = msg_send![desc, setQueue: queue];
            }
        }
        let _: () = msg_send![desc, setName: ns_string(c"Veil Ghost Workspace")];
        let _: () = msg_send![desc, setMaxPixelsWide: max_px_w];
        let _: () = msg_send![desc, setMaxPixelsHigh: max_px_h];
        let _: () = msg_send![desc, setSizeInMillimeters: CGSize { width: 597.0, height: 336.0 }];
        let _: () = msg_send![desc, setProductID: 0x5645u32];
        let _: () = msg_send![desc, setVendorID: 0x5649u32];
        let _: () = msg_send![desc, setSerialNum: serial_num];
        // Standard sRGB chromaticity coordinates so ColorSync / WindowServer never fall back
        // on degenerate (0, 0) primaries.
        let has_wp: Bool = msg_send![desc, respondsToSelector: sel!(setWhitePoint:)];
        if has_wp.as_bool() {
            let _: () = msg_send![desc, setWhitePoint: CGPoint { x: 0.3127, y: 0.3290 }];
            let _: () = msg_send![desc, setRedPrimary: CGPoint { x: 0.6400, y: 0.3300 }];
            let _: () = msg_send![desc, setGreenPrimary: CGPoint { x: 0.3000, y: 0.6000 }];
            let _: () = msg_send![desc, setBluePrimary: CGPoint { x: 0.1500, y: 0.0600 }];
        }

        let alloc: *mut AnyObject = msg_send![disp_cls, alloc];
        let display: *mut AnyObject = msg_send![alloc, initWithDescriptor: desc];
        let _: () = msg_send![desc, release];
        if display.is_null() {
            if !queue_raw.is_null() {
                dispatch_release(queue_raw);
            }
            return Err(PlatformError::OsError {
                api: "CGVirtualDisplay.initWithDescriptor",
                code: 2,
            });
        }

        let settings: *mut AnyObject = msg_send![settings_cls, new];
        let _: () = msg_send![settings, setHiDPI: if hidpi { 1u32 } else { 0u32 }];
        let mode_alloc: *mut AnyObject = msg_send![mode_cls, alloc];
        // `CGVirtualDisplayMode initWithWidth:height:refreshRate:` takes `NSUInteger` (`usize`).
        let mode: *mut AnyObject = msg_send![
            mode_alloc,
            initWithWidth: logical_w as usize,
            height: logical_h as usize,
            refreshRate: 60.0f64
        ];
        let modes: *mut AnyObject = msg_send![array_cls, arrayWithObject: mode];
        let _: () = msg_send![settings, setModes: modes];
        let applied: Bool = msg_send![display, applySettings: settings];
        let _: () = msg_send![mode, release];
        let _: () = msg_send![settings, release];
        let id: u32 = msg_send![display, displayID];
        let guard = MacOsVirtualDisplayGuard {
            display,
            queue: queue_raw,
            id,
        };
        if !applied.as_bool() {
            return Err(PlatformError::OsError {
                api: "CGVirtualDisplay.applySettings",
                code: 3,
            });
        }
        Ok(guard)
    })?;

    // Wait up to 4 seconds for WindowServer to register the virtual display.
    let appear_deadline = Instant::now() + Duration::from_secs(4);
    while Instant::now() < appear_deadline && !active_display_ids().contains(&guard.id) {
        unsafe {
            CFRunLoopRunInMode(kCFRunLoopDefaultMode, 0.05, 0);
        }
    }
    if !active_display_ids().contains(&guard.id) {
        return Err(PlatformError::OsError {
            api: "CGVirtualDisplay.wait_active",
            code: 4,
        });
    }

    // Ensure exact resolution match (guards against WindowServer defaulting to 1920x1080).
    let bounds = unsafe { CGDisplayBounds(guard.id) };
    if (bounds.size.width.round() as u32) != logical_w
        || (bounds.size.height.round() as u32) != logical_h
    {
        enforce_exact_display_mode(guard.id, logical_w as usize, logical_h as usize, hidpi);
        unsafe {
            CFRunLoopRunInMode(kCFRunLoopDefaultMode, 0.15, 0);
        }
    }
    let final_bounds = unsafe { CGDisplayBounds(guard.id) };
    let actual_w = (final_bounds.size.width.round() as u32).max(1024);

    set_virtual_display_as_main(guard.id, actual_w)?;

    // Wait briefly for CGMainDisplayID to flip to the virtual display so list_monitors() is fresh.
    let main_deadline = Instant::now() + Duration::from_millis(1200);
    while Instant::now() < main_deadline && unsafe { CGMainDisplayID() } != guard.id {
        unsafe {
            CFRunLoopRunInMode(kCFRunLoopDefaultMode, 0.05, 0);
        }
    }

    let excluded_name = format!("DISPLAY-{}", guard.id);
    info!(
        display_id = guard.id,
        width = final_bounds.size.width,
        height = final_bounds.size.height,
        hidpi,
        excluded = %excluded_name,
        "macOS Ghost Virtual Main Display ready"
    );
    Ok(GhostDisplayIsolation {
        guard: Some(Box::new(guard)),
        excluded_monitor_names: vec![excluded_name],
    })
}

// ============================================================================
// 3. Physical vs. Remote/Agent Input Gate (`kCGAnnotatedSessionEventTap`)
// ============================================================================

struct TapState {
    mode: LockMode,
    tx: mpsc::UnboundedSender<PhysicalKeyEvent>,
    tap_port: AtomicPtr<c_void>,
    last_activity_ms: AtomicU64,
    started_at: Instant,
    /// Modifier flags physically held down at the instant the lock tap enabled (e.g. `Ctrl+Option`
    /// or `Cmd+Ctrl` from the global lock shortcut). Their matching release `FlagsChanged` events
    /// are allowed through to WindowServer so macOS never keeps modifiers stuck after unlock.
    pre_held_modifiers: AtomicU64,
    /// 128-bit bitset of physical keycodes (`0..128`) whose `KeyDown` occurred *after* lock engaged.
    /// A `KeyUp` for a keycode outside this set (e.g. the `'L'` key from `Ctrl+Option+L`) is passed
    /// through once so the OS releases the pre-lock key cleanly.
    locked_keydown_lo: AtomicU64,
    locked_keydown_hi: AtomicU64,
}

impl TapState {
    fn record_locked_keydown(&self, keycode: i64, is_autorepeat: bool) -> bool {
        if !(0..128).contains(&keycode) {
            return !is_autorepeat;
        }
        let (slot, bit) = if keycode < 64 {
            (&self.locked_keydown_lo, 1u64 << (keycode as u32))
        } else {
            (&self.locked_keydown_hi, 1u64 << ((keycode - 64) as u32))
        };
        if is_autorepeat && (slot.load(Ordering::Acquire) & bit) == 0 {
            return false;
        }
        slot.fetch_or(bit, Ordering::AcqRel);
        true
    }

    fn take_locked_keydown_on_keyup(&self, keycode: i64) -> bool {
        if !(0..128).contains(&keycode) {
            return true;
        }
        let (slot, bit) = if keycode < 64 {
            (&self.locked_keydown_lo, 1u64 << (keycode as u32))
        } else {
            (&self.locked_keydown_hi, 1u64 << ((keycode - 64) as u32))
        };
        (slot.fetch_and(!bit, Ordering::AcqRel) & bit) != 0
    }

    fn should_passthrough_pre_held_flags_changed(&self, flags: u64) -> bool {
        let masked = flags & PRE_HELD_MODIFIER_MASK;
        let mut prev = self.pre_held_modifiers.load(Ordering::Acquire);
        while prev != 0 {
            let remaining = prev & masked;
            let newly_added = masked & !prev;
            match self.pre_held_modifiers.compare_exchange_weak(
                prev,
                remaining,
                Ordering::AcqRel,
                Ordering::Acquire,
            ) {
                Ok(_) => return remaining != prev && newly_added == 0,
                Err(actual) => prev = actual,
            }
        }
        false
    }
}

fn translate_keycode_fallback(keycode: i64, shift_down: bool, caps_on: bool) -> Option<char> {
    // Fallback ANSI US mapping only when `CGEventKeyboardGetUnicodeString` returns empty.
    let base = match keycode {
        0 => 'a',
        1 => 's',
        2 => 'd',
        3 => 'f',
        4 => 'h',
        5 => 'g',
        6 => 'z',
        7 => 'x',
        8 => 'c',
        9 => 'v',
        11 => 'b',
        12 => 'q',
        13 => 'w',
        14 => 'e',
        15 => 'r',
        16 => 'y',
        17 => 't',
        18 => {
            if shift_down {
                '!'
            } else {
                '1'
            }
        }
        19 => {
            if shift_down {
                '@'
            } else {
                '2'
            }
        }
        20 => {
            if shift_down {
                '#'
            } else {
                '3'
            }
        }
        21 => {
            if shift_down {
                '$'
            } else {
                '4'
            }
        }
        22 => {
            if shift_down {
                '^'
            } else {
                '6'
            }
        }
        23 => {
            if shift_down {
                '%'
            } else {
                '5'
            }
        }
        24 => {
            if shift_down {
                '+'
            } else {
                '='
            }
        }
        25 => {
            if shift_down {
                '('
            } else {
                '9'
            }
        }
        26 => {
            if shift_down {
                '&'
            } else {
                '7'
            }
        }
        27 => {
            if shift_down {
                '_'
            } else {
                '-'
            }
        }
        28 => {
            if shift_down {
                '*'
            } else {
                '8'
            }
        }
        29 => {
            if shift_down {
                ')'
            } else {
                '0'
            }
        }
        30 => {
            if shift_down {
                '}'
            } else {
                ']'
            }
        }
        31 => 'o',
        32 => 'u',
        33 => {
            if shift_down {
                '{'
            } else {
                '['
            }
        }
        34 => 'i',
        35 => 'p',
        37 => 'l',
        38 => 'j',
        39 => {
            if shift_down {
                '"'
            } else {
                '\''
            }
        }
        40 => 'k',
        41 => {
            if shift_down {
                ':'
            } else {
                ';'
            }
        }
        42 => {
            if shift_down {
                '|'
            } else {
                '\\'
            }
        }
        43 => {
            if shift_down {
                '<'
            } else {
                ','
            }
        }
        44 => {
            if shift_down {
                '?'
            } else {
                '/'
            }
        }
        45 => 'n',
        46 => 'm',
        47 => {
            if shift_down {
                '>'
            } else {
                '.'
            }
        }
        49 => ' ',
        50 => {
            if shift_down {
                '~'
            } else {
                '`'
            }
        }
        65 => '.',
        67 => '*',
        69 => '+',
        75 => '/',
        78 => '-',
        82 => '0',
        83 => '1',
        84 => '2',
        85 => '3',
        86 => '4',
        87 => '5',
        88 => '6',
        89 => '7',
        91 => '8',
        92 => '9',
        _ => return None,
    };
    if base.is_ascii_lowercase() && (shift_down ^ caps_on) {
        Some(base.to_ascii_uppercase())
    } else {
        Some(base)
    }
}

extern "C" fn ghost_tap_callback(
    _proxy: *mut c_void,
    event_type: u32,
    event: CGEventRef,
    user_info: *mut c_void,
) -> CGEventRef {
    if user_info.is_null() {
        return event;
    }
    let state = unsafe { &*(user_info as *const TapState) };
    if event_type == K_CG_EVENT_TAP_DISABLED_BY_TIMEOUT
        || event_type == K_CG_EVENT_TAP_DISABLED_BY_USER_INPUT
    {
        let port = state.tap_port.load(Ordering::SeqCst);
        if !port.is_null() {
            unsafe { CGEventTapEnable(port, true) };
        }
        return event;
    }
    if event.is_null() {
        return event;
    }

    let src_pid = unsafe { CGEventGetIntegerValueField(event, K_CG_EVENT_SOURCE_UNIX_PROCESS_ID) };
    let is_physical = src_pid == 0;

    // In Ghost Mode, NEVER block or modify Remote Desktop / Computer-Use Agent events (src_pid != 0).
    // This guarantees Remote Desktop users always have full control of the Virtual Main Display
    // and can never be locked out.
    if state.mode == LockMode::Ghost && !is_physical {
        return event;
    }

    // Physical HID activity wakes Soft Blackout (throttled to ~2Hz).
    if is_physical {
        let now_ms = state.started_at.elapsed().as_millis() as u64;
        let prev = state.last_activity_ms.load(Ordering::Relaxed);
        if now_ms.saturating_sub(prev) >= 500
            && state
                .last_activity_ms
                .compare_exchange(prev, now_ms, Ordering::Relaxed, Ordering::Relaxed)
                .is_ok()
        {
            let _ = state.tx.send(PhysicalKeyEvent::PhysicalActivity);
        }
    }

    // KeyUp (11): allow release of keys held from BEFORE lock (e.g. 'L' in Ctrl+Option+L)
    // so WindowServer/AppKit never retains stuck pre-lock key state after unlock.
    if event_type == 11 {
        let keycode = unsafe { CGEventGetIntegerValueField(event, K_CG_KEYBOARD_EVENT_KEYCODE) };
        if !state.take_locked_keydown_on_keyup(keycode) {
            return event;
        }
        return null_mut();
    }

    // FlagsChanged (12): allow CapsLock toggle + release of pre-held hotkey modifiers
    // (Ctrl / Option / Cmd / Shift) so macOS never exhibits stuck modifiers after unlock.
    if event_type == 12 {
        let keycode = unsafe { CGEventGetIntegerValueField(event, K_CG_KEYBOARD_EVENT_KEYCODE) };
        let flags = unsafe { CGEventGetFlags(event) };
        if keycode == 57 {
            let caps_on = (flags & K_CG_EVENT_FLAG_MASK_ALPHASHIFT) != 0;
            let _ = state.tx.send(PhysicalKeyEvent::InputHint(
                if caps_on {
                    "Caps Lock ON"
                } else {
                    "Caps Lock OFF"
                }
                .into(),
            ));
            return event;
        }
        if state.should_passthrough_pre_held_flags_changed(flags) {
            return event;
        }
        return null_mut();
    }

    // KeyDown (10): capture unlock password keystrokes and swallow them from background apps.
    if event_type == 10 {
        let keycode = unsafe { CGEventGetIntegerValueField(event, K_CG_KEYBOARD_EVENT_KEYCODE) };
        let is_autorepeat =
            unsafe { CGEventGetIntegerValueField(event, K_CG_KEYBOARD_EVENT_AUTOREPEAT) } != 0;
        if !state.record_locked_keydown(keycode, is_autorepeat) {
            return null_mut();
        }
        let flags = unsafe { CGEventGetFlags(event) };
        let shift_down = (flags & K_CG_EVENT_FLAG_MASK_SHIFT) != 0;
        let caps_on = (flags & K_CG_EVENT_FLAG_MASK_ALPHASHIFT) != 0;
        let ctrl_down = (flags & K_CG_EVENT_FLAG_MASK_CONTROL) != 0;
        let cmd_down = (flags & K_CG_EVENT_FLAG_MASK_COMMAND) != 0;

        match keycode {
            36 | 76 => {
                let _ = state.tx.send(PhysicalKeyEvent::Enter);
            }
            51 => {
                let ev = if cmd_down || ctrl_down {
                    PhysicalKeyEvent::Clear
                } else {
                    PhysicalKeyEvent::Backspace
                };
                let _ = state.tx.send(ev);
            }
            53 => {
                let _ = state.tx.send(PhysicalKeyEvent::Clear);
            }
            48 => {
                if cmd_down {
                    let _ = state
                        .tx
                        .send(PhysicalKeyEvent::BlockedShortcut("Cmd+Tab".into()));
                } else {
                    let _ = state.tx.send(PhysicalKeyEvent::InputHint(
                        "Password prompt ready · type password and press Return".into(),
                    ));
                }
            }
            _ if cmd_down || ctrl_down => {
                let label = if cmd_down {
                    "Cmd shortcut"
                } else {
                    "Ctrl shortcut"
                };
                let _ = state
                    .tx
                    .send(PhysicalKeyEvent::BlockedShortcut(label.into()));
            }
            _ => {
                let mut len: c_ulong = 0;
                let mut buf = [0u16; 8];
                unsafe {
                    CGEventKeyboardGetUnicodeString(event, 8, &mut len, buf.as_mut_ptr());
                }
                let mut sent = false;
                if len > 0 {
                    let slice = &buf[..(len as usize).min(buf.len())];
                    if let Ok(s) = String::from_utf16(slice) {
                        for ch in s.chars().filter(|c| !c.is_control()) {
                            let _ = state.tx.send(PhysicalKeyEvent::Char(ch));
                            sent = true;
                        }
                    }
                }
                if !sent && let Some(ch) = translate_keycode_fallback(keycode, shift_down, caps_on)
                {
                    let _ = state.tx.send(PhysicalKeyEvent::Char(ch));
                }
            }
        }
        return null_mut();
    }

    // Block all other intercepted physical mouse/key events.
    null_mut()
}

struct MacOsInputGateGuard {
    stop: Arc<AtomicBool>,
    run_loop: Arc<AtomicPtr<c_void>>,
    tap_port: Arc<AtomicPtr<c_void>>,
    handle: Option<JoinHandle<()>>,
}

// SAFETY: `handle` is only touched inside `Drop` (`&mut self`), and all other fields are `Arc<Atomic*>`.
unsafe impl Sync for MacOsInputGateGuard {}

impl InputGateGuard for MacOsInputGateGuard {
    fn is_active(&self) -> bool {
        true
    }
}

impl Drop for MacOsInputGateGuard {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::SeqCst);
        let port = self.tap_port.load(Ordering::SeqCst);
        if !port.is_null() {
            unsafe { CGEventTapEnable(port, false) };
        }
        let rl = self.run_loop.load(Ordering::SeqCst);
        if !rl.is_null() {
            unsafe { CFRunLoopStop(rl) };
        }
        if let Some(h) = self.handle.take() {
            let _ = h.join();
        }
    }
}

pub fn start_input_gate(
    mode: LockMode,
    tx: mpsc::UnboundedSender<PhysicalKeyEvent>,
) -> Result<Box<dyn InputGateGuard>, PlatformError> {
    let stop = Arc::new(AtomicBool::new(false));
    let run_loop = Arc::new(AtomicPtr::new(null_mut()));
    let tap_port = Arc::new(AtomicPtr::new(null_mut()));
    let (ready_tx, ready_rx) = std::sync::mpsc::channel::<Result<(), PlatformError>>();

    let stop_c = Arc::clone(&stop);
    let rl_c = Arc::clone(&run_loop);
    let port_c = Arc::clone(&tap_port);

    let handle = thread::Builder::new()
        .name("veil-macos-input-gate".into())
        .spawn(move || {
            let initial_mods = unsafe {
                CGEventSourceFlagsState(K_CG_EVENT_SOURCE_STATE_HID_SYSTEM) & PRE_HELD_MODIFIER_MASK
            };
            let state = Box::new(TapState {
                mode,
                tx,
                tap_port: AtomicPtr::new(null_mut()),
                last_activity_ms: AtomicU64::new(0),
                started_at: Instant::now(),
                pre_held_modifiers: AtomicU64::new(initial_mods),
                locked_keydown_lo: AtomicU64::new(0),
                locked_keydown_hi: AtomicU64::new(0),
            });
            let state_ptr = Box::into_raw(state);

            // Mouse down/up/move/drag/scroll + KeyDown/KeyUp/FlagsChanged
            let mask: u64 = [1u32, 2, 3, 4, 5, 6, 7, 10, 11, 12, 22, 25, 26, 27]
                .iter()
                .fold(0u64, |m, t| m | (1u64 << t));

            let port = unsafe {
                CGEventTapCreate(
                    K_CG_ANNOTATED_SESSION_EVENT_TAP,
                    K_CG_HEAD_INSERT_EVENT_TAP,
                    K_CG_EVENT_TAP_OPTION_DEFAULT,
                    mask,
                    ghost_tap_callback,
                    state_ptr.cast(),
                )
            };
            if port.is_null() {
                unsafe {
                    drop(Box::from_raw(state_ptr));
                }
                let _ = ready_tx.send(Err(PlatformError::OsError {
                    api: "CGEventTapCreate (grant Accessibility & Input Monitoring)",
                    code: 1,
                }));
                return;
            }

            unsafe {
                (*state_ptr).tap_port.store(port, Ordering::SeqCst);
            }
            port_c.store(port, Ordering::SeqCst);

            let rl = unsafe { CFRunLoopGetCurrent() };
            rl_c.store(rl, Ordering::SeqCst);

            let src = unsafe { CFMachPortCreateRunLoopSource(null_mut(), port, 0) };
            unsafe {
                CFRunLoopAddSource(rl, src, kCFRunLoopCommonModes);
                CGEventTapEnable(port, true);
            }
            let _ = ready_tx.send(Ok(()));

            if !stop_c.load(Ordering::SeqCst) {
                unsafe { CFRunLoopRun() };
            }

            rl_c.store(null_mut(), Ordering::SeqCst);
            port_c.store(null_mut(), Ordering::SeqCst);
            unsafe {
                CGEventTapEnable(port, false);
                if !src.is_null() {
                    CFRelease(src);
                }
                CFRelease(port);
                drop(Box::from_raw(state_ptr));
            }
        })
        .map_err(|_| PlatformError::OsError {
            api: "thread::spawn(veil-macos-input-gate)",
            code: 1,
        })?;

    match ready_rx.recv_timeout(Duration::from_secs(3)) {
        Ok(Ok(())) => Ok(Box::new(MacOsInputGateGuard {
            stop,
            run_loop,
            tap_port,
            handle: Some(handle),
        })),
        Ok(Err(e)) => {
            let _ = handle.join();
            Err(e)
        }
        Err(_) => {
            stop.store(true, Ordering::SeqCst);
            let _ = handle.join();
            Err(PlatformError::OsError {
                api: "CGEventTapCreate.timeout",
                code: 2,
            })
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn macos_tap_state_passes_pre_held_hotkey_releases_and_blocks_post_lock_keys() {
        let (tx, _rx) = mpsc::unbounded_channel();
        let pre_mods = K_CG_EVENT_FLAG_MASK_CONTROL | K_CG_EVENT_FLAG_MASK_ALTERNATE;
        let state = TapState {
            mode: LockMode::Ghost,
            tx,
            tap_port: AtomicPtr::new(null_mut()),
            last_activity_ms: AtomicU64::new(0),
            started_at: Instant::now(),
            pre_held_modifiers: AtomicU64::new(pre_mods),
            locked_keydown_lo: AtomicU64::new(0),
            locked_keydown_hi: AtomicU64::new(0),
        };

        // Pre-lock hotkey key 'L' (keycode 37): auto-repeat KeyDown is ignored, first KeyUp passes through!
        assert!(!state.record_locked_keydown(37, true));
        assert!(
            !state.take_locked_keydown_on_keyup(37),
            "pre-lock 'L' KeyUp should report not-locked-keydown so callback passes it through"
        );

        // Releasing Option then Control passes both FlagsChanged releases through to WindowServer.
        assert!(state.should_passthrough_pre_held_flags_changed(K_CG_EVENT_FLAG_MASK_CONTROL));
        assert!(state.should_passthrough_pre_held_flags_changed(0));
        // Subsequent modifier presses/releases while locked are swallowed.
        assert!(!state.should_passthrough_pre_held_flags_changed(K_CG_EVENT_FLAG_MASK_SHIFT));
        assert!(!state.should_passthrough_pre_held_flags_changed(0));

        // Normal post-lock typing ('a' = keycode 0) records KeyDown and swallows KeyUp.
        assert!(state.record_locked_keydown(0, false));
        assert!(state.take_locked_keydown_on_keyup(0));

        // Shifted & CapsLock fallback translation.
        assert_eq!(translate_keycode_fallback(0, false, false), Some('a'));
        assert_eq!(translate_keycode_fallback(0, true, false), Some('A'));
        assert_eq!(translate_keycode_fallback(0, false, true), Some('A'));
        assert_eq!(translate_keycode_fallback(0, true, true), Some('a'));
        assert_eq!(translate_keycode_fallback(18, true, false), Some('!'));
    }
}
