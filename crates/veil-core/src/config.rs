//! TOML configuration management for Veil (surfaces, layout arbitration, plugins, security).

use crate::builtin_layouts::{
    BUILTIN_LOCK_CLOCK, BUILTIN_LOCK_DEFAULT, BUILTIN_MOD_AGENTS, BUILTIN_MOD_LOGS,
    BUILTIN_MOD_STAGE, BUILTIN_MOD_WIDGETS,
};
use directories::ProjectDirs;
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};
use thiserror::Error;
use veil_protocol::{DEFAULT_IPC_NAME, LockMode, PanelModuleSpec, PanelSpec, PluginPermission};

/// Ordered composable module entry (shared identically by Lock surfaces and unlocked Panels),
/// carrying optional `slot_id` (for mounting the same module multiple times) and `ModuleScope`.
pub type SurfaceModuleConfig = PanelModuleSpec;

fn default_max_panels() -> usize {
    8
}

fn mod_entry(id: &str, enabled: bool) -> SurfaceModuleConfig {
    let mut m = PanelModuleSpec::new(id);
    m.enabled = enabled;
    m
}

#[derive(Debug, Error)]
pub enum ConfigError {
    #[error("failed to resolve configuration directory")]
    NoConfigDir,
    #[error("I/O error: {0}")]
    Io(#[from] std::io::Error),
    #[error("TOML parse error: {0}")]
    TomlParse(#[from] toml::de::Error),
    #[error("TOML serialize error: {0}")]
    TomlSerialize(#[from] toml::ser::Error),
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SecondaryMonitorMode {
    #[default]
    Clock,
    Logs,
    Blackout,
    Mirror,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct GeneralConfig {
    /// Default lock mode (`ghost` keeps Computer-Use agents working; `strict` blocks all input).
    pub default_lock_mode: LockMode,
    /// Keep the OS awake continuously while Veil daemon is running (replaces PowerToys Awake).
    pub keep_awake_always: bool,
    /// Also prevent display sleep while keep-awake is active (required to view the dashboard).
    pub keep_awake_display: bool,
    /// Global shortcut to toggle lock screen (e.g. `Ctrl+Alt+L`).
    pub lock_hotkey: String,
    /// Global shortcut to toggle all panels visible/hidden together (e.g. `Ctrl+Alt+P`).
    pub panels_hotkey: String,
    /// Open the Veil Control Center window automatically when starting the app.
    pub open_manager_on_start: bool,
    /// Launch Veil automatically when signing into Windows (HKCU Run, no admin required).
    pub launch_at_startup: bool,
    /// Optional idle seconds before automatically activating soft lock (`0` disables auto-lock).
    pub idle_auto_lock_secs: u64,
    /// Default TTL in seconds for running agent reports before marking them `stale`.
    pub default_agent_ttl_secs: u64,
    /// Maximum number of log entries retained in the ring buffer.
    pub max_logs: usize,
    /// Custom headline greeting displayed on the lock screen.
    pub headline: String,
}

impl Default for GeneralConfig {
    fn default() -> Self {
        Self {
            default_lock_mode: LockMode::Ghost,
            keep_awake_always: true,
            keep_awake_display: true,
            lock_hotkey: "Ctrl+Alt+L".into(),
            panels_hotkey: "Ctrl+Alt+P".into(),
            open_manager_on_start: true,
            launch_at_startup: false,
            idle_auto_lock_secs: 0,
            default_agent_ttl_secs: 300,
            max_logs: 120,
            headline: "WORKSPACE VEILED · AGENTS ACTIVE".into(),
        }
    }
}

/// How Windows Ghost Lock behaves when an authenticated Windows Remote Desktop (RDP) session
/// attaches to the workstation (which natively locks the physical console monitor via LogonUI).
///
/// Applies only to `LockMode::Ghost`; `LockMode::Strict` always stays strictly locked.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum RdpSessionPolicy {
    /// Yield the Ghost Lock overlay & input gate while RDP is active (physical display is already
    /// locked by Windows LogonUI), and automatically re-engage Ghost Lock the moment the session
    /// returns to the physical console. Preserves Veil's Argon2id security invariant (recommended).
    #[default]
    Suspend,
    /// Automatically unlock Ghost Lock when an authenticated Windows RDP session attaches.
    Unlock,
    /// Keep Veil Lock active even inside Windows RDP sessions (requires unlocking over RDP).
    KeepLocked,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct SecurityConfig {
    /// Argon2id PHC string of the unlock password.
    pub password_hash: Option<String>,
    /// Arm the dual-process watchdog so killing Veil triggers OS `LockWorkStation()`.
    pub fallback_lock_on_kill: bool,
    /// Trigger OS hard lock if `Ctrl+Alt+Del` / Secure Desktop switch is detected while locked.
    pub fallback_lock_on_secure_desktop: bool,
    /// Escalate to OS hard lock after N consecutive wrong passwords (`0` disables escalation).
    pub max_failed_attempts_before_hard_lock: u32,
    /// Base cooldown in ms after a wrong password attempt.
    pub failed_attempt_cooldown_ms: u64,
    /// Windows RDP session behavior for `Ghost` mode (`suspend` | `unlock` | `keep_locked`).
    pub rdp_session_policy: RdpSessionPolicy,
}

impl Default for SecurityConfig {
    fn default() -> Self {
        Self {
            password_hash: None,
            fallback_lock_on_kill: true,
            fallback_lock_on_secure_desktop: true,
            max_failed_attempts_before_hard_lock: 5,
            failed_attempt_cooldown_ms: 400,
            rdp_session_policy: RdpSessionPolicy::Suspend,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct IpcConfig {
    /// Named Pipe (Windows) or Unix Domain Socket name.
    pub pipe_name: String,
    /// Optional bearer token required by local IPC clients when set.
    pub auth_token: Option<String>,
}

impl Default for IpcConfig {
    fn default() -> Self {
        Self {
            pipe_name: DEFAULT_IPC_NAME.into(),
            auth_token: None,
        }
    }
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ScreenCareMode {
    /// Keep the lock screen illuminated continuously while locked (default).
    #[default]
    AlwaysOn,
    /// Transition the lock surface to pure `#000000` software blackout after physical inactivity
    /// while keeping OS display & DWM 100% awake for CLI/Computer-Use agents and Remote Desktop.
    SoftBlackout,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct DisplayConfig {
    /// Built-in preset (`obsidian`, `aurora`, `amber`) or path to a custom `theme.toml`.
    pub theme: String,
    /// Legacy convenience fallback for secondary monitor when `lock_secondary_layout` is default.
    pub secondary_mode: SecondaryMonitorMode,
    /// Show live seconds on the lock screen clock.
    pub show_seconds: bool,
    /// Show the live activity log drawer on the primary monitor.
    pub show_logs_on_primary: bool,
    /// Background opacity in `[0.5, 1.0]` (1.0 = completely opaque privacy shield).
    pub opacity: f32,
    /// Lock screen hardware protection policy (`always_on` or `soft_blackout`).
    pub screen_care_mode: ScreenCareMode,
    /// Minutes of physical inactivity before entering `#000000` Soft Blackout (`1..=120`).
    pub blackout_after_mins: u32,
    /// Optional periodic wake interval in minutes while blacked out (`0` = stay black until touched).
    pub pulse_interval_mins: u32,
    /// Seconds to stay illuminated during each periodic pulse (`5..=300`).
    pub pulse_duration_secs: u32,
    /// Automatically wake the blacked-out lock screen for 60s when an AI Agent needs attention.
    pub wake_on_agent_attention: bool,
    /// Automatically wake the lock screen / display when an owner notice (`custom/notice/owner`) is published.
    pub wake_on_owner_notice: bool,
    /// Gently shift lock-screen content by ±12px every minute to prevent OLED burn-in.
    pub oled_pixel_shift: bool,
}

impl Default for DisplayConfig {
    fn default() -> Self {
        Self {
            theme: "obsidian".into(),
            secondary_mode: SecondaryMonitorMode::Clock,
            show_seconds: true,
            show_logs_on_primary: true,
            opacity: 0.98,
            screen_care_mode: ScreenCareMode::AlwaysOn,
            blackout_after_mins: 5,
            pulse_interval_mins: 0,
            pulse_duration_secs: 20,
            wake_on_agent_attention: true,
            wake_on_owner_notice: true,
            oled_pixel_shift: false,
        }
    }
}

pub fn default_lock_modules() -> Vec<SurfaceModuleConfig> {
    vec![
        mod_entry(BUILTIN_MOD_AGENTS, true),
        mod_entry(BUILTIN_MOD_WIDGETS, true),
        mod_entry(BUILTIN_MOD_LOGS, true),
    ]
}

pub fn default_lock_secondary_modules() -> Vec<SurfaceModuleConfig> {
    vec![
        mod_entry(BUILTIN_MOD_AGENTS, true),
        mod_entry(BUILTIN_MOD_WIDGETS, true),
        mod_entry(BUILTIN_MOD_LOGS, false),
    ]
}

/// Optional per-monitor lock layout & modular composition override (keyed by OS monitor device name,
/// e.g. `\\.\DISPLAY2`, `\\.\DISPLAY3`, `\\.\DISPLAY4`, supporting arbitrary N-monitor setups).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct MonitorLockConfig {
    pub layout: String,
    #[serde(default = "default_lock_secondary_modules")]
    pub modules: Vec<SurfaceModuleConfig>,
}

impl Default for MonitorLockConfig {
    fn default() -> Self {
        Self {
            layout: BUILTIN_LOCK_CLOCK.into(),
            modules: default_lock_secondary_modules(),
        }
    }
}

pub fn default_panel_modules() -> Vec<SurfaceModuleConfig> {
    vec![
        mod_entry(BUILTIN_MOD_STAGE, true),
        mod_entry(BUILTIN_MOD_AGENTS, true),
        mod_entry(BUILTIN_MOD_WIDGETS, true),
    ]
}

fn default_panels() -> Vec<PanelSpec> {
    let mut p = PanelSpec::new("panel-1", "Panel 1");
    p.enabled = false;
    p.modules = default_panel_modules();
    vec![p]
}

/// Surface display policies for Veil's two core primitives: `Lock Screen` and `Panels`.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct SurfacesConfig {
    /// Explicit user layout arbitration for Lock Screen primary & secondary monitors.
    pub lock_primary_layout: String,
    pub lock_secondary_layout: String,
    /// User-customizable ordered module lists for composable Lock Screen monitors.
    #[serde(default = "default_lock_modules")]
    pub lock_modules: Vec<SurfaceModuleConfig>,
    /// Default ordered module list for secondary monitors when using `Modular` mode.
    #[serde(default = "default_lock_secondary_modules")]
    pub lock_secondary_modules: Vec<SurfaceModuleConfig>,
    /// Optional per-monitor independent lock layout & module overrides for 2/3/4/N monitors.
    #[serde(default)]
    pub lock_monitors: BTreeMap<String, MonitorLockConfig>,
    /// Active full-screen transparent Lock Screen overlay IDs (e.g. `cat-paw:cursor`).
    #[serde(default)]
    pub lock_overlays: Vec<String>,
    /// Multi-instance unlocked Panels with orthogonal Z-order, visibility, and module scopes.
    #[serde(default = "default_panels")]
    pub panels: Vec<PanelSpec>,
    /// User-configurable upper bound on concurrent unlocked Panel windows (default 8, clamped `1..=32`).
    #[serde(default = "default_max_panels")]
    pub max_panels: usize,
}

impl SurfacesConfig {
    pub fn effective_max_panels(&self) -> usize {
        self.max_panels.clamp(1, 32)
    }

    pub fn normalized_panels(&self) -> Vec<PanelSpec> {
        self.panels
            .iter()
            .cloned()
            .map(PanelSpec::normalized)
            .collect()
    }
}

impl Default for SurfacesConfig {
    fn default() -> Self {
        Self {
            lock_primary_layout: BUILTIN_LOCK_DEFAULT.into(),
            lock_secondary_layout: BUILTIN_LOCK_CLOCK.into(),
            lock_modules: default_lock_modules(),
            lock_secondary_modules: default_lock_secondary_modules(),
            lock_monitors: BTreeMap::new(),
            lock_overlays: Vec::new(),
            panels: default_panels(),
            max_panels: default_max_panels(),
        }
    }
}

/// Plugin supervisor configuration.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct PluginsConfig {
    /// Enable automatic discovery and execution of plugins on daemon startup.
    pub enabled: bool,
    /// Plugin IDs explicitly disabled by the user.
    pub disabled: Vec<String>,
    /// Opt-in plugin IDs (plugins declaring `default_enabled = false`) explicitly enabled by the user.
    #[serde(default)]
    pub enabled_opt_in: Vec<String>,
    /// Optional additional plugin search directories.
    pub extra_dirs: Vec<String>,
    /// Explicit user-granted high-capability permissions per plugin ID
    /// (e.g. `http-gateway = ["panel.control", "panel.manage"]`).
    #[serde(default)]
    pub grants: BTreeMap<String, Vec<PluginPermission>>,
}

impl PluginsConfig {
    pub fn grants_for(&self, plugin_id: &str) -> Vec<PluginPermission> {
        self.grants.get(plugin_id).cloned().unwrap_or_default()
    }

    pub fn set_grant(&mut self, plugin_id: &str, perm: PluginPermission, granted: bool) {
        let entry = self.grants.entry(plugin_id.to_string()).or_default();
        if granted {
            if !entry.contains(&perm) {
                entry.push(perm);
            }
        } else {
            entry.retain(|&p| p != perm);
            if entry.is_empty() {
                self.grants.remove(plugin_id);
            }
        }
    }
}

impl Default for PluginsConfig {
    fn default() -> Self {
        Self {
            enabled: true,
            disabled: Vec::new(),
            enabled_opt_in: Vec::new(),
            extra_dirs: Vec::new(),
            grants: BTreeMap::new(),
        }
    }
}

/// Complete persisted configuration for Veil (`config.toml`).
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct VeilConfig {
    pub general: GeneralConfig,
    pub security: SecurityConfig,
    pub ipc: IpcConfig,
    pub display: DisplayConfig,
    pub surfaces: SurfacesConfig,
    pub plugins: PluginsConfig,
}

impl VeilConfig {
    /// Resolve the standard OS config directory (`%APPDATA%\veil-rs\veil\config` on Windows).
    pub fn config_dir() -> Result<PathBuf, ConfigError> {
        if let Ok(custom) = std::env::var("VEIL_CONFIG_DIR") {
            return Ok(PathBuf::from(custom));
        }
        let dirs = ProjectDirs::from("io", "veil-rs", "veil").ok_or(ConfigError::NoConfigDir)?;
        Ok(dirs.config_dir().to_path_buf())
    }

    pub fn default_config_path() -> Result<PathBuf, ConfigError> {
        Ok(Self::config_dir()?.join("config.toml"))
    }

    pub fn default_theme_path() -> Result<PathBuf, ConfigError> {
        Ok(Self::config_dir()?.join("theme.toml"))
    }

    pub fn default_plugins_dir() -> Result<PathBuf, ConfigError> {
        Ok(Self::config_dir()?.join("plugins"))
    }

    /// Load configuration from disk, creating a default file if it does not exist yet.
    pub fn load_or_create(path: &Path) -> Result<Self, ConfigError> {
        if path.exists() {
            let raw = fs::read_to_string(path)?;
            let cfg: Self = toml::from_str(&raw)?;
            Ok(cfg)
        } else {
            let cfg = Self::default();
            cfg.save(path)?;
            Ok(cfg)
        }
    }

    pub fn save(&self, path: &Path) -> Result<(), ConfigError> {
        if let Some(parent) = path.parent() {
            fs::create_dir_all(parent)?;
        }
        let content = toml::to_string_pretty(self)?;
        fs::write(path, content)?;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn default_config_round_trip() {
        let cfg = VeilConfig::default();
        let serialized = toml::to_string_pretty(&cfg).expect("serialize");
        let parsed: VeilConfig = toml::from_str(&serialized).expect("deserialize");
        assert_eq!(parsed.general.lock_hotkey, "Ctrl+Alt+L");
        assert!(parsed.security.fallback_lock_on_kill);
        assert_eq!(parsed.ipc.pipe_name, DEFAULT_IPC_NAME);
        assert_eq!(parsed.surfaces.lock_primary_layout, BUILTIN_LOCK_DEFAULT);
        assert!(parsed.plugins.enabled);
    }
}
