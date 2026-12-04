//! Core configuration, theme, authentication, builtin layouts, and microkernel Bus hub for Veil.

pub mod auth;
pub mod builtin_layouts;
pub mod config;
pub mod hub;
pub mod theme;

pub use auth::{AuthError, AuthGate, UnlockVerdict, hash_password, verify_password};
pub use builtin_layouts::{
    BUILTIN_DESKTOP_DEFAULT, BUILTIN_HUD_DEFAULT, BUILTIN_LOCK_BLACKOUT, BUILTIN_LOCK_CLOCK,
    BUILTIN_LOCK_DEFAULT, BUILTIN_LOCK_LOGS, builtin_layouts,
};
pub use config::{
    ConfigError, DisplayConfig, GeneralConfig, HudAnchor, IpcConfig, PluginsConfig,
    SecondaryMonitorMode, SecurityConfig, SurfacesConfig, VeilConfig,
};
pub use hub::{HubEvent, StateHub};
pub use theme::{Rgba, VeilTheme};
