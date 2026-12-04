//! Cross-platform traits and types for Veil OS integration.

use raw_window_handle::RawWindowHandle;
use thiserror::Error;
use tokio::sync::mpsc;
use veil_protocol::{LockMode, PlatformCapabilitiesDto, SurfaceKind};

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

/// Physical keyboard events intercepted while locked (never leaked to underlying windows).
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PhysicalKeyEvent {
    Char(char),
    Backspace,
    Enter,
    Clear,
    BlockedShortcut(String),
}

/// RAII guard for an active OS-level input interception hook.
/// Dropping the guard cleanly uninstalls hooks and joins the hook thread.
pub trait InputGateGuard: Send + Sync {
    fn is_active(&self) -> bool;
}

/// Declarative window configuration policy for `Lock`, `Hud`, or `Desktop` surfaces.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SurfaceWindowPolicy {
    pub surface: SurfaceKind,
    pub lock_mode: LockMode,
    pub capture_excluded: bool,
    pub click_through: bool,
}

impl SurfaceWindowPolicy {
    pub fn lock(mode: LockMode) -> Self {
        Self {
            surface: SurfaceKind::Lock,
            lock_mode: mode,
            capture_excluded: mode == LockMode::Ghost,
            click_through: mode == LockMode::Ghost,
        }
    }

    pub fn hud(capture_excluded: bool, click_through: bool) -> Self {
        Self {
            surface: SurfaceKind::Hud,
            lock_mode: LockMode::Ghost,
            capture_excluded,
            click_through,
        }
    }

    pub fn desktop(capture_excluded: bool) -> Self {
        Self {
            surface: SurfaceKind::Desktop,
            lock_mode: LockMode::Ghost,
            capture_excluded,
            click_through: true,
        }
    }
}

/// Unified OS abstraction implemented per platform (Windows first, macOS & Linux extensible).
pub trait PlatformBackend: Send + Sync {
    /// Report honest runtime capabilities for the current OS / desktop environment.
    fn capabilities(&self) -> PlatformCapabilitiesDto;

    /// Enumerate all connected monitors in virtual desktop coordinates.
    fn list_monitors(&self) -> Vec<MonitorRect>;

    /// Enable or disable OS keep-awake (preventing sleep and idle screen lock).
    fn set_keep_awake(&self, enabled: bool, keep_display_on: bool) -> Result<(), PlatformError>;

    /// Configure an overlay window for `Lock`, `Hud`, or `Desktop` surface policy.
    fn configure_surface_window(
        &self,
        handle: RawWindowHandle,
        policy: SurfaceWindowPolicy,
    ) -> Result<(), PlatformError>;

    /// Apply native dark titlebar & rounded window chrome to standard decorated app windows.
    fn style_app_window(&self, _handle: RawWindowHandle) -> Result<(), PlatformError> {
        Ok(())
    }

    /// Convenience wrapper configuring a `Lock` overlay window.
    fn configure_overlay_window(
        &self,
        handle: RawWindowHandle,
        mode: LockMode,
    ) -> Result<(), PlatformError> {
        self.configure_surface_window(handle, SurfaceWindowPolicy::lock(mode))
    }

    /// Re-assert Z-order (`HWND_TOPMOST` for Lock/Hud, `HWND_BOTTOM` for Desktop) without activating.
    fn reassert_surface_z_order(
        &self,
        handle: RawWindowHandle,
        surface: SurfaceKind,
    ) -> Result<(), PlatformError>;

    /// Re-assert topmost Z-order without activating or stealing OS focus.
    fn reassert_topmost(&self, handle: RawWindowHandle) -> Result<(), PlatformError> {
        self.reassert_surface_z_order(handle, SurfaceKind::Lock)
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

    /// Return user inactivity duration in seconds (for optional idle auto-lock).
    fn idle_duration_secs(&self) -> u64;

    /// Immediately lock the OS workstation (`Win+L` / `LockWorkStation`, `loginctl`, etc.).
    fn trigger_system_hard_lock(&self) -> Result<(), PlatformError>;

    /// Sample a single RGB pixel from the desktop via the standard screen capture path.
    /// Used by `veil doctor` and tests to verify `WDA_EXCLUDEFROMCAPTURE` ghost invisibility.
    fn capture_screen_pixel(&self, x: i32, y: i32) -> Result<(u8, u8, u8), PlatformError>;
}
