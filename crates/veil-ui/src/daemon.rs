//! Iced 0.14 multi-window daemon managing:
//! - Interactive Control Center Main Window (minimizes to tray on close)
//! - Safe Lock Preview Window (RDP-safe, zero hooks, zero Watchdog, click to exit)
//! - Both OS surface primitives (`Lock` and multi-instance `Panel`) with Free Drag/Resize Edit Mode,
//!   persisted multi-monitor-clamped bounds, and live opacity updates

use crate::design::{
    ButtonTone, FONT_BOLD, FONT_SEMIBOLD, Palette, badge, build_app_icon_rgba, close_icon,
    hairline, status_dot, styled_button, styled_submit_password_input, to_color, veil_logo,
    with_alpha,
};
use crate::manager::{
    LockMonitorTarget, LockScreenSubTab, ManagerAction, ManagerFormState, ManagerTab,
    ManagerViewData, ScopeField, manager_scroll_id, render_manager,
};
use crate::overlay::{
    ActorRuntimeState, GeometryCollector, OverlayCanvasProgram, OverlayRuntimeState,
    hit_test_anchor,
};
use crate::share::{ShareOptions, save_and_copy_shot, screenshots_dir};
use crate::tray::{MainThreadTrayHost, TrayHotkeys, spawn_tray_and_hotkey};
use crate::view::{SurfaceUiEvent, ViewContext, render_surface};
use crate::watcher::spawn_config_watcher;
use chrono::{Local, Utc};
use iced::futures::SinkExt;
use iced::widget::{button, column, container, mouse_area, operation, row, space, stack, text};
use iced::{
    Alignment, Border, Color, Element, Length, Padding, Point, Size, Subscription, Task, Theme,
    mouse, window,
};
use std::collections::HashMap;
use std::hash::{Hash, Hasher};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};
use tokio::sync::mpsc;
use tracing::{error, info, warn};
use veil_core::{
    AuthGate, CaptureOutput, HubEvent, MonitorLockConfig, RdpSessionPolicy, ScreenCareMode,
    StateHub, SurfaceModuleConfig, UnlockIntent, UnlockVerdict, VeilConfig, VeilTheme, WakeSource,
    default_lock_modules, default_lock_secondary_modules, hash_password, verify_password,
};
use veil_platform::{
    AppWindowTheme, DesktopSessionKind, InputGateGuard, MonitorRect, PermissionKind,
    PhysicalKeyEvent, PlatformBackend, PlatformError, PlatformPermissionStatus,
    SessionMonitorGuard, SurfaceWindowPolicy, VirtualDisplayGuard, clamp_bounds_to_monitors,
    format_launch_at_startup_command,
};
use veil_protocol::{
    ActiveLayoutsDto, AgentReport, AgentStatus, ChannelEntry, DashboardSnapshot, HotkeyStatusDto,
    LayoutDocument, LayoutSummaryDto, LockMode, LogEntry, LogLevel, ModuleSummaryDto, MonitorRole,
    MonitorRoleDto, OverlayRegistration, OverlaySpec, OverlaySummaryDto, PanelAnchor,
    PanelControlPatch, PanelRuntimeDto, PanelSpec, PanelZOrder, PluginActionKind, PluginFieldKind,
    PluginStatusDto, SurfaceKind, WidgetItem, WidgetTone,
};
use veil_watchdog::ArmedWatchdog;

/// Runtime options passed to the Veil UI daemon.
pub struct DaemonRuntime {
    pub config_path: PathBuf,
    pub theme_path: PathBuf,
    pub config: VeilConfig,
    pub hub: StateHub,
    pub backend: Arc<dyn PlatformBackend>,
    pub lock_immediately: bool,
    pub initial_lock_mode: Option<LockMode>,
    pub start_minimized: bool,
}

#[derive(Clone)]
enum WindowRole {
    Manager,
    RemoteUnlock,
    LockPreview {
        is_primary: bool,
        monitor_name: String,
    },
    Surface {
        surface: SurfaceKind,
        instance_id: Option<String>,
        monitor: MonitorRect,
        policy: SurfaceWindowPolicy,
    },
}

#[derive(Debug, Clone)]
enum Message {
    HubEvent(HubEvent),
    PhysicalKey(PhysicalKeyEvent),
    Manager(ManagerAction),
    SurfaceUi(SurfaceUiEvent),
    RemoteUnlockInputChanged(String),
    ToggleRemoteUnlockShowPassword,
    SubmitRemoteUnlock,
    CloseRemoteUnlock,
    DragSurfaceWindow(window::Id),
    DragResizeSurfaceWindow(window::Id, window::Direction),
    FinishPanelEdit(String),
    DismissEphemeralPanel(String),
    PanelBoundsCaptured(String, Option<(i32, i32, u32, u32)>),
    SetPreviewRole(window::Id, bool, String),
    OpenAllLockPreviews,
    RequestWindowCapture(window::Id, String),
    RunWindowCapture {
        id: window::Id,
        slug: String,
        job_id: u64,
        retried: bool,
    },
    ScreenshotCaptured {
        id: window::Id,
        slug: String,
        job_id: u64,
        shot: window::Screenshot,
    },
    ClosePreview,
    Tick,
    DesktopSessionChanged(DesktopSessionKind),
    ReconcileLockMonitors,
    #[cfg(target_os = "macos")]
    TrayPoll,
    OverlayFrame,
    ExitAmbientDisplay,
    WindowOpened(window::Id),
    ReassertLockWindow(window::Id),
    WindowConfigured(window::Id),
    WindowCloseRequested(window::Id),
    WindowClosed(window::Id),
    Noop,
}

#[derive(Debug, Clone)]
struct PendingCapture {
    ipc_capture_id: Option<u64>,
    card_style: bool,
    watermark: bool,
    copy_to_clipboard: bool,
    save: bool,
    out_path: Option<PathBuf>,
    close_after: bool,
    expected_revision: u64,
    rendered_at: String,
}

struct VeilDaemon {
    config_path: PathBuf,
    config_path_display: String,
    theme_path: PathBuf,
    config: VeilConfig,
    theme: VeilTheme,
    hub: StateHub,
    backend: Arc<dyn PlatformBackend>,
    snapshot: DashboardSnapshot,
    layouts_list: Vec<LayoutSummaryDto>,
    active_layouts: ActiveLayoutsDto,
    modules_list: Vec<ModuleSummaryDto>,
    overlays_list: Vec<OverlaySummaryDto>,
    active_lock_overlays: Vec<OverlayRegistration>,
    window_geometries: HashMap<window::Id, GeometryCollector>,
    overlay_runtimes: HashMap<window::Id, OverlayRuntimeState>,
    actor_runtimes: HashMap<window::Id, HashMap<String, ActorRuntimeState>>,
    last_hover_publish: HashMap<window::Id, (Option<String>, bool, Instant)>,
    overlay_now: Instant,
    lock_modules: Vec<SurfaceModuleConfig>,
    panels_list: Vec<PanelRuntimeDto>,
    plugins_list: Vec<PluginStatusDto>,
    hotkey_status: HotkeyStatusDto,
    monitors: Vec<MonitorRect>,
    selected_lock_layout: String,
    selected_lock_modules: Vec<SurfaceModuleConfig>,
    cached_layouts: HashMap<(SurfaceKind, bool), LayoutDocument>,
    cached_lock_monitors: HashMap<String, LayoutDocument>,
    cached_panel_layouts: HashMap<String, LayoutDocument>,
    now: chrono::DateTime<Local>,

    manager_form: ManagerFormState,
    locked: bool,
    lock_mode: LockMode,
    /// When `Some(mode)`, Ghost Lock is temporarily yielded to an authenticated Windows RDP
    /// session (while Windows LogonUI protects the physical console) and will re-engage
    /// immediately upon returning to `DesktopSessionKind::Console`.
    rdp_suspended_lock: Option<LockMode>,
    desktop_session: DesktopSessionKind,
    capturing_window: Option<window::Id>,
    pending_captures: HashMap<u64, PendingCapture>,
    next_capture_job_id: u64,
    last_reload_at: Option<Instant>,
    /// Next `KeepAwakeChanged` should keep CPU/network awake but let the display sleep
    /// (set by `Lock OS + Keep Agents Awake` so the native lock screen can turn off).
    keep_awake_cpu_only_once: bool,
    preview_notice: Option<String>,
    windows: HashMap<window::Id, WindowRole>,
    auth_gate: AuthGate,
    password_buf: String,
    feedback: String,
    feedback_is_error: bool,
    remote_unlock_input: String,
    remote_unlock_show_password: bool,
    remote_unlock_feedback: String,
    remote_unlock_is_error: bool,
    remote_unlock_intent: UnlockIntent,
    last_physical_activity: Instant,
    last_unlocked_at: Instant,
    lock_blacked_out: bool,
    state_dirty: bool,
    timed_wake_until: Option<Instant>,
    last_owner_notice_wake_at: Option<Instant>,
    last_attention_count: usize,
    last_notice_seen: Option<String>,
    notice_expires_at: Option<Instant>,
    secure_desktop_seen: bool,

    watchdog: Option<ArmedWatchdog>,
    input_gate: Option<Box<dyn InputGateGuard>>,
    virtual_display: Option<Box<dyn VirtualDisplayGuard>>,
    /// Monitor names of active Ghost virtual displays (never covered, never assigned a Lock role).
    ghost_virtual_monitors: Vec<String>,
    /// Physical monitor that was OS-primary before the virtual display took over the main slot.
    ghost_primary_physical: Option<String>,
    /// Virtual display names currently tearing down asynchronously after unlock (e.g. macOS
    /// `CGVirtualDisplay` release) so `effective_monitors()` / `veil status` never lists them as
    /// `role=primary`.
    tearing_down_virtual_monitors: Vec<String>,
    /// Physical primary monitor remembered while virtual displays finish tearing down.
    tearing_down_primary_physical: Option<String>,
    /// Upper bound on post-unlock virtual display teardown tracking.
    tearing_down_virtual_until: Option<Instant>,
    /// Set once per idle episode when idle auto-lock fell back to native OS lock due to missing
    /// OS permissions (e.g. macOS TCC cdhash reset after upgrade), preventing 1Hz retry spam.
    idle_perm_fallback_triggered: bool,
    /// Ensures the post-fallback Control Center reminder pops up at most once until permissions
    /// are restored.
    perm_return_prompt_shown: bool,
    key_rx: Arc<Mutex<Option<mpsc::UnboundedReceiver<PhysicalKeyEvent>>>>,
    key_tx: mpsc::UnboundedSender<PhysicalKeyEvent>,
    session_rx: Arc<Mutex<Option<mpsc::UnboundedReceiver<DesktopSessionKind>>>>,
    _session_monitor: Option<Box<dyn SessionMonitorGuard>>,
    #[cfg_attr(not(target_os = "macos"), allow(dead_code))]
    main_thread_tray: MainThreadTrayHost,
    permissions: PlatformPermissionStatus,
}

/// Launch the Iced 0.14 daemon (blocks until shutdown).
pub fn run_daemon(runtime: DaemonRuntime) -> iced::Result {
    let config_dir = runtime
        .config_path
        .parent()
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from("."));

    spawn_tray_and_hotkey(
        runtime.hub.clone(),
        TrayHotkeys {
            lock_hotkey: runtime.config.general.lock_hotkey.clone(),
            panels_hotkey: runtime.config.general.panels_hotkey.clone(),
        },
        runtime.config.general.default_lock_mode,
    );
    spawn_config_watcher(config_dir, runtime.hub.clone());

    let _ = runtime.backend.set_keep_awake(
        runtime.config.general.keep_awake_always,
        runtime.config.general.keep_awake_display,
    );

    let init_slot = Arc::new(Mutex::new(Some(runtime)));

    let app = iced::daemon(
        move || {
            let rt = init_slot
                .lock()
                .expect("init mutex")
                .take()
                .expect("boot called once");
            VeilDaemon::boot(rt)
        },
        VeilDaemon::update,
        VeilDaemon::view,
    )
    .title(VeilDaemon::title)
    .theme(VeilDaemon::theme)
    .style(VeilDaemon::style)
    .scale_factor(VeilDaemon::scale_factor)
    .subscription(VeilDaemon::subscription);

    #[cfg(not(target_os = "windows"))]
    let app = app
        .font(crate::design::INTER_LIGHT_TTF)
        .font(crate::design::INTER_REGULAR_TTF)
        .font(crate::design::INTER_SEMIBOLD_TTF)
        .font(crate::design::INTER_BOLD_TTF)
        .default_font(crate::design::FONT_UI);

    app.run()
}

impl VeilDaemon {
    fn boot(rt: DaemonRuntime) -> (Self, Task<Message>) {
        let theme = VeilTheme::resolve(&rt.config.display.theme, Some(&rt.theme_path));
        let (key_tx, key_rx) = mpsc::unbounded_channel();

        rt.hub.apply_active_layouts(ActiveLayoutsDto {
            lock_primary: rt.config.surfaces.lock_primary_layout.clone(),
            lock_secondary: rt.config.surfaces.lock_secondary_layout.clone(),
        });
        rt.hub
            .set_lock_modules(rt.config.surfaces.lock_modules.clone());
        rt.hub
            .set_lock_secondary_modules(rt.config.surfaces.lock_secondary_modules.clone());
        rt.hub
            .set_lock_monitors(rt.config.surfaces.lock_monitors.clone());
        let monitors = rt.backend.list_monitors();
        rt.hub.set_monitors(monitors.len());

        let snapshot = rt.hub.snapshot();
        rt.hub
            .set_lock_overlays(rt.config.surfaces.lock_overlays.clone());
        let (layouts_list, active_layouts) = rt.hub.list_layouts();
        let modules_list = rt.hub.list_modules();
        let (overlays_list, _) = rt.hub.list_overlays();
        let active_lock_overlays = rt.hub.active_lock_overlay_registrations();
        rt.hub.set_plugin_grants(rt.config.plugins.grants.clone());
        rt.hub.sync_panels_from_config(
            rt.config.surfaces.normalized_panels(),
            rt.config.surfaces.effective_max_panels(),
        );
        let panels_list = rt.hub.list_panels();
        let lock_modules = rt.hub.lock_modules();
        let plugins_list = rt.hub.list_plugins();
        let hotkey_status = rt.hub.hotkey_status();
        let auth_gate = AuthGate::new(
            rt.config.security.failed_attempt_cooldown_ms,
            rt.config.security.max_failed_attempts_before_hard_lock,
        );
        let open_manager =
            !rt.start_minimized && !rt.lock_immediately && rt.config.general.open_manager_on_start;
        let manager_form = ManagerFormState::from_config(&rt.config);
        let config_path_display = rt.config_path.display().to_string();
        let permissions = rt.backend.check_permissions();
        let initial_session = rt.backend.desktop_session_kind();
        rt.hub.set_desktop_session(initial_session.as_str());
        let (session_tx, session_rx) = mpsc::unbounded_channel();
        let session_monitor = match rt.backend.start_session_monitor(session_tx) {
            Ok(guard) => guard,
            Err(err) => {
                warn!(%err, "failed to start native desktop session monitor; falling back to tick polling");
                None
            }
        };
        #[cfg(target_os = "macos")]
        {
            let icon_rgba = build_app_icon_rgba(256);
            rt.backend.set_application_icon(&icon_rgba, 256, 256);
        }
        let main_thread_tray = MainThreadTrayHost::new(
            rt.hub.clone(),
            TrayHotkeys {
                lock_hotkey: rt.config.general.lock_hotkey.clone(),
                panels_hotkey: rt.config.general.panels_hotkey.clone(),
            },
            rt.config.general.default_lock_mode,
            !permissions.all_granted,
        );

        let mut app = Self {
            config_path: rt.config_path,
            config_path_display,
            theme_path: rt.theme_path,
            config: rt.config,
            theme,
            hub: rt.hub,
            backend: rt.backend,
            snapshot,
            layouts_list,
            active_layouts,
            modules_list,
            overlays_list,
            active_lock_overlays,
            window_geometries: HashMap::new(),
            overlay_runtimes: HashMap::new(),
            actor_runtimes: HashMap::new(),
            last_hover_publish: HashMap::new(),
            overlay_now: Instant::now(),
            lock_modules,
            panels_list,
            plugins_list,
            hotkey_status,
            monitors,
            selected_lock_layout: String::new(),
            selected_lock_modules: Vec::new(),
            cached_layouts: HashMap::new(),
            cached_lock_monitors: HashMap::new(),
            cached_panel_layouts: HashMap::new(),
            now: Local::now(),
            manager_form,
            locked: false,
            lock_mode: LockMode::Ghost,
            rdp_suspended_lock: None,
            desktop_session: initial_session,
            capturing_window: None,
            pending_captures: HashMap::new(),
            next_capture_job_id: 1,
            last_reload_at: None,
            keep_awake_cpu_only_once: false,
            preview_notice: None,
            windows: HashMap::new(),
            auth_gate,
            password_buf: String::new(),
            feedback: "Ready".into(),
            feedback_is_error: false,
            remote_unlock_input: String::new(),
            remote_unlock_show_password: false,
            remote_unlock_feedback: String::new(),
            remote_unlock_is_error: false,
            remote_unlock_intent: UnlockIntent::UnlockOnly,
            last_physical_activity: Instant::now(),
            last_unlocked_at: Instant::now(),
            lock_blacked_out: false,
            state_dirty: false,
            timed_wake_until: None,
            last_owner_notice_wake_at: None,
            last_attention_count: 0,
            last_notice_seen: None,
            notice_expires_at: None,
            secure_desktop_seen: false,
            watchdog: None,
            input_gate: None,
            virtual_display: None,
            ghost_virtual_monitors: Vec::new(),
            ghost_primary_physical: None,
            tearing_down_virtual_monitors: Vec::new(),
            tearing_down_primary_physical: None,
            tearing_down_virtual_until: None,
            idle_perm_fallback_triggered: false,
            perm_return_prompt_shown: false,
            key_rx: Arc::new(Mutex::new(Some(key_rx))),
            key_tx,
            session_rx: Arc::new(Mutex::new(Some(session_rx))),
            _session_monitor: session_monitor,
            main_thread_tray,
            permissions,
        };

        app.refresh_cached_state();
        app.sync_launch_at_startup(None);

        let task = if rt.lock_immediately {
            let mode = rt
                .initial_lock_mode
                .unwrap_or(app.config.general.default_lock_mode);
            app.enter_lock(mode)
        } else {
            let mut tasks = vec![app.sync_unlocked_surfaces()];
            if open_manager {
                tasks.push(app.open_manager_window());
            }
            Task::batch(tasks)
        };

        (app, task)
    }

    fn refresh_cached_state(&mut self) {
        self.snapshot = self.hub.snapshot();
        let (layouts, active) = self.hub.list_layouts();
        self.layouts_list = layouts;
        self.active_layouts = active;
        self.modules_list = self.hub.list_modules();
        let (overlays, _) = self.hub.list_overlays();
        self.overlays_list = overlays;
        self.active_lock_overlays = self.hub.active_lock_overlay_registrations();
        self.lock_modules = self.hub.lock_modules();
        self.panels_list = self.hub.list_panels();
        self.plugins_list = self.hub.list_plugins();
        self.hotkey_status = self.hub.hotkey_status();

        self.cached_panel_layouts.clear();
        for p in &self.panels_list {
            if let Some(doc) = self.hub.resolve_panel_layout(&p.spec.id) {
                self.cached_panel_layouts.insert(p.spec.id.clone(), doc);
            }
        }

        self.cached_layouts.insert(
            (SurfaceKind::Lock, true),
            self.hub.resolve_layout(SurfaceKind::Lock, true),
        );
        self.cached_layouts.insert(
            (SurfaceKind::Lock, false),
            self.hub.resolve_layout(SurfaceKind::Lock, false),
        );
        self.cached_layouts.insert(
            (SurfaceKind::Panel, true),
            self.hub.resolve_layout(SurfaceKind::Panel, true),
        );

        self.cached_lock_monitors.clear();
        for mon in &self.monitors {
            self.cached_lock_monitors.insert(
                mon.name.clone(),
                self.hub
                    .resolve_lock_layout_for_monitor(Some(&mon.name), mon.is_primary),
            );
        }

        let (sel_name, sel_primary) = match &self.manager_form.lock_monitor_target {
            LockMonitorTarget::Primary => (None, true),
            LockMonitorTarget::SecondaryDefault => (None, false),
            LockMonitorTarget::Monitor(name) => (Some(name.as_str()), false),
        };
        self.selected_lock_layout = self.hub.lock_layout_for_monitor(sel_name, sel_primary);
        self.selected_lock_modules = self.hub.lock_modules_for_monitor(sel_name, sel_primary);

        // Report effective per-monitor Lock roles (incl. unobstructed Ghost virtual displays).
        let mut roles: Vec<MonitorRoleDto> = self
            .monitors
            .iter()
            .map(|m| MonitorRoleDto {
                name: m.name.clone(),
                role: if m.is_primary { "primary" } else { "secondary" }.into(),
                layout: self
                    .hub
                    .lock_layout_for_monitor(Some(&m.name), m.is_primary),
            })
            .collect();
        for v in &self.ghost_virtual_monitors {
            roles.push(MonitorRoleDto {
                name: v.clone(),
                role: "virtual".into(),
                layout: "(unobstructed workspace)".into(),
            });
        }
        self.hub.set_monitor_roles(roles);
    }

    fn title(&self, window: window::Id) -> String {
        match self.windows.get(&window) {
            Some(WindowRole::Manager) => "Veil Control Center".into(),
            Some(WindowRole::RemoteUnlock) => "Veil · Unlock Required".into(),
            Some(WindowRole::LockPreview {
                is_primary,
                monitor_name,
            }) => {
                let role = if *is_primary { "Primary" } else { "Secondary" };
                format!("Veil · Safe Lock Preview ({role} · {monitor_name})")
            }
            Some(WindowRole::Surface {
                surface: SurfaceKind::Panel,
                instance_id,
                ..
            }) => {
                if let Some(pid) = instance_id
                    && let Some(p) = self.panels_list.iter().find(|p| p.spec.id == *pid)
                {
                    format!("Veil · {}", p.spec.title)
                } else {
                    "Veil Panel".into()
                }
            }
            _ => "Veil".into(),
        }
    }

    fn theme(&self, _window: window::Id) -> Theme {
        if self.theme.is_light() {
            Theme::Light
        } else {
            Theme::Dark
        }
    }

    fn style(&self, _theme: &Theme) -> iced::theme::Style {
        let pal = Palette::from_theme(&self.theme);
        iced::theme::Style {
            background_color: pal.canvas,
            text_color: pal.text,
        }
    }

    fn cached_lock_doc_for_preview(
        &self,
        is_primary: bool,
        monitor_name: &str,
    ) -> Option<&LayoutDocument> {
        if !is_primary {
            let is_primary_monitor_name = self
                .monitors
                .iter()
                .any(|m| m.is_primary && m.name == monitor_name);
            if is_primary_monitor_name || monitor_name == "SECONDARY" {
                self.cached_layouts.get(&(SurfaceKind::Lock, false))
            } else {
                self.cached_lock_monitors
                    .get(monitor_name)
                    .or_else(|| self.cached_layouts.get(&(SurfaceKind::Lock, false)))
            }
        } else {
            self.cached_layouts.get(&(SurfaceKind::Lock, true))
        }
    }

    fn lock_preview_metrics(&self, is_primary: bool, monitor_name: &str) -> LockPreviewMetrics {
        let doc = self.cached_lock_doc_for_preview(is_primary, monitor_name);
        lock_preview_metrics_for_monitors(&self.monitors, is_primary, monitor_name, doc)
    }

    fn scale_factor(&self, window: window::Id) -> f32 {
        match self.windows.get(&window) {
            Some(WindowRole::Surface {
                surface,
                monitor,
                instance_id,
                ..
            }) => {
                let doc = if *surface == SurfaceKind::Lock {
                    self.cached_lock_monitors.get(&monitor.name).or_else(|| {
                        self.cached_layouts
                            .get(&(SurfaceKind::Lock, monitor.is_primary))
                    })
                } else if let Some(pid) = instance_id.as_deref() {
                    self.cached_panel_layouts
                        .get(pid)
                        .or_else(|| self.cached_layouts.get(&(*surface, true)))
                } else {
                    self.cached_layouts.get(&(*surface, true))
                };
                if *surface == SurfaceKind::Lock {
                    return lock_surface_scale_factor(monitor, doc);
                }
                if let Some(explicit) = doc.and_then(|d| d.scale) {
                    return explicit.clamp(0.5, 2.5);
                }
                1.0
            }
            Some(WindowRole::LockPreview {
                is_primary,
                monitor_name,
            }) => {
                self.lock_preview_metrics(*is_primary, monitor_name)
                    .scale_factor
            }
            _ => 1.0,
        }
    }

    fn is_ui_visible(&self) -> bool {
        if self.windows.is_empty() {
            return false;
        }
        if self.locked && self.lock_blacked_out {
            return self.windows.values().any(|r| {
                !matches!(
                    r,
                    WindowRole::Surface {
                        surface: SurfaceKind::Lock,
                        ..
                    }
                )
            });
        }
        true
    }

    fn sync_ui_visibility(&mut self) {
        let visible = self.is_ui_visible();
        self.hub.set_ui_visible(visible);
        if visible && self.state_dirty {
            self.state_dirty = false;
            self.refresh_cached_state();
        }
    }

    fn has_active_overlay_window(&self) -> bool {
        if self.active_lock_overlays.is_empty() {
            return false;
        }
        // Pure `#000000` Screen Care blackout renders no overlay actors — stop the 60 FPS
        // `OverlayFrame` timer & cursor polling until the screen wakes up.
        if self.locked && self.lock_blacked_out {
            return self
                .windows
                .values()
                .any(|r| matches!(r, WindowRole::LockPreview { .. }));
        }
        self.windows.values().any(|r| {
            matches!(
                r,
                WindowRole::LockPreview { .. }
                    | WindowRole::Surface {
                        surface: SurfaceKind::Lock,
                        ..
                    }
            )
        })
    }

    fn subscription(&self) -> Subscription<Message> {
        let tick = iced::time::every(Duration::from_secs(1)).map(|_| Message::Tick);
        let hub_sub = Subscription::run_with(HubSubData(self.hub.clone()), build_hub_stream);
        let key_sub =
            Subscription::run_with(KeySubData(Arc::clone(&self.key_rx)), build_key_stream);
        let session_sub = Subscription::run_with(
            SessionSubData(Arc::clone(&self.session_rx)),
            build_session_stream,
        );
        let close_req = window::close_requests().map(Message::WindowCloseRequested);
        let close_sub = window::close_events().map(Message::WindowClosed);

        let mut subs = vec![tick, hub_sub, key_sub, session_sub, close_req, close_sub];
        #[cfg(target_os = "macos")]
        {
            subs.push(iced::time::every(Duration::from_millis(50)).map(|_| Message::TrayPoll));
        }
        let input_gate_active = self.input_gate.as_ref().is_some_and(|g| g.is_active());
        let has_remote_unlock = self
            .windows
            .values()
            .any(|r| matches!(r, WindowRole::RemoteUnlock));
        if self.locked && !self.supports_security_lock() {
            if self.lock_blacked_out {
                subs.push(iced::event::listen_with(|ev, _status, _win| match ev {
                    iced::Event::Keyboard(iced::keyboard::Event::KeyPressed {
                        key: iced::keyboard::Key::Named(iced::keyboard::key::Named::Escape),
                        ..
                    }) => Some(Message::ExitAmbientDisplay),
                    iced::Event::Keyboard(iced::keyboard::Event::KeyPressed { .. })
                    | iced::Event::Mouse(iced::mouse::Event::ButtonPressed(_))
                    | iced::Event::Mouse(iced::mouse::Event::CursorMoved { .. }) => {
                        Some(Message::PhysicalKey(PhysicalKeyEvent::PhysicalActivity))
                    }
                    _ => None,
                }));
            } else {
                subs.push(iced::event::listen_with(|ev, _status, _win| match ev {
                    iced::Event::Keyboard(iced::keyboard::Event::KeyPressed {
                        key: iced::keyboard::Key::Named(iced::keyboard::key::Named::Escape),
                        ..
                    }) => Some(Message::ExitAmbientDisplay),
                    iced::Event::Keyboard(iced::keyboard::Event::KeyPressed { .. })
                    | iced::Event::Mouse(iced::mouse::Event::ButtonPressed(_)) => {
                        Some(Message::PhysicalKey(PhysicalKeyEvent::PhysicalActivity))
                    }
                    _ => None,
                }));
            }
        } else if self.locked && !input_gate_active && !has_remote_unlock {
            subs.push(iced::event::listen_with(|ev, _status, _win| {
                let iced::Event::Keyboard(iced::keyboard::Event::KeyPressed { key, text, .. }) = ev
                else {
                    return None;
                };
                match key {
                    iced::keyboard::Key::Named(iced::keyboard::key::Named::Enter) => {
                        Some(Message::PhysicalKey(PhysicalKeyEvent::Enter))
                    }
                    iced::keyboard::Key::Named(iced::keyboard::key::Named::Backspace) => {
                        Some(Message::PhysicalKey(PhysicalKeyEvent::Backspace))
                    }
                    iced::keyboard::Key::Named(iced::keyboard::key::Named::Escape) => {
                        Some(Message::PhysicalKey(PhysicalKeyEvent::Clear))
                    }
                    _ => text
                        .as_deref()
                        .and_then(|s| s.chars().next())
                        .filter(|c| !c.is_control())
                        .map(|c| Message::PhysicalKey(PhysicalKeyEvent::Char(c))),
                }
            }));
        }
        if self.has_active_overlay_window() {
            subs.push(iced::time::every(Duration::from_millis(16)).map(|_| Message::OverlayFrame));
        }
        Subscription::batch(subs)
    }

    fn update(&mut self, message: Message) -> Task<Message> {
        let task = self.update_inner(message);
        self.sync_ui_visibility();
        task
    }

    fn update_inner(&mut self, message: Message) -> Task<Message> {
        match message {
            Message::HubEvent(ev) => self.handle_hub_event(ev),
            Message::PhysicalKey(ev) => self.handle_physical_key(ev),
            Message::DesktopSessionChanged(kind) => self.reconcile_desktop_session(kind),
            Message::ReconcileLockMonitors => {
                if self.locked && self.supports_security_lock() {
                    self.sync_ghost_lock_monitors()
                } else {
                    Task::none()
                }
            }
            Message::Manager(act) => self.handle_manager_action(act),
            Message::SurfaceUi(SurfaceUiEvent::PluginAction { plugin_id, action }) => {
                self.hub
                    .dispatch_plugin_ui_action(plugin_id, action, serde_json::json!({}));
                Task::none()
            }
            Message::SurfaceUi(SurfaceUiEvent::ExitAmbientDisplay)
            | Message::ExitAmbientDisplay => {
                if self.locked && !self.supports_security_lock() {
                    self.exit_lock_with_intent(None)
                } else {
                    Task::none()
                }
            }
            Message::RemoteUnlockInputChanged(s) => {
                self.remote_unlock_input = s;
                Task::none()
            }
            Message::ToggleRemoteUnlockShowPassword => {
                self.remote_unlock_show_password = !self.remote_unlock_show_password;
                Task::none()
            }
            Message::SubmitRemoteUnlock => {
                let candidate = std::mem::take(&mut self.remote_unlock_input);
                self.attempt_unlock_with_intent(&candidate, Some(self.remote_unlock_intent))
            }
            Message::CloseRemoteUnlock => self.close_remote_unlock_windows(),
            Message::DragSurfaceWindow(id) => window::drag(id),
            Message::DragResizeSurfaceWindow(id, dir) => window::drag_resize(id, dir),
            Message::FinishPanelEdit(panel_id) => self.set_panel_edit_mode(&panel_id, false),
            Message::DismissEphemeralPanel(panel_id) => {
                let _ = self.hub.remove_panel(&panel_id, false);
                self.refresh_cached_state();
                self.sync_unlocked_surfaces()
            }
            Message::PanelBoundsCaptured(panel_id, bounds) => {
                if let Some((x, y, w, h)) = bounds {
                    let patch = PanelControlPatch {
                        x: Some(x),
                        y: Some(y),
                        width: Some(w.clamp(220, 2400)),
                        height: Some(h.clamp(120, 1600)),
                        ..Default::default()
                    };
                    if let Ok(dto) = self.hub.control_panel(&panel_id, patch, false) {
                        self.persist_panels_to_config();
                        self.manager_form.notice = Some((
                            format!("Pinned {} at {w}×{h} ({x}, {y})", dto.spec.title),
                            false,
                        ));
                    }
                }
                self.refresh_cached_state();
                self.sync_unlocked_surfaces()
            }
            Message::SetPreviewRole(id, is_primary, monitor_name) => {
                let metrics = self.lock_preview_metrics(is_primary, &monitor_name);
                if let Some(WindowRole::LockPreview {
                    is_primary: slot,
                    monitor_name: name_slot,
                }) = self.windows.get_mut(&id)
                {
                    *slot = is_primary;
                    *name_slot = monitor_name;
                    return window::resize(
                        id,
                        Size::new(metrics.canvas_width, metrics.canvas_height),
                    );
                }
                Task::none()
            }
            Message::OpenAllLockPreviews => self.open_all_lock_previews(),
            Message::RequestWindowCapture(id, slug) => {
                self.now = Local::now();
                self.hub.sweep_expired();
                self.refresh_cached_state();
                let job_id = self.allocate_capture_job(PendingCapture {
                    ipc_capture_id: None,
                    card_style: self.manager_form.share_card_style,
                    watermark: self.manager_form.share_watermark,
                    copy_to_clipboard: true,
                    save: true,
                    out_path: None,
                    close_after: false,
                    expected_revision: self.hub.revision(),
                    rendered_at: self.now.to_rfc3339_opts(chrono::SecondsFormat::Secs, false),
                });
                self.schedule_window_capture(id, slug, job_id, 100, false)
            }
            Message::RunWindowCapture {
                id,
                slug,
                job_id,
                retried,
            } => {
                if !self.windows.contains_key(&id) {
                    if self.capturing_window == Some(id) {
                        self.capturing_window = None;
                    }
                    if let Some(job) = self.pending_captures.remove(&job_id)
                        && let Some(cid) = job.ipc_capture_id
                    {
                        self.hub.complete_capture(
                            cid,
                            Err("capture window closed before frame readback".into()),
                        );
                    }
                    return Task::none();
                }
                let live_rev = self.hub.revision();
                if let Some(job) = self.pending_captures.get_mut(&job_id)
                    && !retried
                    && live_rev != job.expected_revision
                {
                    self.now = Local::now();
                    self.hub.sweep_expired();
                    job.expected_revision = self.hub.revision();
                    job.rendered_at = self.now.to_rfc3339_opts(chrono::SecondsFormat::Secs, false);
                    self.refresh_cached_state();
                    self.handle_overlay_frame();
                    // Wait one full present cycle so Iced/glyphon uploads any new text glyphs
                    // before `window::screenshot` reads back the GPU framebuffer.
                    return self.schedule_window_capture(id, slug, job_id, 180, true);
                }
                let needs_actor_warmup = !retried
                    && self
                        .active_lock_overlays
                        .iter()
                        .any(|ov| matches!(ov.spec, OverlaySpec::SpatialActor { .. }))
                    && !self
                        .actor_runtimes
                        .get(&id)
                        .is_some_and(|m| m.values().any(|a| a.pos.is_some()));
                if needs_actor_warmup {
                    self.handle_overlay_frame();
                    return self.schedule_window_capture(id, slug, job_id, 180, true);
                }
                // Do NOT mutate `self.now` or `self.snapshot` in the same update cycle as
                // `window::screenshot`, otherwise newly generated glyphs may not be in the atlas yet.
                window::screenshot(id).map(move |shot| Message::ScreenshotCaptured {
                    id,
                    slug: slug.clone(),
                    job_id,
                    shot,
                })
            }
            Message::ScreenshotCaptured {
                id,
                slug,
                job_id,
                shot,
            } => {
                if self.capturing_window == Some(id) {
                    self.capturing_window = None;
                }
                let job = self
                    .pending_captures
                    .remove(&job_id)
                    .unwrap_or(PendingCapture {
                        ipc_capture_id: None,
                        card_style: self.manager_form.share_card_style,
                        watermark: self.manager_form.share_watermark,
                        copy_to_clipboard: true,
                        save: true,
                        out_path: None,
                        close_after: false,
                        expected_revision: self.hub.revision(),
                        rendered_at: Local::now()
                            .to_rfc3339_opts(chrono::SecondsFormat::Secs, false),
                    });
                let opts = ShareOptions {
                    card_style: job.card_style,
                    watermark: job.watermark,
                    copy_to_clipboard: job.copy_to_clipboard,
                    save: job.save,
                    out_path: job.out_path.clone(),
                    surface_slug: slug.clone(),
                    theme: self.theme.clone(),
                };
                match save_and_copy_shot(
                    shot.rgba.as_ref(),
                    shot.size.width,
                    shot.size.height,
                    &opts,
                    &self.config_path,
                    self.backend.as_ref(),
                ) {
                    Ok(saved) => {
                        let (msg, log_msg, out_path_str) = if let Some(path) = &saved.path {
                            let name = path
                                .file_name()
                                .map(|n| n.to_string_lossy().into_owned())
                                .unwrap_or_else(|| path.display().to_string());
                            let clip_hint = if saved.copied_to_clipboard {
                                "Copied to clipboard (Ctrl+V ready) & saved"
                            } else {
                                "Saved"
                            };
                            let summary =
                                format!("{clip_hint}: {name} ({}×{})", saved.width, saved.height);
                            let full = format!("{summary} -> {}", path.display());
                            (summary, full, path.display().to_string())
                        } else {
                            let summary = if saved.copied_to_clipboard {
                                format!(
                                    "Copied to clipboard (Ctrl+V ready, not saved) ({}×{})",
                                    saved.width, saved.height
                                )
                            } else {
                                format!("Captured (not saved) ({}×{})", saved.width, saved.height)
                            };
                            (summary.clone(), summary, String::new())
                        };
                        self.manager_form.notice = Some((msg.clone(), false));
                        self.preview_notice = Some(msg);
                        self.hub.push_log(LogEntry {
                            timestamp: Utc::now(),
                            source: "share".into(),
                            level: LogLevel::Success,
                            message: log_msg,
                        });
                        if let Some(cid) = job.ipc_capture_id {
                            self.hub.complete_capture(
                                cid,
                                Ok(CaptureOutput {
                                    path: out_path_str,
                                    width: saved.width,
                                    height: saved.height,
                                    rendered_at: job.rendered_at,
                                    copied_to_clipboard: saved.copied_to_clipboard,
                                }),
                            );
                        }
                    }
                    Err(err) => {
                        let msg = format!("Snapshot capture failed: {err}");
                        self.manager_form.notice = Some((msg.clone(), true));
                        self.preview_notice = Some(msg.clone());
                        if let Some(cid) = job.ipc_capture_id {
                            self.hub.complete_capture(cid, Err(msg));
                        }
                    }
                }
                if job.close_after
                    && matches!(self.windows.get(&id), Some(WindowRole::LockPreview { .. }))
                {
                    let removed = self.windows.remove(&id);
                    self.cleanup_window_geometry(id, removed.as_ref());
                    return window::close(id);
                }
                Task::none()
            }
            Message::ClosePreview => self.close_preview_windows(),
            Message::Tick => self.handle_tick(),
            #[cfg(target_os = "macos")]
            Message::TrayPoll => {
                self.main_thread_tray.poll(!self.permissions.all_granted);
                Task::none()
            }
            Message::OverlayFrame => {
                self.handle_overlay_frame();
                Task::none()
            }
            Message::WindowOpened(id) => {
                let backend = Arc::clone(&self.backend);
                match self.windows.get(&id).cloned() {
                    Some(WindowRole::Surface {
                        policy, monitor, ..
                    }) => {
                        let is_lock = policy.surface == SurfaceKind::Lock;
                        let is_macos_lock = cfg!(target_os = "macos") && is_lock;
                        let cfg_task = window::run(id, move |win| {
                            if let Ok(handle) = win.window_handle() {
                                if let Err(err) =
                                    backend.configure_surface_window(handle.as_raw(), policy)
                                {
                                    warn!(%err, ?policy, "failed to configure surface window");
                                }
                                if is_lock
                                    && let Err(err) = backend.set_window_bounds(
                                        handle.as_raw(),
                                        monitor.x,
                                        monitor.y,
                                        monitor.width,
                                        monitor.height,
                                    )
                                {
                                    warn!(?err, "failed to enforce physical lock window bounds");
                                }
                            }
                            Message::WindowConfigured(id)
                        });
                        if is_macos_lock {
                            // Re-assert level (1000) & full screen frame after winit finishes its
                            // initial post-open layout pass so Menu Bar & Dock stay fully covered.
                            let reassert = Task::perform(
                                async move {
                                    tokio::time::sleep(Duration::from_millis(180)).await;
                                    id
                                },
                                Message::ReassertLockWindow,
                            );
                            Task::batch([cfg_task, reassert])
                        } else {
                            cfg_task
                        }
                    }
                    Some(WindowRole::Manager | WindowRole::LockPreview { .. }) => {
                        let win_theme = self.app_window_theme();
                        window::run(id, move |win| {
                            if let Ok(handle) = win.window_handle() {
                                let _ = backend.style_app_window(handle.as_raw(), win_theme);
                            }
                            Message::WindowConfigured(id)
                        })
                    }
                    Some(WindowRole::RemoteUnlock) => {
                        let win_theme = self.app_window_theme();
                        let above_lock = !self.snapshot.status.capabilities.ghost_capture_exclusion
                            || cfg!(target_os = "macos");
                        Task::batch([
                            window::run(id, move |win| {
                                if let Ok(handle) = win.window_handle() {
                                    let _ = backend.style_app_window(handle.as_raw(), win_theme);
                                    let _ = backend
                                        .configure_unlock_window(handle.as_raw(), above_lock);
                                }
                                Message::WindowConfigured(id)
                            }),
                            window::gain_focus(id),
                            operation::focus(remote_unlock_input_id()),
                        ])
                    }
                    None => Task::none(),
                }
            }
            Message::ReassertLockWindow(id) => {
                if let Some(WindowRole::Surface { policy, .. }) = self.windows.get(&id).cloned() {
                    let backend = Arc::clone(&self.backend);
                    return window::run(id, move |win| {
                        if let Ok(handle) = win.window_handle() {
                            let _ = backend.configure_surface_window(handle.as_raw(), policy);
                        }
                        Message::WindowConfigured(id)
                    });
                }
                Task::none()
            }
            Message::WindowConfigured(_id) => Task::none(),
            Message::WindowCloseRequested(id) => match self.windows.get(&id) {
                Some(WindowRole::Manager | WindowRole::LockPreview { .. }) => {
                    self.windows.remove(&id);
                    if self.capturing_window == Some(id) {
                        self.capturing_window = None;
                    }
                    window::close(id)
                }
                Some(WindowRole::RemoteUnlock) => {
                    self.windows.remove(&id);
                    self.remote_unlock_input.clear();
                    self.remote_unlock_is_error = false;
                    window::close(id)
                }
                Some(WindowRole::Surface {
                    surface: SurfaceKind::Lock,
                    ..
                }) if !self.supports_security_lock() => self.exit_lock_with_intent(None),
                _ => Task::none(),
            },
            Message::WindowClosed(id) => {
                let removed = self.windows.remove(&id);
                self.cleanup_window_geometry(id, removed.as_ref());
                if self.locked
                    && matches!(
                        removed,
                        Some(WindowRole::Surface {
                            surface: SurfaceKind::Lock,
                            ..
                        })
                    )
                {
                    if self.supports_security_lock() {
                        warn!(
                            "lock window closed unexpectedly while locked — triggering hard lock"
                        );
                        let _ = self.backend.trigger_system_hard_lock();
                    } else {
                        return self.exit_lock_with_intent(None);
                    }
                }
                Task::none()
            }
            Message::Noop => Task::none(),
        }
    }

    fn view(&self, window_id: window::Id) -> Element<'_, Message> {
        match self.windows.get(&window_id) {
            Some(WindowRole::Manager) => {
                let selected_lock_has_override = match &self.manager_form.lock_monitor_target {
                    LockMonitorTarget::Monitor(name) => {
                        self.config.surfaces.lock_monitors.contains_key(name)
                    }
                    _ => false,
                };
                render_manager(ManagerViewData {
                    form: &self.manager_form,
                    config: &self.config,
                    theme: &self.theme,
                    snapshot: &self.snapshot,
                    monitors: &self.monitors,
                    layouts: &self.layouts_list,
                    active_layouts: &self.active_layouts,
                    modules: &self.modules_list,
                    overlays: &self.overlays_list,
                    selected_lock_layout: &self.selected_lock_layout,
                    selected_lock_modules: &self.selected_lock_modules,
                    selected_lock_has_override,
                    panels: &self.panels_list,
                    plugins: &self.plugins_list,
                    hotkey_status: &self.hotkey_status,
                    permissions: &self.permissions,
                    has_demo_data: has_demo_data(&self.snapshot),
                    config_path: &self.config_path_display,
                })
                .map(Message::Manager)
            }
            Some(WindowRole::RemoteUnlock) => self.render_remote_unlock_dialog(),
            Some(WindowRole::LockPreview {
                is_primary,
                monitor_name,
            }) => {
                let is_primary = *is_primary;
                let doc = self
                    .cached_lock_doc_for_preview(is_primary, monitor_name)
                    .expect("cached lock layout exists");
                let metrics = lock_preview_metrics_for_monitors(
                    &self.monitors,
                    is_primary,
                    monitor_name,
                    Some(doc),
                );
                let ctx = ViewContext {
                    surface: SurfaceKind::Lock,
                    snapshot: &self.snapshot,
                    config: &self.config,
                    theme: &self.theme,
                    now: self.now,
                    password_len: 4,
                    feedback: if is_primary {
                        "SAFE PREVIEW · Live config & modules · No hooks armed"
                    } else {
                        "SAFE PREVIEW (SECONDARY MONITOR)"
                    },
                    feedback_is_error: false,
                    is_primary,
                    monitor_name: monitor_name.as_str(),
                    viewport_width: metrics.canvas_width,
                    viewport_height: metrics.canvas_height,
                    geometry: self.window_geometries.get(&window_id).cloned(),
                };
                let base_preview: Element<'_, Message> =
                    container(render_surface(&ctx, doc).map(Message::SurfaceUi))
                        .width(Length::Fill)
                        .height(Length::Fill)
                        .style(|_| container::Style {
                            // Subtle bright-slate preview desktop tone so Shield Opacity changes are
                            // visibly reflected live while dragging the opacity slider.
                            background: Some(Color::from_rgb(0.22, 0.30, 0.42).into()),
                            ..Default::default()
                        })
                        .into();
                let surface_view: Element<'_, Message> = if !self.active_lock_overlays.is_empty() {
                    let ov_canvas = self.build_lock_overlay_canvas(window_id);
                    stack![base_preview, ov_canvas]
                        .width(Length::Fill)
                        .height(Length::Fill)
                        .into()
                } else {
                    base_preview
                };

                // Hide the preview toolbar for 1 frame while capturing a clean screenshot.
                if self.capturing_window == Some(window_id) {
                    return surface_view;
                }

                let pal = Palette::from_theme(&self.theme);
                // Keep the interactive SAFE PREVIEW toolbar at normal crisp UI size even when the
                // preview window downscales a large monitor canvas (e.g. 2560×1440 @ scale = 1.0).
                let inv = (1.0 / metrics.scale_factor).clamp(1.0, 3.0);
                let b_font = (12.0 * inv).round();
                let b_notice_font = (11.0 * inv).round();
                let b_dot = 7.0 * inv;
                let b_gap = 8.0 * inv;
                let b_radius = 7.0 * inv;
                let pill_pad = Padding::from([(5.0 * inv).round(), (11.0 * inv).round()]);
                let btn_pad = Padding::from([(6.0 * inv).round(), (13.0 * inv).round()]);
                let bar_pad = Padding::from([(8.0 * inv).round(), (16.0 * inv).round()]);
                let make_pill =
                    |label: String, active: bool, target_primary: bool, target_name: String| {
                        let on_accent = pal.on_accent();
                        button(
                            text(label)
                                .size(b_font)
                                .font(FONT_SEMIBOLD)
                                .color(if active {
                                    on_accent
                                } else {
                                    Color::from_rgb(0.86, 0.90, 0.96)
                                })
                                .wrapping(text::Wrapping::None),
                        )
                        .padding(pill_pad)
                        .style(move |_, status| {
                            let bg = if active {
                                pal.accent
                            } else if matches!(status, button::Status::Hovered) {
                                if pal.is_light {
                                    with_alpha(Color::WHITE, 0.22)
                                } else {
                                    with_alpha(pal.elevated, 0.9)
                                }
                            } else if pal.is_light {
                                with_alpha(Color::WHITE, 0.12)
                            } else {
                                with_alpha(pal.elevated, 0.45)
                            };
                            button::Style {
                                background: Some(bg.into()),
                                text_color: if active { on_accent } else { Color::WHITE },
                                border: Border {
                                    color: if active {
                                        pal.accent
                                    } else if pal.is_light {
                                        with_alpha(Color::WHITE, 0.20)
                                    } else {
                                        pal.border_subtle
                                    },
                                    width: 1.0,
                                    radius: b_radius.into(),
                                },
                                ..Default::default()
                            }
                        })
                        .on_press(Message::SetPreviewRole(
                            window_id,
                            target_primary,
                            target_name,
                        ))
                    };

                let slug = if is_primary {
                    "lock-primary".to_string()
                } else {
                    "lock-secondary".to_string()
                };
                let mut bar_row = row![
                    status_dot(pal.warn, b_dot),
                    text(format!("SAFE PREVIEW · {monitor_name}"))
                        .size(b_font)
                        .font(FONT_SEMIBOLD)
                        .color(Color::from_rgb(0.98, 0.78, 0.24)),
                ]
                .spacing(b_gap)
                .align_y(Alignment::Center);

                if self.monitors.len() > 1 {
                    for (idx, m) in self.monitors.iter().enumerate() {
                        let active = (m.is_primary && is_primary)
                            || (!m.is_primary && !is_primary && monitor_name == &m.name);
                        let label = if m.is_primary {
                            format!("Display {} (Primary)", idx + 1)
                        } else {
                            format!("Display {}", idx + 1)
                        };
                        bar_row =
                            bar_row.push(make_pill(label, active, m.is_primary, m.name.clone()));
                    }
                } else {
                    let primary_name = self
                        .monitors
                        .first()
                        .map(|m| m.name.clone())
                        .unwrap_or_else(|| "DISPLAY1".into());
                    bar_row = bar_row
                        .push(make_pill("Primary".into(), is_primary, true, primary_name))
                        .push(make_pill(
                            "Secondary (Default)".into(),
                            !is_primary,
                            false,
                            "SECONDARY".into(),
                        ));
                }

                if self.snapshot.status.monitors > 1 {
                    bar_row = bar_row.push(
                        button(
                            text(format!("All Screens ({})", self.snapshot.status.monitors))
                                .size(b_font)
                                .font(FONT_SEMIBOLD)
                                .color(Color::from_rgb(0.82, 0.91, 1.0))
                                .wrapping(text::Wrapping::None),
                        )
                        .padding(pill_pad)
                        .style(move |_, _| button::Style {
                            background: Some(with_alpha(pal.info, 0.22).into()),
                            text_color: Color::WHITE,
                            border: Border {
                                color: with_alpha(pal.info, 0.48),
                                width: 1.0,
                                radius: b_radius.into(),
                            },
                            ..Default::default()
                        })
                        .on_press(Message::OpenAllLockPreviews),
                    );
                }

                if let Some(notice) = &self.preview_notice {
                    bar_row = bar_row.push(
                        text(notice.as_str())
                            .size(b_notice_font)
                            .color(pal.success)
                            .wrapping(text::Wrapping::None),
                    );
                }

                bar_row = bar_row
                    .push(space().width(Length::Fill))
                    .push(
                        button(
                            text("Capture")
                                .size(b_font)
                                .font(FONT_SEMIBOLD)
                                .color(pal.on_accent())
                                .wrapping(text::Wrapping::None),
                        )
                        .padding(btn_pad)
                        .style(move |_, _| button::Style {
                            background: Some(pal.accent.into()),
                            text_color: pal.on_accent(),
                            border: Border {
                                radius: b_radius.into(),
                                ..Default::default()
                            },
                            ..Default::default()
                        })
                        .on_press(Message::RequestWindowCapture(window_id, slug)),
                    )
                    .push(
                        button(
                            text("Exit Preview")
                                .size(b_font)
                                .font(FONT_SEMIBOLD)
                                .color(Color::WHITE)
                                .wrapping(text::Wrapping::None),
                        )
                        .padding(btn_pad)
                        .style(move |_, _| button::Style {
                            background: Some(Color::from_rgb(0.82, 0.25, 0.25).into()),
                            text_color: Color::WHITE,
                            border: Border {
                                radius: b_radius.into(),
                                ..Default::default()
                            },
                            ..Default::default()
                        })
                        .on_press(Message::ClosePreview),
                    );

                let banner = container(bar_row.width(Length::Fill))
                    .padding(bar_pad)
                    .width(Length::Fill)
                    .style(|_| container::Style {
                        background: Some(Color::from_rgb(0.11, 0.10, 0.07).into()),
                        ..Default::default()
                    });

                column![banner, surface_view]
                    .width(Length::Fill)
                    .height(Length::Fill)
                    .into()
            }
            Some(WindowRole::Surface {
                surface,
                instance_id,
                monitor,
                ..
            }) => {
                if *surface == SurfaceKind::Lock && self.locked && self.lock_blacked_out {
                    // Pure #000000 software blackout: OLED pixels turn off completely while
                    // Windows display, DWM, Computer-Use agents, and Remote Desktop stay 100% awake.
                    return container(space().width(Length::Fill).height(Length::Fill))
                        .width(Length::Fill)
                        .height(Length::Fill)
                        .style(|_| container::Style {
                            background: Some(Color::BLACK.into()),
                            ..Default::default()
                        })
                        .into();
                }

                let panel_dto = instance_id
                    .as_deref()
                    .and_then(|pid| self.panels_list.iter().find(|p| p.spec.id == pid));

                let doc = if *surface == SurfaceKind::Lock {
                    self.cached_lock_monitors
                        .get(&monitor.name)
                        .or_else(|| {
                            self.cached_layouts
                                .get(&(SurfaceKind::Lock, monitor.is_primary))
                        })
                        .expect("cached lock layout exists")
                } else if let Some(pid) = instance_id.as_deref()
                    && let Some(pdoc) = self.cached_panel_layouts.get(pid)
                {
                    pdoc
                } else {
                    self.cached_layouts
                        .get(&(*surface, true))
                        .expect("cached layout exists")
                };
                let ui_scale = self.scale_factor(window_id).max(0.5);
                let (vp_w, vp_h) = match surface {
                    SurfaceKind::Lock => {
                        let logical = logical_monitor_rect(monitor);
                        (
                            (logical.width.max(320) as f32 / ui_scale).max(320.0),
                            (logical.height.max(240) as f32 / ui_scale).max(240.0),
                        )
                    }
                    SurfaceKind::Panel => {
                        if let Some(p) = panel_dto {
                            (
                                (p.spec.width.max(220) as f32 / ui_scale).max(220.0),
                                (p.spec.height.max(120) as f32 / ui_scale).max(120.0),
                            )
                        } else {
                            (390.0 / ui_scale, 320.0 / ui_scale)
                        }
                    }
                };
                let ctx = ViewContext {
                    surface: *surface,
                    snapshot: &self.snapshot,
                    config: &self.config,
                    theme: &self.theme,
                    now: self.now,
                    password_len: self.password_buf.len(),
                    feedback: &self.feedback,
                    feedback_is_error: self.feedback_is_error,
                    is_primary: monitor.is_primary,
                    monitor_name: monitor.name.as_str(),
                    viewport_width: vp_w,
                    viewport_height: vp_h,
                    geometry: self.window_geometries.get(&window_id).cloned(),
                };
                let rendered = render_surface(&ctx, doc).map(Message::SurfaceUi);
                let base_body: Element<'_, Message> =
                    if *surface == SurfaceKind::Lock && self.config.display.oled_pixel_shift {
                        let minute_step = (self.now.timestamp().max(0) / 60) as u64;
                        let pad = oled_pixel_shift_padding(minute_step);
                        let bg = to_color(self.theme.bg_primary_rgba());
                        container(rendered)
                            .padding(pad)
                            .width(Length::Fill)
                            .height(Length::Fill)
                            .style(move |_| container::Style {
                                background: Some(bg.into()),
                                ..Default::default()
                            })
                            .into()
                    } else {
                        rendered
                    };
                let body: Element<'_, Message> =
                    if *surface == SurfaceKind::Lock && !self.active_lock_overlays.is_empty() {
                        let ov_canvas = self.build_lock_overlay_canvas(window_id);
                        stack![base_body, ov_canvas]
                            .width(Length::Fill)
                            .height(Length::Fill)
                            .into()
                    } else {
                        base_body
                    };

                let is_editing = self.capturing_window != Some(window_id)
                    && panel_dto.is_some_and(|p| p.editable);

                if is_editing {
                    let pal = Palette::from_theme(&self.theme);
                    let edit_pid = instance_id
                        .clone()
                        .unwrap_or_else(|| surface.as_str().to_string());
                    let drag_handle = mouse_area(
                        container(
                            row![
                                status_dot(pal.accent, 6.0),
                                text("DRAG · RESIZE EDGES")
                                    .size(10)
                                    .font(FONT_SEMIBOLD)
                                    .color(pal.accent)
                                    .wrapping(text::Wrapping::None),
                                space().width(Length::Fill),
                                button(
                                    text("Pin & Lock")
                                        .size(11)
                                        .font(FONT_SEMIBOLD)
                                        .color(pal.on_accent())
                                        .wrapping(text::Wrapping::None),
                                )
                                .padding(Padding::from([3, 10]))
                                .style(move |_, _| button::Style {
                                    background: Some(pal.accent.into()),
                                    text_color: pal.on_accent(),
                                    border: Border {
                                        radius: 6.0.into(),
                                        ..Default::default()
                                    },
                                    ..Default::default()
                                })
                                .on_press(Message::FinishPanelEdit(edit_pid)),
                            ]
                            .spacing(8)
                            .align_y(Alignment::Center)
                            .width(Length::Fill),
                        )
                        .padding(Padding::from([6, 12]))
                        .width(Length::Fill)
                        .style(move |_| container::Style {
                            background: Some(with_alpha(pal.accent, 0.16).into()),
                            ..Default::default()
                        }),
                    )
                    .interaction(mouse::Interaction::Grab)
                    .on_press(Message::DragSurfaceWindow(window_id));

                    let resize_zone = |w: Length,
                                       h: Length,
                                       dir: window::Direction,
                                       cursor: mouse::Interaction,
                                       accent_grip: bool|
                     -> Element<'_, Message> {
                        let inner: Element<'_, Message> = if accent_grip {
                            container(space().width(Length::Fill).height(Length::Fill))
                                .width(w)
                                .height(h)
                                .style(move |_| container::Style {
                                    background: Some(with_alpha(pal.accent, 0.72).into()),
                                    border: Border {
                                        radius: 3.0.into(),
                                        ..Default::default()
                                    },
                                    ..Default::default()
                                })
                                .into()
                        } else {
                            space().width(w).height(h).into()
                        };
                        mouse_area(inner)
                            .interaction(cursor)
                            .on_press(Message::DragResizeSurfaceWindow(window_id, dir))
                            .into()
                    };

                    let top_edge = row![
                        resize_zone(
                            Length::Fixed(10.0),
                            Length::Fixed(6.0),
                            window::Direction::NorthWest,
                            mouse::Interaction::ResizingDiagonallyDown,
                            false,
                        ),
                        resize_zone(
                            Length::Fill,
                            Length::Fixed(6.0),
                            window::Direction::North,
                            mouse::Interaction::ResizingVertically,
                            false,
                        ),
                        resize_zone(
                            Length::Fixed(10.0),
                            Length::Fixed(6.0),
                            window::Direction::NorthEast,
                            mouse::Interaction::ResizingDiagonallyUp,
                            false,
                        ),
                    ]
                    .width(Length::Fill);

                    let mid_row = row![
                        resize_zone(
                            Length::Fixed(6.0),
                            Length::Fill,
                            window::Direction::West,
                            mouse::Interaction::ResizingHorizontally,
                            false,
                        ),
                        column![drag_handle, body]
                            .width(Length::Fill)
                            .height(Length::Fill),
                        resize_zone(
                            Length::Fixed(6.0),
                            Length::Fill,
                            window::Direction::East,
                            mouse::Interaction::ResizingHorizontally,
                            false,
                        ),
                    ]
                    .width(Length::Fill)
                    .height(Length::Fill);

                    let bottom_edge = row![
                        resize_zone(
                            Length::Fixed(10.0),
                            Length::Fixed(8.0),
                            window::Direction::SouthWest,
                            mouse::Interaction::ResizingDiagonallyUp,
                            false,
                        ),
                        resize_zone(
                            Length::Fill,
                            Length::Fixed(8.0),
                            window::Direction::South,
                            mouse::Interaction::ResizingVertically,
                            false,
                        ),
                        resize_zone(
                            Length::Fixed(14.0),
                            Length::Fixed(8.0),
                            window::Direction::SouthEast,
                            mouse::Interaction::ResizingDiagonallyDown,
                            true,
                        ),
                    ]
                    .width(Length::Fill);

                    column![top_edge, mid_row, bottom_edge]
                        .width(Length::Fill)
                        .height(Length::Fill)
                        .into()
                } else if *surface == SurfaceKind::Panel
                    && self.capturing_window != Some(window_id)
                    && let Some(p) = panel_dto
                    && p.spec.ephemeral
                {
                    let pal = Palette::from_theme(&self.theme);
                    let ttl_label = match p.ttl_remaining_secs {
                        Some(secs) if secs >= 60 => format!("{}m {:02}s", secs / 60, secs % 60),
                        Some(secs) => format!("{secs}s"),
                        None => "TEMP".to_string(),
                    };
                    let mut bar = iced::widget::Row::new()
                        .spacing(6)
                        .align_y(Alignment::Center)
                        .width(Length::Fill)
                        .push(status_dot(pal.warn, 6.0))
                        .push(
                            text("TEMP")
                                .size(10)
                                .font(FONT_SEMIBOLD)
                                .line_height(text::LineHeight::Relative(1.0))
                                .align_y(iced::alignment::Vertical::Center)
                                .color(pal.warn),
                        )
                        .push(
                            text(format!("· {ttl_label}"))
                                .size(10)
                                .font(crate::design::FONT_MONO)
                                .line_height(text::LineHeight::Relative(1.0))
                                .align_y(iced::alignment::Vertical::Center)
                                .color(pal.text_muted),
                        )
                        .push(space().width(Length::Fill));

                    if !p.spec.click_through {
                        let dismiss_pid = instance_id
                            .clone()
                            .unwrap_or_else(|| surface.as_str().to_string());
                        // Vector `×`, the same icon every other close button uses: a font `×` glyph
                        // sits on the font's math axis, so its ink drifts below the button box.
                        let close_btn = button(
                            container(close_icon(pal.text_muted, 9.0))
                                .width(Length::Fixed(13.0))
                                .height(Length::Fixed(13.0))
                                .align_x(iced::alignment::Horizontal::Center)
                                .align_y(iced::alignment::Vertical::Center),
                        )
                        .padding(Padding::from([2, 6]))
                        .style(move |_, status| {
                            let hovered = matches!(status, button::Status::Hovered);
                            button::Style {
                                background: Some(
                                    if hovered {
                                        with_alpha(pal.danger, 0.22)
                                    } else {
                                        Color::TRANSPARENT
                                    }
                                    .into(),
                                ),
                                text_color: pal.text_muted,
                                border: Border {
                                    color: Color::TRANSPARENT,
                                    width: 0.0,
                                    radius: 5.0.into(),
                                },
                                ..Default::default()
                            }
                        })
                        .on_press(Message::DismissEphemeralPanel(dismiss_pid));
                        bar = bar.push(close_btn);
                    }

                    let header_bar = container(bar)
                        .padding(Padding::from([4, 10]))
                        .width(Length::Fill)
                        .style(move |_| container::Style {
                            background: Some(pal.elevated.into()),
                            border: Border {
                                color: pal.border_subtle,
                                width: 1.0,
                                radius: iced::border::Radius {
                                    top_left: 8.0,
                                    top_right: 8.0,
                                    bottom_right: 0.0,
                                    bottom_left: 0.0,
                                },
                            },
                            ..Default::default()
                        });

                    column![
                        header_bar,
                        container(body).width(Length::Fill).height(Length::Fill),
                    ]
                    .width(Length::Fill)
                    .height(Length::Fill)
                    .into()
                } else {
                    body
                }
            }
            None => space().into(),
        }
    }

    fn handle_manager_action(&mut self, action: ManagerAction) -> Task<Message> {
        match action {
            ManagerAction::SelectTab(tab) => {
                self.manager_form.tab = tab;
                self.manager_form.notice = None;
                operation::snap_to(
                    manager_scroll_id(),
                    iced::widget::scrollable::RelativeOffset::START,
                )
            }
            ManagerAction::SelectLockSubTab(sub) => {
                self.manager_form.lock_sub_tab = sub;
                self.manager_form.notice = None;
                operation::snap_to(
                    manager_scroll_id(),
                    iced::widget::scrollable::RelativeOffset::START,
                )
            }
            ManagerAction::OpenLockSecurity => {
                self.manager_form.tab = ManagerTab::LockScreen;
                self.manager_form.lock_sub_tab = LockScreenSubTab::Security;
                self.manager_form.notice = None;
                operation::snap_to(
                    manager_scroll_id(),
                    iced::widget::scrollable::RelativeOffset::START,
                )
            }
            ManagerAction::SetLockOpacity(val) => {
                self.config.display.opacity = val.clamp(0.60, 1.0);
                let _ = self.config.save(&self.config_path);
                Task::none()
            }
            ManagerAction::HeadlineChanged(s) => {
                self.manager_form.headline_input = s.clone();
                // Reflect headline immediately in live Lock Preview & surfaces before disk save.
                self.config.general.headline = s;
                Task::none()
            }
            ManagerAction::IdleMinsChanged(s) => {
                self.manager_form.idle_mins_input = s;
                Task::none()
            }
            ManagerAction::SetIdleAutoLockMins(mins) => {
                self.config.general.idle_auto_lock_secs = mins.saturating_mul(60);
                self.manager_form.idle_mins_input = mins.to_string();
                self.last_unlocked_at = Instant::now();
                let _ = self.config.save(&self.config_path);
                let msg = if mins == 0 {
                    if self.supports_security_lock() {
                        "Idle Auto-Lock disabled".into()
                    } else {
                        "Idle Auto-Display disabled".into()
                    }
                } else if !self.supports_security_lock() {
                    format!(
                        "Idle Auto-Display enabled: opens Ambient Display after {mins} min idle"
                    )
                } else if self.config.security.password_hash.is_none() {
                    format!(
                        "Idle Auto-Lock set to {mins} min (set an unlock password above to activate)"
                    )
                } else {
                    format!("Idle Auto-Lock enabled: locks after {mins} min without input")
                };
                self.manager_form.notice = Some((msg, false));
                Task::none()
            }
            ManagerAction::SaveHeadline => {
                self.config.general.headline = self.manager_form.headline_input.trim().into();
                self.manager_form.headline_input = self.config.general.headline.clone();
                let _ = self.config.save(&self.config_path);
                self.manager_form.notice = Some(("Saved Lock Screen headline".into(), false));
                Task::none()
            }
            ManagerAction::SaveIdleAutoLock => {
                let trimmed = self.manager_form.idle_mins_input.trim();
                let mins = match trimmed.parse::<u64>() {
                    Ok(v) => v.min(1_440),
                    Err(_) => {
                        self.manager_form.notice = Some((
                            "Enter a whole number of minutes (0 to disable).".into(),
                            true,
                        ));
                        return Task::none();
                    }
                };
                self.config.general.idle_auto_lock_secs = mins.saturating_mul(60);
                self.manager_form.idle_mins_input = mins.to_string();
                self.last_unlocked_at = Instant::now();
                let _ = self.config.save(&self.config_path);
                let msg = if mins == 0 {
                    if self.supports_security_lock() {
                        "Idle Auto-Lock disabled".into()
                    } else {
                        "Idle Auto-Display disabled".into()
                    }
                } else if self.supports_security_lock() {
                    format!("Idle Auto-Lock saved: locks after {mins} min without input")
                } else {
                    format!("Idle Auto-Display saved: opens after {mins} min without input")
                };
                self.manager_form.notice = Some((msg, false));
                Task::none()
            }
            ManagerAction::SetScreenCareMode(mode) => {
                self.config.display.screen_care_mode = mode;
                let _ = self.config.save(&self.config_path);
                let msg = match mode {
                    ScreenCareMode::AlwaysOn => "Screen Care set to Always On".into(),
                    ScreenCareMode::SoftBlackout => format!(
                        "Screen Care set to Soft Blackout ({} min idle · 100% agent-safe)",
                        self.config.display.blackout_after_mins.max(1)
                    ),
                };
                self.manager_form.notice = Some((msg, false));
                Task::none()
            }
            ManagerAction::BlackoutMinsChanged(s) => {
                self.manager_form.blackout_mins_input = s;
                Task::none()
            }
            ManagerAction::PulseIntervalMinsChanged(s) => {
                self.manager_form.pulse_interval_mins_input = s;
                Task::none()
            }
            ManagerAction::PulseDurationSecsChanged(s) => {
                self.manager_form.pulse_duration_secs_input = s;
                Task::none()
            }
            ManagerAction::SaveScreenCare => {
                let blackout_mins = self
                    .manager_form
                    .blackout_mins_input
                    .trim()
                    .parse::<u32>()
                    .unwrap_or(self.config.display.blackout_after_mins)
                    .clamp(1, 120);
                let pulse_interval = self
                    .manager_form
                    .pulse_interval_mins_input
                    .trim()
                    .parse::<u32>()
                    .unwrap_or(self.config.display.pulse_interval_mins)
                    .min(240);
                let pulse_duration = self
                    .manager_form
                    .pulse_duration_secs_input
                    .trim()
                    .parse::<u32>()
                    .unwrap_or(self.config.display.pulse_duration_secs)
                    .clamp(5, 300);

                self.config.display.blackout_after_mins = blackout_mins;
                self.config.display.pulse_interval_mins = pulse_interval;
                self.config.display.pulse_duration_secs = pulse_duration;
                self.manager_form.blackout_mins_input = blackout_mins.to_string();
                self.manager_form.pulse_interval_mins_input = pulse_interval.to_string();
                self.manager_form.pulse_duration_secs_input = pulse_duration.to_string();
                let _ = self.config.save(&self.config_path);

                let summary = if pulse_interval > 0 {
                    format!(
                        "Saved Screen Care: blackout after {blackout_mins}m · pulse {pulse_duration}s every {pulse_interval}m"
                    )
                } else {
                    format!(
                        "Saved Screen Care: blackout after {blackout_mins}m · wake on physical touch"
                    )
                };
                self.manager_form.notice = Some((summary, false));
                Task::none()
            }
            ManagerAction::ToggleWakeOnAttention(enabled) => {
                self.config.display.wake_on_agent_attention = enabled;
                let _ = self.config.save(&self.config_path);
                Task::none()
            }
            ManagerAction::ToggleWakeOnOwnerNotice(enabled) => {
                self.config.display.wake_on_owner_notice = enabled;
                let _ = self.config.save(&self.config_path);
                Task::none()
            }
            ManagerAction::ToggleLockOverlay(overlay_id) => {
                if let Some(pos) = self
                    .config
                    .surfaces
                    .lock_overlays
                    .iter()
                    .position(|id| id == &overlay_id)
                {
                    self.config.surfaces.lock_overlays.remove(pos);
                    self.manager_form.notice =
                        Some((format!("Disabled Lock Overlay `{overlay_id}`"), false));
                } else {
                    self.config.surfaces.lock_overlays.push(overlay_id.clone());
                    let msg = if self.supports_security_lock() {
                        format!("Enabled Lock Overlay `{overlay_id}` (invisible to Remote Desktop)")
                    } else {
                        format!("Enabled Display Overlay `{overlay_id}`")
                    };
                    self.manager_form.notice = Some((msg, false));
                }
                let _ = self.config.save(&self.config_path);
                self.hub
                    .set_lock_overlays(self.config.surfaces.lock_overlays.clone());
                self.refresh_cached_state();
                Task::none()
            }
            ManagerAction::ToggleOledPixelShift(enabled) => {
                self.config.display.oled_pixel_shift = enabled;
                let _ = self.config.save(&self.config_path);
                Task::none()
            }
            ManagerAction::ToggleAllowOsDisplaySleep(allow) => {
                self.config.general.keep_awake_display = !allow;
                let _ = self.config.save(&self.config_path);
                let _ = self.backend.set_keep_awake(
                    self.config.general.keep_awake_always || self.locked,
                    self.config.general.keep_awake_display,
                );
                self.manager_form.notice = Some((
                    if allow {
                        "Hardware display sleep allowed (CLI-only agents; Computer-Use & RDP may pause if monitor powers off)."
                            .into()
                    } else {
                        "Display sleep prevented (recommended for Computer-Use agents & Remote Desktop)."
                            .into()
                    },
                    allow,
                ));
                Task::none()
            }
            ManagerAction::SetTheme(preset) => {
                self.config.display.theme = preset.clone();
                self.theme = VeilTheme::resolve(&preset, Some(&self.theme_path));
                let _ = self.config.save(&self.config_path);
                self.manager_form.notice = Some((format!("Switched theme to `{preset}`"), false));
                self.restyle_open_app_windows()
            }
            ManagerAction::ToggleShowSeconds(show) => {
                self.config.display.show_seconds = show;
                let _ = self.config.save(&self.config_path);
                Task::none()
            }
            ManagerAction::UseLayout {
                surface,
                role,
                layout_id,
            } => {
                if let Err(err) = self.hub.set_active_layout(surface, role, layout_id.clone()) {
                    self.manager_form.notice = Some((err, true));
                    return Task::none();
                }
                match (surface, role) {
                    (SurfaceKind::Lock, MonitorRole::Primary) => {
                        self.config.surfaces.lock_primary_layout = layout_id.clone();
                    }
                    (SurfaceKind::Lock, MonitorRole::Secondary) => {
                        self.config.surfaces.lock_secondary_layout = layout_id.clone();
                    }
                    (SurfaceKind::Lock, MonitorRole::All) => {
                        self.config.surfaces.lock_primary_layout = layout_id.clone();
                        self.config.surfaces.lock_secondary_layout = layout_id.clone();
                    }
                    (SurfaceKind::Panel, _) => {}
                }
                let _ = self.config.save(&self.config_path);
                self.refresh_cached_state();
                let surface_name = surface_display_name(surface);
                self.manager_form.notice =
                    Some((format!("Bound {surface_name} to `{layout_id}`"), false));
                Task::none()
            }
            ManagerAction::ToggleSurfaceModule {
                surface,
                id,
                enabled,
            } => {
                if surface == SurfaceKind::Lock {
                    let mut list = self.hub.lock_modules();
                    if let Some(item) = list.iter_mut().find(|m| m.id == id) {
                        item.enabled = enabled;
                    } else {
                        let mut m = SurfaceModuleConfig::new(id);
                        m.enabled = enabled;
                        list.push(m);
                    }
                    self.config.surfaces.lock_modules = list.clone();
                    let _ = self.config.save(&self.config_path);
                    self.hub.set_lock_modules(list);
                    self.refresh_cached_state();
                }
                Task::none()
            }
            ManagerAction::MoveSurfaceModule { surface, id, delta } => {
                if surface == SurfaceKind::Lock {
                    let mut list = self.hub.lock_modules();
                    if let Some(pos) = list.iter().position(|m| m.id == id) {
                        let target = (pos as isize + delta as isize)
                            .clamp(0, list.len().saturating_sub(1) as isize)
                            as usize;
                        if target != pos {
                            list.swap(pos, target);
                            self.config.surfaces.lock_modules = list.clone();
                            let _ = self.config.save(&self.config_path);
                            self.hub.set_lock_modules(list);
                            self.refresh_cached_state();
                        }
                    }
                }
                Task::none()
            }
            ManagerAction::ResetSurfaceModules(surface) => {
                if surface == SurfaceKind::Lock {
                    let defaults = default_lock_modules();
                    self.config.surfaces.lock_modules = defaults.clone();
                    let _ = self.config.save(&self.config_path);
                    self.hub.set_lock_modules(defaults);
                    self.refresh_cached_state();
                    self.manager_form.notice =
                        Some(("Reset Lock Screen module order to default".into(), false));
                }
                Task::none()
            }
            ManagerAction::PluginAction { id, action } => {
                match action {
                    PluginActionKind::Disable => {
                        self.config.plugins.enabled_opt_in.retain(|x| x != &id);
                        if !self.config.plugins.disabled.contains(&id) {
                            self.config.plugins.disabled.push(id.clone());
                        }
                        let _ = self.config.save(&self.config_path);
                    }
                    PluginActionKind::Enable => {
                        self.config.plugins.disabled.retain(|x| x != &id);
                        if !self.config.plugins.enabled_opt_in.contains(&id) {
                            self.config.plugins.enabled_opt_in.push(id.clone());
                        }
                        let _ = self.config.save(&self.config_path);
                    }
                    PluginActionKind::Restart => {}
                }
                self.hub.emit(HubEvent::PluginActionRequested {
                    id: id.clone(),
                    action,
                });
                let verb = match action {
                    PluginActionKind::Enable => "Enabled",
                    PluginActionKind::Disable => "Disabled",
                    PluginActionKind::Restart => "Restarted",
                };
                self.manager_form.notice = Some((format!("{verb} plugin `{id}`"), false));
                Task::none()
            }
            ManagerAction::OpenPluginControls(id) => {
                self.manager_form.expanded_plugin_controls = Some(id);
                Task::none()
            }
            ManagerAction::ClosePluginControls => {
                self.manager_form.expanded_plugin_controls = None;
                Task::none()
            }
            ManagerAction::PluginControlFieldChanged {
                control_key,
                field,
                value,
            } => {
                self.manager_form
                    .plugin_control_inputs
                    .insert((control_key, field), value);
                Task::none()
            }
            ManagerAction::PluginControlSubmit {
                plugin_id,
                control_id,
            } => {
                let Some(ctrl) = self
                    .plugins_list
                    .iter()
                    .find(|p| p.id == plugin_id)
                    .and_then(|p| p.controls.iter().find(|c| c.id == control_id))
                    .cloned()
                else {
                    self.manager_form.notice = Some(("Plugin control not found".into(), true));
                    return Task::none();
                };

                let control_key = format!("{plugin_id}:{control_id}");
                let mut map = serde_json::Map::new();
                let mut ttl_secs: Option<u64> = None;

                for field in &ctrl.fields {
                    let raw = self
                        .manager_form
                        .plugin_control_inputs
                        .get(&(control_key.clone(), field.key.clone()))
                        .map(String::as_str)
                        .unwrap_or(field.default_value.as_str())
                        .trim();

                    if ctrl.ttl_minutes_field.as_deref() == Some(field.key.as_str()) {
                        let mins = raw.parse::<u64>().unwrap_or(0);
                        if mins > 0 {
                            ttl_secs = Some(mins.saturating_mul(60));
                        }
                        continue;
                    }

                    let val = match field.kind {
                        PluginFieldKind::Toggle => serde_json::Value::Bool(matches!(
                            raw.to_ascii_lowercase().as_str(),
                            "true" | "1" | "yes"
                        )),
                        PluginFieldKind::Number => raw
                            .parse::<i64>()
                            .map(|n| serde_json::Value::Number(n.into()))
                            .unwrap_or_else(|_| serde_json::Value::String(raw.to_string())),
                        PluginFieldKind::Text => serde_json::Value::String(raw.to_string()),
                    };
                    map.insert(field.key.clone(), val);
                }

                if let Some(serde_json::Value::String(text_val)) = map.get("text")
                    && text_val.trim().is_empty()
                {
                    self.manager_form.notice =
                        Some(("Please enter a message before publishing".into(), true));
                    return Task::none();
                }

                self.hub.publish_channel(ChannelEntry {
                    namespace: ctrl.namespace.clone(),
                    key: ctrl.entry_key.clone(),
                    value: serde_json::Value::Object(map),
                    ttl_secs,
                    updated_at: Utc::now(),
                    persist: ctrl.persist,
                });
                self.refresh_cached_state();
                let ttl_hint = ttl_secs
                    .map(|s| format!(" (auto-clears in {}m)", s / 60))
                    .unwrap_or_default();
                self.manager_form.notice = Some((
                    format!(
                        "Published to custom/{}/{}{ttl_hint}",
                        ctrl.namespace, ctrl.entry_key
                    ),
                    false,
                ));
                Task::none()
            }
            ManagerAction::PluginControlClearEntry {
                namespace,
                entry_key,
            } => {
                let removed = self.hub.remove_channel(&namespace, &entry_key);
                self.refresh_cached_state();
                self.manager_form.notice = Some((
                    if removed {
                        format!("Cleared custom/{namespace}/{entry_key}")
                    } else {
                        format!("No active entry at custom/{namespace}/{entry_key}")
                    },
                    false,
                ));
                Task::none()
            }
            ManagerAction::PluginControlClearNamespace { namespace } => {
                let n = self.hub.clear_channel_namespace(&namespace);
                self.refresh_cached_state();
                self.manager_form.notice = Some((
                    format!("Cleared {n} entry(s) in custom/{namespace}/*"),
                    false,
                ));
                Task::none()
            }
            ManagerAction::OpenPluginsDir => {
                if let Some(dir) = self.config_path.parent().map(|p| p.join("plugins")) {
                    let _ = std::fs::create_dir_all(&dir);
                    if let Err(err) = self.backend.open_directory(&dir) {
                        self.manager_form.notice =
                            Some((format!("Could not open {}: {err}", dir.display()), true));
                    }
                }
                Task::none()
            }
            ManagerAction::ToggleLaunchAtStartup(enabled) => {
                if let Ok(exe) = std::env::current_exe() {
                    match self.backend.set_launch_at_startup(enabled, &exe) {
                        Ok(()) => {
                            self.config.general.launch_at_startup = enabled;
                            let _ = self.config.save(&self.config_path);
                            self.manager_form.notice = Some((
                                if enabled {
                                    "Enabled automatic startup on login".into()
                                } else {
                                    "Disabled automatic startup".into()
                                },
                                false,
                            ));
                        }
                        Err(e) => {
                            self.manager_form.notice =
                                Some((format!("Startup setting failed: {e}"), true));
                        }
                    }
                }
                Task::none()
            }
            ManagerAction::ToggleOpenManagerOnStart(enabled) => {
                self.config.general.open_manager_on_start = enabled;
                let _ = self.config.save(&self.config_path);
                Task::none()
            }
            ManagerAction::ToggleKeepAwake(enabled) => {
                self.config.general.keep_awake_always = enabled;
                let _ = self.config.save(&self.config_path);
                self.hub.set_keep_awake(enabled);
                Task::none()
            }
            ManagerAction::ToggleWatchdogFallback(enabled) => {
                self.config.security.fallback_lock_on_kill = enabled;
                let _ = self.config.save(&self.config_path);
                Task::none()
            }
            ManagerAction::ToggleSecureDesktopFallback(enabled) => {
                self.config.security.fallback_lock_on_secure_desktop = enabled;
                let _ = self.config.save(&self.config_path);
                Task::none()
            }
            ManagerAction::SetRdpSessionPolicy(policy) => {
                self.config.security.rdp_session_policy = policy;
                let _ = self.config.save(&self.config_path);
                let session = self.backend.desktop_session_kind();
                self.reconcile_desktop_session(session)
            }
            ManagerAction::DisarmRdpSuspendedLock => {
                self.open_remote_unlock_window(UnlockIntent::UnlockOnly)
            }
            ManagerAction::PasswordCurrentChanged(s) => {
                self.manager_form.password_current = s;
                Task::none()
            }
            ManagerAction::PasswordInputChanged(s) => {
                self.manager_form.password_input = s;
                Task::none()
            }
            ManagerAction::PasswordConfirmChanged(s) => {
                self.manager_form.password_confirm = s;
                Task::none()
            }
            ManagerAction::ToggleShowCurrentPassword => {
                self.manager_form.show_password_current = !self.manager_form.show_password_current;
                Task::none()
            }
            ManagerAction::ToggleShowNewPassword => {
                self.manager_form.show_password_input = !self.manager_form.show_password_input;
                Task::none()
            }
            ManagerAction::ToggleShowConfirmPassword => {
                self.manager_form.show_password_confirm = !self.manager_form.show_password_confirm;
                Task::none()
            }
            ManagerAction::SavePassword => {
                let current = self.manager_form.password_current.clone();
                let p1 = self.manager_form.password_input.clone();
                let p2 = self.manager_form.password_confirm.clone();
                if let Err(msg) = validate_password_update(
                    self.config.security.password_hash.as_deref(),
                    &current,
                    &p1,
                    &p2,
                ) {
                    self.manager_form.notice = Some((msg.into(), true));
                    return Task::none();
                }
                match hash_password(&p1) {
                    Ok(hash) => {
                        self.config.security.password_hash = Some(hash);
                        let _ = self.config.save(&self.config_path);
                        self.manager_form.password_current.clear();
                        self.manager_form.password_input.clear();
                        self.manager_form.password_confirm.clear();
                        self.manager_form.show_password_current = false;
                        self.manager_form.show_password_input = false;
                        self.manager_form.show_password_confirm = false;
                        self.manager_form.notice = Some((
                            "Lock password saved (Argon2id hashed in config.toml)".into(),
                            false,
                        ));
                    }
                    Err(e) => {
                        self.manager_form.notice = Some((e.to_string(), true));
                    }
                }
                Task::none()
            }
            ManagerAction::LockHotkeyChanged(s) => {
                self.manager_form.lock_hotkey_input = s;
                Task::none()
            }
            ManagerAction::PanelsHotkeyChanged(s) => {
                self.manager_form.panels_hotkey_input = s;
                Task::none()
            }
            ManagerAction::SaveHotkeys => {
                let lock_hk = self.manager_form.lock_hotkey_input.trim().to_string();
                let panels_hk = self.manager_form.panels_hotkey_input.trim().to_string();
                self.config.general.lock_hotkey = lock_hk.clone();
                self.config.general.panels_hotkey = panels_hk.clone();
                let _ = self.config.save(&self.config_path);
                self.hub.emit(HubEvent::HotkeysUpdated {
                    lock_hotkey: lock_hk,
                    panels_hotkey: panels_hk,
                });
                self.manager_form.notice = Some((
                    "Shortcuts saved and applied live (no restart needed)".into(),
                    false,
                ));
                Task::none()
            }
            ManagerAction::SelectLockMonitorTarget(target) => {
                self.manager_form.lock_monitor_target = target;
                self.refresh_cached_state();
                Task::none()
            }
            ManagerAction::SetLockMonitorLayout { target, layout_id } => {
                match target {
                    LockMonitorTarget::Primary => {
                        if let Err(err) = self.hub.set_active_layout(
                            SurfaceKind::Lock,
                            MonitorRole::Primary,
                            layout_id.clone(),
                        ) {
                            self.manager_form.notice = Some((err, true));
                            return Task::none();
                        }
                        self.config.surfaces.lock_primary_layout = layout_id.clone();
                    }
                    LockMonitorTarget::SecondaryDefault => {
                        if let Err(err) = self.hub.set_active_layout(
                            SurfaceKind::Lock,
                            MonitorRole::Secondary,
                            layout_id.clone(),
                        ) {
                            self.manager_form.notice = Some((err, true));
                            return Task::none();
                        }
                        self.config.surfaces.lock_secondary_layout = layout_id.clone();
                    }
                    LockMonitorTarget::Monitor(name) => {
                        let fallback_mods = self.hub.lock_modules_for_monitor(Some(&name), false);
                        let entry = self
                            .config
                            .surfaces
                            .lock_monitors
                            .entry(name)
                            .or_insert_with(|| MonitorLockConfig {
                                layout: layout_id.clone(),
                                modules: fallback_mods,
                            });
                        entry.layout = layout_id.clone();
                        self.hub
                            .set_lock_monitors(self.config.surfaces.lock_monitors.clone());
                    }
                }
                let _ = self.config.save(&self.config_path);
                self.refresh_cached_state();
                self.manager_form.notice =
                    Some((format!("Updated lock layout to `{layout_id}`"), false));
                Task::none()
            }
            ManagerAction::ToggleLockMonitorModule {
                target,
                id,
                enabled,
            } => {
                match target {
                    LockMonitorTarget::Primary => {
                        let mut list = self.hub.lock_modules();
                        if let Some(item) = list.iter_mut().find(|m| m.id == id) {
                            item.enabled = enabled;
                        } else {
                            let mut m = SurfaceModuleConfig::new(id);
                            m.enabled = enabled;
                            list.push(m);
                        }
                        self.config.surfaces.lock_modules = list.clone();
                        self.hub.set_lock_modules(list);
                    }
                    LockMonitorTarget::SecondaryDefault => {
                        let mut list = self.hub.lock_modules_for_monitor(None, false);
                        if let Some(item) = list.iter_mut().find(|m| m.id == id) {
                            item.enabled = enabled;
                        } else {
                            let mut m = SurfaceModuleConfig::new(id);
                            m.enabled = enabled;
                            list.push(m);
                        }
                        self.config.surfaces.lock_secondary_modules = list.clone();
                        self.hub.set_lock_secondary_modules(list);
                    }
                    LockMonitorTarget::Monitor(name) => {
                        let mut list = self.hub.lock_modules_for_monitor(Some(&name), false);
                        if let Some(item) = list.iter_mut().find(|m| m.id == id) {
                            item.enabled = enabled;
                        } else {
                            let mut m = SurfaceModuleConfig::new(id);
                            m.enabled = enabled;
                            list.push(m);
                        }
                        let cur_layout = self.hub.lock_layout_for_monitor(Some(&name), false);
                        self.config.surfaces.lock_monitors.insert(
                            name,
                            MonitorLockConfig {
                                layout: cur_layout,
                                modules: list,
                            },
                        );
                        self.hub
                            .set_lock_monitors(self.config.surfaces.lock_monitors.clone());
                    }
                }
                let _ = self.config.save(&self.config_path);
                self.refresh_cached_state();
                Task::none()
            }
            ManagerAction::MoveLockMonitorModule { target, id, delta } => {
                let mut list = match &target {
                    LockMonitorTarget::Primary => self.hub.lock_modules(),
                    LockMonitorTarget::SecondaryDefault => {
                        self.hub.lock_modules_for_monitor(None, false)
                    }
                    LockMonitorTarget::Monitor(name) => {
                        self.hub.lock_modules_for_monitor(Some(name), false)
                    }
                };
                if let Some(pos) = list.iter().position(|m| m.id == id) {
                    let dst = (pos as isize + delta as isize)
                        .clamp(0, list.len().saturating_sub(1) as isize)
                        as usize;
                    if dst != pos {
                        list.swap(pos, dst);
                        match target {
                            LockMonitorTarget::Primary => {
                                self.config.surfaces.lock_modules = list.clone();
                                self.hub.set_lock_modules(list);
                            }
                            LockMonitorTarget::SecondaryDefault => {
                                self.config.surfaces.lock_secondary_modules = list.clone();
                                self.hub.set_lock_secondary_modules(list);
                            }
                            LockMonitorTarget::Monitor(name) => {
                                let cur_layout =
                                    self.hub.lock_layout_for_monitor(Some(&name), false);
                                self.config.surfaces.lock_monitors.insert(
                                    name,
                                    MonitorLockConfig {
                                        layout: cur_layout,
                                        modules: list,
                                    },
                                );
                                self.hub
                                    .set_lock_monitors(self.config.surfaces.lock_monitors.clone());
                            }
                        }
                        let _ = self.config.save(&self.config_path);
                        self.refresh_cached_state();
                    }
                }
                Task::none()
            }
            ManagerAction::ResetLockMonitorModules(target) => {
                match target {
                    LockMonitorTarget::Primary => {
                        let defs = default_lock_modules();
                        self.config.surfaces.lock_modules = defs.clone();
                        self.hub.set_lock_modules(defs);
                    }
                    LockMonitorTarget::SecondaryDefault => {
                        let defs = default_lock_secondary_modules();
                        self.config.surfaces.lock_secondary_modules = defs.clone();
                        self.hub.set_lock_secondary_modules(defs);
                    }
                    LockMonitorTarget::Monitor(name) => {
                        self.config.surfaces.lock_monitors.remove(&name);
                        self.hub
                            .set_lock_monitors(self.config.surfaces.lock_monitors.clone());
                    }
                }
                let _ = self.config.save(&self.config_path);
                self.refresh_cached_state();
                self.manager_form.notice =
                    Some(("Reset lock monitor module configuration".into(), false));
                Task::none()
            }
            ManagerAction::OpenMonitorLockPreview(target) => match target {
                LockMonitorTarget::Primary => self.open_lock_preview_window(true),
                LockMonitorTarget::SecondaryDefault => self.open_lock_preview_window(false),
                LockMonitorTarget::Monitor(name) => {
                    self.open_lock_preview_for_monitor(false, Some(name))
                }
            },
            ManagerAction::OpenLockPreview => self.open_lock_preview_window(true),
            ManagerAction::OpenSecondaryLockPreview => self.open_lock_preview_window(false),
            ManagerAction::OpenAllLockPreviews => self.open_all_lock_previews(),
            ManagerAction::CaptureSurface(surface) => self.capture_surface(surface),
            ManagerAction::ToggleShareCardStyle(enabled) => {
                self.manager_form.share_card_style = enabled;
                Task::none()
            }
            ManagerAction::ToggleShareWatermark(enabled) => {
                self.manager_form.share_watermark = enabled;
                Task::none()
            }
            ManagerAction::OpenScreenshotsDir => {
                let dir = screenshots_dir(&self.config_path);
                let _ = std::fs::create_dir_all(&dir);
                if let Err(err) = self.backend.open_directory(&dir) {
                    self.manager_form.notice =
                        Some((format!("Could not open {}: {err}", dir.display()), true));
                }
                Task::none()
            }
            ManagerAction::EngageRealLock(mode) => self.enter_lock(mode),
            ManagerAction::PushDemoData => {
                seed_demo_data(&self.hub);
                self.refresh_cached_state();
                self.manager_form.notice = Some((
                    "Loaded demo agents, widgets, and logs — click Clear Demo Data anytime to remove them."
                        .into(),
                    false,
                ));
                Task::none()
            }
            ManagerAction::ClearDemoData => {
                let removed = clear_demo_data(&self.hub);
                self.refresh_cached_state();
                self.manager_form.notice = Some((
                    format!("Cleared {removed} demo entries (live plugin telemetry untouched)"),
                    false,
                ));
                Task::none()
            }
            ManagerAction::ClearCompletedAgents => {
                let mut removed = self.hub.clear_completed_agents();
                let stale_ids: Vec<String> = self
                    .hub
                    .snapshot()
                    .agents
                    .into_iter()
                    .filter(|a| a.status == AgentStatus::Stale)
                    .map(|a| a.id)
                    .collect();
                for id in stale_ids {
                    if self.hub.remove_agent(&id) {
                        removed += 1;
                    }
                }
                self.refresh_cached_state();
                self.manager_form.notice = Some((
                    format!("Cleared {removed} finished/stale agent entries"),
                    false,
                ));
                Task::none()
            }
            ManagerAction::ClearLogs => {
                self.hub.clear_logs();
                self.refresh_cached_state();
                Task::none()
            }
            ManagerAction::RequestPermission(kind) => {
                let _ = self.backend.request_permission(kind);
                self.permissions = self.backend.check_permissions();
                let label = match kind {
                    PermissionKind::Accessibility => "Accessibility",
                    PermissionKind::InputMonitoring => "Input Monitoring",
                    PermissionKind::AllMissing => "Accessibility & Input Monitoring",
                };
                self.manager_form.notice = Some((
                    format!(
                        "Triggered OS authorization for {label}. Enable Veil in System Settings → Privacy & Security (relaunch Veil if macOS prompts for Input Monitoring)."
                    ),
                    false,
                ));
                Task::none()
            }
            ManagerAction::ResetPermissions => {
                let _ = self.backend.reset_permissions();
                self.permissions = self.backend.check_permissions();
                self.manager_form.notice = Some((
                    "Cleared stale macOS privacy cache (`tccutil reset`) and re-opened Privacy & Security — please toggle Veil ON again.".into(),
                    false,
                ));
                Task::none()
            }
            ManagerAction::RecheckPermissions => {
                self.permissions = self.backend.check_permissions();
                if self.permissions.all_granted {
                    self.manager_form.notice = Some((
                        "All OS permissions granted — Ghost Mode is ready!".into(),
                        false,
                    ));
                } else {
                    self.manager_form.notice = Some((
                        self.permissions
                            .guidance
                            .clone()
                            .unwrap_or_else(|| "OS permissions are still pending.".into()),
                        false,
                    ));
                }
                Task::none()
            }
            ManagerAction::DismissNotice => {
                self.manager_form.notice = None;
                Task::none()
            }
            ManagerAction::SetPluginGrant {
                plugin_id,
                permission,
                granted,
            } => {
                self.config
                    .plugins
                    .set_grant(&plugin_id, permission, granted);
                let _ = self.config.save(&self.config_path);
                self.hub.set_plugin_grant(&plugin_id, permission, granted);
                self.refresh_cached_state();
                self.manager_form.notice = Some((
                    format!(
                        "{} `{}` for `{plugin_id}`",
                        if granted { "Granted" } else { "Revoked" },
                        permission.as_str()
                    ),
                    false,
                ));
                Task::none()
            }
            ManagerAction::SelectPanel(id) => {
                self.manager_form.selected_panel_id = id.clone();
                self.manager_form.expanded_panel_module_scope = None;
                if let Some(p) = self.panels_list.iter().find(|p| p.spec.id == id) {
                    self.manager_form.panel_title_input = p.spec.title.clone();
                    self.manager_form.panel_hotkey_input =
                        p.spec.hotkey.clone().unwrap_or_default();
                }
                Task::none()
            }
            ManagerAction::OpenPanelSettings(panel_id) => {
                self.manager_form.tab = ManagerTab::Panels;
                self.manager_form.expanded_panel_module_scope = None;
                self.manager_form.notice = None;
                if let Some(id) = panel_id {
                    self.manager_form.selected_panel_id = id.clone();
                    if let Some(p) = self.panels_list.iter().find(|p| p.spec.id == id) {
                        self.manager_form.panel_title_input = p.spec.title.clone();
                        self.manager_form.panel_hotkey_input =
                            p.spec.hotkey.clone().unwrap_or_default();
                    }
                } else if !self
                    .panels_list
                    .iter()
                    .any(|p| p.spec.id == self.manager_form.selected_panel_id)
                {
                    if let Some(first) = self.panels_list.first() {
                        self.manager_form.selected_panel_id = first.spec.id.clone();
                        self.manager_form.panel_title_input = first.spec.title.clone();
                        self.manager_form.panel_hotkey_input =
                            first.spec.hotkey.clone().unwrap_or_default();
                    }
                }
                operation::snap_to(
                    manager_scroll_id(),
                    iced::widget::scrollable::RelativeOffset::START,
                )
            }
            ManagerAction::CreatePanel => {
                let mut candidate_num = self.panels_list.len() + 1;
                let mut new_id = format!("panel-{candidate_num}");
                while self.panels_list.iter().any(|p| p.spec.id == new_id) {
                    candidate_num += 1;
                    new_id = format!("panel-{candidate_num}");
                }
                let title = format!("Panel {candidate_num}");
                let spec = PanelSpec::new(&new_id, &title);
                match self.hub.upsert_panel(spec, false) {
                    Ok(dto) => {
                        self.manager_form.tab = ManagerTab::Panels;
                        self.manager_form.selected_panel_id = dto.spec.id.clone();
                        self.manager_form.panel_title_input = dto.spec.title.clone();
                        self.manager_form.panel_hotkey_input =
                            dto.spec.hotkey.clone().unwrap_or_default();
                        self.manager_form.expanded_panel_module_scope = None;
                        self.persist_panels_to_config();
                        self.refresh_cached_state();
                        self.manager_form.notice =
                            Some((format!("Created panel `{}`", dto.spec.title), false));
                        Task::batch([
                            operation::snap_to(
                                manager_scroll_id(),
                                iced::widget::scrollable::RelativeOffset::START,
                            ),
                            self.sync_unlocked_surfaces(),
                        ])
                    }
                    Err(msg) => {
                        self.manager_form.notice = Some((msg, true));
                        Task::none()
                    }
                }
            }
            ManagerAction::DismissAllEphemeralPanels => {
                let n = self.hub.clear_ephemeral_panels();
                self.refresh_cached_state();
                self.manager_form.notice =
                    Some((format!("Dismissed {n} temporary panel(s)"), false));
                self.sync_unlocked_surfaces()
            }
            ManagerAction::PersistEphemeralPanel(id) => {
                if let Some(mut spec) = self.hub.get_panel(&id).map(|d| d.spec) {
                    spec.ephemeral = false;
                    spec.ttl_secs = None;
                    let _ = self.hub.upsert_panel(spec, false);
                    self.persist_panels_to_config();
                    self.refresh_cached_state();
                    self.manager_form.notice =
                        Some((format!("Saved panel `{id}` to config.toml"), false));
                }
                self.sync_unlocked_surfaces()
            }
            ManagerAction::DeletePanel(id) => match self.hub.remove_panel(&id, false) {
                Ok(()) => {
                    self.persist_panels_to_config();
                    self.refresh_cached_state();
                    if self.manager_form.selected_panel_id == id {
                        if let Some(first) = self.panels_list.first() {
                            self.manager_form.selected_panel_id = first.spec.id.clone();
                            self.manager_form.panel_title_input = first.spec.title.clone();
                            self.manager_form.panel_hotkey_input =
                                first.spec.hotkey.clone().unwrap_or_default();
                        } else {
                            self.manager_form.selected_panel_id.clear();
                            self.manager_form.panel_title_input.clear();
                            self.manager_form.panel_hotkey_input.clear();
                        }
                    }
                    self.manager_form.expanded_panel_module_scope = None;
                    self.manager_form.notice = Some((format!("Deleted panel `{id}`"), false));
                    self.sync_unlocked_surfaces()
                }
                Err(msg) => {
                    self.manager_form.notice = Some((msg, true));
                    Task::none()
                }
            },
            ManagerAction::PanelTitleChanged(s) => {
                self.manager_form.panel_title_input = s;
                Task::none()
            }
            ManagerAction::SavePanelTitle(id) => {
                let title = self.manager_form.panel_title_input.trim().to_string();
                if title.is_empty() {
                    self.manager_form.notice = Some(("Panel title cannot be empty".into(), true));
                    return Task::none();
                }
                let _ = self.hub.control_panel(
                    &id,
                    PanelControlPatch {
                        title: Some(title.clone()),
                        ..Default::default()
                    },
                    false,
                );
                self.persist_panels_to_config();
                self.refresh_cached_state();
                self.manager_form.notice = Some((format!("Renamed panel to `{title}`"), false));
                Task::none()
            }
            ManagerAction::TogglePanelEnabled(id, enabled) => {
                if !enabled {
                    self.hub.set_panel_editable(&id, false);
                }
                let _ = self.hub.control_panel(
                    &id,
                    PanelControlPatch {
                        enabled: Some(enabled),
                        ..Default::default()
                    },
                    false,
                );
                self.persist_panels_to_config();
                self.refresh_cached_state();
                self.sync_unlocked_surfaces()
            }
            ManagerAction::TogglePanelEdit(id) => {
                let cur = self.hub.get_panel(&id).is_some_and(|p| p.editable);
                self.set_panel_edit_mode(&id, !cur)
            }
            ManagerAction::ResetPanelBounds(id) => {
                if let Some(mut p) = self.hub.get_panel(&id).map(|d| d.spec) {
                    self.hub.set_panel_editable(&id, false);
                    p.x = None;
                    p.y = None;
                    if p.base_z == PanelZOrder::Bottom {
                        p.width = 420;
                        p.height = 520;
                    } else {
                        p.width = 380;
                        p.height = 390;
                    }
                    let _ = self.hub.upsert_panel(p, false);
                    self.persist_panels_to_config();
                    self.refresh_cached_state();
                    self.manager_form.notice =
                        Some((format!("Reset bounds for panel `{id}`"), false));
                    if !self.locked {
                        let close = self.close_panel_window(&id);
                        let open = self.sync_unlocked_surfaces();
                        return close.chain(open);
                    }
                }
                Task::none()
            }
            ManagerAction::CapturePanel(id) => self.capture_surface_for_monitor(
                SurfaceKind::Panel,
                false,
                None,
                Some(id),
                None,
                true,
                true,
                None,
                false,
                None,
            ),
            ManagerAction::SetPanelZOrder(id, z) => {
                let _ = self.hub.control_panel(
                    &id,
                    PanelControlPatch {
                        z_order: Some(z),
                        duration_secs: None,
                        ..Default::default()
                    },
                    false,
                );
                self.persist_panels_to_config();
                self.refresh_cached_state();
                self.sync_unlocked_surfaces()
            }
            ManagerAction::SetPanelVisibility(id, vis) => {
                if let Some(mut spec) = self.hub.get_panel(&id).map(|d| d.spec) {
                    spec.visibility = vis;
                    let _ = self.hub.upsert_panel(spec, false);
                    self.hub.tick_panels();
                    self.persist_panels_to_config();
                    self.refresh_cached_state();
                    return self.sync_unlocked_surfaces();
                }
                Task::none()
            }
            ManagerAction::TogglePanelPromoteTrigger(id, trig) => {
                if let Some(mut spec) = self.hub.get_panel(&id).map(|d| d.spec) {
                    if let Some(pos) = spec.promote_on.iter().position(|&t| t == trig) {
                        spec.promote_on.remove(pos);
                    } else {
                        spec.promote_on.push(trig);
                    }
                    let _ = self.hub.upsert_panel(spec, false);
                    self.hub.tick_panels();
                    self.persist_panels_to_config();
                    self.refresh_cached_state();
                    return self.sync_unlocked_surfaces();
                }
                Task::none()
            }
            ManagerAction::SetPanelDemoteSecs(id, secs) => {
                if let Some(mut spec) = self.hub.get_panel(&id).map(|d| d.spec) {
                    spec.demote_after_secs = secs;
                    let _ = self.hub.upsert_panel(spec, false);
                    self.persist_panels_to_config();
                    self.refresh_cached_state();
                }
                Task::none()
            }
            ManagerAction::PanelHotkeyChanged(s) => {
                self.manager_form.panel_hotkey_input = s;
                Task::none()
            }
            ManagerAction::SavePanelHotkey(id) => {
                if let Some(mut spec) = self.hub.get_panel(&id).map(|d| d.spec) {
                    let hk = self.manager_form.panel_hotkey_input.trim().to_string();
                    spec.hotkey = if hk.is_empty() {
                        None
                    } else {
                        Some(hk.clone())
                    };
                    let _ = self.hub.upsert_panel(spec, false);
                    self.persist_panels_to_config();
                    self.refresh_cached_state();
                    self.manager_form.notice = Some((
                        if hk.is_empty() {
                            format!("Cleared dedicated shortcut for `{id}`")
                        } else {
                            format!("Bound `{hk}` to `{id}` (applied live)")
                        },
                        false,
                    ));
                }
                Task::none()
            }
            ManagerAction::SetPanelOpacity(id, val) => {
                let _ = self.hub.control_panel(
                    &id,
                    PanelControlPatch {
                        opacity: Some(val.clamp(0.45, 1.0)),
                        ..Default::default()
                    },
                    false,
                );
                self.persist_panels_to_config();
                self.refresh_cached_state();
                self.sync_unlocked_surfaces()
            }
            ManagerAction::TogglePanelClickThrough(id, enabled) => {
                let _ = self.hub.control_panel(
                    &id,
                    PanelControlPatch {
                        click_through: Some(enabled),
                        ..Default::default()
                    },
                    false,
                );
                self.persist_panels_to_config();
                self.refresh_cached_state();
                self.sync_unlocked_surfaces()
            }
            ManagerAction::TogglePanelCaptureExcluded(id, excluded) => {
                let _ = self.hub.control_panel(
                    &id,
                    PanelControlPatch {
                        capture_excluded: Some(excluded),
                        ..Default::default()
                    },
                    false,
                );
                self.persist_panels_to_config();
                self.refresh_cached_state();
                self.sync_unlocked_surfaces()
            }
            ManagerAction::TogglePanelAllowPluginControl(id, allow) => {
                if let Some(mut spec) = self.hub.get_panel(&id).map(|d| d.spec) {
                    spec.allow_plugin_control = allow;
                    let _ = self.hub.upsert_panel(spec, false);
                    self.persist_panels_to_config();
                    self.refresh_cached_state();
                }
                Task::none()
            }
            ManagerAction::SetPanelLayout(id, layout_id) => {
                if let Some(mut spec) = self.hub.get_panel(&id).map(|d| d.spec) {
                    spec.layout = layout_id.clone();
                    let _ = self.hub.upsert_panel(spec, false);
                    self.persist_panels_to_config();
                    self.refresh_cached_state();
                    self.manager_form.notice =
                        Some((format!("Bound panel `{id}` to `{layout_id}`"), false));
                }
                Task::none()
            }
            ManagerAction::TogglePanelModule {
                panel_id,
                index,
                enabled,
            } => {
                if let Some(mut spec) = self.hub.get_panel(&panel_id).map(|d| d.spec)
                    && let Some(m) = spec.modules.get_mut(index)
                {
                    m.enabled = enabled;
                    let _ = self.hub.upsert_panel(spec, false);
                    self.persist_panels_to_config();
                    self.refresh_cached_state();
                }
                Task::none()
            }
            ManagerAction::MovePanelModule {
                panel_id,
                index,
                delta,
            } => {
                if let Some(mut spec) = self.hub.get_panel(&panel_id).map(|d| d.spec)
                    && index < spec.modules.len()
                {
                    let target = (index as isize + delta as isize)
                        .clamp(0, spec.modules.len().saturating_sub(1) as isize)
                        as usize;
                    if target != index {
                        let item = spec.modules.remove(index);
                        spec.modules.insert(target, item);
                        if self.manager_form.expanded_panel_module_scope == Some(index) {
                            self.manager_form.expanded_panel_module_scope = Some(target);
                        }
                        let _ = self.hub.upsert_panel(spec, false);
                        self.persist_panels_to_config();
                        self.refresh_cached_state();
                    }
                }
                Task::none()
            }
            ManagerAction::DuplicatePanelModule { panel_id, index } => {
                if let Some(mut spec) = self.hub.get_panel(&panel_id).map(|d| d.spec)
                    && let Some(orig) = spec.modules.get(index).cloned()
                {
                    let mut dup = orig;
                    dup.enabled = true;
                    dup.slot_id = Some(format!("{}#{}", dup.id, spec.modules.len() + 1));
                    spec.modules.insert(index + 1, dup);
                    self.manager_form.expanded_panel_module_scope = Some(index + 1);
                    let _ = self.hub.upsert_panel(spec, false);
                    self.persist_panels_to_config();
                    self.refresh_cached_state();
                }
                Task::none()
            }
            ManagerAction::RemovePanelModule { panel_id, index } => {
                if let Some(mut spec) = self.hub.get_panel(&panel_id).map(|d| d.spec)
                    && index < spec.modules.len()
                {
                    spec.modules.remove(index);
                    self.manager_form.expanded_panel_module_scope = None;
                    let _ = self.hub.upsert_panel(spec, false);
                    self.persist_panels_to_config();
                    self.refresh_cached_state();
                }
                Task::none()
            }
            ManagerAction::AddPanelModule {
                panel_id,
                module_id,
            } => {
                if let Some(mut spec) = self.hub.get_panel(&panel_id).map(|d| d.spec) {
                    let mut entry = SurfaceModuleConfig::new(module_id);
                    if spec.modules.iter().any(|m| m.id == entry.id) {
                        entry.slot_id = Some(format!("{}#{}", entry.id, spec.modules.len() + 1));
                    }
                    let new_idx = spec.modules.len();
                    spec.modules.push(entry);
                    self.manager_form.expanded_panel_module_scope = Some(new_idx);
                    let _ = self.hub.upsert_panel(spec, false);
                    self.persist_panels_to_config();
                    self.refresh_cached_state();
                }
                Task::none()
            }
            ManagerAction::TogglePanelModuleScopeEditor(idx) => {
                if self.manager_form.expanded_panel_module_scope == Some(idx) {
                    self.manager_form.expanded_panel_module_scope = None;
                } else {
                    self.manager_form.expanded_panel_module_scope = Some(idx);
                }
                Task::none()
            }
            ManagerAction::UpdatePanelModuleScope {
                panel_id,
                index,
                field,
                value,
            } => {
                if let Some(mut spec) = self.hub.get_panel(&panel_id).map(|d| d.spec)
                    && let Some(m) = spec.modules.get_mut(index)
                {
                    let cleaned = if value.trim().is_empty() {
                        None
                    } else {
                        Some(value)
                    };
                    match field {
                        ScopeField::Title => m.scope.title = cleaned,
                        ScopeField::Namespace => m.scope.namespace = cleaned,
                        ScopeField::KeyFilter => m.scope.key_filter = cleaned,
                        ScopeField::AgentSource => m.scope.agent_source = cleaned,
                        ScopeField::AgentIdPrefix => m.scope.agent_id_prefix = cleaned,
                        ScopeField::AgentTag => m.scope.agent_tag = cleaned,
                        ScopeField::WidgetIdPrefix => m.scope.widget_id_prefix = cleaned,
                    }
                    let _ = self.hub.upsert_panel(spec, false);
                    self.hub.tick_panels();
                    self.persist_panels_to_config();
                    self.refresh_cached_state();
                    return self.sync_unlocked_surfaces();
                }
                Task::none()
            }
            ManagerAction::Noop => Task::none(),
        }
    }

    fn persist_panels_to_config(&mut self) {
        self.config.surfaces.panels = self.hub.persisted_panels();
        let _ = self.config.save(&self.config_path);
    }

    fn close_panel_window(&mut self, panel_id: &str) -> Task<Message> {
        let ids: Vec<window::Id> = self
            .windows
            .iter()
            .filter(|(_, r)| {
                matches!(
                    r,
                    WindowRole::Surface {
                        instance_id: Some(pid),
                        ..
                    } if pid == panel_id
                )
            })
            .map(|(id, _)| *id)
            .collect();
        for id in &ids {
            let removed = self.windows.remove(id);
            self.cleanup_window_geometry(*id, removed.as_ref());
        }
        Task::batch(ids.into_iter().map(window::close))
    }

    fn set_panel_edit_mode(&mut self, panel_id: &str, editing: bool) -> Task<Message> {
        if self.locked {
            return Task::none();
        }
        let Some(panel) = self.hub.get_panel(panel_id) else {
            return Task::none();
        };
        self.hub.set_panel_editable(panel_id, editing);
        if editing && !panel.visible {
            let _ = self.hub.control_panel(
                panel_id,
                PanelControlPatch {
                    enabled: Some(true),
                    visible: Some(true),
                    ..Default::default()
                },
                false,
            );
            self.persist_panels_to_config();
            self.refresh_cached_state();
            return self.sync_unlocked_surfaces();
        }
        if !editing {
            for (&id, role) in &self.windows {
                if matches!(
                    role,
                    WindowRole::Surface {
                        instance_id: Some(pid),
                        ..
                    } if pid == panel_id
                ) {
                    let backend = Arc::clone(&self.backend);
                    let pid_owned = panel_id.to_string();
                    return window::run(id, move |win| {
                        let bounds = win
                            .window_handle()
                            .ok()
                            .and_then(|h| backend.get_window_bounds(h.as_raw()));
                        Message::PanelBoundsCaptured(pid_owned, bounds)
                    });
                }
            }
        }
        self.refresh_cached_state();
        self.sync_unlocked_surfaces()
    }

    fn panel_window_policy(panel: &PanelRuntimeDto) -> SurfaceWindowPolicy {
        SurfaceWindowPolicy::panel(
            panel.effective_z,
            panel.spec.capture_excluded,
            panel.spec.click_through,
        )
        .with_opacity(panel.spec.opacity)
        .with_editable(panel.editable)
    }

    fn open_manager_window(&mut self) -> Task<Message> {
        self.backend.activate_app();
        self.monitors = self.effective_monitors();
        self.hub.set_monitors(self.monitors.len());
        self.refresh_cached_state();
        for (&id, role) in &self.windows {
            if matches!(role, WindowRole::Manager) {
                return window::gain_focus(id);
            }
        }
        // Re-sync form inputs from effective config when freshly opening/reopening Control Center.
        self.manager_form.sync_from_config(&self.config);
        let settings = window::Settings {
            size: Size::new(1120.0, 740.0),
            min_size: Some(Size::new(980.0, 640.0)),
            position: window::Position::Centered,
            decorations: true,
            transparent: false,
            resizable: true,
            icon: window::icon::from_rgba(build_app_icon_rgba(32), 32, 32).ok(),
            exit_on_close_request: false,
            ..Default::default()
        };
        let (id, task) = window::open(settings);
        self.windows.insert(id, WindowRole::Manager);
        task.map(Message::WindowOpened)
    }

    fn open_lock_preview_window(&mut self, is_primary: bool) -> Task<Message> {
        self.backend.activate_app();
        self.open_lock_preview_for_monitor(is_primary, None)
    }

    fn open_lock_preview_for_monitor(
        &mut self,
        is_primary: bool,
        explicit_name: Option<String>,
    ) -> Task<Message> {
        self.preview_notice = None;
        self.monitors = self.effective_monitors();
        self.hub.set_monitors(self.monitors.len());
        self.refresh_cached_state();

        let monitor_name = explicit_name.unwrap_or_else(|| {
            self.monitors
                .iter()
                .find(|m| m.is_primary == is_primary)
                .map(|m| m.name.clone())
                .unwrap_or_else(|| {
                    if is_primary {
                        "DISPLAY1".into()
                    } else {
                        "SECONDARY".into()
                    }
                })
        });

        let metrics = self.lock_preview_metrics(is_primary, &monitor_name);
        let target_size = Size::new(metrics.canvas_width, metrics.canvas_height);

        for (&id, role) in &mut self.windows {
            if let WindowRole::LockPreview {
                is_primary: slot,
                monitor_name: name_slot,
            } = role
            {
                *slot = is_primary;
                *name_slot = monitor_name;
                return Task::batch([window::resize(id, target_size), window::gain_focus(id)]);
            }
        }
        let position = find_preview_monitor(&self.monitors, is_primary, &monitor_name)
            .map(|m| {
                let logical = logical_monitor_rect(m);
                let x = logical.x as f32 + (logical.width as f32 - metrics.window_width) * 0.5;
                let y = logical.y as f32 + (logical.height as f32 - metrics.window_height) * 0.5;
                window::Position::Specific(Point::new(x, y))
            })
            .unwrap_or(window::Position::Centered);
        let settings = window::Settings {
            size: target_size,
            min_size: Some(PREVIEW_MIN_SIZE),
            position,
            decorations: true,
            transparent: false,
            resizable: true,
            icon: window::icon::from_rgba(build_app_icon_rgba(32), 32, 32).ok(),
            exit_on_close_request: false,
            ..Default::default()
        };
        let (id, task) = window::open(settings);
        self.window_geometries.insert(id, GeometryCollector::new());
        self.windows.insert(
            id,
            WindowRole::LockPreview {
                is_primary,
                monitor_name,
            },
        );
        task.map(Message::WindowOpened)
    }

    fn open_all_lock_previews(&mut self) -> Task<Message> {
        self.preview_notice = None;
        let close_existing = self.close_preview_windows();
        let monitors = self.effective_monitors();
        self.monitors = monitors.clone();
        self.hub.set_monitors(monitors.len());
        self.refresh_cached_state();
        let mut open_tasks = Vec::new();

        for monitor in monitors {
            let logical = logical_monitor_rect(&monitor);
            let doc = self.cached_lock_doc_for_preview(monitor.is_primary, &monitor.name);
            let metrics = lock_preview_metrics_for_monitor(&monitor, doc);
            let x = logical.x as f32 + (logical.width as f32 - metrics.window_width) * 0.5;
            let y = logical.y as f32 + (logical.height as f32 - metrics.window_height) * 0.5;

            let settings = window::Settings {
                size: Size::new(metrics.canvas_width, metrics.canvas_height),
                min_size: Some(PREVIEW_MIN_SIZE),
                position: window::Position::Specific(Point::new(x, y)),
                decorations: true,
                transparent: false,
                resizable: true,
                icon: window::icon::from_rgba(build_app_icon_rgba(32), 32, 32).ok(),
                exit_on_close_request: false,
                ..Default::default()
            };
            let (id, task) = window::open(settings);
            self.window_geometries.insert(id, GeometryCollector::new());
            self.windows.insert(
                id,
                WindowRole::LockPreview {
                    is_primary: monitor.is_primary,
                    monitor_name: monitor.name,
                },
            );
            open_tasks.push(task.map(Message::WindowOpened));
        }

        close_existing.chain(Task::batch(open_tasks))
    }

    fn allocate_capture_job(&mut self, job: PendingCapture) -> u64 {
        let id = self.next_capture_job_id;
        self.next_capture_job_id = self.next_capture_job_id.wrapping_add(1).max(1);
        self.pending_captures.insert(id, job);
        id
    }

    fn schedule_window_capture(
        &mut self,
        id: window::Id,
        slug: String,
        job_id: u64,
        delay_ms: u64,
        retried: bool,
    ) -> Task<Message> {
        self.capturing_window = Some(id);
        Task::perform(
            async move {
                tokio::time::sleep(Duration::from_millis(delay_ms)).await;
            },
            move |_| Message::RunWindowCapture {
                id,
                slug: slug.clone(),
                job_id,
                retried,
            },
        )
    }

    fn capture_surface(&mut self, surface: SurfaceKind) -> Task<Message> {
        if surface == SurfaceKind::Lock {
            let (secondary, monitor_override) = match &self.manager_form.lock_monitor_target {
                LockMonitorTarget::Primary => (false, None),
                LockMonitorTarget::SecondaryDefault => (true, None),
                LockMonitorTarget::Monitor(name) => (true, Some(name.clone())),
            };
            return self.capture_surface_for_monitor(
                surface,
                secondary,
                monitor_override,
                None,
                None,
                true,
                true,
                None,
                false,
                None,
            );
        }
        self.capture_surface_ext(surface, false, None, None, true, true, None, false, None)
    }

    #[allow(clippy::too_many_arguments)]
    fn capture_surface_ext(
        &mut self,
        surface: SurfaceKind,
        secondary: bool,
        instance_id: Option<String>,
        override_style: Option<(bool, bool)>,
        copy_to_clipboard: bool,
        save: bool,
        out_path: Option<PathBuf>,
        close_temp_preview: bool,
        ipc_capture_id: Option<u64>,
    ) -> Task<Message> {
        self.capture_surface_for_monitor(
            surface,
            secondary,
            None,
            instance_id,
            override_style,
            copy_to_clipboard,
            save,
            out_path,
            close_temp_preview,
            ipc_capture_id,
        )
    }

    #[allow(clippy::too_many_arguments)]
    fn capture_surface_for_monitor(
        &mut self,
        surface: SurfaceKind,
        secondary: bool,
        monitor_override: Option<String>,
        instance_id: Option<String>,
        override_style: Option<(bool, bool)>,
        copy_to_clipboard: bool,
        save: bool,
        out_path: Option<PathBuf>,
        close_temp_preview: bool,
        ipc_capture_id: Option<u64>,
    ) -> Task<Message> {
        // Force clock, TTL expiry, and Bus snapshot refresh BEFORE scheduling a frame redraw
        // so captures never snapshot a stale timestamp or pre-cleanup Bus state.
        self.now = Local::now();
        self.hub.sweep_expired();
        self.refresh_cached_state();
        let expected_revision = self.hub.revision();
        let rendered_at = self.now.to_rfc3339_opts(chrono::SecondsFormat::Secs, false);

        let (card_style, watermark) = override_style.unwrap_or((
            self.manager_form.share_card_style,
            self.manager_form.share_watermark,
        ));
        match surface {
            SurfaceKind::Lock => {
                let want_primary = !secondary;
                let slug = if want_primary {
                    "lock-primary"
                } else {
                    "lock-secondary"
                };

                // If actively locked, capture the live Lock GPU framebuffer directly.
                if self.locked {
                    let target = self
                        .windows
                        .iter()
                        .find(|(_, r)| {
                            matches!(
                                r,
                                WindowRole::Surface {
                                    surface: SurfaceKind::Lock,
                                    monitor,
                                    ..
                                } if monitor_override
                                    .as_deref()
                                    .map(|n| monitor.name == n)
                                    .unwrap_or(monitor.is_primary == want_primary)
                            )
                        })
                        .or_else(|| {
                            self.windows.iter().find(|(_, r)| {
                                matches!(
                                    r,
                                    WindowRole::Surface {
                                        surface: SurfaceKind::Lock,
                                        ..
                                    }
                                )
                            })
                        })
                        .map(|(&id, _)| id);
                    if let Some(id) = target {
                        let job_id = self.allocate_capture_job(PendingCapture {
                            ipc_capture_id,
                            card_style,
                            watermark,
                            copy_to_clipboard,
                            save,
                            out_path: out_path.clone(),
                            close_after: false,
                            expected_revision,
                            rendered_at,
                        });
                        return self.schedule_window_capture(id, slug.into(), job_id, 140, false);
                    }
                }

                // If a Safe Lock Preview window is already open, reuse it.
                if let Some((
                    &id,
                    WindowRole::LockPreview {
                        is_primary,
                        monitor_name,
                    },
                )) = self
                    .windows
                    .iter_mut()
                    .find(|(_, r)| matches!(r, WindowRole::LockPreview { .. }))
                {
                    let mut switched_monitor = false;
                    if override_style.is_some() || monitor_override.is_some() {
                        *is_primary = want_primary;
                        if let Some(name) = monitor_override.clone() {
                            *monitor_name = name;
                        } else if !want_primary {
                            *monitor_name = "SECONDARY".into();
                        } else if let Some(primary_m) = self.monitors.iter().find(|m| m.is_primary)
                        {
                            *monitor_name = primary_m.name.clone();
                        }
                        switched_monitor = true;
                    }
                    let target_primary = *is_primary;
                    let target_name = monitor_name.clone();
                    let actual_slug = if target_primary {
                        "lock-primary"
                    } else {
                        "lock-secondary"
                    };
                    let job_id = self.allocate_capture_job(PendingCapture {
                        ipc_capture_id,
                        card_style,
                        watermark,
                        copy_to_clipboard,
                        save,
                        out_path: out_path.clone(),
                        close_after: false,
                        expected_revision,
                        rendered_at,
                    });
                    let cap_task = self.schedule_window_capture(
                        id,
                        actual_slug.into(),
                        job_id,
                        if switched_monitor { 240 } else { 160 },
                        false,
                    );
                    if switched_monitor {
                        let metrics = self.lock_preview_metrics(target_primary, &target_name);
                        return Task::batch([
                            window::resize(
                                id,
                                Size::new(metrics.canvas_width, metrics.canvas_height),
                            ),
                            cap_task,
                        ]);
                    }
                    return cap_task;
                }

                // Open Safe Lock Preview first, then auto-capture cleanly after fresh GPU frame.
                let open_task = self.open_lock_preview_for_monitor(want_primary, monitor_override);
                if let Some(&id) = self
                    .windows
                    .iter()
                    .find(|(_, r)| matches!(r, WindowRole::LockPreview { .. }))
                    .map(|(id, _)| id)
                {
                    let job_id = self.allocate_capture_job(PendingCapture {
                        ipc_capture_id,
                        card_style,
                        watermark,
                        copy_to_clipboard,
                        save,
                        out_path,
                        close_after: close_temp_preview,
                        expected_revision,
                        rendered_at,
                    });
                    let cap_task =
                        self.schedule_window_capture(id, slug.into(), job_id, 320, false);
                    return Task::batch([open_task, cap_task]);
                }
                if let Some(cid) = ipc_capture_id {
                    self.hub
                        .complete_capture(cid, Err("failed to open lock preview window".into()));
                }
                open_task
            }
            SurfaceKind::Panel => {
                let target = if let Some(wanted) = instance_id
                    .as_deref()
                    .map(str::trim)
                    .filter(|s| !s.is_empty())
                {
                    let wanted_lc = wanted.to_ascii_lowercase();
                    self.windows.iter().find_map(|(&id, r)| match r {
                        WindowRole::Surface {
                            instance_id: Some(pid),
                            ..
                        } if pid == &wanted_lc => Some((id, format!("panel-{pid}"))),
                        _ => None,
                    })
                } else {
                    self.windows.iter().find_map(|(&id, r)| match r {
                        WindowRole::Surface {
                            surface: s,
                            instance_id,
                            ..
                        } if *s == surface => {
                            let slug = instance_id
                                .as_deref()
                                .map(|pid| format!("panel-{pid}"))
                                .unwrap_or_else(|| surface.as_str().to_string());
                            Some((id, slug))
                        }
                        _ => None,
                    })
                };
                let Some((id, slug)) = target else {
                    let msg = if let Some(wanted) = instance_id.as_deref() {
                        format!(
                            "Panel `{wanted}` is not currently visible; show/enable it first before capturing."
                        )
                    } else {
                        let name = surface_display_name(surface);
                        format!("Turn on {name} first before capturing a snapshot.")
                    };
                    self.manager_form.notice = Some((msg.clone(), true));
                    if let Some(cid) = ipc_capture_id {
                        self.hub.complete_capture(cid, Err(msg));
                    }
                    return Task::none();
                };
                let job_id = self.allocate_capture_job(PendingCapture {
                    ipc_capture_id,
                    card_style,
                    watermark,
                    copy_to_clipboard,
                    save,
                    out_path,
                    close_after: false,
                    expected_revision,
                    rendered_at,
                });
                self.schedule_window_capture(id, slug, job_id, 140, false)
            }
        }
    }

    fn close_preview_windows(&mut self) -> Task<Message> {
        let ids: Vec<window::Id> = self
            .windows
            .iter()
            .filter(|(_, r)| matches!(r, WindowRole::LockPreview { .. }))
            .map(|(id, _)| *id)
            .collect();
        for id in &ids {
            let removed = self.windows.remove(id);
            self.cleanup_window_geometry(*id, removed.as_ref());
            if self.capturing_window == Some(*id) {
                self.capturing_window = None;
            }
        }
        self.preview_notice = None;
        Task::batch(ids.into_iter().map(window::close))
    }

    fn handle_hub_event(&mut self, ev: HubEvent) -> Task<Message> {
        match ev {
            HubEvent::SnapshotChanged { .. } => {
                let panel_changed = self.hub.tick_panels();
                if self.is_ui_visible() || panel_changed {
                    self.state_dirty = false;
                    self.refresh_cached_state();
                } else {
                    self.state_dirty = true;
                }
                if panel_changed && !self.locked {
                    return self.sync_unlocked_surfaces();
                }
                Task::none()
            }
            HubEvent::PanelsChanged => {
                self.refresh_cached_state();
                if !self.locked {
                    return self.sync_unlocked_surfaces();
                }
                Task::none()
            }
            HubEvent::PanelEditToggled { id } => {
                let cur = self.hub.get_panel(&id).is_some_and(|p| p.editable);
                self.set_panel_edit_mode(&id, !cur)
            }
            HubEvent::PluginGrantChanged {
                plugin_id,
                permission,
                granted,
            } => {
                self.config
                    .plugins
                    .set_grant(&plugin_id, permission, granted);
                let _ = self.config.save(&self.config_path);
                self.refresh_cached_state();
                Task::none()
            }
            HubEvent::LockRequested { mode } => self.enter_lock(mode),
            HubEvent::SystemLockRequested => self.engage_native_os_lock_with_awake(),
            HubEvent::UnlockRequested { password } => {
                if !self.supports_security_lock() {
                    self.exit_lock_with_intent(None)
                } else {
                    self.attempt_unlock_with_intent(&password, None)
                }
            }
            HubEvent::RemoteUnlockRequested { intent } => self.open_remote_unlock_window(intent),
            HubEvent::OpenManagerRequested => {
                if !self.locked {
                    self.open_manager_window()
                } else {
                    self.open_remote_unlock_window(UnlockIntent::OpenManager)
                }
            }
            HubEvent::PermissionSetupRequested => {
                let _ = self.backend.request_permission(PermissionKind::AllMissing);
                self.permissions = self.backend.check_permissions();
                self.manager_form.tab = ManagerTab::Overview;
                self.manager_form.notice = Some((
                    "Approve Veil in System Settings → Privacy & Security (Accessibility & Input Monitoring) to enable Ghost Lock.".into(),
                    false,
                ));
                self.open_manager_window()
            }
            HubEvent::PreviewLockRequested => {
                if !self.locked {
                    self.open_lock_preview_window(true)
                } else if !self.supports_security_lock() {
                    self.exit_lock_with_intent(None)
                } else {
                    self.open_remote_unlock_window(UnlockIntent::UnlockOnly)
                }
            }
            HubEvent::HotkeysUpdated { .. } => Task::none(),
            HubEvent::KeepAwakeChanged { enabled } => {
                let keep_display_on = if std::mem::take(&mut self.keep_awake_cpu_only_once) {
                    false
                } else {
                    self.config.general.keep_awake_display
                };
                let _ = self.backend.set_keep_awake(enabled, keep_display_on);
                self.hub.push_log(LogEntry {
                    timestamp: Utc::now(),
                    source: "veil".into(),
                    level: LogLevel::Info,
                    message: if enabled {
                        "Keep-Awake enabled (system & display stay active)".into()
                    } else {
                        "Keep-Awake disabled".into()
                    },
                });
                self.manager_form.notice = Some((
                    if enabled {
                        "Keep-Awake enabled".into()
                    } else {
                        "Keep-Awake disabled".into()
                    },
                    false,
                ));
                self.refresh_cached_state();
                Task::none()
            }
            HubEvent::PluginActionRequested { id, action } => {
                match action {
                    PluginActionKind::Disable => {
                        self.config.plugins.enabled_opt_in.retain(|x| x != &id);
                        if !self.config.plugins.disabled.contains(&id) {
                            self.config.plugins.disabled.push(id);
                        }
                        let _ = self.config.save(&self.config_path);
                    }
                    PluginActionKind::Enable => {
                        self.config.plugins.disabled.retain(|x| x != &id);
                        if !self.config.plugins.enabled_opt_in.contains(&id) {
                            self.config.plugins.enabled_opt_in.push(id);
                        }
                        let _ = self.config.save(&self.config_path);
                    }
                    PluginActionKind::Restart => {}
                }
                Task::none()
            }
            HubEvent::PluginUiAction { .. } => Task::none(),
            HubEvent::ConfigReloadRequested => self.reload_config(),
            HubEvent::CaptureSurfaceRequested {
                capture_id,
                surface,
                secondary,
                instance_id,
                card_style,
                watermark,
                copy_to_clipboard,
                save,
                out_path,
            } => self.capture_surface_ext(
                surface,
                secondary,
                instance_id,
                Some((card_style, watermark)),
                copy_to_clipboard,
                save,
                out_path.map(PathBuf::from),
                true,
                capture_id,
            ),
            HubEvent::DisplayWakeRequested {
                source,
                duration_secs,
                reset_blackout_timer,
                reason,
            } => {
                let source_label = match source {
                    WakeSource::LocalCli => "cli".to_string(),
                    WakeSource::Plugin(id) => format!("plugin:{id}"),
                };
                let label = match reason {
                    Some(r) if !r.is_empty() => format!("{source_label} ({r})"),
                    _ => source_label,
                };
                self.apply_display_wake(reset_blackout_timer, duration_secs, &label);
                Task::none()
            }
            HubEvent::ChannelPublished { namespace, key } => {
                if namespace == "notice"
                    && key == "owner"
                    && self.config.display.wake_on_owner_notice
                {
                    let now_inst = Instant::now();
                    let debounced = self.last_owner_notice_wake_at.is_some_and(|prev| {
                        now_inst.duration_since(prev) < Duration::from_secs(15)
                    });
                    if !debounced {
                        self.last_owner_notice_wake_at = Some(now_inst);
                        self.apply_display_wake(true, None, "owner notice published");
                    } else if self.locked && self.lock_blacked_out {
                        self.apply_display_wake(true, None, "owner notice published");
                    }
                }
                Task::none()
            }
            HubEvent::ShutdownRequested => self.perform_shutdown(),
        }
    }

    fn handle_physical_key(&mut self, ev: PhysicalKeyEvent) -> Task<Message> {
        if !self.locked {
            return Task::none();
        }
        // Any real physical mouse movement or keypress immediately wakes Soft Blackout
        // (INJECTED input from Agents / Remote Desktop never triggers this handler).
        self.last_physical_activity = Instant::now();
        self.lock_blacked_out = false;

        let has_remote_unlock = self
            .windows
            .values()
            .any(|r| matches!(r, WindowRole::RemoteUnlock));
        match ev {
            PhysicalKeyEvent::PhysicalActivity => Task::none(),
            PhysicalKeyEvent::Char(ch) => {
                if self.password_buf.len() < 128 {
                    self.password_buf.push(ch);
                }
                if has_remote_unlock && self.remote_unlock_input.len() < 128 {
                    self.remote_unlock_input.push(ch);
                }
                self.feedback = "Enter to unlock · Esc to clear".into();
                self.feedback_is_error = false;
                Task::none()
            }
            PhysicalKeyEvent::Backspace => {
                self.password_buf.pop();
                if has_remote_unlock {
                    self.remote_unlock_input.pop();
                }
                self.feedback = if self.password_buf.is_empty() {
                    "Input cleared".into()
                } else {
                    "Enter to unlock · Esc to clear".into()
                };
                self.feedback_is_error = false;
                Task::none()
            }
            PhysicalKeyEvent::Clear => {
                self.password_buf.clear();
                if has_remote_unlock {
                    self.remote_unlock_input.clear();
                }
                self.feedback = "Input cleared".into();
                self.feedback_is_error = false;
                Task::none()
            }
            PhysicalKeyEvent::BlockedShortcut(name) => {
                self.feedback = format!("Shortcut blocked: {name}");
                self.feedback_is_error = true;
                Task::none()
            }
            PhysicalKeyEvent::InputHint(hint) => {
                self.feedback = hint;
                self.feedback_is_error = false;
                Task::none()
            }
            PhysicalKeyEvent::Enter => {
                let candidate = if has_remote_unlock && !self.remote_unlock_input.is_empty() {
                    self.password_buf.clear();
                    std::mem::take(&mut self.remote_unlock_input)
                } else {
                    std::mem::take(&mut self.password_buf)
                };
                let intent = has_remote_unlock.then_some(self.remote_unlock_intent);
                self.attempt_unlock_with_intent(&candidate, intent)
            }
        }
    }

    fn handle_tick(&mut self) -> Task<Message> {
        // Avoid invalidating prepared text glyphs mid-capture while a GPU screenshot is settling.
        if self.capturing_window.is_none() {
            self.now = Local::now();
            self.hub.sweep_expired();
            let panels_ticked = self.hub.tick_panels();
            self.sync_surface_geometries();
            // Only poll OS permissions while they are still missing AND the Control Center is
            // open — polling macOS TCC / CGEventTapCreate every 1s in the background spams
            // `tccd` (`TCCAccessRequest()`) and WindowServer Mach ports 86,400 times/day.
            if !self.permissions.all_granted
                && !self.locked
                && self
                    .windows
                    .values()
                    .any(|r| matches!(r, WindowRole::Manager))
            {
                self.permissions = self.backend.check_permissions();
            }
            if self.is_ui_visible() || panels_ticked {
                self.state_dirty = false;
                self.refresh_cached_state();
            } else {
                self.state_dirty = true;
            }
            if panels_ticked && !self.locked {
                let sync_task = self.sync_unlocked_surfaces();
                return sync_task;
            }
        }

        // Auto-dismiss floating Toast notifications cleanly (4s info/success, 8s error).
        let now_toast = Instant::now();
        match &self.manager_form.notice {
            Some((msg, is_err)) => {
                if self.last_notice_seen.as_deref() != Some(msg.as_str()) {
                    self.last_notice_seen = Some(msg.clone());
                    let ttl = if *is_err { 8 } else { 4 };
                    self.notice_expires_at = Some(now_toast + Duration::from_secs(ttl));
                } else if self.notice_expires_at.is_some_and(|exp| now_toast >= exp) {
                    self.manager_form.notice = None;
                    self.last_notice_seen = None;
                    self.notice_expires_at = None;
                }
            }
            None => {
                self.last_notice_seen = None;
                self.notice_expires_at = None;
            }
        }

        let prev_locked_before_session = self.locked;
        let current_session = self.backend.desktop_session_kind();
        let session_task = self.reconcile_desktop_session(current_session);
        if self.locked != prev_locked_before_session {
            return session_task;
        }

        if self.locked {
            if let Some(gate) = self.input_gate.as_ref() {
                gate.ensure_healthy();
            }
            let now_inst = Instant::now();
            let cur_attention = self.hub.status().attention_count;
            if self.config.display.wake_on_agent_attention
                && cur_attention > self.last_attention_count
            {
                let wake_secs = (self.config.display.pulse_duration_secs as u64).max(60);
                let target = now_inst + Duration::from_secs(wake_secs);
                self.timed_wake_until = Some(
                    self.timed_wake_until
                        .map_or(target, |existing| existing.max(target)),
                );
                let _ = self.backend.wake_display();
            }
            self.last_attention_count = cur_attention;

            let idle_secs = now_inst
                .saturating_duration_since(self.last_physical_activity)
                .as_secs();
            let timed_wake_active = self.timed_wake_until.is_some_and(|until| now_inst < until);
            self.lock_blacked_out =
                should_lock_screen_blackout(&self.config.display, idle_secs, timed_wake_active);

            if self.supports_security_lock()
                && self.config.security.fallback_lock_on_secure_desktop
                && self.desktop_session == DesktopSessionKind::Console
            {
                if self.backend.is_secure_desktop_active() {
                    if !self.secure_desktop_seen {
                        self.secure_desktop_seen = true;
                        warn!(
                            "Secure Desktop (Ctrl+Alt+Del) detected while locked — escalating to OS hard lock!"
                        );
                        let _ = self.backend.trigger_system_hard_lock();
                    }
                } else {
                    self.secure_desktop_seen = false;
                }
            }
        } else {
            // Reconcile asynchronous OS teardown of Ghost virtual displays after unlock (#23).
            if !self.tearing_down_virtual_monitors.is_empty() {
                let raw = self.backend.list_monitors();
                let still_present = raw
                    .iter()
                    .any(|m| self.tearing_down_virtual_monitors.contains(&m.name));
                let expired = self
                    .tearing_down_virtual_until
                    .is_none_or(|deadline| Instant::now() >= deadline);
                if !still_present || expired {
                    self.tearing_down_virtual_monitors.clear();
                    self.tearing_down_primary_physical = None;
                    self.tearing_down_virtual_until = None;
                    self.monitors = self.effective_monitors();
                    self.hub.set_monitors(self.monitors.len());
                    self.refresh_cached_state();
                }
            }

            if self.config.general.idle_auto_lock_secs > 0 {
                let os_idle = self.backend.idle_duration_secs();
                let since_unlock = Instant::now()
                    .saturating_duration_since(self.last_unlocked_at)
                    .as_secs();
                let effective_idle = os_idle.min(since_unlock);
                let lock_ready =
                    !self.supports_security_lock() || self.config.security.password_hash.is_some();

                // When the user returns after an idle permission-fallback OS lock, restore
                // Display Keep-Awake and surface Control Center once if permissions are still needed.
                if self.idle_perm_fallback_triggered && os_idle < 5 {
                    self.idle_perm_fallback_triggered = false;
                    let _ = self.backend.set_keep_awake(
                        self.config.general.keep_awake_always,
                        self.config.general.keep_awake_display,
                    );
                    self.permissions = self.backend.check_permissions();
                    if self.permissions.all_granted {
                        self.perm_return_prompt_shown = false;
                    } else if !self.perm_return_prompt_shown {
                        self.perm_return_prompt_shown = true;
                        self.manager_form.tab = ManagerTab::Overview;
                        self.manager_form.notice = Some((
                            "Idle auto-lock fell back to OS Lock because macOS Accessibility / Input Monitoring permissions need to be re-granted (e.g. after upgrading Veil). Click Grant below.".into(),
                            true,
                        ));
                        return self.open_manager_window();
                    }
                }

                if lock_ready
                    && !self.idle_perm_fallback_triggered
                    && self.rdp_suspended_lock.is_none()
                    && !(self.desktop_session == DesktopSessionKind::RemoteDesktop
                        && self.config.general.default_lock_mode == LockMode::Ghost
                        && self.config.security.rdp_session_policy != RdpSessionPolicy::KeepLocked)
                    && effective_idle >= self.config.general.idle_auto_lock_secs
                {
                    if self.supports_security_lock() {
                        self.permissions = self.backend.check_permissions();
                    }
                    match decide_idle_auto_lock(
                        self.supports_security_lock(),
                        self.permissions.all_granted,
                    ) {
                        IdleAutoLockDecision::EngageVeilLock => {
                            self.perm_return_prompt_shown = false;
                            info!(
                                idle = effective_idle,
                                "idle threshold reached — engaging Veil surface"
                            );
                            return self.enter_lock(self.config.general.default_lock_mode);
                        }
                        IdleAutoLockDecision::FallbackOsLock => {
                            // Fail-safe (#21): never leave the machine unlocked & awake or spam
                            // System Settings every second when the user is away and TCC grants
                            // were invalidated (e.g. after upgrading an ad-hoc macOS build).
                            self.idle_perm_fallback_triggered = true;
                            self.last_unlocked_at = Instant::now();
                            let _ = self
                                .backend
                                .set_keep_awake(self.config.general.keep_awake_always, false);
                            let lock_err = self.backend.trigger_system_hard_lock().err();
                            warn!(
                                idle = effective_idle,
                                os_lock_err = ?lock_err,
                                "idle auto-lock: OS permissions missing — engaged OS lock fail-safe"
                            );
                            self.hub.push_log(LogEntry {
                                timestamp: Utc::now(),
                                source: "security".into(),
                                level: LogLevel::Warn,
                                message: "Idle auto-lock could not start Ghost Lock (OS Accessibility / Input Monitoring permissions missing — re-grant required after upgrade). Engaged native OS Lock and paused display keep-awake as fail-safe.".into(),
                            });
                            self.manager_form.notice = Some((
                                "Ghost Lock paused: OS permissions need to be re-granted after upgrade. Idle auto-lock fell back to native OS Lock.".into(),
                                true,
                            ));
                            self.refresh_cached_state();
                        }
                    }
                }
            }
        }

        let mut tasks = Vec::new();
        if self.locked && self.desktop_session != DesktopSessionKind::Disconnected {
            tasks.push(self.sync_ghost_lock_monitors());
        } else if !self.locked && self.desktop_session != DesktopSessionKind::Disconnected {
            let live_monitors = self.effective_monitors();
            if monitors_topology_changed(&self.monitors, &live_monitors) {
                self.monitors = live_monitors;
                self.hub.set_monitors(self.monitors.len());
                self.refresh_cached_state();
                tasks.push(self.reclamp_open_panels_to_monitors());
            }
        }
        for (&id, role) in &self.windows {
            if let WindowRole::Surface { policy, .. } = role {
                // Do not fight Z-order while the user is actively dragging/resizing a Panel in edit mode!
                if policy.editable {
                    continue;
                }
                let backend = Arc::clone(&self.backend);
                let z = policy.z_order;
                tasks.push(window::run(id, move |win| {
                    if let Ok(handle) = win.window_handle() {
                        let _ = backend.reassert_panel_z_order(handle.as_raw(), z);
                    }
                    Message::Noop
                }));
            }
        }
        Task::batch(tasks)
    }

    fn sync_unlocked_surfaces(&mut self) -> Task<Message> {
        if self.locked {
            return Task::none();
        }

        let mut tasks = Vec::new();
        let monitors: Vec<MonitorRect> = self
            .backend
            .list_monitors()
            .into_iter()
            .map(|m| logical_monitor_rect(&m))
            .collect();
        let primary = monitors
            .iter()
            .find(|m| m.is_primary)
            .cloned()
            .unwrap_or(MonitorRect {
                index: 0,
                name: "DISPLAY1".into(),
                x: 0,
                y: 0,
                width: 1920,
                height: 1080,
                is_primary: true,
                scale_factor: 1.0,
            });

        self.panels_list = self.hub.list_panels();
        let visible_panels: HashMap<String, PanelRuntimeDto> = self
            .panels_list
            .iter()
            .filter(|p| p.visible)
            .map(|p| (p.spec.id.clone(), p.clone()))
            .collect();

        // 1. Close unlocked panel windows that are no longer visible or were removed.
        let to_close: Vec<window::Id> = self
            .windows
            .iter()
            .filter_map(|(&wid, role)| match role {
                WindowRole::Surface {
                    surface: SurfaceKind::Panel,
                    instance_id: Some(pid),
                    ..
                } if !visible_panels.contains_key(pid) => Some(wid),
                _ => None,
            })
            .collect();
        for wid in to_close {
            let removed = self.windows.remove(&wid);
            self.cleanup_window_geometry(wid, removed.as_ref());
            tasks.push(window::close(wid));
        }

        // 2. Hot-reconfigure existing open panel windows whose policy (Z-order, opacity, click-through, editable) changed.
        let mut already_open = std::collections::HashSet::new();
        for (&wid, role) in &mut self.windows {
            if let WindowRole::Surface {
                surface,
                instance_id: Some(pid),
                policy: stored,
                ..
            } = role
                && let Some(panel) = visible_panels.get(pid)
            {
                already_open.insert(pid.clone());
                let desired = Self::panel_window_policy(panel);
                if *stored != desired {
                    *stored = desired;
                    *surface = desired.surface;
                    let backend = Arc::clone(&self.backend);
                    tasks.push(window::run(wid, move |win| {
                        if let Ok(handle) = win.window_handle() {
                            let _ = backend.configure_surface_window(handle.as_raw(), desired);
                        }
                        Message::Noop
                    }));
                }
            }
        }

        // 3. Open newly visible panels at their monitor / dragged bounds / anchor corner.
        for (idx, panel) in self.panels_list.iter().filter(|p| p.visible).enumerate() {
            if already_open.contains(&panel.spec.id) {
                continue;
            }
            let target_mon = panel
                .spec
                .monitor
                .as_deref()
                .and_then(|name| monitors.iter().find(|m| m.name == name))
                .cloned()
                .unwrap_or_else(|| primary.clone());

            let w = panel.spec.width.max(220);
            let h = panel.spec.height.max(120);
            let margin = panel.spec.margin;
            let cascade = (idx as i32 % 4) * 28;
            let (raw_x, raw_y) = match (panel.spec.x, panel.spec.y) {
                (Some(x), Some(y)) => (x, y),
                _ => match panel.spec.anchor {
                    PanelAnchor::TopLeft => (
                        target_mon.x + margin + cascade,
                        target_mon.y + margin + cascade,
                    ),
                    PanelAnchor::TopRight => (
                        target_mon.x + target_mon.width as i32 - w as i32 - margin - cascade,
                        target_mon.y + margin + cascade,
                    ),
                    PanelAnchor::BottomLeft => (
                        target_mon.x + margin + cascade,
                        target_mon.y + target_mon.height as i32 - h as i32 - margin - cascade,
                    ),
                    PanelAnchor::BottomRight => (
                        target_mon.x + target_mon.width as i32 - w as i32 - margin - cascade,
                        target_mon.y + target_mon.height as i32 - h as i32 - margin - cascade,
                    ),
                },
            };
            let (px, py, cw, ch) = clamp_bounds_to_monitors(raw_x, raw_y, w, h, &monitors);
            let policy = Self::panel_window_policy(panel);
            let level = match panel.effective_z {
                PanelZOrder::Topmost => window::Level::AlwaysOnTop,
                PanelZOrder::Normal => window::Level::Normal,
                PanelZOrder::Bottom => window::Level::AlwaysOnBottom,
            };
            let settings = window::Settings {
                size: Size::new(cw as f32, ch as f32),
                min_size: Some(Size::new(220.0, 120.0)),
                position: window::Position::Specific(Point::new(px as f32, py as f32)),
                decorations: false,
                transparent: false,
                resizable: true,
                level,
                exit_on_close_request: false,
                platform_specific: overlay_platform_specific(),
                ..Default::default()
            };
            let (id, task) = window::open(settings);
            self.window_geometries.insert(id, GeometryCollector::new());
            self.windows.insert(
                id,
                WindowRole::Surface {
                    surface: policy.surface,
                    instance_id: Some(panel.spec.id.clone()),
                    monitor: target_mon,
                    policy,
                },
            );
            tasks.push(task.map(Message::WindowOpened));
        }

        Task::batch(tasks)
    }

    /// Re-clamp already-open unlocked Panel windows when the active display topology or
    /// orientation changes (e.g., Host A landscape -> Host B portrait RDP or dynamic RDP resize)
    /// so no panel is left stranded off-screen.
    fn reclamp_open_panels_to_monitors(&mut self) -> Task<Message> {
        if self.locked {
            return Task::none();
        }
        let monitors: Vec<MonitorRect> = self.monitors.iter().map(logical_monitor_rect).collect();
        if monitors.is_empty() {
            return Task::none();
        }
        let primary = monitors
            .iter()
            .find(|m| m.is_primary)
            .cloned()
            .unwrap_or_else(|| monitors[0].clone());

        self.panels_list = self.hub.list_panels();
        let mut tasks = Vec::new();
        for (&wid, role) in &mut self.windows {
            let WindowRole::Surface {
                surface: SurfaceKind::Panel,
                instance_id: Some(pid),
                monitor: stored_mon,
                policy,
            } = role
            else {
                continue;
            };
            if policy.editable {
                continue;
            }
            let Some((idx, panel)) = self
                .panels_list
                .iter()
                .enumerate()
                .find(|(_, p)| p.spec.id == *pid)
            else {
                continue;
            };
            let target_mon = panel
                .spec
                .monitor
                .as_deref()
                .and_then(|name| monitors.iter().find(|m| m.name == name))
                .cloned()
                .unwrap_or_else(|| primary.clone());

            if !monitor_geometry_changed(stored_mon, &target_mon)
                && stored_mon.name == target_mon.name
            {
                continue;
            }
            *stored_mon = target_mon.clone();

            let w = panel.spec.width.max(220);
            let h = panel.spec.height.max(120);
            let margin = panel.spec.margin;
            let cascade = (idx as i32 % 4) * 28;
            let (raw_x, raw_y) = match (panel.spec.x, panel.spec.y) {
                (Some(x), Some(y)) => (x, y),
                _ => match panel.spec.anchor {
                    PanelAnchor::TopLeft => (
                        target_mon.x + margin + cascade,
                        target_mon.y + margin + cascade,
                    ),
                    PanelAnchor::TopRight => (
                        target_mon.x + target_mon.width as i32 - w as i32 - margin - cascade,
                        target_mon.y + margin + cascade,
                    ),
                    PanelAnchor::BottomLeft => (
                        target_mon.x + margin + cascade,
                        target_mon.y + target_mon.height as i32 - h as i32 - margin - cascade,
                    ),
                    PanelAnchor::BottomRight => (
                        target_mon.x + target_mon.width as i32 - w as i32 - margin - cascade,
                        target_mon.y + target_mon.height as i32 - h as i32 - margin - cascade,
                    ),
                },
            };
            let (px, py, cw, ch) = clamp_bounds_to_monitors(raw_x, raw_y, w, h, &monitors);
            tasks.push(window::move_to(wid, Point::new(px as f32, py as f32)));
            tasks.push(window::resize(wid, Size::new(cw as f32, ch as f32)));
        }
        Task::batch(tasks)
    }

    fn supports_security_lock(&self) -> bool {
        self.snapshot.status.capabilities.ghost_capture_exclusion
    }

    /// Monitors eligible for Lock surfaces and layout roles. Ghost virtual displays are excluded,
    /// and the physical monitor that was primary before Ghost Lock keeps the primary role, so the
    /// Control Center's Primary layout always applies to the physical screen.
    /// Monitors eligible for Lock surfaces. When a Ghost Virtual Main Display is active (macOS),
    /// virtual displays are NEVER returned — even if all physical monitors are powered off or
    /// disconnected (headless Mac mini) — so Veil never covers the Remote Desktop display.
    fn lock_target_monitors(&self) -> Vec<MonitorRect> {
        select_physical_lock_monitors(
            self.backend.list_monitors(),
            &self.ghost_virtual_monitors,
            self.ghost_primary_physical.as_deref(),
        )
    }

    fn open_lock_window(&mut self, monitor: MonitorRect, mode: LockMode) -> Task<Message> {
        let logical = logical_monitor_rect(&monitor);
        let settings = window::Settings {
            size: Size::new(logical.width as f32, logical.height as f32),
            position: window::Position::Specific(Point::new(logical.x as f32, logical.y as f32)),
            decorations: false,
            transparent: !cfg!(target_os = "macos"),
            resizable: false,
            level: window::Level::AlwaysOnTop,
            exit_on_close_request: false,
            platform_specific: overlay_platform_specific(),
            ..Default::default()
        };

        let (id, task) = window::open(settings);
        self.window_geometries.insert(id, GeometryCollector::new());
        self.windows.insert(
            id,
            WindowRole::Surface {
                surface: SurfaceKind::Lock,
                instance_id: None,
                monitor,
                policy: SurfaceWindowPolicy::lock(mode),
            },
        );
        let mut tasks = vec![task.map(Message::WindowOpened)];
        // On Linux Wayland (no bottom-layer / X11 EWMH full-screen hints), request native
        // compositor Fullscreen so the Lock surface covers GNOME top bar and Ubuntu Dock.
        if cfg!(target_os = "linux") && !self.snapshot.status.capabilities.panel_bottom_layer {
            tasks.push(window::set_mode(id, window::Mode::Fullscreen));
        }
        Task::batch(tasks)
    }

    /// Reconcile Lock windows against currently attached displays (covering hot-plug/unplug,
    /// macOS Ghost Virtual Display transitions, monitor rotation, and landscape <-> portrait
    /// Windows RDP resolution switches).
    fn sync_ghost_lock_monitors(&mut self) -> Task<Message> {
        let physical = self.lock_target_monitors();
        let physical_by_name: HashMap<&str, &MonitorRect> =
            physical.iter().map(|m| (m.name.as_str(), m)).collect();

        let mut stale_ids = Vec::new();
        let mut covered_names = std::collections::HashSet::new();
        let mut resized_windows: Vec<(window::Id, MonitorRect)> = Vec::new();
        for (&id, role) in &mut self.windows {
            if let WindowRole::Surface {
                surface: SurfaceKind::Lock,
                monitor,
                ..
            } = role
            {
                if let Some(&live) = physical_by_name.get(monitor.name.as_str()) {
                    covered_names.insert(monitor.name.clone());
                    if monitor_geometry_changed(monitor, live) {
                        *monitor = live.clone();
                        resized_windows.push((id, live.clone()));
                    }
                } else {
                    stale_ids.push(id);
                }
            }
        }

        let new_monitors: Vec<MonitorRect> = physical
            .iter()
            .filter(|m| !covered_names.contains(&m.name))
            .cloned()
            .collect();

        if stale_ids.is_empty() && new_monitors.is_empty() && resized_windows.is_empty() {
            return Task::none();
        }

        let mut tasks = Vec::new();
        for id in stale_ids {
            if let Some(role) = self.windows.remove(&id) {
                self.cleanup_window_geometry(id, Some(&role));
                tasks.push(window::close(id));
            }
        }
        for (id, live_mon) in resized_windows {
            let logical = logical_monitor_rect(&live_mon);
            let backend = Arc::clone(&self.backend);
            tasks.push(window::move_to(
                id,
                Point::new(logical.x as f32, logical.y as f32),
            ));
            tasks.push(window::resize(
                id,
                Size::new(logical.width as f32, logical.height as f32),
            ));
            tasks.push(window::run(id, move |win| {
                if let Ok(handle) = win.window_handle()
                    && let Err(err) = backend.set_window_bounds(
                        handle.as_raw(),
                        live_mon.x,
                        live_mon.y,
                        live_mon.width,
                        live_mon.height,
                    )
                {
                    warn!(
                        ?err,
                        "failed to update physical lock window bounds after display change"
                    );
                }
                Message::Noop
            }));
        }
        for monitor in new_monitors {
            tasks.push(self.open_lock_window(monitor, self.lock_mode));
        }

        self.monitors = physical.clone();
        self.hub.set_monitors(physical.len());
        self.hub.push_log(LogEntry {
            timestamp: Utc::now(),
            source: "veil".into(),
            level: LogLevel::Info,
            message: format!(
                "Lock display topology updated: covering {} monitor(s)",
                physical.len()
            ),
        });
        self.refresh_cached_state();
        Task::batch(tasks)
    }

    fn effective_monitors(&self) -> Vec<MonitorRect> {
        let all = self.backend.list_monitors();
        let excluded: Vec<String> = self
            .ghost_virtual_monitors
            .iter()
            .chain(self.tearing_down_virtual_monitors.iter())
            .cloned()
            .collect();
        let primary_hint = self
            .ghost_primary_physical
            .as_deref()
            .or(self.tearing_down_primary_physical.as_deref());
        filter_effective_monitors(all, &excluded, primary_hint)
    }

    fn engage_native_os_lock_with_awake(&mut self) -> Task<Message> {
        let exit_task = if self.locked && !self.supports_security_lock() {
            self.exit_lock_with_intent(None)
        } else {
            Task::none()
        };

        // Keep CPU & network awake while letting the OS lock the display hardware securely.
        let _ = self.backend.set_keep_awake(true, false);
        self.keep_awake_cpu_only_once = true;
        self.hub.set_keep_awake(true);
        self.hub.push_log(LogEntry {
            timestamp: Utc::now(),
            source: "veil".into(),
            level: LogLevel::Info,
            message: "Keep-Awake armed (CPU & network active) · engaging native OS lock".into(),
        });
        self.refresh_cached_state();

        if let Err(err) = self.backend.trigger_system_hard_lock() {
            warn!(%err, "failed to trigger native OS lock");
            self.manager_form.notice = Some((format!("Native OS lock failed: {err}"), true));
        }
        exit_task
    }

    fn enter_lock(&mut self, mode: LockMode) -> Task<Message> {
        if !self.supports_security_lock() {
            // macOS & Ubuntu Linux: Zero-permission Ambient Status Display (instant Esc exit,
            // no password required, no global input grab, no watchdog lockout risk).
            if self.locked {
                return self.exit_lock_with_intent(None);
            }

            let _ = self
                .backend
                .set_keep_awake(true, self.config.general.keep_awake_display);
            self.backend.activate_app();

            let drained: Vec<(window::Id, WindowRole)> = self.windows.drain().collect();
            let mut tasks = Vec::with_capacity(drained.len());
            for (id, role) in drained {
                self.cleanup_window_geometry(id, Some(&role));
                tasks.push(window::close(id));
            }

            let monitors = self.effective_monitors();
            self.monitors = monitors.clone();
            self.hub.set_monitors(monitors.len());
            self.locked = true;
            self.lock_mode = LockMode::Strict;
            self.last_physical_activity = Instant::now();
            self.lock_blacked_out = false;
            self.timed_wake_until = None;
            self.last_attention_count = self.hub.status().attention_count;
            self.password_buf.clear();
            self.auth_gate.reset();
            self.secure_desktop_seen = false;
            self.feedback = "Ambient Status Display · Press Esc or click Exit to return".into();
            self.feedback_is_error = false;
            self.hub.set_locked(true, LockMode::Strict, false);
            self.hub.push_log(LogEntry {
                timestamp: Utc::now(),
                source: "veil".into(),
                level: LogLevel::Info,
                message: format!(
                    "Entered Ambient Status Display across {} monitor(s)",
                    monitors.len()
                ),
            });
            self.refresh_cached_state();

            for monitor in monitors {
                let is_primary = monitor.is_primary;
                let logical = logical_monitor_rect(&monitor);
                let settings = window::Settings {
                    size: Size::new(logical.width as f32, logical.height as f32),
                    position: window::Position::Specific(Point::new(
                        logical.x as f32,
                        logical.y as f32,
                    )),
                    decorations: false,
                    transparent: true,
                    resizable: false,
                    level: window::Level::AlwaysOnTop,
                    exit_on_close_request: false,
                    platform_specific: overlay_platform_specific(),
                    ..Default::default()
                };

                let (id, task) = window::open(settings);
                self.window_geometries.insert(id, GeometryCollector::new());
                self.windows.insert(
                    id,
                    WindowRole::Surface {
                        surface: SurfaceKind::Lock,
                        instance_id: None,
                        monitor,
                        policy: SurfaceWindowPolicy::lock(LockMode::Strict),
                    },
                );
                tasks.push(task.map(Message::WindowOpened));
                if is_primary {
                    tasks.push(window::gain_focus(id));
                }
                if cfg!(target_os = "linux")
                    && !self.snapshot.status.capabilities.panel_bottom_layer
                {
                    tasks.push(window::set_mode(id, window::Mode::Fullscreen));
                }
            }

            return Task::batch(tasks);
        }

        if self.locked {
            return Task::none();
        }

        if self.config.security.password_hash.is_none() {
            warn!("refusing to lock: no password configured yet");
            self.manager_form.tab = ManagerTab::LockScreen;
            self.manager_form.lock_sub_tab = LockScreenSubTab::Security;
            self.manager_form.notice = Some((
                "Cannot lock yet: set a lock password below first (or run `veil passwd`).".into(),
                true,
            ));
            self.hub.push_log(LogEntry {
                timestamp: Utc::now(),
                source: "security".into(),
                level: LogLevel::Warn,
                message:
                    "Cannot lock: no password configured. Set one in Lock Screen → Security & Behavior or `veil passwd`."
                        .into(),
            });
            return self.open_manager_window();
        }

        let session = self.backend.desktop_session_kind();
        self.desktop_session = session;
        self.hub.set_desktop_session(session.as_str());
        if mode == LockMode::Ghost && session != DesktopSessionKind::Console {
            match self.config.security.rdp_session_policy {
                RdpSessionPolicy::Suspend => {
                    self.rdp_suspended_lock = Some(LockMode::Ghost);
                    self.lock_mode = LockMode::Ghost;
                    let _ = self
                        .backend
                        .set_keep_awake(true, self.config.general.keep_awake_display);
                    self.hub.set_rdp_lock_suspended(true);
                    self.hub.push_log(LogEntry {
                        timestamp: Utc::now(),
                        source: "veil".into(),
                        level: LogLevel::Info,
                        message: "Windows RDP session active — physical display is locked by Windows; Ghost Lock is armed and will engage automatically on physical console return".into(),
                    });
                    self.manager_form.tab = ManagerTab::Overview;
                    self.manager_form.notice = Some((
                        "Windows RDP active — Ghost Lock armed for physical console return (physical screen is locked by Windows).".into(),
                        false,
                    ));
                    self.refresh_cached_state();
                    // When invoked interactively inside an active RDP desktop (e.g. from the
                    // system tray or hotkey), surface Control Center on Overview so the user
                    // gets immediate visible confirmation instead of silent inaction.
                    if session == DesktopSessionKind::RemoteDesktop {
                        return self.open_manager_window();
                    }
                    return Task::none();
                }
                RdpSessionPolicy::Unlock if session == DesktopSessionKind::RemoteDesktop => {
                    self.manager_form.tab = ManagerTab::Overview;
                    self.manager_form.notice = Some((
                        "Windows RDP session active — Ghost Lock skipped (policy = Auto-Unlock). Change RDP policy in Lock Screen → Security & Behavior to lock over RDP.".into(),
                        false,
                    ));
                    self.hub.push_log(LogEntry {
                        timestamp: Utc::now(),
                        source: "veil".into(),
                        level: LogLevel::Info,
                        message: "Skipped Ghost Lock while Windows RDP session is active (policy = unlock)".into(),
                    });
                    self.refresh_cached_state();
                    return self.open_manager_window();
                }
                _ => {}
            }
        }
        self.rdp_suspended_lock = None;
        self.hub.set_rdp_lock_suspended(false);

        // Passive OS permission flow (e.g. macOS Accessibility & Input Monitoring):
        // instead of failing silently with a cryptic toast, proactively trigger the OS native
        // authorization dialog + open System Settings and surface Control Center's setup checklist.
        self.permissions = self.backend.check_permissions();
        if !self.permissions.all_granted {
            let _ = self.backend.request_permission(PermissionKind::AllMissing);
            self.manager_form.tab = ManagerTab::Overview;
            self.manager_form.notice = Some((
                "Permission required before locking: approve Veil in System Settings → Privacy & Security (Accessibility & Input Monitoring), then engage Lock Screen again.".into(),
                false,
            ));
            self.hub.push_log(LogEntry {
                timestamp: Utc::now(),
                source: "security".into(),
                level: LogLevel::Warn,
                message: self.permissions.guidance.clone().unwrap_or_else(|| {
                    "Lock Screen paused: OS privacy permissions required.".into()
                }),
            });
            return self.open_manager_window();
        }

        // Capability-driven Lock mode: platforms without OS capture exclusion (macOS 15+, Ubuntu)
        // must never enable Ghost click-through / key passthrough behind a visible opaque Lock Screen,
        // so both local and Remote Desktop users can type their password directly to unlock.
        let mode = if self.snapshot.status.capabilities.ghost_capture_exclusion {
            mode
        } else {
            LockMode::Strict
        };

        let (vd_guard, excluded_monitors) = if mode == LockMode::Ghost {
            // Remember which physical monitor is primary BEFORE the virtual display takes over
            // the OS main-display slot (filtering any still-tearing-down virtual display too).
            let pre_primary = self
                .effective_monitors()
                .into_iter()
                .find(|m| m.is_primary)
                .map(|m| m.name);
            self.tearing_down_virtual_monitors.clear();
            self.tearing_down_primary_physical = None;
            self.tearing_down_virtual_until = None;
            match self.backend.prepare_ghost_display() {
                Ok(iso) => {
                    if !iso.excluded_monitor_names.is_empty() {
                        self.ghost_primary_physical = pre_primary;
                    }
                    (iso.guard, iso.excluded_monitor_names)
                }
                Err(err) => {
                    warn!(%err, "failed to prepare virtual Ghost display — continuing on physical monitors");
                    (None, Vec::new())
                }
            }
        } else {
            (None, Vec::new())
        };
        self.virtual_display = vd_guard;
        self.ghost_virtual_monitors = excluded_monitors;

        let _ = self
            .backend
            .set_keep_awake(true, self.config.general.keep_awake_display);

        let watchdog_armed = if self.config.security.fallback_lock_on_kill {
            match ArmedWatchdog::arm(Arc::clone(&self.backend), None) {
                Ok(wd) => {
                    self.watchdog = Some(wd);
                    true
                }
                Err(err) => {
                    error!(%err, "failed to arm dual-process watchdog");
                    false
                }
            }
        } else {
            false
        };

        match self.backend.start_input_gate(mode, self.key_tx.clone()) {
            Ok(guard) => {
                self.input_gate = Some(guard);
            }
            Err(err) => {
                error!(%err, "failed to install input gate — disarming lock");
                if let Some(wd) = self.watchdog.take() {
                    wd.disarm();
                }
                self.virtual_display = None;
                self.ghost_virtual_monitors.clear();
                self.ghost_primary_physical = None;
                self.manager_form.notice =
                    Some((format!("Cannot engage lock screen: {err}"), true));
                self.hub.push_log(LogEntry {
                    timestamp: Utc::now(),
                    source: "security".into(),
                    level: LogLevel::Error,
                    message: format!("Failed to install input gate: {err}"),
                });
                return self.open_manager_window();
            }
        }

        let drained: Vec<(window::Id, WindowRole)> = self.windows.drain().collect();
        let mut tasks = Vec::with_capacity(drained.len());
        for (id, role) in drained {
            self.cleanup_window_geometry(id, Some(&role));
            tasks.push(window::close(id));
        }

        // Lock surfaces cover ONLY physical monitors. When a Virtual Main Display is active
        // (macOS Ghost Mode) it is strictly excluded — even when 0 physical monitors are active
        // (headless Mac mini with external monitor powered off).
        let monitors = self.lock_target_monitors();
        self.monitors = monitors.clone();
        self.hub.set_monitors(monitors.len());
        let lock_monitors = monitors.clone();
        self.locked = true;
        self.lock_mode = mode;
        self.last_physical_activity = Instant::now();
        self.lock_blacked_out = false;
        self.timed_wake_until = None;
        self.last_attention_count = self.hub.status().attention_count;
        self.password_buf.clear();
        self.auth_gate.reset();
        self.secure_desktop_seen = false;
        self.feedback = match mode {
            LockMode::Ghost => "Physical input locked · Agent input passing through".into(),
            LockMode::Strict => {
                if self.snapshot.status.capabilities.ghost_capture_exclusion {
                    "Strict lock active · All input blocked".into()
                } else {
                    "Screen locked · Type your password and press Enter to unlock".into()
                }
            }
        };
        self.feedback_is_error = false;
        self.hub.set_locked(true, mode, watchdog_armed);
        self.hub.push_log(LogEntry {
            timestamp: Utc::now(),
            source: "veil".into(),
            level: LogLevel::Info,
            message: format!(
                "Screen veiled in {:?} mode across {} monitor(s)",
                mode,
                monitors.len()
            ),
        });
        self.refresh_cached_state();

        for monitor in lock_monitors {
            tasks.push(self.open_lock_window(monitor, mode));
        }

        Task::batch(tasks)
    }

    fn suspend_lock_for_rdp(&mut self) -> Task<Message> {
        let mode = self.lock_mode;
        self.locked = false;
        self.rdp_suspended_lock = Some(mode);
        self.lock_blacked_out = false;
        self.timed_wake_until = None;
        self.secure_desktop_seen = false;
        self.password_buf.clear();
        self.auth_gate.reset();

        if let Some(wd) = self.watchdog.take() {
            wd.disarm();
        }
        self.input_gate = None;

        let lock_ids: Vec<window::Id> = self
            .windows
            .iter()
            .filter_map(|(&id, role)| {
                matches!(
                    role,
                    WindowRole::Surface {
                        surface: SurfaceKind::Lock,
                        ..
                    }
                )
                .then_some(id)
            })
            .collect();
        let mut tasks = Vec::with_capacity(lock_ids.len() + 1);
        for id in lock_ids {
            if let Some(role) = self.windows.remove(&id) {
                self.cleanup_window_geometry(id, Some(&role));
                tasks.push(window::close(id));
            }
        }

        self.monitors = self.effective_monitors();
        self.hub.set_monitors(self.monitors.len());
        let _ = self
            .backend
            .set_keep_awake(true, self.config.general.keep_awake_display);
        self.hub.set_locked(false, mode, false);
        self.hub.set_rdp_lock_suspended(true);
        self.hub.push_log(LogEntry {
            timestamp: Utc::now(),
            source: "veil".into(),
            level: LogLevel::Info,
            message: "Windows RDP session attached — Ghost Lock yielded (physical display protected by Windows Lock Screen); will re-engage on console return".into(),
        });
        self.refresh_cached_state();
        tasks.push(self.sync_unlocked_surfaces());
        Task::batch(tasks)
    }

    fn reconcile_desktop_session(&mut self, session: DesktopSessionKind) -> Task<Message> {
        let prev = self.desktop_session;
        self.desktop_session = session;
        self.hub.set_desktop_session(session.as_str());
        if prev != session {
            info!(?prev, ?session, locked = self.locked, suspended = ?self.rdp_suspended_lock, "OS desktop session changed");
            self.monitors = self.effective_monitors();
            self.hub.set_monitors(self.monitors.len());
        }

        match decide_rdp_session_transition(
            session,
            self.locked,
            self.lock_mode,
            self.rdp_suspended_lock,
            self.config.security.rdp_session_policy,
        ) {
            RdpTransitionAction::None => {
                if prev != session && session != DesktopSessionKind::Disconnected {
                    if self.locked {
                        let sync = self.sync_ghost_lock_monitors();
                        let settle = Task::perform(
                            async {
                                tokio::time::sleep(Duration::from_millis(500)).await;
                            },
                            |_| Message::ReconcileLockMonitors,
                        );
                        return Task::batch([sync, settle]);
                    } else {
                        self.refresh_cached_state();
                        return self.reclamp_open_panels_to_monitors();
                    }
                }
                Task::none()
            }
            RdpTransitionAction::SuspendLock => {
                info!("yielding Ghost Lock for active Windows RDP session");
                self.suspend_lock_for_rdp()
            }
            RdpTransitionAction::UnlockForRdp => {
                info!(
                    "unlocking Ghost Lock for authenticated Windows RDP session (policy = unlock)"
                );
                self.hub.push_log(LogEntry {
                    timestamp: Utc::now(),
                    source: "veil".into(),
                    level: LogLevel::Info,
                    message: "Windows RDP session attached — Ghost Lock automatically unlocked (rdp_session_policy = unlock)".into(),
                });
                self.exit_lock_with_intent(None)
            }
            RdpTransitionAction::ReengageSuspendedLock(mode) => {
                info!(
                    ?mode,
                    "returned to physical console — re-engaging yielded Ghost Lock"
                );
                self.rdp_suspended_lock = None;
                self.hub.set_rdp_lock_suspended(false);
                self.hub.push_log(LogEntry {
                    timestamp: Utc::now(),
                    source: "veil".into(),
                    level: LogLevel::Info,
                    message: "Returned to physical console — re-engaging yielded Ghost Lock".into(),
                });
                let lock_task = self.enter_lock(mode);
                // Re-check monitor topology shortly after console attach so any secondary
                // physical display (e.g. vertical monitor) that finishes waking up is covered too.
                let settle = Task::perform(
                    async {
                        tokio::time::sleep(Duration::from_millis(500)).await;
                    },
                    |_| Message::ReconcileLockMonitors,
                );
                Task::batch([lock_task, settle])
            }
        }
    }

    fn attempt_unlock_with_intent(
        &mut self,
        candidate: &str,
        intent: Option<UnlockIntent>,
    ) -> Task<Message> {
        if !self.locked && self.rdp_suspended_lock.is_none() {
            return Task::none();
        }

        let verdict = self
            .auth_gate
            .attempt(candidate, self.config.security.password_hash.as_deref());

        match verdict {
            UnlockVerdict::Accepted => {
                info!("unlock password accepted");
                self.exit_lock_with_intent(intent)
            }
            UnlockVerdict::Rejected {
                attempts,
                cooldown_ms,
            } => {
                let msg = format!(
                    "Invalid password (attempt {attempts}) · wait {:.1}s",
                    cooldown_ms as f64 / 1000.0
                );
                self.feedback = msg.clone();
                self.feedback_is_error = true;
                self.remote_unlock_feedback = msg;
                self.remote_unlock_is_error = true;
                Task::none()
            }
            UnlockVerdict::CooldownActive { remaining_ms } => {
                let msg = format!(
                    "Too many attempts · wait {:.1}s",
                    remaining_ms as f64 / 1000.0
                );
                self.feedback = msg.clone();
                self.feedback_is_error = true;
                self.remote_unlock_feedback = msg;
                self.remote_unlock_is_error = true;
                Task::none()
            }
            UnlockVerdict::TriggerHardLock { attempts } => {
                warn!(
                    attempts,
                    "max failed password attempts reached — triggering OS hard lock"
                );
                let msg = "Max attempts reached · engaging OS lock".to_string();
                self.feedback = msg.clone();
                self.feedback_is_error = true;
                self.remote_unlock_feedback = msg;
                self.remote_unlock_is_error = true;
                let _ = self.backend.trigger_system_hard_lock();
                Task::none()
            }
            UnlockVerdict::NotConfigured => self.exit_lock_with_intent(intent),
        }
    }

    fn exit_lock_with_intent(&mut self, intent: Option<UnlockIntent>) -> Task<Message> {
        let was_rdp_suspended = !self.locked && self.rdp_suspended_lock.is_some();
        self.locked = false;
        self.rdp_suspended_lock = None;
        self.hub.set_rdp_lock_suspended(false);
        self.last_unlocked_at = Instant::now();
        self.lock_blacked_out = false;
        self.timed_wake_until = None;
        self.password_buf.clear();
        self.remote_unlock_input.clear();
        self.remote_unlock_show_password = false;
        self.remote_unlock_feedback.clear();
        self.remote_unlock_is_error = false;
        self.remote_unlock_intent = UnlockIntent::UnlockOnly;

        if let Some(wd) = self.watchdog.take() {
            wd.disarm();
        }

        self.input_gate = None;
        self.virtual_display = None;
        self.idle_perm_fallback_triggered = false;
        let torn_down = std::mem::take(&mut self.ghost_virtual_monitors);
        let prev_primary = self.ghost_primary_physical.take();
        if !torn_down.is_empty() {
            self.tearing_down_virtual_monitors = torn_down;
            self.tearing_down_primary_physical = prev_primary;
            self.tearing_down_virtual_until = Some(Instant::now() + Duration::from_secs(10));
        }
        self.monitors = self.effective_monitors();
        self.hub.set_monitors(self.monitors.len());

        let _ = self.backend.set_keep_awake(
            self.config.general.keep_awake_always,
            self.config.general.keep_awake_display,
        );

        self.hub.set_locked(false, self.lock_mode, false);
        self.hub.push_log(LogEntry {
            timestamp: Utc::now(),
            source: "veil".into(),
            level: LogLevel::Success,
            message: if was_rdp_suspended {
                "Disarmed RDP-yielded Ghost Lock".into()
            } else if self.supports_security_lock() {
                "Workspace unlocked".into()
            } else {
                "Exited Ambient Status Display".into()
            },
        });
        self.refresh_cached_state();

        let drained: Vec<(window::Id, WindowRole)> = self.windows.drain().collect();
        let mut close_tasks = Vec::with_capacity(drained.len());
        for (id, role) in drained {
            self.cleanup_window_geometry(id, Some(&role));
            close_tasks.push(window::close(id));
        }

        if intent == Some(UnlockIntent::Quit) {
            self.hub.emit(HubEvent::ShutdownRequested);
            return Task::batch(close_tasks).chain(self.perform_shutdown());
        }

        let mut after_tasks = vec![self.sync_unlocked_surfaces()];
        if intent == Some(UnlockIntent::OpenManager) {
            after_tasks.push(self.open_manager_window());
        }
        Task::batch(close_tasks).chain(Task::batch(after_tasks))
    }

    fn open_remote_unlock_window(&mut self, intent: UnlockIntent) -> Task<Message> {
        if !self.locked && self.rdp_suspended_lock.is_none() {
            return match intent {
                UnlockIntent::UnlockOnly => Task::none(),
                UnlockIntent::OpenManager => self.open_manager_window(),
                UnlockIntent::Quit => {
                    self.hub.emit(HubEvent::ShutdownRequested);
                    self.perform_shutdown()
                }
            };
        }

        if !self.supports_security_lock() {
            return self.exit_lock_with_intent(Some(intent));
        }

        self.backend.activate_app();
        self.remote_unlock_intent = intent;
        self.remote_unlock_input.clear();
        self.remote_unlock_show_password = false;
        self.remote_unlock_is_error = false;
        let rdp_armed_only = !self.locked && self.rdp_suspended_lock.is_some();
        let prompt_msg = match intent {
            UnlockIntent::UnlockOnly if rdp_armed_only => {
                "Ghost Lock is armed for physical console return — enter your password to disarm."
            }
            UnlockIntent::UnlockOnly => "Enter your password to unlock this workspace.",
            UnlockIntent::OpenManager => {
                "Screen is locked — enter your password to unlock and open Control Center."
            }
            UnlockIntent::Quit if rdp_armed_only => {
                "Ghost Lock is armed — enter your password to disarm and quit Veil."
            }
            UnlockIntent::Quit => {
                "Cannot quit while locked — enter your password to unlock and quit Veil."
            }
        };
        self.remote_unlock_feedback = prompt_msg.into();
        self.feedback = prompt_msg.into();
        self.feedback_is_error = intent == UnlockIntent::Quit;

        for (&id, role) in &self.windows {
            if matches!(role, WindowRole::RemoteUnlock) {
                return Task::batch([
                    window::gain_focus(id),
                    operation::focus(remote_unlock_input_id()),
                ]);
            }
        }

        // On Windows (DWM WDA_EXCLUDEFROMCAPTURE), RemoteUnlock stays at Normal Z-order
        // behind the physical Ghost lock shield while remaining visible over Remote Desktop.
        // On macOS (Virtual Main Display), place RemoteUnlock centered on the Virtual Main Display
        // at AlwaysOnTop / Shielding+1 so it is ALWAYS visible and never trapped behind the physical
        // Lock Screen even if the user clicked Veil's Menu Bar icon on the physical display.
        let level = if self.snapshot.status.capabilities.ghost_capture_exclusion
            && !cfg!(target_os = "macos")
        {
            window::Level::Normal
        } else {
            window::Level::AlwaysOnTop
        };
        let position = if cfg!(target_os = "macos") {
            // Query live OS monitors directly (not `self.monitors`, which filters out Ghost
            // virtual displays for Lock Screen role assignment) so RemoteUnlock always centers
            // on the active Ghost Virtual Main Display rather than floating over the physical
            // Lock Screen.
            let raw_monitors = self.backend.list_monitors();
            raw_monitors
                .iter()
                .find(|m| self.ghost_virtual_monitors.iter().any(|v| v == &m.name))
                .or_else(|| raw_monitors.iter().find(|m| m.is_primary))
                .map(|m| {
                    let logical = logical_monitor_rect(m);
                    let x = logical.x as f32 + (logical.width as f32 - 450.0) * 0.5;
                    let y = logical.y as f32 + (logical.height as f32 - 268.0) * 0.5;
                    window::Position::Specific(Point::new(x, y))
                })
                .unwrap_or(window::Position::Centered)
        } else {
            window::Position::Centered
        };
        let settings = window::Settings {
            size: Size::new(450.0, 268.0),
            position,
            decorations: true,
            transparent: false,
            resizable: false,
            level,
            icon: window::icon::from_rgba(build_app_icon_rgba(32), 32, 32).ok(),
            exit_on_close_request: false,
            ..Default::default()
        };
        let (id, task) = window::open(settings);
        self.windows.insert(id, WindowRole::RemoteUnlock);
        task.map(Message::WindowOpened)
    }

    fn close_remote_unlock_windows(&mut self) -> Task<Message> {
        self.remote_unlock_input.clear();
        self.remote_unlock_show_password = false;
        self.remote_unlock_is_error = false;
        let ids: Vec<window::Id> = self
            .windows
            .iter()
            .filter_map(|(&id, role)| matches!(role, WindowRole::RemoteUnlock).then_some(id))
            .collect();
        for id in &ids {
            self.windows.remove(id);
        }
        Task::batch(ids.into_iter().map(window::close))
    }

    fn render_remote_unlock_dialog(&self) -> Element<'_, Message> {
        let pal = Palette::from_theme(&self.theme);
        let mode_badge = match self.lock_mode {
            LockMode::Ghost => badge("GHOST LOCK", pal.warn),
            LockMode::Strict => badge("STRICT LOCK", pal.danger),
        };
        let (submit_label, submit_tone) = match self.remote_unlock_intent {
            UnlockIntent::UnlockOnly => ("Unlock", ButtonTone::Primary),
            UnlockIntent::OpenManager => ("Unlock & Open", ButtonTone::Primary),
            UnlockIntent::Quit => ("Unlock & Quit", ButtonTone::Danger),
        };

        let header = row![
            veil_logo(pal, 28.0),
            column![
                row![
                    text("Veil is Locked")
                        .size(16)
                        .font(FONT_BOLD)
                        .color(pal.text),
                    mode_badge,
                ]
                .spacing(8)
                .align_y(Alignment::Center),
                text("Physical screen is veiled · Remote Desktop prompt")
                    .size(11)
                    .color(pal.text_muted),
            ]
            .spacing(2),
        ]
        .spacing(12)
        .align_y(Alignment::Center);

        let status_color = if self.remote_unlock_is_error {
            pal.danger
        } else {
            pal.text_secondary
        };

        let input = styled_submit_password_input(
            remote_unlock_input_id(),
            "Enter unlock password...",
            &self.remote_unlock_input,
            pal,
            self.remote_unlock_show_password,
            Message::RemoteUnlockInputChanged,
            Message::SubmitRemoteUnlock,
            Message::ToggleRemoteUnlockShowPassword,
        );

        let actions = row![
            space().width(Length::Fill),
            styled_button("Cancel", ButtonTone::Ghost, pal, Message::CloseRemoteUnlock,),
            styled_button(submit_label, submit_tone, pal, Message::SubmitRemoteUnlock),
        ]
        .spacing(10)
        .align_y(Alignment::Center)
        .width(Length::Fill);

        let content = column![
            header,
            hairline(pal),
            text(self.remote_unlock_feedback.as_str())
                .size(13)
                .color(status_color),
            input,
            space().height(Length::Fill),
            actions,
        ]
        .spacing(14)
        .padding(22)
        .width(Length::Fill)
        .height(Length::Fill);

        container(content)
            .width(Length::Fill)
            .height(Length::Fill)
            .style(move |_| container::Style {
                background: Some(pal.canvas.into()),
                ..Default::default()
            })
            .into()
    }

    fn app_window_theme(&self) -> AppWindowTheme {
        let pal = Palette::from_theme(&self.theme);
        let to_u8 = |c: f32| (c.clamp(0.0, 1.0) * 255.0).round() as u8;
        AppWindowTheme {
            is_light: pal.is_light,
            caption_rgb: (
                to_u8(pal.canvas.r),
                to_u8(pal.canvas.g),
                to_u8(pal.canvas.b),
            ),
            text_rgb: (to_u8(pal.text.r), to_u8(pal.text.g), to_u8(pal.text.b)),
        }
    }

    fn restyle_open_app_windows(&self) -> Task<Message> {
        let win_theme = self.app_window_theme();
        let tasks: Vec<Task<Message>> = self
            .windows
            .iter()
            .filter(|(_, role)| {
                matches!(
                    role,
                    WindowRole::Manager | WindowRole::LockPreview { .. } | WindowRole::RemoteUnlock
                )
            })
            .map(|(&id, _)| {
                let backend = Arc::clone(&self.backend);
                window::run(id, move |win| {
                    if let Ok(handle) = win.window_handle() {
                        let _ = backend.style_app_window(handle.as_raw(), win_theme);
                    }
                    Message::WindowConfigured(id)
                })
            })
            .collect();
        if tasks.is_empty() {
            Task::none()
        } else {
            Task::batch(tasks)
        }
    }

    fn reload_config(&mut self) -> Task<Message> {
        match VeilConfig::load_or_create(&self.config_path) {
            Ok(cfg) => {
                self.theme = VeilTheme::resolve(&cfg.display.theme, Some(&self.theme_path));
                self.auth_gate = AuthGate::new(
                    cfg.security.failed_attempt_cooldown_ms,
                    cfg.security.max_failed_attempts_before_hard_lock,
                );
                self.hub.apply_active_layouts(ActiveLayoutsDto {
                    lock_primary: cfg.surfaces.lock_primary_layout.clone(),
                    lock_secondary: cfg.surfaces.lock_secondary_layout.clone(),
                });
                self.hub.set_lock_modules(cfg.surfaces.lock_modules.clone());
                self.hub
                    .set_lock_secondary_modules(cfg.surfaces.lock_secondary_modules.clone());
                self.hub
                    .set_lock_monitors(cfg.surfaces.lock_monitors.clone());
                self.monitors = self.effective_monitors();
                self.hub.set_monitors(self.monitors.len());
                let keep_awake_changed =
                    cfg.general.keep_awake_always != self.config.general.keep_awake_always;
                if !self.locked {
                    let _ = self.backend.set_keep_awake(
                        cfg.general.keep_awake_always,
                        cfg.general.keep_awake_display,
                    );
                    if keep_awake_changed {
                        self.hub.set_keep_awake(cfg.general.keep_awake_always);
                    }
                }
                let hotkeys_changed = cfg.general.lock_hotkey != self.config.general.lock_hotkey
                    || cfg.general.panels_hotkey != self.config.general.panels_hotkey;
                let prev_launch_at_startup = self.config.general.launch_at_startup;
                self.hub.set_plugin_grants(cfg.plugins.grants.clone());
                self.hub.sync_panels_from_config(
                    cfg.surfaces.normalized_panels(),
                    cfg.surfaces.effective_max_panels(),
                );
                self.config = cfg;
                self.hub
                    .set_lock_overlays(self.config.surfaces.lock_overlays.clone());
                self.manager_form.sync_from_config(&self.config);
                let startup_err = self.sync_launch_at_startup(Some(prev_launch_at_startup));
                if hotkeys_changed {
                    self.hub.emit(HubEvent::HotkeysUpdated {
                        lock_hotkey: self.config.general.lock_hotkey.clone(),
                        panels_hotkey: self.config.general.panels_hotkey.clone(),
                    });
                }
                self.refresh_cached_state();
                let unknown_mods = find_unknown_module_ids(&self.config, &self.modules_list);
                if !unknown_mods.is_empty() {
                    let warn_msg = format!(
                        "Unknown module ID(s) in config.toml (ignored): {} — run `veil module list` to see available IDs",
                        unknown_mods.join(", ")
                    );
                    warn!(%warn_msg);
                    self.hub.push_log(LogEntry {
                        timestamp: Utc::now(),
                        source: "veil".into(),
                        level: LogLevel::Warn,
                        message: warn_msg.clone(),
                    });
                    if startup_err.is_none() {
                        self.manager_form.notice = Some((warn_msg, true));
                    }
                }
                let notice_msg = format!("Reloaded config.toml and theme `{}`", self.theme.name);
                if let Some(err_msg) = startup_err {
                    self.manager_form.notice = Some((err_msg, true));
                } else if unknown_mods.is_empty() {
                    self.manager_form.notice = Some((notice_msg.clone(), false));
                }
                let now_inst = Instant::now();
                let duplicate_burst = self
                    .last_reload_at
                    .is_some_and(|prev| now_inst.duration_since(prev) < Duration::from_millis(600));
                self.last_reload_at = Some(now_inst);
                if !duplicate_burst {
                    self.hub.push_log(LogEntry {
                        timestamp: Utc::now(),
                        source: "veil".into(),
                        level: LogLevel::Info,
                        message: notice_msg,
                    });
                    info!(theme = %self.theme.name, "reloaded Veil config, surfaces, and theme");
                }
                let restyle = self.restyle_open_app_windows();
                if !self.locked {
                    return Task::batch([restyle, self.sync_unlocked_surfaces()]);
                }
                return restyle;
            }
            Err(err) => {
                warn!(%err, "failed to reload config.toml");
                let err_msg = format!("Failed to reload config.toml: {err}");
                self.manager_form.notice = Some((err_msg.clone(), true));
                self.hub.push_log(LogEntry {
                    timestamp: Utc::now(),
                    source: "veil".into(),
                    level: LogLevel::Error,
                    message: err_msg,
                });
                if !self.locked {
                    return self.open_manager_window();
                }
            }
        }
        Task::none()
    }

    fn build_lock_overlay_canvas(&self, window_id: window::Id) -> Element<'_, Message> {
        let collector = self
            .window_geometries
            .get(&window_id)
            .cloned()
            .unwrap_or_default();
        let runtime = self
            .overlay_runtimes
            .get(&window_id)
            .cloned()
            .unwrap_or_default();
        let actors = self
            .actor_runtimes
            .get(&window_id)
            .cloned()
            .unwrap_or_default();
        let channels = OverlayCanvasProgram::extract_channel_frames(
            &self.active_lock_overlays,
            &self.snapshot.channels,
        );
        iced::widget::canvas(OverlayCanvasProgram {
            overlays: self.active_lock_overlays.clone(),
            collector,
            runtime,
            actors,
            theme: self.theme.clone(),
            channels,
            now: self.overlay_now,
        })
        .width(Length::Fill)
        .height(Length::Fill)
        .into()
    }

    fn handle_overlay_frame(&mut self) {
        let now = Instant::now();
        self.overlay_now = now;
        let cursor_state = self.backend.get_cursor_state();

        let (trail_spacing, trail_ttl) = self
            .active_lock_overlays
            .iter()
            .find_map(|ov| match &ov.spec {
                OverlaySpec::PointerSprite {
                    trail_spacing_px,
                    trail_ttl_ms,
                    ..
                } => Some((
                    trail_spacing_px.clamp(16.0, 240.0),
                    (*trail_ttl_ms).min(5000),
                )),
                _ => None,
            })
            .unwrap_or((52.0, 900));

        let targets: Vec<(window::Id, MonitorRect)> = self
            .windows
            .iter()
            .filter_map(|(&id, role)| match role {
                WindowRole::Surface {
                    surface: SurfaceKind::Lock,
                    monitor,
                    ..
                } => Some((id, monitor.clone())),
                _ => None,
            })
            .collect();

        for (id, monitor) in targets {
            let ui_scale = self.scale_factor(id).max(0.5);
            let local_pointer = cursor_state.and_then(|(cx, cy, _)| {
                let in_x = cx >= monitor.x && cx < monitor.x + monitor.width as i32;
                let in_y = cy >= monitor.y && cy < monitor.y + monitor.height as i32;
                if in_x && in_y {
                    let scale = if monitor.scale_factor > 0.0 {
                        monitor.scale_factor
                    } else {
                        1.0
                    } * ui_scale;
                    Some((
                        (cx - monitor.x) as f32 / scale,
                        (cy - monitor.y) as f32 / scale,
                    ))
                } else {
                    None
                }
            });
            let pressed = cursor_state.is_some_and(|(_, _, p)| p && local_pointer.is_some());
            self.overlay_runtimes.entry(id).or_default().step(
                local_pointer,
                pressed,
                now,
                trail_spacing,
                trail_ttl,
            );

            // Emit privacy-preserving, debounced (>= 80ms) semantic hover change events
            // (`custom/veil/hover:lock:<monitor>`) so external plugins can react to which card
            // the cursor is hovering without ever exposing raw mouse coordinates.
            let (hovered_id, hovered_kind) = match (local_pointer, self.window_geometries.get(&id))
            {
                (Some((px, py)), Some(col)) => {
                    let anchors = col.anchors();
                    match hit_test_anchor(&anchors, px, py) {
                        Some(a) => (Some(a.id.clone()), Some(a.kind.clone())),
                        None => (None, None),
                    }
                }
                _ => (None, None),
            };
            let should_publish = match self.last_hover_publish.get(&id) {
                Some((prev_id, prev_pressed, prev_at)) => {
                    (*prev_id != hovered_id || *prev_pressed != pressed)
                        && now.saturating_duration_since(*prev_at) >= Duration::from_millis(80)
                }
                None => hovered_id.is_some() || pressed,
            };
            if should_publish {
                self.last_hover_publish
                    .insert(id, (hovered_id.clone(), pressed, now));
                self.hub.update_surface_hover(
                    "lock",
                    &monitor.name,
                    hovered_id.as_deref(),
                    hovered_kind.as_deref(),
                    pressed,
                );
            }
        }

        // Step event-driven / Bus-directed `SpatialActor` overlays on BOTH Lock and Safe Lock
        // Preview windows (completely independent of OS mouse movement, works in `veil capture lock`).
        let has_actor = self
            .active_lock_overlays
            .iter()
            .any(|ov| matches!(ov.spec, OverlaySpec::SpatialActor { .. }));
        if has_actor {
            let utc_now = Utc::now();
            let actor_windows: Vec<window::Id> = self
                .windows
                .iter()
                .filter_map(|(&id, role)| {
                    matches!(
                        role,
                        WindowRole::LockPreview { .. }
                            | WindowRole::Surface {
                                surface: SurfaceKind::Lock,
                                ..
                            }
                    )
                    .then_some(id)
                })
                .collect();

            for win_id in actor_windows {
                let anchors = self
                    .window_geometries
                    .get(&win_id)
                    .map(|c| c.anchors())
                    .unwrap_or_default();
                if anchors.is_empty() {
                    continue;
                }
                let win_actors = self.actor_runtimes.entry(win_id).or_default();
                for ov in self.active_lock_overlays.iter().take(4) {
                    if matches!(ov.spec, OverlaySpec::SpatialActor { .. }) {
                        win_actors.entry(ov.id.clone()).or_default().step(
                            &ov.spec,
                            &anchors,
                            &self.snapshot,
                            now,
                            utc_now,
                        );
                    }
                }
            }
        }
    }

    fn sync_surface_geometries(&mut self) {
        for (&id, role) in &self.windows {
            let Some(collector) = self.window_geometries.get(&id) else {
                continue;
            };
            if collector.anchors().is_empty() {
                continue;
            }
            let (surface_slug, monitor_name, viewport_width, viewport_height) = match role {
                WindowRole::Surface {
                    surface,
                    instance_id,
                    monitor,
                    ..
                } => {
                    if *surface == SurfaceKind::Lock {
                        let logical = logical_monitor_rect(monitor);
                        (
                            "lock",
                            monitor.name.clone(),
                            logical.width as f32,
                            logical.height as f32,
                        )
                    } else if let Some(pid) = instance_id.as_deref() {
                        let (vw, vh) = self
                            .panels_list
                            .iter()
                            .find(|p| p.spec.id == pid)
                            .map(|p| (p.spec.width.max(220) as f32, p.spec.height.max(120) as f32))
                            .unwrap_or((380.0, 390.0));
                        ("panel", pid.to_string(), vw, vh)
                    } else {
                        ("panel", monitor.name.clone(), 390.0, 320.0)
                    }
                }
                WindowRole::LockPreview {
                    is_primary,
                    monitor_name,
                } => {
                    let metrics = self.lock_preview_metrics(*is_primary, monitor_name);
                    (
                        "lock",
                        format!("preview:{monitor_name}"),
                        metrics.canvas_width,
                        metrics.canvas_height,
                    )
                }
                _ => continue,
            };
            let dto = collector.snapshot_dto(
                surface_slug,
                &monitor_name,
                viewport_width,
                viewport_height,
            );
            self.hub.update_surface_geometry(dto);
        }
    }

    fn cleanup_window_geometry(&mut self, id: window::Id, role: Option<&WindowRole>) {
        self.window_geometries.remove(&id);
        self.overlay_runtimes.remove(&id);
        self.actor_runtimes.remove(&id);
        self.last_hover_publish.remove(&id);
        match role {
            Some(WindowRole::Surface {
                surface,
                instance_id,
                monitor,
                ..
            }) => {
                if *surface == SurfaceKind::Lock {
                    self.hub.remove_surface_geometry("lock", &monitor.name);
                } else if let Some(pid) = instance_id.as_deref() {
                    self.hub.remove_surface_geometry("panel", pid);
                } else {
                    self.hub
                        .remove_surface_geometry(surface.as_str(), &monitor.name);
                }
            }
            Some(WindowRole::LockPreview { monitor_name, .. }) => {
                self.hub
                    .remove_surface_geometry("lock", &format!("preview:{monitor_name}"));
            }
            _ => {}
        }
    }

    fn sync_launch_at_startup(&mut self, previously_enabled: Option<bool>) -> Option<String> {
        let exe = match std::env::current_exe() {
            Ok(p) => p,
            Err(err) => {
                let msg = format!(
                    "Failed to resolve Veil executable path for startup registration: {err}"
                );
                warn!(%err, "failed to resolve current_exe for launch_at_startup");
                self.hub.push_log(LogEntry {
                    timestamp: Utc::now(),
                    source: "veil".into(),
                    level: LogLevel::Warn,
                    message: msg.clone(),
                });
                return Some(msg);
            }
        };

        let is_default_cfg = is_default_config_path(&self.config_path);
        match reconcile_launch_at_startup(
            self.backend.as_ref(),
            self.config.general.launch_at_startup,
            previously_enabled,
            is_default_cfg,
            &exe,
        ) {
            Ok(Some(true)) => {
                let msg = format!("Registered automatic startup on login ({})", exe.display());
                info!(exe = %exe.display(), "registered OS launch_at_startup");
                self.hub.push_log(LogEntry {
                    timestamp: Utc::now(),
                    source: "veil".into(),
                    level: LogLevel::Info,
                    message: msg,
                });
                None
            }
            Ok(Some(false)) => {
                info!("removed OS launch_at_startup entry");
                self.hub.push_log(LogEntry {
                    timestamp: Utc::now(),
                    source: "veil".into(),
                    level: LogLevel::Info,
                    message: "Removed automatic startup on login".into(),
                });
                None
            }
            Ok(None) => None,
            Err(PlatformError::Unsupported(op)) => {
                if self.config.general.launch_at_startup {
                    warn!(op, "launch_at_startup is not supported on this platform");
                }
                None
            }
            Err(err) => {
                let msg = format!("Failed to sync launch_at_startup: {err}");
                warn!(%err, "failed to reconcile launch_at_startup");
                self.hub.push_log(LogEntry {
                    timestamp: Utc::now(),
                    source: "veil".into(),
                    level: LogLevel::Warn,
                    message: msg.clone(),
                });
                Some(msg)
            }
        }
    }

    /// Light the display surface on demand (clears Screen Care software blackout veil and
    /// signals the OS to wake any hardware-sleeping monitor via `wake_display()`, never unlocking).
    fn apply_display_wake(
        &mut self,
        reset_blackout_timer: bool,
        duration_secs: Option<u64>,
        source_label: &str,
    ) {
        let now_inst = Instant::now();
        if self.locked {
            if reset_blackout_timer {
                self.last_physical_activity = now_inst;
            } else {
                let default_secs = (self.config.display.pulse_duration_secs as u64).max(60);
                let wake_secs = duration_secs.unwrap_or(default_secs).max(5);
                let target = now_inst + Duration::from_secs(wake_secs);
                self.timed_wake_until = Some(
                    self.timed_wake_until
                        .map_or(target, |existing| existing.max(target)),
                );
            }
            self.lock_blacked_out = false;
        }
        // Always signal OS display wake (harmless no-op if already lit; wakes DPMS-sleeping
        // non-OLED monitors when `keep_awake_display = false`, without unlocking or fake input).
        let _ = self.backend.wake_display();

        let msg = if self.locked {
            if reset_blackout_timer {
                format!("Display woken by {source_label} (blackout timer reset)")
            } else {
                let secs = duration_secs
                    .unwrap_or((self.config.display.pulse_duration_secs as u64).max(60));
                format!("Display woken by {source_label} ({secs}s)")
            }
        } else {
            format!("Display wake signaled by {source_label}")
        };
        info!(
            source = source_label,
            locked = self.locked,
            "applied active display wake"
        );
        self.hub.push_log(LogEntry {
            timestamp: Utc::now(),
            source: "display".into(),
            level: LogLevel::Info,
            message: msg,
        });
    }

    fn perform_shutdown(&mut self) -> Task<Message> {
        if self.locked || self.rdp_suspended_lock.is_some() {
            warn!("ignoring shutdown request while locked");
            self.feedback = "Cannot quit while locked — enter your password to unlock first".into();
            self.feedback_is_error = true;
            self.hub.push_log(LogEntry {
                timestamp: Utc::now(),
                source: "security".into(),
                level: LogLevel::Warn,
                message: "Blocked quit request while screen is locked".into(),
            });
            return Task::none();
        }

        let _ = self.backend.set_keep_awake(false, false);

        // Failsafe: if winit/wgpu DX12 teardown stalls (e.g. over RDP display drivers),
        // guarantee clean process exit after allowing PluginHost & Iced teardown to finish.
        std::thread::spawn(|| {
            std::thread::sleep(Duration::from_millis(1200));
            std::process::exit(0);
        });

        let drained: Vec<(window::Id, WindowRole)> = self.windows.drain().collect();
        let mut close_tasks = Vec::with_capacity(drained.len());
        for (id, role) in drained {
            self.cleanup_window_geometry(id, Some(&role));
            close_tasks.push(window::close(id));
        }
        Task::batch(close_tasks).chain(iced::exit())
    }
}

const DEMO_AGENT_IDS: &[&str] = &["claude-code-1", "cua-browser-1", "index-sync"];

fn find_unknown_module_ids(cfg: &VeilConfig, registered: &[ModuleSummaryDto]) -> Vec<String> {
    let known: std::collections::HashSet<&str> = registered.iter().map(|m| m.id.as_str()).collect();
    let mut unknown = Vec::new();
    let mut seen = std::collections::HashSet::new();
    let mut check = |list: &[SurfaceModuleConfig]| {
        for m in list {
            if !known.contains(m.id.as_str()) && seen.insert(m.id.clone()) {
                unknown.push(m.id.clone());
            }
        }
    };
    check(&cfg.surfaces.lock_modules);
    check(&cfg.surfaces.lock_secondary_modules);
    for mon in cfg.surfaces.lock_monitors.values() {
        check(&mon.modules);
    }
    for p in &cfg.surfaces.panels {
        check(&p.modules);
    }
    unknown
}

fn is_default_config_path(config_path: &Path) -> bool {
    let Ok(default_path) = VeilConfig::default_config_path() else {
        return false;
    };
    match (
        std::fs::canonicalize(config_path),
        std::fs::canonicalize(&default_path),
    ) {
        (Ok(a), Ok(b)) => a == b,
        _ => config_path == default_path,
    }
}

/// Reconcile the OS login auto-start registration against `config.toml`:
/// - `desired_enabled = true`: ensures the OS Run entry exists and matches the current `exe_path`.
/// - `desired_enabled = false`: removes any existing OS Run entry when transitioning `true -> false`
///   or when running with the canonical default `config.toml` (leaving it untouched for isolated
///   `--config <custom>` test runs).
///
/// Returns `Ok(Some(true))` if registered/updated, `Ok(Some(false))` if removed, or `Ok(None)`
/// if already synchronized / intentionally skipped.
fn reconcile_launch_at_startup(
    backend: &dyn PlatformBackend,
    desired_enabled: bool,
    previously_enabled: Option<bool>,
    is_default_config: bool,
    exe_path: &Path,
) -> Result<Option<bool>, PlatformError> {
    if desired_enabled {
        let expected = format_launch_at_startup_command(exe_path);
        match backend.query_launch_at_startup() {
            Ok(Some(existing)) if existing == expected => Ok(None),
            Err(PlatformError::Unsupported(op)) => Err(PlatformError::Unsupported(op)),
            _ => {
                backend.set_launch_at_startup(true, exe_path)?;
                Ok(Some(true))
            }
        }
    } else {
        let should_clean = previously_enabled == Some(true) || is_default_config;
        if !should_clean {
            return Ok(None);
        }
        match backend.query_launch_at_startup() {
            Ok(None) | Err(PlatformError::Unsupported(_)) => Ok(None),
            _ => {
                backend.set_launch_at_startup(false, exe_path)?;
                Ok(Some(false))
            }
        }
    }
}
const DEMO_WIDGET_IDS: &[&str] = &["gpu-vram", "tokens"];
const DEMO_CHANNEL_NS: &str = "agent-radar";
const DEMO_CHANNEL_KEY: &str = "demo_status";

const PREVIEW_MIN_SIZE: Size = Size::new(320.0, 240.0);
const PREVIEW_FALLBACK_SIZE: (f32, f32) = (1220.0, 760.0);

#[derive(Debug, Clone, Copy, PartialEq)]
struct LockPreviewMetrics {
    /// Target OS logical window size on screen (capped to 1440×900 while preserving aspect ratio).
    window_width: f32,
    window_height: f32,
    /// Iced layout canvas size matching the real Lock Screen on the target monitor.
    canvas_width: f32,
    canvas_height: f32,
    /// `program.scale_factor` applied to the preview window so `canvas * scale_factor == window`.
    scale_factor: f32,
}

/// Shared UI scale factor for real Lock surfaces (and used as the basis for Lock Preview).
fn lock_surface_scale_factor(monitor: &MonitorRect, doc: Option<&LayoutDocument>) -> f32 {
    if let Some(explicit) = doc.and_then(|d| d.scale) {
        return explicit.clamp(0.5, 2.5);
    }
    let logical = logical_monitor_rect(monitor);
    let logical_h = logical.height as f32;
    if logical_h >= 1200.0 {
        return (logical_h / 1080.0).clamp(1.0, 1.45);
    }
    1.0
}

fn preview_dimensions(m: &MonitorRect) -> (f32, f32) {
    let logical = logical_monitor_rect(m);
    let scale = 0.82_f32
        .min(1440.0 / logical.width.max(1) as f32)
        .min(900.0 / logical.height.max(1) as f32);
    (
        (logical.width as f32 * scale).clamp(PREVIEW_MIN_SIZE.width, 1440.0),
        (logical.height as f32 * scale).clamp(PREVIEW_MIN_SIZE.height, 900.0),
    )
}

fn find_preview_monitor<'a>(
    monitors: &'a [MonitorRect],
    is_primary: bool,
    monitor_name: &str,
) -> Option<&'a MonitorRect> {
    monitors
        .iter()
        .find(|m| (!is_primary && m.name == monitor_name) || (is_primary && m.is_primary))
        .or_else(|| {
            (!is_primary)
                .then(|| monitors.iter().find(|m| !m.is_primary))
                .flatten()
        })
}

fn lock_preview_metrics_for_monitor(
    m: &MonitorRect,
    doc: Option<&LayoutDocument>,
) -> LockPreviewMetrics {
    let logical = logical_monitor_rect(m);
    let lock_scale = lock_surface_scale_factor(m, doc);
    let canvas_width = (logical.width.max(320) as f32 / lock_scale).max(320.0);
    let canvas_height = (logical.height.max(240) as f32 / lock_scale).max(240.0);
    let (window_width, window_height) = preview_dimensions(m);
    let scale_factor = (window_width / canvas_width)
        .min(window_height / canvas_height)
        .clamp(0.15, 2.5);
    LockPreviewMetrics {
        window_width,
        window_height,
        canvas_width,
        canvas_height,
        scale_factor,
    }
}

fn lock_preview_metrics_for_monitors(
    monitors: &[MonitorRect],
    is_primary: bool,
    monitor_name: &str,
    doc: Option<&LayoutDocument>,
) -> LockPreviewMetrics {
    if let Some(m) = find_preview_monitor(monitors, is_primary, monitor_name) {
        return lock_preview_metrics_for_monitor(m, doc);
    }
    let scale_factor = doc
        .and_then(|d| d.scale)
        .map(|s| s.clamp(0.5, 2.5))
        .unwrap_or(1.0);
    LockPreviewMetrics {
        window_width: PREVIEW_FALLBACK_SIZE.0,
        window_height: PREVIEW_FALLBACK_SIZE.1,
        canvas_width: (PREVIEW_FALLBACK_SIZE.0 / scale_factor).max(320.0),
        canvas_height: (PREVIEW_FALLBACK_SIZE.1 / scale_factor).max(240.0),
        scale_factor,
    }
}

#[cfg(test)]
fn preview_dimensions_for_monitors(
    monitors: &[MonitorRect],
    is_primary: bool,
    monitor_name: &str,
) -> (f32, f32) {
    find_preview_monitor(monitors, is_primary, monitor_name)
        .map(preview_dimensions)
        .unwrap_or(PREVIEW_FALLBACK_SIZE)
}

fn monitor_geometry_changed(a: &MonitorRect, b: &MonitorRect) -> bool {
    a.x != b.x
        || a.y != b.y
        || a.width != b.width
        || a.height != b.height
        || a.is_primary != b.is_primary
        || (a.scale_factor - b.scale_factor).abs() > 0.01
}

fn monitors_topology_changed(prev: &[MonitorRect], next: &[MonitorRect]) -> bool {
    prev.len() != next.len()
        || prev
            .iter()
            .zip(next.iter())
            .any(|(a, b)| a.name != b.name || monitor_geometry_changed(a, b))
}

fn logical_monitor_rect(m: &MonitorRect) -> MonitorRect {
    let scale = m.scale_factor.max(1.0);
    MonitorRect {
        index: m.index,
        name: m.name.clone(),
        x: (m.x as f32 / scale).round() as i32,
        y: (m.y as f32 / scale).round() as i32,
        width: (m.width as f32 / scale).round().max(320.0) as u32,
        height: (m.height as f32 / scale).round().max(240.0) as u32,
        is_primary: m.is_primary,
        scale_factor: scale,
    }
}

fn overlay_platform_specific() -> window::settings::PlatformSpecific {
    #[cfg(target_os = "windows")]
    {
        window::settings::PlatformSpecific {
            skip_taskbar: true,
            ..Default::default()
        }
    }
    #[cfg(not(target_os = "windows"))]
    {
        window::settings::PlatformSpecific::default()
    }
}

fn surface_display_name(surface: SurfaceKind) -> &'static str {
    match surface {
        SurfaceKind::Lock => "Lock Screen",
        SurfaceKind::Panel => "Panel",
    }
}

fn has_demo_data(snapshot: &DashboardSnapshot) -> bool {
    snapshot
        .agents
        .iter()
        .any(|a| DEMO_AGENT_IDS.contains(&a.id.as_str()))
        || snapshot
            .widgets
            .iter()
            .any(|w| DEMO_WIDGET_IDS.contains(&w.id.as_str()))
        || snapshot
            .channels
            .get(DEMO_CHANNEL_NS)
            .is_some_and(|m| m.contains_key(DEMO_CHANNEL_KEY))
}

fn clear_demo_data(hub: &StateHub) -> usize {
    let mut removed = 0;
    for id in DEMO_AGENT_IDS {
        if hub.remove_agent(id) {
            removed += 1;
        }
    }
    for id in DEMO_WIDGET_IDS {
        if hub.remove_widget(id) {
            removed += 1;
        }
    }
    if hub.remove_channel(DEMO_CHANNEL_NS, DEMO_CHANNEL_KEY) {
        removed += 1;
    }
    removed
}

fn seed_demo_data(hub: &StateHub) {
    hub.upsert_agent(AgentReport {
        id: "claude-code-1".into(),
        title: "Claude Code · Auth Refactor".into(),
        source: Some("cli".into()),
        status: AgentStatus::Running,
        progress: Some(72.0),
        step: Some("Running integration test suite (41/57 passed)...".into()),
        tags: vec!["rust".into(), "backend".into()],
        ttl_secs: Some(300),
        owner_pid: None,
        pinned: true,
        started_at: Utc::now(),
        updated_at: Utc::now(),
    });
    hub.upsert_agent(AgentReport {
        id: "cua-browser-1".into(),
        title: "Computer-Use Agent · Staging QA".into(),
        source: Some("computer-use".into()),
        status: AgentStatus::WaitingAttention,
        progress: Some(88.0),
        step: Some("Checkout modal ready — waiting for human confirmation".into()),
        tags: vec!["gui".into(), "qa".into()],
        ttl_secs: Some(300),
        owner_pid: None,
        pinned: false,
        started_at: Utc::now(),
        updated_at: Utc::now(),
    });
    hub.upsert_agent(AgentReport {
        id: "index-sync".into(),
        title: "Vector Index Rebuild".into(),
        source: Some("worker".into()),
        status: AgentStatus::Done,
        progress: Some(100.0),
        step: Some("Indexed 14,820 chunks in 38s".into()),
        tags: vec!["rag".into()],
        ttl_secs: Some(300),
        owner_pid: None,
        pinned: false,
        started_at: Utc::now(),
        updated_at: Utc::now(),
    });
    hub.upsert_widget(WidgetItem {
        id: "gpu-vram".into(),
        label: "GPU VRAM".into(),
        value: "14.2 / 24 GB".into(),
        subtext: Some("Local LLM + CUA Vision".into()),
        progress: Some(59.2),
        tone: WidgetTone::Info,
        priority: 50,
        ttl_secs: Some(300),
        updated_at: Utc::now(),
    });
    hub.upsert_widget(WidgetItem {
        id: "tokens".into(),
        label: "SESSION TOKENS".into(),
        value: "184.2k".into(),
        subtext: Some("Est. $0.42".into()),
        progress: None,
        tone: WidgetTone::Success,
        priority: 55,
        ttl_secs: Some(300),
        updated_at: Utc::now(),
    });
    hub.publish_channel(ChannelEntry {
        namespace: "agent-radar".into(),
        key: "demo_status".into(),
        value: serde_json::json!("active"),
        ttl_secs: Some(300),
        updated_at: Utc::now(),
        persist: false,
    });
    hub.push_log(LogEntry {
        timestamp: Utc::now(),
        source: "cua-browser-1".into(),
        level: LogLevel::Warn,
        message: "Paused before clicking Submit Order; awaiting human approval".into(),
    });
}

struct HubSubData(StateHub);

impl Hash for HubSubData {
    fn hash<H: Hasher>(&self, state: &mut H) {
        "veil-hub-events-sub".hash(state);
    }
}

fn build_hub_stream(data: &HubSubData) -> impl iced::futures::Stream<Item = Message> + use<> {
    let mut rx = data.0.subscribe();
    iced::stream::channel(64, async move |mut output| {
        loop {
            match rx.recv().await {
                Ok(ev) => {
                    let _ = output.send(Message::HubEvent(ev)).await;
                }
                Err(tokio::sync::broadcast::error::RecvError::Lagged(_)) => continue,
                Err(tokio::sync::broadcast::error::RecvError::Closed) => break,
            }
        }
    })
}

struct KeySubData(Arc<Mutex<Option<mpsc::UnboundedReceiver<PhysicalKeyEvent>>>>);

impl Hash for KeySubData {
    fn hash<H: Hasher>(&self, state: &mut H) {
        "veil-physical-keys-sub".hash(state);
    }
}

fn build_key_stream(data: &KeySubData) -> impl iced::futures::Stream<Item = Message> + use<> {
    let rx_opt = data.0.lock().ok().and_then(|mut g| g.take());
    iced::stream::channel(64, async move |mut output| {
        if let Some(mut rx) = rx_opt {
            while let Some(ev) = rx.recv().await {
                let _ = output.send(Message::PhysicalKey(ev)).await;
            }
        } else {
            std::future::pending::<()>().await;
        }
    })
}

struct SessionSubData(Arc<Mutex<Option<mpsc::UnboundedReceiver<DesktopSessionKind>>>>);

impl Hash for SessionSubData {
    fn hash<H: Hasher>(&self, state: &mut H) {
        "veil-desktop-session-sub".hash(state);
    }
}

fn build_session_stream(
    data: &SessionSubData,
) -> impl iced::futures::Stream<Item = Message> + use<> {
    let rx_opt = data.0.lock().ok().and_then(|mut g| g.take());
    iced::stream::channel(32, async move |mut output| {
        if let Some(mut rx) = rx_opt {
            while let Some(kind) = rx.recv().await {
                let _ = output.send(Message::DesktopSessionChanged(kind)).await;
            }
        } else {
            std::future::pending::<()>().await;
        }
    })
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum RdpTransitionAction {
    None,
    SuspendLock,
    UnlockForRdp,
    ReengageSuspendedLock(LockMode),
}

fn decide_rdp_session_transition(
    session: DesktopSessionKind,
    locked: bool,
    lock_mode: LockMode,
    rdp_suspended_lock: Option<LockMode>,
    policy: RdpSessionPolicy,
) -> RdpTransitionAction {
    match session {
        DesktopSessionKind::RemoteDesktop => {
            if locked && lock_mode == LockMode::Ghost {
                match policy {
                    RdpSessionPolicy::Suspend => RdpTransitionAction::SuspendLock,
                    RdpSessionPolicy::Unlock => RdpTransitionAction::UnlockForRdp,
                    RdpSessionPolicy::KeepLocked => RdpTransitionAction::None,
                }
            } else {
                RdpTransitionAction::None
            }
        }
        DesktopSessionKind::Disconnected => RdpTransitionAction::None,
        DesktopSessionKind::Console => {
            if !locked && let Some(mode) = rdp_suspended_lock {
                RdpTransitionAction::ReengageSuspendedLock(mode)
            } else {
                RdpTransitionAction::None
            }
        }
    }
}

fn remote_unlock_input_id() -> iced::widget::Id {
    iced::widget::Id::new("remote-unlock-password")
}

/// Pure, deterministic Screen Care blackout evaluator (100% software `#000000` veil — never alters OS display sleep).
fn should_lock_screen_blackout(
    display: &veil_core::DisplayConfig,
    physical_idle_secs: u64,
    attention_wake_active: bool,
) -> bool {
    if display.screen_care_mode != ScreenCareMode::SoftBlackout {
        return false;
    }
    if attention_wake_active {
        return false;
    }
    let blackout_after_secs = (display.blackout_after_mins.max(1) as u64).saturating_mul(60);
    if physical_idle_secs < blackout_after_secs {
        return false;
    }
    if display.pulse_interval_mins > 0 {
        let elapsed = physical_idle_secs - blackout_after_secs;
        let interval_secs = (display.pulse_interval_mins as u64).saturating_mul(60);
        let dur_secs = (display.pulse_duration_secs.clamp(5, 300)) as u64;
        let cycle = interval_secs.saturating_add(dur_secs).max(1);
        let pos = elapsed % cycle;
        if pos >= interval_secs {
            return false;
        }
    }
    true
}

/// Subtle 16-step OLED pixel-shift padding (constant total `24px` X / `16px` Y so inner layout never reflows).
fn oled_pixel_shift_padding(minute_step: u64) -> Padding {
    const OFFSETS: [(f32, f32); 16] = [
        (0.0, 0.0),
        (5.0, -3.0),
        (9.0, -6.0),
        (12.0, -3.0),
        (10.0, 2.0),
        (6.0, 6.0),
        (2.0, 8.0),
        (-3.0, 6.0),
        (-8.0, 4.0),
        (-12.0, 1.0),
        (-10.0, -4.0),
        (-6.0, -7.0),
        (-1.0, -8.0),
        (4.0, -6.0),
        (8.0, 0.0),
        (3.0, 4.0),
    ];
    let (dx, dy) = OFFSETS[(minute_step as usize) % OFFSETS.len()];
    Padding {
        top: 8.0 + dy,
        right: 12.0 - dx,
        bottom: 8.0 - dy,
        left: 12.0 + dx,
    }
}

/// Select only physical monitors for Lock surfaces when a Ghost Virtual Main Display is active.
/// Never falls back to covering the virtual display — even when all physical monitors are powered
/// off or disconnected (headless Mac mini) — so Remote Desktop sessions remain unobstructed.
fn select_physical_lock_monitors(
    all: Vec<MonitorRect>,
    ghost_virtual_monitors: &[String],
    ghost_primary_physical: Option<&str>,
) -> Vec<MonitorRect> {
    if ghost_virtual_monitors.is_empty() {
        return all;
    }
    let mut physical: Vec<MonitorRect> = all
        .into_iter()
        .filter(|m| !ghost_virtual_monitors.contains(&m.name))
        .collect();
    if physical.is_empty() {
        return physical;
    }
    let primary_name = ghost_primary_physical
        .filter(|n| physical.iter().any(|m| m.name == *n))
        .map(str::to_string)
        .unwrap_or_else(|| physical[0].name.clone());
    for m in &mut physical {
        m.is_primary = m.name == primary_name;
    }
    physical.sort_by_key(|m| (!m.is_primary, m.index));
    physical
}

/// Filter out active or asynchronously tearing-down Ghost virtual displays while preserving
/// the physical primary monitor assignment for `veil status` and Control Center (#23).
fn filter_effective_monitors(
    all: Vec<MonitorRect>,
    excluded_virtual: &[String],
    primary_hint: Option<&str>,
) -> Vec<MonitorRect> {
    if excluded_virtual.is_empty() {
        return all;
    }
    let mut physical: Vec<MonitorRect> = all
        .iter()
        .filter(|m| !excluded_virtual.contains(&m.name))
        .cloned()
        .collect();
    if physical.is_empty() {
        return all;
    }
    let primary_name = primary_hint
        .filter(|n| physical.iter().any(|m| m.name == *n))
        .map(str::to_string)
        .unwrap_or_else(|| physical[0].name.clone());
    for m in &mut physical {
        m.is_primary = m.name == primary_name;
    }
    physical.sort_by_key(|m| (!m.is_primary, m.index));
    physical
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum IdleAutoLockDecision {
    EngageVeilLock,
    FallbackOsLock,
}

/// Decide what idle auto-lock should do when the idle threshold is reached (#21).
/// When OS security permissions are missing (e.g. macOS TCC cdhash invalidation after upgrade),
/// never leave the machine unlocked & awake: fall back to native OS lock.
fn decide_idle_auto_lock(
    supports_security_lock: bool,
    permissions_granted: bool,
) -> IdleAutoLockDecision {
    if supports_security_lock && !permissions_granted {
        IdleAutoLockDecision::FallbackOsLock
    } else {
        IdleAutoLockDecision::EngageVeilLock
    }
}

/// Validate a GUI password setup or change request:
/// - If a password hash already exists, the current password must be provided and verified.
/// - The new password must be non-empty and match the confirmation input.
fn validate_password_update(
    existing_hash: Option<&str>,
    current: &str,
    new_pass: &str,
    confirm: &str,
) -> Result<(), &'static str> {
    if let Some(hash) = existing_hash {
        if current.is_empty() {
            return Err("Current password is required to change your lock password");
        }
        if !verify_password(current, hash) {
            return Err("Current password is incorrect");
        }
    }
    if new_pass.is_empty() {
        return Err("New password cannot be empty");
    }
    if new_pass != confirm {
        return Err("New passwords do not match");
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn screen_care_soft_blackout_pulse_and_attention_wake_behave_deterministically() {
        let mut cfg = veil_core::DisplayConfig::default();
        assert!(!should_lock_screen_blackout(&cfg, 9999, false));

        cfg.screen_care_mode = ScreenCareMode::SoftBlackout;
        cfg.blackout_after_mins = 5; // 300s
        cfg.pulse_interval_mins = 0;
        assert!(!should_lock_screen_blackout(&cfg, 299, false));
        assert!(should_lock_screen_blackout(&cfg, 300, false));
        // Attention auto-wake temporarily illuminates the screen.
        assert!(!should_lock_screen_blackout(&cfg, 900, true));

        // Periodic pulse: black for 10m (600s), lit for 20s, then black again.
        cfg.pulse_interval_mins = 10;
        cfg.pulse_duration_secs = 20;
        assert!(should_lock_screen_blackout(&cfg, 300, false)); // t=0 in blackout
        assert!(should_lock_screen_blackout(&cfg, 899, false)); // t=599s still black
        assert!(!should_lock_screen_blackout(&cfg, 900, false)); // t=600s pulse wakes!
        assert!(!should_lock_screen_blackout(&cfg, 919, false)); // t=619s still lit
        assert!(should_lock_screen_blackout(&cfg, 920, false)); // t=620s back to pure black
    }

    #[test]
    fn oled_pixel_shift_keeps_constant_outer_padding_budget() {
        for step in 0..32 {
            let p = oled_pixel_shift_padding(step);
            assert!((p.left + p.right - 24.0).abs() < f32::EPSILON);
            assert!((p.top + p.bottom - 16.0).abs() < f32::EPSILON);
            assert!(p.left >= 0.0 && p.right >= 0.0 && p.top >= 0.0 && p.bottom >= 0.0);
        }
    }

    #[test]
    fn hidpi_monitors_convert_to_logical_bounds_so_hud_and_desktop_stay_onscreen() {
        // 2560x1440 @ 150% DPI -> logical 1707x960
        let mon_150 = MonitorRect {
            index: 0,
            name: "DISPLAY1".into(),
            x: 0,
            y: 0,
            width: 2560,
            height: 1440,
            is_primary: true,
            scale_factor: 1.5,
        };
        let log_150 = logical_monitor_rect(&mon_150);
        assert_eq!(log_150.width, 1707);
        assert_eq!(log_150.height, 960);

        // TopRight HUD (380px wide, 24px margin) -> logical x = 1303 -> physical 1955 + 570 = 2525 <= 2560!
        let raw_x = log_150.width as i32 - 380 - 24;
        let (px, py, cw, ch) =
            clamp_bounds_to_monitors(raw_x, 24, 380, 390, std::slice::from_ref(&log_150));
        assert_eq!((px, py, cw, ch), (1303, 24, 380, 390));
        assert!(((px + cw as i32) as f32 * 1.5) <= 2560.0);

        // 3840x2160 @ 200% DPI -> logical 1920x1080
        let mon_200 = MonitorRect {
            index: 0,
            name: "DISPLAY1".into(),
            x: 0,
            y: 0,
            width: 3840,
            height: 2160,
            is_primary: true,
            scale_factor: 2.0,
        };
        let log_200 = logical_monitor_rect(&mon_200);
        assert_eq!(log_200.width, 1920);
        assert_eq!(log_200.height, 1080);

        // Even a stale off-screen coordinate gets clamped back inside the visible logical monitor.
        let (cx, _, _, _) = clamp_bounds_to_monitors(3436, 24, 380, 390, &[log_200]);
        assert!(((cx + 380) as f32 * 2.0) <= 3840.0);
    }

    #[test]
    fn lock_preview_preserves_portrait_monitor_aspect_ratio_and_capture_caps() {
        let portrait = preview_dimensions(&MonitorRect {
            index: 1,
            name: "DISPLAY2".into(),
            x: -1440,
            y: -480,
            width: 1440,
            height: 2560,
            is_primary: false,
            scale_factor: 1.0,
        });
        assert_eq!(portrait, (506.25, 900.0));
        assert!(portrait.1 > portrait.0);
        assert!((portrait.0 / portrait.1 - 1440.0 / 2560.0).abs() < 0.0001);

        let landscape = preview_dimensions(&MonitorRect {
            index: 0,
            name: "DISPLAY1".into(),
            x: 0,
            y: 0,
            width: 1440,
            height: 900,
            is_primary: true,
            scale_factor: 1.0,
        });
        assert_eq!(landscape, (1180.8, 738.0));
        assert!((landscape.0 / landscape.1 - 1.6).abs() < 0.0001);

        let ultrawide = preview_dimensions(&MonitorRect {
            index: 2,
            name: "DISPLAY3".into(),
            x: 0,
            y: 0,
            width: 5120,
            height: 2160,
            is_primary: false,
            scale_factor: 1.0,
        });
        assert!(ultrawide.0 <= 1440.0 && ultrawide.1 <= 900.0);
        assert!((ultrawide.0 / ultrawide.1 - 5120.0 / 2160.0).abs() < 0.0001);

        // Portrait preview width stays well above PREVIEW_MIN_SIZE so window min_size never stretches it.
        assert!(portrait.0 >= PREVIEW_MIN_SIZE.width && portrait.1 >= PREVIEW_MIN_SIZE.height);

        // Lookup by explicit name, primary flag, and generic "SECONDARY" fallback all pick the right aspect ratio.
        let monitors = vec![
            MonitorRect {
                index: 0,
                name: "DISPLAY1".into(),
                x: 0,
                y: 0,
                width: 2880,
                height: 1800,
                is_primary: true,
                scale_factor: 2.0,
            },
            MonitorRect {
                index: 1,
                name: "DISPLAY2".into(),
                x: -1440,
                y: -480,
                width: 1440,
                height: 2560,
                is_primary: false,
                scale_factor: 1.0,
            },
        ];
        assert_eq!(
            preview_dimensions_for_monitors(&monitors, true, "DISPLAY1"),
            (1180.8, 738.0)
        );
        assert_eq!(
            preview_dimensions_for_monitors(&monitors, false, "DISPLAY2"),
            (506.25, 900.0)
        );
        assert_eq!(
            preview_dimensions_for_monitors(&monitors, false, "SECONDARY"),
            (506.25, 900.0)
        );
        assert_eq!(
            preview_dimensions_for_monitors(&monitors[..1], false, "SECONDARY"),
            PREVIEW_FALLBACK_SIZE
        );
    }

    #[test]
    fn lock_preview_matches_real_lock_canvas_for_pinned_and_auto_scaled_layouts() {
        let qhd = MonitorRect {
            index: 0,
            name: "DISPLAY1".into(),
            x: 0,
            y: 0,
            width: 5120,
            height: 2880,
            is_primary: true,
            scale_factor: 2.0, // 2560x1440 logical (e.g. macOS Retina / 1440p)
        };
        let mut pinned_doc: LayoutDocument = toml::from_str(
            r#"
            background = "bg_primary"
            scale = 1.0
            [root]
            type = "column"
            children = []
            "#,
        )
        .expect("parse pinned layout doc");

        // Issue #26 repro: 2560x1440 monitor with scale = 1.0 must lay out into a 2560x1440
        // canvas downscaled cleanly into a 1440x810 preview window (zero clipping).
        let m_pinned = lock_preview_metrics_for_monitor(&qhd, Some(&pinned_doc));
        assert!((m_pinned.canvas_width - 2560.0).abs() < 0.01);
        assert!((m_pinned.canvas_height - 1440.0).abs() < 0.01);
        assert!((m_pinned.window_width - 1440.0).abs() < 0.01);
        assert!((m_pinned.window_height - 810.0).abs() < 0.01);
        assert!((m_pinned.scale_factor - 0.5625).abs() < 0.0001);
        assert!((m_pinned.canvas_width * m_pinned.scale_factor - 1440.0).abs() < 0.01);
        assert!((m_pinned.canvas_height * m_pinned.scale_factor - 810.0).abs() < 0.01);

        // Changing pinned scale (0.5625 or 0.5) must NOT shrink the OS preview window;
        // it must keep the 1440x810 window and scale the layout canvas identically to real Lock.
        pinned_doc.scale = Some(0.5);
        let m_half = lock_preview_metrics_for_monitor(&qhd, Some(&pinned_doc));
        assert!((m_half.canvas_width - 5120.0).abs() < 0.01);
        assert!((m_half.canvas_height - 2880.0).abs() < 0.01);
        assert!((m_half.canvas_width * m_half.scale_factor - 1440.0).abs() < 0.01);
        assert!((m_half.canvas_height * m_half.scale_factor - 810.0).abs() < 0.01);

        // Auto-scaled layout (scale = None, e.g. builtin:lock-default) on 2560x1440 uses
        // lock_scale = 1440/1080 = 1.3333 -> 1920x1080 canvas downscaled into 1440x810 (0.75x).
        let m_auto = lock_preview_metrics_for_monitor(&qhd, None);
        assert!((m_auto.canvas_width - 1920.0).abs() < 0.1);
        assert!((m_auto.canvas_height - 1080.0).abs() < 0.1);
        assert!((m_auto.scale_factor - 0.75).abs() < 0.001);
        assert!((m_auto.canvas_width * m_auto.scale_factor - 1440.0).abs() < 0.1);
        assert!((m_auto.canvas_height * m_auto.scale_factor - 810.0).abs() < 0.1);

        // Portrait 1440x2560 display with pinned scale = 1.0 preserves portrait 506.25x900
        // window while rendering into the true 1440x2560 canvas (not narrow 506px!).
        let portrait = MonitorRect {
            index: 1,
            name: "DISPLAY2".into(),
            x: 0,
            y: 0,
            width: 1440,
            height: 2560,
            is_primary: false,
            scale_factor: 1.0,
        };
        pinned_doc.scale = Some(1.0);
        let m_portrait = lock_preview_metrics_for_monitor(&portrait, Some(&pinned_doc));
        assert!((m_portrait.canvas_width - 1440.0).abs() < 0.01);
        assert!((m_portrait.canvas_height - 2560.0).abs() < 0.01);
        assert!((m_portrait.canvas_width * m_portrait.scale_factor - 506.25).abs() < 0.01);
        assert!((m_portrait.canvas_height * m_portrait.scale_factor - 900.0).abs() < 0.01);

        // 4K 3840x2160 @ 100% DPI with scale = 1.0 must not clamp scale_factor at 0.5.
        let uhd = MonitorRect {
            index: 0,
            name: "DISPLAY4K".into(),
            x: 0,
            y: 0,
            width: 3840,
            height: 2160,
            is_primary: true,
            scale_factor: 1.0,
        };
        let m_4k = lock_preview_metrics_for_monitor(&uhd, Some(&pinned_doc));
        assert!((m_4k.scale_factor - 0.375).abs() < 0.0001);
        assert!((m_4k.canvas_width * m_4k.scale_factor - 1440.0).abs() < 0.01);
        assert!((m_4k.canvas_height * m_4k.scale_factor - 810.0).abs() < 0.01);
    }

    #[test]
    fn rdp_session_state_machine_yields_ghost_preserves_strict_and_reengages_on_console() {
        // Default Suspend policy: Ghost lock yields on RDP, stays yielded when Disconnected,
        // and immediately re-engages upon returning to physical Console.
        assert_eq!(
            decide_rdp_session_transition(
                DesktopSessionKind::RemoteDesktop,
                true,
                LockMode::Ghost,
                None,
                RdpSessionPolicy::Suspend,
            ),
            RdpTransitionAction::SuspendLock
        );
        assert_eq!(
            decide_rdp_session_transition(
                DesktopSessionKind::Disconnected,
                false,
                LockMode::Ghost,
                Some(LockMode::Ghost),
                RdpSessionPolicy::Suspend,
            ),
            RdpTransitionAction::None
        );
        assert_eq!(
            decide_rdp_session_transition(
                DesktopSessionKind::Console,
                false,
                LockMode::Ghost,
                Some(LockMode::Ghost),
                RdpSessionPolicy::Suspend,
            ),
            RdpTransitionAction::ReengageSuspendedLock(LockMode::Ghost)
        );

        // Unlock policy: authenticated RDP unlocks cleanly; console return stays unlocked.
        assert_eq!(
            decide_rdp_session_transition(
                DesktopSessionKind::RemoteDesktop,
                true,
                LockMode::Ghost,
                None,
                RdpSessionPolicy::Unlock,
            ),
            RdpTransitionAction::UnlockForRdp
        );
        assert_eq!(
            decide_rdp_session_transition(
                DesktopSessionKind::Console,
                false,
                LockMode::Ghost,
                None,
                RdpSessionPolicy::Unlock,
            ),
            RdpTransitionAction::None
        );

        // KeepLocked policy: never yields Ghost lock.
        assert_eq!(
            decide_rdp_session_transition(
                DesktopSessionKind::RemoteDesktop,
                true,
                LockMode::Ghost,
                None,
                RdpSessionPolicy::KeepLocked,
            ),
            RdpTransitionAction::None
        );

        // Strict mode NEVER yields to RDP under ANY policy.
        for policy in [
            RdpSessionPolicy::Suspend,
            RdpSessionPolicy::Unlock,
            RdpSessionPolicy::KeepLocked,
        ] {
            assert_eq!(
                decide_rdp_session_transition(
                    DesktopSessionKind::RemoteDesktop,
                    true,
                    LockMode::Strict,
                    None,
                    policy,
                ),
                RdpTransitionAction::None
            );
        }

        // Same-name display switching from Host A landscape (2560x1440) to Host B portrait RDP
        // (1080x1920) MUST be detected as a geometry/topology change so Lock & Panel windows adapt.
        let host_a_landscape = MonitorRect {
            index: 0,
            name: r"\\.\DISPLAY1".into(),
            x: 0,
            y: 0,
            width: 2560,
            height: 1440,
            is_primary: true,
            scale_factor: 1.0,
        };
        let host_b_portrait_rdp = MonitorRect {
            width: 1080,
            height: 1920,
            ..host_a_landscape.clone()
        };
        assert!(monitor_geometry_changed(
            &host_a_landscape,
            &host_b_portrait_rdp
        ));
        assert!(monitors_topology_changed(
            std::slice::from_ref(&host_a_landscape),
            std::slice::from_ref(&host_b_portrait_rdp),
        ));
        assert!(!monitors_topology_changed(
            std::slice::from_ref(&host_b_portrait_rdp),
            std::slice::from_ref(&host_b_portrait_rdp),
        ));
    }

    struct MockAutostartBackend {
        entry: Mutex<Option<String>>,
        writes: Mutex<Vec<bool>>,
        fail_writes: bool,
    }

    impl MockAutostartBackend {
        fn new(initial: Option<&str>) -> Self {
            Self {
                entry: Mutex::new(initial.map(str::to_string)),
                writes: Mutex::new(Vec::new()),
                fail_writes: false,
            }
        }
    }

    impl PlatformBackend for MockAutostartBackend {
        fn capabilities(&self) -> veil_protocol::PlatformCapabilitiesDto {
            veil_protocol::PlatformCapabilitiesDto::default()
        }

        fn list_monitors(&self) -> Vec<MonitorRect> {
            Vec::new()
        }

        fn set_keep_awake(&self, _system: bool, _display: bool) -> Result<(), PlatformError> {
            Ok(())
        }

        fn configure_surface_window(
            &self,
            _handle: raw_window_handle::RawWindowHandle,
            _policy: SurfaceWindowPolicy,
        ) -> Result<(), PlatformError> {
            Ok(())
        }

        fn reassert_panel_z_order(
            &self,
            _handle: raw_window_handle::RawWindowHandle,
            _z_order: PanelZOrder,
        ) -> Result<(), PlatformError> {
            Ok(())
        }

        fn start_input_gate(
            &self,
            _mode: LockMode,
            _tx: mpsc::UnboundedSender<PhysicalKeyEvent>,
        ) -> Result<Box<dyn InputGateGuard>, PlatformError> {
            Err(PlatformError::Unsupported("mock"))
        }

        fn is_secure_desktop_active(&self) -> bool {
            false
        }

        fn idle_duration_secs(&self) -> u64 {
            0
        }

        fn trigger_system_hard_lock(&self) -> Result<(), PlatformError> {
            Ok(())
        }

        fn capture_screen_pixel(&self, _x: i32, _y: i32) -> Result<(u8, u8, u8), PlatformError> {
            Ok((0, 0, 0))
        }

        fn set_launch_at_startup(
            &self,
            enabled: bool,
            exe_path: &Path,
        ) -> Result<(), PlatformError> {
            self.writes.lock().unwrap().push(enabled);
            if self.fail_writes {
                return Err(PlatformError::OsError {
                    api: "RegSetValueExW",
                    code: 5,
                });
            }
            let mut slot = self.entry.lock().unwrap();
            *slot = if enabled {
                Some(format_launch_at_startup_command(exe_path))
            } else {
                None
            };
            Ok(())
        }

        fn query_launch_at_startup(&self) -> Result<Option<String>, PlatformError> {
            Ok(self.entry.lock().unwrap().clone())
        }
    }

    #[test]
    fn reconcile_launch_at_startup_handles_boot_reload_idempotence_and_errors() {
        let exe = Path::new(r"C:\Users\alice\AppData\Local\Veil\veil.exe");
        let expected = format_launch_at_startup_command(exe);

        // 1. Daemon startup with launch_at_startup = true registers the Run entry.
        let mock = MockAutostartBackend::new(None);
        assert_eq!(
            reconcile_launch_at_startup(&mock, true, None, true, exe).unwrap(),
            Some(true)
        );
        assert_eq!(
            mock.query_launch_at_startup().unwrap().as_deref(),
            Some(expected.as_str())
        );

        // 2. Subsequent reload with unchanged exe & launch_at_startup = true is a 0-write no-op.
        assert_eq!(
            reconcile_launch_at_startup(&mock, true, Some(true), true, exe).unwrap(),
            None
        );
        assert_eq!(mock.writes.lock().unwrap().len(), 1);

        // 3. If user moves veil.exe (or manually wrote a different Run command), reload updates it.
        let moved_exe = Path::new(r"D:\Tools\Veil\veil.exe");
        assert_eq!(
            reconcile_launch_at_startup(&mock, true, Some(true), true, moved_exe).unwrap(),
            Some(true)
        );
        assert_eq!(
            mock.query_launch_at_startup().unwrap().as_deref(),
            Some(r#""D:\Tools\Veil\veil.exe" daemon --minimized"#)
        );

        // 4. Reload transition true -> false removes the Run entry.
        assert_eq!(
            reconcile_launch_at_startup(&mock, false, Some(true), true, moved_exe).unwrap(),
            Some(false)
        );
        assert_eq!(mock.query_launch_at_startup().unwrap(), None);

        // 5. Reload transition false -> true registers again.
        assert_eq!(
            reconcile_launch_at_startup(&mock, true, Some(false), true, exe).unwrap(),
            Some(true)
        );
        assert_eq!(
            mock.query_launch_at_startup().unwrap().as_deref(),
            Some(expected.as_str())
        );

        // 6. Isolated `--config <custom>` startup with launch_at_startup = false does NOT clobber
        // the user's real Run entry.
        assert_eq!(
            reconcile_launch_at_startup(&mock, false, None, false, exe).unwrap(),
            None
        );
        assert_eq!(
            mock.query_launch_at_startup().unwrap().as_deref(),
            Some(expected.as_str())
        );

        // 7. Default-config startup with launch_at_startup = false cleans up stale Run entry.
        assert_eq!(
            reconcile_launch_at_startup(&mock, false, None, true, exe).unwrap(),
            Some(false)
        );
        assert_eq!(mock.query_launch_at_startup().unwrap(), None);

        // 8. OS write error propagates instead of being silently swallowed.
        let mut failing = MockAutostartBackend::new(None);
        failing.fail_writes = true;
        assert!(reconcile_launch_at_startup(&failing, true, None, true, exe).is_err());
    }

    #[test]
    fn find_unknown_module_ids_flags_typos_across_all_surfaces() {
        let mut cfg = VeilConfig::default();
        cfg.surfaces
            .lock_modules
            .push(SurfaceModuleConfig::new("cyber-stage:typo"));
        let mut m2 = SurfaceModuleConfig::new("unknown:card");
        m2.enabled = false;
        cfg.surfaces.panels[0].modules.push(m2);
        // Duplicate typo should only be reported once.
        cfg.surfaces.panels[0]
            .modules
            .push(SurfaceModuleConfig::new("cyber-stage:typo"));

        let registered: Vec<ModuleSummaryDto> = veil_core::builtin_modules()
            .into_iter()
            .map(|m| ModuleSummaryDto {
                id: m.id,
                name: m.name,
                description: m.description,
                provider: m.provider,
            })
            .collect();

        let unknown = find_unknown_module_ids(&cfg, &registered);
        assert_eq!(unknown, vec!["cyber-stage:typo", "unknown:card"]);
    }

    #[test]
    fn select_physical_lock_monitors_never_covers_ghost_virtual_display_when_headless() {
        let virtual_mon = MonitorRect {
            index: 0,
            name: "DISPLAY-205".into(),
            x: 0,
            y: 0,
            width: 2560,
            height: 1440,
            is_primary: true,
            scale_factor: 1.0,
        };
        let phys_mon = MonitorRect {
            index: 1,
            name: "DISPLAY-1".into(),
            x: 2560,
            y: 0,
            width: 2560,
            height: 1440,
            is_primary: false,
            scale_factor: 1.0,
        };
        let ghost_virtual = vec!["DISPLAY-205".to_string()];

        // 1. Headless (physical monitor powered off): must return empty, NEVER cover virtual display.
        let headless = select_physical_lock_monitors(
            vec![virtual_mon.clone()],
            &ghost_virtual,
            Some("DISPLAY-1"),
        );
        assert!(headless.is_empty());

        // 2. Physical monitor present/reconnected: covers only physical monitor with primary role.
        let attached = select_physical_lock_monitors(
            vec![virtual_mon, phys_mon],
            &ghost_virtual,
            Some("DISPLAY-1"),
        );
        assert_eq!(attached.len(), 1);
        assert_eq!(attached[0].name, "DISPLAY-1");
        assert!(attached[0].is_primary);
    }

    #[test]
    fn validate_password_update_requires_current_password_when_already_configured() {
        // First-time setup (no existing hash): no current password needed.
        assert!(validate_password_update(None, "", "", "").is_err());
        assert!(validate_password_update(None, "", "secret1", "secret2").is_err());
        assert!(validate_password_update(None, "", "secret1", "secret1").is_ok());

        // Existing password configured: must supply valid current password first.
        let existing = hash_password("old-pass").expect("hash");
        assert!(validate_password_update(Some(&existing), "", "new-pass", "new-pass").is_err());
        assert!(
            validate_password_update(Some(&existing), "wrong-pass", "new-pass", "new-pass")
                .is_err()
        );
        assert!(
            validate_password_update(Some(&existing), "old-pass", "new-pass", "mismatch").is_err()
        );
        assert!(validate_password_update(Some(&existing), "old-pass", "", "").is_err());
        assert!(
            validate_password_update(Some(&existing), "old-pass", "new-pass", "new-pass").is_ok()
        );
    }

    #[test]
    fn effective_monitors_filters_tearing_down_virtual_display_and_preserves_primary() {
        let virtual_mon = MonitorRect {
            index: 0,
            name: "DISPLAY-67".into(),
            x: 0,
            y: 0,
            width: 2560,
            height: 1440,
            is_primary: true,
            scale_factor: 1.0,
        };
        let phys_mon = MonitorRect {
            index: 1,
            name: "DISPLAY-1".into(),
            x: 2560,
            y: 0,
            width: 2560,
            height: 1440,
            is_primary: false,
            scale_factor: 1.0,
        };

        // Immediately after unlock while macOS asynchronously tears down DISPLAY-67:
        // DISPLAY-67 must NOT appear as role=primary and DISPLAY-1 must stay primary (#23).
        let post_unlock = filter_effective_monitors(
            vec![virtual_mon, phys_mon.clone()],
            &["DISPLAY-67".to_string()],
            Some("DISPLAY-1"),
        );
        assert_eq!(post_unlock.len(), 1);
        assert_eq!(post_unlock[0].name, "DISPLAY-1");
        assert!(post_unlock[0].is_primary);

        // Once macOS finishes removing DISPLAY-67 and tearing_down list is cleared:
        let settled = filter_effective_monitors(vec![phys_mon], &[], None);
        assert_eq!(settled.len(), 1);
        assert_eq!(settled[0].name, "DISPLAY-1");
    }

    #[test]
    fn idle_auto_lock_falls_back_to_os_lock_when_permissions_missing() {
        assert_eq!(
            decide_idle_auto_lock(true, true),
            IdleAutoLockDecision::EngageVeilLock
        );
        assert_eq!(
            decide_idle_auto_lock(false, false),
            IdleAutoLockDecision::EngageVeilLock
        );
        assert_eq!(
            decide_idle_auto_lock(true, false),
            IdleAutoLockDecision::FallbackOsLock
        );
    }
}
