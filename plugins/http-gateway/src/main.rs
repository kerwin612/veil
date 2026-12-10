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
    AgentReport, ChannelEntry, DEFAULT_HTTP_ADDR, IpcRequest, IpcResponse, LogEntry,
    PanelControlPatch, PanelSpec, WidgetItem,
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
                &serde_json::json!({ "ok": true, "gateway": "http-gateway", "guide": "/api/v1/guide" }),
            );
        }
        ("GET", "/api/v1/guide") => {
            write_json(&mut stream, 200, "OK", &build_agent_guide());
        }
        ("GET", "/api/v1/status") => forward_rpc(&mut stream, client, IpcRequest::GetStatus),
        ("GET", "/api/v1/snapshot") => forward_rpc(&mut stream, client, IpcRequest::GetSnapshot),
        ("GET", "/api/v1/layouts") => forward_rpc(&mut stream, client, IpcRequest::ListLayouts),
        ("GET", "/api/v1/modules") => forward_rpc(&mut stream, client, IpcRequest::ListModules),
        ("GET", "/api/v1/overlays") => forward_rpc(&mut stream, client, IpcRequest::ListOverlays),
        ("GET", "/api/v1/geometry") => forward_rpc(&mut stream, client, IpcRequest::GetGeometry),
        ("GET", "/api/v1/panels") => forward_rpc(&mut stream, client, IpcRequest::ListPanels),
        ("POST", "/api/v1/panels") => match serde_json::from_slice::<PanelSpec>(&body) {
            Ok(panel) => forward_rpc(&mut stream, client, IpcRequest::UpsertPanel { panel }),
            Err(err) => write_json(
                &mut stream,
                400,
                "Bad Request",
                &serde_json::json!({ "error": format!("invalid panel spec: {err}") }),
            ),
        },
        ("PATCH", p) if p.starts_with("/api/v1/panels/") => {
            let id = p.trim_start_matches("/api/v1/panels/").trim().to_string();
            if id.is_empty() {
                write_json(
                    &mut stream,
                    400,
                    "Bad Request",
                    &serde_json::json!({ "error": "missing panel id in path" }),
                );
            } else {
                match serde_json::from_slice::<PanelControlPatch>(&body) {
                    Ok(patch) => {
                        forward_rpc(&mut stream, client, IpcRequest::ControlPanel { id, patch })
                    }
                    Err(err) => write_json(
                        &mut stream,
                        400,
                        "Bad Request",
                        &serde_json::json!({ "error": format!("invalid panel patch: {err}") }),
                    ),
                }
            }
        }
        ("DELETE", p) if p.starts_with("/api/v1/panels/") => {
            let id = p.trim_start_matches("/api/v1/panels/").trim().to_string();
            if id.is_empty() {
                write_json(
                    &mut stream,
                    400,
                    "Bad Request",
                    &serde_json::json!({ "error": "missing panel id in path" }),
                );
            } else {
                forward_rpc(&mut stream, client, IpcRequest::RemovePanel { id });
            }
        }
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
        ("DELETE", p) if p.starts_with("/api/v1/agents/") => {
            let id = p.trim_start_matches("/api/v1/agents/").trim().to_string();
            if id.is_empty() {
                write_json(
                    &mut stream,
                    400,
                    "Bad Request",
                    &serde_json::json!({ "error": "missing agent id in path" }),
                );
            } else {
                forward_rpc(&mut stream, client, IpcRequest::RemoveAgent { id });
            }
        }
        ("POST", "/api/v1/batch") => {
            let parsed: Result<Vec<IpcRequest>, _> =
                serde_json::from_slice::<Vec<IpcRequest>>(&body).or_else(|_| {
                    #[derive(serde::Deserialize)]
                    struct BatchWrapper {
                        requests: Vec<IpcRequest>,
                    }
                    serde_json::from_slice::<BatchWrapper>(&body).map(|w| w.requests)
                });
            match parsed {
                Ok(requests) => forward_rpc(&mut stream, client, IpcRequest::Batch { requests }),
                Err(err) => write_json(
                    &mut stream,
                    400,
                    "Bad Request",
                    &serde_json::json!({ "error": format!("invalid batch payload (expected JSON array or {{ requests: [...] }} of IpcRequest): {err}") }),
                ),
            }
        }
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
        ("POST", "/api/v1/stage") => match serde_json::from_slice::<serde_json::Value>(&body) {
            Ok(mut val) => {
                let namespace = val
                    .get("namespace")
                    .and_then(|v| v.as_str())
                    .map(str::trim)
                    .filter(|s| !s.is_empty())
                    .unwrap_or("stage")
                    .to_string();
                let key = val
                    .get("key")
                    .and_then(|v| v.as_str())
                    .map(str::trim)
                    .filter(|s| !s.is_empty())
                    .unwrap_or("agent")
                    .to_string();
                let ttl_secs = val
                    .get("ttl_secs")
                    .and_then(|v| v.as_u64())
                    .filter(|&s| s > 0);
                if let Some(obj) = val.as_object_mut() {
                    obj.remove("namespace");
                    obj.remove("key");
                    obj.remove("ttl_secs");
                }
                match serde_json::from_value::<ChannelEntry>(serde_json::json!({
                    "namespace": namespace,
                    "key": key,
                    "value": val,
                    "ttl_secs": ttl_secs,
                })) {
                    Ok(entry) => {
                        forward_rpc(&mut stream, client, IpcRequest::PublishChannel { entry })
                    }
                    Err(err) => write_json(
                        &mut stream,
                        400,
                        "Bad Request",
                        &serde_json::json!({ "error": format!("invalid stage payload: {err}") }),
                    ),
                }
            }
            Err(err) => write_json(
                &mut stream,
                400,
                "Bad Request",
                &serde_json::json!({ "error": format!("invalid json: {err}") }),
            ),
        },
        ("POST", "/api/v1/display/wake") | ("POST", "/api/v1/screen/wake") => {
            let parsed: Result<serde_json::Value, _> = if body.is_empty() {
                Ok(serde_json::json!({}))
            } else {
                serde_json::from_slice(&body)
            };
            match parsed {
                Ok(val) => {
                    let duration_secs = val.get("duration_secs").and_then(|v| v.as_u64());
                    let reason = val
                        .get("reason")
                        .and_then(|v| v.as_str())
                        .map(|s| s.trim().to_string())
                        .filter(|s| !s.is_empty());
                    forward_rpc(
                        &mut stream,
                        client,
                        IpcRequest::WakeDisplay {
                            duration_secs,
                            reason,
                        },
                    );
                }
                Err(err) => write_json(
                    &mut stream,
                    400,
                    "Bad Request",
                    &serde_json::json!({ "error": format!("invalid wake payload: {err}") }),
                ),
            }
        }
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
                IpcResponse::Error { code, .. } if code == "rate_limited" => {
                    (429, "Too Many Requests")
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

fn build_agent_guide() -> serde_json::Value {
    serde_json::json!({
        "name": "Veil Programmable Ambient Surface Runtime",
        "version": env!("CARGO_PKG_VERSION"),
        "endpoints": {
            "GET /api/v1/health": "Liveness probe",
            "GET /api/v1/guide": "This self-describing AI Agent capability manifest",
            "GET /api/v1/status": "Live daemon status envelope: { type: 'status', status: { ... } }",
            "GET /api/v1/snapshot": "Full Bus snapshot envelope: { type: 'snapshot', snapshot: { status, agents, widgets, logs, channels, layouts, plugins } }",
            "GET /api/v1/layouts": "Registered layouts envelope: { type: 'layouts', layouts: [...], active: { ... } }",
            "GET /api/v1/modules": "Registered composable surface modules envelope: { type: 'modules', modules: [{ id, name, description, provider }] }",
            "GET /api/v1/overlays": "Registered full-screen spatial Lock Screen overlays envelope: { type: 'overlays', overlays: [...], active_lock: [...] }",
            "GET /api/v1/geometry": "Live rendered card & module anchor bounding boxes (x, y, width, height) for every open surface: { type: 'geometry', surfaces: [...] }",
            "GET /api/v1/panels": "Live unlocked Panel topology (multi-instance Panels, Z-order, visibility, and per-module ModuleScope routing filters): { type: 'panels', panels: [...] }",
            "POST /api/v1/panels": "Create/update a PanelSpec (including optional ttl_secs for ephemeral boards); requires explicit user grant `panel.manage` on http-gateway (403 by default)",
            "PATCH /api/v1/panels/:id": "Dynamically show/hide, promote/demote z_order (topmost|normal|bottom, optional duration_secs), or move/resize an existing Panel; requires user grant `panel.control` on http-gateway (403 by default)",
            "DELETE /api/v1/panels/:id": "Remove an unlocked Panel by id; requires user grant `panel.manage` on http-gateway (403 by default)",
            "GET /api/v1/plugins": "Discovered plugins envelope: { type: 'plugins', plugins: [...] } (includes declarative GUI controls & optional_permissions/granted_permissions)",
            "POST /api/v1/agents": "Upsert an AI agent card on std/agents (see schemas.AgentReport)",
            "DELETE /api/v1/agents/:id": "Remove an AI agent card from std/agents by id",
            "POST /api/v1/batch": "Execute up to 32 authorized IpcRequest items in a single round trip (accepts [...] or { requests: [...] })",
            "POST /api/v1/widgets": "Upsert a KPI/progress metric card on std/widgets",
            "POST /api/v1/logs": "Append a line to std/logs",
            "POST /api/v1/channels": "Publish onto custom/<namespace>/<key> (stage, terminal, notice, ticker, or any plugin namespace)",
            "POST /api/v1/stage": "Ergonomic shortcut to broadcast a spotlight, waveform, terminal snippet, or sandboxed LayoutNode JSON card onto custom/stage/<key>",
            "POST /api/v1/display/wake": "Actively wake Screen Care soft_blackout and/or OS display sleep (alias: /api/v1/screen/wake; optional { duration_secs, reason }; bounded to 5..=300s with 60s cooldown -> 429 rate_limited; never unlocks)"
        },
        "standard_channels": {
            "stage": "Agent Live Stage (SlotStage): spotlight cards, sparkline arrays, terminal lines, or sandboxed declarative `node` (LayoutNode JSON). Multi-agent entries rotate automatically.",
            "terminal": "Live Agent Console (TerminalFeed): `{ prefix, text, tone }` lines streamed onto the dark monospace console.",
            "notice": "Multi-Source Away Notice Board (SlotChannelFeed): `{ text, tag, meta, pinned, tone }`. Use your own key (e.g. `claude`, `codex`) — NEVER overwrite `owner` (humans can post `notice/owner` directly in Control Center -> Plugins -> Away Notice Board -> Configure, or Surfaces -> Input).",
            "ticker": "Scrolling Cyberpunk Marquee (Ticker): plain strings or `{ text }` streamed horizontally with zero vertical overflow.",
            "veil": "Read-only kernel telemetry: `geometry:<surface>:<monitor>` (live AnchorBox bounds), `panels` (live unlocked Panel topology & module scopes), and `hover:<surface>:<monitor>` (privacy-preserving semantic hovered anchor_id/pressed change events, never raw cursor x/y).",
            "system-metrics": "Host telemetry (`host_cpu`, `host_memory`, `disks_summary`, `cpu_history`, `mem_history`)."
        },
        "schemas": {
            "AgentReport": {
                "type": "object",
                "required": ["id", "title", "status"],
                "properties": {
                    "id": { "type": "string", "description": "Stable unique agent card ID (e.g. 'mcode-a1b2c3')" },
                    "title": { "type": "string", "description": "Human-readable card title" },
                    "source": { "type": ["string", "null"], "description": "Agent source slug (e.g. 'claude-code', 'mcode')" },
                    "status": { "type": "string", "enum": ["pending", "running", "waiting_attention", "done", "failed", "stale"] },
                    "progress": { "type": ["number", "null"], "minimum": 0, "maximum": 100 },
                    "step": { "type": ["string", "null"], "description": "Current activity or status line" },
                    "tags": { "type": "array", "items": { "type": "string" } },
                    "ttl_secs": { "type": ["integer", "null"], "description": "Heartbeat timeout before Running -> Stale" },
                    "owner_pid": { "type": ["integer", "null"], "description": "Owning host PID; card auto-prunes immediately when that process exits" },
                    "pinned": { "type": "boolean", "default": false }
                }
            },
            "ChannelEntry": {
                "type": "object",
                "required": ["namespace", "key", "value"],
                "properties": {
                    "namespace": { "type": "string" },
                    "key": { "type": "string" },
                    "value": {},
                    "ttl_secs": { "type": ["integer", "null"] },
                    "persist": { "type": "boolean", "default": false }
                }
            },
            "Batch": {
                "type": "object",
                "required": ["requests"],
                "description": "Accepts either a bare JSON array `[...]` or `{ \"requests\": [...] }` (max 32 items, no nested batches). Authorization is all-or-nothing: if any item lacks permission, the entire batch is rejected with 403 and zero items execute. Once authorized, items execute sequentially and runtime outcomes (e.g. `ok`, `not_found`, `rate_limited`) are returned per item in `200 { \"type\": \"batch\", \"results\": [...] }`.",
                "properties": {
                    "requests": {
                        "type": "array",
                        "maxItems": 32,
                        "items": {
                            "type": "object",
                            "required": ["type"],
                            "properties": {
                                "type": {
                                    "type": "string",
                                    "enum": [
                                        "upsert_agent",
                                        "remove_agent",
                                        "upsert_widget",
                                        "remove_widget",
                                        "push_log",
                                        "publish_channel",
                                        "remove_channel",
                                        "wake_display",
                                        "upsert_panel",
                                        "remove_panel",
                                        "control_panel"
                                    ]
                                }
                            }
                        }
                    }
                },
                "item_shapes": {
                    "upsert_agent": "{ type, agent: AgentReport }",
                    "remove_agent": "{ type, id: string }",
                    "upsert_widget": "{ type, widget: WidgetItem }",
                    "remove_widget": "{ type, id: string }",
                    "push_log": "{ type, entry: { source, level, message } }",
                    "publish_channel": "{ type, entry: ChannelEntry }",
                    "remove_channel": "{ type, namespace: string, key: string }",
                    "wake_display": "{ type, duration_secs?: integer, reason?: string }",
                    "upsert_panel": "{ type, panel: PanelSpec } (requires panel.manage)",
                    "remove_panel": "{ type, id: string } (requires panel.manage)",
                    "control_panel": "{ type, id: string, patch: PanelControlPatch } (requires panel.control)"
                }
            }
        },
        "layout_primitives": [
            "column", "row", "card", "anchor", "bento_grid", "carousel", "sparkline", "ticker",
            "terminal_feed", "pixel_canvas", "action_button", "text", "badge", "progress_bar",
            "divider", "spacer", "slot_status_bar", "slot_clock", "slot_agent_list",
            "slot_widget_grid", "slot_log_stream", "slot_channel_view", "slot_channel_feed",
            "slot_stage", "slot_module", "slot_unlock_hud"
        ],
        "templates": [
            "{{now.time}}", "{{now.date}}", "{{headline}}", "{{monitor}}", "{{theme}}",
            "{{status.active_agents}}", "{{status.total_agents}}", "{{status.attention_count}}",
            "{{status.widget_count}}", "{{status.active_plugins}}", "{{status.locked_elapsed}}",
            "{{channel.<namespace>.<key>|<fallback>}}"
        ],
        "plugin_authoring": {
            "discover_dir_cli": "veil plugin dir",
            "manifest": "plugins/<id>/plugin.toml with id, name, version, permissions (bus.publish|bus.subscribe|layout.provide|display.wake), [[layouts]], [[modules]], [[overlays]] (`pointer_sprite` | `spatial_actor` | `anchor_halo`), [[controls]], optional executable `entry`",
            "zero_code_plugins": "Declarative plugins need only plugin.toml + layout/module/overlay TOML files (no binary required). Use `kind = 'spatial_actor'` to build zero-mouse event-driven & Bus-steerable full-screen companions (see plugins/cat-paw/ as template), and [[controls]] for native Control Center GUI input forms.",
            "security_red_lines": "Plugins & HTTP clients can NEVER unlock, lock, shut down, modify passwords, capture raw keystrokes, spoof builtin/foreign asset IDs, write to `custom/veil/*` or `custom/notice/owner`, declare `reserved` anchor zones, exceed 64x64 overlay sprite bounds, or spoof SlotUnlockHud/ActionButton inside SlotStage."
        },
        "layout_rules": {
            "modular_vs_preset": "[[surfaces.lock_modules]] and each Panel's [[surfaces.panels.modules]] apply ONLY when using a composable built-in layout (builtin:lock-default or builtin:panel-default). Standalone plugin presets (e.g. busy-coder:lock, busy-coder:panel, cyber-stage:lock) render their own full-canvas layout and ignore module lists.",
            "bento_grid_packing": {
                "portrait_or_1_col": "All modules stacked in 1 column: [0, 1, 2, ...]",
                "2_modules": "2 columns (60/40): Col1=[0] | Col2=[1]",
                "3_modules": "2 columns (58/42): Col1=[0] | Col2=[1, 2] (ultrawide: 3 cols [0]|[1]|[2])",
                "4_modules": "2 columns (52/48, 2x2 row-major): Col1=[0, 2] | Col2=[1, 3] (ultrawide: 3 cols [0]|[1]|[2,3])",
                "5_modules_wide": "3 columns (38/32/30): Col1=[0] | Col2=[1, 2] | Col3=[3, 4]",
                "6_plus_modules_wide": "3 columns (34/33/33, column pairs): Col1=[0, 1] | Col2=[2, 3] | Col3=[4, 5..] (overflow 6+ folds into a Smart-Stack Carousel in Col3)"
            }
        },
        "cli_capabilities": {
            "stage": "veil stage push|card|clear",
            "channel": "veil channel publish <ns> <key> --file <json_path> --ttl <secs>",
            "config": "veil config path|show|set <section.key> <val>|reload|export-theme",
            "surfaces": "veil panel list|add|remove|show|hide|z-order|move · veil layout list|use lock <id> · veil module list · veil overlay list|enable|disable · veil geometry [--json] · veil display wake [--duration <secs>] · veil capture lock|panel [--id <panel_id>] [--no-clipboard] [--raw] [--out <path>]",
            "demo_and_agents": "veil demo [--clear] · veil agent clear [--all] · veil agent remove <id>",
            "plugins": "veil plugin list|enable|disable|restart|grant|revoke|dir"
        },
        "examples": {
            "post_stage_spotlight": {
                "key": "claude",
                "title": "33/33 TESTS PASSED",
                "subtitle": "claude-code · repo",
                "text": "Refactor verified and ready for review",
                "badge": "SPOTLIGHT",
                "tone": "success",
                "sparkline": [25, 48, 72, 91, 100],
                "lines": ["$ cargo test", "ok. 33 passed"],
                "priority": 20,
                "spotlight": true,
                "ttl_secs": 300
            },
            "post_stage_custom_node": {
                "key": "agent-card",
                "title": "DYNAMIC CARD",
                "badge": "JSON",
                "tone": "info",
                "ttl_secs": 300,
                "node": {
                    "type": "column",
                    "spacing": 8,
                    "children": [
                        { "type": "badge", "label": "AGENT AUTHORED", "color": "accent" },
                        { "type": "progress_bar", "value": 85, "color": "success" }
                    ]
                }
            },
            "post_notice": {
                "namespace": "notice",
                "key": "claude",
                "ttl_secs": 600,
                "value": { "text": "PR #42 ready for review", "tag": "CLAUDE", "tone": "info" }
            }
        }
    })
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
