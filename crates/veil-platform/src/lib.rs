//! Cross-platform OS guard abstraction for Veil.

pub mod traits;

#[cfg(target_os = "windows")]
mod windows_impl;

#[cfg(not(target_os = "windows"))]
mod unix_impl;

use std::sync::Arc;
pub use traits::{
    AppWindowTheme, InputGateGuard, MonitorRect, PhysicalKeyEvent, PlatformBackend, PlatformError,
    SurfaceWindowPolicy, clamp_bounds_to_monitors, format_launch_at_startup_command,
};

/// Create the platform-native backend for the current OS.
pub fn default_backend() -> Arc<dyn PlatformBackend> {
    #[cfg(target_os = "windows")]
    {
        Arc::new(windows_impl::WindowsBackend::new())
    }
    #[cfg(not(target_os = "windows"))]
    {
        Arc::new(unix_impl::UnixBackend::new())
    }
}
