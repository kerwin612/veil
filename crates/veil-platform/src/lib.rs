//! Cross-platform OS guard abstraction for Veil (Windows, native macOS, native Ubuntu Linux).

pub mod traits;

#[cfg(target_os = "windows")]
mod windows_impl;

#[cfg(target_os = "macos")]
mod macos_impl;

/// Observe-only, self-reverting macOS feasibility probes (`veil diag ...`).
#[cfg(target_os = "macos")]
pub use macos_impl::diag as macos_diag;

#[cfg(target_os = "linux")]
mod linux_impl;

#[cfg(not(any(target_os = "windows", target_os = "macos", target_os = "linux")))]
mod unix_impl;

use std::sync::Arc;
pub use traits::{
    AppWindowTheme, DesktopSessionKind, GhostDisplayIsolation, InputGateGuard, MonitorRect,
    PermissionKind, PhysicalKeyEvent, PlatformBackend, PlatformError, PlatformPermissionStatus,
    SessionMonitorGuard, SurfaceWindowPolicy, VirtualDisplayGuard, clamp_bounds_to_monitors,
    format_launch_at_startup_command,
};

/// Synchronously captures Win32 foreground activation permission on the thread receiving a global
/// lock hotkey (`WM_HOTKEY`) or system-tray lock action before handing off across async channels.
/// Zero-cost no-op on non-Windows platforms.
pub fn preclaim_lock_foreground() {
    #[cfg(target_os = "windows")]
    {
        windows_impl::preclaim_lock_foreground();
    }
}

/// Create the platform-native backend for the current OS.
pub fn default_backend() -> Arc<dyn PlatformBackend> {
    #[cfg(target_os = "windows")]
    {
        Arc::new(windows_impl::WindowsBackend::new())
    }
    #[cfg(target_os = "macos")]
    {
        Arc::new(macos_impl::MacOsBackend::new())
    }
    #[cfg(target_os = "linux")]
    {
        Arc::new(linux_impl::LinuxBackend::new())
    }
    #[cfg(not(any(target_os = "windows", target_os = "macos", target_os = "linux")))]
    {
        Arc::new(unix_impl::UnixBackend::new())
    }
}
