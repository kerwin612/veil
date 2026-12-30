//! Cross-platform traits and types for Veil OS integration.

use raw_window_handle::RawWindowHandle;
use std::path::Path;
use thiserror::Error;
use tokio::sync::mpsc;
use veil_protocol::{LockMode, PanelZOrder, PlatformCapabilitiesDto, SurfaceKind};

#[derive(Debug, Error)]
pub enum PlatformError {
    #[error("unsupported platform operation: {0}")]
    Unsupported(&'static str),
    #[error("invalid window handle for current OS")]
    InvalidWindowHandle,
    #[error("OS API call `{api}` failed (code {code})")]
    OsError { api: &'static str, code: u32 },
    #[error("input hook failed to initialize: {0}")]
    HookInitFailed(String),
}

/// Physical monitor geometry in virtual desktop coordinates.
#[derive(Debug, Clone, PartialEq)]
pub struct MonitorRect {
    pub index: usize,
    pub name: String,
    pub x: i32,
    pub y: i32,
    pub width: u32,
    pub height: u32,
    pub is_primary: bool,
    pub scale_factor: f32,
}

/// Physical input events intercepted while locked (never leaked to underlying windows).
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PhysicalKeyEvent {
    Char(char),
    Backspace,
    Enter,
    Clear,
    BlockedShortcut(String),
    /// Non-error HUD status hint (e.g. CapsLock/NumLock state, Tab prompt confirmation, UIPI click-to-focus prompt).
    InputHint(String),
    /// Throttled physical mouse movement or modifier tap (wakes Soft Blackout without altering password buffer).
    PhysicalActivity,
}

/// RAII guard for an active OS-level input interception hook.
/// Dropping the guard cleanly uninstalls hooks and joins the hook thread.
pub trait InputGateGuard: Send + Sync {
    fn is_active(&self) -> bool;

    /// Passive, zero-churn liveness check invoked on the daemon's existing 1 Hz tick while
    /// locked. Implementations running on LIFO hook chains (Windows) may detect input
    /// starvation without background polling and trigger a single demand-driven re-hook only
    /// when OS input bypassed Veil's hooks.
    fn ensure_healthy(&self) {}
}

/// RAII guard for a temporary OS virtual display created during Ghost Lock (macOS).
/// Dropping it tears down the virtual display and restores the original physical arrangement.
pub trait VirtualDisplayGuard: Send {}

/// Result of `PlatformBackend::prepare_ghost_display`.
#[derive(Default)]
pub struct GhostDisplayIsolation {
    /// RAII guard keeping the virtual display alive until unlock.
    pub guard: Option<Box<dyn VirtualDisplayGuard>>,
    /// Display names (matching `MonitorRect::name`) that must NOT be covered by Lock windows.
    pub excluded_monitor_names: Vec<String>,
}

/// Declarative window configuration policy for `Lock` or unlocked `Panel` surfaces.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct SurfaceWindowPolicy {
    pub surface: SurfaceKind,
    pub lock_mode: LockMode,
    /// Dynamic OS Z-order layer (`Topmost`, `Normal`, `Bottom`). Always `Topmost` for `Lock`.
    pub z_order: PanelZOrder,
    pub capture_excluded: bool,
    pub click_through: bool,
    /// Translucent window opacity in `[0.35, 1.0]` applied via OS layered alpha.
    pub opacity: f32,
    /// When true (Edit Mode), disables click-through and enables native edge/corner resizing.
    pub editable: bool,
}

impl SurfaceWindowPolicy {
    pub fn lock(mode: LockMode) -> Self {
        Self {
            surface: SurfaceKind::Lock,
            lock_mode: mode,
            z_order: PanelZOrder::Topmost,
            capture_excluded: mode == LockMode::Ghost,
            click_through: mode == LockMode::Ghost,
            opacity: 1.0,
            editable: false,
        }
    }

    /// Unified unlocked Panel policy supporting dynamic `Topmost` / `Normal` / `Bottom` Z-order.
    pub fn panel(z_order: PanelZOrder, capture_excluded: bool, click_through: bool) -> Self {
        Self {
            surface: SurfaceKind::Panel,
            lock_mode: LockMode::Ghost,
            z_order,
            capture_excluded,
            click_through,
            opacity: 0.94,
            editable: false,
        }
    }

    pub fn with_z_order(mut self, z_order: PanelZOrder) -> Self {
        if self.surface == SurfaceKind::Panel {
            self.z_order = z_order;
        }
        self
    }

    pub fn with_opacity(mut self, opacity: f32) -> Self {
        self.opacity = opacity.clamp(0.35, 1.0);
        self
    }

    pub fn with_editable(mut self, editable: bool) -> Self {
        self.editable = editable;
        self
    }
}

/// Theme hints for native OS decorated windows (Control Center, Preview, Remote Unlock).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct AppWindowTheme {
    pub is_light: bool,
    /// RGB caption bar color `(r, g, b)`.
    pub caption_rgb: (u8, u8, u8),
    /// RGB titlebar text color `(r, g, b)`.
    pub text_rgb: (u8, u8, u8),
}

impl Default for AppWindowTheme {
    fn default() -> Self {
        Self {
            is_light: false,
            caption_rgb: (0x0C, 0x10, 0x1B),
            text_rgb: (0xE6, 0xED, 0xF7),
        }
    }
}

/// Targeted OS permission request category (primarily macOS Privacy & Security).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PermissionKind {
    /// Prompt for any missing permission(s) and open the first missing Settings pane.
    AllMissing,
    /// Prompt for Accessibility (`AXIsProcessTrustedWithOptions`) and open Accessibility settings.
    Accessibility,
    /// Prompt for Input Monitoring (`CGRequestListenEventAccess`) and open Input Monitoring settings.
    InputMonitoring,
}

/// Current OS desktop session transport for the running user session.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum DesktopSessionKind {
    /// Attached directly to physical local console monitor(s).
    /// Third-party remote desktop tools (Sunlogin, UU Remote, ToDesk, Parsec, RustDesk) also run
    /// inside this state while `WDA_EXCLUDEFROMCAPTURE` hides the Veil overlay from their capture APIs.
    #[default]
    Console,
    /// Attached to an OS-native remote display session (Windows RDP / ICA), where the OS natively
    /// locks the physical console monitor (`LogonUI`) and mounts the remote display as DWM's primary output.
    RemoteDesktop,
    /// Detached / disconnected session with no active display client (e.g. after closing `mstsc`;
    /// the physical console remains locked at `LogonUI`).
    Disconnected,
}

impl DesktopSessionKind {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Console => "console",
            Self::RemoteDesktop => "rdp",
            Self::Disconnected => "disconnected",
        }
    }
}

/// Guard handle for an active OS desktop session notification listener (e.g. Windows WTS).
/// Dropping this handle cleanly unregisters and stops the listener thread.
pub trait SessionMonitorGuard: Send + Sync {}

/// Live OS-level security permission check (primarily macOS Accessibility & Input Monitoring).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PlatformPermissionStatus {
    /// Whether all required OS permissions for Lock Screen & input gating are granted.
    pub all_granted: bool,
    /// Accessibility permission (macOS `AXIsProcessTrusted`; always `true` on Windows/Linux).
    pub accessibility_granted: bool,
    /// Input Monitoring / Listen Event permission (macOS `CGPreflightListenEventAccess`; always `true` on Windows/Linux).
    pub input_monitoring_granted: bool,
    /// Human-readable guidance shown in Control Center when a permission is missing.
    pub guidance: Option<String>,
}

impl Default for PlatformPermissionStatus {
    fn default() -> Self {
        Self {
            all_granted: true,
            accessibility_granted: true,
            input_monitoring_granted: true,
            guidance: None,
        }
    }
}

/// Smallest panel footprint, kept from the historical clamp.
const MIN_PANEL_WIDTH: u32 = 220;
const MIN_PANEL_HEIGHT: u32 = 140;

/// Clamp a saved `(x, y, width, height)` rectangle so it remains reachable on at least one
/// currently connected monitor (prevents losing HUD/Desktop after unplugging a secondary display).
///
/// Sizes are bounded by the host monitor rather than a hardcoded constant: a panel may cover a
/// display edge to edge (as `PanelSpec::normalized()` already allows up to 2400x1600), but it
/// never spills past the monitor it is opened on.
pub fn clamp_bounds_to_monitors(
    x: i32,
    y: i32,
    w: u32,
    h: u32,
    monitors: &[MonitorRect],
) -> (i32, i32, u32, u32) {
    let w = w.max(MIN_PANEL_WIDTH);
    let h = h.max(MIN_PANEL_HEIGHT);
    if monitors.is_empty() {
        return (x.max(0), y.max(0), w, h);
    }

    // Check if the window center lies inside any connected monitor.
    let cx = x + (w as i32) / 2;
    let cy = y + (h as i32) / 2;
    for m in monitors {
        if cx >= m.x && cx < m.x + m.width as i32 && cy >= m.y && cy < m.y + m.height as i32 {
            let (w, h) = fit_to_monitor(w, h, m);
            let clamped_x = x.clamp(m.x, m.x + (m.width as i32 - w as i32).max(0));
            let clamped_y = y.clamp(m.y, m.y + (m.height as i32 - h as i32).max(0));
            return (clamped_x, clamped_y, w, h);
        }
    }

    // Otherwise snap safely onto the primary monitor.
    let primary = monitors
        .iter()
        .find(|m| m.is_primary)
        .unwrap_or(&monitors[0]);
    let (w, h) = fit_to_monitor(w, h, primary);
    let px = primary.x + (primary.width as i32 - w as i32 - 24).max(0);
    let py = primary.y + 24.min((primary.height as i32 - h as i32).max(0));
    (px, py, w, h)
}

/// Cap a panel footprint to its host monitor while keeping the historical minimums.
fn fit_to_monitor(w: u32, h: u32, m: &MonitorRect) -> (u32, u32) {
    (
        w.min(m.width.max(MIN_PANEL_WIDTH)),
        h.min(m.height.max(MIN_PANEL_HEIGHT)),
    )
}

/// Unified OS abstraction implemented per platform (Windows first, macOS & Linux extensible).
pub trait PlatformBackend: Send + Sync {
    /// Report honest runtime capabilities for the current OS / desktop environment.
    fn capabilities(&self) -> PlatformCapabilitiesDto;

    /// Return live OS permission state (e.g. macOS Accessibility / Input Monitoring).
    fn check_permissions(&self) -> PlatformPermissionStatus {
        PlatformPermissionStatus::default()
    }

    /// Open OS privacy/permission settings directly to the relevant pane (e.g. macOS System Settings).
    fn open_permission_settings(&self) -> Result<(), PlatformError> {
        Err(PlatformError::Unsupported("open_permission_settings"))
    }

    /// Trigger the OS-native permission prompt (e.g. macOS Accessibility / Input Monitoring dialogs)
    /// and navigate directly to the corresponding privacy pane.
    fn request_permission(&self, _kind: PermissionKind) -> Result<(), PlatformError> {
        self.open_permission_settings()
    }

    /// Clear stale cached OS privacy permissions (e.g. macOS `tccutil reset` after upgrading an
    /// ad-hoc signed bundle) and immediately re-prompt for authorization.
    fn reset_permissions(&self) -> Result<(), PlatformError> {
        self.open_permission_settings()
    }

    /// Optional pre-lock display isolation (used on macOS to create a resolution-matched
    /// virtual Main Display so Remote Desktop & Computer-Use Agents work unobstructed while
    /// Veil covers only the physical monitor(s)).
    ///
    /// Returns `(guard, excluded_monitor_names)` where `excluded_monitor_names` lists any
    /// virtual display names that must NOT be covered by Lock Screen windows.
    fn prepare_ghost_display(&self) -> Result<GhostDisplayIsolation, PlatformError> {
        Ok(GhostDisplayIsolation::default())
    }

    /// Bring the application process to the foreground (critical on macOS when opening windows from
    /// the Menu Bar status item while another app is active).
    fn activate_app(&self) {}

    /// Apply a runtime RGBA8 application icon (e.g. macOS Dock / App Switcher icon when launched
    /// outside a `.app` bundle).
    fn set_application_icon(&self, _rgba: &[u8], _width: u32, _height: u32) {}

    /// Enumerate all connected monitors in virtual desktop coordinates.
    fn list_monitors(&self) -> Vec<MonitorRect>;

    /// Enable or disable OS keep-awake (preventing sleep and idle screen lock).
    fn set_keep_awake(&self, enabled: bool, keep_display_on: bool) -> Result<(), PlatformError>;

    /// One-shot OS display wake signal (wakes hardware-sleeping monitors and resets OS display idle timer
    /// without injecting fake input or unlocking the session).
    fn wake_display(&self) -> Result<(), PlatformError> {
        Ok(())
    }

    /// Configure an overlay window for `Lock` or unlocked `Panel` surface policy.
    fn configure_surface_window(
        &self,
        handle: RawWindowHandle,
        policy: SurfaceWindowPolicy,
    ) -> Result<(), PlatformError>;

    /// Move and resize a native surface window using **physical screen pixels**
    /// (as opposed to `get_window_bounds`, which returns logical coordinates).
    ///
    /// Used on Windows to snap full-screen Lock windows onto exact physical
    /// monitor bounds across mixed-DPI or portrait secondary monitors without
    /// altering Z-order. Non-Windows backends default to a no-op.
    fn set_window_bounds(
        &self,
        _handle: RawWindowHandle,
        _x: i32,
        _y: i32,
        _width: u32,
        _height: u32,
    ) -> Result<(), PlatformError> {
        Ok(())
    }

    /// Apply theme-matched native titlebar chrome & rounded corners to decorated app windows.
    fn style_app_window(
        &self,
        _handle: RawWindowHandle,
        _theme: AppWindowTheme,
    ) -> Result<(), PlatformError> {
        Ok(())
    }

    /// Position the `RemoteUnlock` modal relative to Lock Screen surfaces.
    /// On platforms without capture exclusion (macOS 15+, Ubuntu), `above_lock = true` elevates
    /// the unlock dialog above the full-screen Lock Screen so it is never hidden behind it.
    fn configure_unlock_window(
        &self,
        _handle: RawWindowHandle,
        _above_lock: bool,
    ) -> Result<(), PlatformError> {
        Ok(())
    }

    /// Read current OS window rectangle `(x, y, width, height)` for persisting dragged/resized bounds.
    fn get_window_bounds(&self, _handle: RawWindowHandle) -> Option<(i32, i32, u32, u32)> {
        None
    }

    /// Sample live physical screen cursor coordinates `(x, y)` and primary mouse button pressed state.
    /// Never reads keyboard state; used exclusively by GPU pointer overlays on Lock Screen.
    fn get_cursor_state(&self) -> Option<(i32, i32, bool)> {
        None
    }

    /// Enable or disable OS auto-start on user login (e.g., HKCU Run registry key on Windows).
    fn set_launch_at_startup(&self, _enabled: bool, _exe_path: &Path) -> Result<(), PlatformError> {
        Err(PlatformError::Unsupported("set_launch_at_startup"))
    }

    /// Query the currently registered OS auto-start command, if any.
    fn query_launch_at_startup(&self) -> Result<Option<String>, PlatformError> {
        Err(PlatformError::Unsupported("query_launch_at_startup"))
    }

    /// Open a local folder in the OS file explorer.
    fn open_directory(&self, _path: &Path) -> Result<(), PlatformError> {
        Err(PlatformError::Unsupported("open_directory"))
    }

    /// Copy an RGBA image directly into the OS clipboard so the user can paste (`Ctrl+V`) into apps.
    fn copy_image_to_clipboard(
        &self,
        _rgba: &[u8],
        _width: u32,
        _height: u32,
    ) -> Result<(), PlatformError> {
        Err(PlatformError::Unsupported("copy_image_to_clipboard"))
    }

    /// Convenience wrapper configuring a `Lock` overlay window.
    fn configure_overlay_window(
        &self,
        handle: RawWindowHandle,
        mode: LockMode,
    ) -> Result<(), PlatformError> {
        self.configure_surface_window(handle, SurfaceWindowPolicy::lock(mode))
    }

    /// Re-assert an arbitrary Panel/Lock Z-order (`Topmost`, `Normal`, `Bottom`) without stealing focus.
    fn reassert_panel_z_order(
        &self,
        handle: RawWindowHandle,
        z_order: PanelZOrder,
    ) -> Result<(), PlatformError>;

    /// Re-assert topmost Z-order without activating or stealing OS focus.
    fn reassert_topmost(&self, handle: RawWindowHandle) -> Result<(), PlatformError> {
        self.reassert_panel_z_order(handle, PanelZOrder::Topmost)
    }

    /// Install low-level input interception.
    /// In `Ghost` mode, physical input is intercepted while software-injected (Computer-Use Agent)
    /// input passes straight through to underlying windows.
    fn start_input_gate(
        &self,
        mode: LockMode,
        tx: mpsc::UnboundedSender<PhysicalKeyEvent>,
    ) -> Result<Box<dyn InputGateGuard>, PlatformError>;

    /// Detect whether the OS has switched to a Secure Desktop (e.g., `Ctrl+Alt+Del` / UAC).
    fn is_secure_desktop_active(&self) -> bool;

    /// Query the current OS desktop session transport (`Console`, `RemoteDesktop`, or `Disconnected`).
    fn desktop_session_kind(&self) -> DesktopSessionKind {
        DesktopSessionKind::Console
    }

    /// Start an event-driven OS session listener (e.g., Windows `WTSRegisterSessionNotification`)
    /// that pushes immediate `DesktopSessionKind` updates whenever the session attaches to or
    /// detaches from Windows RDP or the physical console. Returns `Ok(None)` on platforms that do
    /// not need a native session monitor.
    fn start_session_monitor(
        &self,
        _tx: mpsc::UnboundedSender<DesktopSessionKind>,
    ) -> Result<Option<Box<dyn SessionMonitorGuard>>, PlatformError> {
        Ok(None)
    }

    /// Return user inactivity duration in seconds (for optional idle auto-lock).
    fn idle_duration_secs(&self) -> u64;

    /// Immediately lock the OS workstation (`Win+L` / `LockWorkStation`, `loginctl`, etc.).
    fn trigger_system_hard_lock(&self) -> Result<(), PlatformError>;

    /// Sample a single RGB pixel from the desktop via the standard screen capture path.
    /// Used by `veil doctor` and tests to verify `WDA_EXCLUDEFROMCAPTURE` ghost invisibility.
    fn capture_screen_pixel(&self, x: i32, y: i32) -> Result<(u8, u8, u8), PlatformError>;
}

/// Format the OS auto-start command line for the Veil daemon (`"<exe>" daemon --minimized`).
/// Strips any Windows verbatim path prefix (`\\?\`) so Explorer / Run entries launch cleanly.
pub fn format_launch_at_startup_command(exe_path: &Path) -> String {
    let raw = exe_path.display().to_string();
    let normalized = raw.strip_prefix(r"\\?\").unwrap_or(&raw);
    format!("\"{normalized}\" daemon --minimized")
}

#[cfg(test)]
mod tests {
    use super::*;

    fn monitor(x: i32, y: i32, width: u32, height: u32, is_primary: bool) -> MonitorRect {
        MonitorRect {
            index: 0,
            name: "DISPLAY1".into(),
            x,
            y,
            width,
            height,
            is_primary,
            scale_factor: 2.0,
        }
    }

    #[test]
    fn full_screen_panel_covers_the_whole_monitor() {
        let m = monitor(0, 0, 1440, 900, true);
        assert_eq!(
            clamp_bounds_to_monitors(0, 0, 1440, 900, std::slice::from_ref(&m)),
            (0, 0, 1440, 900)
        );
    }

    #[test]
    fn oversized_panel_is_capped_to_the_host_monitor() {
        let m = monitor(0, 0, 1440, 900, true);
        assert_eq!(
            clamp_bounds_to_monitors(-4, -4, 1464, 904, std::slice::from_ref(&m)),
            (0, 0, 1440, 900)
        );
        assert_eq!(
            clamp_bounds_to_monitors(0, 0, 2400, 1600, std::slice::from_ref(&m)),
            (0, 0, 1440, 900)
        );
    }

    #[test]
    fn anchored_hud_bounds_are_unchanged() {
        let m = monitor(0, 0, 1707, 960, true);
        assert_eq!(
            clamp_bounds_to_monitors(1303, 24, 380, 390, std::slice::from_ref(&m)),
            (1303, 24, 380, 390)
        );
    }

    #[test]
    fn stale_off_screen_bounds_snap_onto_the_primary_monitor() {
        let m = monitor(0, 0, 1920, 1080, true);
        let (px, py, w, h) = clamp_bounds_to_monitors(3436, 24, 380, 390, std::slice::from_ref(&m));
        assert_eq!((w, h), (380, 390));
        assert_eq!(py, 24);
        assert!(px + w as i32 <= 1920);
    }

    #[test]
    fn empty_monitor_list_keeps_the_minimum_footprint() {
        assert_eq!(
            clamp_bounds_to_monitors(-10, -10, 10, 10, &[]),
            (0, 0, 220, 140)
        );
    }

    #[test]
    fn full_height_offscreen_panel_does_not_overflow_bottom_edge() {
        let m = monitor(0, 0, 1440, 900, true);
        let (px, py, w, h) =
            clamp_bounds_to_monitors(5000, 5000, 3840, 2160, std::slice::from_ref(&m));
        assert_eq!((px, py, w, h), (0, 0, 1440, 900));
    }
}
