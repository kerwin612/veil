//! Iced 0.14 headless daemon managing multi-monitor Ghost Overlay windows,
//! physical input interception, Watchdog arming/disarming, and live Agent telemetry.

use crate::tray::spawn_tray_and_hotkey;
use crate::view::{ViewContext, render_lock_screen};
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
use veil_core::{AuthGate, HubEvent, StateHub, UnlockVerdict, VeilConfig, VeilTheme};
use veil_platform::{InputGateGuard, MonitorRect, PhysicalKeyEvent, PlatformBackend};
use veil_protocol::{DashboardSnapshot, LockMode, LogEntry, LogLevel};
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
    monitor: MonitorRect,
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
    now: chrono::DateTime<Local>,

    locked: bool,
    lock_mode: LockMode,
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

    // Apply initial keep-awake preference immediately.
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
        let snapshot = rt.hub.snapshot();
        let auth_gate = AuthGate::new(
            rt.config.security.failed_attempt_cooldown_ms,
            rt.config.security.max_failed_attempts_before_hard_lock,
        );

        let mut app = Self {
            config_path: rt.config_path,
            theme_path: rt.theme_path,
            config: rt.config,
            theme,
            hub: rt.hub,
            backend: rt.backend,
            snapshot,
            now: Local::now(),
            locked: false,
            lock_mode: LockMode::Ghost,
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

        let task = if rt.lock_immediately {
            let mode = rt
                .initial_lock_mode
                .unwrap_or(app.config.general.default_lock_mode);
            app.enter_lock(mode)
        } else {
            Task::none()
        };

        (app, task)
    }

    fn title(&self, _window: window::Id) -> String {
        "Veil".into()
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
                let backend = Arc::clone(&self.backend);
                let mode = self.lock_mode;
                window::run(id, move |win| {
                    if let Ok(handle) = win.window_handle() {
                        if let Err(err) = backend.configure_overlay_window(handle.as_raw(), mode) {
                            warn!(%err, "failed to configure Ghost Overlay window");
                        }
                    }
                    Message::WindowConfigured(id)
                })
            }
            Message::WindowConfigured(_id) => Task::none(),
            Message::WindowClosed(id) => {
                self.windows.remove(&id);
                // If an overlay window is forcibly closed while still locked, escalate to hard lock!
                if self.locked {
                    warn!("lock window closed unexpectedly while locked — triggering hard lock");
                    let _ = self.backend.trigger_system_hard_lock();
                }
                Task::none()
            }
            Message::Noop => Task::none(),
        }
    }

    fn view(&self, window_id: window::Id) -> Element<'_, Message> {
        let meta = self.windows.get(&window_id);
        let is_primary = meta.map(|m| m.monitor.is_primary).unwrap_or(true);
        let monitor_name = meta.map(|m| m.monitor.name.as_str()).unwrap_or("DISPLAY1");

        render_lock_screen(ViewContext {
            snapshot: &self.snapshot,
            config: &self.config,
            theme: &self.theme,
            now: self.now,
            password_len: self.password_buf.len(),
            feedback: &self.feedback,
            feedback_is_error: self.feedback_is_error,
            is_primary,
            monitor_name,
        })
    }

    fn handle_hub_event(&mut self, ev: HubEvent) -> Task<Message> {
        match ev {
            HubEvent::SnapshotChanged { .. } => {
                self.snapshot = self.hub.snapshot();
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
            HubEvent::ConfigReloadRequested => {
                self.reload_config();
                Task::none()
            }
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
            // 1. Detect Ctrl+Alt+Del / Secure Desktop tamper fallback.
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

            // 2. Periodically re-assert topmost Z-order without stealing focus.
            let mut tasks = Vec::with_capacity(self.windows.len());
            for &id in self.windows.keys() {
                let backend = Arc::clone(&self.backend);
                tasks.push(window::run(id, move |win| {
                    if let Ok(handle) = win.window_handle() {
                        let _ = backend.reassert_topmost(handle.as_raw());
                    }
                    Message::Noop
                }));
            }
            return Task::batch(tasks);
        } else if self.config.general.idle_auto_lock_secs > 0 {
            let idle = self.backend.idle_duration_secs();
            if idle >= self.config.general.idle_auto_lock_secs
                && self.config.security.password_hash.is_some()
            {
                info!(idle, "idle threshold reached — engaging Veil soft lock");
                return self.enter_lock(self.config.general.default_lock_mode);
            }
        }

        Task::none()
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

        // Ensure keep-awake is active during lock so background/CUA agents never get suspended.
        let _ = self
            .backend
            .set_keep_awake(true, self.config.general.keep_awake_display);

        // Arm dual-process watchdog before showing overlay.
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

        // Install OS low-level input gate (human blocked / CUA INJECTED passthrough in Ghost mode).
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

        let mut open_tasks = Vec::with_capacity(monitors.len());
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
            self.windows.insert(id, WindowMeta { monitor });
            open_tasks.push(task.map(Message::WindowOpened));
        }

        Task::batch(open_tasks)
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

        // 1. Disarm watchdog FIRST so closing windows or anything else never false-triggers.
        if let Some(wd) = self.watchdog.take() {
            wd.disarm();
        }

        // 2. Release OS input gate immediately so user regains mouse & keyboard.
        self.input_gate = None;

        // 3. Restore normal keep-awake policy from config.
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

        // 4. Close all overlay windows while keeping the daemon alive in tray!
        let ids: Vec<window::Id> = self.windows.keys().copied().collect();
        self.windows.clear();
        Task::batch(ids.into_iter().map(window::close))
    }

    fn reload_config(&mut self) {
        match VeilConfig::load_or_create(&self.config_path) {
            Ok(cfg) => {
                self.theme = VeilTheme::resolve(&cfg.display.theme, Some(&self.theme_path));
                self.auth_gate = AuthGate::new(
                    cfg.security.failed_attempt_cooldown_ms,
                    cfg.security.max_failed_attempts_before_hard_lock,
                );
                if !self.locked {
                    let _ = self.backend.set_keep_awake(
                        cfg.general.keep_awake_always,
                        cfg.general.keep_awake_display,
                    );
                }
                self.config = cfg;
                info!(theme = %self.theme.name, "reloaded Veil config and theme");
            }
            Err(err) => {
                warn!(%err, "failed to reload config.toml");
            }
        }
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
