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

/// Public plugin status metadata exposed via `veil plugin list` and `/api/v1/plugins`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PluginStatusDto {
    pub id: String,
    pub name: String,
    pub version: String,
    pub description: String,
    pub state: PluginState,
    pub permissions: Vec<PluginPermission>,
    pub provided_layouts: Vec<String>,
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
