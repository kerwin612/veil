//! Cross-platform local IPC server and client (Windows Named Pipe / Unix Domain Socket).

use crate::dispatcher::dispatch_envelope_async;
use thiserror::Error;
use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader};
#[cfg(target_os = "windows")]
use tracing::debug;
use tracing::info;
use veil_core::StateHub;
use veil_protocol::{IpcRequest, IpcResponse, LockMode, RequestEnvelope};

#[derive(Debug, Error)]
pub enum IpcError {
    #[error("I/O error: {0}")]
    Io(#[from] std::io::Error),
    #[error("JSON serialization error: {0}")]
    Json(#[from] serde_json::Error),
    #[error("Veil daemon is not running (endpoint `{0}` unreachable)")]
    DaemonUnreachable(String),
}

/// Format the native OS IPC endpoint path for a given stem name.
pub fn endpoint_path(pipe_name: &str) -> String {
    #[cfg(target_os = "windows")]
    {
        if pipe_name.starts_with(r"\\.\pipe\") {
            pipe_name.to_string()
        } else {
            format!(r"\\.\pipe\{pipe_name}")
        }
    }
    #[cfg(not(target_os = "windows"))]
    {
        if pipe_name.starts_with('/') {
            pipe_name.to_string()
        } else if let Ok(xdg) = std::env::var("XDG_RUNTIME_DIR")
            && !xdg.trim().is_empty()
        {
            format!("{}/veil/{pipe_name}.sock", xdg.trim_end_matches('/'))
        } else if let Ok(home) = std::env::var("HOME")
            && !home.trim().is_empty()
        {
            format!(
                "{}/.cache/veil/{pipe_name}.sock",
                home.trim_end_matches('/')
            )
        } else {
            format!("/tmp/{pipe_name}.sock")
        }
    }
}

/// Run the local IPC server until cancelled.
pub async fn serve_ipc(
    pipe_name: String,
    hub: StateHub,
    default_lock_mode: LockMode,
    auth_token: Option<String>,
) -> Result<(), IpcError> {
    #[cfg(target_os = "windows")]
    {
        serve_windows_named_pipe(pipe_name, hub, default_lock_mode, auth_token).await
    }
    #[cfg(not(target_os = "windows"))]
    {
        serve_unix_socket(pipe_name, hub, default_lock_mode, auth_token).await
    }
}

/// Send a single request to the running Veil daemon over local IPC.
pub async fn send_request(
    pipe_name: &str,
    request: IpcRequest,
    auth_token: Option<String>,
) -> Result<IpcResponse, IpcError> {
    let envelope = RequestEnvelope::new(request).with_token(auth_token);
    let mut wire = serde_json::to_string(&envelope)?;
    wire.push('\n');

    #[cfg(target_os = "windows")]
    {
        use tokio::net::windows::named_pipe::ClientOptions;

        let path = endpoint_path(pipe_name);
        let mut client = ClientOptions::new()
            .open(&path)
            .map_err(|_| IpcError::DaemonUnreachable(path.clone()))?;

        client.write_all(wire.as_bytes()).await?;
        client.flush().await?;

        let mut reader = BufReader::new(client);
        let mut line = String::new();
        reader.read_line(&mut line).await?;
        let resp: IpcResponse = serde_json::from_str(line.trim())?;
        Ok(resp)
    }

    #[cfg(not(target_os = "windows"))]
    {
        use tokio::net::UnixStream;

        let path = endpoint_path(pipe_name);
        let mut client = UnixStream::connect(&path)
            .await
            .map_err(|_| IpcError::DaemonUnreachable(path.clone()))?;

        client.write_all(wire.as_bytes()).await?;
        client.flush().await?;

        let mut reader = BufReader::new(client);
        let mut line = String::new();
        reader.read_line(&mut line).await?;
        let resp: IpcResponse = serde_json::from_str(line.trim())?;
        Ok(resp)
    }
}

#[cfg(target_os = "windows")]
async fn serve_windows_named_pipe(
    pipe_name: String,
    hub: StateHub,
    default_lock_mode: LockMode,
    auth_token: Option<String>,
) -> Result<(), IpcError> {
    use tokio::net::windows::named_pipe::ServerOptions;

    let path = endpoint_path(&pipe_name);
    let mut server = ServerOptions::new()
        .first_pipe_instance(true)
        .reject_remote_clients(true)
        .create(&path)?;

    info!(endpoint = %path, "Veil Windows Named Pipe IPC server listening");

    loop {
        server.connect().await?;
        let connected = server;
        // Prepare next instance immediately so concurrent CLI/Agent calls never wait.
        server = ServerOptions::new()
            .reject_remote_clients(true)
            .create(&path)?;

        let hub = hub.clone();
        let token = auth_token.clone();
        tokio::spawn(async move {
            let mut reader = BufReader::new(connected);
            let mut line = String::new();
            match reader.read_line(&mut line).await {
                Ok(0) => {}
                Ok(_) => {
                    let resp = match serde_json::from_str::<RequestEnvelope>(line.trim()) {
                        Ok(env) => {
                            dispatch_envelope_async(env, &hub, default_lock_mode, token.as_deref())
                                .await
                        }
                        Err(err) => IpcResponse::error("invalid_json", err.to_string()),
                    };
                    if let Ok(mut out) = serde_json::to_string(&resp) {
                        out.push('\n');
                        let mut pipe = reader.into_inner();
                        let _ = pipe.write_all(out.as_bytes()).await;
                        let _ = pipe.flush().await;
                    }
                }
                Err(err) => debug!(%err, "named pipe read error"),
            }
        });
    }
}

#[cfg(not(target_os = "windows"))]
async fn serve_unix_socket(
    pipe_name: String,
    hub: StateHub,
    default_lock_mode: LockMode,
    auth_token: Option<String>,
) -> Result<(), IpcError> {
    use std::os::unix::fs::PermissionsExt;
    use tokio::net::UnixListener;

    let path = endpoint_path(&pipe_name);
    if let Some(parent) = std::path::Path::new(&path).parent()
        && !parent.as_os_str().is_empty()
        && parent != std::path::Path::new("/tmp")
    {
        std::fs::create_dir_all(parent)?;
        let _ = std::fs::set_permissions(parent, std::fs::Permissions::from_mode(0o700));
    }
    let _ = std::fs::remove_file(&path);
    let listener = UnixListener::bind(&path)?;
    let _ = std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o600));
    info!(endpoint = %path, "Veil Unix Domain Socket IPC server listening");

    loop {
        let (stream, _) = listener.accept().await?;
        let hub = hub.clone();
        let token = auth_token.clone();
        tokio::spawn(async move {
            let mut reader = BufReader::new(stream);
            let mut line = String::new();
            if let Ok(n) = reader.read_line(&mut line).await {
                if n > 0 {
                    let resp = match serde_json::from_str::<RequestEnvelope>(line.trim()) {
                        Ok(env) => {
                            dispatch_envelope_async(env, &hub, default_lock_mode, token.as_deref())
                                .await
                        }
                        Err(err) => IpcResponse::error("invalid_json", err.to_string()),
                    };
                    if let Ok(mut out) = serde_json::to_string(&resp) {
                        out.push('\n');
                        let mut sock = reader.into_inner();
                        let _ = sock.write_all(out.as_bytes()).await;
                        let _ = sock.flush().await;
                    }
                }
            }
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::Duration;
    use veil_protocol::{AgentReport, AgentStatus, PlatformCapabilitiesDto};

    #[tokio::test]
    async fn ipc_round_trip_agent_telemetry() {
        let pipe = format!("veil-test-pipe-{}", std::process::id());
        let hub = StateHub::new(
            "0.1.0",
            LockMode::Ghost,
            true,
            50,
            60,
            PlatformCapabilitiesDto::default(),
        );

        let srv_hub = hub.clone();
        let srv_pipe = pipe.clone();
        let handle = tokio::spawn(async move {
            let _ = serve_ipc(srv_pipe, srv_hub, LockMode::Ghost, None).await;
        });

        tokio::time::sleep(Duration::from_millis(80)).await;

        let pong = send_request(&pipe, IpcRequest::Ping, None)
            .await
            .expect("ping");
        assert!(matches!(pong, IpcResponse::Pong { .. }));

        let agent = AgentReport {
            id: "test-agent".into(),
            title: "Test Agent".into(),
            source: Some("cli".into()),
            status: AgentStatus::Running,
            progress: Some(55.0),
            step: Some("Running checks".into()),
            tags: vec![],
            ttl_secs: Some(60),
            owner_pid: None,
            pinned: false,
            started_at: chrono::Utc::now(),
            updated_at: chrono::Utc::now(),
        };

        let ack = send_request(&pipe, IpcRequest::UpsertAgent { agent }, None)
            .await
            .expect("upsert");
        assert!(matches!(ack, IpcResponse::Ok { .. }));

        let snap = send_request(&pipe, IpcRequest::GetSnapshot, None)
            .await
            .expect("snapshot");
        match snap {
            IpcResponse::Snapshot { snapshot } => {
                assert_eq!(snapshot.agents.len(), 1);
                assert_eq!(snapshot.agents[0].id, "test-agent");
            }
            other => panic!("unexpected response: {other:?}"),
        }

        handle.abort();
    }
}
