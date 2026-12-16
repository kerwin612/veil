//! Zero-process-spawn local drop-box (`inbox/`) and liveness heartbeat (`daemon-runtime.json`).
//!
//! Designed primarily for WSL2-to-Windows telemetry hooks so agents inside Linux/WSL2 can deliver
//! batched telemetry updates to the Windows Veil daemon via a single atomic JSON file drop instead
//! of spawning multiple Windows `veil.exe` processes over WSL2 Interop on every tool call.
//!
//! Security boundary:
//! - Only least-privilege telemetry/bus requests are accepted through the inbox (`UpsertAgent`,
//!   `RemoveAgent`, `UpsertWidget`, `RemoveWidget`, `PushLog`, `PublishChannel`, `RemoveChannel`).
//! - Privileged control RPCs (`Unlock`, `Lock`, `Shutdown`, `OpenManager`, panel/plugin mutations)
//!   are unconditionally rejected from the drop-box queue.
//! - When `expected_token` is configured, every batch must present the matching `auth_token`.

use crate::dispatcher::dispatch_request;
use notify::{Event, RecommendedWatcher, RecursiveMode, Watcher};
use serde::{Deserialize, Serialize};
use std::io;
use std::path::{Path, PathBuf};
use std::time::{Duration, SystemTime, UNIX_EPOCH};
use tracing::{debug, warn};
use veil_core::{HubEvent, StateHub};
use veil_protocol::{IpcRequest, LockMode, PROTOCOL_VERSION};

/// Filename written alongside `config.toml` while the Veil daemon is alive.
pub const RUNTIME_MARKER_FILE: &str = "daemon-runtime.json";
/// Subdirectory alongside `config.toml` watched for atomic `*.json` telemetry batches.
pub const INBOX_DIR_NAME: &str = "inbox";
/// How frequently the daemon refreshes `updated_at_ms` in `daemon-runtime.json`.
pub const HEARTBEAT_INTERVAL: Duration = Duration::from_secs(15);
/// Safety cap on a single drop-box JSON batch file (256 KiB).
const MAX_INBOX_FILE_BYTES: u64 = 256 * 1024;
/// Maximum number of requests processed from a single drop-box file.
const MAX_REQUESTS_PER_BATCH: usize = 32;

/// Liveness and discovery metadata written to `<config_dir>/daemon-runtime.json`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct DaemonRuntimeMarker {
    pub pid: u32,
    pub version: String,
    pub protocol_version: u32,
    pub updated_at_ms: u64,
    pub inbox_dir: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cli_exe: Option<String>,
}

/// Batched telemetry payload dropped as `<config_dir>/inbox/<unique>.json`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct InboxBatch {
    #[serde(default = "default_protocol_version")]
    pub version: u32,
    #[serde(default)]
    pub auth_token: Option<String>,
    #[serde(default)]
    pub requests: Vec<IpcRequest>,
}

fn default_protocol_version() -> u32 {
    PROTOCOL_VERSION
}

fn now_epoch_ms() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_millis() as u64)
        .unwrap_or(0)
}

fn is_protected_inbox_channel(namespace: &str, key: &str) -> bool {
    namespace.eq_ignore_ascii_case("veil")
        || (namespace.eq_ignore_ascii_case("notice") && key.eq_ignore_ascii_case("owner"))
}

/// Only safe telemetry/bus mutations may enter via the file inbox drop-box.
/// Protected kernel telemetry (`custom/veil/*`) and human-owned notice (`custom/notice/owner`)
/// are rejected, matching `veil-plugin` least-privilege boundaries.
pub fn is_allowed_inbox_request(req: &IpcRequest) -> bool {
    match req {
        IpcRequest::UpsertAgent { .. }
        | IpcRequest::RemoveAgent { .. }
        | IpcRequest::UpsertWidget { .. }
        | IpcRequest::RemoveWidget { .. }
        | IpcRequest::PushLog { .. } => true,
        IpcRequest::PublishChannel { entry } => {
            !is_protected_inbox_channel(&entry.namespace, &entry.key)
        }
        IpcRequest::RemoveChannel { namespace, key } => !is_protected_inbox_channel(namespace, key),
        _ => false,
    }
}

/// Atomically write `<config_dir>/daemon-runtime.json` with a fresh `updated_at_ms` timestamp.
pub fn write_runtime_marker(
    config_dir: &Path,
    version: &str,
    cli_exe: Option<&Path>,
) -> io::Result<PathBuf> {
    std::fs::create_dir_all(config_dir)?;
    let inbox_dir = config_dir.join(INBOX_DIR_NAME);
    std::fs::create_dir_all(&inbox_dir)?;

    let marker = DaemonRuntimeMarker {
        pid: std::process::id(),
        version: version.to_string(),
        protocol_version: PROTOCOL_VERSION,
        updated_at_ms: now_epoch_ms(),
        inbox_dir: inbox_dir.to_string_lossy().into_owned(),
        cli_exe: cli_exe.map(|p| p.to_string_lossy().into_owned()),
    };
    let bytes = serde_json::to_vec(&marker)
        .map_err(|e| io::Error::new(io::ErrorKind::InvalidData, e.to_string()))?;

    let target = config_dir.join(RUNTIME_MARKER_FILE);
    let tmp = config_dir.join(format!("{RUNTIME_MARKER_FILE}.tmp"));
    std::fs::write(&tmp, &bytes)?;
    if std::fs::rename(&tmp, &target).is_err() {
        // On Windows, `rename` can fail if another process briefly holds a read handle;
        // fall back to direct write and clean up `.tmp`.
        std::fs::write(&target, &bytes)?;
        let _ = std::fs::remove_file(&tmp);
    }
    Ok(target)
}

/// Best-effort removal of `<config_dir>/daemon-runtime.json` on clean daemon shutdown.
pub fn remove_runtime_marker(config_dir: &Path) {
    let target = config_dir.join(RUNTIME_MARKER_FILE);
    let _ = std::fs::remove_file(target);
}

/// Drain all currently settled `*.json` files from `inbox_dir`, applying allowed telemetry requests
/// to `hub` and deleting each processed file. Returns the number of requests applied.
pub fn drain_inbox_once(
    inbox_dir: &Path,
    hub: &StateHub,
    default_lock_mode: LockMode,
    expected_token: Option<&str>,
) -> usize {
    let Ok(entries) = std::fs::read_dir(inbox_dir) else {
        return 0;
    };

    let mut files: Vec<PathBuf> = entries
        .flatten()
        .map(|e| e.path())
        .filter(|p| {
            p.is_file()
                && p.extension()
                    .and_then(|s| s.to_str())
                    .is_some_and(|ext| ext.eq_ignore_ascii_case("json"))
        })
        .collect();
    files.sort();

    let mut applied = 0usize;
    for path in files {
        let meta = match std::fs::metadata(&path) {
            Ok(m) => m,
            Err(_) => continue,
        };
        if meta.len() > MAX_INBOX_FILE_BYTES {
            warn!(path = %path.display(), bytes = meta.len(), "dropping oversized inbox file");
            let _ = std::fs::remove_file(&path);
            continue;
        }

        let raw = match std::fs::read(&path) {
            Ok(bytes) => bytes,
            Err(_) => continue,
        };
        // Delete immediately once read so malformed or duplicate files never loop forever.
        let _ = std::fs::remove_file(&path);

        let batch: InboxBatch = match serde_json::from_slice(&raw) {
            Ok(b) => b,
            Err(err) => {
                debug!(%err, path = %path.display(), "ignoring malformed inbox batch");
                continue;
            }
        };

        if batch.version != PROTOCOL_VERSION {
            debug!(
                got = batch.version,
                expected = PROTOCOL_VERSION,
                "ignoring inbox batch with mismatched protocol version"
            );
            continue;
        }

        if let Some(expected) = expected_token
            && !expected.is_empty()
            && batch.auth_token.as_deref() != Some(expected)
        {
            warn!(path = %path.display(), "rejected unauthorized inbox batch");
            continue;
        }

        for mut req in batch.requests.into_iter().take(MAX_REQUESTS_PER_BATCH) {
            if !is_allowed_inbox_request(&req) {
                warn!("rejected non-telemetry request from inbox drop-box");
                continue;
            }
            // Drop-box batches commonly cross OS/VM PID namespaces (e.g. WSL2 Linux -> Windows).
            // Clear `owner_pid` so `StateHub::sweep_expired()` uses TTL lifetime rather than
            // probing a foreign Linux PID on the Windows host and pruning the card after 1s.
            if let IpcRequest::UpsertAgent { ref mut agent } = req {
                agent.owner_pid = None;
            }
            let _ = dispatch_request(req, hub, default_lock_mode);
            applied += 1;
        }
    }

    applied
}

/// Remove stale leftover files in `inbox_dir` (e.g. from before a crash) older than `max_age`.
fn prune_stale_inbox_files(inbox_dir: &Path, max_age: Duration) {
    let Ok(entries) = std::fs::read_dir(inbox_dir) else {
        return;
    };
    let now = SystemTime::now();
    for entry in entries.flatten() {
        let path = entry.path();
        if !path.is_file() {
            continue;
        }
        let Ok(meta) = entry.metadata() else {
            continue;
        };
        let Ok(modified) = meta.modified() else {
            continue;
        };
        if now.duration_since(modified).unwrap_or_default() > max_age {
            let _ = std::fs::remove_file(&path);
        }
    }
}

/// Run the background drop-box inbox consumer and `daemon-runtime.json` heartbeat until daemon
/// shutdown. Uses OS-native filesystem notifications (`notify`) with zero busy-polling.
pub async fn serve_inbox(
    config_dir: PathBuf,
    hub: StateHub,
    default_lock_mode: LockMode,
    expected_token: Option<String>,
    cli_exe: Option<PathBuf>,
) {
    let inbox_dir = config_dir.join(INBOX_DIR_NAME);
    let version = hub.status().version;

    if let Err(err) = write_runtime_marker(&config_dir, &version, cli_exe.as_deref()) {
        warn!(%err, dir = %config_dir.display(), "failed to write daemon runtime marker");
        return;
    }

    prune_stale_inbox_files(&inbox_dir, Duration::from_secs(300));
    let _ = drain_inbox_once(
        &inbox_dir,
        &hub,
        default_lock_mode,
        expected_token.as_deref(),
    );

    let (wake_tx, mut wake_rx) = tokio::sync::mpsc::channel::<()>(16);
    let watch_dir = inbox_dir.clone();
    let _watcher: Option<RecommendedWatcher> =
        match notify::recommended_watcher(move |res: Result<Event, notify::Error>| {
            if let Ok(event) = res {
                let is_json = event.paths.iter().any(|p| {
                    p.extension()
                        .and_then(|s| s.to_str())
                        .is_some_and(|ext| ext.eq_ignore_ascii_case("json"))
                });
                if is_json {
                    let _ = wake_tx.try_send(());
                }
            }
        }) {
            Ok(mut watcher) => {
                if let Err(err) = watcher.watch(&watch_dir, RecursiveMode::NonRecursive) {
                    warn!(%err, dir = %watch_dir.display(), "failed to watch inbox directory");
                    None
                } else {
                    Some(watcher)
                }
            }
            Err(err) => {
                warn!(%err, "failed to create inbox filesystem watcher");
                None
            }
        };

    let mut heartbeat = tokio::time::interval(HEARTBEAT_INTERVAL);
    heartbeat.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Skip);
    // First tick fires immediately; consume it since we just wrote the marker above.
    heartbeat.tick().await;

    let mut hub_rx = hub.subscribe();

    loop {
        tokio::select! {
            Some(()) = wake_rx.recv() => {
                // Coalesce bursty OS file-change notifications before draining.
                while wake_rx.try_recv().is_ok() {}
                let _ = drain_inbox_once(
                    &inbox_dir,
                    &hub,
                    default_lock_mode,
                    expected_token.as_deref(),
                );
            }
            _ = heartbeat.tick() => {
                let _ = write_runtime_marker(&config_dir, &version, cli_exe.as_deref());
                // Safety drain in case an OS file notification was missed.
                let _ = drain_inbox_once(
                    &inbox_dir,
                    &hub,
                    default_lock_mode,
                    expected_token.as_deref(),
                );
            }
            ev = hub_rx.recv() => {
                match ev {
                    Ok(HubEvent::ShutdownRequested) if !hub.is_locked() => {
                        remove_runtime_marker(&config_dir);
                        break;
                    }
                    Err(tokio::sync::broadcast::error::RecvError::Closed) => {
                        remove_runtime_marker(&config_dir);
                        break;
                    }
                    _ => {}
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use veil_protocol::{
        AgentReport, AgentStatus, ChannelEntry, LogEntry, LogLevel, PlatformCapabilitiesDto,
    };

    fn test_hub() -> StateHub {
        StateHub::new(
            "0.9.0",
            LockMode::Ghost,
            false,
            100,
            300,
            PlatformCapabilitiesDto::default(),
        )
    }

    fn temp_dir(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!(
            "veil-inbox-test-{name}-{}-{}",
            std::process::id(),
            now_epoch_ms()
        ));
        std::fs::create_dir_all(&dir).expect("create temp dir");
        dir
    }

    #[test]
    fn runtime_marker_roundtrip_and_removal() {
        let dir = temp_dir("marker");
        let path = write_runtime_marker(&dir, "0.9.0", Some(Path::new("/tmp/veil")))
            .expect("write marker");
        assert!(path.is_file());
        let raw = std::fs::read_to_string(&path).expect("read marker");
        let parsed: DaemonRuntimeMarker = serde_json::from_str(&raw).expect("parse marker");
        assert_eq!(parsed.pid, std::process::id());
        assert_eq!(parsed.version, "0.9.0");
        assert_eq!(parsed.protocol_version, PROTOCOL_VERSION);
        assert!(parsed.updated_at_ms > 0);
        assert_eq!(parsed.cli_exe.as_deref(), Some("/tmp/veil"));

        remove_runtime_marker(&dir);
        assert!(!path.exists());
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn inbox_batch_applies_telemetry_and_blocks_privileged_requests() {
        let dir = temp_dir("batch");
        let inbox = dir.join(INBOX_DIR_NAME);
        std::fs::create_dir_all(&inbox).expect("create inbox");
        let hub = test_hub();

        let batch = InboxBatch {
            version: PROTOCOL_VERSION,
            auth_token: None,
            requests: vec![
                IpcRequest::UpsertAgent {
                    agent: AgentReport {
                        id: "kimi-1".into(),
                        title: "Kimi Code".into(),
                        source: Some("kimi-code".into()),
                        status: AgentStatus::Running,
                        progress: None,
                        step: Some("Running Bash".into()),
                        tags: vec!["kimi-code".into()],
                        ttl_secs: Some(300),
                        owner_pid: Some(999_999),
                        pinned: false,
                        started_at: chrono::Utc::now(),
                        updated_at: chrono::Utc::now(),
                    },
                },
                IpcRequest::PublishChannel {
                    entry: ChannelEntry {
                        namespace: "terminal".into(),
                        key: "kimi-1".into(),
                        value: serde_json::json!({"prefix": "kimi-code", "text": "ok"}),
                        ttl_secs: Some(240),
                        updated_at: chrono::Utc::now(),
                        persist: false,
                    },
                },
                IpcRequest::PushLog {
                    entry: LogEntry {
                        timestamp: chrono::Utc::now(),
                        source: "kimi-code".into(),
                        level: LogLevel::Info,
                        message: "hello".into(),
                    },
                },
                // Privileged requests & protected channels MUST be ignored!
                IpcRequest::Lock { mode: None },
                IpcRequest::Shutdown,
                IpcRequest::PublishChannel {
                    entry: ChannelEntry {
                        namespace: "veil".into(),
                        key: "hover".into(),
                        value: serde_json::json!({"spoof": true}),
                        ttl_secs: Some(60),
                        updated_at: chrono::Utc::now(),
                        persist: false,
                    },
                },
                IpcRequest::PublishChannel {
                    entry: ChannelEntry {
                        namespace: "notice".into(),
                        key: "owner".into(),
                        value: serde_json::json!({"text": "spoofed owner notice"}),
                        ttl_secs: Some(60),
                        updated_at: chrono::Utc::now(),
                        persist: false,
                    },
                },
                IpcRequest::RemoveChannel {
                    namespace: "notice".into(),
                    key: "owner".into(),
                },
            ],
        };

        let file = inbox.join("0001.json");
        std::fs::write(&file, serde_json::to_vec(&batch).unwrap()).unwrap();
        // `.tmp` files must NOT be touched while in flight.
        let tmp_file = inbox.join("0002.tmp");
        std::fs::write(&tmp_file, b"{}").unwrap();

        let applied = drain_inbox_once(&inbox, &hub, LockMode::Ghost, None);
        assert_eq!(applied, 3);
        assert!(!file.exists());
        assert!(tmp_file.exists());

        let snap = hub.snapshot();
        assert_eq!(snap.agents.len(), 1);
        assert_eq!(snap.agents[0].id, "kimi-1");
        assert_eq!(
            snap.agents[0].owner_pid, None,
            "inbox drop-box must strip foreign/cross-VM owner_pid so TTL lifetime applies"
        );
        assert!(snap.channels.contains_key("terminal"));
        assert!(!snap.status.locked);

        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn inbox_batch_enforces_auth_token_and_cleans_malformed() {
        let dir = temp_dir("auth");
        let inbox = dir.join(INBOX_DIR_NAME);
        std::fs::create_dir_all(&inbox).expect("create inbox");
        let hub = test_hub();

        let bad_auth = InboxBatch {
            version: PROTOCOL_VERSION,
            auth_token: Some("wrong".into()),
            requests: vec![IpcRequest::RemoveAgent { id: "x".into() }],
        };
        let f1 = inbox.join("0001.json");
        let f2 = inbox.join("0002.json");
        std::fs::write(&f1, serde_json::to_vec(&bad_auth).unwrap()).unwrap();
        std::fs::write(&f2, b"not valid json").unwrap();

        let applied = drain_inbox_once(&inbox, &hub, LockMode::Ghost, Some("secret"));
        assert_eq!(applied, 0);
        assert!(!f1.exists());
        assert!(!f2.exists());

        let _ = std::fs::remove_dir_all(&dir);
    }
}
