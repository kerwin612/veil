//! Native macOS implementation of `PlatformBackend`.
//!
//! Capabilities:
//! - AppKit `NSWindow`: `sharingType = NSWindowSharingNone` (capture exclusion),
//!   dynamic Z-order levels (`Lock`, `Topmost`, `Normal`, `Bottom`), click-through
//!   (`ignoresMouseEvents`), cross-Space `collectionBehavior`, live opacity, and
//!   theme-synced transparent titlebars (`NSAppearance` + `backgroundColor`).
//! - CoreGraphics: multi-monitor enumeration with Retina scale factors, live cursor
//!   sampling, idle time query, and `CGEventTap` physical-vs-injected input splitting
//!   for Ghost Overlay mode.
//! - IOKit: `IOPMAssertion` Keep-Awake (system + display) and one-shot `wake_display`.
//! - Native desktop integration: Accessibility / Input Monitoring permission check,
//!   `~/Library/LaunchAgents/io.veil-rs.veil.plist` auto-start, `NSPasteboard` PNG copy,
//!   and instant Lock Screen (`SACLockScreenImmediate` with `pmset displaysleepnow` fallback).

use crate::traits::{
    AppWindowTheme, InputGateGuard, MonitorRect, PermissionKind, PhysicalKeyEvent, PlatformBackend,
    PlatformError, PlatformPermissionStatus, SurfaceWindowPolicy,
};
use objc2::encode::{Encode, Encoding};
use objc2::msg_send;
use objc2::runtime::{AnyClass, AnyObject, Bool};
use raw_window_handle::RawWindowHandle;
use std::ffi::{CString, c_char, c_double, c_void};
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::ptr::null_mut;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::thread::{self, JoinHandle};
use std::time::{Instant, SystemTime, UNIX_EPOCH};
use tokio::sync::mpsc;
use tracing::{info, warn};
use veil_protocol::{LockMode, PanelZOrder, PlatformCapabilitiesDto, SurfaceKind};

// ---- CoreGraphics / CoreFoundation / ApplicationServices / IOKit FFI ----

type CGDirectDisplayID = u32;
type CGError = i32;
type CGEventRef = *mut c_void;
type CGEventTapProxy = *mut c_void;
type CFMachPortRef = *mut c_void;
type CFRunLoopRef = *mut c_void;
type CFRunLoopSourceRef = *mut c_void;
type CFStringRef = *const c_void;
type CFAllocatorRef = *const c_void;
type CFIndex = isize;
type IOPMAssertionID = u32;
type IOReturn = i32;

const K_CF_STRING_ENCODING_UTF8: u32 = 0x0800_0100;
const K_CG_HID_EVENT_TAP: u32 = 0;
const K_CG_HEAD_INSERT_EVENT_TAP: u32 = 0;
const K_CG_EVENT_TAP_OPTION_DEFAULT: u32 = 0;

const K_CG_EVENT_LEFT_MOUSE_DOWN: u32 = 1;
const K_CG_EVENT_LEFT_MOUSE_UP: u32 = 2;
const K_CG_EVENT_RIGHT_MOUSE_DOWN: u32 = 3;
const K_CG_EVENT_RIGHT_MOUSE_UP: u32 = 4;
const K_CG_EVENT_MOUSE_MOVED: u32 = 5;
const K_CG_EVENT_LEFT_MOUSE_DRAGGED: u32 = 6;
const K_CG_EVENT_RIGHT_MOUSE_DRAGGED: u32 = 7;
const K_CG_EVENT_KEY_DOWN: u32 = 10;
const K_CG_EVENT_KEY_UP: u32 = 11;
const K_CG_EVENT_FLAGS_CHANGED: u32 = 12;
const K_CG_EVENT_SCROLL_WHEEL: u32 = 22;
const K_CG_EVENT_OTHER_MOUSE_DOWN: u32 = 25;
const K_CG_EVENT_OTHER_MOUSE_UP: u32 = 26;
const K_CG_EVENT_TAP_DISABLED_BY_TIMEOUT: u32 = 0xFFFF_FFFE;
const K_CG_EVENT_TAP_DISABLED_BY_USER_INPUT: u32 = 0xFFFF_FFFF;

const K_CG_KEYBOARD_EVENT_KEYCODE: u32 = 9;
const K_CG_EVENT_SOURCE_UNIX_PROCESS_ID: u32 = 41;
const K_CG_EVENT_SOURCE_STATE_COMBINED_SESSION: i32 = 0;
const K_CG_EVENT_SOURCE_STATE_HID_SYSTEM: i32 = 1;
const K_CG_ANY_INPUT_EVENT_TYPE: u32 = !0u32;

const K_CG_EVENT_FLAG_MASK_COMMAND: u64 = 0x0010_0000;
const K_CG_EVENT_FLAG_MASK_CONTROL: u64 = 0x0004_0000;
const K_CG_EVENT_FLAG_MASK_ALTERNATE: u64 = 0x0008_0000;

const K_IO_PM_ASSERTION_LEVEL_ON: u32 = 255;

// NSWindowLevel constants (CGWindowLevelForKey equivalents)
const NS_DESKTOP_WINDOW_LEVEL: isize = -2_147_483_623;
const NS_NORMAL_WINDOW_LEVEL: isize = 0;
const NS_FLOATING_WINDOW_LEVEL: isize = 3;
const NS_SCREEN_SAVER_WINDOW_LEVEL: isize = 1000;

// NSWindowCollectionBehavior flags
const NS_WINDOW_COLLECTION_CAN_JOIN_ALL_SPACES: usize = 1 << 0;
const NS_WINDOW_COLLECTION_STATIONARY: usize = 1 << 4;
const NS_WINDOW_COLLECTION_IGNORES_CYCLE: usize = 1 << 6;
const NS_WINDOW_COLLECTION_FULL_SCREEN_AUXILIARY: usize = 1 << 8;

#[repr(C)]
#[derive(Debug, Clone, Copy, Default)]
struct CGPoint {
    x: c_double,
    y: c_double,
}

#[repr(C)]
#[derive(Debug, Clone, Copy, Default)]
struct CGSize {
    width: c_double,
    height: c_double,
}

#[repr(C)]
#[derive(Debug, Clone, Copy, Default)]
struct CGRect {
    origin: CGPoint,
    size: CGSize,
}

unsafe impl Encode for CGPoint {
    const ENCODING: Encoding =
        Encoding::Struct("CGPoint", &[c_double::ENCODING, c_double::ENCODING]);
}

unsafe impl Encode for CGSize {
    const ENCODING: Encoding =
        Encoding::Struct("CGSize", &[c_double::ENCODING, c_double::ENCODING]);
}

unsafe impl Encode for CGRect {
    const ENCODING: Encoding = Encoding::Struct("CGRect", &[CGPoint::ENCODING, CGSize::ENCODING]);
}

type CGEventTapCallBack = unsafe extern "C" fn(
    proxy: CGEventTapProxy,
    event_type: u32,
    event: CGEventRef,
    user_info: *mut c_void,
) -> CGEventRef;

#[link(name = "CoreFoundation", kind = "framework")]
unsafe extern "C" {
    static kCFRunLoopCommonModes: CFStringRef;
    static kCFBooleanTrue: *const c_void;
    static kCFTypeDictionaryKeyCallBacks: u8;
    static kCFTypeDictionaryValueCallBacks: u8;
    fn CFDictionaryCreate(
        allocator: CFAllocatorRef,
        keys: *const *const c_void,
        values: *const *const c_void,
        num_values: CFIndex,
        key_callbacks: *const c_void,
        value_callbacks: *const c_void,
    ) -> *const c_void;
    fn CFStringCreateWithCString(
        alloc: CFAllocatorRef,
        c_str: *const c_char,
        encoding: u32,
    ) -> CFStringRef;
    fn CFRelease(cf: *const c_void);
    fn CFMachPortCreateRunLoopSource(
        allocator: CFAllocatorRef,
        port: CFMachPortRef,
        order: CFIndex,
    ) -> CFRunLoopSourceRef;
    fn CFMachPortInvalidate(port: CFMachPortRef);
    fn CFRunLoopGetCurrent() -> CFRunLoopRef;
    fn CFRunLoopAddSource(rl: CFRunLoopRef, source: CFRunLoopSourceRef, mode: CFStringRef);
    fn CFRunLoopRun();
    fn CFRunLoopStop(rl: CFRunLoopRef);
}

#[link(name = "CoreGraphics", kind = "framework")]
unsafe extern "C" {
    fn CGMainDisplayID() -> CGDirectDisplayID;
    fn CGGetActiveDisplayList(
        max_displays: u32,
        active_displays: *mut CGDirectDisplayID,
        display_count: *mut u32,
    ) -> CGError;
    fn CGDisplayBounds(display: CGDirectDisplayID) -> CGRect;
    fn CGDisplayCopyDisplayMode(display: CGDirectDisplayID) -> *const c_void;
    fn CGDisplayModeGetPixelWidth(mode: *const c_void) -> usize;
    fn CGDisplayModeRelease(mode: *const c_void);

    fn CGPreflightListenEventAccess() -> bool;
    fn CGRequestListenEventAccess() -> bool;
    fn CGEventTapCreate(
        tap: u32,
        place: u32,
        options: u32,
        events_of_interest: u64,
        callback: CGEventTapCallBack,
        user_info: *mut c_void,
    ) -> CFMachPortRef;
    fn CGEventTapEnable(tap: CFMachPortRef, enable: bool);
    fn CGEventGetIntegerValueField(event: CGEventRef, field: u32) -> i64;
    fn CGEventGetFlags(event: CGEventRef) -> u64;
    fn CGEventKeyboardGetUnicodeString(
        event: CGEventRef,
        max_string_length: usize,
        actual_string_length: *mut usize,
        unicode_string: *mut u16,
    );
    fn CGEventCreate(source: *const c_void) -> CGEventRef;
    fn CGEventGetLocation(event: CGEventRef) -> CGPoint;
    fn CGEventSourceButtonState(state_id: i32, button: u32) -> bool;
    fn CGEventSourceSecondsSinceLastEventType(state_id: i32, event_type: u32) -> c_double;
}

#[link(name = "ApplicationServices", kind = "framework")]
unsafe extern "C" {
    static kAXTrustedCheckOptionPrompt: CFStringRef;
    fn AXIsProcessTrusted() -> bool;
    fn AXIsProcessTrustedWithOptions(options: *const c_void) -> bool;
}

#[link(name = "IOKit", kind = "framework")]
unsafe extern "C" {
    fn IOPMAssertionCreateWithName(
        assertion_type: CFStringRef,
        assertion_level: u32,
        assertion_name: CFStringRef,
        assertion_id: *mut IOPMAssertionID,
    ) -> IOReturn;
    fn IOPMAssertionRelease(assertion_id: IOPMAssertionID) -> IOReturn;
    fn IOPMAssertionDeclareUserActivity(
        assertion_name: CFStringRef,
        user_type: u32,
        assertion_id: *mut IOPMAssertionID,
    ) -> IOReturn;
}

fn make_cf_string(s: &str) -> CFStringRef {
    let cstr = CString::new(s).unwrap_or_else(|_| CString::new("Veil").expect("valid cstr"));
    unsafe { CFStringCreateWithCString(null_mut(), cstr.as_ptr(), K_CF_STRING_ENCODING_UTF8) }
}

unsafe fn ns_window_from_handle(handle: RawWindowHandle) -> Result<*mut AnyObject, PlatformError> {
    let ns_view = match handle {
        RawWindowHandle::AppKit(h) => h.ns_view.as_ptr().cast::<AnyObject>(),
        _ => return Err(PlatformError::InvalidWindowHandle),
    };
    if ns_view.is_null() {
        return Err(PlatformError::InvalidWindowHandle);
    }
    let ns_window: *mut AnyObject = unsafe { msg_send![ns_view, window] };
    if ns_window.is_null() {
        return Err(PlatformError::InvalidWindowHandle);
    }
    Ok(ns_window)
}

pub struct MacOsBackend {
    keep_awake_assertion: Mutex<Option<IOPMAssertionID>>,
}

impl Default for MacOsBackend {
    fn default() -> Self {
        Self::new()
    }
}

impl MacOsBackend {
    pub fn new() -> Self {
        Self {
            keep_awake_assertion: Mutex::new(None),
        }
    }
}

impl Drop for MacOsBackend {
    fn drop(&mut self) {
        if let Ok(mut guard) = self.keep_awake_assertion.lock()
            && let Some(id) = guard.take()
        {
            unsafe {
                let _ = IOPMAssertionRelease(id);
            }
        }
    }
}

struct TapContext {
    mode: LockMode,
    tx: mpsc::UnboundedSender<PhysicalKeyEvent>,
    tap_port: AtomicU64,
    last_activity_ms: AtomicU64,
}

unsafe extern "C" fn event_tap_callback(
    _proxy: CGEventTapProxy,
    event_type: u32,
    event: CGEventRef,
    user_info: *mut c_void,
) -> CGEventRef {
    if user_info.is_null() {
        return event;
    }
    let ctx = unsafe { &*(user_info as *const TapContext) };

    if event_type == K_CG_EVENT_TAP_DISABLED_BY_TIMEOUT
        || event_type == K_CG_EVENT_TAP_DISABLED_BY_USER_INPUT
    {
        let port = ctx.tap_port.load(Ordering::Acquire) as CFMachPortRef;
        if !port.is_null() {
            unsafe {
                CGEventTapEnable(port, true);
            }
        }
        return event;
    }

    // Distinguish physical hardware HID input vs software-injected (Computer-Use Agent) input.
    // Hardware HID events from WindowServer/IOHID carry `src_pid == 0`, whereas synthetic
    // `CGEventPost` calls from user-space processes/agents carry the posting process's PID (> 0).
    let src_pid = unsafe { CGEventGetIntegerValueField(event, K_CG_EVENT_SOURCE_UNIX_PROCESS_ID) };
    let is_physical = src_pid == 0;

    if ctx.mode == LockMode::Ghost && !is_physical {
        // Let Computer-Use Agent synthetic events pass straight through to underlying apps.
        return event;
    }

    // Emit throttled physical activity heartbeat to wake Soft Blackout on mouse/key activity.
    let now_ms = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_millis() as u64)
        .unwrap_or(0);
    let prev = ctx.last_activity_ms.load(Ordering::Relaxed);
    if now_ms.saturating_sub(prev) >= 250 {
        ctx.last_activity_ms.store(now_ms, Ordering::Relaxed);
        let _ = ctx.tx.send(PhysicalKeyEvent::PhysicalActivity);
    }

    if event_type == K_CG_EVENT_KEY_DOWN {
        let keycode = unsafe { CGEventGetIntegerValueField(event, K_CG_KEYBOARD_EVENT_KEYCODE) };
        let flags = unsafe { CGEventGetFlags(event) };
        let cmd = (flags & K_CG_EVENT_FLAG_MASK_COMMAND) != 0;
        let ctrl = (flags & K_CG_EVENT_FLAG_MASK_CONTROL) != 0;
        let opt = (flags & K_CG_EVENT_FLAG_MASK_ALTERNATE) != 0;

        if cmd || ctrl || opt {
            let _ = ctx
                .tx
                .send(PhysicalKeyEvent::BlockedShortcut("System Shortcut".into()));
            return null_mut();
        }

        match keycode {
            36 | 76 => {
                let _ = ctx.tx.send(PhysicalKeyEvent::Enter);
            }
            51 => {
                let _ = ctx.tx.send(PhysicalKeyEvent::Backspace);
            }
            53 => {
                let _ = ctx.tx.send(PhysicalKeyEvent::Clear);
            }
            _ => {
                let mut buf = [0u16; 8];
                let mut len: usize = 0;
                unsafe {
                    CGEventKeyboardGetUnicodeString(event, buf.len(), &mut len, buf.as_mut_ptr());
                }
                if len > 0 {
                    let s = String::from_utf16_lossy(&buf[..len.min(buf.len())]);
                    for ch in s.chars() {
                        if !ch.is_control() {
                            let _ = ctx.tx.send(PhysicalKeyEvent::Char(ch));
                        }
                    }
                }
            }
        }
    }

    // Swallow physical input while locked so it never leaks to underlying apps.
    null_mut()
}

struct MacOsInputGate {
    active: Arc<AtomicBool>,
    run_loop: Arc<AtomicU64>,
    thread: Option<JoinHandle<()>>,
}

impl InputGateGuard for MacOsInputGate {
    fn is_active(&self) -> bool {
        self.active.load(Ordering::Acquire)
    }
}

impl Drop for MacOsInputGate {
    fn drop(&mut self) {
        self.active.store(false, Ordering::Release);
        let rl = self.run_loop.load(Ordering::Acquire) as CFRunLoopRef;
        if !rl.is_null() {
            unsafe {
                CFRunLoopStop(rl);
            }
        }
        if let Some(handle) = self.thread.take() {
            let _ = handle.join();
        }
    }
}

fn launch_agent_plist_path() -> Option<PathBuf> {
    let home = std::env::var_os("HOME")?;
    Some(
        PathBuf::from(home)
            .join("Library")
            .join("LaunchAgents")
            .join("io.veil-rs.veil.plist"),
    )
}

fn xml_escape(raw: &str) -> String {
    raw.replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
        .replace('"', "&quot;")
        .replace('\'', "&apos;")
}

fn format_launch_agent_plist(exe_path: &Path) -> String {
    let exe = xml_escape(&exe_path.display().to_string());
    format!(
        r#"<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0">
<dict>
    <key>Label</key>
    <string>io.veil-rs.veil</string>
    <key>ProgramArguments</key>
    <array>
        <string>{exe}</string>
        <string>daemon</string>
        <string>--minimized</string>
    </array>
    <key>RunAtLoad</key>
    <true/>
    <key>KeepAlive</key>
    <false/>
</dict>
</plist>
"#
    )
}

fn encode_rgba_png(rgba: &[u8], width: u32, height: u32) -> Result<Vec<u8>, PlatformError> {
    let mut out = Vec::new();
    {
        let mut enc = png::Encoder::new(&mut out, width, height);
        enc.set_color(png::ColorType::Rgba);
        enc.set_depth(png::BitDepth::Eight);
        let mut writer = enc.write_header().map_err(|_| PlatformError::OsError {
            api: "png_header",
            code: 1,
        })?;
        writer
            .write_image_data(rgba)
            .map_err(|_| PlatformError::OsError {
                api: "png_encode",
                code: 2,
            })?;
    }
    Ok(out)
}

fn prompt_accessibility_permission() {
    unsafe {
        let key = kAXTrustedCheckOptionPrompt;
        let val = kCFBooleanTrue;
        let dict = CFDictionaryCreate(
            null_mut(),
            &key,
            &val,
            1,
            (&raw const kCFTypeDictionaryKeyCallBacks).cast::<c_void>(),
            (&raw const kCFTypeDictionaryValueCallBacks).cast::<c_void>(),
        );
        if !dict.is_null() {
            let _ = AXIsProcessTrustedWithOptions(dict);
            CFRelease(dict);
        }
    }
}

unsafe extern "C" fn probe_event_tap_callback(
    _proxy: CGEventTapProxy,
    _event_type: u32,
    event: CGEventRef,
    _user_info: *mut c_void,
) -> CGEventRef {
    event
}

/// Non-intrusive 1-shot probe verifying whether macOS already permits creating an active HID
/// `CGEventTap`. Called only after `AXIsProcessTrusted()` is already true so it never spawns
/// surprise prompts, and prevents stale per-process `CGPreflightListenEventAccess()` caches
/// from blocking Ghost Lock unnecessarily.
fn probe_active_event_tap_allowed() -> bool {
    unsafe {
        let tap = CGEventTapCreate(
            K_CG_HID_EVENT_TAP,
            K_CG_HEAD_INSERT_EVENT_TAP,
            K_CG_EVENT_TAP_OPTION_DEFAULT,
            1u64 << K_CG_EVENT_KEY_DOWN,
            probe_event_tap_callback,
            null_mut(),
        );
        if tap.is_null() {
            false
        } else {
            CFMachPortInvalidate(tap);
            CFRelease(tap);
            true
        }
    }
}

fn open_macos_privacy_pane(pane: &str) {
    let url = format!("x-apple.systempreferences:com.apple.preference.security?{pane}");
    let _ = Command::new("open").arg(url).spawn();
}

impl PlatformBackend for MacOsBackend {
    fn capabilities(&self) -> PlatformCapabilitiesDto {
        PlatformCapabilitiesDto {
            platform: "macos".into(),
            keep_awake: true,
            ghost_capture_exclusion: false,
            ghost_input_passthrough: false,
            human_vs_agent_input_split: false,
            secure_desktop_detection: false,
            system_hard_lock_fallback: true,
            dual_process_watchdog: true,
            panel_surfaces: true,
            panel_bottom_layer: true,
            notes: vec![
                "Native macOS AppKit full-screen Lock (NSScreenSaverWindowLevel covering Menu Bar & Dock) + CoreGraphics CGEventTap input lock + IOKit IOPMAssertion Keep-Awake.".into(),
                "macOS 15+ ScreenCaptureKit and modern Remote Desktop tools ignore Apple's legacy NSWindowSharingNone flag, so Lock & Panels remain visible in screen shares; background CLI/IDE Coding Agents run uninterrupted.".into(),
            ],
        }
    }

    fn check_permissions(&self) -> PlatformPermissionStatus {
        let accessibility = unsafe { AXIsProcessTrusted() };
        let preflight_listen = unsafe { CGPreflightListenEventAccess() };
        let input_monitoring =
            preflight_listen || (accessibility && probe_active_event_tap_allowed());
        let all_granted = accessibility && input_monitoring;
        let guidance = if all_granted {
            None
        } else {
            let mut missing = Vec::new();
            if !accessibility {
                missing.push("Accessibility");
            }
            if !input_monitoring {
                missing.push("Input Monitoring");
            }
            let launched_from_shell = unsafe { libc::getppid() != 1 };
            let mut msg = format!(
                "Grant {} in macOS System Settings → Privacy & Security so Veil can intercept physical input during Lock Screen.",
                missing.join(" & ")
            );
            if !accessibility && launched_from_shell {
                msg.push_str(" Note: Veil appears to be launched from a terminal/parent app — launch /Applications/Veil.app directly (or run `open -a /Applications/Veil.app`) so macOS matches Veil's own permission.");
            }
            Some(msg)
        };
        PlatformPermissionStatus {
            all_granted,
            accessibility_granted: accessibility,
            input_monitoring_granted: input_monitoring,
            guidance,
        }
    }

    fn open_permission_settings(&self) -> Result<(), PlatformError> {
        self.request_permission(PermissionKind::AllMissing)
    }

    fn reset_permissions(&self) -> Result<(), PlatformError> {
        let _ = Command::new("tccutil")
            .args(["reset", "Accessibility", "io.veil-rs.veil"])
            .status();
        let _ = Command::new("tccutil")
            .args(["reset", "ListenEvent", "io.veil-rs.veil"])
            .status();
        self.request_permission(PermissionKind::AllMissing)
    }

    fn request_permission(&self, kind: PermissionKind) -> Result<(), PlatformError> {
        match kind {
            PermissionKind::Accessibility => {
                prompt_accessibility_permission();
                open_macos_privacy_pane("Privacy_Accessibility");
            }
            PermissionKind::InputMonitoring => {
                unsafe {
                    let _ = CGRequestListenEventAccess();
                }
                open_macos_privacy_pane("Privacy_ListenEvent");
            }
            PermissionKind::AllMissing => {
                let ax = unsafe { AXIsProcessTrusted() };
                let im = unsafe { CGPreflightListenEventAccess() };
                if !ax {
                    prompt_accessibility_permission();
                }
                if !im {
                    unsafe {
                        let _ = CGRequestListenEventAccess();
                    }
                }
                if !ax {
                    open_macos_privacy_pane("Privacy_Accessibility");
                } else if !im {
                    open_macos_privacy_pane("Privacy_ListenEvent");
                } else {
                    open_macos_privacy_pane("Privacy_Accessibility");
                }
            }
        }
        Ok(())
    }

    fn activate_app(&self) {
        unsafe {
            if let Some(app_cls) = AnyClass::get(c"NSApplication") {
                let app: *mut AnyObject = msg_send![app_cls, sharedApplication];
                if !app.is_null() {
                    let _: () = msg_send![app, activateIgnoringOtherApps: Bool::YES];
                }
            }
        }
    }

    fn set_application_icon(&self, rgba: &[u8], width: u32, height: u32) {
        let Ok(png_bytes) = encode_rgba_png(rgba, width, height) else {
            return;
        };
        unsafe {
            if let Some(app_cls) = AnyClass::get(c"NSApplication")
                && let Some(data_cls) = AnyClass::get(c"NSData")
                && let Some(img_cls) = AnyClass::get(c"NSImage")
            {
                let app: *mut AnyObject = msg_send![app_cls, sharedApplication];
                let ns_data: *mut AnyObject = msg_send![
                    data_cls,
                    dataWithBytes: png_bytes.as_ptr().cast::<c_void>(),
                    length: png_bytes.len()
                ];
                if !app.is_null() && !ns_data.is_null() {
                    let alloc: *mut AnyObject = msg_send![img_cls, alloc];
                    let img: *mut AnyObject = msg_send![alloc, initWithData: ns_data];
                    if !img.is_null() {
                        let _: () = msg_send![app, setApplicationIconImage: img];
                        let _: () = msg_send![img, release];
                    }
                }
            }
        }
    }

    fn list_monitors(&self) -> Vec<MonitorRect> {
        let mut ids = [0u32; 16];
        let mut count: u32 = 0;
        let rc = unsafe { CGGetActiveDisplayList(ids.len() as u32, ids.as_mut_ptr(), &mut count) };
        if rc != 0 || count == 0 {
            return vec![MonitorRect {
                index: 0,
                name: "Display 1".into(),
                x: 0,
                y: 0,
                width: 1440,
                height: 900,
                is_primary: true,
                scale_factor: 2.0,
            }];
        }

        let main_id = unsafe { CGMainDisplayID() };
        let mut out = Vec::with_capacity(count as usize);
        for (idx, &display_id) in ids.iter().take(count as usize).enumerate() {
            let bounds = unsafe { CGDisplayBounds(display_id) };
            let logical_w = bounds.size.width.max(1.0);
            let logical_h = bounds.size.height.max(1.0);
            let scale_factor = unsafe {
                let mode = CGDisplayCopyDisplayMode(display_id);
                if !mode.is_null() {
                    let px_w = CGDisplayModeGetPixelWidth(mode) as f64;
                    CGDisplayModeRelease(mode);
                    let sf = (px_w / logical_w) as f32;
                    if sf.is_finite() && sf >= 0.5 { sf } else { 1.0 }
                } else {
                    1.0
                }
            };
            // Store physical pixel bounds matching WindowsBackend convention (`logical * scale`).
            let scale = f64::from(scale_factor);
            out.push(MonitorRect {
                index: idx,
                name: format!("DISPLAY-{display_id}"),
                x: (bounds.origin.x * scale).round() as i32,
                y: (bounds.origin.y * scale).round() as i32,
                width: (logical_w * scale).round().max(1.0) as u32,
                height: (logical_h * scale).round().max(1.0) as u32,
                is_primary: display_id == main_id,
                scale_factor,
            });
        }
        out.sort_by_key(|m| (!m.is_primary, m.index));
        for (i, m) in out.iter_mut().enumerate() {
            m.index = i;
        }
        out
    }

    fn set_keep_awake(&self, enabled: bool, keep_display_on: bool) -> Result<(), PlatformError> {
        let mut guard = self.keep_awake_assertion.lock().expect("keep_awake lock");
        if let Some(old_id) = guard.take() {
            unsafe {
                let _ = IOPMAssertionRelease(old_id);
            }
        }
        if !enabled {
            return Ok(());
        }

        let assertion_type = if keep_display_on {
            "PreventUserIdleDisplaySleep"
        } else {
            "PreventUserIdleSystemSleep"
        };
        let cf_type = make_cf_string(assertion_type);
        let cf_name = make_cf_string("Veil Keep-Awake (AI Agents Active)");
        let mut id: IOPMAssertionID = 0;
        let rc = unsafe {
            IOPMAssertionCreateWithName(cf_type, K_IO_PM_ASSERTION_LEVEL_ON, cf_name, &mut id)
        };
        unsafe {
            if !cf_type.is_null() {
                CFRelease(cf_type);
            }
            if !cf_name.is_null() {
                CFRelease(cf_name);
            }
        }
        if rc != 0 {
            return Err(PlatformError::OsError {
                api: "IOPMAssertionCreateWithName",
                code: rc as u32,
            });
        }
        *guard = Some(id);
        Ok(())
    }

    fn wake_display(&self) -> Result<(), PlatformError> {
        let cf_name = make_cf_string("Veil Display Wake");
        let mut id: IOPMAssertionID = 0;
        let rc = unsafe { IOPMAssertionDeclareUserActivity(cf_name, 0, &mut id) };
        unsafe {
            if !cf_name.is_null() {
                CFRelease(cf_name);
            }
        }
        if rc != 0 {
            warn!(rc, "IOPMAssertionDeclareUserActivity returned non-zero");
        }
        Ok(())
    }

    fn configure_surface_window(
        &self,
        handle: RawWindowHandle,
        policy: SurfaceWindowPolicy,
    ) -> Result<(), PlatformError> {
        unsafe {
            let ns_window = ns_window_from_handle(handle)?;
            // 0 = NSWindowSharingNone (excluded from CGWindowListCreateImage / ScreenCaptureKit)
            // 1 = NSWindowSharingReadOnly (standard visible)
            let sharing_type: usize = if policy.capture_excluded { 0 } else { 1 };
            let _: () = msg_send![ns_window, setSharingType: sharing_type];

            let level: isize = match (policy.surface, policy.z_order, policy.editable) {
                (SurfaceKind::Lock, _, _) => NS_SCREEN_SAVER_WINDOW_LEVEL,
                (SurfaceKind::Panel, PanelZOrder::Topmost, _) => NS_FLOATING_WINDOW_LEVEL,
                (SurfaceKind::Panel, PanelZOrder::Normal, _) => NS_NORMAL_WINDOW_LEVEL,
                (SurfaceKind::Panel, PanelZOrder::Bottom, true) => NS_NORMAL_WINDOW_LEVEL,
                (SurfaceKind::Panel, PanelZOrder::Bottom, false) => NS_DESKTOP_WINDOW_LEVEL,
            };
            let _: () = msg_send![ns_window, setLevel: level];

            let ignores_mouse = Bool::new(policy.click_through && !policy.editable);
            let _: () = msg_send![ns_window, setIgnoresMouseEvents: ignores_mouse];

            let alpha: f64 = f64::from(policy.opacity.clamp(0.35, 1.0));
            let _: () = msg_send![ns_window, setAlphaValue: alpha];

            let behavior: usize = NS_WINDOW_COLLECTION_CAN_JOIN_ALL_SPACES
                | NS_WINDOW_COLLECTION_STATIONARY
                | NS_WINDOW_COLLECTION_IGNORES_CYCLE
                | NS_WINDOW_COLLECTION_FULL_SCREEN_AUXILIARY;
            let _: () = msg_send![ns_window, setCollectionBehavior: behavior];

            // For Lock Screen, expand the window frame to the full NSScreen bounds AFTER elevating
            // to `NS_SCREEN_SAVER_WINDOW_LEVEL` so AppKit does not clamp it below the Menu Bar or Dock.
            if policy.surface == SurfaceKind::Lock {
                let mut screen: *mut AnyObject = msg_send![ns_window, screen];
                if screen.is_null()
                    && let Some(ns_screen_cls) = AnyClass::get(c"NSScreen")
                {
                    screen = msg_send![ns_screen_cls, mainScreen];
                }
                if !screen.is_null() {
                    let full_frame: CGRect = msg_send![screen, frame];
                    if full_frame.size.width > 0.0 && full_frame.size.height > 0.0 {
                        let _: () = msg_send![ns_window, setFrame: full_frame, display: Bool::YES];
                    }
                }
            }

            if policy.surface == SurfaceKind::Panel
                && policy.z_order == PanelZOrder::Bottom
                && !policy.editable
            {
                let _: () = msg_send![ns_window, orderBack: null_mut::<AnyObject>()];
            } else {
                let _: () = msg_send![ns_window, orderFrontRegardless];
            }
        }
        info!(?policy, "configured macOS NSWindow surface");
        Ok(())
    }

    fn style_app_window(
        &self,
        handle: RawWindowHandle,
        theme: AppWindowTheme,
    ) -> Result<(), PlatformError> {
        unsafe {
            let ns_window = ns_window_from_handle(handle)?;
            if let Some(ns_string_cls) = AnyClass::get(c"NSString")
                && let Some(ns_app_cls) = AnyClass::get(c"NSAppearance")
            {
                let name = if theme.is_light {
                    c"NSAppearanceNameAqua"
                } else {
                    c"NSAppearanceNameDarkAqua"
                };
                let ns_name: *mut AnyObject =
                    msg_send![ns_string_cls, stringWithUTF8String: name.as_ptr()];
                if !ns_name.is_null() {
                    let appearance: *mut AnyObject =
                        msg_send![ns_app_cls, appearanceNamed: ns_name];
                    if !appearance.is_null() {
                        let _: () = msg_send![ns_window, setAppearance: appearance];
                    }
                }
            }

            let _: () = msg_send![ns_window, setTitlebarAppearsTransparent: Bool::YES];
            if let Some(ns_color_cls) = AnyClass::get(c"NSColor") {
                let (r, g, b) = theme.caption_rgb;
                let color: *mut AnyObject = msg_send![
                    ns_color_cls,
                    colorWithSRGBRed: f64::from(r) / 255.0,
                    green: f64::from(g) / 255.0,
                    blue: f64::from(b) / 255.0,
                    alpha: 1.0_f64
                ];
                if !color.is_null() {
                    let _: () = msg_send![ns_window, setBackgroundColor: color];
                }
            }
        }
        Ok(())
    }

    fn configure_unlock_window(
        &self,
        handle: RawWindowHandle,
        above_lock: bool,
    ) -> Result<(), PlatformError> {
        if !above_lock {
            return Ok(());
        }
        unsafe {
            let ns_window = ns_window_from_handle(handle)?;
            // Place RemoteUnlock strictly above the NSScreenSaverWindowLevel Lock Screen so it is
            // always visible and interactive on macOS.
            let _: () = msg_send![ns_window, setLevel: NS_SCREEN_SAVER_WINDOW_LEVEL + 1];
            let _: () = msg_send![ns_window, setSharingType: 1usize];
            let behavior: usize = NS_WINDOW_COLLECTION_CAN_JOIN_ALL_SPACES
                | NS_WINDOW_COLLECTION_FULL_SCREEN_AUXILIARY;
            let _: () = msg_send![ns_window, setCollectionBehavior: behavior];
            let _: () = msg_send![ns_window, orderFrontRegardless];
        }
        Ok(())
    }

    fn get_window_bounds(&self, handle: RawWindowHandle) -> Option<(i32, i32, u32, u32)> {
        unsafe {
            let ns_window = ns_window_from_handle(handle).ok()?;
            let frame: CGRect = msg_send![ns_window, frame];
            let main_bounds = CGDisplayBounds(CGMainDisplayID());
            // Convert Cocoa bottom-left origin to top-left logical coordinates.
            let x = frame.origin.x.round() as i32;
            let y = (main_bounds.size.height - (frame.origin.y + frame.size.height)).round() as i32;
            let w = frame.size.width.round().max(1.0) as u32;
            let h = frame.size.height.round().max(1.0) as u32;
            Some((x, y, w, h))
        }
    }

    fn get_cursor_state(&self) -> Option<(i32, i32, bool)> {
        unsafe {
            let ev = CGEventCreate(null_mut());
            if ev.is_null() {
                return None;
            }
            let loc = CGEventGetLocation(ev);
            CFRelease(ev);
            let pressed = CGEventSourceButtonState(K_CG_EVENT_SOURCE_STATE_HID_SYSTEM, 0);
            Some((loc.x.round() as i32, loc.y.round() as i32, pressed))
        }
    }

    fn set_launch_at_startup(&self, enabled: bool, exe_path: &Path) -> Result<(), PlatformError> {
        let Some(plist_path) = launch_agent_plist_path() else {
            return Err(PlatformError::Unsupported("HOME not set"));
        };
        if enabled {
            if let Some(parent) = plist_path.parent() {
                let _ = fs::create_dir_all(parent);
            }
            let plist = format_launch_agent_plist(exe_path);
            fs::write(&plist_path, plist).map_err(|_| PlatformError::OsError {
                api: "write_launch_agent",
                code: 1,
            })?;
        } else if plist_path.exists() {
            let _ = fs::remove_file(&plist_path);
        }
        Ok(())
    }

    fn query_launch_at_startup(&self) -> Result<Option<String>, PlatformError> {
        let Some(plist_path) = launch_agent_plist_path() else {
            return Ok(None);
        };
        if plist_path.exists() {
            Ok(Some(plist_path.display().to_string()))
        } else {
            Ok(None)
        }
    }

    fn open_directory(&self, path: &Path) -> Result<(), PlatformError> {
        let _ = Command::new("open").arg(path).spawn();
        Ok(())
    }

    fn copy_image_to_clipboard(
        &self,
        rgba: &[u8],
        width: u32,
        height: u32,
    ) -> Result<(), PlatformError> {
        let png_bytes = encode_rgba_png(rgba, width, height)?;
        unsafe {
            let pb_cls = AnyClass::get(c"NSPasteboard").ok_or(PlatformError::OsError {
                api: "NSPasteboard",
                code: 1,
            })?;
            let data_cls = AnyClass::get(c"NSData").ok_or(PlatformError::OsError {
                api: "NSData",
                code: 2,
            })?;
            let str_cls = AnyClass::get(c"NSString").ok_or(PlatformError::OsError {
                api: "NSString",
                code: 3,
            })?;
            let pb: *mut AnyObject = msg_send![pb_cls, generalPasteboard];
            let ns_data: *mut AnyObject = msg_send![
                data_cls,
                dataWithBytes: png_bytes.as_ptr().cast::<c_void>(),
                length: png_bytes.len()
            ];
            let ns_type: *mut AnyObject =
                msg_send![str_cls, stringWithUTF8String: c"public.png".as_ptr()];
            if pb.is_null() || ns_data.is_null() || ns_type.is_null() {
                return Err(PlatformError::OsError {
                    api: "NSPasteboard.setData",
                    code: 4,
                });
            }
            let _: isize = msg_send![pb, clearContents];
            let ok: Bool = msg_send![pb, setData: ns_data, forType: ns_type];
            if !ok.as_bool() {
                return Err(PlatformError::OsError {
                    api: "NSPasteboard.setData",
                    code: 5,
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
        unsafe {
            let ns_window = ns_window_from_handle(handle)?;
            let level = match z_order {
                PanelZOrder::Topmost => NS_FLOATING_WINDOW_LEVEL,
                PanelZOrder::Normal => NS_NORMAL_WINDOW_LEVEL,
                PanelZOrder::Bottom => NS_DESKTOP_WINDOW_LEVEL,
            };
            let _: () = msg_send![ns_window, setLevel: level];
            if z_order == PanelZOrder::Bottom {
                let _: () = msg_send![ns_window, orderBack: null_mut::<AnyObject>()];
            } else {
                let _: () = msg_send![ns_window, orderFrontRegardless];
            }
        }
        Ok(())
    }

    fn start_input_gate(
        &self,
        mode: LockMode,
        tx: mpsc::UnboundedSender<PhysicalKeyEvent>,
    ) -> Result<Box<dyn InputGateGuard>, PlatformError> {
        if !unsafe { AXIsProcessTrusted() } {
            let perms = self.check_permissions();
            return Err(PlatformError::HookInitFailed(
                perms.guidance.unwrap_or_else(|| {
                    "Grant Accessibility & Input Monitoring in macOS System Settings".into()
                }),
            ));
        }

        let active = Arc::new(AtomicBool::new(false));
        let run_loop_slot = Arc::new(AtomicU64::new(0));
        let (ready_tx, ready_rx) = std::sync::mpsc::channel::<Result<(), String>>();

        let active_bg = Arc::clone(&active);
        let rl_bg = Arc::clone(&run_loop_slot);

        let thread = thread::Builder::new()
            .name("veil-macos-event-tap".into())
            .spawn(move || {
                let ctx = Box::new(TapContext {
                    mode,
                    tx,
                    tap_port: AtomicU64::new(0),
                    last_activity_ms: AtomicU64::new(0),
                });
                let ctx_ptr = Box::into_raw(ctx);

                let mask: u64 = (1u64 << K_CG_EVENT_KEY_DOWN)
                    | (1u64 << K_CG_EVENT_KEY_UP)
                    | (1u64 << K_CG_EVENT_FLAGS_CHANGED)
                    | (1u64 << K_CG_EVENT_LEFT_MOUSE_DOWN)
                    | (1u64 << K_CG_EVENT_LEFT_MOUSE_UP)
                    | (1u64 << K_CG_EVENT_RIGHT_MOUSE_DOWN)
                    | (1u64 << K_CG_EVENT_RIGHT_MOUSE_UP)
                    | (1u64 << K_CG_EVENT_MOUSE_MOVED)
                    | (1u64 << K_CG_EVENT_LEFT_MOUSE_DRAGGED)
                    | (1u64 << K_CG_EVENT_RIGHT_MOUSE_DRAGGED)
                    | (1u64 << K_CG_EVENT_SCROLL_WHEEL)
                    | (1u64 << K_CG_EVENT_OTHER_MOUSE_DOWN)
                    | (1u64 << K_CG_EVENT_OTHER_MOUSE_UP);

                unsafe {
                    let tap = CGEventTapCreate(
                        K_CG_HID_EVENT_TAP,
                        K_CG_HEAD_INSERT_EVENT_TAP,
                        K_CG_EVENT_TAP_OPTION_DEFAULT,
                        mask,
                        event_tap_callback,
                        ctx_ptr as *mut c_void,
                    );
                    if tap.is_null() {
                        drop(Box::from_raw(ctx_ptr));
                        let _ = ready_tx.send(Err(
                            "CGEventTapCreate failed — enable Veil in System Settings → Privacy & Security → Accessibility & Input Monitoring".into(),
                        ));
                        return;
                    }
                    (*ctx_ptr).tap_port.store(tap as u64, Ordering::Release);

                    let source = CFMachPortCreateRunLoopSource(null_mut(), tap, 0);
                    let rl = CFRunLoopGetCurrent();
                    rl_bg.store(rl as u64, Ordering::Release);
                    CFRunLoopAddSource(rl, source, kCFRunLoopCommonModes);
                    CGEventTapEnable(tap, true);
                    active_bg.store(true, Ordering::Release);
                    let _ = ready_tx.send(Ok(()));

                    CFRunLoopRun();

                    active_bg.store(false, Ordering::Release);
                    rl_bg.store(0, Ordering::Release);
                    CGEventTapEnable(tap, false);
                    CFMachPortInvalidate(tap);
                    CFRelease(source);
                    CFRelease(tap);
                    drop(Box::from_raw(ctx_ptr));
                }
            })
            .map_err(|e| PlatformError::HookInitFailed(e.to_string()))?;

        let start = Instant::now();
        match ready_rx.recv_timeout(std::time::Duration::from_secs(3)) {
            Ok(Ok(())) => {
                info!(
                    ?mode,
                    elapsed_ms = start.elapsed().as_millis(),
                    "macOS CGEventTap active"
                );
                Ok(Box::new(MacOsInputGate {
                    active,
                    run_loop: run_loop_slot,
                    thread: Some(thread),
                }))
            }
            Ok(Err(msg)) => {
                let _ = thread.join();
                Err(PlatformError::HookInitFailed(msg))
            }
            Err(_) => Err(PlatformError::HookInitFailed(
                "Timed out waiting for macOS CGEventTap initialization".into(),
            )),
        }
    }

    fn is_secure_desktop_active(&self) -> bool {
        false
    }

    fn idle_duration_secs(&self) -> u64 {
        let secs = unsafe {
            CGEventSourceSecondsSinceLastEventType(
                K_CG_EVENT_SOURCE_STATE_COMBINED_SESSION,
                K_CG_ANY_INPUT_EVENT_TYPE,
            )
        };
        if secs.is_finite() && secs >= 0.0 {
            secs.floor() as u64
        } else {
            0
        }
    }

    fn trigger_system_hard_lock(&self) -> Result<(), PlatformError> {
        // Dynamically invoke Apple's private `SACLockScreenImmediate` (same instant lock as Cmd+Ctrl+Q).
        unsafe {
            let lib = libc::dlopen(
                c"/System/Library/PrivateFrameworks/login.framework/Versions/Current/login"
                    .as_ptr(),
                libc::RTLD_LAZY,
            );
            if !lib.is_null() {
                let sym = libc::dlsym(lib, c"SACLockScreenImmediate".as_ptr());
                if !sym.is_null() {
                    let lock_fn: extern "C" fn() =
                        std::mem::transmute::<*mut c_void, extern "C" fn()>(sym);
                    lock_fn();
                    libc::dlclose(lib);
                    return Ok(());
                }
                libc::dlclose(lib);
            }
        }
        // Fallback: put display to sleep immediately (triggers macOS screen lock if enabled).
        let status = Command::new("pmset").arg("displaysleepnow").status();
        match status {
            Ok(s) if s.success() => Ok(()),
            Ok(s) => Err(PlatformError::OsError {
                api: "pmset",
                code: s.code().unwrap_or(1) as u32,
            }),
            Err(_) => Err(PlatformError::Unsupported("pmset displaysleepnow")),
        }
    }

    fn capture_screen_pixel(&self, _x: i32, _y: i32) -> Result<(u8, u8, u8), PlatformError> {
        Err(PlatformError::Unsupported("capture_screen_pixel"))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn launch_agent_plist_escapes_special_chars() {
        let plist = format_launch_agent_plist(Path::new(
            "/Applications/Veil & Co/Veil.app/Contents/MacOS/veil",
        ));
        assert!(plist.contains("<string>io.veil-rs.veil</string>"));
        assert!(plist.contains("/Applications/Veil &amp; Co/Veil.app/Contents/MacOS/veil"));
        assert!(plist.contains("<string>--minimized</string>"));
    }
}
