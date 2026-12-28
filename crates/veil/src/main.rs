//! Lightweight native console CLI for Veil:
//! - Default / `veil daemon`: Launches (or focuses) the sibling `veil-gui` daemon
//! - `veil hook`: Native zero-dependency canonical Agent Hook reporter over local IPC
//! - `veil <subcommand>`: CLI for locking, surfaces, layouts, plugins, channels, telemetry, and diagnostics

mod hook;

use anyhow::{Context, Result, bail};
use chrono::Utc;
use clap::{Args, Parser, Subcommand, ValueEnum};
use std::io::{self, Write};
use std::path::{Path, PathBuf};
use tracing_subscriber::EnvFilter;
use veil_core::{VeilConfig, VeilTheme, hash_password};
use veil_ipc::{endpoint_path, send_request};
use veil_platform::default_backend;
use veil_protocol::{
    AgentReport, AgentStatus, ChannelEntry, IpcRequest, IpcResponse, LayoutDocument,
    LayoutRegistration, LockMode, LogEntry, LogLevel, ModuleScope, MonitorRole, PanelControlPatch,
    PanelModuleSpec, PanelPromoteTrigger, PanelSpec, PanelVisibility, PanelZOrder,
    PluginActionKind, PluginPermission, SurfaceKind, WidgetItem, WidgetTone,
};

#[derive(Parser, Debug)]
#[command(
    name = "veil",
    version,
    about = "Ghost-surface runtime and AI agent telemetry dashboard"
)]
struct Cli {
    /// Internal flag: run as the dual-process watchdog child.
    #[arg(long, hide = true)]
    watchdog: bool,

    /// Internal flag: parent process ID monitored by watchdog.
    #[arg(long, hide = true)]
    parent_pid: Option<u32>,

    /// Internal flag: write marker file instead of calling LockWorkStation() (for automated tests).
    #[arg(long, hide = true)]
    dry_run_marker: Option<PathBuf>,

    /// Override path to config.toml.
    #[arg(long, global = true)]
    config: Option<PathBuf>,

    #[command(subcommand)]
    command: Option<Commands>,
}

#[derive(Subcommand, Debug)]
enum Commands {
    /// Run the Veil Control Center, background tray daemon, PluginHost, IPC/HTTP hub, and 3-surface GPU engine (default).
    Daemon {
        /// Engage the lock screen immediately upon startup.
        #[arg(long)]
        lock: bool,
        /// Override lock mode when using `--lock`.
        #[arg(long, value_enum)]
        mode: Option<CliLockMode>,
        /// Start silently minimized in the system tray without opening the Control Center window.
        #[arg(long)]
        minimized: bool,
    },
    /// Lock the screen immediately via the running Veil daemon.
    Lock {
        #[arg(long, value_enum)]
        mode: Option<CliLockMode>,
    },
    /// Submit an unlock password to the running daemon.
    Unlock {
        #[arg(long)]
        password: Option<String>,
    },
    /// Toggle OS keep-awake (prevents sleep and native screen lock).
    Awake {
        #[arg(value_enum)]
        state: OnOff,
    },
    /// Display & Screen Care controls (`wake` lights soft blackout and/or OS display sleep without unlocking).
    #[command(alias = "screen")]
    Display {
        #[command(subcommand)]
        action: DisplayAction,
    },
    /// Inspect and explicitly arbitrate active layouts (`list`, `use`).
    Layout {
        #[command(subcommand)]
        action: LayoutAction,
    },
    /// Discover registered composable surface modules (`builtin:*` and `<plugin>:<id>`).
    Module {
        #[command(subcommand)]
        action: ModuleAction,
    },
    /// Manage full-screen spatial Lock Screen overlays (`list`, `enable`, `disable`).
    Overlay {
        #[command(subcommand)]
        action: OverlayAction,
    },
    /// Inspect live rendered card & module anchor bounding boxes (`x, y, width, height`).
    Geometry {
        #[arg(long)]
        json: bool,
    },
    /// Manage microkernel plugins (`list`, `enable`, `disable`, `restart`, `dir`).
    Plugin {
        #[command(subcommand)]
        action: PluginAction,
    },
    /// Publish or remove entries on custom Bus channels (`custom/<namespace>/<key>`).
    Channel {
        #[command(subcommand)]
        action: ChannelAction,
    },
    /// Broadcast live cards, spotlights, waveforms, or terminal streams onto Agent Live Stage (`custom/stage/*`).
    Stage {
        #[command(subcommand)]
        action: StageAction,
    },
    /// Query live daemon status, active surfaces, plugins, and OS capabilities.
    Status {
        #[arg(long)]
        json: bool,
    },
    /// Report or update an AI agent task card on `std/agents`.
    Report(ReportArgs),
    /// Manage agent cards (`remove`, `clear`).
    Agent {
        #[command(subcommand)]
        action: AgentAction,
    },
    /// Manage custom telemetry widgets (`set`, `remove`) on `std/widgets`.
    Widget {
        #[command(subcommand)]
        action: WidgetAction,
    },
    /// Push a log entry or clear the live activity log stream (`std/logs`).
    Log {
        #[command(subcommand)]
        action: Option<LogAction>,
        #[arg(long, default_value = "cli")]
        source: String,
        #[arg(long, value_enum, default_value_t = CliLogLevel::Info)]
        level: CliLogLevel,
        /// Log message text.
        message: Option<String>,
    },
    /// Set or change the Argon2id lock screen password.
    Passwd {
        /// Optional plaintext password (omit to enter interactively).
        #[arg(long)]
        password: Option<String>,
    },
    /// Inspect, reload, or export configuration & themes.
    Config {
        #[command(subcommand)]
        action: ConfigAction,
    },
    /// Push sample Agent cards, widgets, custom channels, and logs (all auto-expire after 5m), or clear them with `--clear`.
    Demo {
        /// Remove demo agents, widgets, and demo channel entries without touching live telemetry.
        #[arg(long)]
        clear: bool,
    },
    /// Run environment, multi-monitor, Ghost Overlay, and Watchdog diagnostics.
    Doctor {
        /// Also verify dual-process Watchdog kill fallback using a safe dry-run marker.
        #[arg(long)]
        verify_watchdog: bool,
    },
    /// Native zero-dependency canonical Agent Hook reporter (reads JSON payload from stdin, sends over local IPC).
    Hook {
        /// Agent source identifier (e.g. `antigravity`, `claude-code`, `mcode`, `gemini-cli`, `cursor`, `codex-cli`, `opencode`).
        #[arg(long, default_value = "agent")]
        source: String,
        /// Optional human-readable display title (defaults to a friendly name for known sources).
        #[arg(long)]
        title: Option<String>,
        /// Optional explicit canonical or vendor event name override (e.g. `approval.resolved`, `session.ended`).
        #[arg(long)]
        event: Option<String>,
        /// Optional owning agent host PID (card auto-prunes immediately when that process exits; pass `0` to opt out).
        /// When omitted, Veil walks up past short-lived shell wrappers to the first non-wrapper ancestor.
        #[arg(long)]
        owner_pid: Option<u32>,
        /// Print `{}` to stdout on exit (required by agents like Antigravity, Gemini CLI, and Cursor
        /// that strictly parse hook stdout as JSON).
        #[arg(long)]
        stdout_json: bool,
        /// Optional JSON payload passed on the command line instead of stdin (e.g. Codex CLI `notify`).
        #[arg(long = "payload", value_name = "JSON")]
        payload_flag: Option<String>,
        /// Optional trailing positional JSON payload (Codex CLI appends the event JSON as the last argument).
        #[arg(value_name = "PAYLOAD")]
        payload_positional: Option<String>,
    },
    /// Capture a GPU screenshot of `lock` or an unlocked `panel` (optionally by `--id`).
    Capture {
        #[arg(value_enum, default_value_t = CliSurfaceKind::Lock)]
        surface: CliSurfaceKind,
        /// Capture the secondary monitor layout (for `lock`).
        #[arg(long)]
        secondary: bool,
        /// Optional specific unlocked Panel instance ID (e.g. `panel-1`, `claude-live`).
        #[arg(long)]
        id: Option<String>,
        /// Save 1:1 raw PNG instead of Raycast-style Share Card.
        #[arg(long)]
        raw: bool,
        /// Omit the Veil footer watermark on Share Cards.
        #[arg(long)]
        no_watermark: bool,
        /// Do not copy the captured screenshot to the OS clipboard (recommended for automated scripts/agents).
        #[arg(long)]
        no_clipboard: bool,
        /// Optional path to write the captured PNG (no duplicate is kept in the default folder).
        #[arg(long)]
        out: Option<PathBuf>,
        /// Do not keep a PNG on disk (clipboard only, or nothing with `--no-clipboard`).
        #[arg(long, conflicts_with = "out")]
        no_save: bool,
    },
    /// Manage unlocked multi-instance Panels (Z-order, visibility, auto-promote, and module scopes).
    Panel {
        #[command(subcommand)]
        action: PanelAction,
    },
    /// Gracefully shut down the unlocked Veil daemon.
    Quit,
    /// macOS feasibility probes (observe-only, auto-reverting): `input`, `vdisplay`, `cover`.
    Diag {
        #[command(subcommand)]
        test: DiagTest,
    },
}

#[derive(Subcommand, Debug)]
enum DiagTest {
    /// Report which process produced each mouse/keyboard event (listen-only, never blocks input).
    Input {
        #[arg(long, default_value_t = 45)]
        secs: u64,
    },
    /// Create a temporary virtual display (auto-removed after `--secs` or Ctrl+C).
    Vdisplay {
        #[arg(long, default_value_t = 60)]
        secs: u64,
        /// Keep the physical display as main (do not make the virtual display main).
        #[arg(long)]
        no_main: bool,
        /// Also cover the physical display(s) with a full-screen window (mouse-transparent).
        #[arg(long)]
        cover: bool,
    },
    /// Show temporary full-screen cover windows to verify menu bar & Dock coverage.
    Cover {
        #[arg(long, default_value_t = 12)]
        secs: u64,
    },
}

#[derive(Args, Debug)]
struct ReportArgs {
    #[arg(long)]
    id: String,
    #[arg(long)]
    title: String,
    #[arg(long, value_enum, default_value_t = CliAgentStatus::Running)]
    status: CliAgentStatus,
    #[arg(long)]
    progress: Option<f32>,
    #[arg(long)]
    step: Option<String>,
    #[arg(long)]
    source: Option<String>,
    #[arg(long = "tag")]
    tags: Vec<String>,
    #[arg(long)]
    ttl: Option<u64>,
    #[arg(long)]
    owner_pid: Option<u32>,
    #[arg(long)]
    pin: bool,
}

#[derive(Subcommand, Debug)]
enum DisplayAction {
    /// Actively wake Screen Care `soft_blackout` and/or OS hardware display sleep (never unlocks).
    Wake {
        /// Optional wake window in seconds (`5..=3600`). Omit to reset the Screen Care blackout timer.
        #[arg(long)]
        duration: Option<u64>,
        /// Optional reason recorded in the Activity Log.
        #[arg(long)]
        reason: Option<String>,
    },
}

#[derive(Subcommand, Debug)]
enum LayoutAction {
    List,
    Use {
        #[arg(value_enum)]
        surface: CliSurfaceKind,
        layout_id: String,
        #[arg(long, value_enum, default_value_t = CliMonitorRole::Primary)]
        role: CliMonitorRole,
    },
    /// Register a declarative `LayoutDocument` from a local `.toml` / `.json` file (runtime-only).
    Register {
        /// Layout ID (e.g. `notice:panel`). `builtin:*` IDs are reserved.
        id: String,
        /// Path to a `.toml` or `.json` file containing a `LayoutDocument`.
        #[arg(long)]
        file: PathBuf,
        /// Human-readable display name (defaults to the layout ID).
        #[arg(long)]
        name: Option<String>,
        /// Target surface (`lock` or `panel`).
        #[arg(long, value_enum, default_value_t = CliSurfaceKind::Panel)]
        surface: CliSurfaceKind,
        /// Preferred monitor role.
        #[arg(long, value_enum, default_value_t = CliMonitorRole::Primary)]
        role: CliMonitorRole,
    },
    /// Unregister a runtime-registered layout (built-in layouts cannot be removed).
    Unregister {
        id: String,
    },
}

#[derive(Subcommand, Debug)]
enum ModuleAction {
    /// List all registered composable modules (`builtin:*` and plugin `[[modules]]`).
    List {
        #[arg(long)]
        json: bool,
    },
}

#[derive(Subcommand, Debug)]
enum OverlayAction {
    /// List registered full-screen spatial overlays (`[[overlays]]`) and active Lock overlays.
    List {
        #[arg(long)]
        json: bool,
    },
    /// Enable a spatial overlay on the Lock Screen (e.g. `cat-paw:cursor`).
    Enable { id: String },
    /// Disable a spatial overlay on the Lock Screen.
    Disable { id: String },
}

#[derive(Args, Debug)]
struct PanelAddArgs {
    /// Unique Panel ID (e.g. `panel-claude`, `notice`, `ops-board`).
    id: String,
    #[arg(long)]
    title: Option<String>,
    /// Base OS Z-order (`topmost`, `normal`, `bottom`).
    #[arg(long)]
    z_order: Option<String>,
    /// Visibility mode (`manual`, `always`, `on_activity`).
    #[arg(long)]
    visibility: Option<String>,
    /// Comma-separated auto-promote triggers (`attention,failed,spotlight,any_activity`).
    #[arg(long)]
    promote: Option<String>,
    /// Hold / demote timeout in seconds.
    #[arg(long)]
    demote_after: Option<u64>,
    /// Optional dedicated global shortcut for this panel (e.g. `Ctrl+Alt+1`; pass `""` or `none` to clear).
    #[arg(long)]
    hotkey: Option<String>,
    /// Layout ID (defaults to `builtin:panel-default`).
    #[arg(long)]
    layout: Option<String>,
    /// Module ID(s) to mount (repeat `--module`).
    #[arg(long = "module")]
    modules: Vec<String>,
    /// Optional Bus namespace override applied to mounted module(s).
    #[arg(long)]
    scope_namespace: Option<String>,
    /// Optional key filter applied to mounted module(s) (e.g. `claude-*`, `owner`).
    #[arg(long)]
    scope_key: Option<String>,
    /// Optional agent ID prefix/wildcard filter applied to mounted module(s).
    #[arg(long)]
    scope_agent_id: Option<String>,
    /// Optional agent source filter applied to mounted module(s).
    #[arg(long)]
    scope_agent_source: Option<String>,
    /// Optional agent tag filter applied to mounted module(s).
    #[arg(long)]
    scope_agent_tag: Option<String>,
    /// Optional widget ID prefix filter applied to mounted module(s).
    #[arg(long)]
    scope_widget: Option<String>,
    #[arg(long)]
    x: Option<i32>,
    #[arg(long)]
    y: Option<i32>,
    #[arg(long)]
    width: Option<u32>,
    #[arg(long)]
    height: Option<u32>,
    #[arg(long)]
    click_through: Option<bool>,
    /// Window opacity in `[0.4, 1.0]` (defaults to `0.94`; the daemon clamps out-of-range values).
    #[arg(long)]
    opacity: Option<f32>,
    /// Mark panel ephemeral (runtime-only, not saved to config.toml).
    #[arg(long)]
    ephemeral: bool,
    /// Optional auto-expiry lifetime in seconds for ephemeral panels.
    #[arg(long)]
    ttl: Option<u64>,
}

#[derive(Subcommand, Debug)]
enum PanelAction {
    /// List all configured & ephemeral Panels with live visibility, Z-order, and module scopes.
    List {
        #[arg(long)]
        json: bool,
    },
    /// Create or update a user-persisted unlocked Panel instance (saved to config.toml unless `--ephemeral`/`--ttl` is set).
    Add(Box<PanelAddArgs>),
    /// Push a one-off ephemeral Panel (runtime-only, never saved to config.toml; defaults to 300s TTL if `--ttl` is omitted).
    Push(Box<PanelAddArgs>),
    /// Dismiss all ephemeral (one-off / AI-pushed) Panels without touching user-persisted Panels.
    Clear,
    /// Remove a Panel instance by ID.
    Remove { id: String },
    /// Show / enable a Panel instance.
    Show { id: String },
    /// Hide / disable a Panel instance.
    Hide { id: String },
    /// Dynamically change a Panel's OS Z-order (`topmost`, `normal`, `bottom`), optionally for `--duration <secs>`.
    ZOrder {
        id: String,
        /// Target Z-order (`topmost`, `normal`, `bottom`).
        z_order: String,
        /// Optional temporary duration in seconds before reverting to `base_z`.
        #[arg(long)]
        duration: Option<u64>,
    },
    /// Move and/or resize a Panel instance.
    Move {
        id: String,
        #[arg(long)]
        x: Option<i32>,
        #[arg(long)]
        y: Option<i32>,
        #[arg(long)]
        width: Option<u32>,
        #[arg(long)]
        height: Option<u32>,
    },
}

#[derive(Subcommand, Debug)]
enum PluginAction {
    List,
    Enable {
        id: String,
    },
    Disable {
        id: String,
    },
    Restart {
        id: String,
    },
    /// Explicitly grant an optional high-capability permission (e.g. `panel.control`, `panel.manage`) to a plugin.
    Grant {
        id: String,
        permission: String,
    },
    /// Revoke a previously user-granted permission from a plugin.
    Revoke {
        id: String,
        permission: String,
    },
    Dir,
}

#[derive(Subcommand, Debug)]
enum ChannelAction {
    Publish {
        namespace: String,
        key: String,
        /// JSON literal or plain string value (omit when using `--file`).
        value: Option<String>,
        /// Read raw JSON or string payload from a UTF-8 file (avoids shell quoting issues).
        #[arg(long)]
        file: Option<PathBuf>,
        #[arg(long)]
        ttl: Option<u64>,
        /// Persist this entry across daemon restarts/upgrades (TTL still applies).
        #[arg(long)]
        persist: bool,
    },
    Remove {
        namespace: String,
        key: String,
    },
}

#[derive(Subcommand, Debug)]
enum StageAction {
    /// Broadcast a spotlight card (optional waveform & terminal lines) onto `custom/stage/<key>`.
    Push {
        /// Unique broadcast key (e.g. `claude`, `codex`, `ci-build`).
        key: String,
        /// Optional Bus namespace (defaults to `stage`; override for dedicated scoped panels).
        #[arg(long, default_value = "stage")]
        namespace: String,
        #[arg(long)]
        title: String,
        #[arg(long)]
        text: Option<String>,
        #[arg(long)]
        subtitle: Option<String>,
        #[arg(long, default_value = "LIVE STAGE")]
        badge: String,
        /// Tone color (`accent`, `info`, `success`, `warn`, `danger`).
        #[arg(long, default_value = "accent")]
        tone: String,
        /// Optional comma-separated numeric waveform points (e.g. `25,48,72,91,100`).
        #[arg(long)]
        sparkline: Option<String>,
        /// Optional terminal lines (repeat `--line` for multiple lines).
        #[arg(long = "line")]
        lines: Vec<String>,
        #[arg(long, default_value_t = 0)]
        priority: i64,
        #[arg(long)]
        spotlight: bool,
        /// Auto-expiry in seconds (omit or 0 to keep until cleared).
        #[arg(long)]
        ttl: Option<u64>,
    },
    /// Push a sandboxed declarative `LayoutNode` JSON file onto `custom/stage/<key>`.
    Card {
        key: String,
        /// Path to a JSON file containing a declarative `LayoutNode`.
        #[arg(long)]
        file: PathBuf,
        #[arg(long)]
        title: Option<String>,
        #[arg(long, default_value = "AGENT CARD")]
        badge: String,
        #[arg(long, default_value = "accent")]
        tone: String,
        #[arg(long, default_value_t = 10)]
        priority: i64,
        #[arg(long)]
        ttl: Option<u64>,
    },
    /// Remove a stage broadcast (`custom/stage/<key>`).
    Clear { key: String },
}

#[derive(Subcommand, Debug)]
enum AgentAction {
    Remove {
        id: String,
    },
    /// Clear completed/failed/stale agents (default); pass `--all` to remove active/waiting/pinned agents too.
    Clear {
        /// Also remove running, waiting, and pinned agents.
        #[arg(long)]
        all: bool,
    },
}

#[derive(Subcommand, Debug)]
enum WidgetAction {
    Set {
        #[arg(long)]
        id: String,
        #[arg(long)]
        label: String,
        #[arg(long)]
        value: String,
        #[arg(long)]
        subtext: Option<String>,
        #[arg(long)]
        progress: Option<f32>,
        #[arg(long, value_enum, default_value_t = CliWidgetTone::Info)]
        tone: CliWidgetTone,
        #[arg(long, default_value_t = 0)]
        priority: i32,
        #[arg(long)]
        ttl: Option<u64>,
    },
    Remove {
        id: String,
    },
}

#[derive(Subcommand, Debug)]
enum LogAction {
    Clear,
}

#[derive(Subcommand, Debug)]
enum ConfigAction {
    Path,
    Show,
    Reload,
    /// Set a validated scalar setting in `config.toml` (e.g. `display.pulse_interval_mins 10`) and reload live daemon.
    Set {
        /// Dotted key in `<section>.<field>` format (e.g. `general.launch_at_startup`, `display.screen_care_mode`).
        key: String,
        /// New value (booleans, numbers, or strings).
        value: String,
    },
    ExportTheme {
        #[arg(default_value = "obsidian")]
        preset: String,
    },
}

#[derive(ValueEnum, Clone, Copy, Debug)]
enum OnOff {
    On,
    Off,
}

#[derive(ValueEnum, Clone, Copy, Debug)]
enum CliLockMode {
    Ghost,
    Strict,
}

impl From<CliLockMode> for LockMode {
    fn from(v: CliLockMode) -> Self {
        match v {
            CliLockMode::Ghost => LockMode::Ghost,
            CliLockMode::Strict => LockMode::Strict,
        }
    }
}

#[derive(ValueEnum, Clone, Copy, Debug)]
enum CliSurfaceKind {
    Lock,
    Panel,
}

impl From<CliSurfaceKind> for SurfaceKind {
    fn from(v: CliSurfaceKind) -> Self {
        match v {
            CliSurfaceKind::Lock => SurfaceKind::Lock,
            CliSurfaceKind::Panel => SurfaceKind::Panel,
        }
    }
}

#[derive(ValueEnum, Clone, Copy, Debug)]
enum CliMonitorRole {
    Primary,
    Secondary,
    All,
}

impl From<CliMonitorRole> for MonitorRole {
    fn from(v: CliMonitorRole) -> Self {
        match v {
            CliMonitorRole::Primary => MonitorRole::Primary,
            CliMonitorRole::Secondary => MonitorRole::Secondary,
            CliMonitorRole::All => MonitorRole::All,
        }
    }
}

#[derive(ValueEnum, Clone, Copy, Debug)]
enum CliAgentStatus {
    Pending,
    Running,
    Waiting,
    Done,
    Failed,
    Stale,
}

impl From<CliAgentStatus> for AgentStatus {
    fn from(v: CliAgentStatus) -> Self {
        match v {
            CliAgentStatus::Pending => AgentStatus::Pending,
            CliAgentStatus::Running => AgentStatus::Running,
            CliAgentStatus::Waiting => AgentStatus::WaitingAttention,
            CliAgentStatus::Done => AgentStatus::Done,
            CliAgentStatus::Failed => AgentStatus::Failed,
            CliAgentStatus::Stale => AgentStatus::Stale,
        }
    }
}

#[derive(ValueEnum, Clone, Copy, Debug)]
enum CliWidgetTone {
    Neutral,
    Info,
    Success,
    Warn,
    Danger,
}

impl From<CliWidgetTone> for WidgetTone {
    fn from(v: CliWidgetTone) -> Self {
        match v {
            CliWidgetTone::Neutral => WidgetTone::Neutral,
            CliWidgetTone::Info => WidgetTone::Info,
            CliWidgetTone::Success => WidgetTone::Success,
            CliWidgetTone::Warn => WidgetTone::Warn,
            CliWidgetTone::Danger => WidgetTone::Danger,
        }
    }
}

#[derive(ValueEnum, Clone, Copy, Debug)]
enum CliLogLevel {
    Info,
    Success,
    Warn,
    Error,
}

impl From<CliLogLevel> for LogLevel {
    fn from(v: CliLogLevel) -> Self {
        match v {
            CliLogLevel::Info => LogLevel::Info,
            CliLogLevel::Success => LogLevel::Success,
            CliLogLevel::Warn => LogLevel::Warn,
            CliLogLevel::Error => LogLevel::Error,
        }
    }
}

fn main() -> Result<()> {
    let cli = Cli::parse();

    // Hard-block invoking Windows `veil.exe` CLI subcommands directly from WSL2 via Interop
    // (covers both `veil.exe hook` and legacy v0.9.0 JS hooks calling `veil.exe report/log/channel`).
    // Single-hop interactive commands forwarded by native Linux `veil` carry `VEIL_WSL_FORWARDED=1`.
    #[cfg(target_os = "windows")]
    if let Some(cmd) = &cli.command {
        let is_hook = matches!(cmd, Commands::Hook { .. });
        let is_daemon = matches!(cmd, Commands::Daemon { .. });
        if !is_daemon && hook::is_invoked_from_wsl(!is_hook) {
            eprintln!(
                "[veil] Blocked: invoking Windows veil.exe from WSL2 via Interop is disabled (causes WSL2 thread leaks; #16). Install native Linux veil inside WSL2 (`curl -fsSL https://raw.githubusercontent.com/kerwin612/veil/main/install.sh | bash -s -- --cli-only`) and re-run `node ~/.local/share/veil/integrations/install.mjs --agent all`."
            );
            if let Commands::Hook {
                stdout_json: true, ..
            } = cmd
            {
                println!("{{}}");
            }
            if is_hook {
                return Ok(());
            }
            std::process::exit(1);
        }
    }

    if let Some(Commands::Diag { test }) = &cli.command {
        return run_diag(test);
    }

    init_logging();

    let config_path = match cli.config {
        Some(p) => p,
        None => VeilConfig::default_config_path()?,
    };
    let theme_path = config_path
        .parent()
        .map(|d| d.join("theme.toml"))
        .unwrap_or_else(|| PathBuf::from("theme.toml"));
    let cfg = VeilConfig::load_or_create(&config_path)
        .with_context(|| format!("failed to load config from {}", config_path.display()))?;

    match cli.command {
        None => launch_gui_daemon(&config_path, &cfg, false, None, false),
        Some(Commands::Daemon {
            lock,
            mode,
            minimized,
        }) => launch_gui_daemon(&config_path, &cfg, lock, mode.map(Into::into), minimized),
        Some(cmd) => {
            #[cfg(target_os = "linux")]
            if !matches!(cmd, Commands::Hook { .. } | Commands::Diag { .. })
                && hook::is_running_in_wsl()
                && !Path::new(&veil_ipc::endpoint_path(&cfg.ipc.pipe_name)).exists()
                && let Some(code) = hook::try_forward_wsl_cli_command()
            {
                std::process::exit(code);
            }
            let rt = tokio::runtime::Builder::new_current_thread()
                .enable_all()
                .build()?;
            rt.block_on(run_cli_command(cmd, &config_path, &theme_path, cfg))
        }
    }
}

#[cfg(target_os = "macos")]
fn run_diag(test: &DiagTest) -> Result<()> {
    use veil_platform::macos_diag;
    let result = match test {
        DiagTest::Input { secs } => macos_diag::run_input_probe(*secs),
        DiagTest::Vdisplay {
            secs,
            no_main,
            cover,
        } => macos_diag::run_virtual_display_probe(*secs, !*no_main, *cover),
        DiagTest::Cover { secs } => macos_diag::run_cover_probe(*secs),
    };
    if let Err(msg) = result {
        eprintln!("[诊断失败] {msg}");
        std::process::exit(2);
    }
    Ok(())
}

#[cfg(not(target_os = "macos"))]
fn run_diag(test: &DiagTest) -> Result<()> {
    let _ = test;
    bail!("`veil diag` probes are only available on macOS")
}

fn init_logging() {
    let filter = EnvFilter::try_from_default_env().unwrap_or_else(|_| EnvFilter::new("veil=info"));
    let _ = tracing_subscriber::fmt()
        .with_env_filter(filter)
        .with_target(false)
        .try_init();
}

fn find_gui_binary() -> Result<PathBuf> {
    let bin_name = format!("veil-gui{}", std::env::consts::EXE_SUFFIX);
    if let Ok(exe) = std::env::current_exe()
        && let Some(dir) = exe.parent()
    {
        let sibling = dir.join(&bin_name);
        if sibling.is_file() {
            return Ok(sibling);
        }
    }
    Ok(PathBuf::from(bin_name))
}

fn launch_gui_daemon(
    config_path: &Path,
    cfg: &VeilConfig,
    lock_immediately: bool,
    initial_lock_mode: Option<LockMode>,
    start_minimized: bool,
) -> Result<()> {
    // Single-instance fast path: if `veil-gui` is already running, just focus or lock it over IPC.
    if let Ok(rt) = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
    {
        let existing_req = if lock_immediately {
            IpcRequest::Lock {
                mode: initial_lock_mode,
            }
        } else {
            IpcRequest::OpenManager
        };
        if rt
            .block_on(send_request(
                &cfg.ipc.pipe_name,
                existing_req,
                cfg.ipc.auth_token.clone(),
            ))
            .is_ok()
        {
            return Ok(());
        }
    }

    let gui_exe = find_gui_binary()?;
    let mut cmd = std::process::Command::new(&gui_exe);
    cmd.arg("--config").arg(config_path);
    if lock_immediately {
        cmd.arg("--lock");
    }
    if let Some(mode) = initial_lock_mode {
        cmd.arg("--mode").arg(match mode {
            LockMode::Ghost => "ghost",
            LockMode::Strict => "strict",
        });
    }
    if start_minimized {
        cmd.arg("--minimized");
    }
    cmd.stdin(std::process::Stdio::null())
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null());
    cmd.spawn()
        .with_context(|| format!("failed to launch Veil GUI daemon `{}`", gui_exe.display()))?;
    Ok(())
}

async fn run_cli_command(
    cmd: Commands,
    config_path: &Path,
    theme_path: &Path,
    mut cfg: VeilConfig,
) -> Result<()> {
    let pipe = cfg.ipc.pipe_name.clone();
    let token = cfg.ipc.auth_token.clone();

    match cmd {
        Commands::Daemon { .. } => unreachable!(),
        Commands::Lock { mode } => {
            let resp = send_request(
                &pipe,
                IpcRequest::Lock {
                    mode: mode.map(Into::into),
                },
                token,
            )
            .await?;
            print_response(resp)?;
        }
        Commands::Unlock { password } => {
            let pass = match password {
                Some(p) => p,
                None => prompt_line("Unlock password: ")?,
            };
            let resp = send_request(&pipe, IpcRequest::Unlock { password: pass }, token).await?;
            print_response(resp)?;
        }
        Commands::Awake { state } => {
            let enabled = matches!(state, OnOff::On);
            let resp = send_request(&pipe, IpcRequest::SetKeepAwake { enabled }, token).await?;
            print_response(resp)?;
        }
        Commands::Display { action } => match action {
            DisplayAction::Wake { duration, reason } => {
                let resp = send_request(
                    &pipe,
                    IpcRequest::WakeDisplay {
                        duration_secs: duration,
                        reason,
                    },
                    token,
                )
                .await?;
                print_response(resp)?;
            }
        },
        Commands::Layout { action } => match action {
            LayoutAction::List => {
                let resp = send_request(&pipe, IpcRequest::ListLayouts, token).await?;
                if let IpcResponse::Layouts { layouts, active } = resp {
                    println!("Active Lock Layout Bindings:");
                    println!("  lock (primary):   {}", active.lock_primary);
                    println!("  lock (secondary): {}", active.lock_secondary);
                    println!("\nRegistered Layouts ({}):", layouts.len());
                    for l in layouts {
                        println!(
                            "  {:<28} [{:<7} / {:?}]  {} (by {})",
                            l.id,
                            l.surface.as_str(),
                            l.monitor_role,
                            l.name,
                            l.provider
                        );
                    }
                } else {
                    print_response(resp)?;
                }
            }
            LayoutAction::Use {
                surface,
                layout_id,
                role,
            } => {
                let surface: SurfaceKind = surface.into();
                let monitor_role: MonitorRole = role.into();
                match (surface, monitor_role) {
                    (SurfaceKind::Lock, MonitorRole::Primary) => {
                        cfg.surfaces.lock_primary_layout = layout_id.clone();
                    }
                    (SurfaceKind::Lock, MonitorRole::Secondary) => {
                        cfg.surfaces.lock_secondary_layout = layout_id.clone();
                    }
                    (SurfaceKind::Lock, MonitorRole::All) => {
                        cfg.surfaces.lock_primary_layout = layout_id.clone();
                        cfg.surfaces.lock_secondary_layout = layout_id.clone();
                    }
                    (SurfaceKind::Panel, _) => {
                        bail!(
                            "use `veil panel add <id> --layout <layout_id>` to assign a layout to a specific Panel"
                        );
                    }
                }
                cfg.save(config_path)?;
                if let Ok(resp) = send_request(
                    &pipe,
                    IpcRequest::SetActiveLayout {
                        surface,
                        monitor_role,
                        layout_id: layout_id.clone(),
                    },
                    token,
                )
                .await
                {
                    print_response(resp)?;
                } else {
                    println!("Bound {surface:?}/{monitor_role:?} -> `{layout_id}` in config.");
                }
            }
            LayoutAction::Register {
                id,
                file,
                name,
                surface,
                role,
            } => {
                validate_cli_layout_id(&id)?;
                let document = load_layout_document(&file)?;
                let resp = send_request(
                    &pipe,
                    IpcRequest::RegisterLayout {
                        layout: LayoutRegistration {
                            name: name.unwrap_or_else(|| id.clone()),
                            id: id.clone(),
                            provider: "cli".into(),
                            surface: surface.into(),
                            monitor_role: role.into(),
                            document,
                        },
                    },
                    token,
                )
                .await?;
                print_response(resp)?;
                println!(
                    "Note: runtime-registered layouts are dropped when the daemon restarts; re-run this command to restore `{id}`."
                );
            }
            LayoutAction::Unregister { id } => {
                let resp = send_request(&pipe, IpcRequest::UnregisterLayout { id }, token).await?;
                print_response(resp)?;
            }
        },
        Commands::Module { action } => match action {
            ModuleAction::List { json } => {
                let resp = send_request(&pipe, IpcRequest::ListModules, token).await?;
                if json {
                    println!("{}", serde_json::to_string_pretty(&resp)?);
                } else if let IpcResponse::Modules { modules } = resp {
                    if modules.is_empty() {
                        println!("No modules registered.");
                    } else {
                        for m in modules {
                            println!(
                                "{:<26} [{}] {} — {}",
                                m.id, m.provider, m.name, m.description
                            );
                        }
                    }
                } else {
                    print_response(resp)?;
                }
            }
        },
        Commands::Overlay { action } => match action {
            OverlayAction::List { json } => {
                let resp = send_request(&pipe, IpcRequest::ListOverlays, token).await?;
                if json {
                    println!("{}", serde_json::to_string_pretty(&resp)?);
                } else if let IpcResponse::Overlays {
                    overlays,
                    active_lock,
                } = resp
                {
                    if overlays.is_empty() {
                        println!("No spatial overlays registered.");
                    } else {
                        println!("Registered Spatial Overlays ({}):", overlays.len());
                        for ov in overlays {
                            let active = active_lock.iter().any(|id| id == &ov.id);
                            println!(
                                "  {:<24} [{:<6}] [{}]  {} (by {})",
                                ov.id,
                                ov.surface.as_str(),
                                if active { "ACTIVE" } else { "OFF" },
                                ov.name,
                                ov.provider
                            );
                        }
                    }
                } else {
                    print_response(resp)?;
                }
            }
            OverlayAction::Enable { id } => {
                if !cfg.surfaces.lock_overlays.iter().any(|x| x == &id) {
                    cfg.surfaces.lock_overlays.push(id.clone());
                    cfg.save(config_path)?;
                }
                if let Ok(resp) = send_request(&pipe, IpcRequest::ReloadConfig, token).await {
                    print_response(resp)?;
                } else {
                    println!(
                        "Enabled Lock Screen overlay `{id}` in {}",
                        config_path.display()
                    );
                }
            }
            OverlayAction::Disable { id } => {
                cfg.surfaces.lock_overlays.retain(|x| x != &id);
                cfg.save(config_path)?;
                if let Ok(resp) = send_request(&pipe, IpcRequest::ReloadConfig, token).await {
                    print_response(resp)?;
                } else {
                    println!(
                        "Disabled Lock Screen overlay `{id}` in {}",
                        config_path.display()
                    );
                }
            }
        },
        Commands::Geometry { json } => {
            let resp = send_request(&pipe, IpcRequest::GetGeometry, token).await?;
            if json {
                println!("{}", serde_json::to_string_pretty(&resp)?);
            } else if let IpcResponse::Geometry { surfaces } = resp {
                if surfaces.is_empty() {
                    println!(
                        "No live surface geometry reported yet (open Lock/Preview or a Panel first)."
                    );
                } else {
                    for s in surfaces {
                        println!(
                            "Surface: {} @ {} ({:.0}x{:.0})",
                            s.surface, s.monitor, s.viewport_width, s.viewport_height
                        );
                        for a in s.anchors {
                            println!(
                                "  {:<28} [{:<8}]  x={:<5.0} y={:<5.0} w={:<5.0} h={:<5.0}",
                                a.id, a.kind, a.x, a.y, a.width, a.height
                            );
                        }
                    }
                }
            } else {
                print_response(resp)?;
            }
        }
        Commands::Plugin { action } => match action {
            PluginAction::Dir => {
                let dir = config_path
                    .parent()
                    .map(|d| d.join("plugins"))
                    .unwrap_or_else(|| PathBuf::from("plugins"));
                let _ = std::fs::create_dir_all(&dir);
                println!("{}", dir.display());
            }
            PluginAction::List => {
                let resp = send_request(&pipe, IpcRequest::ListPlugins, token).await?;
                if let IpcResponse::Plugins { plugins } = resp {
                    if plugins.is_empty() {
                        println!("No plugins discovered.");
                    } else {
                        for p in plugins {
                            let controls_summary = if p.controls.is_empty() {
                                String::new()
                            } else {
                                let names: Vec<String> = p
                                    .controls
                                    .iter()
                                    .map(|c| format!("{}({}/{})", c.id, c.namespace, c.entry_key))
                                    .collect();
                                format!(" · controls=[{}]", names.join(", "))
                            };
                            let opt_summary = if p.optional_permissions.is_empty() {
                                String::new()
                            } else {
                                let opts: Vec<&str> = p
                                    .optional_permissions
                                    .iter()
                                    .map(|perm| perm.as_str())
                                    .collect();
                                let grants: Vec<&str> = p
                                    .granted_permissions
                                    .iter()
                                    .map(|perm| perm.as_str())
                                    .collect();
                                format!(
                                    " · optional=[{}] · granted=[{}]",
                                    opts.join(","),
                                    grants.join(",")
                                )
                            };
                            println!(
                                "{:<18} [{:?}] v{} · perms={:?} · layouts={:?}{}{}",
                                p.id,
                                p.state,
                                p.version,
                                p.permissions,
                                p.provided_layouts,
                                opt_summary,
                                controls_summary
                            );
                            if let Some(err) = p.last_error {
                                println!("  last_error: {err}");
                            }
                        }
                    }
                } else {
                    print_response(resp)?;
                }
            }
            PluginAction::Enable { id } => {
                cfg.plugins.disabled.retain(|x| x != &id);
                cfg.save(config_path)?;
                let resp = send_request(
                    &pipe,
                    IpcRequest::PluginAction {
                        id,
                        action: PluginActionKind::Enable,
                    },
                    token,
                )
                .await?;
                print_response(resp)?;
            }
            PluginAction::Disable { id } => {
                if !cfg.plugins.disabled.contains(&id) {
                    cfg.plugins.disabled.push(id.clone());
                    cfg.save(config_path)?;
                }
                let resp = send_request(
                    &pipe,
                    IpcRequest::PluginAction {
                        id,
                        action: PluginActionKind::Disable,
                    },
                    token,
                )
                .await?;
                print_response(resp)?;
            }
            PluginAction::Restart { id } => {
                let resp = send_request(
                    &pipe,
                    IpcRequest::PluginAction {
                        id,
                        action: PluginActionKind::Restart,
                    },
                    token,
                )
                .await?;
                print_response(resp)?;
            }
            PluginAction::Grant { id, permission } => {
                let perm = PluginPermission::parse(&permission).ok_or_else(|| {
                    anyhow::anyhow!(
                        "unknown permission `{permission}` (valid: panel.control, panel.manage, bus.publish, bus.subscribe, layout.provide, theme.provide, session.lock, session.keep_awake, display.wake)"
                    )
                })?;
                cfg.plugins.set_grant(&id, perm, true);
                cfg.save(config_path)?;
                match send_request(
                    &pipe,
                    IpcRequest::SetPluginGrant {
                        plugin_id: id.clone(),
                        permission: perm,
                        granted: true,
                    },
                    token,
                )
                .await
                {
                    Ok(resp) => print_response(resp)?,
                    Err(_) => println!(
                        "OK: saved grant `{}` for plugin `{id}` in {}",
                        perm.as_str(),
                        config_path.display()
                    ),
                }
            }
            PluginAction::Revoke { id, permission } => {
                let perm = PluginPermission::parse(&permission)
                    .ok_or_else(|| anyhow::anyhow!("unknown permission `{permission}`"))?;
                cfg.plugins.set_grant(&id, perm, false);
                cfg.save(config_path)?;
                match send_request(
                    &pipe,
                    IpcRequest::SetPluginGrant {
                        plugin_id: id.clone(),
                        permission: perm,
                        granted: false,
                    },
                    token,
                )
                .await
                {
                    Ok(resp) => print_response(resp)?,
                    Err(_) => println!(
                        "OK: revoked `{}` for plugin `{id}` in {}",
                        perm.as_str(),
                        config_path.display()
                    ),
                }
            }
        },
        Commands::Channel { action } => match action {
            ChannelAction::Publish {
                namespace,
                key,
                value,
                file,
                ttl,
                persist,
            } => {
                let raw_val = if let Some(path) = file {
                    std::fs::read_to_string(&path)
                        .with_context(|| format!("failed to read {}", path.display()))?
                } else if let Some(v) = value {
                    v
                } else {
                    bail!("provide either <VALUE> or --file <PATH>");
                };
                let parsed: serde_json::Value =
                    serde_json::from_str(&raw_val).unwrap_or(serde_json::Value::String(raw_val));
                let resp = send_request(
                    &pipe,
                    IpcRequest::PublishChannel {
                        entry: ChannelEntry {
                            namespace,
                            key,
                            value: parsed,
                            ttl_secs: ttl,
                            updated_at: Utc::now(),
                            persist,
                        },
                    },
                    token,
                )
                .await?;
                print_response(resp)?;
            }
            ChannelAction::Remove { namespace, key } => {
                let resp = send_request(&pipe, IpcRequest::RemoveChannel { namespace, key }, token)
                    .await?;
                print_response(resp)?;
            }
        },
        Commands::Stage { action } => match action {
            StageAction::Push {
                key,
                namespace,
                title,
                text,
                subtitle,
                badge,
                tone,
                sparkline,
                lines,
                priority,
                spotlight,
                ttl,
            } => {
                let spark_vals: Vec<f32> = sparkline
                    .as_deref()
                    .unwrap_or("")
                    .split(',')
                    .filter_map(|s| s.trim().parse::<f32>().ok())
                    .collect();
                let mut payload = serde_json::Map::new();
                payload.insert("title".into(), serde_json::Value::String(title));
                payload.insert("badge".into(), serde_json::Value::String(badge));
                payload.insert("tone".into(), serde_json::Value::String(tone));
                payload.insert("priority".into(), serde_json::json!(priority));
                payload.insert("spotlight".into(), serde_json::Value::Bool(spotlight));
                if let Some(t) = text {
                    payload.insert("text".into(), serde_json::Value::String(t));
                }
                if let Some(sub) = subtitle {
                    payload.insert("subtitle".into(), serde_json::Value::String(sub));
                }
                if !spark_vals.is_empty() {
                    payload.insert("sparkline".into(), serde_json::json!(spark_vals));
                }
                if !lines.is_empty() {
                    payload.insert("lines".into(), serde_json::json!(lines));
                }
                let ttl_secs = ttl.filter(|&s| s > 0);
                let ns = if namespace.trim().is_empty() {
                    "stage".to_string()
                } else {
                    namespace.trim().to_string()
                };
                let resp = send_request(
                    &pipe,
                    IpcRequest::PublishChannel {
                        entry: ChannelEntry {
                            namespace: ns,
                            key,
                            value: serde_json::Value::Object(payload),
                            ttl_secs,
                            updated_at: Utc::now(),
                            persist: false,
                        },
                    },
                    token,
                )
                .await?;
                print_response(resp)?;
            }
            StageAction::Card {
                key,
                file,
                title,
                badge,
                tone,
                priority,
                ttl,
            } => {
                let raw = std::fs::read_to_string(&file)
                    .with_context(|| format!("failed to read {}", file.display()))?;
                let node: veil_protocol::LayoutNode = serde_json::from_str(&raw)
                    .with_context(|| format!("invalid LayoutNode JSON in {}", file.display()))?;
                let payload = serde_json::json!({
                    "title": title.unwrap_or_else(|| key.to_uppercase()),
                    "badge": badge,
                    "tone": tone,
                    "priority": priority,
                    "node": node,
                });
                let ttl_secs = ttl.filter(|&s| s > 0);
                let resp = send_request(
                    &pipe,
                    IpcRequest::PublishChannel {
                        entry: ChannelEntry {
                            namespace: "stage".into(),
                            key,
                            value: payload,
                            ttl_secs,
                            updated_at: Utc::now(),
                            persist: false,
                        },
                    },
                    token,
                )
                .await?;
                print_response(resp)?;
            }
            StageAction::Clear { key } => {
                let resp = send_request(
                    &pipe,
                    IpcRequest::RemoveChannel {
                        namespace: "stage".into(),
                        key,
                    },
                    token,
                )
                .await?;
                print_response(resp)?;
            }
        },
        Commands::Status { json } => {
            let resp = send_request(&pipe, IpcRequest::GetStatus, token).await?;
            if json {
                println!("{}", serde_json::to_string_pretty(&resp)?);
            } else if let IpcResponse::Status { status } = resp {
                println!(
                    "Veil v{} (protocol v{})",
                    status.version, status.protocol_version
                );
                println!(
                    "  Locked:           {} ({:?})",
                    status.locked, status.lock_mode
                );
                if status.rdp_lock_suspended || status.desktop_session != "console" {
                    println!(
                        "  Desktop Session:  {} (rdp_lock_yielded={})",
                        status.desktop_session, status.rdp_lock_suspended
                    );
                }
                println!("  Keep-Awake:       {}", status.keep_awake);
                println!("  Watchdog Armed:   {}", status.watchdog_armed);
                println!(
                    "  Panels:           {} visible · {} total",
                    status.panels_visible, status.panels_total
                );
                println!("  Monitors:         {}", status.monitors);
                for m in &status.monitor_roles {
                    println!(
                        "    - {:<14} role={:<9} layout={}",
                        m.name, m.role, m.layout
                    );
                }
                println!(
                    "  Bus:              {} active agent(s) ({} alert) · {} widget(s) · {} custom channel(s)",
                    status.active_agents,
                    status.attention_count,
                    status.widget_count,
                    status.channel_namespaces
                );
                println!(
                    "  Microkernel:      {} active plugin(s) · {} registered layout(s)",
                    status.active_plugins, status.registered_layouts
                );
                println!(
                    "  Lock Layouts:     primary={} | secondary={}",
                    status.active_layouts.lock_primary, status.active_layouts.lock_secondary
                );
                println!(
                    "  Capabilities:     {} (ghost_capture={}, cua_split={}, panels={}, bottom_layer={})",
                    status.capabilities.platform,
                    status.capabilities.ghost_capture_exclusion,
                    status.capabilities.human_vs_agent_input_split,
                    status.capabilities.panel_surfaces,
                    status.capabilities.panel_bottom_layer
                );
            } else {
                print_response(resp)?;
            }
        }
        Commands::Report(args) => {
            let agent = AgentReport {
                id: args.id,
                title: args.title,
                source: args.source.or_else(|| Some("cli".into())),
                status: args.status.into(),
                progress: args.progress,
                step: args.step,
                tags: args.tags,
                ttl_secs: args.ttl,
                owner_pid: args.owner_pid,
                pinned: args.pin,
                started_at: Utc::now(),
                updated_at: Utc::now(),
            };
            let resp = send_request(&pipe, IpcRequest::UpsertAgent { agent }, token).await?;
            print_response(resp)?;
        }
        Commands::Hook {
            source,
            title,
            event,
            owner_pid,
            stdout_json,
            payload_flag,
            payload_positional,
        } => {
            hook::run_hook(
                &pipe,
                token,
                source,
                title,
                event,
                owner_pid,
                stdout_json,
                payload_flag.or(payload_positional),
            )
            .await;
        }
        Commands::Agent { action } => {
            let req = match action {
                AgentAction::Remove { id } => IpcRequest::RemoveAgent { id },
                AgentAction::Clear { all: true } => IpcRequest::ClearAllAgents,
                AgentAction::Clear { all: false } => IpcRequest::ClearCompletedAgents,
            };
            let resp = send_request(&pipe, req, token).await?;
            print_response(resp)?;
        }
        Commands::Widget { action } => {
            let req = match action {
                WidgetAction::Set {
                    id,
                    label,
                    value,
                    subtext,
                    progress,
                    tone,
                    priority,
                    ttl,
                } => IpcRequest::UpsertWidget {
                    widget: WidgetItem {
                        id,
                        label,
                        value,
                        subtext,
                        progress,
                        tone: tone.into(),
                        priority,
                        ttl_secs: ttl,
                        updated_at: Utc::now(),
                    },
                },
                WidgetAction::Remove { id } => IpcRequest::RemoveWidget { id },
            };
            let resp = send_request(&pipe, req, token).await?;
            print_response(resp)?;
        }
        Commands::Log {
            action,
            source,
            level,
            message,
        } => {
            let req = match action {
                Some(LogAction::Clear) => IpcRequest::ClearLogs,
                None => {
                    let msg = message.context("provide a log message or `veil log clear`")?;
                    IpcRequest::PushLog {
                        entry: LogEntry {
                            timestamp: Utc::now(),
                            source,
                            level: level.into(),
                            message: msg,
                        },
                    }
                }
            };
            let resp = send_request(&pipe, req, token).await?;
            print_response(resp)?;
        }
        Commands::Passwd { password } => {
            let pass = match password {
                Some(p) => p,
                None => {
                    let p1 = prompt_line("New Veil lock password: ")?;
                    let p2 = prompt_line("Confirm password: ")?;
                    if p1 != p2 {
                        bail!("passwords do not match");
                    }
                    p1
                }
            };
            let hash = hash_password(&pass)?;
            cfg.security.password_hash = Some(hash);
            cfg.save(config_path)?;
            println!("Password updated in {}", config_path.display());
            if let Ok(resp) = send_request(&pipe, IpcRequest::ReloadConfig, token).await {
                let _ = print_response(resp);
            }
        }
        Commands::Config { action } => match action {
            ConfigAction::Path => println!("{}", config_path.display()),
            ConfigAction::Show => println!("{}", toml::to_string_pretty(&cfg)?),
            ConfigAction::Reload => {
                let resp = send_request(&pipe, IpcRequest::ReloadConfig, token).await?;
                print_response(resp)?;
            }
            ConfigAction::Set { key, value } => {
                let updated = apply_config_set(&cfg, &key, &value)?;
                updated.save(config_path)?;
                println!("Updated `{key}` in {}", config_path.display());
                if let Ok(resp) = send_request(&pipe, IpcRequest::ReloadConfig, token).await {
                    let _ = print_response(resp);
                }
            }
            ConfigAction::ExportTheme { preset } => {
                let theme = VeilTheme::resolve(&preset, None);
                let content = toml::to_string_pretty(&theme)?;
                std::fs::write(theme_path, content)?;
                println!("Exported `{preset}` theme to {}", theme_path.display());
            }
        },
        Commands::Demo { clear } => {
            if clear {
                let removed = clear_demo_data_cli(&pipe, token).await?;
                println!("OK: cleared {removed} demo entries (live telemetry untouched).");
            } else {
                push_demo_data(&pipe, token).await?;
                println!(
                    "Demo agents, widgets, custom channels, and logs pushed to Veil (TTL 5m; run `veil demo --clear` to remove early)."
                );
            }
        }
        Commands::Doctor { verify_watchdog } => {
            run_doctor(&cfg, config_path, verify_watchdog).await?;
        }
        Commands::Capture {
            surface,
            secondary,
            id,
            raw,
            no_watermark,
            no_clipboard,
            out,
            no_save,
        } => {
            let resolved_out = out.map(|dest| {
                if dest.is_relative() {
                    std::env::current_dir()
                        .map(|cwd| cwd.join(&dest))
                        .unwrap_or(dest)
                } else {
                    dest
                }
            });
            let save = resolved_out.is_some() || !no_save;
            let resp = send_request(
                &pipe,
                IpcRequest::CaptureSurface {
                    surface: surface.into(),
                    secondary,
                    instance_id: id,
                    card_style: !raw,
                    watermark: !no_watermark,
                    copy_to_clipboard: !no_clipboard,
                    save,
                    out_path: resolved_out.as_ref().map(|p| p.display().to_string()),
                },
                token,
            )
            .await?;

            match resp {
                IpcResponse::CaptureResult {
                    path,
                    width,
                    height,
                    rendered_at,
                    copied_to_clipboard,
                } => {
                    let clip_tag = if copied_to_clipboard {
                        "clipboard=copied"
                    } else {
                        "clipboard=off"
                    };
                    if let Some(dest) = resolved_out {
                        // Newer daemons write directly to `dest` and log the real path.
                        // Keep a fallback copy+remove only when talking to an older daemon.
                        if !path.is_empty() && std::path::Path::new(&path) != dest.as_path() {
                            if let Some(parent) = dest.parent()
                                && !parent.as_os_str().is_empty()
                            {
                                let _ = std::fs::create_dir_all(parent);
                            }
                            std::fs::copy(&path, &dest).with_context(|| {
                                format!("failed to copy shot to {}", dest.display())
                            })?;
                            let _ = std::fs::remove_file(&path);
                        }
                        println!(
                            "OK: {} ({width}x{height}, rendered {rendered_at}, {clip_tag})",
                            dest.display()
                        );
                    } else if !save {
                        if !path.is_empty() {
                            let _ = std::fs::remove_file(&path);
                        }
                        println!(
                            "OK: not saved ({width}x{height}, rendered {rendered_at}, {clip_tag})"
                        );
                    } else {
                        println!(
                            "OK: {path} ({width}x{height}, rendered {rendered_at}, {clip_tag})"
                        );
                    }
                }
                IpcResponse::Error { code, message } => {
                    bail!("daemon error [{code}]: {message}");
                }
                other => print_response(other)?,
            }
        }
        Commands::Panel { action } => match action {
            PanelAction::List { json } => {
                let resp = send_request(&pipe, IpcRequest::ListPanels, token).await?;
                if json {
                    println!("{}", serde_json::to_string_pretty(&resp)?);
                } else if let IpcResponse::Panels { panels } = resp {
                    if panels.is_empty() {
                        println!("No panels configured.");
                    } else {
                        for p in panels {
                            let state = if p.visible { "VISIBLE" } else { "HIDDEN" };
                            let mods: Vec<String> = p
                                .spec
                                .modules
                                .iter()
                                .filter(|m| m.enabled)
                                .map(|m| {
                                    let mut tag = m.id.clone();
                                    if let Some(kf) =
                                        m.scope.key_filter.as_deref().filter(|s| !s.is_empty())
                                    {
                                        tag.push_str(&format!("[key={kf}]"));
                                    }
                                    if let Some(ns) =
                                        m.scope.namespace.as_deref().filter(|s| !s.is_empty())
                                    {
                                        tag.push_str(&format!("[ns={ns}]"));
                                    }
                                    if let Some(aid) =
                                        m.scope.agent_id_prefix.as_deref().filter(|s| !s.is_empty())
                                    {
                                        tag.push_str(&format!("[agent={aid}]"));
                                    }
                                    tag
                                })
                                .collect();
                            let kind = if p.spec.ephemeral { "TEMP" } else { "USER" };
                            println!(
                                "{:<16} [{:<4}] [{:<7}] z={:<7} vis={:<11} {}x{} · {} · modules=[{}]",
                                p.spec.id,
                                kind,
                                state,
                                p.effective_z.as_str(),
                                p.spec.visibility.as_str(),
                                p.spec.width,
                                p.spec.height,
                                p.spec.title,
                                mods.join(", ")
                            );
                        }
                    }
                } else {
                    print_response(resp)?;
                }
            }
            act @ (PanelAction::Add(_) | PanelAction::Push(_)) => {
                let (args, forced_ephemeral) = match act {
                    PanelAction::Add(a) => (a, false),
                    PanelAction::Push(a) => (a, true),
                    _ => unreachable!(),
                };
                let PanelAddArgs {
                    id,
                    title,
                    z_order,
                    visibility,
                    promote,
                    demote_after,
                    hotkey,
                    layout,
                    modules,
                    scope_namespace,
                    scope_key,
                    scope_agent_id,
                    scope_agent_source,
                    scope_agent_tag,
                    scope_widget,
                    x,
                    y,
                    width,
                    height,
                    click_through,
                    opacity,
                    ephemeral,
                    ttl,
                } = *args;
                let display_title = title.unwrap_or_else(|| id.clone());
                let mut spec = PanelSpec::new(&id, &display_title);
                if let Some(l) = layout {
                    spec.layout = l;
                }
                if let Some(z) = z_order {
                    spec.base_z = parse_panel_z(&z)?;
                }
                if let Some(v) = visibility {
                    spec.visibility = match v.trim().to_ascii_lowercase().as_str() {
                        "manual" => PanelVisibility::Manual,
                        "always" => PanelVisibility::Always,
                        "on_activity" | "on-activity" | "auto" => PanelVisibility::OnActivity,
                        other => bail!(
                            "invalid visibility `{other}` (expected manual|always|on_activity)"
                        ),
                    };
                }
                if let Some(p_list) = promote {
                    spec.promote_on = p_list
                        .split(',')
                        .filter(|s| !s.trim().is_empty())
                        .map(|s| match s.trim().to_ascii_lowercase().as_str() {
                            "attention" => Ok(PanelPromoteTrigger::Attention),
                            "failed" => Ok(PanelPromoteTrigger::Failed),
                            "spotlight" => Ok(PanelPromoteTrigger::Spotlight),
                            "any" | "any_activity" | "any-activity" => {
                                Ok(PanelPromoteTrigger::AnyActivity)
                            }
                            other => bail!(
                                "invalid promote trigger `{other}` (expected attention|failed|spotlight|any_activity)"
                            ),
                        })
                        .collect::<Result<Vec<_>>>()?;
                }
                if let Some(d) = demote_after {
                    spec.demote_after_secs = d;
                }
                if let Some(hk) = hotkey {
                    let trimmed = hk.trim();
                    spec.hotkey = if trimmed.is_empty() || trimmed.eq_ignore_ascii_case("none") {
                        None
                    } else {
                        Some(trimmed.to_string())
                    };
                }
                let scope = ModuleScope {
                    title: None,
                    namespace: scope_namespace,
                    key_filter: scope_key,
                    agent_source: scope_agent_source,
                    agent_id_prefix: scope_agent_id,
                    agent_tag: scope_agent_tag,
                    widget_id_prefix: scope_widget,
                };
                if !modules.is_empty() {
                    spec.modules = modules
                        .into_iter()
                        .enumerate()
                        .map(|(i, mid)| PanelModuleSpec {
                            id: mid.clone(),
                            enabled: true,
                            slot_id: (i > 0).then(|| format!("{mid}#{}", i + 1)),
                            scope: scope.clone(),
                        })
                        .collect();
                } else if !scope.is_empty() {
                    for m in &mut spec.modules {
                        m.scope = scope.clone();
                    }
                }
                if let Some(vx) = x {
                    spec.x = Some(vx);
                }
                if let Some(vy) = y {
                    spec.y = Some(vy);
                }
                if let Some(vw) = width {
                    spec.width = vw;
                }
                if let Some(vh) = height {
                    spec.height = vh;
                }
                if let Some(ct) = click_through {
                    spec.click_through = ct;
                }
                if let Some(op) = opacity {
                    spec.opacity = op;
                }
                spec.ephemeral = forced_ephemeral || ephemeral || ttl.is_some();
                spec.ttl_secs = if forced_ephemeral {
                    ttl.or(Some(300))
                } else {
                    ttl
                };

                if !spec.ephemeral {
                    let norm = spec.clone().normalized();
                    if let Some(existing) = cfg.surfaces.panels.iter_mut().find(|p| p.id == norm.id)
                    {
                        *existing = norm;
                    } else {
                        cfg.surfaces.panels.push(norm);
                    }
                    cfg.save(config_path)?;
                }
                let resp =
                    send_request(&pipe, IpcRequest::UpsertPanel { panel: spec }, token).await?;
                print_response(resp)?;
            }
            PanelAction::Clear => {
                let resp = send_request(&pipe, IpcRequest::ClearEphemeralPanels, token).await?;
                print_response(resp)?;
            }
            PanelAction::Remove { id } => {
                if !cfg.surfaces.panels.is_empty() {
                    let target = id.trim().to_ascii_lowercase();
                    cfg.surfaces.panels.retain(|p| p.id != target);
                    cfg.save(config_path)?;
                }
                let resp = send_request(&pipe, IpcRequest::RemovePanel { id }, token).await?;
                print_response(resp)?;
            }
            PanelAction::Show { id } => {
                let resp = send_request(
                    &pipe,
                    IpcRequest::ControlPanel {
                        id,
                        patch: PanelControlPatch {
                            enabled: Some(true),
                            visible: Some(true),
                            ..Default::default()
                        },
                    },
                    token,
                )
                .await?;
                print_response(resp)?;
            }
            PanelAction::Hide { id } => {
                let resp = send_request(
                    &pipe,
                    IpcRequest::ControlPanel {
                        id,
                        patch: PanelControlPatch {
                            enabled: Some(false),
                            visible: Some(false),
                            ..Default::default()
                        },
                    },
                    token,
                )
                .await?;
                print_response(resp)?;
            }
            PanelAction::ZOrder {
                id,
                z_order,
                duration,
            } => {
                let z = parse_panel_z(&z_order)?;
                let resp = send_request(
                    &pipe,
                    IpcRequest::ControlPanel {
                        id,
                        patch: PanelControlPatch {
                            z_order: Some(z),
                            duration_secs: duration,
                            ..Default::default()
                        },
                    },
                    token,
                )
                .await?;
                print_response(resp)?;
            }
            PanelAction::Move {
                id,
                x,
                y,
                width,
                height,
            } => {
                let resp = send_request(
                    &pipe,
                    IpcRequest::ControlPanel {
                        id,
                        patch: PanelControlPatch {
                            x,
                            y,
                            width,
                            height,
                            ..Default::default()
                        },
                    },
                    token,
                )
                .await?;
                print_response(resp)?;
            }
        },
        Commands::Quit => {
            let resp = send_request(&pipe, IpcRequest::Shutdown, token.clone()).await?;
            let ok = matches!(resp, IpcResponse::Ok { .. });
            print_response(resp)?;
            if ok {
                // Wait for the daemon's IPC pipe to close so an immediate restart (`veil quit && veil`)
                // never races the single-instance guard against the exiting process.
                for _ in 0..30 {
                    tokio::time::sleep(std::time::Duration::from_millis(100)).await;
                    if send_request(&pipe, IpcRequest::Ping, token.clone())
                        .await
                        .is_err()
                    {
                        break;
                    }
                }
            }
        }
        Commands::Diag { test } => run_diag(&test)?,
    }

    Ok(())
}

async fn push_demo_data(pipe: &str, token: Option<String>) -> Result<()> {
    let agents = [
        AgentReport {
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
        },
        AgentReport {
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
        },
        AgentReport {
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
        },
    ];

    for agent in agents {
        let _ = send_request(pipe, IpcRequest::UpsertAgent { agent }, token.clone()).await?;
    }

    let widgets = [
        WidgetItem {
            id: "gpu-vram".into(),
            label: "GPU VRAM".into(),
            value: "14.2 / 24 GB".into(),
            subtext: Some("Local LLM + CUA Vision".into()),
            progress: Some(59.2),
            tone: WidgetTone::Info,
            priority: 20,
            ttl_secs: Some(300),
            updated_at: Utc::now(),
        },
        WidgetItem {
            id: "tokens".into(),
            label: "SESSION TOKENS".into(),
            value: "184.2k".into(),
            subtext: Some("Est. $0.42".into()),
            progress: None,
            tone: WidgetTone::Success,
            priority: 10,
            ttl_secs: Some(300),
            updated_at: Utc::now(),
        },
    ];

    for widget in widgets {
        let _ = send_request(pipe, IpcRequest::UpsertWidget { widget }, token.clone()).await?;
    }

    let _ = send_request(
        pipe,
        IpcRequest::PublishChannel {
            entry: ChannelEntry {
                namespace: "agent-radar".into(),
                key: "demo_status".into(),
                value: serde_json::json!("active"),
                ttl_secs: Some(300),
                updated_at: Utc::now(),
                persist: false,
            },
        },
        token.clone(),
    )
    .await?;

    let _ = send_request(
        pipe,
        IpcRequest::PushLog {
            entry: LogEntry {
                timestamp: Utc::now(),
                source: "cua-browser-1".into(),
                level: LogLevel::Warn,
                message: "Paused before clicking Submit Order; awaiting human approval".into(),
            },
        },
        token,
    )
    .await?;

    Ok(())
}

async fn clear_demo_data_cli(pipe: &str, token: Option<String>) -> Result<usize> {
    let mut removed = 0usize;
    for id in ["claude-code-1", "cua-browser-1", "index-sync"] {
        if matches!(
            send_request(
                pipe,
                IpcRequest::RemoveAgent { id: id.into() },
                token.clone()
            )
            .await?,
            IpcResponse::Ok { .. }
        ) {
            removed += 1;
        }
    }
    for id in ["gpu-vram", "tokens"] {
        if matches!(
            send_request(
                pipe,
                IpcRequest::RemoveWidget { id: id.into() },
                token.clone()
            )
            .await?,
            IpcResponse::Ok { .. }
        ) {
            removed += 1;
        }
    }
    for key in ["demo_status", "host_cpu"] {
        if matches!(
            send_request(
                pipe,
                IpcRequest::RemoveChannel {
                    namespace: "agent-radar".into(),
                    key: key.into(),
                },
                token.clone(),
            )
            .await?,
            IpcResponse::Ok { .. }
        ) {
            removed += 1;
        }
    }
    Ok(removed)
}

/// Apply a schema-validated scalar mutation (`<section>.<field> <value>`) to `VeilConfig`.
/// Rejects unknown sections/keys and invalid value types before saving.
fn apply_config_set(cfg: &VeilConfig, dotted_key: &str, raw_value: &str) -> Result<VeilConfig> {
    let Some((section, field)) = dotted_key.split_once('.') else {
        bail!("key must be in `<section>.<field>` format (e.g. `display.pulse_interval_mins`)");
    };
    if field.contains('.') {
        bail!(
            "nested tables/arrays like `{dotted_key}` should be edited directly in config.toml (`veil config path`)"
        );
    }
    let mut doc = toml::Value::try_from(cfg).context("failed to serialize current config")?;
    let root = doc
        .as_table_mut()
        .context("config root is not a TOML table")?;
    let Some(sec_val) = root.get_mut(section) else {
        let mut secs: Vec<&str> = root.keys().map(String::as_str).collect();
        secs.sort();
        bail!(
            "unknown config section `{section}` (available: {})",
            secs.join(", ")
        );
    };
    let sec_table = sec_val
        .as_table_mut()
        .with_context(|| format!("section `{section}` is not a table"))?;

    // Build default schema table to also recognize Option<T> fields whose current value is None
    // (TOML omits None fields on serialization).
    let existing = sec_table.get(field).cloned();
    if existing.is_none() {
        let optional_allowed = matches!(
            (section, field),
            ("security", "password_hash") | ("ipc", "auth_token")
        );
        if !optional_allowed {
            let mut keys: Vec<&str> = sec_table.keys().map(String::as_str).collect();
            keys.sort();
            bail!(
                "unknown key `{dotted_key}` (available in [{section}]: {})",
                keys.join(", ")
            );
        }
    }

    if matches!(
        existing,
        Some(toml::Value::Array(_) | toml::Value::Table(_))
    ) {
        bail!(
            "`{dotted_key}` is a list/table; edit it directly in config.toml (`veil config path`)"
        );
    }

    let trimmed = raw_value.trim();
    if trimmed.eq_ignore_ascii_case("none") || trimmed.eq_ignore_ascii_case("null") {
        sec_table.remove(field);
    } else {
        let new_val = match existing {
            Some(toml::Value::Boolean(_)) => {
                let b = trimmed.parse::<bool>().with_context(|| {
                    format!("`{dotted_key}` expects a boolean (`true` or `false`), got `{trimmed}`")
                })?;
                toml::Value::Boolean(b)
            }
            Some(toml::Value::Integer(_)) => {
                let n = trimmed.parse::<i64>().with_context(|| {
                    format!("`{dotted_key}` expects an integer, got `{trimmed}`")
                })?;
                toml::Value::Integer(n)
            }
            Some(toml::Value::Float(_)) => {
                let f = trimmed
                    .parse::<f64>()
                    .with_context(|| format!("`{dotted_key}` expects a float, got `{trimmed}`"))?;
                toml::Value::Float(f)
            }
            Some(toml::Value::String(_)) => toml::Value::String(raw_value.to_string()),
            None => toml::Value::String(raw_value.to_string()),
            _ => toml::Value::String(raw_value.to_string()),
        };
        sec_table.insert(field.to_string(), new_val);
    }

    let serialized = toml::to_string_pretty(&doc)?;
    let parsed: VeilConfig = toml::from_str(&serialized)
        .with_context(|| format!("invalid value `{raw_value}` for `{dotted_key}`"))?;
    Ok(parsed)
}

async fn run_doctor(cfg: &VeilConfig, config_path: &Path, verify_watchdog: bool) -> Result<()> {
    let backend = default_backend();
    let caps = backend.capabilities();
    let monitors = backend.list_monitors();

    println!("Veil Doctor · v{}", env!("CARGO_PKG_VERSION"));
    println!("--------------------------------------------------");
    println!("Config file:      {}", config_path.display());
    println!(
        "Password set:     {}",
        if cfg.security.password_hash.is_some() {
            "YES (Argon2id)"
        } else {
            "NO — run `veil passwd` before locking"
        }
    );
    println!("IPC endpoint:     {}", endpoint_path(&cfg.ipc.pipe_name));
    let autostart_os = match backend.query_launch_at_startup() {
        Ok(Some(cmd)) => format!("registered ({cmd})"),
        Ok(None) => "not registered".into(),
        Err(err) => format!("unavailable ({err})"),
    };
    println!(
        "Launch at login:  config={} · OS={}",
        cfg.general.launch_at_startup, autostart_os
    );

    let daemon_live = send_request(
        &cfg.ipc.pipe_name,
        IpcRequest::Ping,
        cfg.ipc.auth_token.clone(),
    )
    .await
    .is_ok();
    println!(
        "Daemon running:   {}",
        if daemon_live {
            "YES"
        } else {
            "NO (run `veil` to start)"
        }
    );

    println!("\nPlatform Capabilities ({}):", caps.platform);
    println!("  Keep-Awake:                {}", caps.keep_awake);
    println!(
        "  Ghost Capture Exclusion:   {}",
        caps.ghost_capture_exclusion
    );
    println!(
        "  Ghost Input Passthrough:   {}",
        caps.ghost_input_passthrough
    );
    println!(
        "  Human vs Agent Split:      {}",
        caps.human_vs_agent_input_split
    );
    println!(
        "  Secure Desktop Detection:  {}",
        caps.secure_desktop_detection
    );
    println!(
        "  OS Hard-Lock Fallback:     {}",
        caps.system_hard_lock_fallback
    );
    println!(
        "  Dual-Process Watchdog:     {}",
        caps.dual_process_watchdog
    );
    println!("  Multi-Instance Panels:     {}", caps.panel_surfaces);
    println!("  Panel Bottom Z-Layer:      {}", caps.panel_bottom_layer);

    println!("\nDetected Monitors ({}):", monitors.len());
    for m in &monitors {
        println!(
            "  [{}] {}  {}x{} @ ({}, {})  {:.0}% DPI{}",
            m.index,
            m.name,
            m.width,
            m.height,
            m.x,
            m.y,
            m.scale_factor * 100.0,
            if m.is_primary { "  [PRIMARY]" } else { "" }
        );
    }

    backend.set_keep_awake(false, false)?;
    println!("\nKeep-Awake API probe:      OK");
    println!(
        "Secure Desktop active now: {}",
        backend.is_secure_desktop_active()
    );

    if verify_watchdog {
        let gui_exe = find_gui_binary()?;
        println!(
            "GUI daemon binary:         {} ({})",
            gui_exe.display(),
            if gui_exe.is_file() { "OK" } else { "NOT FOUND" }
        );
    }

    Ok(())
}

fn parse_panel_z(raw: &str) -> Result<PanelZOrder> {
    match raw.trim().to_ascii_lowercase().as_str() {
        "topmost" | "top" => Ok(PanelZOrder::Topmost),
        "normal" => Ok(PanelZOrder::Normal),
        "bottom" => Ok(PanelZOrder::Bottom),
        other => bail!("invalid z-order `{other}` (expected topmost|normal|bottom)"),
    }
}

fn print_response(resp: IpcResponse) -> Result<()> {
    match resp {
        IpcResponse::Ok { message } => {
            println!("OK: {message}");
            Ok(())
        }
        IpcResponse::Pong {
            version,
            protocol_version,
        } => {
            println!("PONG: veil v{version} (protocol v{protocol_version})");
            Ok(())
        }
        IpcResponse::Error { code, message } => {
            bail!("daemon error [{code}]: {message}");
        }
        other => {
            println!("{}", serde_json::to_string_pretty(&other)?);
            Ok(())
        }
    }
}

/// Parse a declarative `LayoutDocument` from raw `.toml` / `.json` text.
fn parse_layout_document(raw: &str, ext: &str) -> Result<LayoutDocument> {
    if ext.eq_ignore_ascii_case("json") {
        serde_json::from_str(raw).context("invalid layout JSON")
    } else {
        toml::from_str(raw).context("invalid layout TOML")
    }
}

/// Read a declarative `LayoutDocument` from a local `.toml` / `.json` file.
fn load_layout_document(path: &Path) -> Result<LayoutDocument> {
    let raw = std::fs::read_to_string(path)
        .with_context(|| format!("failed to read layout file `{}`", path.display()))?;
    let ext = path
        .extension()
        .and_then(|e| e.to_str())
        .unwrap_or("")
        .to_ascii_lowercase();
    parse_layout_document(&raw, &ext)
        .with_context(|| format!("invalid layout document in `{}`", path.display()))
}

/// `builtin:*` IDs belong to Veil's compiled-in layouts and must never be shadowed.
fn validate_cli_layout_id(id: &str) -> Result<()> {
    let trimmed = id.trim();
    if trimmed.is_empty() {
        bail!("layout ID must not be empty");
    }
    if trimmed.to_ascii_lowercase().starts_with("builtin:") {
        bail!("`builtin:*` layout IDs are reserved for Veil's built-in layouts");
    }
    Ok(())
}

fn prompt_line(prompt: &str) -> Result<String> {
    print!("{prompt}");
    io::stdout().flush()?;
    let mut buf = String::new();
    io::stdin().read_line(&mut buf)?;
    Ok(buf.trim_end_matches(&['\r', '\n'][..]).to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cli_layout_registration_parses_documents_and_guards_builtin_ids() {
        assert!(validate_cli_layout_id("notice:panel").is_ok());
        assert!(validate_cli_layout_id("builtin:panel-default").is_err());
        assert!(validate_cli_layout_id("BUILTIN:panel-default").is_err());
        assert!(validate_cli_layout_id("   ").is_err());

        let toml_doc = parse_layout_document("[root]\ntype = \"column\"\n", "toml").unwrap();
        assert!(toml_doc.background.is_none());
        assert_eq!(toml_doc.padding, [24.0, 32.0]);

        let json_doc = parse_layout_document("{\"root\":{\"type\":\"column\"}}", "json").unwrap();
        assert_eq!(json_doc.root, toml_doc.root);

        assert!(parse_layout_document("not a layout document", "toml").is_err());
    }

    #[test]
    fn config_set_validates_keys_types_and_enums() {
        let cfg = VeilConfig::default();

        let cfg = apply_config_set(&cfg, "general.launch_at_startup", "true").unwrap();
        assert!(cfg.general.launch_at_startup);

        let cfg = apply_config_set(&cfg, "display.screen_care_mode", "soft_blackout").unwrap();
        assert_eq!(
            cfg.display.screen_care_mode,
            veil_core::ScreenCareMode::SoftBlackout
        );

        let cfg = apply_config_set(&cfg, "display.pulse_interval_mins", "10").unwrap();
        assert_eq!(cfg.display.pulse_interval_mins, 10);

        let cfg = apply_config_set(&cfg, "display.opacity", "0.92").unwrap();
        assert!((cfg.display.opacity - 0.92).abs() < 0.001);

        let cfg = apply_config_set(&cfg, "ipc.auth_token", "secret-token").unwrap();
        assert_eq!(cfg.ipc.auth_token.as_deref(), Some("secret-token"));
        let cfg = apply_config_set(&cfg, "ipc.auth_token", "none").unwrap();
        assert_eq!(cfg.ipc.auth_token, None);

        // Reject typos, invalid enum variants, wrong types, and array tables.
        let cfg = apply_config_set(&cfg, "security.rdp_session_policy", "unlock").unwrap();
        assert_eq!(
            cfg.security.rdp_session_policy,
            veil_core::RdpSessionPolicy::Unlock
        );
        let cfg = apply_config_set(&cfg, "security.rdp_session_policy", "suspend").unwrap();
        assert_eq!(
            cfg.security.rdp_session_policy,
            veil_core::RdpSessionPolicy::Suspend
        );
        assert!(apply_config_set(&cfg, "security.rdp_session_policy", "invalid").is_err());

        assert!(apply_config_set(&cfg, "display.blackout_mins", "5").is_err());
        assert!(apply_config_set(&cfg, "display.screen_care_mode", "invalid_mode").is_err());
        assert!(apply_config_set(&cfg, "display.pulse_interval_mins", "abc").is_err());
        assert!(apply_config_set(&cfg, "surfaces.lock_modules", "[]").is_err());
    }
}
