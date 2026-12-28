//! Versioned v1 protocol for Veil IPC, HTTP telemetry, generic Bus channels,
//! declarative GPU layouts, and plugin JSON-RPC communication.

pub mod layout;
pub mod panel;
pub mod plugin;

use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

pub use layout::{
    ActorEventRule, AgentListFit, AnchorAlign, AnchorRect, ColorSpec, LayoutAlign, LayoutDocument,
    LayoutLength, LayoutNode, LayoutRegistration, ModuleRegistration, ModuleScope,
    ModuleSummaryDto, MonitorRole, OverlayRegistration, OverlaySpec, OverlaySummaryDto, PixelFrame,
    SpatialActorCommand, SurfaceGeometryDto, SurfaceKind, matches_pattern,
};
pub use panel::{
    PanelAnchor, PanelControlPatch, PanelModuleSpec, PanelPromoteTrigger, PanelRuntimeDto,
    PanelSpec, PanelVisibility, PanelZOrder,
};
pub use plugin::{
    HostToPluginMessage, PluginActionKind, PluginControlDecl, PluginFieldDecl, PluginFieldKind,
    PluginPermission, PluginState, PluginStatusDto, PluginToHostMessage,
};

/// Current wire protocol version.
pub const PROTOCOL_VERSION: u32 = 1;

/// Default Windows Named Pipe path / Unix socket filename stem.
pub const DEFAULT_IPC_NAME: &str = "veil-daemon-v1";

/// Default local HTTP telemetry bind address (loopback only).
pub const DEFAULT_HTTP_ADDR: &str = "127.0.0.1:17420";

/// Lifecycle status of a background or computer-use agent task (`std/agents` contract).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum AgentStatus {
    Pending,
    Running,
    WaitingAttention,
    Done,
    Failed,
    Stale,
}

impl AgentStatus {
    pub fn label(self) -> &'static str {
        match self {
            Self::Pending => "PENDING",
            Self::Running => "RUNNING",
            Self::WaitingAttention => "ATTENTION",
            Self::Done => "DONE",
            Self::Failed => "FAILED",
            Self::Stale => "STALE",
        }
    }

    pub fn is_terminal(self) -> bool {
        matches!(self, Self::Done | Self::Failed)
    }

    pub fn needs_attention(self) -> bool {
        matches!(self, Self::WaitingAttention | Self::Failed)
    }
}

/// Telemetry payload representing an agent task card (`std/agents` contract).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct AgentReport {
    pub id: String,
    pub title: String,
    #[serde(default)]
    pub source: Option<String>,
    pub status: AgentStatus,
    /// Optional completion percentage in `[0.0, 100.0]`.
    #[serde(default)]
    pub progress: Option<f32>,
    #[serde(default)]
    pub step: Option<String>,
    #[serde(default)]
    pub tags: Vec<String>,
    /// Seconds without heartbeat before a running task is marked `Stale`.
    #[serde(default)]
    pub ttl_secs: Option<u64>,
    /// Optional OS process ID of the owning agent host process.
    /// When set, Veil automatically prunes the card as soon as that process exits.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub owner_pid: Option<u32>,
    #[serde(default)]
    pub pinned: bool,
    #[serde(default = "Utc::now")]
    pub started_at: DateTime<Utc>,
    #[serde(default = "Utc::now")]
    pub updated_at: DateTime<Utc>,
}

impl AgentReport {
    pub fn normalized(mut self) -> Self {
        if let Some(p) = self.progress {
            self.progress = Some(p.clamp(0.0, 100.0));
        }
        self
    }
}

/// Visual tone for custom widgets and badges.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum WidgetTone {
    #[default]
    Neutral,
    Info,
    Success,
    Warn,
    Danger,
}

/// Generic declarative widget (`std/widgets` contract).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct WidgetItem {
    pub id: String,
    pub label: String,
    pub value: String,
    #[serde(default)]
    pub subtext: Option<String>,
    #[serde(default)]
    pub progress: Option<f32>,
    #[serde(default)]
    pub tone: WidgetTone,
    #[serde(default)]
    pub priority: i32,
    #[serde(default)]
    pub ttl_secs: Option<u64>,
    #[serde(default = "Utc::now")]
    pub updated_at: DateTime<Utc>,
}

impl WidgetItem {
    pub fn normalized(mut self) -> Self {
        if let Some(p) = self.progress {
            self.progress = Some(p.clamp(0.0, 100.0));
        }
        self
    }
}

/// Severity for activity log lines (`std/logs` contract).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum LogLevel {
    #[default]
    Info,
    Success,
    Warn,
    Error,
}

/// Single line shown in the live activity log stream.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct LogEntry {
    #[serde(default = "Utc::now")]
    pub timestamp: DateTime<Utc>,
    pub source: String,
    #[serde(default)]
    pub level: LogLevel,
    pub message: String,
}

/// Generic namespaced Bus entry (`custom/<namespace>/<key>`).
/// Enables arbitrary plugins to exchange domain-specific payloads without modifying Veil core.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ChannelEntry {
    pub namespace: String,
    pub key: String,
    pub value: serde_json::Value,
    #[serde(default)]
    pub ttl_secs: Option<u64>,
    #[serde(default = "Utc::now")]
    pub updated_at: DateTime<Utc>,
    /// Opt-in persistence: when `true`, the kernel stores this entry on disk and restores it
    /// (TTL-aware) after a daemon restart or upgrade. The kernel never interprets the namespace.
    #[serde(default, skip_serializing_if = "is_false")]
    pub persist: bool,
}

fn is_false(v: &bool) -> bool {
    !*v
}

/// How the lock overlay interacts with underlying GUI / computer-use agents.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum LockMode {
    /// Excluded from screen capture + click-through + `INJECTED` input pass-through.
    #[default]
    Ghost,
    /// Opaque topmost overlay that blocks all input (both physical and simulated).
    Strict,
}

/// Serializable description of what the current OS backend supports.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct PlatformCapabilitiesDto {
    pub platform: String,
    pub keep_awake: bool,
    pub ghost_capture_exclusion: bool,
    pub ghost_input_passthrough: bool,
    pub human_vs_agent_input_split: bool,
    pub secure_desktop_detection: bool,
    pub system_hard_lock_fallback: bool,
    pub dual_process_watchdog: bool,
    pub panel_surfaces: bool,
    pub panel_bottom_layer: bool,
    #[serde(default)]
    pub notes: Vec<String>,
}

/// Active Lock layout summary.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct ActiveLayoutsDto {
    pub lock_primary: String,
    pub lock_secondary: String,
}

/// Effective per-monitor Lock role reported by `veil status` (`primary`, `secondary`, or
/// `virtual` for unobstructed Ghost virtual displays).
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct MonitorRoleDto {
    pub name: String,
    pub role: String,
    pub layout: String,
}

/// Summary status returned by `veil status` and `/api/v1/status`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct DaemonStatus {
    pub version: String,
    pub protocol_version: u32,
    pub locked: bool,
    pub lock_mode: LockMode,
    pub keep_awake: bool,
    pub watchdog_armed: bool,
    pub panels_visible: usize,
    pub panels_total: usize,
    pub locked_since: Option<DateTime<Utc>>,
    pub active_agents: usize,
    pub attention_count: usize,
    pub widget_count: usize,
    pub channel_namespaces: usize,
    pub registered_layouts: usize,
    pub active_plugins: usize,
    pub monitors: usize,
    #[serde(default)]
    pub monitor_roles: Vec<MonitorRoleDto>,
    pub active_layouts: ActiveLayoutsDto,
    pub capabilities: PlatformCapabilitiesDto,
    /// `true` when at least one non-blacked-out Veil UI window (Manager, Panel, Preview, or active
    /// Lock screen) is currently visible. Plugins may pause high-frequency visual rendering while
    /// `false` to keep background idle CPU near zero.
    #[serde(default = "default_ui_visible")]
    pub ui_visible: bool,
    /// `true` when Windows Ghost Lock is temporarily yielded to an authenticated Windows RDP
    /// session and will automatically re-engage upon returning to the physical console.
    #[serde(default)]
    pub rdp_lock_suspended: bool,
    /// Current OS desktop session transport (`"console"`, `"rdp"`, or `"disconnected"`).
    #[serde(default = "default_desktop_session")]
    pub desktop_session: String,
}

fn default_ui_visible() -> bool {
    true
}

fn default_desktop_session() -> String {
    "console".into()
}

/// Full read-only state snapshot consumed by the Surface Engine and subscribed plugins.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct DashboardSnapshot {
    pub status: DaemonStatus,
    pub agents: Vec<AgentReport>,
    pub widgets: Vec<WidgetItem>,
    pub logs: Vec<LogEntry>,
    /// Generic custom Bus channels grouped by `namespace -> key -> entry`.
    #[serde(default)]
    pub channels: BTreeMap<String, BTreeMap<String, ChannelEntry>>,
    pub revision: u64,
}

/// Versioned request envelope over IPC / HTTP.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct RequestEnvelope {
    pub version: u32,
    #[serde(default)]
    pub auth_token: Option<String>,
    pub payload: IpcRequest,
}

impl RequestEnvelope {
    pub fn new(payload: IpcRequest) -> Self {
        Self {
            version: PROTOCOL_VERSION,
            auth_token: None,
            payload,
        }
    }

    pub fn with_token(mut self, token: Option<String>) -> Self {
        self.auth_token = token;
        self
    }
}

/// Live OS registration status for each global hotkey.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct HotkeyStatusDto {
    pub lock_registered: bool,
    #[serde(default)]
    pub lock_error: Option<String>,
    pub panels_registered: bool,
    #[serde(default)]
    pub panels_error: Option<String>,
    /// Per-panel hotkey registration errors keyed by panel ID.
    #[serde(default)]
    pub panel_errors: BTreeMap<String, String>,
}

/// Requests accepted by the Veil daemon.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum IpcRequest {
    Ping,
    OpenManager,
    GetStatus,
    GetSnapshot,
    Lock {
        #[serde(default)]
        mode: Option<LockMode>,
    },
    Unlock {
        password: String,
    },
    SetKeepAwake {
        enabled: bool,
    },
    /// Actively wake the Screen Care blackout veil and/or OS display sleep (never unlocks).
    WakeDisplay {
        #[serde(default)]
        duration_secs: Option<u64>,
        #[serde(default)]
        reason: Option<String>,
    },
    UpsertAgent {
        agent: AgentReport,
    },
    RemoveAgent {
        id: String,
    },
    ClearCompletedAgents,
    ClearAllAgents,
    UpsertWidget {
        widget: WidgetItem,
    },
    RemoveWidget {
        id: String,
    },
    PushLog {
        entry: LogEntry,
    },
    ClearLogs,
    /// Publish arbitrary domain payload into `custom/<namespace>/<key>`.
    PublishChannel {
        entry: ChannelEntry,
    },
    RemoveChannel {
        namespace: String,
        key: String,
    },
    /// Register a candidate declarative GPU layout (`layout.provide` capability).
    RegisterLayout {
        layout: LayoutRegistration,
    },
    UnregisterLayout {
        id: String,
    },
    ListLayouts,
    ListModules,
    ListOverlays,
    GetGeometry,
    /// List all configured & ephemeral unlocked Panels along with live visibility, Z-order, and module scopes.
    ListPanels,
    /// Create or update an unlocked Panel instance (local IPC or user-granted `panel.manage`).
    UpsertPanel {
        panel: PanelSpec,
    },
    /// Remove an unlocked Panel instance by ID (local IPC or user-granted `panel.manage`).
    RemovePanel {
        id: String,
    },
    /// Dismiss all ephemeral (one-off / AI-pushed) Panels without touching user-persisted Panels.
    ClearEphemeralPanels,
    /// Dynamically show/hide, re-layer (`topmost`/`normal`/`bottom`), or move/resize an existing Panel
    /// (local IPC or user-granted `panel.control` on plugin-controllable panels).
    ControlPanel {
        id: String,
        patch: PanelControlPatch,
    },
    /// Explicit user arbitration: bind a surface slot to a registered layout ID.
    SetActiveLayout {
        surface: SurfaceKind,
        #[serde(default)]
        monitor_role: MonitorRole,
        layout_id: String,
    },
    ListPlugins,
    PluginAction {
        id: String,
        action: PluginActionKind,
    },
    /// Explicitly grant or revoke a high-capability `PluginPermission` for a plugin (local IPC only).
    SetPluginGrant {
        plugin_id: String,
        permission: PluginPermission,
        granted: bool,
    },
    ReloadConfig,
    /// Capture a GPU screenshot of `lock` or a specific unlocked `panel` (`instance_id`).
    CaptureSurface {
        surface: SurfaceKind,
        #[serde(default)]
        secondary: bool,
        /// Optional specific unlocked Panel instance ID (e.g. `"panel-1"`, `"notice"`).
        #[serde(default)]
        instance_id: Option<String>,
        #[serde(default = "default_true_ipc")]
        card_style: bool,
        #[serde(default = "default_true_ipc")]
        watermark: bool,
        #[serde(default = "default_true_ipc")]
        copy_to_clipboard: bool,
        /// Whether to persist the captured PNG to disk (`false` for `--no-save`).
        #[serde(default = "default_true_ipc")]
        save: bool,
        /// Optional explicit destination path (`--out <path>`); when `None` and `save == true`,
        /// writes to the default `Pictures/Veil` directory.
        #[serde(default)]
        out_path: Option<String>,
    },
    /// Execute multiple IPC requests in a single round trip (capped at 32; no nested batches).
    Batch {
        requests: Vec<IpcRequest>,
    },
    Shutdown,
}

fn default_true_ipc() -> bool {
    true
}

/// Summary descriptor for a registered layout (without dumping full AST when listing).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct LayoutSummaryDto {
    pub id: String,
    pub name: String,
    pub provider: String,
    pub surface: SurfaceKind,
    pub monitor_role: MonitorRole,
}

/// Responses emitted by the Veil daemon.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum IpcResponse {
    Pong {
        version: String,
        protocol_version: u32,
    },
    Ok {
        message: String,
    },
    Status {
        status: DaemonStatus,
    },
    Snapshot {
        snapshot: DashboardSnapshot,
    },
    Layouts {
        layouts: Vec<LayoutSummaryDto>,
        active: ActiveLayoutsDto,
    },
    Modules {
        modules: Vec<ModuleSummaryDto>,
    },
    Overlays {
        overlays: Vec<OverlaySummaryDto>,
        active_lock: Vec<String>,
    },
    Geometry {
        surfaces: Vec<SurfaceGeometryDto>,
    },
    Panels {
        panels: Vec<PanelRuntimeDto>,
    },
    Plugins {
        plugins: Vec<PluginStatusDto>,
    },
    CaptureResult {
        path: String,
        width: u32,
        height: u32,
        rendered_at: String,
        copied_to_clipboard: bool,
    },
    Batch {
        results: Vec<IpcResponse>,
    },
    Error {
        code: String,
        message: String,
    },
}

impl IpcResponse {
    pub fn ok(message: impl Into<String>) -> Self {
        Self::Ok {
            message: message.into(),
        }
    }

    pub fn error(code: impl Into<String>, message: impl Into<String>) -> Self {
        Self::Error {
            code: code.into(),
            message: message.into(),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn round_trip_agent_report_envelope() {
        let report = AgentReport {
            id: "claude-1".into(),
            title: "Claude Code".into(),
            source: Some("cli".into()),
            status: AgentStatus::Running,
            progress: Some(142.5),
            step: Some("Running unit tests".into()),
            tags: vec!["rust".into()],
            ttl_secs: Some(120),
            owner_pid: None,
            pinned: true,
            started_at: Utc::now(),
            updated_at: Utc::now(),
        }
        .normalized();

        assert_eq!(report.progress, Some(100.0));

        let env = RequestEnvelope::new(IpcRequest::UpsertAgent { agent: report });
        let json = serde_json::to_string(&env).expect("serialize");
        let parsed: RequestEnvelope = serde_json::from_str(&json).expect("deserialize");
        assert_eq!(parsed.version, PROTOCOL_VERSION);
        assert_eq!(parsed, env);
    }

    #[test]
    fn layout_document_unlock_hud_detection_works() {
        let doc_with_hud = LayoutDocument {
            background: None,
            opacity: None,
            padding: [16.0, 16.0],
            scale: None,
            root: LayoutNode::Column {
                spacing: 8.0,
                padding: [0.0, 0.0],
                width: LayoutLength::Fill,
                height: LayoutLength::Fill,
                align: LayoutAlign::Start,
                children: vec![
                    LayoutNode::SlotClock {
                        size: 48.0,
                        show_date: true,
                        show_seconds: true,
                        align: LayoutAlign::Center,
                    },
                    LayoutNode::SlotUnlockHud,
                ],
            },
        };
        assert!(doc_with_hud.contains_unlock_hud());

        let doc_without_hud = LayoutDocument {
            background: None,
            opacity: None,
            padding: [16.0, 16.0],
            scale: None,
            root: LayoutNode::Text {
                content: "No HUD".into(),
                size: 16.0,
                color: None,
                monospace: false,
            },
        };
        assert!(!doc_without_hud.contains_unlock_hud());
    }

    #[test]
    fn pixel_canvas_and_action_button_round_trip() {
        let mut palette = BTreeMap::new();
        palette.insert("g".into(), "#34D399".into());
        let frame = PixelFrame {
            width: 4,
            height: 2,
            bg: Some("#0B101C".into()),
            palette,
            rows: vec!["..g.".into(), "gggg".into()],
        };
        let json = serde_json::to_string(&frame).expect("serialize frame");
        let parsed: PixelFrame = serde_json::from_str(&json).expect("deserialize frame");
        assert_eq!(parsed, frame);

        let node = LayoutNode::PixelCanvas {
            namespace: "busy-coder".into(),
            key: "frame".into(),
            width: LayoutLength::Fill,
            height: LayoutLength::Fixed(120.0),
            on_click_action: Some("pet".into()),
        };
        let node_json = serde_json::to_string(&node).expect("serialize node");
        let node_parsed: LayoutNode = serde_json::from_str(&node_json).expect("deserialize node");
        assert_eq!(node_parsed, node);
    }

    #[test]
    fn matches_pattern_supports_exact_wildcards_and_or_lists() {
        assert!(matches_pattern("claude-472b", "claude-*"));
        assert!(!matches_pattern("codex-99", "claude-*"));
        assert!(matches_pattern("codex-99", "claude-*, codex-*"));
        assert!(matches_pattern("owner", "OWNER"));
        assert!(matches_pattern("deploy-prod-us", "*prod*"));
        assert!(matches_pattern("anything", "*"));
        assert!(matches_pattern("anything", "   "));
    }

    #[test]
    fn panel_spec_normalization_and_permissions_enforce_user_grant_rules() {
        let mut p = PanelSpec::new("Panel Claude!!", "Claude Spotlight");
        p.visibility = PanelVisibility::OnActivity;
        assert_eq!(p.id, "panelclaude");
        assert_eq!(p.visibility, PanelVisibility::OnActivity);
        assert!(PluginPermission::PanelControl.requires_user_grant());
        assert!(PluginPermission::PanelManage.requires_user_grant());
        assert!(!PluginPermission::BusPublish.requires_user_grant());
        assert_eq!(
            PluginPermission::parse("panel.control"),
            Some(PluginPermission::PanelControl)
        );
        assert_eq!(
            PluginPermission::parse("panel.manage"),
            Some(PluginPermission::PanelManage)
        );
    }
}
