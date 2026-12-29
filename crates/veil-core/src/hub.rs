//! Thread-safe central microkernel Bus & State Hub:
//! - Well-known semantic channels (`std/agents`, `std/widgets`, `std/logs`)
//! - Generic namespaced channels (`custom/<namespace>/<key>`)
//! - Declarative `LayoutDocument` registry with explicit user-arbitrated surface bindings
//! - Live plugin status registry & pub/sub event broadcast

use crate::builtin_layouts::{
    BUILTIN_LOCK_CLOCK, BUILTIN_LOCK_DEFAULT, BUILTIN_MOD_AGENTS, BUILTIN_MOD_STAGE,
    BUILTIN_MOD_WIDGETS, BUILTIN_PANEL_DEFAULT, builtin_layouts, builtin_modules,
    compose_lock_document, compose_panel_document,
};
use crate::config::{
    MonitorLockConfig, SurfaceModuleConfig, default_lock_modules, default_lock_secondary_modules,
    default_panel_modules,
};
use chrono::{DateTime, Duration, Utc};
use std::collections::{BTreeMap, HashMap, VecDeque};
use std::path::PathBuf;
use std::sync::{Arc, Mutex, RwLock};
use std::time::Instant;
use tokio::sync::{broadcast, oneshot};
use veil_protocol::{
    ActiveLayoutsDto, AgentReport, AgentStatus, ChannelEntry, DaemonStatus, DashboardSnapshot,
    HotkeyStatusDto, LayoutDocument, LayoutNode, LayoutRegistration, LayoutSummaryDto, LockMode,
    LogEntry, ModuleRegistration, ModuleScope, ModuleSummaryDto, MonitorRole, MonitorRoleDto,
    OverlayRegistration, OverlaySummaryDto, PROTOCOL_VERSION, PanelControlPatch,
    PanelPromoteTrigger, PanelRuntimeDto, PanelSpec, PanelVisibility, PanelZOrder,
    PlatformCapabilitiesDto, PluginActionKind, PluginPermission, PluginState, PluginStatusDto,
    SurfaceGeometryDto, SurfaceKind, WidgetItem, matches_pattern,
};

/// Post-unlock action requested when prompting for a password while the workspace is locked
/// (e.g. clicking Quit or Control Center from the system tray over Remote Desktop).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum UnlockIntent {
    #[default]
    UnlockOnly,
    OpenManager,
    Quit,
}

/// Origin of an active display-wake request (distinguishes trusted local CLI from rate-limited plugins).
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum WakeSource {
    LocalCli,
    Plugin(String),
}

/// Minimum cooldown enforced between plugin/HTTP `display.wake` requests so no buggy
/// plugin or external script can keep a display permanently lit against Screen Care.
pub const PLUGIN_WAKE_COOLDOWN_SECS: u64 = 60;

/// Real-time events broadcast from `StateHub` to Surface Engine, IPC, and subscribed plugins.
#[derive(Debug, Clone)]
pub enum HubEvent {
    SnapshotChanged {
        revision: u64,
    },
    LockRequested {
        mode: LockMode,
    },
    UnlockRequested {
        password: String,
    },
    RemoteUnlockRequested {
        intent: UnlockIntent,
    },
    KeepAwakeChanged {
        enabled: bool,
    },
    PluginActionRequested {
        id: String,
        action: PluginActionKind,
    },
    PluginUiAction {
        plugin_id: String,
        action: String,
        payload: serde_json::Value,
    },
    OpenManagerRequested,
    PermissionSetupRequested,
    PreviewLockRequested,
    SystemLockRequested,
    PanelsChanged,
    PanelEditToggled {
        id: String,
    },
    PluginGrantChanged {
        plugin_id: String,
        permission: PluginPermission,
        granted: bool,
    },
    HotkeysUpdated {
        lock_hotkey: String,
        panels_hotkey: String,
    },
    ConfigReloadRequested,
    CaptureSurfaceRequested {
        capture_id: Option<u64>,
        surface: SurfaceKind,
        secondary: bool,
        instance_id: Option<String>,
        card_style: bool,
        watermark: bool,
        copy_to_clipboard: bool,
        save: bool,
        out_path: Option<String>,
    },
    DisplayWakeRequested {
        source: WakeSource,
        duration_secs: Option<u64>,
        reset_blackout_timer: bool,
        reason: Option<String>,
    },
    ChannelPublished {
        namespace: String,
        key: String,
    },
    ShutdownRequested,
}

/// Completed GPU capture artifact returned synchronously to IPC callers.
#[derive(Debug, Clone)]
pub struct CaptureOutput {
    pub path: String,
    pub width: u32,
    pub height: u32,
    pub rendered_at: String,
    pub copied_to_clipboard: bool,
}

#[derive(Debug, Clone)]
struct PanelRuntimeEntry {
    spec: PanelSpec,
    manual_visible_override: Option<bool>,
    temporary_z: Option<PanelZOrder>,
    temporary_z_until: Option<DateTime<Utc>>,
    last_activity_at: Option<DateTime<Utc>>,
    expires_at: Option<DateTime<Utc>>,
    editable: bool,
}

impl PanelRuntimeEntry {
    fn from_spec(spec: PanelSpec, now: DateTime<Utc>) -> Self {
        let spec = spec.normalized();
        let expires_at = spec
            .ttl_secs
            .filter(|&s| s > 0)
            .map(|s| now + Duration::seconds(s as i64));
        Self {
            spec,
            manual_visible_override: None,
            temporary_z: None,
            temporary_z_until: None,
            last_activity_at: None,
            expires_at,
            editable: false,
        }
    }
}

#[derive(Debug)]
struct HubInner {
    version: String,
    locked: bool,
    lock_mode: LockMode,
    keep_awake: bool,
    watchdog_armed: bool,
    ui_visible: bool,
    rdp_lock_suspended: bool,
    desktop_session: String,
    locked_since: Option<DateTime<Utc>>,
    monitors: usize,
    monitor_roles: Vec<MonitorRoleDto>,
    capabilities: PlatformCapabilitiesDto,
    agents: HashMap<String, AgentReport>,
    widgets: HashMap<String, WidgetItem>,
    logs: VecDeque<LogEntry>,
    channels: BTreeMap<String, BTreeMap<String, ChannelEntry>>,
    layouts: HashMap<String, LayoutRegistration>,
    modules: HashMap<String, ModuleRegistration>,
    overlays: HashMap<String, OverlayRegistration>,
    active_lock_overlays: Vec<String>,
    geometries: BTreeMap<String, SurfaceGeometryDto>,
    lock_modules: Vec<SurfaceModuleConfig>,
    lock_secondary_modules: Vec<SurfaceModuleConfig>,
    lock_monitors: BTreeMap<String, MonitorLockConfig>,
    panels: Vec<PanelRuntimeEntry>,
    max_panels: usize,
    active_layouts: ActiveLayoutsDto,
    hotkey_status: HotkeyStatusDto,
    plugins: BTreeMap<String, PluginStatusDto>,
    plugin_grants: BTreeMap<String, Vec<PluginPermission>>,
    max_logs: usize,
    default_agent_ttl_secs: u64,
    revision: u64,
    last_plugin_wake_at: Option<Instant>,
}

#[derive(Default)]
struct CaptureWaiters {
    next_id: u64,
    pending: HashMap<u64, oneshot::Sender<Result<CaptureOutput, String>>>,
}

/// Shared, thread-safe telemetry, layout, plugin, and lock state hub.
#[derive(Clone)]
pub struct StateHub {
    inner: Arc<RwLock<HubInner>>,
    tx: broadcast::Sender<HubEvent>,
    capture_waiters: Arc<Mutex<CaptureWaiters>>,
    /// Optional on-disk store for channel entries published with `persist = true`.
    channel_store: Arc<Mutex<Option<PathBuf>>>,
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
        let (tx, _) = broadcast::channel(256);
        let mut layouts = HashMap::new();
        for reg in builtin_layouts() {
            layouts.insert(reg.id.clone(), reg);
        }
        let mut modules = HashMap::new();
        for m in builtin_modules() {
            modules.insert(m.id.clone(), m);
        }

        let inner = HubInner {
            version: version.into(),
            locked: false,
            lock_mode: default_lock_mode,
            keep_awake,
            watchdog_armed: false,
            ui_visible: true,
            rdp_lock_suspended: false,
            desktop_session: "console".into(),
            locked_since: None,
            monitors: 1,
            monitor_roles: Vec::new(),
            capabilities,
            agents: HashMap::new(),
            widgets: HashMap::new(),
            logs: VecDeque::with_capacity(max_logs.min(256)),
            channels: BTreeMap::new(),
            layouts,
            modules,
            overlays: HashMap::new(),
            active_lock_overlays: Vec::new(),
            geometries: BTreeMap::new(),
            lock_modules: default_lock_modules(),
            lock_secondary_modules: default_lock_secondary_modules(),
            lock_monitors: BTreeMap::new(),
            panels: vec![PanelRuntimeEntry::from_spec(
                {
                    let mut p = PanelSpec::new("panel-1", "Panel 1");
                    p.enabled = false;
                    p.modules = default_panel_modules();
                    p
                },
                Utc::now(),
            )],
            max_panels: 8,
            active_layouts: ActiveLayoutsDto {
                lock_primary: BUILTIN_LOCK_DEFAULT.into(),
                lock_secondary: BUILTIN_LOCK_CLOCK.into(),
            },
            hotkey_status: HotkeyStatusDto::default(),
            plugins: BTreeMap::new(),
            plugin_grants: BTreeMap::new(),
            max_logs: max_logs.max(10),
            default_agent_ttl_secs,
            revision: 1,
            last_plugin_wake_at: None,
        };
        Self {
            inner: Arc::new(RwLock::new(inner)),
            tx,
            capture_waiters: Arc::new(Mutex::new(CaptureWaiters::default())),
            channel_store: Arc::new(Mutex::new(None)),
        }
    }

    pub fn subscribe(&self) -> broadcast::Receiver<HubEvent> {
        self.tx.subscribe()
    }

    pub fn emit(&self, event: HubEvent) {
        let _ = self.tx.send(event);
    }

    /// Dispatch a user UI interaction (e.g., clicking a plugin's `ActionButton` or `PixelCanvas`)
    /// to the owning plugin process via `PluginHost`.
    pub fn dispatch_plugin_ui_action(
        &self,
        plugin_id: impl Into<String>,
        action: impl Into<String>,
        payload: serde_json::Value,
    ) {
        self.emit(HubEvent::PluginUiAction {
            plugin_id: plugin_id.into(),
            action: action.into(),
            payload,
        });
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

    pub fn set_rdp_lock_suspended(&self, suspended: bool) {
        let rev = {
            let mut g = self.inner.write().expect("hub lock");
            if g.rdp_lock_suspended == suspended {
                return;
            }
            g.rdp_lock_suspended = suspended;
            g.revision += 1;
            g.revision
        };
        self.emit(HubEvent::SnapshotChanged { revision: rev });
    }

    pub fn set_desktop_session(&self, session: impl Into<String>) {
        let session = session.into();
        let rev = {
            let mut g = self.inner.write().expect("hub lock");
            if g.desktop_session == session {
                return;
            }
            g.desktop_session = session;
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

    pub fn apply_active_layouts(&self, active_layouts: ActiveLayoutsDto) {
        let rev = {
            let mut g = self.inner.write().expect("hub lock");
            g.active_layouts = active_layouts;
            g.revision += 1;
            g.revision
        };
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

    /// Publish the effective per-monitor Lock roles (surfaced by `veil status`).
    pub fn set_monitor_roles(&self, roles: Vec<MonitorRoleDto>) {
        let rev = {
            let mut g = self.inner.write().expect("hub lock");
            if g.monitor_roles == roles {
                return;
            }
            g.monitor_roles = roles;
            g.revision += 1;
            g.revision
        };
        self.emit(HubEvent::SnapshotChanged { revision: rev });
    }

    /// Enable the generic channel persistence mechanism: entries published with `persist = true`
    /// are written to `path` and restored (TTL-aware) on startup. The hub never interprets any
    /// namespace — persistence is purely opt-in per entry.
    pub fn enable_channel_persistence(&self, path: PathBuf) {
        let restored: Vec<ChannelEntry> = std::fs::read_to_string(&path)
            .ok()
            .and_then(|s| serde_json::from_str(&s).ok())
            .unwrap_or_default();
        if let Ok(mut store) = self.channel_store.lock() {
            *store = Some(path);
        }
        if restored.is_empty() {
            return;
        }
        let now = Utc::now();
        let rev = {
            let mut g = self.inner.write().expect("hub lock");
            for mut entry in restored {
                let alive = match entry.ttl_secs {
                    Some(ttl) if ttl > 0 => now - entry.updated_at <= Duration::seconds(ttl as i64),
                    _ => true,
                };
                if !alive {
                    continue;
                }
                entry.persist = true;
                let ns = entry.namespace.clone();
                let key = entry.key.clone();
                g.channels.entry(ns).or_default().insert(key, entry);
            }
            g.revision += 1;
            g.revision
        };
        self.emit(HubEvent::SnapshotChanged { revision: rev });
        self.flush_persisted_channels();
    }

    fn flush_persisted_channels(&self) {
        let Some(path) = self.channel_store.lock().ok().and_then(|s| s.clone()) else {
            return;
        };
        let entries: Vec<ChannelEntry> = {
            let g = self.inner.read().expect("hub lock");
            g.channels
                .values()
                .flat_map(|m| m.values())
                .filter(|e| e.persist)
                .cloned()
                .collect()
        };
        if let Some(dir) = path.parent() {
            let _ = std::fs::create_dir_all(dir);
        }
        if let Ok(json) = serde_json::to_string_pretty(&entries) {
            let tmp = path.with_extension("json.tmp");
            if std::fs::write(&tmp, json).is_ok() {
                let _ = std::fs::rename(&tmp, &path);
            }
        }
    }

    pub fn is_locked(&self) -> bool {
        self.inner.read().expect("hub lock").locked
    }

    pub fn is_rdp_lock_suspended(&self) -> bool {
        self.inner.read().expect("hub lock").rdp_lock_suspended
    }

    // ---- Well-known semantic channels (`std/agents`, `std/widgets`, `std/logs`) ----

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

    /// Remove all agent cards from `std/agents` (including active/waiting/pinned ones).
    pub fn clear_all_agents(&self) -> usize {
        let (removed, rev) = {
            let mut g = self.inner.write().expect("hub lock");
            let removed = g.agents.len();
            if removed > 0 {
                g.agents.clear();
                g.revision += 1;
            }
            (removed, g.revision)
        };
        if removed > 0 {
            self.emit(HubEvent::SnapshotChanged { revision: rev });
        }
        removed
    }

    pub fn revision(&self) -> u64 {
        self.inner.read().expect("hub lock").revision
    }

    /// Register a one-shot waiter for a synchronous GPU screenshot capture request.
    pub fn register_capture_waiter(
        &self,
    ) -> (u64, oneshot::Receiver<Result<CaptureOutput, String>>) {
        let (tx, rx) = oneshot::channel();
        let mut waiters = self.capture_waiters.lock().expect("capture waiters lock");
        waiters.next_id = waiters.next_id.wrapping_add(1).max(1);
        let id = waiters.next_id;
        waiters.pending.insert(id, tx);
        (id, rx)
    }

    /// Resolve a pending GPU screenshot capture waiter (safe to call even if timed out / UI-initiated).
    pub fn complete_capture(&self, capture_id: u64, res: Result<CaptureOutput, String>) {
        if let Some(tx) = self
            .capture_waiters
            .lock()
            .expect("capture waiters lock")
            .pending
            .remove(&capture_id)
        {
            let _ = tx.send(res);
        }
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

    // ---- Generic custom Bus channels (`custom/<namespace>/<key>`) ----

    /// Request an active display wake (software blackout veil + OS display sleep).
    ///
    /// - `WakeSource::LocalCli`: trusted local user invocation; resets the blackout timer when
    ///   `duration_secs` is omitted, or wakes for `duration_secs.clamp(5, 3600)`.
    /// - `WakeSource::Plugin(id)`: subject to a kernel-enforced 60s cooldown and bounded wake
    ///   duration (`5..=300`s; never resets `blackout_after_mins`), returning `Err(retry_after_secs)`
    ///   if called too frequently.
    pub fn request_display_wake(
        &self,
        source: WakeSource,
        duration_secs: Option<u64>,
        reason: Option<String>,
    ) -> Result<String, u64> {
        let now = Instant::now();
        let (effective_duration, reset_blackout_timer) = match &source {
            WakeSource::LocalCli => match duration_secs {
                Some(d) => (Some(d.clamp(5, 3600)), false),
                None => (None, true),
            },
            WakeSource::Plugin(_) => {
                let mut g = self.inner.write().expect("hub lock");
                if let Some(last) = g.last_plugin_wake_at {
                    let elapsed = now.saturating_duration_since(last);
                    let cooldown = std::time::Duration::from_secs(PLUGIN_WAKE_COOLDOWN_SECS);
                    if elapsed < cooldown {
                        let remaining = cooldown.saturating_sub(elapsed).as_secs().max(1);
                        return Err(remaining);
                    }
                }
                g.last_plugin_wake_at = Some(now);
                (duration_secs.map(|d| d.clamp(5, 300)), false)
            }
        };

        self.emit(HubEvent::DisplayWakeRequested {
            source,
            duration_secs: effective_duration,
            reset_blackout_timer,
            reason,
        });

        let summary = match (reset_blackout_timer, effective_duration) {
            (true, _) => "display wake requested (reset blackout timer)".into(),
            (false, Some(secs)) => format!("display wake requested ({secs}s)"),
            (false, None) => "display wake requested (bounded pulse window)".into(),
        };
        Ok(summary)
    }

    pub fn publish_channel(&self, mut entry: ChannelEntry) {
        let (ns_ev, key_ev, rev, persist_dirty) = {
            let mut g = self.inner.write().expect("hub lock");
            entry.updated_at = Utc::now();
            let ns = entry.namespace.clone();
            let key = entry.key.clone();
            let entry_persist = entry.persist;
            let prev_persist = g
                .channels
                .get(&ns)
                .and_then(|m| m.get(&key))
                .is_some_and(|e| e.persist);
            g.channels
                .entry(ns.clone())
                .or_default()
                .insert(key.clone(), entry);
            g.revision += 1;
            (ns, key, g.revision, entry_persist || prev_persist)
        };
        self.emit(HubEvent::ChannelPublished {
            namespace: ns_ev,
            key: key_ev,
        });
        self.emit(HubEvent::SnapshotChanged { revision: rev });
        if persist_dirty {
            self.flush_persisted_channels();
        }
    }

    pub fn remove_channel(&self, namespace: &str, key: &str) -> bool {
        let (removed, rev, persist_dirty) = {
            let mut g = self.inner.write().expect("hub lock");
            let (removed, was_persist) = if let Some(map) = g.channels.get_mut(namespace) {
                let r = map.remove(key);
                if map.is_empty() {
                    g.channels.remove(namespace);
                }
                (r.is_some(), r.is_some_and(|e| e.persist))
            } else {
                (false, false)
            };
            if removed {
                g.revision += 1;
            }
            (removed, g.revision, was_persist)
        };
        if removed {
            self.emit(HubEvent::SnapshotChanged { revision: rev });
        }
        if persist_dirty {
            self.flush_persisted_channels();
        }
        removed
    }

    pub fn clear_channel_namespace(&self, namespace: &str) -> usize {
        let (removed, rev, persist_dirty) = {
            let mut g = self.inner.write().expect("hub lock");
            let taken = g.channels.remove(namespace);
            let persist_dirty = taken
                .as_ref()
                .is_some_and(|m| m.values().any(|e| e.persist));
            let removed = taken.map(|m| m.len()).unwrap_or(0);
            if removed > 0 {
                g.revision += 1;
            }
            (removed, g.revision, persist_dirty)
        };
        if removed > 0 {
            self.emit(HubEvent::SnapshotChanged { revision: rev });
        }
        if persist_dirty {
            self.flush_persisted_channels();
        }
        removed
    }

    // ---- Declarative Layout Registry & Explicit User Arbitration ----

    /// Register a candidate layout from either built-ins or a `layout.provide` plugin.
    /// Registration does NOT hijack the active screen — explicit user binding arbitrates.
    /// Register a layout document. Refuses empty IDs or non-builtin attempts to shadow `builtin:*`.
    pub fn register_layout(&self, layout: LayoutRegistration) -> bool {
        let trimmed = layout.id.trim();
        if trimmed.is_empty()
            || (trimmed.to_ascii_lowercase().starts_with("builtin:")
                && layout.provider != "builtin")
        {
            return false;
        }
        let rev = {
            let mut g = self.inner.write().expect("hub lock");
            g.layouts.insert(layout.id.clone(), layout);
            g.revision += 1;
            g.revision
        };
        self.emit(HubEvent::SnapshotChanged { revision: rev });
        true
    }

    pub fn unregister_layout(&self, id: &str) -> bool {
        if id.starts_with("builtin:") {
            return false;
        }
        let (removed, rev) = {
            let mut g = self.inner.write().expect("hub lock");
            let removed = g.layouts.remove(id).is_some();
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

    pub fn unregister_layouts_by_provider(&self, provider: &str) {
        let (removed, rev) = {
            let mut g = self.inner.write().expect("hub lock");
            let before = g.layouts.len();
            g.layouts
                .retain(|id, reg| id.starts_with("builtin:") || reg.provider != provider);
            let removed = before.saturating_sub(g.layouts.len());
            if removed > 0 {
                g.revision += 1;
            }
            (removed, g.revision)
        };
        if removed > 0 {
            self.emit(HubEvent::SnapshotChanged { revision: rev });
        }
    }

    /// Explicit user arbitration: bind a surface slot to a registered layout ID.
    pub fn set_active_layout(
        &self,
        surface: SurfaceKind,
        monitor_role: MonitorRole,
        layout_id: String,
    ) -> Result<(), String> {
        let rev = {
            let mut g = self.inner.write().expect("hub lock");
            if !g.layouts.contains_key(&layout_id) {
                return Err(format!("layout `{layout_id}` is not registered"));
            }
            match (surface, monitor_role) {
                (SurfaceKind::Lock, MonitorRole::Primary) => {
                    g.active_layouts.lock_primary = layout_id;
                }
                (SurfaceKind::Lock, MonitorRole::Secondary) => {
                    g.active_layouts.lock_secondary = layout_id;
                }
                (SurfaceKind::Lock, MonitorRole::All) => {
                    g.active_layouts.lock_primary = layout_id.clone();
                    g.active_layouts.lock_secondary = layout_id;
                }
                (SurfaceKind::Panel, _) => {
                    return Err(
                        "use `UpsertPanel` / `veil panel set-layout` to bind a layout to a specific Panel instance".into(),
                    );
                }
            }
            g.revision += 1;
            g.revision
        };
        self.emit(HubEvent::SnapshotChanged { revision: rev });
        Ok(())
    }

    /// Resolve the active `LayoutDocument` for a Lock surface, dynamically composing built-in
    /// surfaces from the user's module order/visibility list, and falling back safely to
    /// built-in defaults if a third-party layout plugin crashed or was unloaded.
    pub fn resolve_layout(&self, surface: SurfaceKind, is_primary: bool) -> LayoutDocument {
        match surface {
            SurfaceKind::Lock => self.resolve_lock_layout_for_monitor(None, is_primary),
            SurfaceKind::Panel => {
                let first_id = self
                    .inner
                    .read()
                    .expect("hub lock")
                    .panels
                    .first()
                    .map(|p| p.spec.id.clone());
                if let Some(id) = first_id
                    && let Some(doc) = self.resolve_panel_layout(&id)
                {
                    return doc;
                }
                let g = self.inner.read().expect("hub lock");
                let mut doc = compose_panel_document(&PanelSpec::default(), &g.modules);
                crate::builtin_layouts::expand_slot_modules(&mut doc.root, &g.modules);
                doc
            }
        }
    }

    /// Resolve the lock `LayoutDocument` for a specific physical monitor (supports 1/2/3/4/N
    /// monitors with optional per-monitor overrides + full symmetric `Modular` support on every screen).
    pub fn resolve_lock_layout_for_monitor(
        &self,
        monitor_name: Option<&str>,
        is_primary: bool,
    ) -> LayoutDocument {
        let g = self.inner.read().expect("hub lock");
        let per_mon = monitor_name.and_then(|name| g.lock_monitors.get(name));

        let (preferred_id, fallback_id, modules): (&str, &str, &[SurfaceModuleConfig]) =
            if let Some(ov) = per_mon {
                (
                    ov.layout.as_str(),
                    if is_primary {
                        BUILTIN_LOCK_DEFAULT
                    } else {
                        BUILTIN_LOCK_CLOCK
                    },
                    &ov.modules,
                )
            } else if is_primary {
                (
                    g.active_layouts.lock_primary.as_str(),
                    BUILTIN_LOCK_DEFAULT,
                    &g.lock_modules,
                )
            } else {
                (
                    g.active_layouts.lock_secondary.as_str(),
                    BUILTIN_LOCK_CLOCK,
                    &g.lock_secondary_modules,
                )
            };

        let effective_id = if g.layouts.contains_key(preferred_id) {
            preferred_id
        } else {
            fallback_id
        };

        let mut doc = match effective_id {
            BUILTIN_LOCK_DEFAULT => compose_lock_document(modules, &g.modules),
            other => g
                .layouts
                .get(other)
                .map(|r| r.document.clone())
                .unwrap_or_else(|| compose_lock_document(modules, &g.modules)),
        };
        crate::builtin_layouts::expand_slot_modules(&mut doc.root, &g.modules);
        doc
    }

    pub fn set_lock_secondary_modules(&self, modules: Vec<SurfaceModuleConfig>) {
        let rev = {
            let mut g = self.inner.write().expect("hub lock");
            g.lock_secondary_modules = modules;
            g.revision += 1;
            g.revision
        };
        self.emit(HubEvent::SnapshotChanged { revision: rev });
    }

    pub fn set_lock_monitors(&self, monitors: BTreeMap<String, MonitorLockConfig>) {
        let rev = {
            let mut g = self.inner.write().expect("hub lock");
            g.lock_monitors = monitors;
            g.revision += 1;
            g.revision
        };
        self.emit(HubEvent::SnapshotChanged { revision: rev });
    }

    /// Return the effective active lock layout ID for a monitor (override if set, else Primary/Secondary default).
    pub fn lock_layout_for_monitor(&self, monitor_name: Option<&str>, is_primary: bool) -> String {
        let g = self.inner.read().expect("hub lock");
        if let Some(ov) = monitor_name.and_then(|n| g.lock_monitors.get(n)) {
            return ov.layout.clone();
        }
        if is_primary {
            g.active_layouts.lock_primary.clone()
        } else {
            g.active_layouts.lock_secondary.clone()
        }
    }

    /// Return the normalized ordered module list for a specific lock monitor.
    pub fn lock_modules_for_monitor(
        &self,
        monitor_name: Option<&str>,
        is_primary: bool,
    ) -> Vec<SurfaceModuleConfig> {
        let g = self.inner.read().expect("hub lock");
        let saved = if let Some(ov) = monitor_name.and_then(|n| g.lock_monitors.get(n)) {
            &ov.modules
        } else if is_primary {
            &g.lock_modules
        } else {
            &g.lock_secondary_modules
        };
        normalize_module_list(saved, &g.modules)
    }

    // ---- Composable Surface Modules Registry & User Ordering ----

    /// Register a composable surface module from Veil built-ins or a `layout.provide` plugin.
    pub fn register_module(&self, module: ModuleRegistration) {
        let rev = {
            let mut g = self.inner.write().expect("hub lock");
            g.modules.insert(module.id.clone(), module);
            g.revision += 1;
            g.revision
        };
        self.emit(HubEvent::SnapshotChanged { revision: rev });
    }

    pub fn unregister_modules_by_provider(&self, provider: &str) {
        let (removed, rev) = {
            let mut g = self.inner.write().expect("hub lock");
            let before = g.modules.len();
            g.modules
                .retain(|id, reg| id.starts_with("builtin:") || reg.provider != provider);
            let removed = before.saturating_sub(g.modules.len());
            if removed > 0 {
                g.revision += 1;
            }
            (removed, g.revision)
        };
        if removed > 0 {
            self.emit(HubEvent::SnapshotChanged { revision: rev });
        }
    }

    /// Return all registered composable modules (built-ins first, then plugin modules alphabetically).
    pub fn list_modules(&self) -> Vec<ModuleSummaryDto> {
        let g = self.inner.read().expect("hub lock");
        let mut list: Vec<ModuleSummaryDto> = g
            .modules
            .values()
            .map(|m| ModuleSummaryDto {
                id: m.id.clone(),
                name: m.name.clone(),
                description: m.description.clone(),
                provider: m.provider.clone(),
            })
            .collect();
        list.sort_by(|a, b| {
            let a_bi = a.provider == "builtin";
            let b_bi = b.provider == "builtin";
            b_bi.cmp(&a_bi).then_with(|| a.id.cmp(&b.id))
        });
        list
    }

    // ---- Full-screen transparent Surface Overlays (`[[overlays]]`) ----

    pub fn register_overlay(&self, reg: OverlayRegistration) {
        let rev = {
            let mut g = self.inner.write().expect("hub lock");
            g.overlays.insert(reg.id.clone(), reg);
            g.revision += 1;
            g.revision
        };
        self.emit(HubEvent::SnapshotChanged { revision: rev });
    }

    pub fn unregister_overlays_by_provider(&self, provider: &str) {
        let rev = {
            let mut g = self.inner.write().expect("hub lock");
            let before = g.overlays.len();
            g.overlays.retain(|_, o| o.provider != provider);
            if g.overlays.len() == before {
                return;
            }
            g.revision += 1;
            g.revision
        };
        self.emit(HubEvent::SnapshotChanged { revision: rev });
    }

    pub fn list_overlays(&self) -> (Vec<OverlaySummaryDto>, Vec<String>) {
        let g = self.inner.read().expect("hub lock");
        let mut list: Vec<OverlaySummaryDto> = g
            .overlays
            .values()
            .map(|o| OverlaySummaryDto {
                id: o.id.clone(),
                name: o.name.clone(),
                description: o.description.clone(),
                provider: o.provider.clone(),
                surface: o.surface,
            })
            .collect();
        list.sort_by(|a, b| a.id.cmp(&b.id));
        (list, g.active_lock_overlays.clone())
    }

    pub fn set_lock_overlays(&self, active: Vec<String>) {
        let rev = {
            let mut g = self.inner.write().expect("hub lock");
            if g.active_lock_overlays == active {
                return;
            }
            g.active_lock_overlays = active;
            g.revision += 1;
            g.revision
        };
        self.emit(HubEvent::SnapshotChanged { revision: rev });
    }

    pub fn active_lock_overlay_registrations(&self) -> Vec<OverlayRegistration> {
        let g = self.inner.read().expect("hub lock");
        g.active_lock_overlays
            .iter()
            .filter_map(|id| g.overlays.get(id).cloned())
            .collect()
    }

    // ---- Live rendered card/module spatial geometry (`custom/veil/geometry` & `GetGeometry`) ----

    /// Update the live rendered anchor bounding boxes for a surface window and publish
    /// a delta snapshot onto `custom/veil/geometry/<surface>:<monitor>`.
    pub fn update_surface_geometry(&self, dto: SurfaceGeometryDto) {
        let key = format!("{}:{}", dto.surface, dto.monitor);
        let value = serde_json::to_value(&dto).unwrap_or(serde_json::Value::Null);
        let rev = {
            let mut g = self.inner.write().expect("hub lock");
            if g.geometries.get(&key) == Some(&dto) {
                return;
            }
            g.geometries.insert(key.clone(), dto);
            g.channels.entry("veil".into()).or_default().insert(
                format!("geometry:{key}"),
                ChannelEntry {
                    namespace: "veil".into(),
                    key: format!("geometry:{key}"),
                    value,
                    ttl_secs: None,
                    updated_at: Utc::now(),
                    persist: false,
                },
            );
            g.revision += 1;
            g.revision
        };
        self.emit(HubEvent::SnapshotChanged { revision: rev });
    }

    /// Publish a privacy-preserving, delta-only semantic hover event (`anchor_id`, `anchor_kind`,
    /// `pressed` — NEVER raw cursor coordinates) onto kernel-owned `custom/veil/hover:<surface>:<monitor>`.
    pub fn update_surface_hover(
        &self,
        surface: &str,
        monitor: &str,
        anchor_id: Option<&str>,
        anchor_kind: Option<&str>,
        pressed: bool,
    ) {
        let key = format!("hover:{surface}:{monitor}");
        let value = serde_json::json!({
            "surface": surface,
            "monitor": monitor,
            "anchor_id": anchor_id,
            "anchor_kind": anchor_kind,
            "pressed": pressed,
        });
        let rev = {
            let mut g = self.inner.write().expect("hub lock");
            if let Some(existing) = g.channels.get("veil").and_then(|m| m.get(&key))
                && existing.value == value
            {
                return;
            }
            g.channels.entry("veil".into()).or_default().insert(
                key.clone(),
                ChannelEntry {
                    namespace: "veil".into(),
                    key,
                    value,
                    ttl_secs: None,
                    updated_at: Utc::now(),
                    persist: false,
                },
            );
            g.revision += 1;
            g.revision
        };
        self.emit(HubEvent::SnapshotChanged { revision: rev });
    }

    pub fn remove_surface_geometry(&self, surface: &str, monitor: &str) {
        let key = format!("{surface}:{monitor}");
        let rev = {
            let mut g = self.inner.write().expect("hub lock");
            let removed_geo = g.geometries.remove(&key).is_some();
            let mut removed_chan = false;
            if let Some(map) = g.channels.get_mut("veil") {
                removed_chan |= map.remove(&format!("geometry:{key}")).is_some();
                removed_chan |= map.remove(&format!("hover:{key}")).is_some();
                if map.is_empty() {
                    g.channels.remove("veil");
                }
            }
            if !removed_geo && !removed_chan {
                return;
            }
            g.revision += 1;
            g.revision
        };
        self.emit(HubEvent::SnapshotChanged { revision: rev });
    }

    pub fn list_geometries(&self) -> Vec<SurfaceGeometryDto> {
        let g = self.inner.read().expect("hub lock");
        g.geometries.values().cloned().collect()
    }

    /// Update the ordered module list for Lock Screen and trigger instant live layout re-composition.
    pub fn set_lock_modules(&self, modules: Vec<SurfaceModuleConfig>) {
        let rev = {
            let mut g = self.inner.write().expect("hub lock");
            g.lock_modules = modules;
            g.revision += 1;
            g.revision
        };
        self.emit(HubEvent::SnapshotChanged { revision: rev });
    }

    /// Return the normalized ordered module list for Lock Screen.
    pub fn lock_modules(&self) -> Vec<SurfaceModuleConfig> {
        let g = self.inner.read().expect("hub lock");
        normalize_module_list(&g.lock_modules, &g.modules)
    }

    pub fn list_layouts(&self) -> (Vec<LayoutSummaryDto>, ActiveLayoutsDto) {
        let g = self.inner.read().expect("hub lock");
        let mut list: Vec<LayoutSummaryDto> = g
            .layouts
            .values()
            .map(|r| LayoutSummaryDto {
                id: r.id.clone(),
                name: r.name.clone(),
                provider: r.provider.clone(),
                surface: r.surface,
                monitor_role: r.monitor_role,
            })
            .collect();
        list.sort_by(|a, b| a.id.cmp(&b.id));
        (list, g.active_layouts.clone())
    }

    // ---- Plugin Registry ----

    pub fn upsert_plugin_status(&self, status: PluginStatusDto) {
        let rev = {
            let mut g = self.inner.write().expect("hub lock");
            g.plugins.insert(status.id.clone(), status);
            g.revision += 1;
            g.revision
        };
        self.emit(HubEvent::SnapshotChanged { revision: rev });
    }

    pub fn list_plugins(&self) -> Vec<PluginStatusDto> {
        let g = self.inner.read().expect("hub lock");
        g.plugins.values().cloned().collect()
    }

    // ---- User-Granted High-Capability Plugin Permissions ----

    pub fn set_plugin_grants(&self, grants: BTreeMap<String, Vec<PluginPermission>>) {
        let rev = {
            let mut g = self.inner.write().expect("hub lock");
            g.plugin_grants = grants;
            let grants_copy = g.plugin_grants.clone();
            for (pid, status) in g.plugins.iter_mut() {
                status.granted_permissions = grants_copy.get(pid).cloned().unwrap_or_default();
            }
            g.revision += 1;
            g.revision
        };
        self.emit(HubEvent::SnapshotChanged { revision: rev });
    }

    pub fn plugin_grants(&self, plugin_id: &str) -> Vec<PluginPermission> {
        self.inner
            .read()
            .expect("hub lock")
            .plugin_grants
            .get(plugin_id)
            .cloned()
            .unwrap_or_default()
    }

    pub fn set_plugin_grant(&self, plugin_id: &str, perm: PluginPermission, granted: bool) {
        let rev = {
            let mut g = self.inner.write().expect("hub lock");
            let entry = g.plugin_grants.entry(plugin_id.to_string()).or_default();
            if granted {
                if !entry.contains(&perm) {
                    entry.push(perm);
                }
            } else {
                entry.retain(|&p| p != perm);
                if entry.is_empty() {
                    g.plugin_grants.remove(plugin_id);
                }
            }
            let updated = g.plugin_grants.get(plugin_id).cloned().unwrap_or_default();
            if let Some(status) = g.plugins.get_mut(plugin_id) {
                status.granted_permissions = updated;
            }
            g.revision += 1;
            g.revision
        };
        self.emit(HubEvent::PluginGrantChanged {
            plugin_id: plugin_id.to_string(),
            permission: perm,
            granted,
        });
        self.emit(HubEvent::SnapshotChanged { revision: rev });
    }

    // ---- Unified Unlocked Multi-Instance Panels & Declarative Routing ----

    /// Load/synchronize persisted Panels from config while retaining live ephemeral panels and
    /// active runtime promotion/activity timers for matching panel IDs.
    pub fn sync_panels_from_config(&self, specs: Vec<PanelSpec>, max_panels: usize) {
        let now = Utc::now();
        let rev = {
            let mut g = self.inner.write().expect("hub lock");
            g.max_panels = max_panels.clamp(1, 32);
            let mut existing_by_id: HashMap<String, PanelRuntimeEntry> =
                g.panels.drain(..).map(|e| (e.spec.id.clone(), e)).collect();

            let mut next = Vec::new();
            let mut seen = std::collections::HashSet::new();
            for raw in specs {
                let norm = raw.normalized();
                if !seen.insert(norm.id.clone()) {
                    continue;
                }
                let mut entry = if let Some(mut prev) = existing_by_id.remove(&norm.id) {
                    prev.spec = norm;
                    prev.manual_visible_override = None;
                    prev
                } else {
                    PanelRuntimeEntry::from_spec(norm, now)
                };
                if entry.spec.ephemeral {
                    entry.spec.ephemeral = false;
                }
                next.push(entry);
            }
            // Keep still-valid ephemeral panels alive across config reloads.
            for (_, leftover) in existing_by_id {
                if leftover.spec.ephemeral && leftover.expires_at.is_none_or(|exp| exp > now) {
                    next.push(leftover);
                }
            }
            g.panels = next;
            publish_panels_topology_locked(&mut g, now);
            g.revision += 1;
            g.revision
        };
        self.emit(HubEvent::PanelsChanged);
        self.emit(HubEvent::SnapshotChanged { revision: rev });
    }

    /// Return all non-ephemeral panel specs suitable for persisting into `config.toml`.
    pub fn persisted_panels(&self) -> Vec<PanelSpec> {
        let g = self.inner.read().expect("hub lock");
        g.panels
            .iter()
            .filter(|p| !p.spec.ephemeral)
            .map(|p| p.spec.clone())
            .collect()
    }

    /// Return the live evaluated topology of all unlocked Panels.
    pub fn list_panels(&self) -> Vec<PanelRuntimeDto> {
        let now = Utc::now();
        let g = self.inner.read().expect("hub lock");
        g.panels
            .iter()
            .map(|e| panel_entry_to_dto(e, &g, now))
            .collect()
    }

    pub fn get_panel(&self, id: &str) -> Option<PanelRuntimeDto> {
        self.get_panel_at(id, Utc::now())
    }

    pub fn get_panel_at(&self, id: &str, now: DateTime<Utc>) -> Option<PanelRuntimeDto> {
        let g = self.inner.read().expect("hub lock");
        let target = id.trim().to_ascii_lowercase();
        g.panels
            .iter()
            .find(|e| e.spec.id == target)
            .map(|e| panel_entry_to_dto(e, &g, now))
    }

    /// Resolve the GPU `LayoutDocument` for a specific unlocked Panel instance.
    pub fn resolve_panel_layout(&self, id: &str) -> Option<LayoutDocument> {
        let g = self.inner.read().expect("hub lock");
        let target = id.trim().to_ascii_lowercase();
        let entry = g.panels.iter().find(|e| e.spec.id == target)?;
        let mut doc = match entry.spec.layout.as_str() {
            BUILTIN_PANEL_DEFAULT => compose_panel_document(&entry.spec, &g.modules),
            other => g
                .layouts
                .get(other)
                .map(|r| r.document.clone())
                .unwrap_or_else(|| compose_panel_document(&entry.spec, &g.modules)),
        };
        crate::builtin_layouts::expand_slot_modules(&mut doc.root, &g.modules);
        Some(doc)
    }

    /// Create or update an unlocked Panel instance.
    /// When `from_plugin` is true, protects panels that disallow plugin control and enforces `max_panels`.
    pub fn upsert_panel(
        &self,
        spec: PanelSpec,
        from_plugin: bool,
    ) -> Result<PanelRuntimeDto, String> {
        let now = Utc::now();
        let (dto, rev) = {
            let mut g = self.inner.write().expect("hub lock");
            let mut norm = spec.normalized();
            if let Some(pos) = g.panels.iter().position(|e| e.spec.id == norm.id) {
                if from_plugin && !g.panels[pos].spec.allow_plugin_control {
                    return Err(format!(
                        "panel `{}` does not allow plugin control (`allow_plugin_control = false`)",
                        norm.id
                    ));
                }
                g.panels[pos].spec = norm.clone();
                g.panels[pos].manual_visible_override = None;
                g.panels[pos].expires_at = norm
                    .ttl_secs
                    .filter(|&s| s > 0)
                    .map(|s| now + Duration::seconds(s as i64));
                let dto = panel_entry_to_dto(&g.panels[pos], &g, now);
                publish_panels_topology_locked(&mut g, now);
                g.revision += 1;
                (dto, g.revision)
            } else {
                if g.panels.len() >= g.max_panels {
                    return Err(format!(
                        "panel limit reached ({}); raise `surfaces.max_panels` in config.toml or remove an existing panel",
                        g.max_panels
                    ));
                }
                if from_plugin {
                    // Plugin-created panels default to ephemeral unless explicitly persisted by the user.
                    norm.ephemeral = true;
                }
                let entry = PanelRuntimeEntry::from_spec(norm, now);
                let dto = panel_entry_to_dto(&entry, &g, now);
                g.panels.push(entry);
                publish_panels_topology_locked(&mut g, now);
                g.revision += 1;
                (dto, g.revision)
            }
        };
        self.emit(HubEvent::PanelsChanged);
        self.emit(HubEvent::SnapshotChanged { revision: rev });
        Ok(dto)
    }

    /// Remove an unlocked Panel instance by ID.
    pub fn remove_panel(&self, id: &str, from_plugin: bool) -> Result<(), String> {
        let now = Utc::now();
        let rev = {
            let mut g = self.inner.write().expect("hub lock");
            let target = id.trim().to_ascii_lowercase();
            let Some(pos) = g.panels.iter().position(|e| e.spec.id == target) else {
                return Err(format!("panel `{target}` not found"));
            };
            if from_plugin && !g.panels[pos].spec.allow_plugin_control {
                return Err(format!(
                    "panel `{target}` does not allow plugin control (`allow_plugin_control = false`)"
                ));
            }
            g.panels.remove(pos);
            publish_panels_topology_locked(&mut g, now);
            g.revision += 1;
            g.revision
        };
        self.emit(HubEvent::PanelsChanged);
        self.emit(HubEvent::SnapshotChanged { revision: rev });
        Ok(())
    }

    /// Dismiss all ephemeral (one-off / AI-pushed) Panels while leaving user-persisted Panels untouched.
    pub fn clear_ephemeral_panels(&self) -> usize {
        let now = Utc::now();
        let (removed, rev) = {
            let mut g = self.inner.write().expect("hub lock");
            let before = g.panels.len();
            g.panels.retain(|e| !e.spec.ephemeral);
            let removed = before.saturating_sub(g.panels.len());
            if removed == 0 {
                return 0;
            }
            publish_panels_topology_locked(&mut g, now);
            g.revision += 1;
            (removed, g.revision)
        };
        self.emit(HubEvent::PanelsChanged);
        self.emit(HubEvent::SnapshotChanged { revision: rev });
        removed
    }

    /// Apply an imperative `PanelControlPatch` (show/hide, Z-order promotion/demotion, move/resize).
    pub fn control_panel(
        &self,
        id: &str,
        patch: PanelControlPatch,
        from_plugin: bool,
    ) -> Result<PanelRuntimeDto, String> {
        let now = Utc::now();
        let (dto, rev) = {
            let mut g = self.inner.write().expect("hub lock");
            let target = id.trim().to_ascii_lowercase();
            let Some(idx) = g.panels.iter().position(|e| e.spec.id == target) else {
                return Err(format!("panel `{target}` not found"));
            };
            if from_plugin && !g.panels[idx].spec.allow_plugin_control {
                return Err(format!(
                    "panel `{target}` does not allow plugin control (`allow_plugin_control = false`)"
                ));
            }
            let entry = &mut g.panels[idx];
            if let Some(enabled) = patch.enabled {
                entry.spec.enabled = enabled;
                entry.manual_visible_override = None;
            }
            if let Some(visible) = patch.visible {
                if entry.spec.visibility == PanelVisibility::Manual {
                    entry.spec.enabled = visible;
                    entry.manual_visible_override = None;
                } else {
                    entry.manual_visible_override = Some(visible);
                }
                if visible {
                    entry.last_activity_at = Some(now);
                }
            }
            if let Some(z) = patch.z_order {
                if let Some(dur) = patch.duration_secs.filter(|&d| d > 0) {
                    entry.temporary_z = Some(z);
                    entry.temporary_z_until = Some(now + Duration::seconds(dur.min(3600) as i64));
                } else {
                    entry.spec.base_z = z;
                    entry.temporary_z = None;
                    entry.temporary_z_until = None;
                }
            }
            if let Some(x) = patch.x {
                entry.spec.x = Some(x);
            }
            if let Some(y) = patch.y {
                entry.spec.y = Some(y);
            }
            if let Some(w) = patch.width {
                entry.spec.width = w.clamp(220, 2400);
            }
            if let Some(h) = patch.height {
                entry.spec.height = h.clamp(120, 1600);
            }
            if let Some(op) = patch.opacity {
                entry.spec.opacity = op.clamp(0.4, 1.0);
            }
            if let Some(ct) = patch.click_through {
                entry.spec.click_through = ct;
            }
            if let Some(ce) = patch.capture_excluded {
                entry.spec.capture_excluded = ce;
            }
            if let Some(title) = patch.title
                && !title.trim().is_empty()
            {
                entry.spec.title = title.trim().to_string();
            }
            let dto = panel_entry_to_dto(&g.panels[idx], &g, now);
            publish_panels_topology_locked(&mut g, now);
            g.revision += 1;
            (dto, g.revision)
        };
        self.emit(HubEvent::PanelsChanged);
        self.emit(HubEvent::SnapshotChanged { revision: rev });
        Ok(dto)
    }

    pub fn set_panel_editable(&self, id: &str, editable: bool) -> bool {
        let now = Utc::now();
        let changed = {
            let mut g = self.inner.write().expect("hub lock");
            let target = id.trim().to_ascii_lowercase();
            let Some(entry) = g.panels.iter_mut().find(|e| e.spec.id == target) else {
                return false;
            };
            if entry.editable == editable {
                return false;
            }
            entry.editable = editable;
            publish_panels_topology_locked(&mut g, now);
            g.revision += 1;
            true
        };
        if changed {
            self.emit(HubEvent::PanelsChanged);
        }
        changed
    }

    /// Toggle a single panel visible/hidden by ID (used by tray menu and per-panel hotkeys).
    /// Returns the new target visibility (`Some(true)` = shown, `Some(false)` = hidden).
    pub fn toggle_panel(&self, id: &str) -> Option<bool> {
        let now = Utc::now();
        let (target_on, rev) = {
            let mut g = self.inner.write().expect("hub lock");
            let idx = g.panels.iter().position(|e| e.spec.id == id)?;
            let currently_visible = compute_panel_visible(&g.panels[idx], &g, now);
            let target_on = !currently_visible;
            g.panels[idx].spec.enabled = target_on;
            g.panels[idx].manual_visible_override = None;
            publish_panels_topology_locked(&mut g, now);
            g.revision += 1;
            (target_on, g.revision)
        };
        self.emit(HubEvent::PanelsChanged);
        self.emit(HubEvent::SnapshotChanged { revision: rev });
        Some(target_on)
    }

    /// Toggle all panels visible/hidden together (`panels_hotkey`, default `Ctrl+Alt+P`).
    /// Returns the new target visibility (`true` = shown, `false` = hidden).
    pub fn toggle_all_panels(&self) -> bool {
        let now = Utc::now();
        let (target_on, rev) = {
            let mut g = self.inner.write().expect("hub lock");
            let any_visible = g.panels.iter().any(|e| compute_panel_visible(e, &g, now));
            let target_on = !any_visible;
            for e in g.panels.iter_mut() {
                e.spec.enabled = target_on;
                e.manual_visible_override = None;
            }
            publish_panels_topology_locked(&mut g, now);
            g.revision += 1;
            (target_on, g.revision)
        };
        self.emit(HubEvent::PanelsChanged);
        self.emit(HubEvent::SnapshotChanged { revision: rev });
        target_on
    }

    /// Evaluate declarative `OnActivity` visibility, `promote_on` Z-order elevation,
    /// temporary Z-order decay, and ephemeral panel TTL expiration.
    /// Returns `true` if any panel state changed.
    pub fn tick_panels(&self) -> bool {
        self.tick_panels_at(Utc::now())
    }

    /// Deterministic timestamped variant of [`Self::tick_panels`] (ideal for unit tests).
    pub fn tick_panels_at(&self, now: DateTime<Utc>) -> bool {
        let (changed, rev) = {
            let mut g = self.inner.write().expect("hub lock");
            let mut changed = false;

            // 1. Expire TTL ephemeral panels.
            let before_len = g.panels.len();
            g.panels
                .retain(|e| !e.spec.ephemeral || e.expires_at.is_none_or(|exp| exp > now));
            if g.panels.len() != before_len {
                changed = true;
            }

            // 2. Evaluate declarative Bus/agent signals and temporary Z-order decay.
            let prev_states: Vec<(String, bool, PanelZOrder)> = g
                .panels
                .iter()
                .map(|e| {
                    (
                        e.spec.id.clone(),
                        compute_panel_visible(e, &g, now),
                        compute_panel_z(e, now),
                    )
                })
                .collect();

            let signals: Vec<PanelSignals> = g
                .panels
                .iter()
                .map(|e| evaluate_panel_signals(&e.spec, &g))
                .collect();

            for (entry, sig) in g.panels.iter_mut().zip(signals) {
                // Expire finished temporary Z-order overrides.
                if let Some(until) = entry.temporary_z_until
                    && now >= until
                {
                    entry.temporary_z = None;
                    entry.temporary_z_until = None;
                    changed = true;
                }
                if sig.has_activity {
                    entry.last_activity_at = Some(now);
                    // Clear an old manual hide override once fresh activity arrives on OnActivity panels?
                    // Respect manual_visible_override until cleared or until idle passes.
                }
                let should_promote = entry.spec.promote_on.iter().any(|trig| match trig {
                    PanelPromoteTrigger::Attention => sig.has_attention,
                    PanelPromoteTrigger::Failed => sig.has_failed,
                    PanelPromoteTrigger::Spotlight => sig.has_spotlight,
                    PanelPromoteTrigger::AnyActivity => sig.has_activity,
                });
                if should_promote && entry.spec.base_z != PanelZOrder::Topmost {
                    let hold = entry.spec.demote_after_secs.max(5) as i64;
                    entry.temporary_z = Some(PanelZOrder::Topmost);
                    entry.temporary_z_until = Some(now + Duration::seconds(hold));
                }
            }

            let next_states: Vec<(String, bool, PanelZOrder)> = g
                .panels
                .iter()
                .map(|e| {
                    (
                        e.spec.id.clone(),
                        compute_panel_visible(e, &g, now),
                        compute_panel_z(e, now),
                    )
                })
                .collect();
            if prev_states != next_states {
                changed = true;
            }

            if changed {
                publish_panels_topology_locked(&mut g, now);
                g.revision += 1;
            }
            (changed, g.revision)
        };
        if changed {
            self.emit(HubEvent::PanelsChanged);
            self.emit(HubEvent::SnapshotChanged { revision: rev });
        }
        changed
    }

    pub fn set_hotkey_status(&self, status: HotkeyStatusDto) {
        let rev = {
            let mut g = self.inner.write().expect("hub lock");
            g.hotkey_status = status;
            g.revision += 1;
            g.revision
        };
        self.emit(HubEvent::SnapshotChanged { revision: rev });
    }

    pub fn hotkey_status(&self) -> HotkeyStatusDto {
        self.inner.read().expect("hub lock").hotkey_status.clone()
    }

    // ---- TTL Sweep & Snapshots ----

    /// Sweep expired TTL heartbeats across agents, widgets, and custom channels.
    pub fn sweep_expired(&self) -> usize {
        let now = Utc::now();
        let mut expired_persisted = false;
        let (changed, rev) = {
            let mut g = self.inner.write().expect("hub lock");
            let mut changes = 0usize;

            let before_agents = g.agents.len();
            g.agents
                .retain(|_, agent| agent.owner_pid.is_none_or(is_pid_alive));
            changes += before_agents.saturating_sub(g.agents.len());

            for agent in g.agents.values_mut() {
                if agent.status == AgentStatus::Running
                    && let Some(ttl) = agent.ttl_secs
                    && ttl > 0
                    && now - agent.updated_at > Duration::seconds(ttl as i64)
                {
                    agent.status = AgentStatus::Stale;
                    changes += 1;
                }
            }

            let before_widgets = g.widgets.len();
            g.widgets.retain(|_, w| match w.ttl_secs {
                Some(ttl) if ttl > 0 => now - w.updated_at <= Duration::seconds(ttl as i64),
                _ => true,
            });
            changes += before_widgets.saturating_sub(g.widgets.len());

            for entries in g.channels.values_mut() {
                let before = entries.len();
                entries.retain(|_, e| {
                    let alive = match e.ttl_secs {
                        Some(ttl) if ttl > 0 => now - e.updated_at <= Duration::seconds(ttl as i64),
                        _ => true,
                    };
                    if !alive && e.persist {
                        expired_persisted = true;
                    }
                    alive
                });
                changes += before.saturating_sub(entries.len());
            }
            g.channels.retain(|_, entries| !entries.is_empty());

            if changes > 0 {
                g.revision += 1;
            }
            (changes, g.revision)
        };

        if changed > 0 {
            self.emit(HubEvent::SnapshotChanged { revision: rev });
        }
        if expired_persisted {
            self.flush_persisted_channels();
        }
        changed
    }

    pub fn set_ui_visible(&self, visible: bool) {
        // Fast path: avoid acquiring a write lock on every high-frequency UI message when unchanged.
        if self.inner.read().expect("hub lock").ui_visible == visible {
            return;
        }
        let rev = {
            let mut g = self.inner.write().expect("hub lock");
            if g.ui_visible == visible {
                return;
            }
            g.ui_visible = visible;
            g.revision = g.revision.saturating_add(1);
            g.revision
        };
        // Wake subscribed visual plugins promptly when transitioning visible so animations resume
        // with zero perceived delay.
        if visible {
            let _ = self.tx.send(HubEvent::SnapshotChanged { revision: rev });
        }
    }

    pub fn ui_visible(&self) -> bool {
        self.inner.read().expect("hub lock").ui_visible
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
        let channels = g.channels.clone();

        DashboardSnapshot {
            status,
            agents,
            widgets,
            logs,
            channels,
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
        let active_plugins = g
            .plugins
            .values()
            .filter(|p| matches!(p.state, PluginState::Running | PluginState::StaticLoaded))
            .count();

        let now = Utc::now();
        let panels_total = g.panels.len();
        let panels_visible = g
            .panels
            .iter()
            .filter(|p| compute_panel_visible(p, g, now))
            .count();

        DaemonStatus {
            version: g.version.clone(),
            protocol_version: PROTOCOL_VERSION,
            locked: g.locked,
            lock_mode: g.lock_mode,
            keep_awake: g.keep_awake,
            watchdog_armed: g.watchdog_armed,
            panels_visible,
            panels_total,
            locked_since: g.locked_since,
            active_agents,
            attention_count,
            widget_count: g.widgets.len(),
            channel_namespaces: g.channels.len(),
            registered_layouts: g.layouts.len(),
            active_plugins,
            monitors: g.monitors,
            monitor_roles: g.monitor_roles.clone(),
            active_layouts: g.active_layouts.clone(),
            capabilities: g.capabilities.clone(),
            ui_visible: g.ui_visible,
            rdp_lock_suspended: g.rdp_lock_suspended,
            desktop_session: g.desktop_session.clone(),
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

#[derive(Debug, Default, Clone, Copy)]
struct PanelSignals {
    has_activity: bool,
    has_attention: bool,
    has_failed: bool,
    has_spotlight: bool,
}

fn scope_matches_agent(agent: &AgentReport, scope: &ModuleScope) -> bool {
    if let Some(src) = scope
        .agent_source
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        && !matches_pattern(agent.source.as_deref().unwrap_or(""), src)
    {
        return false;
    }
    if let Some(prefix) = scope
        .agent_id_prefix
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
    {
        let pat = if prefix.contains('*') || prefix.contains(',') {
            prefix.to_string()
        } else {
            format!("{prefix}*")
        };
        if !matches_pattern(&agent.id, &pat) {
            return false;
        }
    }
    if let Some(tag) = scope
        .agent_tag
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        && !agent.tags.iter().any(|t| matches_pattern(t, tag))
    {
        return false;
    }
    true
}

fn default_channel_ns_for_node(node: &LayoutNode) -> Option<&str> {
    match node {
        LayoutNode::SlotStage { namespace, .. }
        | LayoutNode::SlotChannelFeed { namespace, .. }
        | LayoutNode::SlotChannelView { namespace, .. }
        | LayoutNode::TerminalFeed { namespace, .. } => Some(namespace.as_str()),
        LayoutNode::Ticker { namespace, .. } => namespace.as_deref(),
        LayoutNode::Column { children, .. }
        | LayoutNode::Row { children, .. }
        | LayoutNode::BentoGrid { children, .. }
        | LayoutNode::Carousel { children, .. } => {
            children.iter().find_map(default_channel_ns_for_node)
        }
        LayoutNode::Card { child, .. }
        | LayoutNode::Scroll { child, .. }
        | LayoutNode::Anchor { child, .. } => default_channel_ns_for_node(child),
        _ => None,
    }
}

fn evaluate_panel_signals(spec: &PanelSpec, g: &HubInner) -> PanelSignals {
    let mut sig = PanelSignals::default();
    for m in spec.modules.iter().filter(|m| m.enabled) {
        match m.id.as_str() {
            BUILTIN_MOD_AGENTS => {
                for a in g
                    .agents
                    .values()
                    .filter(|a| scope_matches_agent(a, &m.scope))
                {
                    if matches!(
                        a.status,
                        AgentStatus::Pending
                            | AgentStatus::Running
                            | AgentStatus::WaitingAttention
                            | AgentStatus::Failed
                    ) {
                        sig.has_activity = true;
                    }
                    if a.status == AgentStatus::WaitingAttention {
                        sig.has_attention = true;
                    }
                    if a.status == AgentStatus::Failed {
                        sig.has_failed = true;
                    }
                }
            }
            BUILTIN_MOD_WIDGETS => {
                let prefix = m
                    .scope
                    .widget_id_prefix
                    .as_deref()
                    .map(str::trim)
                    .filter(|s| !s.is_empty());
                if g.widgets.values().any(|w| {
                    prefix.is_none_or(|p| {
                        let pat = if p.contains('*') || p.contains(',') {
                            p.to_string()
                        } else {
                            format!("{p}*")
                        };
                        matches_pattern(&w.id, &pat)
                    })
                }) {
                    sig.has_activity = true;
                }
            }
            other => {
                let ns_opt = m
                    .scope
                    .namespace
                    .as_deref()
                    .map(str::trim)
                    .filter(|s| !s.is_empty())
                    .or_else(|| {
                        if other == BUILTIN_MOD_STAGE {
                            Some("stage")
                        } else {
                            g.modules
                                .get(other)
                                .and_then(|reg| default_channel_ns_for_node(&reg.node))
                        }
                    });
                if let Some(ns) = ns_opt
                    && let Some(entries) = g.channels.get(ns)
                {
                    let key_filter = m
                        .scope
                        .key_filter
                        .as_deref()
                        .map(str::trim)
                        .filter(|s| !s.is_empty());
                    for (key, entry) in entries {
                        if let Some(pat) = key_filter
                            && !matches_pattern(key, pat)
                        {
                            continue;
                        }
                        sig.has_activity = true;
                        if let Some(obj) = entry.value.as_object() {
                            if obj
                                .get("spotlight")
                                .and_then(|v| v.as_bool())
                                .unwrap_or(false)
                                || obj.get("pinned").and_then(|v| v.as_bool()).unwrap_or(false)
                            {
                                sig.has_spotlight = true;
                            }
                            let tone = obj.get("tone").and_then(|v| v.as_str()).unwrap_or("");
                            let badge = obj.get("badge").and_then(|v| v.as_str()).unwrap_or("");
                            if tone.eq_ignore_ascii_case("warn")
                                || badge.to_ascii_uppercase().contains("ATTENTION")
                            {
                                sig.has_attention = true;
                            }
                            if tone.eq_ignore_ascii_case("danger")
                                || badge.to_ascii_uppercase().contains("FAIL")
                            {
                                sig.has_failed = true;
                            }
                        }
                    }
                }
            }
        }
    }
    sig
}

fn compute_panel_z(entry: &PanelRuntimeEntry, now: DateTime<Utc>) -> PanelZOrder {
    if let (Some(z), Some(until)) = (entry.temporary_z, entry.temporary_z_until)
        && now < until
    {
        return z;
    }
    entry.spec.base_z
}

fn compute_panel_visible(entry: &PanelRuntimeEntry, g: &HubInner, now: DateTime<Utc>) -> bool {
    if let Some(ov) = entry.manual_visible_override {
        return ov;
    }
    match entry.spec.visibility {
        PanelVisibility::Always => true,
        PanelVisibility::Manual => entry.spec.enabled,
        PanelVisibility::OnActivity => {
            if !entry.spec.enabled {
                return false;
            }
            let sig = evaluate_panel_signals(&entry.spec, g);
            if sig.has_activity {
                return true;
            }
            if let Some(last) = entry.last_activity_at {
                let hold = entry.spec.demote_after_secs as i64;
                if hold > 0 && (now - last).num_seconds() < hold {
                    return true;
                }
            }
            false
        }
    }
}

fn panel_entry_to_dto(
    entry: &PanelRuntimeEntry,
    g: &HubInner,
    now: DateTime<Utc>,
) -> PanelRuntimeDto {
    let sig = evaluate_panel_signals(&entry.spec, g);
    let visible = compute_panel_visible(entry, g, now);
    let effective_z = compute_panel_z(entry, now);
    let temporary_z_remaining_secs = entry
        .temporary_z_until
        .filter(|&until| until > now)
        .map(|until| (until - now).num_seconds().max(0) as u64);
    let ttl_remaining_secs = entry
        .expires_at
        .filter(|&exp| exp > now)
        .map(|exp| (exp - now).num_seconds().max(0) as u64);
    PanelRuntimeDto {
        spec: entry.spec.clone(),
        visible,
        effective_z,
        temporary_z_remaining_secs,
        ttl_remaining_secs,
        has_matching_activity: sig.has_activity,
        editable: entry.editable,
    }
}

fn publish_panels_topology_locked(g: &mut HubInner, now: DateTime<Utc>) {
    let dtos: Vec<PanelRuntimeDto> = g
        .panels
        .iter()
        .map(|e| panel_entry_to_dto(e, g, now))
        .collect();
    if let Ok(value) = serde_json::to_value(&dtos) {
        g.channels.entry("veil".to_string()).or_default().insert(
            "panels".to_string(),
            ChannelEntry {
                namespace: "veil".into(),
                key: "panels".into(),
                value,
                ttl_secs: None,
                updated_at: now,
                persist: false,
            },
        );
    }
}

fn normalize_module_list(
    saved: &[SurfaceModuleConfig],
    registry: &HashMap<String, ModuleRegistration>,
) -> Vec<SurfaceModuleConfig> {
    let mut out: Vec<SurfaceModuleConfig> = Vec::new();
    let mut seen_ids = std::collections::HashSet::new();
    let mut seen_slots = std::collections::HashSet::new();
    let mut ordinals: HashMap<&str, usize> = HashMap::new();
    for entry in saved {
        if !registry.contains_key(&entry.id) {
            continue;
        }
        let ord = ordinals.entry(entry.id.as_str()).or_insert(0);
        let slot = entry.effective_slot_id(*ord);
        *ord += 1;
        if seen_slots.insert(slot) {
            seen_ids.insert(entry.id.clone());
            out.push(entry.clone());
        }
    }
    let mut extras: Vec<&ModuleRegistration> = registry
        .values()
        .filter(|m| !seen_ids.contains(&m.id))
        .collect();
    extras.sort_by(|a, b| {
        let a_bi = a.provider == "builtin";
        let b_bi = b.provider == "builtin";
        b_bi.cmp(&a_bi).then_with(|| a.id.cmp(&b.id))
    });
    for m in extras {
        let mut entry = SurfaceModuleConfig::new(&m.id);
        entry.enabled = false;
        out.push(entry);
    }
    out
}

/// Check whether an OS process ID is still alive.
/// Used by `StateHub::sweep_expired()` to immediately prune `AgentReport` cards whose
/// owning agent process has exited (even before `ttl_secs` elapses).
fn is_pid_alive(pid: u32) -> bool {
    if pid <= 1 {
        return true;
    }
    #[cfg(target_os = "windows")]
    {
        unsafe extern "system" {
            fn OpenProcess(
                desired_access: u32,
                inherit_handle: i32,
                process_id: u32,
            ) -> *mut core::ffi::c_void;
            fn GetExitCodeProcess(handle: *mut core::ffi::c_void, exit_code: *mut u32) -> i32;
            fn CloseHandle(handle: *mut core::ffi::c_void) -> i32;
            fn GetLastError() -> u32;
        }
        const PROCESS_QUERY_LIMITED_INFORMATION: u32 = 0x1000;
        const STILL_ACTIVE: u32 = 259;
        const ERROR_ACCESS_DENIED: u32 = 5;

        let handle = unsafe { OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, 0, pid) };
        if handle.is_null() {
            return unsafe { GetLastError() } == ERROR_ACCESS_DENIED;
        }
        let mut code: u32 = 0;
        let ok = unsafe { GetExitCodeProcess(handle, &mut code) } != 0;
        unsafe { CloseHandle(handle) };
        ok && code == STILL_ACTIVE
    }
    #[cfg(unix)]
    {
        unsafe extern "C" {
            fn kill(pid: i32, sig: i32) -> i32;
        }
        let rc = unsafe { kill(pid as i32, 0) };
        if rc == 0 {
            return true;
        }
        // EPERM (1) means the process exists but belongs to another user.
        std::io::Error::last_os_error().raw_os_error() == Some(1)
    }
    #[cfg(not(any(target_os = "windows", unix)))]
    {
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use veil_protocol::{LayoutNode, LogLevel, WidgetTone};

    #[test]
    fn per_monitor_n_screen_lock_resolution_supports_independent_modular_and_presets() {
        let hub = StateHub::new(
            "0.1.5",
            LockMode::Ghost,
            true,
            50,
            60,
            PlatformCapabilitiesDto::default(),
        );
        // Primary stays builtin:lock-default; Secondary default is builtin:lock-clock;
        // Monitor 2 uses Modular with only widgets enabled; Monitor 3 uses builtin:lock-blackout;
        // Monitor 4 has no override -> inherits Secondary default (builtin:lock-clock).
        let mut overrides = BTreeMap::new();
        overrides.insert(
            r"\\.\DISPLAY2".into(),
            MonitorLockConfig {
                layout: BUILTIN_LOCK_DEFAULT.into(),
                modules: vec![SurfaceModuleConfig::new(crate::BUILTIN_MOD_WIDGETS)],
            },
        );
        overrides.insert(
            r"\\.\DISPLAY3".into(),
            MonitorLockConfig {
                layout: crate::BUILTIN_LOCK_BLACKOUT.into(),
                modules: default_lock_secondary_modules(),
            },
        );
        hub.set_lock_monitors(overrides);

        assert_eq!(
            hub.lock_layout_for_monitor(Some(r"\\.\DISPLAY1"), true),
            BUILTIN_LOCK_DEFAULT
        );
        assert_eq!(
            hub.lock_layout_for_monitor(Some(r"\\.\DISPLAY2"), false),
            BUILTIN_LOCK_DEFAULT
        );
        assert_eq!(
            hub.lock_layout_for_monitor(Some(r"\\.\DISPLAY3"), false),
            crate::BUILTIN_LOCK_BLACKOUT
        );
        assert_eq!(
            hub.lock_layout_for_monitor(Some(r"\\.\DISPLAY4"), false),
            BUILTIN_LOCK_CLOCK
        );

        let d2_mods = hub.lock_modules_for_monitor(Some(r"\\.\DISPLAY2"), false);
        assert!(
            d2_mods
                .iter()
                .any(|m| m.id == crate::BUILTIN_MOD_WIDGETS && m.enabled)
        );
        let d2_doc = hub.resolve_lock_layout_for_monitor(Some(r"\\.\DISPLAY2"), false);
        let d3_doc = hub.resolve_lock_layout_for_monitor(Some(r"\\.\DISPLAY3"), false);
        assert_ne!(d2_doc, d3_doc);
    }

    #[test]
    fn hub_orders_attention_first_and_supports_custom_channels() {
        let hub = StateHub::new(
            "0.2.0",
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
            ttl_secs: Some(60),
            owner_pid: None,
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
            owner_pid: None,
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

        hub.publish_channel(ChannelEntry {
            namespace: "agent-radar".into(),
            key: "detected_count".into(),
            value: serde_json::json!(3),
            ttl_secs: None,
            updated_at: Utc::now(),
            persist: false,
        });

        hub.push_log(LogEntry {
            timestamp: Utc::now(),
            source: "system".into(),
            level: LogLevel::Info,
            message: "Hub initialized".into(),
        });

        let snap = hub.snapshot();
        assert_eq!(snap.agents[0].id, "a2");
        assert_eq!(snap.status.attention_count, 1);
        assert_eq!(snap.status.channel_namespaces, 1);
        assert_eq!(snap.channels["agent-radar"]["detected_count"].value, 3);
    }

    #[test]
    fn layout_registration_does_not_hijack_until_explicitly_arbitrated() {
        let hub = StateHub::new(
            "0.2.0",
            LockMode::Ghost,
            true,
            50,
            60,
            PlatformCapabilitiesDto::default(),
        );

        let custom_doc = LayoutDocument {
            background: None,
            opacity: None,
            padding: [12.0, 12.0],
            scale: None,
            root: LayoutNode::Text {
                content: "Custom Plugin Layout".into(),
                size: 20.0,
                color: None,
                monospace: false,
            },
        };

        hub.register_layout(LayoutRegistration {
            id: "plugin-a:minimal".into(),
            name: "Minimal".into(),
            provider: "plugin-a".into(),
            surface: SurfaceKind::Lock,
            monitor_role: MonitorRole::Primary,
            document: custom_doc.clone(),
        });

        // Must remain on builtin:lock-default until user explicitly switches.
        assert_ne!(hub.resolve_layout(SurfaceKind::Lock, true), custom_doc);

        hub.set_active_layout(
            SurfaceKind::Lock,
            MonitorRole::Primary,
            "plugin-a:minimal".into(),
        )
        .expect("bind layout");
        assert_eq!(hub.resolve_layout(SurfaceKind::Lock, true), custom_doc);

        // Unregistering falls back safely to builtin default.
        hub.unregister_layouts_by_provider("plugin-a");
        assert_ne!(hub.resolve_layout(SurfaceKind::Lock, true), custom_doc);
    }

    #[test]
    fn composable_surface_modules_reorder_and_inject_plugin_fragments() {
        let hub = StateHub::new(
            "0.2.0",
            LockMode::Ghost,
            true,
            50,
            60,
            PlatformCapabilitiesDto::default(),
        );

        hub.register_module(ModuleRegistration {
            id: "pet:stage".into(),
            name: "Pet Stage".into(),
            description: "Pixel pet".into(),
            provider: "pet".into(),
            node: LayoutNode::Text {
                content: "PET_FRAGMENT".into(),
                size: 14.0,
                color: None,
                monospace: true,
            },
        });

        // Newly registered plugin module appears as disabled at the end of lock_modules.
        let lock_mods = hub.lock_modules();
        assert!(lock_mods.iter().any(|m| m.id == "pet:stage" && !m.enabled));

        // User enables and promotes `pet:stage` to #1, above `builtin:widgets` and hiding `builtin:agents`.
        hub.set_lock_modules(vec![
            SurfaceModuleConfig::new("pet:stage"),
            SurfaceModuleConfig::new("builtin:widgets"),
            {
                let mut m = SurfaceModuleConfig::new("builtin:agents");
                m.enabled = false;
                m
            },
        ]);

        let doc = hub.resolve_layout(SurfaceKind::Lock, true);
        let serialized = serde_json::to_string(&doc).expect("serialize");
        assert!(serialized.contains("PET_FRAGMENT"));
        assert!(serialized.contains("slot_widget_grid"));
        assert!(!serialized.contains("slot_agent_list"));
    }

    #[test]
    fn display_wake_enforces_plugin_cooldown_and_bounds_while_local_cli_resets() {
        let hub = StateHub::new(
            "0.2.6",
            LockMode::Ghost,
            true,
            50,
            60,
            PlatformCapabilitiesDto::default(),
        );
        let mut rx = hub.subscribe();

        // 1. First plugin wake succeeds and clamps excessive duration to 300s (never resets timer).
        let msg = hub
            .request_display_wake(
                WakeSource::Plugin("http-gateway".into()),
                Some(9999),
                Some("urgent alert".into()),
            )
            .expect("first plugin wake allowed");
        assert!(msg.contains("300s"));
        match rx.try_recv().expect("wake event") {
            HubEvent::DisplayWakeRequested {
                duration_secs,
                reset_blackout_timer,
                ..
            } => {
                assert_eq!(duration_secs, Some(300));
                assert!(!reset_blackout_timer);
            }
            other => panic!("unexpected event: {other:?}"),
        }

        // 2. Immediate second plugin wake is rate-limited with retry_after_secs > 0.
        let retry = hub
            .request_display_wake(WakeSource::Plugin("http-gateway".into()), Some(60), None)
            .expect_err("second plugin wake should hit cooldown");
        assert!(retry > 0 && retry <= PLUGIN_WAKE_COOLDOWN_SECS);

        // 3. Trusted LocalCli is never blocked by plugin cooldown and resets blackout timer when duration is None.
        let cli_msg = hub
            .request_display_wake(WakeSource::LocalCli, None, None)
            .expect("local cli wake allowed");
        assert!(cli_msg.contains("reset blackout timer"));
        match rx.try_recv().expect("cli wake event") {
            HubEvent::DisplayWakeRequested {
                duration_secs,
                reset_blackout_timer,
                ..
            } => {
                assert_eq!(duration_secs, None);
                assert!(reset_blackout_timer);
            }
            other => panic!("unexpected event: {other:?}"),
        }
    }

    #[test]
    fn surface_hover_channel_is_delta_only_and_cleans_up_with_geometry() {
        let hub = StateHub::new(
            "0.2.7",
            LockMode::Ghost,
            true,
            50,
            60,
            PlatformCapabilitiesDto::default(),
        );
        let rev0 = hub.revision();
        hub.update_surface_hover(
            "lock",
            "DISPLAY1",
            Some("builtin:agents"),
            Some("module"),
            false,
        );
        let rev1 = hub.revision();
        assert_eq!(rev1, rev0 + 1);

        // Identical hover state does NOT bump revision or spam Bus subscribers.
        hub.update_surface_hover(
            "lock",
            "DISPLAY1",
            Some("builtin:agents"),
            Some("module"),
            false,
        );
        assert_eq!(hub.revision(), rev1);

        // Changing pressed state updates cleanly.
        hub.update_surface_hover(
            "lock",
            "DISPLAY1",
            Some("builtin:agents"),
            Some("module"),
            true,
        );
        let snap = hub.snapshot();
        let entry = &snap.channels["veil"]["hover:lock:DISPLAY1"];
        assert_eq!(entry.value["anchor_id"], "builtin:agents");
        assert_eq!(entry.value["pressed"], true);
        assert!(entry.value.get("x").is_none() && entry.value.get("y").is_none());

        // Closing the window removes both geometry:* and hover:*.
        hub.remove_surface_geometry("lock", "DISPLAY1");
        assert!(!hub.snapshot().channels.contains_key("veil"));
    }

    #[test]
    fn panel_on_activity_promote_demote_and_ttl_lifecycle() {
        let hub = StateHub::new(
            "0.2.11",
            LockMode::Ghost,
            true,
            50,
            60,
            PlatformCapabilitiesDto::default(),
        );
        let t0 = Utc::now();

        // 1. Auto-pop panel scoped ONLY to `claude-*` stage keys.
        let mut pop = PanelSpec::new("panel-claude", "Claude Spotlight");
        pop.visibility = PanelVisibility::OnActivity;
        pop.promote_on = vec![
            PanelPromoteTrigger::Attention,
            PanelPromoteTrigger::Failed,
            PanelPromoteTrigger::Spotlight,
            PanelPromoteTrigger::AnyActivity,
        ];
        pop.demote_after_secs = 10;
        pop.modules = vec![SurfaceModuleConfig {
            id: BUILTIN_MOD_STAGE.into(),
            enabled: true,
            slot_id: Some("stage-claude".into()),
            scope: ModuleScope {
                key_filter: Some("claude-*".into()),
                ..Default::default()
            },
        }];

        // 2. Bottom panel that promotes to Topmost on Attention for `codex-*` agents.
        let mut desk = PanelSpec::new("panel-codex", "Codex Board");
        desk.base_z = PanelZOrder::Bottom;
        desk.promote_on = vec![PanelPromoteTrigger::Attention, PanelPromoteTrigger::Failed];
        desk.demote_after_secs = 15;
        desk.modules = vec![SurfaceModuleConfig {
            id: BUILTIN_MOD_AGENTS.into(),
            enabled: true,
            slot_id: None,
            scope: ModuleScope {
                agent_id_prefix: Some("codex".into()),
                ..Default::default()
            },
        }];

        hub.sync_panels_from_config(vec![pop, desk], 8);

        // Initially: pop is hidden (no claude-* activity), desk is visible at Bottom.
        assert!(!hub.get_panel("panel-claude").unwrap().visible);
        let d0 = hub.get_panel("panel-codex").unwrap();
        assert!(d0.visible);
        assert_eq!(d0.effective_z, PanelZOrder::Bottom);

        // Publish an UNRELATED stage key (`codex-1`) -> must NOT wake `panel-claude`.
        hub.publish_channel(ChannelEntry {
            namespace: "stage".into(),
            key: "codex-1".into(),
            value: serde_json::json!({"title": "Codex", "text": "Building", "spotlight": true}),
            ttl_secs: Some(60),
            updated_at: t0,
            persist: false,
        });
        hub.tick_panels_at(t0);
        assert!(!hub.get_panel("panel-claude").unwrap().visible);

        // Publish matching `claude-abc` stage key -> `panel-claude` pops visible!
        hub.publish_channel(ChannelEntry {
            namespace: "stage".into(),
            key: "claude-abc".into(),
            value: serde_json::json!({"title": "Claude", "text": "Needs approval", "spotlight": true}),
            ttl_secs: Some(60),
            updated_at: t0,
            persist: false,
        });
        hub.tick_panels_at(t0);
        assert!(hub.get_panel("panel-claude").unwrap().visible);

        // Remove stage key; within demote_after_secs (5s) still visible; after 12s hides cleanly.
        hub.remove_channel("stage", "claude-abc");
        let t5 = t0 + Duration::seconds(5);
        hub.tick_panels_at(t5);
        assert!(hub.get_panel_at("panel-claude", t5).unwrap().visible);
        let t12 = t0 + Duration::seconds(12);
        hub.tick_panels_at(t12);
        assert!(!hub.get_panel_at("panel-claude", t12).unwrap().visible);

        // Trigger WaitingAttention on `codex-worker-1` -> `panel-codex` dynamically promotes to Topmost!
        hub.upsert_agent(AgentReport {
            id: "codex-worker-1".into(),
            source: Some("codex".into()),
            title: "Codex".into(),
            status: AgentStatus::WaitingAttention,
            progress: None,
            step: None,
            tags: vec![],
            ttl_secs: Some(120),
            owner_pid: None,
            pinned: false,
            started_at: t0,
            updated_at: t0,
        });
        let t13 = t0 + Duration::seconds(13);
        hub.tick_panels_at(t13);
        assert_eq!(
            hub.get_panel_at("panel-codex", t13).unwrap().effective_z,
            PanelZOrder::Topmost
        );

        // Mark agent Done -> after demote_after_secs (15s), `panel-codex` sinks back to Bottom!
        hub.remove_agent("codex-worker-1");
        let t30 = t0 + Duration::seconds(30);
        hub.tick_panels_at(t30);
        assert_eq!(
            hub.get_panel_at("panel-codex", t30).unwrap().effective_z,
            PanelZOrder::Bottom
        );

        // Ephemeral TTL panel auto-expires cleanly.
        let mut eph = PanelSpec::new("dyn-temp", "Temp Agent");
        eph.ttl_secs = Some(20);
        let created = hub.upsert_panel(eph, true).expect("plugin upsert");
        assert!(created.spec.ephemeral);
        assert!(hub.get_panel("dyn-temp").is_some());
        hub.tick_panels_at(Utc::now() + Duration::seconds(30));
        assert!(hub.get_panel("dyn-temp").is_none());
    }

    #[test]
    fn panel_plugin_control_respects_allow_flag_and_duplicate_module_slots() {
        let hub = StateHub::new(
            "0.3.0",
            LockMode::Ghost,
            true,
            50,
            60,
            PlatformCapabilitiesDto::default(),
        );
        let mut locked_panel = PanelSpec::new("owner-only", "Owner Board");
        locked_panel.allow_plugin_control = false;
        locked_panel.modules = vec![
            SurfaceModuleConfig {
                id: BUILTIN_MOD_STAGE.into(),
                enabled: true,
                slot_id: Some("stage-a".into()),
                scope: ModuleScope {
                    title: Some("Agent A".into()),
                    key_filter: Some("agent-a*".into()),
                    ..Default::default()
                },
            },
            SurfaceModuleConfig {
                id: BUILTIN_MOD_STAGE.into(),
                enabled: true,
                slot_id: Some("stage-b".into()),
                scope: ModuleScope {
                    title: Some("Agent B".into()),
                    key_filter: Some("agent-b*".into()),
                    ..Default::default()
                },
            },
        ];
        hub.sync_panels_from_config(vec![locked_panel], 2);

        // Plugin cannot control or remove a protected panel, while local IPC still can.
        let patch = PanelControlPatch {
            visible: Some(false),
            ..Default::default()
        };
        assert!(
            hub.control_panel("owner-only", patch.clone(), true)
                .is_err()
        );
        assert!(hub.remove_panel("owner-only", true).is_err());
        assert!(hub.control_panel("owner-only", patch, false).is_ok());

        // Duplicate `builtin:stage` mounts both render as distinct Anchor slots in the resolved doc.
        let doc = hub.resolve_panel_layout("owner-only").expect("panel doc");
        let serialized = serde_json::to_string(&doc).expect("json");
        assert!(serialized.contains("\"stage-a\""));
        assert!(serialized.contains("\"stage-b\""));
        assert!(serialized.contains("\"agent-a*\""));
        assert!(serialized.contains("\"agent-b*\""));
    }

    #[test]
    fn slot_module_expands_with_anchor_and_scope() {
        let hub = StateHub::new(
            "0.7.0",
            LockMode::Ghost,
            true,
            50,
            60,
            PlatformCapabilitiesDto::default(),
        );
        hub.register_module(ModuleRegistration {
            id: "demo:banner".into(),
            name: "Demo Banner".into(),
            description: "Demo".into(),
            provider: "demo".into(),
            node: LayoutNode::SlotChannelFeed {
                namespace: "notice".into(),
                key_filter: None,
                title: Some("DEFAULT".into()),
                empty_text: None,
                max_items: 4,
                hero_size: 20.0,
                item_size: 14.0,
            },
        });
        hub.register_layout(LayoutRegistration {
            id: "demo:standalone".into(),
            name: "Standalone".into(),
            provider: "demo".into(),
            surface: SurfaceKind::Lock,
            monitor_role: MonitorRole::Primary,
            document: LayoutDocument {
                background: None,
                opacity: None,
                padding: [12.0, 12.0],
                scale: Some(1.25),
                root: LayoutNode::Column {
                    spacing: 8.0,
                    padding: [0.0, 0.0],
                    width: veil_protocol::LayoutLength::Fill,
                    height: veil_protocol::LayoutLength::Fill,
                    align: veil_protocol::LayoutAlign::Start,
                    children: vec![
                        LayoutNode::SlotModule {
                            id: "demo:banner".into(),
                            scope: Some(ModuleScope {
                                title: Some("CUSTOM".into()),
                                ..Default::default()
                            }),
                        },
                        LayoutNode::SlotModule {
                            id: "missing:module".into(),
                            scope: None,
                        },
                    ],
                },
            },
        });
        hub.set_active_layout(
            SurfaceKind::Lock,
            MonitorRole::Primary,
            "demo:standalone".into(),
        )
        .expect("activate");

        let resolved = hub.resolve_lock_layout_for_monitor(None, true);
        assert_eq!(resolved.scale, Some(1.25));
        let LayoutNode::Column { children, .. } = resolved.root else {
            panic!("expected column");
        };
        assert_eq!(children.len(), 2);
        match &children[0] {
            LayoutNode::Anchor { id, kind, child } => {
                assert_eq!(id, "demo:banner");
                assert_eq!(kind, "module");
                match child.as_ref() {
                    LayoutNode::SlotChannelFeed { title, .. } => {
                        assert_eq!(title.as_deref(), Some("CUSTOM"));
                    }
                    other => panic!("expected SlotChannelFeed, got {other:?}"),
                }
            }
            other => panic!("expected Anchor, got {other:?}"),
        }
        assert!(matches!(children[1], LayoutNode::Spacer { .. }));
    }

    #[test]
    fn persisted_channel_entries_survive_hub_restart_and_respect_ttl() {
        let dir =
            std::env::temp_dir().join(format!("veil-hub-persist-test-{}", std::process::id()));
        let _ = std::fs::create_dir_all(&dir);
        let path = dir.join("persisted-channels.json");
        let _ = std::fs::remove_file(&path);

        let hub1 = StateHub::new(
            "0.7.0",
            LockMode::Ghost,
            true,
            50,
            60,
            PlatformCapabilitiesDto::default(),
        );
        hub1.enable_channel_persistence(path.clone());
        hub1.publish_channel(ChannelEntry {
            namespace: "any-plugin".into(),
            key: "kept".into(),
            value: serde_json::json!({ "text": "hello" }),
            ttl_secs: Some(3600),
            updated_at: Utc::now(),
            persist: true,
        });
        hub1.publish_channel(ChannelEntry {
            namespace: "any-plugin".into(),
            key: "ephemeral".into(),
            value: serde_json::json!({ "text": "temp" }),
            ttl_secs: None,
            updated_at: Utc::now(),
            persist: false,
        });
        // Append an already-expired persisted entry on disk to verify restore-time TTL filtering.
        let mut on_disk: Vec<ChannelEntry> =
            serde_json::from_str(&std::fs::read_to_string(&path).expect("read persisted"))
                .expect("parse persisted");
        on_disk.push(ChannelEntry {
            namespace: "any-plugin".into(),
            key: "expired".into(),
            value: serde_json::json!({ "text": "old" }),
            ttl_secs: Some(1),
            updated_at: Utc::now() - chrono::Duration::seconds(60),
            persist: true,
        });
        std::fs::write(&path, serde_json::to_string(&on_disk).expect("serialize"))
            .expect("write persisted");

        let hub2 = StateHub::new(
            "0.7.0",
            LockMode::Ghost,
            true,
            50,
            60,
            PlatformCapabilitiesDto::default(),
        );
        hub2.enable_channel_persistence(path.clone());
        let snap = hub2.snapshot();
        let ns = snap.channels.get("any-plugin").expect("namespace restored");
        assert!(ns.contains_key("kept"));
        assert!(!ns.contains_key("ephemeral"));
        assert!(!ns.contains_key("expired"));

        let _ = std::fs::remove_file(&path);
        let _ = std::fs::remove_dir(&dir);
    }

    #[test]
    fn clear_ephemeral_panels_keeps_user_panels_intact() {
        let hub = StateHub::new(
            "0.8.4",
            LockMode::Ghost,
            true,
            50,
            60,
            PlatformCapabilitiesDto::default(),
        );
        let user_panel = PanelSpec::new("user-board", "User Board");
        let mut temp_panel = PanelSpec::new("ai-temp", "AI Temp");
        temp_panel.ephemeral = true;
        temp_panel.ttl_secs = Some(300);

        let initial = hub.list_panels().len();
        hub.upsert_panel(user_panel, false).expect("user panel");
        hub.upsert_panel(temp_panel, false).expect("temp panel");
        assert_eq!(hub.list_panels().len(), initial + 2);

        let removed = hub.clear_ephemeral_panels();
        assert_eq!(removed, 1);
        let remaining = hub.list_panels();
        assert_eq!(remaining.len(), initial + 1);
        assert!(remaining.iter().any(|p| p.spec.id == "user-board"));
        assert!(remaining.iter().all(|p| !p.spec.ephemeral));
    }
}
