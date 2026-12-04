//! Iced 0.14 headless daemon managing all 3 Veil surfaces (`Lock`, `Hud`, `Desktop`),
//! declarative `LayoutDocument` rendering, physical input interception, and Watchdog arming.

use crate::tray::spawn_tray_and_hotkey;
use crate::view::{ViewContext, render_surface};
use crate::watcher::spawn_config_watcher;
use chrono::Local;
use iced::futures::SinkExt;
use iced::window;
use iced::{Element, Point, Size, Subscription, Task, Theme};
use std::collections::HashMap;
use std::hash::{Hash, Hasher};
use std::path::PathBuf;
use std::sync::{Arc, Mutex};
use std::time::Duration;
use tokio::sync::mpsc;
use tracing::{error, info, warn};
use veil_core::{
    AuthGate, HubEvent, HudAnchor, StateHub, UnlockVerdict, VeilConfig, VeilTheme,
};
use veil_platform::{
    InputGateGuard, MonitorRect, PhysicalKeyEvent, PlatformBackend, SurfaceWindowPolicy,
};
use veil_protocol::{
    ActiveLayoutsDto, DashboardSnapshot, LayoutDocument, LockMode, LogEntry, LogLevel, SurfaceKind,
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
}

struct WindowMeta {
    surface: SurfaceKind,
    monitor: MonitorRect,
    policy: SurfaceWindowPolicy,
}

#[derive(Debug, Clone)]
enum Message {
    HubEvent(HubEvent),
    PhysicalKey(PhysicalKeyEvent),
    Tick,
    WindowOpened(window::Id),
    WindowConfigured(window::Id),
    WindowClosed(window::Id),
    Noop,
}

struct VeilDaemon {
    config_path: PathBuf,
    theme_path: PathBuf,
    config: VeilConfig,
    theme: VeilTheme,
    hub: StateHub,
    backend: Arc<dyn PlatformBackend>,
    snapshot: DashboardSnapshot,
    cached_layouts: HashMap<(SurfaceKind, bool), LayoutDocument>,
    now: chrono::DateTime<Local>,

    locked: bool,
    lock_mode: LockMode,
    hud_enabled: bool,
    desktop_enabled: bool,
    windows: HashMap<window::Id, WindowMeta>,
    auth_gate: AuthGate,
    password_buf: String,
    feedback: String,
    feedback_is_error: bool,
    secure_desktop_seen: bool,

    watchdog: Option<ArmedWatchdog>,
    input_gate: Option<Box<dyn InputGateGuard>>,
    key_rx: Arc<Mutex<Option<mpsc::UnboundedReceiver<PhysicalKeyEvent>>>>,
    key_tx: mpsc::UnboundedSender<PhysicalKeyEvent>,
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
        runtime.config.general.lock_hotkey.clone(),
        runtime.config.general.default_lock_mode,
    );
    spawn_config_watcher(config_dir, runtime.hub.clone());

    let _ = runtime.backend.set_keep_awake(
        runtime.config.general.keep_awake_always,
        runtime.config.general.keep_awake_display,
    );

    let init_slot = Arc::new(Mutex::new(Some(runtime)));

    iced::daemon(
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
    .subscription(VeilDaemon::subscription)
    .run()
}

impl VeilDaemon {
    fn boot(rt: DaemonRuntime) -> (Self, Task<Message>) {
        let theme = VeilTheme::resolve(&rt.config.display.theme, Some(&rt.theme_path));
        let (key_tx, key_rx) = mpsc::unbounded_channel();

        // Sync initial surface settings & active layout bindings into StateHub.
        rt.hub.apply_surface_config(
            rt.config.surfaces.hud_enabled,
            rt.config.surfaces.desktop_enabled,
            ActiveLayoutsDto {
                lock_primary: rt.config.surfaces.lock_primary_layout.clone(),
                lock_secondary: rt.config.surfaces.lock_secondary_layout.clone(),
                hud: rt.config.surfaces.hud_layout.clone(),
                desktop: rt.config.surfaces.desktop_layout.clone(),
            },
        );

        let snapshot = rt.hub.snapshot();
        let auth_gate = AuthGate::new(
            rt.config.security.failed_attempt_cooldown_ms,
            rt.config.security.max_failed_attempts_before_hard_lock,
        );
        let hud_enabled = rt.config.surfaces.hud_enabled;
        let desktop_enabled = rt.config.surfaces.desktop_enabled;

        let mut app = Self {
            config_path: rt.config_path,
            theme_path: rt.theme_path,
            config: rt.config,
            theme,
            hub: rt.hub,
            backend: rt.backend,
            snapshot,
            cached_layouts: HashMap::new(),
            now: Local::now(),
            locked: false,
            lock_mode: LockMode::Ghost,
            hud_enabled,
            desktop_enabled,
            windows: HashMap::new(),
            auth_gate,
            password_buf: String::new(),
            feedback: "Ready".into(),
            feedback_is_error: false,
            secure_desktop_seen: false,
            watchdog: None,
            input_gate: None,
            key_rx: Arc::new(Mutex::new(Some(key_rx))),
            key_tx,
        };

        app.refresh_cached_layouts();

        let task = if rt.lock_immediately {
            let mode = rt
                .initial_lock_mode
                .unwrap_or(app.config.general.default_lock_mode);
            app.enter_lock(mode)
        } else {
            app.sync_unlocked_surfaces()
        };

        (app, task)
    }

    fn refresh_cached_layouts(&mut self) {
        self.cached_layouts.insert(
            (SurfaceKind::Lock, true),
            self.hub.resolve_layout(SurfaceKind::Lock, true),
        );
        self.cached_layouts.insert(
            (SurfaceKind::Lock, false),
            self.hub.resolve_layout(SurfaceKind::Lock, false),
        );
        self.cached_layouts.insert(
            (SurfaceKind::Hud, true),
            self.hub.resolve_layout(SurfaceKind::Hud, true),
        );
        self.cached_layouts.insert(
            (SurfaceKind::Desktop, true),
            self.hub.resolve_layout(SurfaceKind::Desktop, true),
        );
    }

    fn title(&self, window: window::Id) -> String {
        match self.windows.get(&window).map(|m| m.surface) {
            Some(SurfaceKind::Hud) => "Veil HUD".into(),
            Some(SurfaceKind::Desktop) => "Veil Desktop".into(),
            _ => "Veil".into(),
        }
    }

    fn theme(&self, _window: window::Id) -> Theme {
        Theme::Dark
    }

    fn subscription(&self) -> Subscription<Message> {
        let tick = iced::time::every(Duration::from_secs(1)).map(|_| Message::Tick);
        let hub_sub = Subscription::run_with(HubSubData(self.hub.clone()), build_hub_stream);
        let key_sub =
            Subscription::run_with(KeySubData(Arc::clone(&self.key_rx)), build_key_stream);
        let close_sub = window::close_events().map(Message::WindowClosed);

        Subscription::batch([tick, hub_sub, key_sub, close_sub])
    }

    fn update(&mut self, message: Message) -> Task<Message> {
        match message {
            Message::HubEvent(ev) => self.handle_hub_event(ev),
            Message::PhysicalKey(ev) => self.handle_physical_key(ev),
            Message::Tick => self.handle_tick(),
            Message::WindowOpened(id) => {
                let Some(meta) = self.windows.get(&id) else {
                    return Task::none();
                };
                let backend = Arc::clone(&self.backend);
                let policy = meta.policy;
                window::run(id, move |win| {
                    if let Ok(handle) = win.window_handle()
                        && let Err(err) = backend.configure_surface_window(handle.as_raw(), policy)
                    {
                        warn!(%err, ?policy, "failed to configure surface window");
                    }
                    Message::WindowConfigured(id)
                })
            }
            Message::WindowConfigured(_id) => Task::none(),
            Message::WindowClosed(id) => {
                let removed = self.windows.remove(&id);
                if self.locked && removed.is_some_and(|m| m.surface == SurfaceKind::Lock) {
                    warn!("lock window closed unexpectedly while locked — triggering hard lock");
                    let _ = self.backend.trigger_system_hard_lock();
                }
                Task::none()
            }
            Message::Noop => Task::none(),
        }
    }

    fn view(&self, window_id: window::Id) -> Element<'_, Message> {
        let (surface, is_primary, monitor_name) = self
            .windows
            .get(&window_id)
            .map(|m| (m.surface, m.monitor.is_primary, m.monitor.name.as_str()))
            .unwrap_or((SurfaceKind::Lock, true, "DISPLAY1"));

        let layout_key = match surface {
            SurfaceKind::Lock => (SurfaceKind::Lock, is_primary),
            other => (other, true),
        };
        let doc = self
            .cached_layouts
            .get(&layout_key)
            .expect("cached layout exists");

        let ctx = ViewContext {
            surface,
            snapshot: &self.snapshot,
            config: &self.config,
            theme: &self.theme,
            now: self.now,
            password_len: self.password_buf.len(),
            feedback: &self.feedback,
            feedback_is_error: self.feedback_is_error,
            is_primary,
            monitor_name,
        };
        render_surface(&ctx, doc)
    }

    fn handle_hub_event(&mut self, ev: HubEvent) -> Task<Message> {
        match ev {
            HubEvent::SnapshotChanged { .. } => {
                self.snapshot = self.hub.snapshot();
                self.refresh_cached_layouts();
                Task::none()
            }
            HubEvent::LockRequested { mode } => self.enter_lock(mode),
            HubEvent::UnlockRequested { password } => self.attempt_unlock(&password),
            HubEvent::KeepAwakeChanged { enabled } => {
                let _ = self
                    .backend
                    .set_keep_awake(enabled, self.config.general.keep_awake_display);
                self.snapshot = self.hub.snapshot();
                Task::none()
            }
            HubEvent::SurfaceToggled { surface, enabled } => {
                match surface {
                    SurfaceKind::Hud => self.hud_enabled = enabled,
                    SurfaceKind::Desktop => self.desktop_enabled = enabled,
                    SurfaceKind::Lock => {}
                }
                if !self.locked {
                    return self.sync_unlocked_surfaces();
                }
                Task::none()
            }
            HubEvent::PluginActionRequested { .. } => Task::none(),
            HubEvent::ConfigReloadRequested => self.reload_config(),
            HubEvent::ShutdownRequested => {
                if self.locked {
                    warn!("ignoring shutdown request while locked");
                    Task::none()
                } else {
                    iced::exit()
                }
            }
        }
    }

    fn handle_physical_key(&mut self, ev: PhysicalKeyEvent) -> Task<Message> {
        if !self.locked {
            return Task::none();
        }
        match ev {
            PhysicalKeyEvent::Char(ch) => {
                if self.password_buf.len() < 128 {
                    self.password_buf.push(ch);
                }
                self.feedback = "Enter to unlock · Esc to clear".into();
                self.feedback_is_error = false;
                Task::none()
            }
            PhysicalKeyEvent::Backspace => {
                self.password_buf.pop();
                Task::none()
            }
            PhysicalKeyEvent::Clear => {
                self.password_buf.clear();
                self.feedback = "Input cleared".into();
                self.feedback_is_error = false;
                Task::none()
            }
            PhysicalKeyEvent::BlockedShortcut(name) => {
                self.feedback = format!("Shortcut blocked: {name}");
                self.feedback_is_error = true;
                Task::none()
            }
            PhysicalKeyEvent::Enter => {
                let candidate = std::mem::take(&mut self.password_buf);
                self.attempt_unlock(&candidate)
            }
        }
    }

    fn handle_tick(&mut self) -> Task<Message> {
        self.now = Local::now();
        self.hub.sweep_expired();
        self.snapshot = self.hub.snapshot();

        if self.locked {
            if self.config.security.fallback_lock_on_secure_desktop {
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
        } else if self.config.general.idle_auto_lock_secs > 0 {
            let idle = self.backend.idle_duration_secs();
            if idle >= self.config.general.idle_auto_lock_secs
                && self.config.security.password_hash.is_some()
            {
                info!(idle, "idle threshold reached — engaging Veil soft lock");
                return self.enter_lock(self.config.general.default_lock_mode);
            }
        }

        // Re-assert Z-order cleanly for all open windows (`Topmost` for Lock/Hud, `Bottom` for Desktop).
        let mut tasks = Vec::with_capacity(self.windows.len());
        for (&id, meta) in &self.windows {
            let backend = Arc::clone(&self.backend);
            let surface = meta.surface;
            tasks.push(window::run(id, move |win| {
                if let Ok(handle) = win.window_handle() {
                    let _ = backend.reassert_surface_z_order(handle.as_raw(), surface);
                }
                Message::Noop
            }));
        }
        Task::batch(tasks)
    }

    fn sync_unlocked_surfaces(&mut self) -> Task<Message> {
        if self.locked {
            return Task::none();
        }

        let mut tasks = Vec::new();
        let monitors = self.backend.list_monitors();
        let primary = monitors
            .into_iter()
            .find(|m| m.is_primary)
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

        // 1. Reconcile Hud surface.
        let hud_ids: Vec<window::Id> = self
            .windows
            .iter()
            .filter(|(_, m)| m.surface == SurfaceKind::Hud)
            .map(|(id, _)| *id)
            .collect();
        if self.hud_enabled && hud_ids.is_empty() {
            let w = self.config.surfaces.hud_width.max(220) as f32;
            let h = self.config.surfaces.hud_height.max(140) as f32;
            let margin = self.config.surfaces.hud_margin as f32;
            let (px, py) = match self.config.surfaces.hud_anchor {
                HudAnchor::TopLeft => (primary.x as f32 + margin, primary.y as f32 + margin),
                HudAnchor::TopRight => (
                    primary.x as f32 + primary.width as f32 - w - margin,
                    primary.y as f32 + margin,
                ),
                HudAnchor::BottomLeft => (
                    primary.x as f32 + margin,
                    primary.y as f32 + primary.height as f32 - h - margin,
                ),
                HudAnchor::BottomRight => (
                    primary.x as f32 + primary.width as f32 - w - margin,
                    primary.y as f32 + primary.height as f32 - h - margin,
                ),
            };
            let settings = window::Settings {
                size: Size::new(w, h),
                position: window::Position::Specific(Point::new(px, py)),
                decorations: false,
                transparent: true,
                resizable: false,
                level: window::Level::AlwaysOnTop,
                exit_on_close_request: false,
                ..Default::default()
            };
            let (id, task) = window::open(settings);
            self.windows.insert(
                id,
                WindowMeta {
                    surface: SurfaceKind::Hud,
                    monitor: primary.clone(),
                    policy: SurfaceWindowPolicy::hud(
                        self.config.surfaces.hud_capture_excluded,
                        self.config.surfaces.hud_click_through,
                    ),
                },
            );
            tasks.push(task.map(Message::WindowOpened));
        } else if !self.hud_enabled {
            for id in hud_ids {
                self.windows.remove(&id);
                tasks.push(window::close(id));
            }
        }

        // 2. Reconcile Desktop bottom-most surface.
        let desktop_ids: Vec<window::Id> = self
            .windows
            .iter()
            .filter(|(_, m)| m.surface == SurfaceKind::Desktop)
            .map(|(id, _)| *id)
            .collect();
        if self.desktop_enabled && desktop_ids.is_empty() {
            let settings = window::Settings {
                size: Size::new(primary.width as f32, primary.height as f32),
                position: window::Position::Specific(Point::new(
                    primary.x as f32,
                    primary.y as f32,
                )),
                decorations: false,
                transparent: true,
                resizable: false,
                level: window::Level::AlwaysOnBottom,
                exit_on_close_request: false,
                ..Default::default()
            };
            let (id, task) = window::open(settings);
            self.windows.insert(
                id,
                WindowMeta {
                    surface: SurfaceKind::Desktop,
                    monitor: primary,
                    policy: SurfaceWindowPolicy::desktop(
                        self.config.surfaces.desktop_capture_excluded,
                    ),
                },
            );
            tasks.push(task.map(Message::WindowOpened));
        } else if !self.desktop_enabled {
            for id in desktop_ids {
                self.windows.remove(&id);
                tasks.push(window::close(id));
            }
        }

        Task::batch(tasks)
    }

    fn enter_lock(&mut self, mode: LockMode) -> Task<Message> {
        if self.locked {
            return Task::none();
        }

        if self.config.security.password_hash.is_none() {
            warn!("refusing to lock: no password configured yet (run `veil passwd`)");
            self.hub.push_log(LogEntry {
                timestamp: chrono::Utc::now(),
                source: "security".into(),
                level: LogLevel::Warn,
                message: "Cannot lock: no password configured. Run `veil passwd` first.".into(),
            });
            return Task::none();
        }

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
                return Task::none();
            }
        }

        // Close any unlocked HUD / Desktop windows cleanly before displaying Lock surfaces.
        let mut tasks: Vec<Task<Message>> = self
            .windows
            .drain()
            .map(|(id, _)| window::close(id))
            .collect();

        let monitors = self.backend.list_monitors();
        self.hub.set_monitors(monitors.len());
        self.locked = true;
        self.lock_mode = mode;
        self.password_buf.clear();
        self.auth_gate.reset();
        self.secure_desktop_seen = false;
        self.feedback = match mode {
            LockMode::Ghost => "Physical input locked · Agent input passing through".into(),
            LockMode::Strict => "Strict lock active · All input blocked".into(),
        };
        self.feedback_is_error = false;
        self.hub.set_locked(true, mode, watchdog_armed);
        self.hub.push_log(LogEntry {
            timestamp: chrono::Utc::now(),
            source: "veil".into(),
            level: LogLevel::Info,
            message: format!(
                "Screen veiled in {:?} mode across {} monitor(s)",
                mode,
                monitors.len()
            ),
        });
        self.snapshot = self.hub.snapshot();
        self.refresh_cached_layouts();

        for monitor in monitors {
            let settings = window::Settings {
                size: Size::new(monitor.width as f32, monitor.height as f32),
                position: window::Position::Specific(Point::new(
                    monitor.x as f32,
                    monitor.y as f32,
                )),
                decorations: false,
                transparent: true,
                resizable: false,
                level: window::Level::AlwaysOnTop,
                exit_on_close_request: false,
                ..Default::default()
            };

            let (id, task) = window::open(settings);
            self.windows.insert(
                id,
                WindowMeta {
                    surface: SurfaceKind::Lock,
                    monitor,
                    policy: SurfaceWindowPolicy::lock(mode),
                },
            );
            tasks.push(task.map(Message::WindowOpened));
        }

        Task::batch(tasks)
    }

    fn attempt_unlock(&mut self, candidate: &str) -> Task<Message> {
        if !self.locked {
            return Task::none();
        }

        let verdict = self
            .auth_gate
            .attempt(candidate, self.config.security.password_hash.as_deref());

        match verdict {
            UnlockVerdict::Accepted => {
                info!("unlock password accepted");
                self.exit_lock()
            }
            UnlockVerdict::Rejected {
                attempts,
                cooldown_ms,
            } => {
                self.feedback = format!(
                    "Invalid password (attempt {attempts}) · wait {:.1}s",
                    cooldown_ms as f64 / 1000.0
                );
                self.feedback_is_error = true;
                Task::none()
            }
            UnlockVerdict::CooldownActive { remaining_ms } => {
                self.feedback = format!(
                    "Too many attempts · wait {:.1}s",
                    remaining_ms as f64 / 1000.0
                );
                self.feedback_is_error = true;
                Task::none()
            }
            UnlockVerdict::TriggerHardLock { attempts } => {
                warn!(
                    attempts,
                    "max failed password attempts reached — triggering OS hard lock"
                );
                self.feedback = "Max attempts reached · engaging OS lock".into();
                self.feedback_is_error = true;
                let _ = self.backend.trigger_system_hard_lock();
                Task::none()
            }
            UnlockVerdict::NotConfigured => self.exit_lock(),
        }
    }

    fn exit_lock(&mut self) -> Task<Message> {
        self.locked = false;
        self.password_buf.clear();

        if let Some(wd) = self.watchdog.take() {
            wd.disarm();
        }

        self.input_gate = None;

        let _ = self.backend.set_keep_awake(
            self.config.general.keep_awake_always,
            self.config.general.keep_awake_display,
        );

        self.hub.set_locked(false, self.lock_mode, false);
        self.hub.push_log(LogEntry {
            timestamp: chrono::Utc::now(),
            source: "veil".into(),
            level: LogLevel::Success,
            message: "Workspace unlocked".into(),
        });
        self.snapshot = self.hub.snapshot();

        let close_tasks: Vec<Task<Message>> = self
            .windows
            .drain()
            .map(|(id, _)| window::close(id))
            .collect();

        let restore_task = self.sync_unlocked_surfaces();
        Task::batch(close_tasks).chain(restore_task)
    }

    fn reload_config(&mut self) -> Task<Message> {
        match VeilConfig::load_or_create(&self.config_path) {
            Ok(cfg) => {
                self.theme = VeilTheme::resolve(&cfg.display.theme, Some(&self.theme_path));
                self.auth_gate = AuthGate::new(
                    cfg.security.failed_attempt_cooldown_ms,
                    cfg.security.max_failed_attempts_before_hard_lock,
                );
                self.hud_enabled = cfg.surfaces.hud_enabled;
                self.desktop_enabled = cfg.surfaces.desktop_enabled;
                self.hub.apply_surface_config(
                    cfg.surfaces.hud_enabled,
                    cfg.surfaces.desktop_enabled,
                    ActiveLayoutsDto {
                        lock_primary: cfg.surfaces.lock_primary_layout.clone(),
                        lock_secondary: cfg.surfaces.lock_secondary_layout.clone(),
                        hud: cfg.surfaces.hud_layout.clone(),
                        desktop: cfg.surfaces.desktop_layout.clone(),
                    },
                );
                if !self.locked {
                    let _ = self.backend.set_keep_awake(
                        cfg.general.keep_awake_always,
                        cfg.general.keep_awake_display,
                    );
                }
                self.config = cfg;
                self.refresh_cached_layouts();
                info!(theme = %self.theme.name, "reloaded Veil config, surfaces, and theme");
                if !self.locked {
                    return self.sync_unlocked_surfaces();
                }
            }
            Err(err) => {
                warn!(%err, "failed to reload config.toml");
            }
        }
        Task::none()
    }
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
