//! Core configuration, theme, authentication, and telemetry state hub for Veil.

pub mod auth;
pub mod config;
pub mod hub;
pub mod theme;

pub use auth::{AuthError, AuthGate, UnlockVerdict, hash_password, verify_password};
pub use config::{
    ConfigError, DisplayConfig, GeneralConfig, IpcConfig, SecondaryMonitorMode, SecurityConfig,
    VeilConfig,
};
pub use hub::{HubEvent, StateHub};
pub use theme::{Rgba, VeilTheme};
