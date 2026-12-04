//! Official `http-gateway` Veil plugin built on `veil-sdk`.
//!
//! Keeps Veil's security microkernel 100% free of TCP network listeners by moving the
//! loopback HTTP/1.1 telemetry bridge (`127.0.0.1:17420`) into an isolated, least-privilege
//! plugin holding ONLY `bus.publish` permission.
//!
//! Any privileged kernel operation (`unlock`, `shutdown`, `lock`, `set_active_layout`,
//! `plugin_action`, `reload_config`) is automatically blocked by `PluginHost`.

use std::io::{BufRead, BufReader, Read, Write};
use std::net::{TcpListener, TcpStream};
use std::sync::Arc;
use std::time::Duration;
use veil_sdk::veil_protocol::{
    AgentReport, ChannelEntry, DEFAULT_HTTP_ADDR, IpcRequest, IpcResponse, LogEntry, WidgetItem,
};
use veil_sdk::{PluginEvent, VeilPluginClient};

const MAX_BODY_BYTES: usize = 512 * 1024;
const RPC_TIMEOUT: Duration = Duration::from_secs(2);

fn main() {
    let Ok(client) = VeilPluginClient::connect("http-gateway") else {
        return;
    };
    let client = Arc::new(client);

    let bind_addr =
        std::env::var("VEIL_HTTP_BIND").unwrap_or_else(|_| DEFAULT_HTTP_ADDR.to_string());
    let auth_token = std::env::var("VEIL_HTTP_TOKEN")
        .ok()
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty());

    let Ok(listener) = TcpListener::bind(&bind_addr) else {
        return;
    };
    let _ = listener.set_nonblocking(true);

    let _ = client.publish_channel("http-gateway", "bind", serde_json::json!(&bind_addr), None);

    loop {
        while let Some(ev) = client.try_recv_event() {
            if matches!(ev, PluginEvent::Shutdown) {
                return;
            }
        }

        match listener.accept() {
            Ok((stream, _peer)) => {
                let c = Arc::clone(&client);
                let tok = auth_token.clone();
                let _ = std::thread::Builder::new()
                    .name("veil-http-req".into())
                    .spawn(move || {
                        handle_connection(stream, &c, tok.as_deref());
                    });
            }
            Err(err) if err.kind() == std::io::ErrorKind::WouldBlock => {
                std::thread::sleep(Duration::from_millis(25));
            }
            Err(_) => {
                std::thread::sleep(Duration::from_millis(100));
            }
        }
    }
}

fn handle_connection(mut stream: TcpStream, client: &VeilPluginClient, auth_token: Option<&str>) {
    let _ = stream.set_nonblocking(false);
    let _ = stream.set_read_timeout(Some(Duration::from_secs(3)));
    let _ = stream.set_write_timeout(Some(Duration::from_secs(3)));

    let Ok(read_stream) = stream.try_clone() else {
        return;
    };
    let mut reader = BufReader::new(read_stream);

    // 1. Parse HTTP request line (`METHOD /path HTTP/1.1`).
    let mut req_line = String::new();
    if reader.read_line(&mut req_line).unwrap_or(0) == 0 {
        return;
    }
    let parts: Vec<&str> = req_line.split_whitespace().collect();
    if parts.len() < 2 {
        write_json(
            &mut stream,
            400,
            "Bad Request",
            &serde_json::json!({"error": "malformed request line"}),
        );
        return;
    }
    let method = parts[0];
    let path = parts[1].split('?').next().unwrap_or(parts[1]);

    // 2. Parse headers.
    let mut content_length: usize = 0;
    let mut auth_header: Option<String> = None;
    loop {
        let mut line = String::new();
        match reader.read_line(&mut line) {
            Ok(0) | Err(_) => break,
            Ok(_) => {
                let trimmed = line.trim_end_matches(&['\r', '\n'][..]);
                if trimmed.is_empty() {
                    break;
                }
                if let Some((k, v)) = trimmed.split_once(':') {
                    let key = k.trim();
                    let val = v.trim();
                    if key.eq_ignore_ascii_case("content-length") {
                        content_length = val.parse().unwrap_or(0);
                    } else if key.eq_ignore_ascii_case("authorization") {
                        auth_header = Some(val.to_string());
                    }
                }
            }
        }
    }

    if content_length > MAX_BODY_BYTES {
        write_json(
            &mut stream,
            413,
            "Payload Too Large",
            &serde_json::json!({"error": "body exceeds 512 KiB limit"}),
        );
        return;
    }

    // 3. Enforce optional Bearer token on all endpoints except `/api/v1/health`.
    if path != "/api/v1/health"
        && let Some(expected) = auth_token
    {
        let provided = auth_header
            .as_deref()
            .and_then(|h| {
                h.strip_prefix("Bearer ")
                    .or_else(|| h.strip_prefix("bearer "))
            })
            .unwrap_or("");
        if provided != expected {
            write_json(
                &mut stream,
                401,
                "Unauthorized",
                &serde_json::json!({"error": "missing or invalid bearer token"}),
            );
            return;
        }
    }

    // 4. Read exact body bytes.
    let mut body = vec![0u8; content_length];
    if content_length > 0 && reader.read_exact(&mut body).is_err() {
        write_json(
            &mut stream,
            400,
            "Bad Request",
            &serde_json::json!({"error": "incomplete request body"}),
        );
        return;
    }

    // 5. Route to Veil Bus via `veil-sdk` (kernel enforces least-privilege permissions!).
    match (method, path) {
        ("GET", "/api/v1/health") => {
            write_json(
                &mut stream,
                200,
                "OK",
                &serde_json::json!({ "ok": true, "gateway": "http-gateway" }),
            );
        }
        ("GET", "/api/v1/status") => forward_rpc(&mut stream, client, IpcRequest::GetStatus),
        ("GET", "/api/v1/snapshot") => forward_rpc(&mut stream, client, IpcRequest::GetSnapshot),
        ("GET", "/api/v1/layouts") => forward_rpc(&mut stream, client, IpcRequest::ListLayouts),
        ("GET", "/api/v1/plugins") => forward_rpc(&mut stream, client, IpcRequest::ListPlugins),
        ("POST", "/api/v1/agents") => match serde_json::from_slice::<AgentReport>(&body) {
            Ok(agent) => forward_rpc(&mut stream, client, IpcRequest::UpsertAgent { agent }),
            Err(err) => write_json(
                &mut stream,
                400,
                "Bad Request",
                &serde_json::json!({ "error": format!("invalid agent payload: {err}") }),
            ),
        },
        ("POST", "/api/v1/widgets") => match serde_json::from_slice::<WidgetItem>(&body) {
            Ok(widget) => forward_rpc(&mut stream, client, IpcRequest::UpsertWidget { widget }),
            Err(err) => write_json(
                &mut stream,
                400,
                "Bad Request",
                &serde_json::json!({ "error": format!("invalid widget payload: {err}") }),
            ),
        },
        ("POST", "/api/v1/logs") => match serde_json::from_slice::<LogEntry>(&body) {
            Ok(entry) => forward_rpc(&mut stream, client, IpcRequest::PushLog { entry }),
            Err(err) => write_json(
                &mut stream,
                400,
                "Bad Request",
                &serde_json::json!({ "error": format!("invalid log payload: {err}") }),
            ),
        },
        ("POST", "/api/v1/channels") => match serde_json::from_slice::<ChannelEntry>(&body) {
            Ok(entry) => forward_rpc(&mut stream, client, IpcRequest::PublishChannel { entry }),
            Err(err) => write_json(
                &mut stream,
                400,
                "Bad Request",
                &serde_json::json!({ "error": format!("invalid channel payload: {err}") }),
            ),
        },
        ("POST", "/api/v1/rpc") => match serde_json::from_slice::<IpcRequest>(&body) {
            Ok(req) => forward_rpc(&mut stream, client, req),
            Err(err) => write_json(
                &mut stream,
                400,
                "Bad Request",
                &serde_json::json!({ "error": format!("invalid rpc payload: {err}") }),
            ),
        },
        _ => write_json(
            &mut stream,
            404,
            "Not Found",
            &serde_json::json!({ "error": format!("unknown route: {method} {path}") }),
        ),
    }
}

fn forward_rpc(stream: &mut TcpStream, client: &VeilPluginClient, req: IpcRequest) {
    match client.call(req, RPC_TIMEOUT) {
        Ok(resp) => {
            let (code, reason) = match &resp {
                IpcResponse::Error { code, .. }
                    if code == "forbidden" || code == "permission_denied" =>
                {
                    (403, "Forbidden")
                }
                IpcResponse::Error { .. } => (400, "Bad Request"),
                _ => (200, "OK"),
            };
            write_json(stream, code, reason, &resp);
        }
        Err(err) => {
            write_json(
                stream,
                503,
                "Service Unavailable",
                &serde_json::json!({ "error": err }),
            );
        }
    }
}

fn write_json(stream: &mut TcpStream, status: u16, reason: &str, value: &impl serde::Serialize) {
    let body = serde_json::to_string(value).unwrap_or_else(|_| "{}".into());
    let resp = format!(
        "HTTP/1.1 {status} {reason}\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
        body.len(),
        body
    );
    let _ = stream.write_all(resp.as_bytes());
    let _ = stream.flush();
}
