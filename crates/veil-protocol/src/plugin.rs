//! Plugin capability permissions, lifecycle status DTOs, and stdio JSON-RPC protocol.

use crate::{IpcRequest, IpcResponse};
use serde::{Deserialize, Serialize};

/// Explicit least-privilege permissions a plugin can declare in `plugin.toml`.
///
/// Security red lines (NEVER grantable to plugins):
/// - Raw physical keystroke interception or password plaintext access
/// - Passwordless unlock or Watchdog disarming
/// - Daemon shutdown
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PluginPermission {
    /// Publish to `std/agents`, `std/widgets`, `std/logs`, and `custom/*` bus channels.
    #[serde(alias = "bus.publish")]
    BusPublish,
    /// Receive live snapshot/lifecycle notifications from the Bus.
    #[serde(alias = "bus.subscribe")]
    BusSubscribe,
    /// Register candidate `LayoutDocument` definitions for `lock`, `hud`, or `desktop` surfaces.
    #[serde(alias = "layout.provide")]
    LayoutProvide,
    /// Register or hot-reload theme palettes.
    #[serde(alias = "theme.provide")]
    ThemeProvide,
    /// Request engaging the soft lock screen (cannot unlock).
    #[serde(alias = "session.lock")]
    SessionLock,
    /// Toggle OS keep-awake mode.
    #[serde(alias = "session.keep_awake")]
    KeepAwake,
    /// Wake the lock/display surface on demand (rate-limited; never unlocks).
    #[serde(alias = "display.wake")]
    DisplayWake,
    /// Control existing unlocked Panels (show/hide/Z-order/move/resize) when explicitly user-granted.
    #[serde(alias = "panel.control")]
    PanelControl,
    /// Full unlocked Panel lifecycle orchestration (create/update/delete Panels, including TTL panels)
    /// when explicitly user-granted. Never grants Lock unlock or Watchdog access.
    #[serde(alias = "panel.manage")]
    PanelManage,
}

impl PluginPermission {
    /// Canonical dot-separated permission identifier used in `plugin.toml`, CLI, and `config.toml`.
    pub fn as_str(self) -> &'static str {
        match self {
            Self::BusPublish => "bus.publish",
            Self::BusSubscribe => "bus.subscribe",
            Self::LayoutProvide => "layout.provide",
            Self::ThemeProvide => "theme.provide",
            Self::SessionLock => "session.lock",
            Self::KeepAwake => "session.keep_awake",
            Self::DisplayWake => "display.wake",
            Self::PanelControl => "panel.control",
            Self::PanelManage => "panel.manage",
        }
    }

    /// Parse either dot-separated (`panel.control`) or snake_case (`panel_control`) permission names.
    pub fn parse(raw: &str) -> Option<Self> {
        match raw.trim().to_ascii_lowercase().as_str() {
            "bus.publish" | "bus_publish" => Some(Self::BusPublish),
            "bus.subscribe" | "bus_subscribe" => Some(Self::BusSubscribe),
            "layout.provide" | "layout_provide" => Some(Self::LayoutProvide),
            "theme.provide" | "theme_provide" => Some(Self::ThemeProvide),
            "session.lock" | "session_lock" => Some(Self::SessionLock),
            "session.keep_awake" | "keep_awake" => Some(Self::KeepAwake),
            "display.wake" | "display_wake" => Some(Self::DisplayWake),
            "panel.control" | "panel_control" => Some(Self::PanelControl),
            "panel.manage" | "panel_manage" => Some(Self::PanelManage),
            _ => None,
        }
    }

    /// High-capability permissions that NEVER activate automatically from `plugin.toml`;
    /// they require an explicit user grant in `config.toml` (`[plugins.grants]`) or Control Center.
    pub fn requires_user_grant(self) -> bool {
        matches!(self, Self::PanelControl | Self::PanelManage)
    }
}

/// Runtime state of a managed or declarative plugin.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PluginState {
    Running,
    StaticLoaded,
    Stopped,
    Disabled,
    Crashed,
}

/// Input widget type for a generic declarative plugin control field.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PluginFieldKind {
    #[default]
    Text,
    Toggle,
    Number,
}

/// Single form field declared by a plugin in `plugin.toml` (`[[controls.fields]]`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PluginFieldDecl {
    pub key: String,
    pub label: String,
    #[serde(default)]
    pub kind: PluginFieldKind,
    #[serde(default)]
    pub placeholder: String,
    #[serde(default)]
    pub default_value: String,
}

/// Declarative input panel declared by any plugin in `plugin.toml` (`[[controls]]`) so
/// Control Center renders a native GUI to publish/clear entries on `custom/<namespace>/<entry_key>`
/// without leaking plugin-specific business logic into the Veil microkernel.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PluginControlDecl {
    pub id: String,
    pub title: String,
    #[serde(default)]
    pub description: String,
    pub namespace: String,
    pub entry_key: String,
    #[serde(default)]
    pub ttl_minutes_field: Option<String>,
    #[serde(default = "default_control_submit_label")]
    pub submit_label: String,
    #[serde(default)]
    pub fields: Vec<PluginFieldDecl>,
    /// When `true`, entries published by this control opt into the kernel's generic
    /// channel persistence (restored after daemon restarts / upgrades, TTL-aware).
    #[serde(default)]
    pub persist: bool,
}

fn default_control_submit_label() -> String {
    "Publish".into()
}

/// Public plugin status metadata exposed via `veil plugin list` and `/api/v1/plugins`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PluginStatusDto {
    pub id: String,
    pub name: String,
    pub version: String,
    pub description: String,
    pub state: PluginState,
    pub permissions: Vec<PluginPermission>,
    /// High-capability optional permissions declared by this plugin (inactive until user-granted).
    #[serde(default)]
    pub optional_permissions: Vec<PluginPermission>,
    /// Effective user-granted high-capability permissions currently active for this plugin.
    #[serde(default)]
    pub granted_permissions: Vec<PluginPermission>,
    pub provided_layouts: Vec<String>,
    #[serde(default)]
    pub controls: Vec<PluginControlDecl>,
    pub restarts: u32,
    #[serde(default)]
    pub last_error: Option<String>,
    pub path: String,
}

/// Management actions executable on a discovered plugin.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PluginActionKind {
    Enable,
    Disable,
    Restart,
}

/// Message sent from a plugin process (stdout, one JSON line per message) to `PluginHost`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum PluginToHostMessage {
    Hello {
        protocol_version: u32,
    },
    Request {
        #[serde(default)]
        correlation_id: Option<String>,
        request: Box<IpcRequest>,
    },
}

/// Message sent from `PluginHost` to a plugin process (stdin, one JSON line per message).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum HostToPluginMessage {
    Welcome {
        veil_version: String,
        protocol_version: u32,
        granted_permissions: Vec<PluginPermission>,
    },
    Response {
        #[serde(default)]
        correlation_id: Option<String>,
        response: Box<IpcResponse>,
    },
    Event {
        event: String,
        #[serde(default)]
        payload: serde_json::Value,
    },
    Shutdown,
}
