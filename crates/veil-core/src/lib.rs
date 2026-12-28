//! Core configuration, theme, authentication, builtin layouts, and microkernel Bus hub for Veil.

pub mod auth;
pub mod builtin_layouts;
pub mod config;
pub mod hub;
pub mod theme;

pub use auth::{AuthError, AuthGate, UnlockVerdict, hash_password, verify_password};
pub use builtin_layouts::{
    BUILTIN_LOCK_BLACKOUT, BUILTIN_LOCK_CLOCK, BUILTIN_LOCK_DEFAULT, BUILTIN_LOCK_LOGS,
    BUILTIN_MOD_AGENTS, BUILTIN_MOD_LOGS, BUILTIN_MOD_STAGE, BUILTIN_MOD_WIDGETS,
    BUILTIN_PANEL_DEFAULT, apply_module_scope, builtin_layouts, builtin_modules,
    compose_lock_document, compose_panel_document,
};
pub use config::{
    ConfigError, DisplayConfig, GeneralConfig, IpcConfig, MonitorLockConfig, PluginsConfig,
    RdpSessionPolicy, ScreenCareMode, SecondaryMonitorMode, SecurityConfig, SurfaceModuleConfig,
    SurfacesConfig, VeilConfig, default_lock_modules, default_lock_secondary_modules,
    default_panel_modules,
};
pub use hub::{CaptureOutput, HubEvent, StateHub, UnlockIntent, WakeSource};
pub use theme::{Rgba, VeilTheme};
