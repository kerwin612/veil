//! Lightweight loopback-only HTTP/1.1 telemetry server (`127.0.0.1`).
//! Lets any curl script, Python/Node agent, or MCP server push status updates without heavy deps.

use crate::dispatcher::{dispatch_envelope, dispatch_request};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::{TcpListener, TcpStream};
use tracing::{debug, info, warn};
use veil_core::StateHub;
use veil_protocol::{
    AgentReport, ChannelEntry, IpcRequest, IpcResponse, LayoutRegistration, LockMode, LogEntry,
    RequestEnvelope, WidgetItem,
};

const MAX_HTTP_BODY_BYTES: usize = 512 * 1024;

/// Start the loopback HTTP server on `bind_addr` (e.g. `127.0.0.1:17420`).
pub async fn serve_http(
    bind_addr: String,
    hub: StateHub,
    default_lock_mode: LockMode,
    auth_token: Option<String>,
) -> std::io::Result<()> {
    let listener = TcpListener::bind(&bind_addr).await?;
    info!(addr = %bind_addr, "Veil loopback HTTP telemetry API listening");

    loop {
        let (stream, peer) = listener.accept().await?;
        let hub = hub.clone();
        let token = auth_token.clone();
        tokio::spawn(async move {
            if let Err(err) =
                handle_http_connection(stream, &hub, default_lock_mode, token.as_deref()).await
            {
                debug!(%peer, %err, "HTTP telemetry connection closed");
            }
        });
    }
}

async fn handle_http_connection(
    mut stream: TcpStream,
    hub: &StateHub,
    default_lock_mode: LockMode,
    expected_token: Option<&str>,
) -> std::io::Result<()> {
    let mut buf = Vec::with_capacity(4096);
    let mut tmp = [0u8; 4096];

    // Read until headers end (`\r\n\r\n`).
    let header_end = loop {
        let n = stream.read(&mut tmp).await?;
        if n == 0 {
            return Ok(());
        }
        buf.extend_from_slice(&tmp[..n]);
        if let Some(pos) = find_subsequence(&buf, b"\r\n\r\n") {
            break pos + 4;
        }
        if buf.len() > 32 * 1024 {
            write_json_response(
                &mut stream,
                413,
                &IpcResponse::error("too_large", "headers too large"),
            )
            .await?;
            return Ok(());
        }
    };

    let (method, path, content_length, bearer_token) = {
        let header_str = String::from_utf8_lossy(&buf[..header_end]);
        let mut lines = header_str.lines();
        let request_line = lines.next().unwrap_or("");
        let mut parts = request_line.split_whitespace();
        let method = parts.next().unwrap_or("").to_string();
        let path = parts.next().unwrap_or("/").to_string();

        let mut content_length: usize = 0;
        let mut bearer_token: Option<String> = None;

        for line in lines {
            if let Some((k, v)) = line.split_once(':') {
                let key = k.trim().to_ascii_lowercase();
                let val = v.trim();
                if key == "content-length" {
                    content_length = val.parse().unwrap_or(0);
                } else if key == "authorization" {
                    if let Some(tok) = val
                        .strip_prefix("Bearer ")
                        .or_else(|| val.strip_prefix("bearer "))
                    {
                        bearer_token = Some(tok.trim().to_string());
                    }
                }
            }
        }
        (method, path, content_length, bearer_token)
    };

    if content_length > MAX_HTTP_BODY_BYTES {
        write_json_response(
            &mut stream,
            413,
            &IpcResponse::error("too_large", "request body exceeds 512 KiB"),
        )
        .await?;
        return Ok(());
    }

    while buf.len() < header_end + content_length {
        let n = stream.read(&mut tmp).await?;
        if n == 0 {
            break;
        }
        buf.extend_from_slice(&tmp[..n]);
    }

    let body = &buf[header_end..buf.len().min(header_end + content_length)];

    if let Some(expected) = expected_token {
        if !expected.is_empty() && bearer_token.as_deref() != Some(expected) {
            write_json_response(
                &mut stream,
                401,
                &IpcResponse::error("unauthorized", "missing or invalid Bearer token"),
            )
            .await?;
            return Ok(());
        }
    }

    let (status_code, resp) = match (method.as_str(), path.as_str()) {
        ("GET", "/api/v1/health") => (
            200,
            dispatch_request(IpcRequest::Ping, hub, default_lock_mode),
        ),
        ("GET", "/api/v1/status") => (
            200,
            dispatch_request(IpcRequest::GetStatus, hub, default_lock_mode),
        ),
        ("GET", "/api/v1/snapshot") => (
            200,
            dispatch_request(IpcRequest::GetSnapshot, hub, default_lock_mode),
        ),
        ("GET", "/api/v1/layouts") => (
            200,
            dispatch_request(IpcRequest::ListLayouts, hub, default_lock_mode),
        ),
        ("GET", "/api/v1/plugins") => (
            200,
            dispatch_request(IpcRequest::ListPlugins, hub, default_lock_mode),
        ),
        ("POST", "/api/v1/rpc") => {
            if let Ok(env) = serde_json::from_slice::<RequestEnvelope>(body) {
                (
                    200,
                    dispatch_envelope(env, hub, default_lock_mode, expected_token),
                )
            } else if let Ok(req) = serde_json::from_slice::<IpcRequest>(body) {
                (200, dispatch_request(req, hub, default_lock_mode))
            } else {
                (
                    400,
                    IpcResponse::error(
                        "invalid_json",
                        "expected RequestEnvelope or IpcRequest JSON",
                    ),
                )
            }
        }
        ("POST", "/api/v1/agents") => match serde_json::from_slice::<AgentReport>(body) {
            Ok(agent) => (
                200,
                dispatch_request(IpcRequest::UpsertAgent { agent }, hub, default_lock_mode),
            ),
            Err(e) => (400, IpcResponse::error("invalid_json", e.to_string())),
        },
        ("POST", "/api/v1/widgets") => match serde_json::from_slice::<WidgetItem>(body) {
            Ok(widget) => (
                200,
                dispatch_request(IpcRequest::UpsertWidget { widget }, hub, default_lock_mode),
            ),
            Err(e) => (400, IpcResponse::error("invalid_json", e.to_string())),
        },
        ("POST", "/api/v1/logs") => match serde_json::from_slice::<LogEntry>(body) {
            Ok(entry) => (
                200,
                dispatch_request(IpcRequest::PushLog { entry }, hub, default_lock_mode),
            ),
            Err(e) => (400, IpcResponse::error("invalid_json", e.to_string())),
        },
        ("POST", "/api/v1/channels") => match serde_json::from_slice::<ChannelEntry>(body) {
            Ok(entry) => (
                200,
                dispatch_request(IpcRequest::PublishChannel { entry }, hub, default_lock_mode),
            ),
            Err(e) => (400, IpcResponse::error("invalid_json", e.to_string())),
        },
        ("POST", "/api/v1/layouts") => match serde_json::from_slice::<LayoutRegistration>(body) {
            Ok(layout) => (
                200,
                dispatch_request(
                    IpcRequest::RegisterLayout { layout },
                    hub,
                    default_lock_mode,
                ),
            ),
            Err(e) => (400, IpcResponse::error("invalid_json", e.to_string())),
        },
        ("POST", "/api/v1/lock") => (
            200,
            dispatch_request(IpcRequest::Lock { mode: None }, hub, default_lock_mode),
        ),
        _ => (
            404,
            IpcResponse::error("not_found", format!("unknown endpoint {method} {path}")),
        ),
    };

    if status_code >= 400 {
        warn!(method, path, status_code, "HTTP telemetry request rejected");
    }
    write_json_response(&mut stream, status_code, &resp).await
}

async fn write_json_response(
    stream: &mut TcpStream,
    code: u16,
    resp: &IpcResponse,
) -> std::io::Result<()> {
    let reason = match code {
        200 => "OK",
        400 => "Bad Request",
        401 => "Unauthorized",
        404 => "Not Found",
        413 => "Payload Too Large",
        _ => "Internal Server Error",
    };
    let json = serde_json::to_vec(resp).unwrap_or_else(|_| b"{}".to_vec());
    let header = format!(
        "HTTP/1.1 {code} {reason}\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
        json.len()
    );
    stream.write_all(header.as_bytes()).await?;
    stream.write_all(&json).await?;
    stream.flush().await
}

fn find_subsequence(haystack: &[u8], needle: &[u8]) -> Option<usize> {
    haystack.windows(needle.len()).position(|w| w == needle)
}
