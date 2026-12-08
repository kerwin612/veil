//! Native Ubuntu Linux implementation of `PlatformBackend` (X11 + Wayland).
//!
//! Capabilities:
//! - Automatic display session detection (`X11` vs `Wayland`).
//! - X11 (`x11rb`): XRandR multi-monitor enumeration, EWMH `_NET_WM_STATE` dynamic Z-order
//!   (`Topmost` / `Normal` / `Bottom` / `Lock` fullscreen + sticky + skip-taskbar),
//!   `_NET_WM_WINDOW_OPACITY`, XShape `SK::INPUT` true click-through panels,
//!   `_GTK_THEME_VARIANT` light/dark titlebar sync, live bounds & cursor queries,
//!   MIT-SCREEN-SAVER idle duration, and keyboard/pointer grab for Lock Screen.
//! - Wayland: honest capability reporting (`PlatformCapabilitiesDto`), clean fallback
//!   without pretending to violate Wayland's compositor security model, plus `wl-copy`
//!   clipboard support.
//! - Shared Ubuntu desktop integration: `systemd-inhibit` RAII Keep-Awake,
//!   `org.freedesktop.ScreenSaver.SimulateUserActivity` display wake,
//!   `~/.config/autostart/veil.desktop` login startup, `xdg-open`, and `loginctl lock-session`.

use crate::traits::{
    AppWindowTheme, InputGateGuard, MonitorRect, PhysicalKeyEvent, PlatformBackend, PlatformError,
    PlatformPermissionStatus, SurfaceWindowPolicy,
};
use raw_window_handle::RawWindowHandle;
use std::fs;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::sync::Arc;
use std::sync::Mutex;
use std::sync::atomic::{AtomicBool, Ordering};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};
use tokio::sync::mpsc;
use tracing::{debug, info, warn};
use veil_protocol::{LockMode, PanelZOrder, PlatformCapabilitiesDto, SurfaceKind};
use x11rb::connection::Connection;
use x11rb::protocol::Event;
use x11rb::protocol::randr::ConnectionExt as RandrExt;
use x11rb::protocol::screensaver::ConnectionExt as ScreenSaverExt;
use x11rb::protocol::shape::{self, ConnectionExt as ShapeExt};
use x11rb::protocol::xproto::{
    AtomEnum, ClientMessageEvent, ClipOrdering, ConfigureWindowAux, ConnectionExt as _, EventMask,
    GrabMode, PropMode, Rectangle, StackMode, Window,
};
use x11rb::rust_connection::RustConnection;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum LinuxSession {
    X11,
    Wayland,
}

fn detect_linux_session() -> LinuxSession {
    if let Ok(kind) = std::env::var("XDG_SESSION_TYPE") {
        if kind.eq_ignore_ascii_case("wayland") {
            return LinuxSession::Wayland;
        }
        if kind.eq_ignore_ascii_case("x11") {
            return LinuxSession::X11;
        }
    }
    if std::env::var_os("WAYLAND_DISPLAY").is_some() {
        LinuxSession::Wayland
    } else {
        LinuxSession::X11
    }
}

fn extract_x11_window(handle: RawWindowHandle) -> Option<Window> {
    match handle {
        RawWindowHandle::Xlib(h) => u32::try_from(h.window).ok(),
        RawWindowHandle::Xcb(h) => Some(h.window.get()),
        _ => None,
    }
}

fn intern_atom(conn: &RustConnection, name: &str) -> Option<u32> {
    conn.intern_atom(false, name.as_bytes())
        .ok()?
        .reply()
        .ok()
        .map(|r| r.atom)
}

fn send_wm_state(
    conn: &RustConnection,
    root: Window,
    win: Window,
    action: u32, // 0 = REMOVE, 1 = ADD, 2 = TOGGLE
    atom1: u32,
    atom2: u32,
) {
    let Some(net_wm_state) = intern_atom(conn, "_NET_WM_STATE") else {
        return;
    };
    let ev = ClientMessageEvent::new(32, win, net_wm_state, [action, atom1, atom2, 1, 0]);
    let _ = conn.send_event(
        false,
        root,
        EventMask::SUBSTRUCTURE_REDIRECT | EventMask::SUBSTRUCTURE_NOTIFY,
        ev,
    );
}

fn autostart_desktop_path() -> Option<PathBuf> {
    if let Some(xdg) = std::env::var_os("XDG_CONFIG_HOME") {
        return Some(PathBuf::from(xdg).join("autostart").join("veil.desktop"));
    }
    let home = std::env::var_os("HOME")?;
    Some(
        PathBuf::from(home)
            .join(".config")
            .join("autostart")
            .join("veil.desktop"),
    )
}

fn format_autostart_desktop(exe_path: &Path) -> String {
    let exe = exe_path.display();
    format!(
        "[Desktop Entry]\n\
         Type=Application\n\
         Name=Veil\n\
         Comment=Ghost Surface Runtime & AI Agent Telemetry Dashboard\n\
         Exec=\"{exe}\" daemon --minimized\n\
         Terminal=false\n\
         X-GNOME-Autostart-enabled=true\n"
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

pub struct LinuxBackend {
    session: LinuxSession,
    inhibit_child: Mutex<Option<Child>>,
}

impl Default for LinuxBackend {
    fn default() -> Self {
        Self::new()
    }
}

impl LinuxBackend {
    pub fn new() -> Self {
        Self {
            session: detect_linux_session(),
            inhibit_child: Mutex::new(None),
        }
    }

    fn stop_inhibit_locked(slot: &mut Option<Child>) {
        if let Some(mut child) = slot.take() {
            let _ = child.kill();
            let _ = child.wait();
        }
    }
}

impl Drop for LinuxBackend {
    fn drop(&mut self) {
        if let Ok(mut guard) = self.inhibit_child.lock() {
            Self::stop_inhibit_locked(&mut guard);
        }
    }
}

struct WaylandNoopInputGate;

impl InputGateGuard for WaylandNoopInputGate {
    fn is_active(&self) -> bool {
        true
    }
}

struct X11InputGate {
    active: Arc<AtomicBool>,
    thread: Option<JoinHandle<()>>,
}

impl InputGateGuard for X11InputGate {
    fn is_active(&self) -> bool {
        self.active.load(Ordering::Acquire)
    }
}

impl Drop for X11InputGate {
    fn drop(&mut self) {
        self.active.store(false, Ordering::Release);
        if let Some(handle) = self.thread.take() {
            let _ = handle.join();
        }
    }
}

fn translate_x11_keysym(keysym: u32) -> Option<PhysicalKeyEvent> {
    match keysym {
        0xFF0D | 0xFF8D => Some(PhysicalKeyEvent::Enter),
        0xFF08 => Some(PhysicalKeyEvent::Backspace),
        0xFF1B => Some(PhysicalKeyEvent::Clear),
        0x0020..=0x007E => char::from_u32(keysym).map(PhysicalKeyEvent::Char),
        _ => None,
    }
}

impl PlatformBackend for LinuxBackend {
    fn capabilities(&self) -> PlatformCapabilitiesDto {
        let is_x11 = self.session == LinuxSession::X11;
        let notes = if is_x11 {
            vec![
                "Ubuntu X11 native backend: EWMH Topmost/Bottom Z-order, XShape click-through panels, XRandR multi-monitor, and X11 keyboard grab soft lock.".into(),
                "X11 does not expose a native capture-exclusion flag like Windows WDA_EXCLUDEFROMCAPTURE or macOS NSWindow.sharingType.".into(),
            ]
        } else {
            vec![
                "Ubuntu Wayland session detected: Multi-Instance Panels, AI Agent telemetry, systemd-inhibit keep-awake, and D-Bus StatusNotifierItem tray are fully supported.".into(),
                "Wayland compositors intentionally disallow global input hijacking and capture exclusion; Lock Screen operates in Standard Soft Lock mode with `loginctl lock-session` hard-lock fallback.".into(),
            ]
        };

        PlatformCapabilitiesDto {
            platform: "linux".into(),
            keep_awake: true,
            ghost_capture_exclusion: false,
            ghost_input_passthrough: false,
            human_vs_agent_input_split: false,
            secure_desktop_detection: false,
            system_hard_lock_fallback: true,
            dual_process_watchdog: true,
            panel_surfaces: true,
            panel_bottom_layer: is_x11,
            notes,
        }
    }

    fn check_permissions(&self) -> PlatformPermissionStatus {
        PlatformPermissionStatus::default()
    }

    fn list_monitors(&self) -> Vec<MonitorRect> {
        if let Ok((conn, screen_num)) = RustConnection::connect(None) {
            let screen = &conn.setup().roots[screen_num];
            let root = screen.root;
            let primary_out = conn
                .randr_get_output_primary(root)
                .ok()
                .and_then(|c| c.reply().ok())
                .map(|r| r.output);
            if let Ok(cookie) = conn.randr_get_screen_resources_current(root)
                && let Ok(res) = cookie.reply()
            {
                let mut monitors = Vec::new();
                for (idx, &output) in res.outputs.iter().enumerate() {
                    let Ok(oi_cookie) = conn.randr_get_output_info(output, res.config_timestamp)
                    else {
                        continue;
                    };
                    let Ok(oi) = oi_cookie.reply() else {
                        continue;
                    };
                    if oi.crtc == 0 {
                        continue;
                    }
                    let Ok(ci_cookie) = conn.randr_get_crtc_info(oi.crtc, res.config_timestamp)
                    else {
                        continue;
                    };
                    let Ok(ci) = ci_cookie.reply() else {
                        continue;
                    };
                    if ci.width == 0 || ci.height == 0 {
                        continue;
                    }
                    let name = String::from_utf8_lossy(&oi.name).trim().to_string();
                    monitors.push(MonitorRect {
                        index: idx,
                        name: if name.is_empty() {
                            format!("DISPLAY-{}", idx + 1)
                        } else {
                            name
                        },
                        x: i32::from(ci.x),
                        y: i32::from(ci.y),
                        width: u32::from(ci.width),
                        height: u32::from(ci.height),
                        is_primary: primary_out.is_some_and(|p| p == output)
                            || (primary_out.is_none() && monitors.is_empty()),
                        scale_factor: 1.0,
                    });
                }
                if !monitors.is_empty() {
                    if !monitors.iter().any(|m| m.is_primary) {
                        monitors[0].is_primary = true;
                    }
                    monitors.sort_by_key(|m| (!m.is_primary, m.index));
                    for (i, m) in monitors.iter_mut().enumerate() {
                        m.index = i;
                    }
                    return monitors;
                }
            }
        }

        vec![MonitorRect {
            index: 0,
            name: "PRIMARY".into(),
            x: 0,
            y: 0,
            width: 1920,
            height: 1080,
            is_primary: true,
            scale_factor: 1.0,
        }]
    }

    fn set_keep_awake(&self, enabled: bool, keep_display_on: bool) -> Result<(), PlatformError> {
        let mut guard = self.inhibit_child.lock().expect("inhibit lock");
        Self::stop_inhibit_locked(&mut guard);
        if !enabled {
            return Ok(());
        }

        let what = if keep_display_on {
            "idle:sleep"
        } else {
            "sleep"
        };
        match Command::new("systemd-inhibit")
            .arg(format!("--what={what}"))
            .arg("--who=Veil")
            .arg("--why=Keep AI agents and Veil surfaces active")
            .arg("--mode=block")
            .arg("sleep")
            .arg("infinity")
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn()
        {
            Ok(child) => {
                *guard = Some(child);
                debug!(what, "Ubuntu systemd-inhibit keep-awake active");
                Ok(())
            }
            Err(err) => {
                warn!(%err, "systemd-inhibit unavailable; keep-awake is a no-op");
                Ok(())
            }
        }
    }

    fn wake_display(&self) -> Result<(), PlatformError> {
        let _ = Command::new("gdbus")
            .args([
                "call",
                "--session",
                "--dest",
                "org.freedesktop.ScreenSaver",
                "--object-path",
                "/org/freedesktop/ScreenSaver",
                "--method",
                "org.freedesktop.ScreenSaver.SimulateUserActivity",
            ])
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn();
        if self.session == LinuxSession::X11 {
            let _ = Command::new("xset")
                .args(["s", "reset"])
                .stdin(Stdio::null())
                .stdout(Stdio::null())
                .stderr(Stdio::null())
                .spawn();
        }
        Ok(())
    }

    fn configure_surface_window(
        &self,
        handle: RawWindowHandle,
        policy: SurfaceWindowPolicy,
    ) -> Result<(), PlatformError> {
        let Some(win) = extract_x11_window(handle) else {
            // Wayland window placement/level is handled by Iced/winit directly.
            return Ok(());
        };
        let Ok((conn, screen_num)) = RustConnection::connect(None) else {
            return Ok(());
        };
        let root = conn.setup().roots[screen_num].root;

        if let Some(a_sticky) = intern_atom(&conn, "_NET_WM_STATE_STICKY") {
            send_wm_state(&conn, root, win, 1, a_sticky, 0);
        }
        if let Some(a_skip_tb) = intern_atom(&conn, "_NET_WM_STATE_SKIP_TASKBAR")
            && let Some(a_skip_pg) = intern_atom(&conn, "_NET_WM_STATE_SKIP_PAGER")
        {
            send_wm_state(&conn, root, win, 1, a_skip_tb, a_skip_pg);
        }
        if policy.surface == SurfaceKind::Lock
            && let Some(a_fs) = intern_atom(&conn, "_NET_WM_STATE_FULLSCREEN")
        {
            send_wm_state(&conn, root, win, 1, a_fs, 0);
        }

        // Apply Z-order via EWMH _NET_WM_STATE_ABOVE / _NET_WM_STATE_BELOW
        if let (Some(a_above), Some(a_below)) = (
            intern_atom(&conn, "_NET_WM_STATE_ABOVE"),
            intern_atom(&conn, "_NET_WM_STATE_BELOW"),
        ) {
            match (policy.surface, policy.z_order, policy.editable) {
                (SurfaceKind::Lock, _, _) | (SurfaceKind::Panel, PanelZOrder::Topmost, _) => {
                    send_wm_state(&conn, root, win, 0, a_below, 0);
                    send_wm_state(&conn, root, win, 1, a_above, 0);
                }
                (SurfaceKind::Panel, PanelZOrder::Bottom, false) => {
                    send_wm_state(&conn, root, win, 0, a_above, 0);
                    send_wm_state(&conn, root, win, 1, a_below, 0);
                }
                _ => {
                    send_wm_state(&conn, root, win, 0, a_above, a_below);
                }
            }
        }

        // Apply window opacity via _NET_WM_WINDOW_OPACITY
        if let Some(a_opacity) = intern_atom(&conn, "_NET_WM_WINDOW_OPACITY") {
            let alpha_u32 = (f64::from(policy.opacity.clamp(0.35, 1.0)) * f64::from(u32::MAX))
                .round()
                .clamp(0.0, f64::from(u32::MAX)) as u32;
            let _ = conn.change_property(
                PropMode::REPLACE,
                win,
                a_opacity,
                AtomEnum::CARDINAL,
                32,
                1,
                &alpha_u32.to_ne_bytes(),
            );
        }

        // Apply true click-through via XShape input region on X11
        if policy.click_through && !policy.editable {
            let _ = conn.shape_rectangles(
                shape::SO::SET,
                shape::SK::INPUT,
                ClipOrdering::UNSORTED,
                win,
                0,
                0,
                &[],
            );
        } else if let Ok(geom_cookie) = conn.get_geometry(win)
            && let Ok(geom) = geom_cookie.reply()
        {
            let full = Rectangle {
                x: 0,
                y: 0,
                width: geom.width,
                height: geom.height,
            };
            let _ = conn.shape_rectangles(
                shape::SO::SET,
                shape::SK::INPUT,
                ClipOrdering::UNSORTED,
                win,
                0,
                0,
                &[full],
            );
        }

        let _ = conn.flush();
        info!(?policy, "configured Ubuntu X11 surface window");
        Ok(())
    }

    fn style_app_window(
        &self,
        handle: RawWindowHandle,
        theme: AppWindowTheme,
    ) -> Result<(), PlatformError> {
        let Some(win) = extract_x11_window(handle) else {
            return Ok(());
        };
        let Ok((conn, _)) = RustConnection::connect(None) else {
            return Ok(());
        };
        if let (Some(a_variant), Some(a_utf8)) = (
            intern_atom(&conn, "_GTK_THEME_VARIANT"),
            intern_atom(&conn, "UTF8_STRING"),
        ) {
            let val = if theme.is_light { "light" } else { "dark" };
            let _ = conn.change_property(
                PropMode::REPLACE,
                win,
                a_variant,
                a_utf8,
                8,
                val.len() as u32,
                val.as_bytes(),
            );
            let _ = conn.flush();
        }
        Ok(())
    }

    fn configure_unlock_window(
        &self,
        handle: RawWindowHandle,
        above_lock: bool,
    ) -> Result<(), PlatformError> {
        if !above_lock || self.session != LinuxSession::X11 {
            return Ok(());
        }
        let Some(win) = extract_x11_window(handle) else {
            return Ok(());
        };
        let Ok((conn, screen_num)) = RustConnection::connect(None) else {
            return Ok(());
        };
        let root = conn.setup().roots[screen_num].root;
        if let Some(a_above) = intern_atom(&conn, "_NET_WM_STATE_ABOVE") {
            send_wm_state(&conn, root, win, 1, a_above, 0);
        }
        if let Some(a_sticky) = intern_atom(&conn, "_NET_WM_STATE_STICKY") {
            send_wm_state(&conn, root, win, 1, a_sticky, 0);
        }
        if let Some(a_skip_tb) = intern_atom(&conn, "_NET_WM_STATE_SKIP_TASKBAR") {
            send_wm_state(&conn, root, win, 1, a_skip_tb, 0);
        }
        let _ = conn.configure_window(win, &ConfigureWindowAux::new().stack_mode(StackMode::ABOVE));
        let _ = conn.flush();
        Ok(())
    }

    fn get_window_bounds(&self, handle: RawWindowHandle) -> Option<(i32, i32, u32, u32)> {
        let win = extract_x11_window(handle)?;
        let (conn, screen_num) = RustConnection::connect(None).ok()?;
        let root = conn.setup().roots[screen_num].root;
        let geom = conn.get_geometry(win).ok()?.reply().ok()?;
        let coords = conn
            .translate_coordinates(win, root, 0, 0)
            .ok()?
            .reply()
            .ok()?;
        Some((
            i32::from(coords.dst_x),
            i32::from(coords.dst_y),
            u32::from(geom.width).max(1),
            u32::from(geom.height).max(1),
        ))
    }

    fn get_cursor_state(&self) -> Option<(i32, i32, bool)> {
        if self.session != LinuxSession::X11 {
            return None;
        }
        let (conn, screen_num) = RustConnection::connect(None).ok()?;
        let root = conn.setup().roots[screen_num].root;
        let reply = conn.query_pointer(root).ok()?.reply().ok()?;
        let pressed = u16::from(reply.mask) & 0x0100 != 0; // Button1Mask
        Some((i32::from(reply.root_x), i32::from(reply.root_y), pressed))
    }

    fn set_launch_at_startup(&self, enabled: bool, exe_path: &Path) -> Result<(), PlatformError> {
        let Some(desktop_path) = autostart_desktop_path() else {
            return Err(PlatformError::Unsupported("HOME / XDG_CONFIG_HOME not set"));
        };
        if enabled {
            if let Some(parent) = desktop_path.parent() {
                let _ = fs::create_dir_all(parent);
            }
            let content = format_autostart_desktop(exe_path);
            fs::write(&desktop_path, content).map_err(|_| PlatformError::OsError {
                api: "write_autostart_desktop",
                code: 1,
            })?;
        } else if desktop_path.exists() {
            let _ = fs::remove_file(&desktop_path);
        }
        Ok(())
    }

    fn query_launch_at_startup(&self) -> Result<Option<String>, PlatformError> {
        let Some(desktop_path) = autostart_desktop_path() else {
            return Ok(None);
        };
        if desktop_path.exists() {
            Ok(Some(desktop_path.display().to_string()))
        } else {
            Ok(None)
        }
    }

    fn open_directory(&self, path: &Path) -> Result<(), PlatformError> {
        let _ = Command::new("xdg-open").arg(path).spawn();
        Ok(())
    }

    fn copy_image_to_clipboard(
        &self,
        rgba: &[u8],
        width: u32,
        height: u32,
    ) -> Result<(), PlatformError> {
        let png_bytes = encode_rgba_png(rgba, width, height)?;
        let (prog, args): (&str, &[&str]) = if self.session == LinuxSession::Wayland {
            ("wl-copy", &["--type", "image/png"])
        } else {
            ("xclip", &["-selection", "clipboard", "-t", "image/png"])
        };
        let mut child = Command::new(prog)
            .args(args)
            .stdin(Stdio::piped())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn()
            .map_err(|_| {
                PlatformError::Unsupported("clipboard utility (wl-copy / xclip) not found")
            })?;
        if let Some(mut stdin) = child.stdin.take() {
            let _ = stdin.write_all(&png_bytes);
        }
        let _ = child.wait();
        Ok(())
    }

    fn reassert_panel_z_order(
        &self,
        handle: RawWindowHandle,
        z_order: PanelZOrder,
    ) -> Result<(), PlatformError> {
        let Some(win) = extract_x11_window(handle) else {
            return Ok(());
        };
        let Ok((conn, screen_num)) = RustConnection::connect(None) else {
            return Ok(());
        };
        let root = conn.setup().roots[screen_num].root;
        if let (Some(a_above), Some(a_below)) = (
            intern_atom(&conn, "_NET_WM_STATE_ABOVE"),
            intern_atom(&conn, "_NET_WM_STATE_BELOW"),
        ) {
            match z_order {
                PanelZOrder::Topmost => {
                    send_wm_state(&conn, root, win, 0, a_below, 0);
                    send_wm_state(&conn, root, win, 1, a_above, 0);
                }
                PanelZOrder::Bottom => {
                    send_wm_state(&conn, root, win, 0, a_above, 0);
                    send_wm_state(&conn, root, win, 1, a_below, 0);
                }
                PanelZOrder::Normal => {
                    send_wm_state(&conn, root, win, 0, a_above, a_below);
                }
            }
            let _ = conn.flush();
        }
        Ok(())
    }

    fn start_input_gate(
        &self,
        _mode: LockMode,
        tx: mpsc::UnboundedSender<PhysicalKeyEvent>,
    ) -> Result<Box<dyn InputGateGuard>, PlatformError> {
        if self.session != LinuxSession::X11 {
            // Wayland does not permit global input grabs; Lock Screen captures keyboard via Iced focus.
            return Ok(Box::new(WaylandNoopInputGate));
        }

        let Ok((conn, screen_num)) = RustConnection::connect(None) else {
            return Ok(Box::new(WaylandNoopInputGate));
        };
        let root = conn.setup().roots[screen_num].root;
        let min_kc = conn.setup().min_keycode;
        let max_kc = conn.setup().max_keycode;
        let count = max_kc.saturating_sub(min_kc).saturating_add(1);
        let mapping = conn
            .get_keyboard_mapping(min_kc, count)
            .ok()
            .and_then(|c| c.reply().ok());

        let _ = conn.grab_keyboard(
            true,
            root,
            x11rb::CURRENT_TIME,
            GrabMode::ASYNC,
            GrabMode::ASYNC,
        );
        let _ = conn.flush();

        let active = Arc::new(AtomicBool::new(true));
        let active_bg = Arc::clone(&active);
        let thread = thread::Builder::new()
            .name("veil-x11-input-gate".into())
            .spawn(move || {
                let mut last_activity = Instant::now();
                while active_bg.load(Ordering::Acquire) {
                    match conn.poll_for_event() {
                        Ok(Some(Event::KeyPress(ev))) => {
                            if last_activity.elapsed() >= Duration::from_millis(250) {
                                last_activity = Instant::now();
                                let _ = tx.send(PhysicalKeyEvent::PhysicalActivity);
                            }
                            if let Some(ref map) = mapping {
                                let per = usize::from(map.keysyms_per_keycode);
                                let idx = usize::from(ev.detail.saturating_sub(min_kc));
                                if per > 0 {
                                    let shift = u16::from(ev.state) & 0x0001 != 0;
                                    let col = if shift && per > 1 { 1 } else { 0 };
                                    if let Some(&sym) = map.keysyms.get(idx * per + col)
                                        && let Some(pkt) = translate_x11_keysym(sym)
                                    {
                                        let _ = tx.send(pkt);
                                    }
                                }
                            }
                        }
                        Ok(Some(_)) => {}
                        Ok(None) => thread::sleep(Duration::from_millis(12)),
                        Err(_) => break,
                    }
                }
                let _ = conn.ungrab_keyboard(x11rb::CURRENT_TIME);
                let _ = conn.flush();
            })
            .map_err(|e| PlatformError::HookInitFailed(e.to_string()))?;

        Ok(Box::new(X11InputGate {
            active,
            thread: Some(thread),
        }))
    }

    fn is_secure_desktop_active(&self) -> bool {
        false
    }

    fn idle_duration_secs(&self) -> u64 {
        if self.session != LinuxSession::X11 {
            return 0;
        }
        let Ok((conn, screen_num)) = RustConnection::connect(None) else {
            return 0;
        };
        let root = conn.setup().roots[screen_num].root;
        conn.screensaver_query_info(root)
            .ok()
            .and_then(|c| c.reply().ok())
            .map(|r| u64::from(r.ms_since_user_input) / 1000)
            .unwrap_or(0)
    }

    fn trigger_system_hard_lock(&self) -> Result<(), PlatformError> {
        let status = Command::new("loginctl").arg("lock-session").status();
        match status {
            Ok(s) if s.success() => Ok(()),
            _ => {
                let fb = Command::new("xdg-screensaver").arg("lock").status();
                match fb {
                    Ok(s) if s.success() => Ok(()),
                    Ok(s) => Err(PlatformError::OsError {
                        api: "loginctl/xdg-screensaver",
                        code: s.code().unwrap_or(1) as u32,
                    }),
                    Err(_) => Err(PlatformError::Unsupported("loginctl lock-session")),
                }
            }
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
    fn autostart_desktop_entry_contains_exec_and_minimized() {
        let entry = format_autostart_desktop(Path::new("/home/user/.local/bin/veil"));
        assert!(entry.contains("[Desktop Entry]"));
        assert!(entry.contains("Exec=\"/home/user/.local/bin/veil\" daemon --minimized"));
        assert!(entry.contains("X-GNOME-Autostart-enabled=true"));
    }

    #[test]
    fn x11_keysym_translation_handles_ascii_and_control() {
        assert_eq!(translate_x11_keysym(0xFF0D), Some(PhysicalKeyEvent::Enter));
        assert_eq!(
            translate_x11_keysym(0xFF08),
            Some(PhysicalKeyEvent::Backspace)
        );
        assert_eq!(translate_x11_keysym(0xFF1B), Some(PhysicalKeyEvent::Clear));
        assert_eq!(
            translate_x11_keysym(b'a' as u32),
            Some(PhysicalKeyEvent::Char('a'))
        );
    }
}
