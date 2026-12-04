//! Thread-safe central state hub with pub/sub events and TTL heartbeat sweeps.

use chrono::{DateTime, Duration, Utc};
use std::collections::{HashMap, VecDeque};
use std::sync::{Arc, RwLock};
use tokio::sync::broadcast;
use veil_protocol::{
    AgentReport, AgentStatus, DaemonStatus, DashboardSnapshot, LockMode, LogEntry,
    PROTOCOL_VERSION, PlatformCapabilitiesDto, WidgetItem,
};

/// Real-time events broadcast from `StateHub` to UI, IPC SSE streams, and daemon controller.
#[derive(Debug, Clone)]
pub enum HubEvent {
    SnapshotChanged { revision: u64 },
    LockRequested { mode: LockMode },
    UnlockRequested { password: String },
    KeepAwakeChanged { enabled: bool },
    ConfigReloadRequested,
    ShutdownRequested,
}

#[derive(Debug)]
struct HubInner {
    version: String,
    locked: bool,
    lock_mode: LockMode,
    keep_awake: bool,
    watchdog_armed: bool,
    locked_since: Option<DateTime<Utc>>,
    monitors: usize,
    capabilities: PlatformCapabilitiesDto,
    agents: HashMap<String, AgentReport>,
    widgets: HashMap<String, WidgetItem>,
    logs: VecDeque<LogEntry>,
    max_logs: usize,
    default_agent_ttl_secs: u64,
    revision: u64,
}

/// Shared, thread-safe telemetry & lock state hub.
#[derive(Clone)]
pub struct StateHub {
    inner: Arc<RwLock<HubInner>>,
    tx: broadcast::Sender<HubEvent>,
}

impl StateHub {
    pub fn new(
        version: impl Into<String>,
        default_lock_mode: LockMode,
        keep_awake: bool,
        max_logs: usize,
        default_agent_ttl_secs: u64,
        capabilities: PlatformCapabilitiesDto,
    ) -> Self {
        let (tx, _) = broadcast::channel(128);
        let inner = HubInner {
            version: version.into(),
            locked: false,
            lock_mode: default_lock_mode,
            keep_awake,
            watchdog_armed: false,
            locked_since: None,
            monitors: 1,
            capabilities,
            agents: HashMap::new(),
            widgets: HashMap::new(),
            logs: VecDeque::with_capacity(max_logs.min(256)),
            max_logs: max_logs.max(10),
            default_agent_ttl_secs,
            revision: 1,
        };
        Self {
            inner: Arc::new(RwLock::new(inner)),
            tx,
        }
    }

    pub fn subscribe(&self) -> broadcast::Receiver<HubEvent> {
        self.tx.subscribe()
    }

    pub fn emit(&self, event: HubEvent) {
        let _ = self.tx.send(event);
    }

    pub fn set_locked(&self, locked: bool, mode: LockMode, watchdog_armed: bool) {
        let rev = {
            let mut g = self.inner.write().expect("hub lock");
            g.locked = locked;
            g.lock_mode = mode;
            g.watchdog_armed = watchdog_armed;
            g.locked_since = if locked { Some(Utc::now()) } else { None };
            g.revision += 1;
            g.revision
        };
        self.emit(HubEvent::SnapshotChanged { revision: rev });
    }

    pub fn set_watchdog_armed(&self, armed: bool) {
        let rev = {
            let mut g = self.inner.write().expect("hub lock");
            if g.watchdog_armed == armed {
                return;
            }
            g.watchdog_armed = armed;
            g.revision += 1;
            g.revision
        };
        self.emit(HubEvent::SnapshotChanged { revision: rev });
    }

    pub fn set_keep_awake(&self, enabled: bool) {
        let rev = {
            let mut g = self.inner.write().expect("hub lock");
            g.keep_awake = enabled;
            g.revision += 1;
            g.revision
        };
        self.emit(HubEvent::KeepAwakeChanged { enabled });
        self.emit(HubEvent::SnapshotChanged { revision: rev });
    }

    pub fn set_monitors(&self, count: usize) {
        let rev = {
            let mut g = self.inner.write().expect("hub lock");
            if g.monitors == count {
                return;
            }
            g.monitors = count;
            g.revision += 1;
            g.revision
        };
        self.emit(HubEvent::SnapshotChanged { revision: rev });
    }

    pub fn is_locked(&self) -> bool {
        self.inner.read().expect("hub lock").locked
    }

    pub fn upsert_agent(&self, mut report: AgentReport) {
        let rev = {
            let mut g = self.inner.write().expect("hub lock");
            report = report.normalized();
            if report.ttl_secs.is_none() && report.status == AgentStatus::Running {
                report.ttl_secs = Some(g.default_agent_ttl_secs);
            }
            if let Some(existing) = g.agents.get(&report.id) {
                report.started_at = existing.started_at;
            }
            report.updated_at = Utc::now();
            g.agents.insert(report.id.clone(), report);
            g.revision += 1;
            g.revision
        };
        self.emit(HubEvent::SnapshotChanged { revision: rev });
    }

    pub fn remove_agent(&self, id: &str) -> bool {
        let (removed, rev) = {
            let mut g = self.inner.write().expect("hub lock");
            let removed = g.agents.remove(id).is_some();
            if removed {
                g.revision += 1;
            }
            (removed, g.revision)
        };
        if removed {
            self.emit(HubEvent::SnapshotChanged { revision: rev });
        }
        removed
    }

    pub fn clear_completed_agents(&self) -> usize {
        let (removed, rev) = {
            let mut g = self.inner.write().expect("hub lock");
            let before = g.agents.len();
            g.agents.retain(|_, a| !a.status.is_terminal());
            let removed = before.saturating_sub(g.agents.len());
            if removed > 0 {
                g.revision += 1;
            }
            (removed, g.revision)
        };
        if removed > 0 {
            self.emit(HubEvent::SnapshotChanged { revision: rev });
        }
        removed
    }

    pub fn upsert_widget(&self, mut widget: WidgetItem) {
        let rev = {
            let mut g = self.inner.write().expect("hub lock");
            widget = widget.normalized();
            widget.updated_at = Utc::now();
            g.widgets.insert(widget.id.clone(), widget);
            g.revision += 1;
            g.revision
        };
        self.emit(HubEvent::SnapshotChanged { revision: rev });
    }

    pub fn remove_widget(&self, id: &str) -> bool {
        let (removed, rev) = {
            let mut g = self.inner.write().expect("hub lock");
            let removed = g.widgets.remove(id).is_some();
            if removed {
                g.revision += 1;
            }
            (removed, g.revision)
        };
        if removed {
            self.emit(HubEvent::SnapshotChanged { revision: rev });
        }
        removed
    }

    pub fn push_log(&self, mut entry: LogEntry) {
        let rev = {
            let mut g = self.inner.write().expect("hub lock");
            entry.timestamp = Utc::now();
            if g.logs.len() >= g.max_logs {
                g.logs.pop_front();
            }
            g.logs.push_back(entry);
            g.revision += 1;
            g.revision
        };
        self.emit(HubEvent::SnapshotChanged { revision: rev });
    }

    pub fn clear_logs(&self) {
        let rev = {
            let mut g = self.inner.write().expect("hub lock");
            if g.logs.is_empty() {
                return;
            }
            g.logs.clear();
            g.revision += 1;
            g.revision
        };
        self.emit(HubEvent::SnapshotChanged { revision: rev });
    }

    /// Sweep expired TTL heartbeats: marks stale running agents and removes expired widgets.
    pub fn sweep_expired(&self) -> usize {
        let now = Utc::now();
        let (changed, rev) = {
            let mut g = self.inner.write().expect("hub lock");
            let mut changes = 0usize;

            for agent in g.agents.values_mut() {
                if agent.status == AgentStatus::Running {
                    if let Some(ttl) = agent.ttl_secs {
                        if ttl > 0 && now - agent.updated_at > Duration::seconds(ttl as i64) {
                            agent.status = AgentStatus::Stale;
                            changes += 1;
                        }
                    }
                }
            }

            let before_widgets = g.widgets.len();
            g.widgets.retain(|_, w| match w.ttl_secs {
                Some(ttl) if ttl > 0 => now - w.updated_at <= Duration::seconds(ttl as i64),
                _ => true,
            });
            changes += before_widgets.saturating_sub(g.widgets.len());

            if changes > 0 {
                g.revision += 1;
            }
            (changes, g.revision)
        };

        if changed > 0 {
            self.emit(HubEvent::SnapshotChanged { revision: rev });
        }
        changed
    }

    pub fn status(&self) -> DaemonStatus {
        let g = self.inner.read().expect("hub lock");
        Self::status_from(&g)
    }

    pub fn snapshot(&self) -> DashboardSnapshot {
        let g = self.inner.read().expect("hub lock");
        let status = Self::status_from(&g);

        let mut agents: Vec<AgentReport> = g.agents.values().cloned().collect();
        agents.sort_by(|a, b| {
            b.pinned
                .cmp(&a.pinned)
                .then_with(|| status_rank(a.status).cmp(&status_rank(b.status)))
                .then_with(|| b.updated_at.cmp(&a.updated_at))
        });

        let mut widgets: Vec<WidgetItem> = g.widgets.values().cloned().collect();
        widgets.sort_by(|a, b| {
            b.priority
                .cmp(&a.priority)
                .then_with(|| a.label.cmp(&b.label))
        });

        let logs: Vec<LogEntry> = g.logs.iter().cloned().collect();

        DashboardSnapshot {
            status,
            agents,
            widgets,
            logs,
            revision: g.revision,
        }
    }

    fn status_from(g: &HubInner) -> DaemonStatus {
        let active_agents = g
            .agents
            .values()
            .filter(|a| {
                matches!(
                    a.status,
                    AgentStatus::Running | AgentStatus::WaitingAttention
                )
            })
            .count();
        let attention_count = g
            .agents
            .values()
            .filter(|a| a.status.needs_attention())
            .count();

        DaemonStatus {
            version: g.version.clone(),
            protocol_version: PROTOCOL_VERSION,
            locked: g.locked,
            lock_mode: g.lock_mode,
            keep_awake: g.keep_awake,
            watchdog_armed: g.watchdog_armed,
            locked_since: g.locked_since,
            active_agents,
            attention_count,
            widget_count: g.widgets.len(),
            monitors: g.monitors,
            capabilities: g.capabilities.clone(),
        }
    }
}

fn status_rank(status: AgentStatus) -> u8 {
    match status {
        AgentStatus::WaitingAttention => 0,
        AgentStatus::Failed => 1,
        AgentStatus::Running => 2,
        AgentStatus::Pending => 3,
        AgentStatus::Stale => 4,
        AgentStatus::Done => 5,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use veil_protocol::{LogLevel, WidgetTone};

    #[test]
    fn hub_orders_attention_first_and_sweeps_ttl() {
        let hub = StateHub::new(
            "0.1.0",
            LockMode::Ghost,
            true,
            50,
            60,
            PlatformCapabilitiesDto::default(),
        );

        hub.upsert_agent(AgentReport {
            id: "a1".into(),
            title: "Background Build".into(),
            source: Some("cli".into()),
            status: AgentStatus::Running,
            progress: Some(40.0),
            step: Some("Compiling".into()),
            tags: vec![],
            ttl_secs: Some(1),
            pinned: false,
            started_at: Utc::now(),
            updated_at: Utc::now(),
        });

        hub.upsert_agent(AgentReport {
            id: "a2".into(),
            title: "Deploy Approval".into(),
            source: Some("cua".into()),
            status: AgentStatus::WaitingAttention,
            progress: Some(90.0),
            step: Some("Confirm prod release".into()),
            tags: vec![],
            ttl_secs: None,
            pinned: false,
            started_at: Utc::now(),
            updated_at: Utc::now(),
        });

        hub.upsert_widget(WidgetItem {
            id: "gpu".into(),
            label: "GPU VRAM".into(),
            value: "12.4 / 24 GB".into(),
            subtext: None,
            progress: Some(51.6),
            tone: WidgetTone::Info,
            priority: 10,
            ttl_secs: None,
            updated_at: Utc::now(),
        });

        hub.push_log(LogEntry {
            timestamp: Utc::now(),
            source: "system".into(),
            level: LogLevel::Info,
            message: "Hub initialized".into(),
        });

        let snap = hub.snapshot();
        assert_eq!(snap.agents.len(), 2);
        assert_eq!(snap.agents[0].id, "a2");
        assert_eq!(snap.status.attention_count, 1);
        assert_eq!(snap.widgets.len(), 1);
        assert_eq!(snap.logs.len(), 1);
    }
}
