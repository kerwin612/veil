//! Request dispatcher shared by both Named Pipe/Unix Socket IPC and loopback HTTP API.

use std::time::Duration;
use veil_core::{HubEvent, StateHub, WakeSource};
use veil_protocol::{IpcRequest, IpcResponse, LockMode, PROTOCOL_VERSION, RequestEnvelope};

/// Validate version + optional auth token, apply the request to `StateHub`, and await
/// completion for asynchronous GPU operations such as `CaptureSurface`.
pub async fn dispatch_envelope_async(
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

    if let IpcRequest::CaptureSurface {
        surface,
        secondary,
        instance_id,
        card_style,
        watermark,
        copy_to_clipboard,
        save,
        out_path,
    } = envelope.payload
    {
        let (capture_id, rx) = hub.register_capture_waiter();
        hub.emit(HubEvent::CaptureSurfaceRequested {
            capture_id: Some(capture_id),
            surface,
            secondary,
            instance_id,
            card_style,
            watermark,
            copy_to_clipboard,
            save,
            out_path,
        });
        return match tokio::time::timeout(Duration::from_secs(6), rx).await {
            Ok(Ok(Ok(out))) => IpcResponse::CaptureResult {
                path: out.path,
                width: out.width,
                height: out.height,
                rendered_at: out.rendered_at,
                copied_to_clipboard: out.copied_to_clipboard,
            },
            Ok(Ok(Err(msg))) => IpcResponse::error("capture_failed", msg),
            Ok(Err(_)) | Err(_) => IpcResponse::error(
                "capture_timeout",
                format!(
                    "timed out waiting for GPU capture ({}); ensure the target surface or panel is visible before capturing",
                    surface.as_str()
                ),
            ),
        };
    }

    dispatch_request(envelope.payload, hub, default_lock_mode)
}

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
        IpcRequest::WakeDisplay {
            duration_secs,
            reason,
        } => match hub.request_display_wake(WakeSource::LocalCli, duration_secs, reason) {
            Ok(msg) => IpcResponse::ok(msg),
            Err(retry_after) => IpcResponse::error(
                "rate_limited",
                format!("display wake cooldown active (retry in {retry_after}s)"),
            ),
        },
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
        IpcRequest::ClearAllAgents => {
            let n = hub.clear_all_agents();
            IpcResponse::ok(format!("cleared {n} agent(s)"))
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
            if hub.register_layout(layout) {
                IpcResponse::ok(format!("layout `{id}` registered"))
            } else {
                IpcResponse::error(
                    "forbidden",
                    format!("layout ID `{id}` is empty or reserved (`builtin:*`)"),
                )
            }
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
        IpcRequest::ListModules => IpcResponse::Modules {
            modules: hub.list_modules(),
        },
        IpcRequest::ListOverlays => {
            let (overlays, active_lock) = hub.list_overlays();
            IpcResponse::Overlays {
                overlays,
                active_lock,
            }
        }
        IpcRequest::GetGeometry => IpcResponse::Geometry {
            surfaces: hub.list_geometries(),
        },
        IpcRequest::ListPanels => IpcResponse::Panels {
            panels: hub.list_panels(),
        },
        IpcRequest::UpsertPanel { panel } => match hub.upsert_panel(panel, false) {
            Ok(dto) => IpcResponse::ok(format!("panel `{}` upserted", dto.spec.id)),
            Err(msg) => IpcResponse::error("panel_error", msg),
        },
        IpcRequest::RemovePanel { id } => match hub.remove_panel(&id, false) {
            Ok(()) => IpcResponse::ok(format!("panel `{id}` removed")),
            Err(msg) => IpcResponse::error("panel_error", msg),
        },
        IpcRequest::ClearEphemeralPanels => {
            let n = hub.clear_ephemeral_panels();
            IpcResponse::ok(format!("dismissed {n} temporary panel(s)"))
        }
        IpcRequest::ControlPanel { id, patch } => match hub.control_panel(&id, patch, false) {
            Ok(dto) => IpcResponse::ok(format!(
                "panel `{}` updated (visible={}, z={})",
                dto.spec.id,
                dto.visible,
                dto.effective_z.as_str()
            )),
            Err(msg) => IpcResponse::error("panel_error", msg),
        },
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
        IpcRequest::SetPluginGrant {
            plugin_id,
            permission,
            granted,
        } => {
            hub.set_plugin_grant(&plugin_id, permission, granted);
            IpcResponse::ok(format!(
                "{} `{}` for plugin `{plugin_id}`",
                if granted { "granted" } else { "revoked" },
                permission.as_str()
            ))
        }
        IpcRequest::ReloadConfig => {
            hub.emit(HubEvent::ConfigReloadRequested);
            IpcResponse::ok("config reload requested")
        }
        IpcRequest::CaptureSurface {
            surface,
            secondary,
            instance_id,
            card_style,
            watermark,
            copy_to_clipboard,
            save,
            out_path,
        } => {
            hub.emit(HubEvent::CaptureSurfaceRequested {
                capture_id: None,
                surface,
                secondary,
                instance_id,
                card_style,
                watermark,
                copy_to_clipboard,
                save,
                out_path,
            });
            IpcResponse::ok(format!("capture scheduled ({})", surface.as_str()))
        }
        IpcRequest::Batch { requests } => {
            const MAX_BATCH: usize = 32;
            if requests.len() > MAX_BATCH {
                return IpcResponse::error(
                    "batch_too_large",
                    format!("batch exceeds maximum size of {MAX_BATCH} requests"),
                );
            }
            let mut results = Vec::with_capacity(requests.len());
            for inner in requests {
                if matches!(inner, IpcRequest::Batch { .. }) {
                    results.push(IpcResponse::error(
                        "nested_batch",
                        "nested batch requests are not allowed",
                    ));
                } else {
                    results.push(dispatch_request(inner, hub, default_lock_mode));
                }
            }
            IpcResponse::Batch { results }
        }
        IpcRequest::Shutdown => {
            hub.emit(HubEvent::ShutdownRequested);
            IpcResponse::ok("shutdown requested")
        }
    }
}
