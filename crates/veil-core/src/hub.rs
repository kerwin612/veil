//! Thread-safe central microkernel Bus & State Hub:
//! - Well-known semantic channels (`std/agents`, `std/widgets`, `std/logs`)
//! - Generic namespaced channels (`custom/<namespace>/<key>`)
//! - Declarative `LayoutDocument` registry with explicit user-arbitrated surface bindings
//! - Live plugin status registry & pub/sub event broadcast

use crate::builtin_layouts::{
    BUILTIN_DESKTOP_DEFAULT, BUILTIN_HUD_DEFAULT, BUILTIN_LOCK_CLOCK, BUILTIN_LOCK_DEFAULT,
    builtin_layouts, builtin_modules, compose_desktop_document, compose_hud_document,
    compose_lock_document,
};
use crate::config::{
    MonitorLockConfig, SurfaceModuleConfig, default_desktop_modules, default_hud_modules,
    default_lock_modules, default_lock_secondary_modules,
};
use chrono::{DateTime, Duration, Utc};
use std::collections::{BTreeMap, HashMap, VecDeque};
use std::sync::{Arc, Mutex, RwLock};
use std::time::Instant;
use tokio::sync::{broadcast, oneshot};
use veil_protocol::{
    ActiveLayoutsDto, AgentReport, AgentStatus, ChannelEntry, DaemonStatus, DashboardSnapshot,
    HotkeyStatusDto, LayoutDocument, LayoutRegistration, LayoutSummaryDto, LockMode, LogEntry,
    ModuleRegistration, ModuleSummaryDto, MonitorRole, OverlayRegistration, OverlaySummaryDto,
    PROTOCOL_VERSION, PlatformCapabilitiesDto, PluginActionKind, PluginState, PluginStatusDto,
    SurfaceGeometryDto, SurfaceKind, WidgetItem,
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
    SurfaceToggled {
        surface: SurfaceKind,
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
    PreviewLockRequested,
    SurfaceEditToggled {
        surface: SurfaceKind,
    },
    HotkeysUpdated {
        lock_hotkey: String,
        hud_hotkey: String,
        desktop_hotkey: String,
    },
    ConfigReloadRequested,
    CaptureSurfaceRequested {
        capture_id: Option<u64>,
        surface: SurfaceKind,
        secondary: bool,
        card_style: bool,
        watermark: bool,
        copy_to_clipboard: bool,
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

#[derive(Debug)]
struct HubInner {
    version: String,
    locked: bool,
    lock_mode: LockMode,
    keep_awake: bool,
    watchdog_armed: bool,
    hud_enabled: bool,
    desktop_enabled: bool,
    locked_since: Option<DateTime<Utc>>,
    monitors: usize,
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
    hud_modules: Vec<SurfaceModuleConfig>,
    desktop_modules: Vec<SurfaceModuleConfig>,
    active_layouts: ActiveLayoutsDto,
    hotkey_status: HotkeyStatusDto,
    plugins: BTreeMap<String, PluginStatusDto>,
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
            hud_enabled: false,
            desktop_enabled: false,
            locked_since: None,
            monitors: 1,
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
            hud_modules: default_hud_modules(),
            desktop_modules: default_desktop_modules(),
            active_layouts: ActiveLayoutsDto {
                lock_primary: BUILTIN_LOCK_DEFAULT.into(),
                lock_secondary: BUILTIN_LOCK_CLOCK.into(),
                hud: BUILTIN_HUD_DEFAULT.into(),
                desktop: BUILTIN_DESKTOP_DEFAULT.into(),
            },
            hotkey_status: HotkeyStatusDto::default(),
            plugins: BTreeMap::new(),
            max_logs: max_logs.max(10),
            default_agent_ttl_secs,
            revision: 1,
            last_plugin_wake_at: None,
        };
        Self {
            inner: Arc::new(RwLock::new(inner)),
            tx,
            capture_waiters: Arc::new(Mutex::new(CaptureWaiters::default())),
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

    pub fn set_surface_enabled(&self, surface: SurfaceKind, enabled: bool) {
        let rev = {
            let mut g = self.inner.write().expect("hub lock");
            match surface {
                SurfaceKind::Hud => g.hud_enabled = enabled,
                SurfaceKind::Desktop => g.desktop_enabled = enabled,
                SurfaceKind::Lock => {}
            }
            g.revision += 1;
            g.revision
        };
        self.emit(HubEvent::SurfaceToggled { surface, enabled });
        self.emit(HubEvent::SnapshotChanged { revision: rev });
    }

    pub fn apply_surface_config(
        &self,
        hud_enabled: bool,
        desktop_enabled: bool,
        active_layouts: ActiveLayoutsDto,
    ) {
        let rev = {
            let mut g = self.inner.write().expect("hub lock");
            g.hud_enabled = hud_enabled;
            g.desktop_enabled = desktop_enabled;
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

    pub fn is_locked(&self) -> bool {
        self.inner.read().expect("hub lock").locked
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
        let (ns_ev, key_ev, rev) = {
            let mut g = self.inner.write().expect("hub lock");
            entry.updated_at = Utc::now();
            let ns = entry.namespace.clone();
            let key = entry.key.clone();
            g.channels
                .entry(ns.clone())
                .or_default()
                .insert(key.clone(), entry);
            g.revision += 1;
            (ns, key, g.revision)
        };
        self.emit(HubEvent::ChannelPublished {
            namespace: ns_ev,
            key: key_ev,
        });
        self.emit(HubEvent::SnapshotChanged { revision: rev });
    }

    pub fn remove_channel(&self, namespace: &str, key: &str) -> bool {
        let (removed, rev) = {
            let mut g = self.inner.write().expect("hub lock");
            let removed = if let Some(map) = g.channels.get_mut(namespace) {
                let r = map.remove(key).is_some();
                if map.is_empty() {
                    g.channels.remove(namespace);
                }
                r
            } else {
                false
            };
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

    pub fn clear_channel_namespace(&self, namespace: &str) -> usize {
        let (removed, rev) = {
            let mut g = self.inner.write().expect("hub lock");
            let removed = g.channels.remove(namespace).map(|m| m.len()).unwrap_or(0);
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

    // ---- Declarative Layout Registry & Explicit User Arbitration ----

    /// Register a candidate layout from either built-ins or a `layout.provide` plugin.
    /// Registration does NOT hijack the active screen — explicit user binding arbitrates.
    pub fn register_layout(&self, layout: LayoutRegistration) {
        let rev = {
            let mut g = self.inner.write().expect("hub lock");
            g.layouts.insert(layout.id.clone(), layout);
            g.revision += 1;
            g.revision
        };
        self.emit(HubEvent::SnapshotChanged { revision: rev });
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
                (SurfaceKind::Hud, _) => {
                    g.active_layouts.hud = layout_id;
                }
                (SurfaceKind::Desktop, _) => {
                    g.active_layouts.desktop = layout_id;
                }
            }
            g.revision += 1;
            g.revision
        };
        self.emit(HubEvent::SnapshotChanged { revision: rev });
        Ok(())
    }

    /// Resolve the active `LayoutDocument` for a surface, dynamically composing built-in
    /// surfaces from the user's module order/visibility list, and falling back safely to
    /// built-in defaults if a third-party layout plugin crashed or was unloaded.
    pub fn resolve_layout(&self, surface: SurfaceKind, is_primary: bool) -> LayoutDocument {
        if surface == SurfaceKind::Lock {
            return self.resolve_lock_layout_for_monitor(None, is_primary);
        }
        let g = self.inner.read().expect("hub lock");
        let (preferred_id, fallback_id) = match surface {
            SurfaceKind::Hud => (g.active_layouts.hud.as_str(), BUILTIN_HUD_DEFAULT),
            SurfaceKind::Desktop => (g.active_layouts.desktop.as_str(), BUILTIN_DESKTOP_DEFAULT),
            SurfaceKind::Lock => unreachable!(),
        };

        let effective_id = if g.layouts.contains_key(preferred_id) {
            preferred_id
        } else {
            fallback_id
        };

        match effective_id {
            BUILTIN_HUD_DEFAULT => compose_hud_document(&g.hud_modules, &g.modules),
            BUILTIN_DESKTOP_DEFAULT => compose_desktop_document(&g.desktop_modules, &g.modules),
            other => g
                .layouts
                .get(other)
                .map(|r| r.document.clone())
                .unwrap_or_else(|| compose_hud_document(&g.hud_modules, &g.modules)),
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

        match effective_id {
            BUILTIN_LOCK_DEFAULT => compose_lock_document(modules, &g.modules),
            other => g
                .layouts
                .get(other)
                .map(|r| r.document.clone())
                .unwrap_or_else(|| compose_lock_document(modules, &g.modules)),
        }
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

    /// Update the ordered module list for a surface and trigger instant live layout re-composition.
    pub fn set_surface_modules(&self, surface: SurfaceKind, modules: Vec<SurfaceModuleConfig>) {
        let rev = {
            let mut g = self.inner.write().expect("hub lock");
            match surface {
                SurfaceKind::Lock => g.lock_modules = modules,
                SurfaceKind::Hud => g.hud_modules = modules,
                SurfaceKind::Desktop => g.desktop_modules = modules,
            }
            g.revision += 1;
            g.revision
        };
        self.emit(HubEvent::SnapshotChanged { revision: rev });
    }

    /// Return the normalized ordered module list for a surface: preserves user order for all
    /// currently registered modules and appends any newly discovered plugin modules as disabled.
    pub fn surface_modules(&self, surface: SurfaceKind) -> Vec<SurfaceModuleConfig> {
        let g = self.inner.read().expect("hub lock");
        let saved = match surface {
            SurfaceKind::Lock => &g.lock_modules,
            SurfaceKind::Hud => &g.hud_modules,
            SurfaceKind::Desktop => &g.desktop_modules,
        };
        normalize_module_list(saved, &g.modules)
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
        let (changed, rev) = {
            let mut g = self.inner.write().expect("hub lock");
            let mut changes = 0usize;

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
                entries.retain(|_, e| match e.ttl_secs {
                    Some(ttl) if ttl > 0 => now - e.updated_at <= Duration::seconds(ttl as i64),
                    _ => true,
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

        DaemonStatus {
            version: g.version.clone(),
            protocol_version: PROTOCOL_VERSION,
            locked: g.locked,
            lock_mode: g.lock_mode,
            keep_awake: g.keep_awake,
            watchdog_armed: g.watchdog_armed,
            hud_enabled: g.hud_enabled,
            desktop_enabled: g.desktop_enabled,
            locked_since: g.locked_since,
            active_agents,
            attention_count,
            widget_count: g.widgets.len(),
            channel_namespaces: g.channels.len(),
            registered_layouts: g.layouts.len(),
            active_plugins,
            monitors: g.monitors,
            active_layouts: g.active_layouts.clone(),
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

fn normalize_module_list(
    saved: &[SurfaceModuleConfig],
    registry: &HashMap<String, ModuleRegistration>,
) -> Vec<SurfaceModuleConfig> {
    let mut out: Vec<SurfaceModuleConfig> = Vec::new();
    let mut seen = std::collections::HashSet::new();
    for entry in saved {
        if registry.contains_key(&entry.id) && seen.insert(entry.id.clone()) {
            out.push(entry.clone());
        }
    }
    let mut extras: Vec<&ModuleRegistration> = registry
        .values()
        .filter(|m| !seen.contains(&m.id))
        .collect();
    extras.sort_by(|a, b| {
        let a_bi = a.provider == "builtin";
        let b_bi = b.provider == "builtin";
        b_bi.cmp(&a_bi).then_with(|| a.id.cmp(&b.id))
    });
    for m in extras {
        out.push(SurfaceModuleConfig {
            id: m.id.clone(),
            enabled: false,
        });
    }
    out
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
                modules: vec![SurfaceModuleConfig {
                    id: crate::BUILTIN_MOD_WIDGETS.into(),
                    enabled: true,
                }],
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

        hub.publish_channel(ChannelEntry {
            namespace: "agent-radar".into(),
            key: "detected_count".into(),
            value: serde_json::json!(3),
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

        // Newly registered plugin module appears as disabled at the end of surface_modules.
        let hud_mods = hub.surface_modules(SurfaceKind::Hud);
        assert!(hud_mods.iter().any(|m| m.id == "pet:stage" && !m.enabled));

        // User enables and promotes `pet:stage` to #1, above `builtin:widgets` and hiding `builtin:agents`.
        hub.set_surface_modules(
            SurfaceKind::Hud,
            vec![
                SurfaceModuleConfig {
                    id: "pet:stage".into(),
                    enabled: true,
                },
                SurfaceModuleConfig {
                    id: "builtin:widgets".into(),
                    enabled: true,
                },
                SurfaceModuleConfig {
                    id: "builtin:agents".into(),
                    enabled: false,
                },
            ],
        );

        let doc = hub.resolve_layout(SurfaceKind::Hud, true);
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
}
