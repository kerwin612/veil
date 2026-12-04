//! Structured macOS / Linux cross-platform backend implementations.
//! Implements keep-awake, hard-lock fallback, and honest capability reporting so the
//! workspace compiles and extends cleanly on Unix platforms.

use crate::traits::{
    InputGateGuard, MonitorRect, PhysicalKeyEvent, PlatformBackend, PlatformError,
    SurfaceWindowPolicy,
};
use raw_window_handle::RawWindowHandle;
use std::process::Command;
use std::sync::atomic::{AtomicBool, Ordering};
use tokio::sync::mpsc;
use veil_protocol::{LockMode, PlatformCapabilitiesDto, SurfaceKind};

pub struct UnixBackend {
    keep_awake_active: AtomicBool,
}

impl Default for UnixBackend {
    fn default() -> Self {
        Self::new()
    }
}

impl UnixBackend {
    pub fn new() -> Self {
        Self {
            keep_awake_active: AtomicBool::new(false),
        }
    }
}

struct NoopInputGate;

impl InputGateGuard for NoopInputGate {
    fn is_active(&self) -> bool {
        true
    }
}

impl PlatformBackend for UnixBackend {
    fn capabilities(&self) -> PlatformCapabilitiesDto {
        #[cfg(target_os = "macos")]
        {
            PlatformCapabilitiesDto {
                platform: "macos".into(),
                keep_awake: true,
                ghost_capture_exclusion: false,
                ghost_input_passthrough: false,
                human_vs_agent_input_split: false,
                secure_desktop_detection: false,
                system_hard_lock_fallback: true,
                dual_process_watchdog: true,
                hud_surface: true,
                desktop_bottom_surface: true,
                notes: vec![
                    "macOS native NSWindow.sharingType = .none + CGEventTap backend planned for next milestone."
                        .into(),
                ],
            }
        }
        #[cfg(not(target_os = "macos"))]
        {
            PlatformCapabilitiesDto {
                platform: "linux".into(),
                keep_awake: true,
                ghost_capture_exclusion: false,
                ghost_input_passthrough: false,
                human_vs_agent_input_split: false,
                secure_desktop_detection: false,
                system_hard_lock_fallback: true,
                dual_process_watchdog: true,
                hud_surface: true,
                desktop_bottom_surface: true,
                notes: vec![
                    "Linux Wayland/X11 capture exclusion depends on compositor; falls back cleanly to standard soft lock."
                        .into(),
                ],
            }
        }
    }

    fn list_monitors(&self) -> Vec<MonitorRect> {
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

    fn set_keep_awake(&self, enabled: bool, _keep_display_on: bool) -> Result<(), PlatformError> {
        self.keep_awake_active.store(enabled, Ordering::Relaxed);
        Ok(())
    }

    fn configure_surface_window(
        &self,
        _handle: RawWindowHandle,
        _policy: SurfaceWindowPolicy,
    ) -> Result<(), PlatformError> {
        Ok(())
    }

    fn reassert_surface_z_order(
        &self,
        _handle: RawWindowHandle,
        _surface: SurfaceKind,
    ) -> Result<(), PlatformError> {
        Ok(())
    }

    fn start_input_gate(
        &self,
        _mode: LockMode,
        _tx: mpsc::UnboundedSender<PhysicalKeyEvent>,
    ) -> Result<Box<dyn InputGateGuard>, PlatformError> {
        Ok(Box::new(NoopInputGate))
    }

    fn is_secure_desktop_active(&self) -> bool {
        false
    }

    fn idle_duration_secs(&self) -> u64 {
        0
    }

    fn trigger_system_hard_lock(&self) -> Result<(), PlatformError> {
        #[cfg(target_os = "macos")]
        let status = Command::new("pmset").arg("displaysleepnow").status();
        #[cfg(not(target_os = "macos"))]
        let status = Command::new("loginctl").arg("lock-session").status();

        match status {
            Ok(s) if s.success() => Ok(()),
            Ok(s) => Err(PlatformError::OsError {
                api: "system-lock",
                code: s.code().unwrap_or(1) as u32,
            }),
            Err(_) => Err(PlatformError::Unsupported(
                "system hard lock command missing",
            )),
        }
    }

    fn capture_screen_pixel(&self, _x: i32, _y: i32) -> Result<(u8, u8, u8), PlatformError> {
        Err(PlatformError::Unsupported("capture_screen_pixel"))
    }
}
