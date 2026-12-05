//! Request dispatcher shared by both Named Pipe/Unix Socket IPC and loopback HTTP API.

use veil_core::{HubEvent, StateHub};
use veil_protocol::{IpcRequest, IpcResponse, LockMode, PROTOCOL_VERSION, RequestEnvelope};

/// Validate version + optional auth token, apply the request to `StateHub`, and return a response.
pub fn dispatch_envelope(
    envelope: RequestEnvelope,
    hub: &StateHub,
    default_lock_mode: LockMode,
    expected_token: Option<&str>,
) -> IpcResponse {
    if envelope.version != PROTOCOL_VERSION {
        return IpcResponse::error(
            "version_mismatch",
            format!(
                "unsupported protocol version {} (expected {})",
                envelope.version, PROTOCOL_VERSION
            ),
        );
    }

    if let Some(expected) = expected_token
        && !expected.is_empty()
        && envelope.auth_token.as_deref() != Some(expected)
    {
        return IpcResponse::error("unauthorized", "missing or invalid auth token");
    }

    dispatch_request(envelope.payload, hub, default_lock_mode)
}

/// Apply an authenticated `IpcRequest` to `StateHub`.
pub fn dispatch_request(
    req: IpcRequest,
    hub: &StateHub,
    default_lock_mode: LockMode,
) -> IpcResponse {
    match req {
        IpcRequest::Ping => IpcResponse::Pong {
            version: hub.status().version,
            protocol_version: PROTOCOL_VERSION,
        },
        IpcRequest::OpenManager => {
            hub.emit(HubEvent::OpenManagerRequested);
            IpcResponse::ok("manager window focused")
        }
        IpcRequest::GetStatus => IpcResponse::Status {
            status: hub.status(),
        },
        IpcRequest::GetSnapshot => IpcResponse::Snapshot {
            snapshot: hub.snapshot(),
        },
        IpcRequest::Lock { mode } => {
            let chosen = mode.unwrap_or(default_lock_mode);
            hub.emit(HubEvent::LockRequested { mode: chosen });
            IpcResponse::ok(format!("lock requested ({chosen:?})"))
        }
        IpcRequest::Unlock { password } => {
            hub.emit(HubEvent::UnlockRequested { password });
            IpcResponse::ok("unlock attempt submitted")
        }
        IpcRequest::SetKeepAwake { enabled } => {
            hub.set_keep_awake(enabled);
            IpcResponse::ok(if enabled {
                "keep-awake enabled"
            } else {
                "keep-awake disabled"
            })
        }
        IpcRequest::SetSurfaceEnabled { surface, enabled } => {
            hub.set_surface_enabled(surface, enabled);
            IpcResponse::ok(format!(
                "surface `{}` {}",
                surface.as_str(),
                if enabled { "enabled" } else { "disabled" }
            ))
        }
        IpcRequest::UpsertAgent { agent } => {
            let id = agent.id.clone();
            hub.upsert_agent(agent);
            IpcResponse::ok(format!("agent `{id}` updated"))
        }
        IpcRequest::RemoveAgent { id } => {
            if hub.remove_agent(&id) {
                IpcResponse::ok(format!("agent `{id}` removed"))
            } else {
                IpcResponse::error("not_found", format!("agent `{id}` not found"))
            }
        }
        IpcRequest::ClearCompletedAgents => {
            let n = hub.clear_completed_agents();
            IpcResponse::ok(format!("cleared {n} completed agent(s)"))
        }
        IpcRequest::UpsertWidget { widget } => {
            let id = widget.id.clone();
            hub.upsert_widget(widget);
            IpcResponse::ok(format!("widget `{id}` updated"))
        }
        IpcRequest::RemoveWidget { id } => {
            if hub.remove_widget(&id) {
                IpcResponse::ok(format!("widget `{id}` removed"))
            } else {
                IpcResponse::error("not_found", format!("widget `{id}` not found"))
            }
        }
        IpcRequest::PushLog { entry } => {
            hub.push_log(entry);
            IpcResponse::ok("log appended")
        }
        IpcRequest::ClearLogs => {
            hub.clear_logs();
            IpcResponse::ok("logs cleared")
        }
        IpcRequest::PublishChannel { entry } => {
            let ns = entry.namespace.clone();
            let key = entry.key.clone();
            hub.publish_channel(entry);
            IpcResponse::ok(format!("channel `{ns}/{key}` published"))
        }
        IpcRequest::RemoveChannel { namespace, key } => {
            if hub.remove_channel(&namespace, &key) {
                IpcResponse::ok(format!("channel `{namespace}/{key}` removed"))
            } else {
                IpcResponse::error(
                    "not_found",
                    format!("channel `{namespace}/{key}` not found"),
                )
            }
        }
        IpcRequest::RegisterLayout { layout } => {
            let id = layout.id.clone();
            hub.register_layout(layout);
            IpcResponse::ok(format!("layout `{id}` registered"))
        }
        IpcRequest::UnregisterLayout { id } => {
            if hub.unregister_layout(&id) {
                IpcResponse::ok(format!("layout `{id}` unregistered"))
            } else {
                IpcResponse::error("not_found", format!("layout `{id}` not found or built-in"))
            }
        }
        IpcRequest::ListLayouts => {
            let (layouts, active) = hub.list_layouts();
            IpcResponse::Layouts { layouts, active }
        }
        IpcRequest::SetActiveLayout {
            surface,
            monitor_role,
            layout_id,
        } => match hub.set_active_layout(surface, monitor_role, layout_id.clone()) {
            Ok(()) => IpcResponse::ok(format!(
                "bound {:?}/{:?} to layout `{layout_id}`",
                surface, monitor_role
            )),
            Err(msg) => IpcResponse::error("invalid_layout", msg),
        },
        IpcRequest::ListPlugins => IpcResponse::Plugins {
            plugins: hub.list_plugins(),
        },
        IpcRequest::PluginAction { id, action } => {
            hub.emit(HubEvent::PluginActionRequested {
                id: id.clone(),
                action,
            });
            IpcResponse::ok(format!("plugin `{id}` action `{action:?}` queued"))
        }
        IpcRequest::ReloadConfig => {
            hub.emit(HubEvent::ConfigReloadRequested);
            IpcResponse::ok("config reload requested")
        }
        IpcRequest::CaptureSurface {
            surface,
            secondary,
            card_style,
            watermark,
        } => {
            hub.emit(HubEvent::CaptureSurfaceRequested {
                surface,
                secondary,
                card_style,
                watermark,
            });
            IpcResponse::ok(format!("capture scheduled ({})", surface.as_str()))
        }
        IpcRequest::Shutdown => {
            hub.emit(HubEvent::ShutdownRequested);
            IpcResponse::ok("shutdown requested")
        }
    }
}
