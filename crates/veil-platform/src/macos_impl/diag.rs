//! macOS feasibility diagnostics for the "virtual display + physical cover" architecture.
//!
//! Every probe here is strictly observe-only and self-reverting:
//! - `run_input_probe`: listen-only CGEventTap (never blocks or modifies any event) that reports
//!   which process / event-source state produced each mouse & keyboard event.
//! - `run_virtual_display_probe`: creates a temporary `CGVirtualDisplay`, optionally makes it the
//!   main display (`kCGConfigureForAppOnly`, auto-reverted when this process exits), optionally
//!   covers the physical displays, then removes everything after `secs`.
//! - `run_cover_probe`: shows a temporary full-screen window at screen-saver and shielding levels
//!   on every display (mouse-transparent), then closes it after `secs`.
//!
//! Killing the process (Ctrl+C) at any time restores the original state automatically.

use super::{
    CFRelease, CGDisplayBounds, CGDisplayCopyDisplayMode, CGDisplayModeGetPixelWidth,
    CGDisplayModeRelease, CGGetActiveDisplayList, CGMainDisplayID, CGRect, CGSize,
    NS_SCREEN_SAVER_WINDOW_LEVEL,
};
use objc2::msg_send;
use objc2::rc::autoreleasepool;
use objc2::runtime::{AnyClass, AnyObject, Bool};
use objc2::sel;
use std::collections::BTreeMap;
use std::ffi::{CStr, c_ulong, c_void};
use std::ptr::null_mut;
use std::sync::Mutex;
use std::sync::atomic::{AtomicPtr, AtomicU64, Ordering};
use std::time::{Duration, Instant};

type CGEventRef = *mut c_void;
type TapCallback = extern "C" fn(*mut c_void, u32, CGEventRef, *mut c_void) -> CGEventRef;

const K_CG_ANNOTATED_SESSION_EVENT_TAP: u32 = 2;
const K_CG_HEAD_INSERT_EVENT_TAP: u32 = 0;
const K_CG_EVENT_TAP_OPTION_LISTEN_ONLY: u32 = 1;
const K_CG_EVENT_SOURCE_UNIX_PROCESS_ID: u32 = 41;
const K_CG_EVENT_SOURCE_STATE_ID: u32 = 45;
const K_CG_EVENT_TAP_DISABLED_BY_TIMEOUT: u32 = 0xFFFF_FFFE;
const K_CG_EVENT_TAP_DISABLED_BY_USER_INPUT: u32 = 0xFFFF_FFFF;
const K_CG_CONFIGURE_FOR_APP_ONLY: u32 = 0;

#[link(name = "AppKit", kind = "framework")]
unsafe extern "C" {}

#[link(name = "CoreFoundation", kind = "framework")]
unsafe extern "C" {
    static kCFRunLoopDefaultMode: *const c_void;
    static kCFRunLoopCommonModes: *const c_void;
    fn CFRunLoopGetCurrent() -> *mut c_void;
    fn CFRunLoopRunInMode(mode: *const c_void, seconds: f64, return_after_source: u8) -> i32;
    fn CFMachPortCreateRunLoopSource(
        alloc: *const c_void,
        port: *mut c_void,
        order: isize,
    ) -> *mut c_void;
    fn CFRunLoopAddSource(rl: *mut c_void, source: *mut c_void, mode: *const c_void);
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
    fn CGShieldingWindowLevel() -> i32;
}

unsafe extern "C" {
    fn dispatch_get_global_queue(identifier: isize, flags: usize) -> *mut c_void;
    fn proc_pidpath(pid: i32, buffer: *mut c_void, buffersize: u32) -> i32;
}

// ---------------------------------------------------------------------------------------------
// Shared helpers
// ---------------------------------------------------------------------------------------------

fn ns_string(s: &CStr) -> *mut AnyObject {
    match AnyClass::get(c"NSString") {
        Some(cls) => unsafe { msg_send![cls, stringWithUTF8String: s.as_ptr()] },
        None => null_mut(),
    }
}

fn process_path(pid: i64) -> String {
    if pid <= 0 {
        return String::new();
    }
    let mut buf = vec![0u8; 4096];
    let n = unsafe { proc_pidpath(pid as i32, buf.as_mut_ptr().cast(), buf.len() as u32) };
    if n <= 0 {
        return "(process exited / unknown)".into();
    }
    buf.truncate(n as usize);
    String::from_utf8_lossy(&buf).into_owned()
}

fn parent_pid(pid: i32) -> Option<i32> {
    let out = std::process::Command::new("ps")
        .args(["-o", "ppid=", "-p", &pid.to_string()])
        .output()
        .ok()?;
    let s = String::from_utf8_lossy(&out.stdout);
    s.trim().parse::<i32>().ok().filter(|&p| p > 0)
}

fn print_process_chain() {
    println!(
        "  当前运行链条（若权限未生效，需在『输入监控』里勾选最外层的宿主 App 并完全重启它）："
    );
    let mut cur = std::process::id() as i32;
    for depth in 0..8 {
        let path = process_path(i64::from(cur));
        println!("    [{depth}] pid={cur}  {path}");
        if cur <= 1 {
            break;
        }
        let Some(ppid) = parent_pid(cur) else {
            break;
        };
        if ppid == cur {
            break;
        }
        cur = ppid;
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

#[derive(Debug, Clone, Copy)]
struct DisplayInfo {
    id: u32,
    bounds: CGRect,
    is_main: bool,
}

fn active_displays() -> Vec<DisplayInfo> {
    let mut ids = [0u32; 32];
    let mut count = 0u32;
    let rc = unsafe { CGGetActiveDisplayList(ids.len() as u32, ids.as_mut_ptr(), &mut count) };
    if rc != 0 {
        return Vec::new();
    }
    let main = unsafe { CGMainDisplayID() };
    ids.iter()
        .take(count as usize)
        .map(|&id| DisplayInfo {
            id,
            bounds: unsafe { CGDisplayBounds(id) },
            is_main: id == main,
        })
        .collect()
}

fn print_displays(title: &str, virtual_id: Option<u32>) {
    println!("  {title}");
    for d in active_displays() {
        let kind = if Some(d.id) == virtual_id {
            "虚拟屏(Veil测试)"
        } else {
            "物理屏"
        };
        println!(
            "    - 显示器 #{:<10} {:<14} {}x{} @ ({}, {}){}",
            d.id,
            kind,
            d.bounds.size.width,
            d.bounds.size.height,
            d.bounds.origin.x,
            d.bounds.origin.y,
            if d.is_main { "  <== 主屏" } else { "" }
        );
    }
}

/// Pump AppKit + CFRunLoop events for `dur` so windows draw and display changes propagate.
fn pump(dur: Duration) {
    let deadline = Instant::now() + dur;
    let app = AnyClass::get(c"NSApplication")
        .map(|cls| -> *mut AnyObject { unsafe { msg_send![cls, sharedApplication] } })
        .unwrap_or(null_mut());
    let date_cls = AnyClass::get(c"NSDate");
    while Instant::now() < deadline {
        autoreleasepool(|_| unsafe {
            if !app.is_null()
                && let Some(date_cls) = date_cls
            {
                let until: *mut AnyObject =
                    msg_send![date_cls, dateWithTimeIntervalSinceNow: 0.05f64];
                let mode = kCFRunLoopDefaultMode as *mut AnyObject;
                loop {
                    let ev: *mut AnyObject = msg_send![
                        app,
                        nextEventMatchingMask: u64::MAX,
                        untilDate: until,
                        inMode: mode,
                        dequeue: Bool::YES
                    ];
                    if ev.is_null() {
                        break;
                    }
                    let _: () = msg_send![app, sendEvent: ev];
                }
            } else {
                CFRunLoopRunInMode(kCFRunLoopDefaultMode, 0.05, 0);
            }
        });
    }
}

fn init_app() -> *mut AnyObject {
    let Some(cls) = AnyClass::get(c"NSApplication") else {
        return null_mut();
    };
    unsafe {
        let app: *mut AnyObject = msg_send![cls, sharedApplication];
        if !app.is_null() {
            // NSApplicationActivationPolicyAccessory: no Dock icon, no menu bar takeover.
            let _: Bool = msg_send![app, setActivationPolicy: 1isize];
            let _: () = msg_send![app, finishLaunching];
        }
        app
    }
}

fn screen_display_id(screen: *mut AnyObject) -> u32 {
    unsafe {
        let desc: *mut AnyObject = msg_send![screen, deviceDescription];
        if desc.is_null() {
            return 0;
        }
        let key = ns_string(c"NSScreenNumber");
        let num: *mut AnyObject = msg_send![desc, objectForKey: key];
        if num.is_null() {
            return 0;
        }
        msg_send![num, unsignedIntValue]
    }
}

struct CoverWindow {
    window: *mut AnyObject,
    display_id: u32,
    screen_frame: CGRect,
}

/// Create mouse-transparent full-screen cover windows on every screen except `skip_display`.
fn create_cover_windows(
    level: isize,
    rgb: (f64, f64, f64),
    skip_display: Option<u32>,
) -> Vec<CoverWindow> {
    let mut out = Vec::new();
    let (Some(screen_cls), Some(window_cls), Some(color_cls)) = (
        AnyClass::get(c"NSScreen"),
        AnyClass::get(c"NSWindow"),
        AnyClass::get(c"NSColor"),
    ) else {
        return out;
    };
    autoreleasepool(|_| unsafe {
        let screens: *mut AnyObject = msg_send![screen_cls, screens];
        if screens.is_null() {
            return;
        }
        let count: usize = msg_send![screens, count];
        for i in 0..count {
            let screen: *mut AnyObject = msg_send![screens, objectAtIndex: i];
            let display_id = screen_display_id(screen);
            if Some(display_id) == skip_display {
                continue;
            }
            let frame: CGRect = msg_send![screen, frame];
            let alloc: *mut AnyObject = msg_send![window_cls, alloc];
            let window: *mut AnyObject = msg_send![
                alloc,
                initWithContentRect: frame,
                styleMask: 0usize,
                backing: 2usize,
                defer: Bool::NO
            ];
            if window.is_null() {
                continue;
            }
            let _: () = msg_send![window, setReleasedWhenClosed: Bool::NO];
            let color: *mut AnyObject = msg_send![
                color_cls,
                colorWithSRGBRed: rgb.0,
                green: rgb.1,
                blue: rgb.2,
                alpha: 1.0f64
            ];
            let _: () = msg_send![window, setBackgroundColor: color];
            let _: () = msg_send![window, setOpaque: Bool::YES];
            let _: () = msg_send![window, setHasShadow: Bool::NO];
            let _: () = msg_send![window, setIgnoresMouseEvents: Bool::YES];
            let _: () = msg_send![window, setLevel: level];
            // canJoinAllSpaces | stationary | ignoresCycle | fullScreenAuxiliary
            let behavior: usize = (1 << 0) | (1 << 4) | (1 << 6) | (1 << 8);
            let _: () = msg_send![window, setCollectionBehavior: behavior];
            let _: () = msg_send![window, setFrame: frame, display: Bool::YES];
            let _: () = msg_send![window, orderFrontRegardless];
            out.push(CoverWindow {
                window,
                display_id,
                screen_frame: frame,
            });
        }
    });
    out
}

fn report_cover_windows(windows: &[CoverWindow]) {
    for w in windows {
        unsafe {
            let level: isize = msg_send![w.window, level];
            let frame: CGRect = msg_send![w.window, frame];
            let full = (frame.size.width - w.screen_frame.size.width).abs() < 1.0
                && (frame.size.height - w.screen_frame.size.height).abs() < 1.0
                && (frame.origin.x - w.screen_frame.origin.x).abs() < 1.0
                && (frame.origin.y - w.screen_frame.origin.y).abs() < 1.0;
            println!(
                "    - 显示器 #{:<10} 窗口层级={} (顶栏=24, Dock=20)  窗口={}x{} 屏幕={}x{}  {}",
                w.display_id,
                level,
                frame.size.width,
                frame.size.height,
                w.screen_frame.size.width,
                w.screen_frame.size.height,
                if full {
                    "[OK] 尺寸覆盖整屏"
                } else {
                    "[!!] 尺寸未覆盖整屏（被系统裁剪）"
                }
            );
        }
    }
}

fn close_cover_windows(windows: Vec<CoverWindow>) {
    for w in windows {
        unsafe {
            let _: () = msg_send![w.window, orderOut: null_mut::<AnyObject>()];
            let _: () = msg_send![w.window, close];
            let _: () = msg_send![w.window, release];
        }
    }
}

// ---------------------------------------------------------------------------------------------
// 1. Input source probe (listen-only, never blocks anything)
// ---------------------------------------------------------------------------------------------

#[derive(Debug, Default, Clone, Copy)]
struct SourceStats {
    moves: u64,
    clicks: u64,
    scrolls: u64,
    keys: u64,
    keys_without_unicode: u64,
}

static INPUT_STATS: Mutex<BTreeMap<(i64, i64), SourceStats>> = Mutex::new(BTreeMap::new());
static TAP_PORT: AtomicPtr<c_void> = AtomicPtr::new(null_mut());
static TOTAL_CALLBACKS: AtomicU64 = AtomicU64::new(0);

extern "C" fn input_tap_callback(
    _proxy: *mut c_void,
    event_type: u32,
    event: CGEventRef,
    _user: *mut c_void,
) -> CGEventRef {
    TOTAL_CALLBACKS.fetch_add(1, Ordering::Relaxed);
    if event_type == K_CG_EVENT_TAP_DISABLED_BY_TIMEOUT
        || event_type == K_CG_EVENT_TAP_DISABLED_BY_USER_INPUT
    {
        let port = TAP_PORT.load(Ordering::SeqCst);
        if !port.is_null() {
            unsafe { CGEventTapEnable(port, true) };
        }
        return event;
    }
    if event.is_null() {
        return event;
    }
    let pid = unsafe { CGEventGetIntegerValueField(event, K_CG_EVENT_SOURCE_UNIX_PROCESS_ID) };
    let state = unsafe { CGEventGetIntegerValueField(event, K_CG_EVENT_SOURCE_STATE_ID) };
    if let Ok(mut map) = INPUT_STATS.lock() {
        let s = map.entry((pid, state)).or_default();
        match event_type {
            5 | 6 | 7 | 27 => s.moves += 1,
            1 | 2 | 3 | 4 | 25 | 26 => s.clicks += 1,
            22 => s.scrolls += 1,
            10 => {
                s.keys += 1;
                let mut len: c_ulong = 0;
                let mut buf = [0u16; 8];
                unsafe {
                    CGEventKeyboardGetUnicodeString(event, 8, &mut len, buf.as_mut_ptr());
                }
                if len == 0 {
                    s.keys_without_unicode += 1;
                }
            }
            _ => {}
        }
    }
    // Listen-only tap: the event always continues untouched.
    event
}

fn print_input_table(elapsed: u64, total: u64) {
    let snapshot = INPUT_STATS.lock().map(|m| m.clone()).unwrap_or_default();
    println!();
    println!("—— 第 {elapsed}s / {total}s ——");
    if snapshot.is_empty() {
        println!("  (还没有收到任何键鼠事件，请用远程工具移动鼠标、点击、打字)");
        return;
    }
    for ((pid, state), s) in snapshot {
        let who = if pid == 0 {
            "pid=0  【硬件/物理键鼠特征】".to_string()
        } else {
            format!("pid={pid}  {}", process_path(pid))
        };
        println!(
            "  {who}\n      来源状态={state}  移动={}  点击={}  滚动={}  按键={} (其中无字符={})",
            s.moves, s.clicks, s.scrolls, s.keys, s.keys_without_unicode
        );
    }
}

/// Listen-only input source probe. Never blocks, delays, or modifies any event.
pub fn run_input_probe(secs: u64) -> Result<(), String> {
    println!("[Veil 诊断 1/3] 输入来源探测（只观察，不拦截任何键鼠）");
    println!("  持续 {secs}s。请在这段时间里用远程工具：移动鼠标、点几下、在任意地方打几个字。");
    print_process_chain();

    let preflight = unsafe { CGPreflightListenEventAccess() };
    println!(
        "  输入监控权限预检：{}",
        if preflight {
            "已生效"
        } else {
            "未生效（已请求授权；授权后必须完全退出并重开上面链条里的 App）"
        }
    );
    if !preflight {
        unsafe { CGRequestListenEventAccess() };
    }
    let mask: u64 = [1u32, 2, 3, 4, 5, 6, 7, 10, 22, 25, 26, 27]
        .iter()
        .fold(0u64, |m, t| m | (1u64 << t));
    let port = unsafe {
        CGEventTapCreate(
            K_CG_ANNOTATED_SESSION_EVENT_TAP,
            K_CG_HEAD_INSERT_EVENT_TAP,
            K_CG_EVENT_TAP_OPTION_LISTEN_ONLY,
            mask,
            input_tap_callback,
            null_mut(),
        )
    };
    if port.is_null() {
        return Err(
            "无法创建键鼠监听：缺少『输入监控』权限。\n  请到 系统设置 → 隐私与安全性 → 输入监控，打开你运行这条命令的 App（通常是『终端』），\n  然后完全退出并重新打开终端，再运行一次本命令。".into(),
        );
    }
    TAP_PORT.store(port, Ordering::SeqCst);
    TOTAL_CALLBACKS.store(0, Ordering::SeqCst);
    if let Ok(mut m) = INPUT_STATS.lock() {
        m.clear();
    }
    unsafe {
        let src = CFMachPortCreateRunLoopSource(null_mut(), port, 0);
        CFRunLoopAddSource(CFRunLoopGetCurrent(), src, kCFRunLoopCommonModes);
        CGEventTapEnable(port, true);
        let start = Instant::now();
        let total = Duration::from_secs(secs.max(5));
        while start.elapsed() < total {
            CFRunLoopRunInMode(kCFRunLoopDefaultMode, 3.0, 0);
            print_input_table(start.elapsed().as_secs().min(secs), secs);
        }
        CGEventTapEnable(port, false);
        TAP_PORT.store(null_mut(), Ordering::SeqCst);
        if !src.is_null() {
            CFRelease(src);
        }
        CFRelease(port);
    }

    let snapshot = INPUT_STATS.lock().map(|m| m.clone()).unwrap_or_default();
    println!();
    println!("========== 结论 ==========");
    println!(
        "  监听回调总次数={}  结束时权限状态={}",
        TOTAL_CALLBACKS.load(Ordering::SeqCst),
        if unsafe { CGPreflightListenEventAccess() } {
            "已生效"
        } else {
            "未生效"
        }
    );
    let injected: Vec<_> = snapshot.keys().filter(|(pid, _)| *pid != 0).collect();
    let hardware_like = snapshot.keys().any(|(pid, _)| *pid == 0);
    if snapshot.is_empty() {
        println!(
            "  没有收到任何事件。请把本次完整输出（包括开头的『运行链条』和『权限预检』）发给我。"
        );
    } else if !injected.is_empty() {
        println!("  [可区分] 远程工具的键鼠事件带有自己的进程号（见上方 pid≠0 的条目），");
        println!("          与物理键鼠(pid=0)可以可靠区分。");
        if hardware_like {
            println!("  注意：同时也出现了 pid=0 的事件。如果此时电脑前没人碰键鼠，");
            println!("        说明该远程工具有一部分事件伪装成硬件事件，请把完整输出发给我。");
        }
    } else {
        println!("  [不可区分] 所有事件都是 pid=0（与物理键鼠特征相同）。");
        println!("          该远程工具很可能通过虚拟键鼠驱动注入，无法与物理键鼠区分。");
    }
    println!("  请把上面的完整输出（含『结论』）复制发给我，并告诉我用的是哪个远程工具。");
    Ok(())
}

// ---------------------------------------------------------------------------------------------
// 2. Virtual display probe
// ---------------------------------------------------------------------------------------------

struct VirtualDisplay {
    display: *mut AnyObject,
    id: u32,
}

impl Drop for VirtualDisplay {
    fn drop(&mut self) {
        if !self.display.is_null() {
            unsafe {
                let _: () = msg_send![self.display, release];
            }
        }
    }
}

fn create_virtual_display(
    logical_w: u32,
    logical_h: u32,
    hidpi: bool,
) -> Result<VirtualDisplay, String> {
    let desc_cls = AnyClass::get(c"CGVirtualDisplayDescriptor")
        .ok_or("系统里找不到 CGVirtualDisplayDescriptor（该 macOS 版本不支持虚拟屏接口）")?;
    let disp_cls = AnyClass::get(c"CGVirtualDisplay").ok_or("系统里找不到 CGVirtualDisplay")?;
    let settings_cls = AnyClass::get(c"CGVirtualDisplaySettings")
        .ok_or("系统里找不到 CGVirtualDisplaySettings")?;
    let mode_cls =
        AnyClass::get(c"CGVirtualDisplayMode").ok_or("系统里找不到 CGVirtualDisplayMode")?;
    let array_cls = AnyClass::get(c"NSArray").ok_or("NSArray 不可用")?;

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

    autoreleasepool(|_| unsafe {
        let desc: *mut AnyObject = msg_send![desc_cls, new];
        if desc.is_null() {
            return Err("创建 CGVirtualDisplayDescriptor 失败".to_string());
        }
        let queue = dispatch_get_global_queue(0, 0) as *mut AnyObject;
        let has_dispatch_setter: Bool =
            msg_send![desc, respondsToSelector: sel!(setDispatchQueue:)];
        let has_queue_setter: Bool = msg_send![desc, respondsToSelector: sel!(setQueue:)];
        if has_dispatch_setter.as_bool() {
            let _: () = msg_send![desc, setDispatchQueue: queue];
        } else if has_queue_setter.as_bool() {
            let _: () = msg_send![desc, setQueue: queue];
        }
        let _: () = msg_send![desc, setName: ns_string(c"Veil Diagnostic Display")];
        let _: () = msg_send![desc, setMaxPixelsWide: max_px_w];
        let _: () = msg_send![desc, setMaxPixelsHigh: max_px_h];
        let _: () = msg_send![desc, setSizeInMillimeters: CGSize { width: 597.0, height: 336.0 }];
        let _: () = msg_send![desc, setProductID: 0x5645u32];
        let _: () = msg_send![desc, setVendorID: 0x5649u32];
        let serial_num = (logical_w << 16) ^ logical_h ^ 0x5606;
        let _: () = msg_send![desc, setSerialNum: serial_num];

        let alloc: *mut AnyObject = msg_send![disp_cls, alloc];
        let display: *mut AnyObject = msg_send![alloc, initWithDescriptor: desc];
        let _: () = msg_send![desc, release];
        if display.is_null() {
            return Err("CGVirtualDisplay 初始化失败（系统拒绝创建虚拟屏）".to_string());
        }

        let settings: *mut AnyObject = msg_send![settings_cls, new];
        let _: () = msg_send![settings, setHiDPI: if hidpi { 1u32 } else { 0u32 }];
        let mode_alloc: *mut AnyObject = msg_send![mode_cls, alloc];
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
        let vd = VirtualDisplay { display, id };
        if !applied.as_bool() {
            return Err(format!("虚拟屏已创建(#{id})但应用分辨率失败"));
        }
        Ok(vd)
    })
}

fn make_display_main(virtual_id: u32, virtual_w: u32) -> Result<(), String> {
    let physical: Vec<DisplayInfo> = active_displays()
        .into_iter()
        .filter(|d| d.id != virtual_id)
        .collect();
    let min_x = physical
        .iter()
        .map(|d| d.bounds.origin.x)
        .fold(f64::INFINITY, f64::min);
    let min_x = if min_x.is_finite() { min_x } else { 0.0 };
    let shift = f64::from(virtual_w) - min_x;
    unsafe {
        let mut cfg: *mut c_void = null_mut();
        if CGBeginDisplayConfiguration(&mut cfg) != 0 || cfg.is_null() {
            return Err("CGBeginDisplayConfiguration 失败".into());
        }
        let mut rc = CGConfigureDisplayOrigin(cfg, virtual_id, 0, 0);
        for d in &physical {
            if rc != 0 {
                break;
            }
            rc = CGConfigureDisplayOrigin(
                cfg,
                d.id,
                (d.bounds.origin.x + shift).round() as i32,
                d.bounds.origin.y.round() as i32,
            );
        }
        if rc != 0 {
            CGCancelDisplayConfiguration(cfg);
            return Err(format!("CGConfigureDisplayOrigin 失败 (code {rc})"));
        }
        // App-only: macOS automatically restores the original arrangement when this process exits.
        let rc = CGCompleteDisplayConfiguration(cfg, K_CG_CONFIGURE_FOR_APP_ONLY);
        if rc != 0 {
            return Err(format!("CGCompleteDisplayConfiguration 失败 (code {rc})"));
        }
    }
    Ok(())
}

/// Temporary virtual display probe. Everything is reverted after `secs` or on Ctrl+C.
pub fn run_virtual_display_probe(secs: u64, make_main: bool, cover: bool) -> Result<(), String> {
    println!("[Veil 诊断 2/3] 虚拟屏探测（{secs}s 后自动恢复；随时 Ctrl+C 也会立即恢复）");
    print_displays("当前显示器：", None);
    let _app = init_app();

    let (target_w, target_h, hidpi) = primary_display_geometry();
    let vd = create_virtual_display(target_w, target_h, hidpi)?;
    println!(
        "  [OK] 已创建虚拟屏 #{} ({}x{}{})，等待系统识别...",
        vd.id,
        target_w,
        target_h,
        if hidpi { " HiDPI" } else { "" }
    );
    let appear_deadline = Instant::now() + Duration::from_secs(8);
    while Instant::now() < appear_deadline && !active_displays().iter().any(|d| d.id == vd.id) {
        pump(Duration::from_millis(250));
    }
    if !active_displays().iter().any(|d| d.id == vd.id) {
        return Err("虚拟屏已创建但 8 秒内未出现在系统显示器列表中".into());
    }
    println!("  [OK] 系统已识别虚拟屏");

    if make_main {
        match make_display_main(vd.id, target_w) {
            Ok(()) => println!("  [OK] 已把虚拟屏设为主屏（顶栏、Dock、新窗口会出现在虚拟屏）"),
            Err(e) => println!("  [!!] 设为主屏失败：{e}"),
        }
    }
    pump(Duration::from_secs(2));
    print_displays("调整后的显示器：", Some(vd.id));

    let covers = if cover {
        let c = create_cover_windows(
            NS_SCREEN_SAVER_WINDOW_LEVEL,
            (0.06, 0.09, 0.16),
            Some(vd.id),
        );
        pump(Duration::from_millis(500));
        println!("  [OK] 已在物理屏上放置深蓝色遮盖窗口（鼠标可穿透）：");
        report_cover_windows(&c);
        c
    } else {
        Vec::new()
    };

    println!();
    println!("  >>> 现在请在远程工具里观察：");
    println!("      1) 远程画面是否自动切到了虚拟屏（能看到顶栏、Dock、正常桌面）？");
    println!("      2) 如果没有，在远程工具的『切换屏幕/显示器』里能否找到并切到虚拟屏？");
    if cover {
        println!("      3) 切到物理屏时，是否整屏深蓝、顶栏和 Dock 都被盖住？");
    }
    let start = Instant::now();
    let total = Duration::from_secs(secs.max(10));
    let mut last_print = 0u64;
    while start.elapsed() < total {
        pump(Duration::from_millis(500));
        let left = total.saturating_sub(start.elapsed()).as_secs();
        if left / 10 != last_print / 10 || last_print == 0 {
            println!("  ...剩余 {left}s 自动恢复");
            last_print = left.max(1);
        }
    }

    close_cover_windows(covers);
    drop(vd);
    pump(Duration::from_secs(2));
    println!("  [OK] 已移除虚拟屏，显示器排列已恢复");
    print_displays("恢复后的显示器：", None);
    println!("  请告诉我：远程工具名称 + 上面 1)/2)/3) 各自的观察结果。");
    Ok(())
}

// ---------------------------------------------------------------------------------------------
// 3. Physical cover probe
// ---------------------------------------------------------------------------------------------

/// Temporary full-screen cover window probe (mouse-transparent, auto-closes after `secs`).
pub fn run_cover_probe(secs: u64) -> Result<(), String> {
    let half = Duration::from_secs(secs.max(6) / 2);
    println!(
        "[Veil 诊断 3/3] 遮盖测试（共 {}s 后自动消失，鼠标可穿透，不影响操作）",
        half.as_secs() * 2
    );
    let _app = init_app();

    println!("  阶段 A：红色窗口，层级 = 屏保层级 {NS_SCREEN_SAVER_WINDOW_LEVEL}");
    let red = create_cover_windows(NS_SCREEN_SAVER_WINDOW_LEVEL, (0.85, 0.12, 0.12), None);
    if red.is_empty() {
        return Err("无法创建遮盖窗口".into());
    }
    pump(Duration::from_millis(500));
    report_cover_windows(&red);
    println!("  >>> 请观察：红色是否盖满整屏？顶栏、Dock 是否还露在红色上面？");
    pump(half.saturating_sub(Duration::from_millis(500)));
    close_cover_windows(red);

    let shield = unsafe { CGShieldingWindowLevel() } as isize;
    println!("  阶段 B：蓝色窗口，层级 = 系统最高遮罩层级 {shield}");
    let blue = create_cover_windows(shield, (0.12, 0.30, 0.85), None);
    pump(Duration::from_millis(500));
    report_cover_windows(&blue);
    println!("  >>> 请观察：蓝色是否盖满整屏？顶栏、Dock 是否还露在蓝色上面？");
    pump(half.saturating_sub(Duration::from_millis(500)));
    close_cover_windows(blue);

    println!("  [OK] 遮盖窗口已全部关闭");
    println!("  请告诉我：红色阶段、蓝色阶段，顶栏和 Dock 各自是否被盖住（最好各截一张图）。");
    Ok(())
}
