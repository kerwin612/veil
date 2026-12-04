//! Unified single-binary entry point for Veil:
//! - Default / `veil daemon`: Tray daemon + Named Pipe/HTTP telemetry server + Iced Ghost Lock UI
//! - `veil --watchdog ...`: Internal dual-process watchdog child
//! - `veil <subcommand>`: CLI for locking, password setup, agent telemetry, widgets, logs, and diagnostics

use anyhow::{Context, Result, bail};
use chrono::Utc;
use clap::{Args, Parser, Subcommand, ValueEnum};
use std::io::{self, Write};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use tracing::{error, info, warn};
use tracing_subscriber::EnvFilter;
use veil_core::{StateHub, VeilConfig, VeilTheme, hash_password};
use veil_ipc::{endpoint_path, send_request, serve_http, serve_ipc};
use veil_platform::default_backend;
use veil_protocol::{
    AgentReport, AgentStatus, IpcRequest, IpcResponse, LockMode, LogEntry, LogLevel, WidgetItem,
    WidgetTone,
};
use veil_ui::{DaemonRuntime, run_daemon};
use veil_watchdog::{ArmedWatchdog, run_watchdog_process};

#[derive(Parser, Debug)]
#[command(
    name = "veil",
    version,
    about = "Ghost-overlay lock screen and AI agent telemetry dashboard"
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
    /// Run the Veil background tray daemon, IPC/HTTP hub, and lock screen engine (default).
    Daemon {
        /// Engage the lock screen immediately upon startup.
        #[arg(long)]
        lock: bool,
        /// Override lock mode when using `--lock`.
        #[arg(long, value_enum)]
        mode: Option<CliLockMode>,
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
    /// Query live daemon status and OS Ghost Overlay capabilities.
    Status {
        #[arg(long)]
        json: bool,
    },
    /// Report or update an AI agent task card on the lock screen.
    Report(ReportArgs),
    /// Manage agent cards (`remove`, `clear`).
    Agent {
        #[command(subcommand)]
        action: AgentAction,
    },
    /// Manage custom telemetry widgets (`set`, `remove`).
    Widget {
        #[command(subcommand)]
        action: WidgetAction,
    },
    /// Push a log entry or clear the live activity log stream.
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
    /// Push sample Agent cards, widgets, and logs to preview the dashboard.
    Demo,
    /// Run environment, multi-monitor, Ghost Overlay, and Watchdog diagnostics.
    Doctor {
        /// Also verify dual-process Watchdog kill fallback using a safe dry-run marker.
        #[arg(long)]
        verify_watchdog: bool,
    },
    /// Gracefully shut down the unlocked Veil daemon.
    Quit,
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
    pin: bool,
}

#[derive(Subcommand, Debug)]
enum AgentAction {
    Remove { id: String },
    Clear,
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

    // Fast path: internal Watchdog child process (no logging noise, no UI runtime).
    if cli.watchdog {
        let parent_pid = cli.parent_pid.unwrap_or(0);
        let backend = default_backend();
        let code = run_watchdog_process(parent_pid, cli.dry_run_marker, backend);
        std::process::exit(code);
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
        None => start_daemon(config_path, theme_path, cfg, false, None),
        Some(Commands::Daemon { lock, mode }) => {
            start_daemon(config_path, theme_path, cfg, lock, mode.map(Into::into))
        }
        Some(cmd) => {
            let rt = tokio::runtime::Builder::new_current_thread()
                .enable_all()
                .build()?;
            rt.block_on(run_cli_command(cmd, &config_path, &theme_path, cfg))
        }
    }
}

fn init_logging() {
    let filter = EnvFilter::try_from_default_env().unwrap_or_else(|_| EnvFilter::new("veil=info"));
    let _ = tracing_subscriber::fmt()
        .with_env_filter(filter)
        .with_target(false)
        .try_init();
}

fn start_daemon(
    config_path: PathBuf,
    theme_path: PathBuf,
    cfg: VeilConfig,
    lock_immediately: bool,
    initial_lock_mode: Option<LockMode>,
) -> Result<()> {
    let backend = default_backend();
    let monitors = backend.list_monitors();
    let capabilities = backend.capabilities();

    let hub = StateHub::new(
        env!("CARGO_PKG_VERSION"),
        cfg.general.default_lock_mode,
        cfg.general.keep_awake_always,
        cfg.general.max_logs,
        cfg.general.default_agent_ttl_secs,
        capabilities,
    );
    hub.set_monitors(monitors.len());
    hub.push_log(LogEntry {
        timestamp: Utc::now(),
        source: "veil".into(),
        level: LogLevel::Info,
        message: format!(
            "Veil daemon started · IPC={} · HTTP={}",
            endpoint_path(&cfg.ipc.pipe_name),
            if cfg.ipc.http_enabled {
                cfg.ipc.http_bind.as_str()
            } else {
                "disabled"
            }
        ),
    });

    if cfg.security.password_hash.is_none() {
        warn!("no lock password configured yet — run `veil passwd` before locking");
    }

    // Spawn dedicated Tokio runtime for Named Pipe IPC + optional Loopback HTTP telemetry server.
    let ipc_hub = hub.clone();
    let pipe_name = cfg.ipc.pipe_name.clone();
    let http_enabled = cfg.ipc.http_enabled;
    let http_bind = cfg.ipc.http_bind.clone();
    let auth_token = cfg.ipc.auth_token.clone();
    let default_mode = cfg.general.default_lock_mode;

    std::thread::Builder::new()
        .name("veil-ipc-runtime".into())
        .spawn(move || {
            let rt = tokio::runtime::Builder::new_multi_thread()
                .worker_threads(2)
                .enable_all()
                .build()
                .expect("tokio runtime");

            rt.block_on(async move {
                let ipc_task = {
                    let hub = ipc_hub.clone();
                    let token = auth_token.clone();
                    tokio::spawn(async move {
                        if let Err(err) = serve_ipc(pipe_name, hub, default_mode, token).await {
                            error!(%err, "IPC server stopped");
                        }
                    })
                };

                let http_task = if http_enabled {
                    let hub = ipc_hub.clone();
                    let token = auth_token.clone();
                    Some(tokio::spawn(async move {
                        if let Err(err) = serve_http(http_bind, hub, default_mode, token).await {
                            error!(%err, "HTTP telemetry server stopped");
                        }
                    }))
                } else {
                    None
                };

                let _ = ipc_task.await;
                if let Some(t) = http_task {
                    let _ = t.await;
                }
            });
        })?;

    info!(
        config = %config_path.display(),
        monitors = monitors.len(),
        "launching Veil Iced daemon"
    );

    run_daemon(DaemonRuntime {
        config_path,
        theme_path,
        config: cfg,
        hub,
        backend,
        lock_immediately,
        initial_lock_mode,
    })
    .map_err(|e| anyhow::anyhow!("Iced daemon error: {e}"))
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
                    "  Locked:          {} ({:?})",
                    status.locked, status.lock_mode
                );
                println!("  Keep-Awake:      {}", status.keep_awake);
                println!("  Watchdog Armed:  {}", status.watchdog_armed);
                println!("  Monitors:        {}", status.monitors);
                println!(
                    "  Agents:          {} active ({} needing attention)",
                    status.active_agents, status.attention_count
                );
                println!("  Widgets:         {}", status.widget_count);
                println!("  Platform:        {}", status.capabilities.platform);
                println!(
                    "  Ghost Capture:   {}",
                    status.capabilities.ghost_capture_exclusion
                );
                println!(
                    "  CUA Input Split: {}",
                    status.capabilities.human_vs_agent_input_split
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
                pinned: args.pin,
                started_at: Utc::now(),
                updated_at: Utc::now(),
            };
            let resp = send_request(&pipe, IpcRequest::UpsertAgent { agent }, token).await?;
            print_response(resp)?;
        }
        Commands::Agent { action } => {
            let req = match action {
                AgentAction::Remove { id } => IpcRequest::RemoveAgent { id },
                AgentAction::Clear => IpcRequest::ClearCompletedAgents,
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
            ConfigAction::ExportTheme { preset } => {
                let theme = VeilTheme::resolve(&preset, None);
                let content = toml::to_string_pretty(&theme)?;
                std::fs::write(theme_path, content)?;
                println!("Exported `{preset}` theme to {}", theme_path.display());
            }
        },
        Commands::Demo => {
            push_demo_data(&pipe, token).await?;
            println!("Demo agents, widgets, and logs pushed to Veil.");
        }
        Commands::Doctor { verify_watchdog } => {
            run_doctor(&cfg, config_path, verify_watchdog).await?;
        }
        Commands::Quit => {
            let resp = send_request(&pipe, IpcRequest::Shutdown, token).await?;
            print_response(resp)?;
        }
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
            ttl_secs: Some(600),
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
            ttl_secs: None,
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
            ttl_secs: None,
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
            ttl_secs: None,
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
            ttl_secs: None,
            updated_at: Utc::now(),
        },
    ];

    for widget in widgets {
        let _ = send_request(pipe, IpcRequest::UpsertWidget { widget }, token.clone()).await?;
    }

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
    println!(
        "HTTP API:         {}",
        if cfg.ipc.http_enabled {
            cfg.ipc.http_bind.as_str()
        } else {
            "disabled"
        }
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

    println!("\nDetected Monitors ({}):", monitors.len());
    for m in &monitors {
        println!(
            "  [{}] {}  {}x{} @ ({}, {}){}",
            m.index,
            m.name,
            m.width,
            m.height,
            m.x,
            m.y,
            if m.is_primary { "  [PRIMARY]" } else { "" }
        );
    }

    // Verify keep-awake toggle call succeeds cleanly.
    backend.set_keep_awake(false, false)?;
    println!("\nKeep-Awake API probe:      OK");
    println!(
        "Secure Desktop active now: {}",
        backend.is_secure_desktop_active()
    );

    if verify_watchdog {
        let marker =
            std::env::temp_dir().join(format!("veil-doctor-wd-{}.tmp", std::process::id()));
        let _ = std::fs::remove_file(&marker);
        let wd = ArmedWatchdog::arm(Arc::clone(&backend), Some(&marker))?;
        wd.disarm();
        if marker.exists() {
            bail!("watchdog unexpectedly triggered during clean disarm");
        }
        println!("Watchdog clean disarm:     OK");
    }

    Ok(())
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

fn prompt_line(prompt: &str) -> Result<String> {
    print!("{prompt}");
    io::stdout().flush()?;
    let mut buf = String::new();
    io::stdin().read_line(&mut buf)?;
    Ok(buf.trim_end_matches(&['\r', '\n'][..]).to_string())
}
