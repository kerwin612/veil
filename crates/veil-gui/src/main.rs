#![cfg_attr(target_os = "windows", windows_subsystem = "windows")]

//! Veil GUI & Lock Screen Daemon (`veil-gui`):
//! - Tray daemon + Microkernel PluginHost + Native OS IPC Bus + 3-Surface Iced GPU engine
//! - `--watchdog ...`: Internal dual-process watchdog child

use anyhow::{Context, Result};
use chrono::Utc;
use clap::{Parser, Subcommand, ValueEnum};
use std::path::{Path, PathBuf};
use tracing::{error, info, warn};
use tracing_subscriber::EnvFilter;
use veil_core::{StateHub, VeilConfig};
use veil_ipc::{endpoint_path, remove_runtime_marker, send_request, serve_inbox, serve_ipc};
use veil_platform::default_backend;
use veil_plugin::PluginHost;
use veil_protocol::{IpcRequest, LockMode, LogEntry, LogLevel};
use veil_ui::{DaemonRuntime, run_daemon};
use veil_watchdog::run_watchdog_process;

#[derive(Parser, Debug)]
#[command(
    name = "veil-gui",
    version,
    about = "Veil native GPU daemon, system tray, and Ghost Lock Screen"
)]
struct GuiCli {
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

    /// Engage the lock screen immediately upon startup.
    #[arg(long)]
    lock: bool,

    /// Override lock mode when using `--lock`.
    #[arg(long, value_enum)]
    mode: Option<CliLockMode>,

    /// Start silently minimized in the system tray without opening the Control Center window.
    #[arg(long)]
    minimized: bool,

    /// Optional compatibility subcommand (`veil-gui daemon ...`).
    #[command(subcommand)]
    command: Option<GuiCommand>,
}

#[derive(Subcommand, Debug)]
enum GuiCommand {
    Daemon {
        #[arg(long)]
        lock: bool,
        #[arg(long, value_enum)]
        mode: Option<CliLockMode>,
        #[arg(long)]
        minimized: bool,
    },
}

#[derive(Clone, Copy, Debug, ValueEnum)]
enum CliLockMode {
    Ghost,
    Strict,
}

impl From<CliLockMode> for LockMode {
    fn from(value: CliLockMode) -> Self {
        match value {
            CliLockMode::Ghost => LockMode::Ghost,
            CliLockMode::Strict => LockMode::Strict,
        }
    }
}

fn main() -> Result<()> {
    let cli = GuiCli::parse();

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

    let (lock, mode, minimized) = match cli.command {
        Some(GuiCommand::Daemon {
            lock,
            mode,
            minimized,
        }) => (
            cli.lock || lock,
            mode.or(cli.mode).map(Into::into),
            cli.minimized || minimized,
        ),
        None => (cli.lock, cli.mode.map(Into::into), cli.minimized),
    };

    start_daemon(config_path, theme_path, cfg, lock, mode, minimized)
}

fn init_logging() {
    let filter = EnvFilter::try_from_default_env().unwrap_or_else(|_| EnvFilter::new("veil=info"));
    let _ = tracing_subscriber::fmt()
        .with_env_filter(filter)
        .with_target(false)
        .try_init();
}

fn collect_plugin_dirs(config_path: &Path, cfg: &VeilConfig) -> Vec<PathBuf> {
    let mut dirs = Vec::new();
    if let Some(cfg_dir) = config_path.parent() {
        let user_plugins = cfg_dir.join("plugins");
        let _ = std::fs::create_dir_all(&user_plugins);
        dirs.push(user_plugins);
    }
    if let Ok(env_dir) = std::env::var("VEIL_PLUGINS_DIR") {
        dirs.push(PathBuf::from(env_dir));
    }
    for extra in &cfg.plugins.extra_dirs {
        dirs.push(PathBuf::from(extra));
    }
    if let Ok(exe) = std::env::current_exe()
        && let Some(dir) = exe.parent()
    {
        let sibling = dir.join("plugins");
        if sibling.is_dir() {
            dirs.push(sibling);
        }
        if let Some(resources_plugins) = dir.parent().map(|p| p.join("Resources").join("plugins"))
            && resources_plugins.is_dir()
        {
            dirs.push(resources_plugins);
        }
        if let Some(repo_root) = dir.parent().and_then(|p| p.parent()) {
            let bundled = repo_root.join("plugins");
            if bundled.is_dir() {
                dirs.push(bundled);
            }
        }
    }
    dirs
}

fn start_daemon(
    config_path: PathBuf,
    theme_path: PathBuf,
    cfg: VeilConfig,
    lock_immediately: bool,
    initial_lock_mode: Option<LockMode>,
    start_minimized: bool,
) -> Result<()> {
    // Single-instance guard: if a Veil daemon is already running on this user session,
    // ask it to open/focus its Control Center (or engage lock) and exit cleanly.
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
            info!("existing Veil instance detected — focused Control Center and exiting");
            return Ok(());
        }
    }

    let cli_exe: Option<PathBuf> = std::env::current_exe().ok().map(|exe| {
        let sibling_name = if cfg!(target_os = "windows") {
            "veil.exe"
        } else {
            "veil"
        };
        exe.parent()
            .map(|d| d.join(sibling_name))
            .filter(|p| p.is_file())
            .unwrap_or(exe)
    });

    // On Windows, prefer DirectX 12 for wgpu so DirectComposition `PreMultiplied` alpha gives
    // true per-pixel transparent HUD / Desktop surfaces.
    #[cfg(target_os = "windows")]
    {
        if std::env::var_os("WGPU_BACKEND").is_none() {
            unsafe {
                std::env::set_var("WGPU_BACKEND", "dx12");
            }
        }
        // Keep legacy `daemon-exe.txt` populated alongside `daemon-runtime.json` for older hooks.
        if let Some(exe) = cli_exe.as_ref() {
            let marker = config_path.with_file_name("daemon-exe.txt");
            let _ = std::fs::write(marker, exe.to_string_lossy().as_bytes());
        }
    }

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
    hub.set_lock_overlays(cfg.surfaces.lock_overlays.clone());
    hub.enable_channel_persistence(config_path.with_file_name("persisted-channels.json"));
    hub.push_log(LogEntry {
        timestamp: Utc::now(),
        source: "veil".into(),
        level: LogLevel::Info,
        message: format!(
            "Veil runtime started · local IPC={}",
            endpoint_path(&cfg.ipc.pipe_name),
        ),
    });

    if cfg.security.password_hash.is_none() {
        warn!("no lock password configured yet — run `veil passwd` before locking");
    }

    let plugin_dirs = collect_plugin_dirs(&config_path, &cfg);
    let plugins_enabled = cfg.plugins.enabled;
    let disabled_plugins = cfg.plugins.disabled.clone();
    let enabled_opt_in_plugins = cfg.plugins.enabled_opt_in.clone();

    let ipc_hub = hub.clone();
    let pipe_name = cfg.ipc.pipe_name.clone();
    let auth_token = cfg.ipc.auth_token.clone();
    let default_mode = cfg.general.default_lock_mode;
    let config_dir = config_path
        .parent()
        .map(Path::to_path_buf)
        .unwrap_or_else(|| PathBuf::from("."));
    let inbox_config_dir = config_dir.clone();
    let inbox_hub = hub.clone();
    let inbox_token = cfg.ipc.auth_token.clone();
    let inbox_cli_exe = cli_exe;

    std::thread::Builder::new()
        .name("veil-runtime".into())
        .spawn(move || {
            let rt = tokio::runtime::Builder::new_multi_thread()
                .worker_threads(2)
                .enable_all()
                .build()
                .expect("tokio runtime");

            rt.block_on(async move {
                tokio::spawn(serve_inbox(
                    inbox_config_dir,
                    inbox_hub,
                    default_mode,
                    inbox_token,
                    inbox_cli_exe,
                ));

                if plugins_enabled {
                    let host = PluginHost::new(
                        ipc_hub.clone(),
                        default_mode,
                        plugin_dirs,
                        &disabled_plugins,
                        &enabled_opt_in_plugins,
                    );
                    host.start_all().await;

                    let mut shutdown_rx = ipc_hub.subscribe();
                    let shutdown_hub = ipc_hub.clone();
                    tokio::spawn(async move {
                        loop {
                            match shutdown_rx.recv().await {
                                Ok(veil_core::HubEvent::ShutdownRequested)
                                    if !shutdown_hub.is_locked() =>
                                {
                                    host.stop_all().await;
                                    break;
                                }
                                Ok(_)
                                | Err(tokio::sync::broadcast::error::RecvError::Lagged(_)) => {
                                    continue;
                                }
                                Err(tokio::sync::broadcast::error::RecvError::Closed) => break,
                            }
                        }
                    });
                }

                if let Err(err) = serve_ipc(pipe_name, ipc_hub, default_mode, auth_token).await {
                    error!(%err, "IPC server stopped");
                }
            });
        })?;

    info!(
        config = %config_path.display(),
        monitors = monitors.len(),
        "launching Veil 3-surface Iced daemon"
    );

    let res = run_daemon(DaemonRuntime {
        config_path,
        theme_path,
        config: cfg,
        hub,
        backend,
        lock_immediately,
        initial_lock_mode,
        start_minimized,
    })
    .map_err(|e| anyhow::anyhow!("Iced daemon error: {e}"));
    remove_runtime_marker(&config_dir);
    res
}
