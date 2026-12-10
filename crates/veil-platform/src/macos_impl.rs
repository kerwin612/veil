//! Native macOS implementation of `PlatformBackend`.
//!
//! Zero-permission native desktop integration for Veil's macOS AI Agent Command Center:
//! - AppKit `NSWindow`: dynamic Z-order levels (`Ambient Display`, `Topmost`, `Normal`, `Bottom`),
//!   click-through (`ignoresMouseEvents`), cross-Space `collectionBehavior`, live opacity, and
//!   theme-synced transparent titlebars (`NSAppearance` + `backgroundColor`).
//! - CoreGraphics: multi-monitor enumeration with Retina scale factors, live cursor sampling,
//!   and idle time query (zero Accessibility or Input Monitoring permissions required).
//! - IOKit: `IOPMAssertion` Keep-Awake (system + display) and one-shot `wake_display`.
//! - Native desktop integration: `~/Library/LaunchAgents/io.veil-rs.veil.plist` auto-start,
//!   `NSPasteboard` PNG copy, Dock icon & foreground activation, and one-click native macOS Lock
//!   (`SACLockScreenImmediate` with `pmset displaysleepnow` fallback).

pub mod diag;
mod ghost;

use crate::traits::{
    AppWindowTheme, GhostDisplayIsolation, InputGateGuard, MonitorRect, PermissionKind,
    PhysicalKeyEvent, PlatformBackend, PlatformError, PlatformPermissionStatus,
    SurfaceWindowPolicy,
};
use objc2::encode::{Encode, Encoding};
use objc2::runtime::{AnyClass, AnyObject, Bool, Sel};
use objc2::{msg_send, sel};
use raw_window_handle::RawWindowHandle;
use std::collections::HashSet;
use std::ffi::{CString, c_char, c_double, c_void};
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::ptr::null_mut;
use std::sync::atomic::{AtomicPtr, Ordering};
use std::sync::{LazyLock, Mutex, Once};
use tokio::sync::mpsc;
use tracing::{info, warn};
use veil_protocol::{LockMode, PanelZOrder, PlatformCapabilitiesDto, SurfaceKind};

// ---- CoreGraphics / CoreFoundation / IOKit FFI ----

type CGDirectDisplayID = u32;
type CGError = i32;
type CGEventRef = *mut c_void;
type CFStringRef = *const c_void;
type CFAllocatorRef = *const c_void;
type IOPMAssertionID = u32;
type IOReturn = i32;

const K_CF_STRING_ENCODING_UTF8: u32 = 0x0800_0100;
const K_CG_EVENT_SOURCE_STATE_COMBINED_SESSION: i32 = 0;
const K_CG_EVENT_SOURCE_STATE_HID_SYSTEM: i32 = 1;
const K_CG_ANY_INPUT_EVENT_TYPE: u32 = !0u32;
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

#[link(name = "CoreFoundation", kind = "framework")]
unsafe extern "C" {
    fn CFStringCreateWithCString(
        alloc: CFAllocatorRef,
        c_str: *const c_char,
        encoding: u32,
    ) -> CFStringRef;
    fn CFRelease(cf: *const c_void);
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

    fn CGEventCreate(source: *const c_void) -> CGEventRef;
    fn CGEventGetLocation(event: CGEventRef) -> CGPoint;
    fn CGEventSourceButtonState(state_id: i32, button: u32) -> bool;
    fn CGEventSourceSecondsSinceLastEventType(state_id: i32, event_type: u32) -> c_double;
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

unsafe extern "C" {
    fn object_getClass(obj: *mut AnyObject) -> *mut c_void;
    fn class_getInstanceMethod(cls: *mut c_void, name: Sel) -> *mut c_void;
    fn method_getImplementation(m: *mut c_void) -> *mut c_void;
    fn method_getTypeEncoding(m: *mut c_void) -> *const c_char;
    fn class_addMethod(cls: *mut c_void, name: Sel, imp: *mut c_void, types: *const c_char)
    -> Bool;
    fn method_setImplementation(m: *mut c_void, imp: *mut c_void) -> *mut c_void;
}

static CONSTRAIN_HOOK_ONCE: Once = Once::new();
static ORIG_CONSTRAIN_IMP: AtomicPtr<c_void> = AtomicPtr::new(null_mut());
static ORIG_SET_LEVEL_IMP: AtomicPtr<c_void> = AtomicPtr::new(null_mut());
static LOCK_WINDOWS: LazyLock<Mutex<HashSet<usize>>> = LazyLock::new(|| Mutex::new(HashSet::new()));

type ConstrainFrameImp = extern "C" fn(*mut AnyObject, Sel, CGRect, *mut AnyObject) -> CGRect;
type SetLevelImp = extern "C" fn(*mut AnyObject, Sel, isize);

pub(super) fn clear_tracked_lock_windows() {
    if let Ok(mut set) = LOCK_WINDOWS.lock() {
        set.clear();
    }
}

fn is_tracked_lock_window(ptr: *mut AnyObject) -> bool {
    LOCK_WINDOWS
        .lock()
        .is_ok_and(|set| set.contains(&(ptr as usize)))
}

extern "C" fn unconstrained_lock_frame_rect(
    this: *mut AnyObject,
    cmd: Sel,
    frame_rect: CGRect,
    screen: *mut AnyObject,
) -> CGRect {
    if is_tracked_lock_window(this) {
        // Bypass AppKit's Menu Bar clamping ONLY for Veil's full-screen Lock windows.
        return frame_rect;
    }
    let orig = ORIG_CONSTRAIN_IMP.load(Ordering::Acquire);
    if !orig.is_null() {
        let orig_fn: ConstrainFrameImp = unsafe { std::mem::transmute(orig) };
        return orig_fn(this, cmd, frame_rect, screen);
    }
    frame_rect
}

extern "C" fn guarded_lock_set_level(this: *mut AnyObject, cmd: Sel, mut level: isize) {
    if is_tracked_lock_window(this) && level < NS_SCREEN_SAVER_WINDOW_LEVEL {
        // Prevent winit/iced from downgrading Lock windows back to NSFloatingWindowLevel (3),
        // which sits below the macOS Menu Bar (24). Keep at `NS_SCREEN_SAVER_WINDOW_LEVEL` (1000)
        // rather than `CGShieldingWindowLevel` so ScreenCaptureKit / WindowServer streams stay healthy.
        level = NS_SCREEN_SAVER_WINDOW_LEVEL;
    }
    let orig = ORIG_SET_LEVEL_IMP.load(Ordering::Acquire);
    if !orig.is_null() {
        let orig_fn: SetLevelImp = unsafe { std::mem::transmute(orig) };
        orig_fn(this, cmd, level);
    }
}

/// Install one-time `constrainFrameRect:toScreen:` and `setLevel:` overrides on winit's `NSWindow`
/// subclass so full-screen Lock windows stay at `CGShieldingWindowLevel()` and cover the Menu Bar.
unsafe fn ensure_unconstrained_lock_window_hook(ns_window: *mut AnyObject) {
    CONSTRAIN_HOOK_ONCE.call_once(|| unsafe {
        let cls = object_getClass(ns_window);
        if cls.is_null() {
            return;
        }
        // 1. Hook `constrainFrameRect:toScreen:`
        let sel_constrain = sel!(constrainFrameRect:toScreen:);
        let m_constrain = class_getInstanceMethod(cls, sel_constrain);
        if !m_constrain.is_null() {
            let orig_imp = method_getImplementation(m_constrain);
            let types = method_getTypeEncoding(m_constrain);
            if !orig_imp.is_null() && !types.is_null() {
                ORIG_CONSTRAIN_IMP.store(orig_imp, Ordering::Release);
                let new_imp = unconstrained_lock_frame_rect as ConstrainFrameImp as *mut c_void;
                let added = class_addMethod(cls, sel_constrain, new_imp, types);
                if !added.as_bool() {
                    let prev = method_setImplementation(m_constrain, new_imp);
                    if !prev.is_null() {
                        ORIG_CONSTRAIN_IMP.store(prev, Ordering::Release);
                    }
                }
            }
        }
        // 2. Hook `setLevel:`
        let sel_level = sel!(setLevel:);
        let m_level = class_getInstanceMethod(cls, sel_level);
        if !m_level.is_null() {
            let orig_imp = method_getImplementation(m_level);
            let types = method_getTypeEncoding(m_level);
            if !orig_imp.is_null() && !types.is_null() {
                ORIG_SET_LEVEL_IMP.store(orig_imp, Ordering::Release);
                let new_imp = guarded_lock_set_level as SetLevelImp as *mut c_void;
                let added = class_addMethod(cls, sel_level, new_imp, types);
                if !added.as_bool() {
                    let prev = method_setImplementation(m_level, new_imp);
                    if !prev.is_null() {
                        ORIG_SET_LEVEL_IMP.store(prev, Ordering::Release);
                    }
                }
            }
        }
    });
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

impl PlatformBackend for MacOsBackend {
    fn capabilities(&self) -> PlatformCapabilitiesDto {
        PlatformCapabilitiesDto {
            platform: "macos".into(),
            keep_awake: true,
            ghost_capture_exclusion: true,
            ghost_input_passthrough: true,
            human_vs_agent_input_split: true,
            secure_desktop_detection: false,
            system_hard_lock_fallback: true,
            dual_process_watchdog: true,
            panel_surfaces: true,
            panel_bottom_layer: true,
            notes: vec![
                "Virtual-Display Ghost Lock on macOS: creates a resolution-matched Virtual Main Display for Remote Desktop & Computer-Use Agents while Veil covers physical monitor(s) above Menu Bar & Dock.".into(),
                "Physical HID input (pid=0) is blocked/captured for Argon2id unlock while Remote Desktop & Agent synthetic events (pid!=0) pass through untouched.".into(),
                "Dual-Process Watchdog triggers native macOS Lock (SACLockScreenImmediate) in <1ms if Veil crashes while locked.".into(),
            ],
        }
    }

    fn check_permissions(&self) -> PlatformPermissionStatus {
        ghost::check_permissions()
    }

    fn open_permission_settings(&self) -> Result<(), PlatformError> {
        ghost::open_permission_settings_pane("Privacy_Accessibility")
    }

    fn request_permission(&self, kind: PermissionKind) -> Result<(), PlatformError> {
        ghost::request_permission(kind)
    }

    fn reset_permissions(&self) -> Result<(), PlatformError> {
        ghost::reset_permissions()
    }

    fn prepare_ghost_display(&self) -> Result<GhostDisplayIsolation, PlatformError> {
        ghost::prepare_ghost_display()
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
            let level: isize = match (policy.surface, policy.z_order, policy.editable) {
                (SurfaceKind::Lock, _, _) => NS_SCREEN_SAVER_WINDOW_LEVEL,
                (SurfaceKind::Panel, PanelZOrder::Topmost, _) => NS_FLOATING_WINDOW_LEVEL,
                (SurfaceKind::Panel, PanelZOrder::Normal, _) => NS_NORMAL_WINDOW_LEVEL,
                (SurfaceKind::Panel, PanelZOrder::Bottom, true) => NS_NORMAL_WINDOW_LEVEL,
                (SurfaceKind::Panel, PanelZOrder::Bottom, false) => NS_DESKTOP_WINDOW_LEVEL,
            };
            let _: () = msg_send![ns_window, setLevel: level];

            let ignores_mouse = Bool::new(
                policy.surface == SurfaceKind::Panel && policy.click_through && !policy.editable,
            );
            let _: () = msg_send![ns_window, setIgnoresMouseEvents: ignores_mouse];

            let alpha: f64 = f64::from(policy.opacity.clamp(0.35, 1.0));
            let _: () = msg_send![ns_window, setAlphaValue: alpha];

            let behavior: usize = NS_WINDOW_COLLECTION_CAN_JOIN_ALL_SPACES
                | NS_WINDOW_COLLECTION_STATIONARY
                | NS_WINDOW_COLLECTION_IGNORES_CYCLE
                | NS_WINDOW_COLLECTION_FULL_SCREEN_AUXILIARY;
            let _: () = msg_send![ns_window, setCollectionBehavior: behavior];

            // Expand Lock window across the full target NSScreen bounds (covering Menu Bar & Dock)
            // using opaque backing + `NS_SCREEN_SAVER_WINDOW_LEVEL` (1000) + `setLevel:`/`constrainFrameRect:`
            // guards (avoids legacy `CGShieldingWindowLevel` interference with ScreenCaptureKit).
            if policy.surface == SurfaceKind::Lock {
                if let Ok(mut set) = LOCK_WINDOWS.lock() {
                    set.insert(ns_window as usize);
                }
                ensure_unconstrained_lock_window_hook(ns_window);
                let _: () = msg_send![ns_window, setStyleMask: 0usize];
                let _: () = msg_send![ns_window, setHasShadow: Bool::NO];
                let _: () = msg_send![ns_window, setOpaque: Bool::YES];
                if let Some(ns_color_cls) = AnyClass::get(c"NSColor") {
                    let bg: *mut AnyObject = msg_send![
                        ns_color_cls,
                        colorWithSRGBRed: 0.05f64,
                        green: 0.07f64,
                        blue: 0.11f64,
                        alpha: 1.0f64
                    ];
                    if !bg.is_null() {
                        let _: () = msg_send![ns_window, setBackgroundColor: bg];
                    }
                }
                let _: () = msg_send![ns_window, setLevel: NS_SCREEN_SAVER_WINDOW_LEVEL];
                let mut screen: *mut AnyObject = msg_send![ns_window, screen];
                if screen.is_null()
                    && let Some(ns_screen_cls) = AnyClass::get(c"NSScreen")
                {
                    // Pick the screen whose center is closest to the window's current frame,
                    // avoiding accidentally snapping onto the Virtual Main Display.
                    let win_frame: CGRect = msg_send![ns_window, frame];
                    let wx = win_frame.origin.x + win_frame.size.width * 0.5;
                    let wy = win_frame.origin.y + win_frame.size.height * 0.5;
                    let screens: *mut AnyObject = msg_send![ns_screen_cls, screens];
                    if !screens.is_null() {
                        let count: usize = msg_send![screens, count];
                        let mut best_dist = f64::INFINITY;
                        for i in 0..count {
                            let cand: *mut AnyObject = msg_send![screens, objectAtIndex: i];
                            let cf: CGRect = msg_send![cand, frame];
                            let cx = cf.origin.x + cf.size.width * 0.5;
                            let cy = cf.origin.y + cf.size.height * 0.5;
                            let dist = (wx - cx).hypot(wy - cy);
                            if dist < best_dist {
                                best_dist = dist;
                                screen = cand;
                            }
                        }
                    }
                    if screen.is_null() {
                        screen = msg_send![ns_screen_cls, mainScreen];
                    }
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
            let unlock_level = NS_SCREEN_SAVER_WINDOW_LEVEL.saturating_add(1);
            let _: () = msg_send![ns_window, setLevel: unlock_level];
            let behavior: usize = NS_WINDOW_COLLECTION_CAN_JOIN_ALL_SPACES
                | NS_WINDOW_COLLECTION_FULL_SCREEN_AUXILIARY;
            let _: () = msg_send![ns_window, setCollectionBehavior: behavior];
            let _: () = msg_send![ns_window, makeKeyAndOrderFront: null_mut::<AnyObject>()];
            let _: () = msg_send![ns_window, orderFrontRegardless];
        }
        Ok(())
    }

    fn get_window_bounds(&self, handle: RawWindowHandle) -> Option<(i32, i32, u32, u32)> {
        unsafe {
            let ns_window = ns_window_from_handle(handle).ok()?;
            let frame: CGRect = msg_send![ns_window, frame];
            let main_bounds = CGDisplayBounds(CGMainDisplayID());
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
            // Lock windows are already pinned at `NS_SCREEN_SAVER_WINDOW_LEVEL` by `guarded_lock_set_level`;
            // avoid hammering WindowServer with 1Hz `orderFrontRegardless` calls while locked.
            if is_tracked_lock_window(ns_window) {
                return Ok(());
            }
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
        ghost::start_input_gate(mode, tx)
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
        // Dynamically invoke Apple's `SACLockScreenImmediate` (same instant lock as Cmd+Ctrl+Q).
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
