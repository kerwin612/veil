//! Out-of-process Plugin Host & Supervisor managing declarative and process-based plugins.

use crate::manifest::{DiscoveredPlugin, discover_plugins};
use crate::permissions::authorize_plugin_request;
use std::collections::{HashMap, HashSet};
use std::path::PathBuf;
use std::process::Stdio;
use std::sync::Arc;
use std::time::Duration;
use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader};
use tokio::process::Command;
use tokio::sync::Mutex;
use tokio::task::JoinHandle;
use tracing::{debug, info, warn};
use veil_core::{HubEvent, StateHub, WakeSource};
use veil_protocol::{
    HostToPluginMessage, IpcRequest, IpcResponse, LockMode, PROTOCOL_VERSION, PluginActionKind,
    PluginPermission, PluginState, PluginStatusDto, PluginToHostMessage,
};

#[cfg(target_os = "windows")]
const CREATE_NO_WINDOW: u32 = 0x0800_0000;

const MAX_AUTO_RESTARTS: u32 = 5;

struct ManagedPlugin {
    discovered: DiscoveredPlugin,
    disabled: bool,
    provided_layouts: Vec<String>,
    task: Option<JoinHandle<()>>,
}

/// Unified Microkernel Plugin Host supervising all discovered plugins.
#[derive(Clone)]
pub struct PluginHost {
    hub: StateHub,
    default_lock_mode: LockMode,
    search_dirs: Vec<PathBuf>,
    disabled_ids: Arc<HashSet<String>>,
    enabled_opt_in_ids: Arc<HashSet<String>>,
    plugins: Arc<Mutex<HashMap<String, ManagedPlugin>>>,
}

impl PluginHost {
    pub fn new(
        hub: StateHub,
        default_lock_mode: LockMode,
        search_dirs: Vec<PathBuf>,
        disabled_ids: &[String],
        enabled_opt_in_ids: &[String],
    ) -> Self {
        let disabled_set: HashSet<&str> = disabled_ids.iter().map(String::as_str).collect();
        let opt_in_set: HashSet<&str> = enabled_opt_in_ids.iter().map(String::as_str).collect();
        let discovered = discover_plugins(&search_dirs);
        let mut map = HashMap::new();

        for d in discovered {
            let id = d.manifest.id.clone();
            let is_disabled = disabled_set.contains(id.as_str())
                || (!d.manifest.default_enabled && !opt_in_set.contains(id.as_str()));
            map.insert(
                id,
                ManagedPlugin {
                    discovered: d,
                    disabled: is_disabled,
                    provided_layouts: Vec::new(),
                    task: None,
                },
            );
        }

        Self {
            hub,
            default_lock_mode,
            search_dirs,
            disabled_ids: Arc::new(disabled_ids.iter().cloned().collect()),
            enabled_opt_in_ids: Arc::new(enabled_opt_in_ids.iter().cloned().collect()),
            plugins: Arc::new(Mutex::new(map)),
        }
    }

    /// Start all enabled discovered plugins and attach to `HubEvent::PluginActionRequested`.
    pub async fn start_all(&self) {
        let ids: Vec<String> = {
            let guard = self.plugins.lock().await;
            guard.keys().cloned().collect()
        };

        for id in ids {
            let disabled = {
                let guard = self.plugins.lock().await;
                guard.get(&id).map(|p| p.disabled).unwrap_or(true)
            };
            if disabled {
                self.publish_status(&id, PluginState::Disabled, 0, None)
                    .await;
            } else {
                self.start_plugin(&id).await;
            }
        }

        // Listen for runtime `veil plugin enable/disable/restart` actions.
        let host = self.clone();
        let mut rx = self.hub.subscribe();
        tokio::spawn(async move {
            loop {
                match rx.recv().await {
                    Ok(HubEvent::PluginActionRequested { id, action }) => {
                        host.handle_action(&id, action).await;
                    }
                    Ok(HubEvent::ConfigReloadRequested) => {
                        // Pick up newly dropped plugin folders without a daemon restart.
                        host.rescan_and_start_new().await;
                    }
                    Ok(HubEvent::ShutdownRequested) => {
                        host.stop_all().await;
                        break;
                    }
                    Err(tokio::sync::broadcast::error::RecvError::Lagged(_)) => continue,
                    Err(tokio::sync::broadcast::error::RecvError::Closed) => break,
                    _ => {}
                }
            }
        });
    }

    /// Re-scan search directories: register newly added plugins and refresh the cached
    /// manifest of existing ones. Returns the ids of newly discovered plugins.
    pub async fn rescan(&self) -> Vec<String> {
        let discovered = discover_plugins(&self.search_dirs);
        let mut guard = self.plugins.lock().await;
        let mut added = Vec::new();
        for d in discovered {
            let id = d.manifest.id.clone();
            match guard.get_mut(&id) {
                Some(existing) => existing.discovered = d,
                None => {
                    added.push(id.clone());
                    let is_disabled = self.disabled_ids.contains(&id)
                        || (!d.manifest.default_enabled && !self.enabled_opt_in_ids.contains(&id));
                    guard.insert(
                        id.clone(),
                        ManagedPlugin {
                            discovered: d,
                            disabled: is_disabled,
                            provided_layouts: Vec::new(),
                            task: None,
                        },
                    );
                }
            }
        }
        added
    }

    /// Rescan plugin directories and start any newly discovered (enabled) plugins.
    pub async fn rescan_and_start_new(&self) {
        for id in self.rescan().await {
            let disabled = {
                let guard = self.plugins.lock().await;
                guard.get(&id).map(|p| p.disabled).unwrap_or(true)
            };
            if disabled {
                self.publish_status(&id, PluginState::Disabled, 0, None)
                    .await;
            } else {
                info!(plugin = %id, "discovered new plugin on rescan");
                self.start_plugin(&id).await;
            }
        }
    }

    /// Re-read a single plugin's `plugin.toml` from disk (so manifest edits apply on restart).
    async fn refresh_manifest(&self, id: &str) {
        let mut guard = self.plugins.lock().await;
        if let Some(entry) = guard.get_mut(id) {
            match DiscoveredPlugin::load(&entry.discovered.dir) {
                Ok(fresh) if fresh.manifest.id == id => entry.discovered = fresh,
                Ok(fresh) => warn!(
                    plugin = id,
                    new_id = %fresh.manifest.id,
                    "plugin.toml id changed on disk; keeping cached manifest (restart Veil to re-register)"
                ),
                Err(err) => {
                    warn!(plugin = id, %err, "failed to re-read plugin.toml; keeping cached manifest")
                }
            }
        }
    }

    pub async fn handle_action(&self, id: &str, action: PluginActionKind) {
        match action {
            PluginActionKind::Enable => {
                {
                    let mut guard = self.plugins.lock().await;
                    if let Some(p) = guard.get_mut(id) {
                        p.disabled = false;
                    }
                }
                self.refresh_manifest(id).await;
                self.start_plugin(id).await;
            }
            PluginActionKind::Disable => {
                self.stop_plugin(id, true).await;
            }
            PluginActionKind::Restart => {
                self.stop_plugin(id, false).await;
                self.refresh_manifest(id).await;
                self.start_plugin(id).await;
                // Also register any plugin folders dropped in since the last scan.
                self.rescan_and_start_new().await;
            }
        }
    }

    pub async fn start_plugin(&self, id: &str) {
        let (discovered, has_entry) = {
            let mut guard = self.plugins.lock().await;
            let Some(entry) = guard.get_mut(id) else {
                return;
            };
            if let Some(t) = entry.task.take() {
                t.abort();
            }
            entry.provided_layouts.clear();
            let has_entry = entry.discovered.manifest.entry.is_some();
            (entry.discovered.clone(), has_entry)
        };

        // 1. Register any static declarative layouts declared in `plugin.toml`.
        let mut registered_layouts = Vec::new();
        if !discovered.manifest.layouts.is_empty() {
            if discovered.has_permission(PluginPermission::LayoutProvide) {
                match discovered.load_static_layouts() {
                    Ok(regs) => {
                        for reg in regs {
                            registered_layouts.push(reg.id.clone());
                            self.hub.register_layout(reg);
                        }
                    }
                    Err(err) => {
                        warn!(plugin = id, %err, "failed to load static layouts");
                        self.publish_status(id, PluginState::Crashed, 0, Some(err.to_string()))
                            .await;
                        return;
                    }
                }
            } else {
                warn!(
                    plugin = id,
                    "plugin declared static layouts without `layout.provide` permission"
                );
            }
        }

        // 1b. Register any composable surface modules declared in `plugin.toml`.
        if !discovered.manifest.modules.is_empty() {
            if discovered.has_permission(PluginPermission::LayoutProvide) {
                match discovered.load_static_modules() {
                    Ok(mods) => {
                        for m in mods {
                            self.hub.register_module(m);
                        }
                    }
                    Err(err) => {
                        warn!(plugin = id, %err, "failed to load static modules");
                    }
                }
            } else {
                warn!(
                    plugin = id,
                    "plugin declared static modules without `layout.provide` permission"
                );
            }
        }

        // 1c. Register any full-screen transparent overlays declared in `plugin.toml`.
        if !discovered.manifest.overlays.is_empty() {
            if discovered.has_permission(PluginPermission::LayoutProvide) {
                match discovered.load_static_overlays() {
                    Ok(overlays) => {
                        for ov in overlays {
                            self.hub.register_overlay(ov);
                        }
                    }
                    Err(err) => {
                        warn!(plugin = id, %err, "failed to load static overlays");
                    }
                }
            } else {
                warn!(
                    plugin = id,
                    "plugin declared static overlays without `layout.provide` permission"
                );
            }
        }

        {
            let mut guard = self.plugins.lock().await;
            if let Some(entry) = guard.get_mut(id) {
                entry.provided_layouts = registered_layouts;
            }
        }

        // Pure declarative plugin (no background process needed).
        if !has_entry {
            info!(plugin = id, "loaded declarative Veil plugin");
            self.publish_status(id, PluginState::StaticLoaded, 0, None)
                .await;
            return;
        }

        // 2. Managed out-of-process plugin task with stdio JSON-RPC + backoff restarts.
        let host = self.clone();
        let plugin_id = id.to_string();
        let task = tokio::spawn(async move {
            host.supervise_process(discovered).await;
        });

        let mut guard = self.plugins.lock().await;
        if let Some(entry) = guard.get_mut(&plugin_id) {
            entry.task = Some(task);
        }
    }

    pub async fn stop_plugin(&self, id: &str, mark_disabled: bool) {
        self.hub.unregister_layouts_by_provider(id);
        self.hub.unregister_modules_by_provider(id);
        self.hub.unregister_overlays_by_provider(id);
        {
            let mut guard = self.plugins.lock().await;
            if let Some(entry) = guard.get_mut(id) {
                if let Some(t) = entry.task.take() {
                    t.abort();
                }
                entry.provided_layouts.clear();
                if mark_disabled {
                    entry.disabled = true;
                }
            }
        }
        let state = if mark_disabled {
            PluginState::Disabled
        } else {
            PluginState::Stopped
        };
        self.publish_status(id, state, 0, None).await;
    }

    pub async fn stop_all(&self) {
        let ids: Vec<String> = {
            let guard = self.plugins.lock().await;
            guard.keys().cloned().collect()
        };
        for id in ids {
            self.stop_plugin(&id, false).await;
        }
    }

    async fn supervise_process(&self, plugin: DiscoveredPlugin) {
        let id = plugin.manifest.id.clone();
        let mut restarts: u32 = 0;

        loop {
            let Some(exe) = plugin.resolve_entry() else {
                self.publish_status(
                    &id,
                    PluginState::Crashed,
                    restarts,
                    Some("missing entry command".into()),
                )
                .await;
                return;
            };

            let mut cmd = Command::new(&exe);
            cmd.current_dir(&plugin.dir)
                .args(&plugin.manifest.args)
                .envs(&plugin.manifest.env)
                .env("VEIL_PLUGIN_ID", &id)
                .env("VEIL_PROTOCOL_VERSION", PROTOCOL_VERSION.to_string())
                .stdin(Stdio::piped())
                .stdout(Stdio::piped())
                .stderr(Stdio::null())
                .kill_on_drop(true);

            #[cfg(target_os = "windows")]
            cmd.creation_flags(CREATE_NO_WINDOW);

            let mut child = match cmd.spawn() {
                Ok(c) => c,
                Err(err) => {
                    warn!(plugin = %id, exe = %exe.display(), %err, "failed to spawn plugin");
                    self.publish_status(&id, PluginState::Crashed, restarts, Some(err.to_string()))
                        .await;
                    return;
                }
            };

            let Some(mut stdin) = child.stdin.take() else {
                return;
            };
            let Some(stdout) = child.stdout.take() else {
                return;
            };

            info!(plugin = %id, exe = %exe.display(), "started Veil plugin process");
            self.publish_status(&id, PluginState::Running, restarts, None)
                .await;

            // Send Welcome handshake immediately.
            let welcome = HostToPluginMessage::Welcome {
                veil_version: self.hub.status().version,
                protocol_version: PROTOCOL_VERSION,
                granted_permissions: plugin.manifest.permissions.clone(),
            };
            if write_json_line(&mut stdin, &welcome).await.is_err() {
                let _ = child.kill().await;
            }

            let stdin = Arc::new(Mutex::new(stdin));

            // Forward targeted `ui_action` events to the owning plugin, and Bus events
            // (`snapshot_changed` debounced at 250ms, `lock_requested`) when `bus.subscribe` is granted.
            let can_subscribe = plugin.has_permission(PluginPermission::BusSubscribe);
            let target_plugin_id = id.clone();
            let event_forwarder = {
                let mut rx = self.hub.subscribe();
                let stdin_ev = Arc::clone(&stdin);
                Some(tokio::spawn(async move {
                    let mut last_snapshot_sent =
                        std::time::Instant::now() - Duration::from_secs(10);
                    loop {
                        match rx.recv().await {
                            Ok(HubEvent::PluginUiAction {
                                plugin_id,
                                action,
                                payload,
                            }) if plugin_id == target_plugin_id => {
                                let msg = HostToPluginMessage::Event {
                                    event: "ui_action".into(),
                                    payload: serde_json::json!({
                                        "action": action,
                                        "payload": payload,
                                    }),
                                };
                                let mut s = stdin_ev.lock().await;
                                if write_json_line(&mut s, &msg).await.is_err() {
                                    break;
                                }
                            }
                            Ok(HubEvent::SnapshotChanged { revision }) if can_subscribe => {
                                if last_snapshot_sent.elapsed() < Duration::from_millis(250) {
                                    continue;
                                }
                                last_snapshot_sent = std::time::Instant::now();
                                let msg = HostToPluginMessage::Event {
                                    event: "snapshot_changed".into(),
                                    payload: serde_json::json!({ "revision": revision }),
                                };
                                let mut s = stdin_ev.lock().await;
                                if write_json_line(&mut s, &msg).await.is_err() {
                                    break;
                                }
                            }
                            Ok(HubEvent::LockRequested { mode }) if can_subscribe => {
                                let msg = HostToPluginMessage::Event {
                                    event: "lock_requested".into(),
                                    payload: serde_json::json!({ "mode": mode }),
                                };
                                let mut s = stdin_ev.lock().await;
                                if write_json_line(&mut s, &msg).await.is_err() {
                                    break;
                                }
                            }
                            Err(tokio::sync::broadcast::error::RecvError::Lagged(_)) => continue,
                            Err(tokio::sync::broadcast::error::RecvError::Closed) => break,
                            _ => {}
                        }
                    }
                }))
            };

            // Read JSON-RPC requests from plugin stdout.
            let mut reader = BufReader::new(stdout);
            let mut line = String::new();
            loop {
                line.clear();
                match reader.read_line(&mut line).await {
                    Ok(0) => break,
                    Ok(_) => {
                        let trimmed = line.trim();
                        if trimmed.is_empty() {
                            continue;
                        }
                        match serde_json::from_str::<PluginToHostMessage>(trimmed) {
                            Ok(PluginToHostMessage::Hello { .. }) => {
                                debug!(plugin = %id, "received plugin hello");
                            }
                            Ok(PluginToHostMessage::Request {
                                correlation_id,
                                request,
                            }) => {
                                let effective =
                                    plugin.effective_permissions(&self.hub.plugin_grants(&id));
                                let resp =
                                    self.execute_plugin_request(&id, &effective, *request).await;
                                let reply = HostToPluginMessage::Response {
                                    correlation_id,
                                    response: Box::new(resp),
                                };
                                let mut s = stdin.lock().await;
                                let _ = write_json_line(&mut s, &reply).await;
                            }
                            Err(err) => {
                                debug!(plugin = %id, %err, "ignoring malformed plugin stdout line");
                            }
                        }
                    }
                    Err(_) => break,
                }
            }

            if let Some(f) = event_forwarder {
                f.abort();
            }

            let exit = child.wait().await;
            let err_msg = format!("exited ({exit:?})");
            warn!(plugin = %id, %err_msg, "plugin process stopped");

            if !plugin.manifest.auto_restart || restarts >= MAX_AUTO_RESTARTS {
                self.publish_status(&id, PluginState::Crashed, restarts, Some(err_msg))
                    .await;
                return;
            }

            restarts += 1;
            self.publish_status(&id, PluginState::Crashed, restarts, Some(err_msg))
                .await;
            let backoff_secs = (1u64 << restarts.min(4)).min(15);
            tokio::time::sleep(Duration::from_secs(backoff_secs)).await;
        }
    }

    async fn execute_plugin_request(
        &self,
        plugin_id: &str,
        granted: &[PluginPermission],
        req: IpcRequest,
    ) -> IpcResponse {
        let authorized = match authorize_plugin_request(plugin_id, granted, req) {
            Ok(r) => r,
            Err(denied) => return *denied,
        };

        // Track dynamic layouts provided by this plugin.
        if let IpcRequest::RegisterLayout { ref layout } = authorized {
            let mut guard = self.plugins.lock().await;
            if let Some(p) = guard.get_mut(plugin_id)
                && !p.provided_layouts.contains(&layout.id)
            {
                p.provided_layouts.push(layout.id.clone());
            }
        }

        apply_authorized_request(authorized, plugin_id, &self.hub, self.default_lock_mode)
    }

    async fn publish_status(
        &self,
        id: &str,
        state: PluginState,
        restarts: u32,
        last_error: Option<String>,
    ) {
        let dto = {
            let guard = self.plugins.lock().await;
            let Some(p) = guard.get(id) else {
                return;
            };
            let granted = self.hub.plugin_grants(id);
            PluginStatusDto {
                id: p.discovered.manifest.id.clone(),
                name: p.discovered.manifest.name.clone(),
                version: p.discovered.manifest.version.clone(),
                description: p.discovered.manifest.description.clone(),
                state,
                permissions: p.discovered.manifest.permissions.clone(),
                optional_permissions: p.discovered.manifest.optional_permissions.clone(),
                granted_permissions: granted,
                provided_layouts: p.provided_layouts.clone(),
                controls: p.discovered.manifest.controls.clone(),
                restarts,
                last_error,
                path: p.discovered.dir.display().to_string(),
            }
        };
        self.hub.upsert_plugin_status(dto);
    }
}

fn apply_authorized_request(
    req: IpcRequest,
    plugin_id: &str,
    hub: &StateHub,
    default_lock_mode: LockMode,
) -> IpcResponse {
    match req {
        IpcRequest::Ping => IpcResponse::Pong {
            version: hub.status().version,
            protocol_version: PROTOCOL_VERSION,
        },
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
        IpcRequest::SetKeepAwake { enabled } => {
            hub.set_keep_awake(enabled);
            IpcResponse::ok("keep-awake updated")
        }
        IpcRequest::UpsertAgent { agent } => {
            hub.upsert_agent(agent);
            IpcResponse::ok("agent updated")
        }
        IpcRequest::RemoveAgent { id } => {
            if hub.remove_agent(&id) {
                IpcResponse::ok("agent removed")
            } else {
                IpcResponse::error("not_found", "agent not found")
            }
        }
        IpcRequest::ClearCompletedAgents => {
            let n = hub.clear_completed_agents();
            IpcResponse::ok(format!("cleared {n}"))
        }
        IpcRequest::ClearAllAgents => {
            let n = hub.clear_all_agents();
            IpcResponse::ok(format!("cleared {n}"))
        }
        IpcRequest::UpsertWidget { widget } => {
            hub.upsert_widget(widget);
            IpcResponse::ok("widget updated")
        }
        IpcRequest::RemoveWidget { id } => {
            if hub.remove_widget(&id) {
                IpcResponse::ok("widget removed")
            } else {
                IpcResponse::error("not_found", "widget not found")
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
            hub.publish_channel(entry);
            IpcResponse::ok("channel published")
        }
        IpcRequest::RemoveChannel { namespace, key } => {
            if hub.remove_channel(&namespace, &key) {
                IpcResponse::ok("channel entry removed")
            } else {
                IpcResponse::error("not_found", "channel entry not found")
            }
        }
        IpcRequest::RegisterLayout { layout } => {
            let id = layout.id.clone();
            hub.register_layout(layout);
            IpcResponse::ok(format!("layout `{id}` registered"))
        }
        IpcRequest::UnregisterLayout { id } => {
            if hub.unregister_layout(&id) {
                IpcResponse::ok("layout unregistered")
            } else {
                IpcResponse::error("not_found", "layout not found")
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
        IpcRequest::UpsertPanel { panel } => match hub.upsert_panel(panel, true) {
            Ok(dto) => IpcResponse::ok(format!("panel `{}` upserted", dto.spec.id)),
            Err(msg) => IpcResponse::error("panel_error", msg),
        },
        IpcRequest::RemovePanel { id } => match hub.remove_panel(&id, true) {
            Ok(()) => IpcResponse::ok(format!("panel `{id}` removed")),
            Err(msg) => IpcResponse::error("panel_error", msg),
        },
        IpcRequest::ClearEphemeralPanels => {
            let n = hub.clear_ephemeral_panels();
            IpcResponse::ok(format!("dismissed {n} temporary panel(s)"))
        }
        IpcRequest::ControlPanel { id, patch } => match hub.control_panel(&id, patch, true) {
            Ok(dto) => IpcResponse::ok(format!(
                "panel `{}` updated (visible={}, z={})",
                dto.spec.id,
                dto.visible,
                dto.effective_z.as_str()
            )),
            Err(msg) => IpcResponse::error("panel_error", msg),
        },
        IpcRequest::ListPlugins => IpcResponse::Plugins {
            plugins: hub.list_plugins(),
        },
        IpcRequest::WakeDisplay {
            duration_secs,
            reason,
        } => match hub.request_display_wake(
            WakeSource::Plugin(plugin_id.to_string()),
            duration_secs,
            reason,
        ) {
            Ok(msg) => IpcResponse::ok(msg),
            Err(retry_after) => IpcResponse::error(
                "rate_limited",
                format!("display wake cooldown active (retry in {retry_after}s)"),
            ),
        },
        IpcRequest::Batch { requests } => {
            let results = requests
                .into_iter()
                .map(|inner| apply_authorized_request(inner, plugin_id, hub, default_lock_mode))
                .collect();
            IpcResponse::Batch { results }
        }
        _ => IpcResponse::error("forbidden", "request not permitted for plugins"),
    }
}

async fn write_json_line(
    stdin: &mut tokio::process::ChildStdin,
    msg: &HostToPluginMessage,
) -> std::io::Result<()> {
    let mut s = serde_json::to_string(msg)
        .map_err(|e| std::io::Error::new(std::io::ErrorKind::InvalidData, e))?;
    s.push('\n');
    stdin.write_all(s.as_bytes()).await?;
    stdin.flush().await
}
