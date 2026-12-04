//! Versioned v1 protocol for Veil IPC, HTTP telemetry, and CLI communication.

use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};

/// Current wire protocol version.
pub const PROTOCOL_VERSION: u32 = 1;

/// Default Windows Named Pipe path / Unix socket filename stem.
pub const DEFAULT_IPC_NAME: &str = "veil-daemon-v1";

/// Default local HTTP telemetry bind address (loopback only).
pub const DEFAULT_HTTP_ADDR: &str = "127.0.0.1:17420";

/// Lifecycle status of a background or computer-use agent task.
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

/// Telemetry payload representing an agent task card on the lock screen.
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

/// Generic declarative widget pushed by external scripts, collectors, or agents.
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

/// Severity for lock screen activity log lines.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum LogLevel {
    #[default]
    Info,
    Success,
    Warn,
    Error,
}

/// Single line shown in the lock screen live log stream.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct LogEntry {
    #[serde(default = "Utc::now")]
    pub timestamp: DateTime<Utc>,
    pub source: String,
    #[serde(default)]
    pub level: LogLevel,
    pub message: String,
}

/// How the lock overlay interacts with underlying GUI / computer-use agents.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum LockMode {
    /// Excluded from screen capture + click-through + `INJECTED` input pass-through.
    /// Ideal when computer-use agents need to see and click the underlying desktop.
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
    #[serde(default)]
    pub notes: Vec<String>,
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
    pub locked_since: Option<DateTime<Utc>>,
    pub active_agents: usize,
    pub attention_count: usize,
    pub widget_count: usize,
    pub monitors: usize,
    pub capabilities: PlatformCapabilitiesDto,
}

/// Full read-only state snapshot consumed by the lock screen renderer and remote viewers.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct DashboardSnapshot {
    pub status: DaemonStatus,
    pub agents: Vec<AgentReport>,
    pub widgets: Vec<WidgetItem>,
    pub logs: Vec<LogEntry>,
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

/// Requests accepted by the Veil daemon.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum IpcRequest {
    Ping,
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
    UpsertAgent {
        agent: AgentReport,
    },
    RemoveAgent {
        id: String,
    },
    ClearCompletedAgents,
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
    ReloadConfig,
    Shutdown,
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
}
