//! Strict least-privilege permission gate enforcing Veil's security red lines for plugins.

use veil_protocol::{IpcRequest, IpcResponse, PluginPermission};

/// Validate whether a plugin with `granted` permissions is allowed to execute `req`,
/// normalizing ownership fields (such as `layout.provider`) so plugins cannot spoof each other.
pub fn authorize_plugin_request(
    plugin_id: &str,
    granted: &[PluginPermission],
    mut req: IpcRequest,
) -> Result<IpcRequest, Box<IpcResponse>> {
    let deny = |code: &str, msg: String| Err(Box::new(IpcResponse::error(code, msg)));
    let has = |p: PluginPermission| granted.contains(&p);

    match &mut req {
        // ---- Hard security red lines: NEVER grantable to any plugin ----
        IpcRequest::Unlock { .. } => {
            return deny(
                "forbidden",
                "security policy: plugins cannot unlock or access authentication".into(),
            );
        }
        IpcRequest::Shutdown => {
            return deny(
                "forbidden",
                "security policy: plugins cannot shut down Veil daemon".into(),
            );
        }
        IpcRequest::SetActiveLayout { .. } => {
            return deny(
                "forbidden",
                "arbitration policy: plugins register candidate layouts; only the user selects active layouts".into(),
            );
        }
        IpcRequest::PluginAction { .. }
        | IpcRequest::SetPluginGrant { .. }
        | IpcRequest::OpenManager
        | IpcRequest::CaptureSurface { .. } => {
            return deny(
                "forbidden",
                "security policy: plugins cannot modify grants, capture screenshots, or control other plugins".into(),
            );
        }
        IpcRequest::ReloadConfig => {
            return deny(
                "forbidden",
                "security policy: plugins cannot reload daemon configuration".into(),
            );
        }

        // ---- Read-only queries (desensitized; never expose password data) ----
        IpcRequest::Ping
        | IpcRequest::GetStatus
        | IpcRequest::GetSnapshot
        | IpcRequest::ListLayouts
        | IpcRequest::ListModules
        | IpcRequest::ListOverlays
        | IpcRequest::GetGeometry
        | IpcRequest::ListPanels
        | IpcRequest::ListPlugins => {}

        // ---- Bus publishing (`bus.publish`) ----
        IpcRequest::UpsertAgent { .. }
        | IpcRequest::RemoveAgent { .. }
        | IpcRequest::ClearCompletedAgents
        | IpcRequest::ClearAllAgents
        | IpcRequest::UpsertWidget { .. }
        | IpcRequest::RemoveWidget { .. }
        | IpcRequest::PushLog { .. }
        | IpcRequest::ClearLogs => {
            if !has(PluginPermission::BusPublish) {
                return deny(
                    "permission_denied",
                    format!("plugin `{plugin_id}` lacks `bus.publish` permission"),
                );
            }
        }
        IpcRequest::PublishChannel { entry } => {
            if !has(PluginPermission::BusPublish) {
                return deny(
                    "permission_denied",
                    format!("plugin `{plugin_id}` lacks `bus.publish` permission"),
                );
            }
            if entry.namespace.eq_ignore_ascii_case("veil") {
                return deny(
                    "forbidden",
                    "security policy: `custom/veil/*` is kernel-owned telemetry and read-only for plugins"
                        .into(),
                );
            }
            if entry.namespace.eq_ignore_ascii_case("notice")
                && entry.key.eq_ignore_ascii_case("owner")
            {
                return deny(
                    "forbidden",
                    "security policy: `custom/notice/owner` is reserved for the human owner; publish under your own key (e.g. `notice/<agent>`)"
                        .into(),
                );
            }
        }
        IpcRequest::RemoveChannel { namespace, key } => {
            if !has(PluginPermission::BusPublish) {
                return deny(
                    "permission_denied",
                    format!("plugin `{plugin_id}` lacks `bus.publish` permission"),
                );
            }
            if namespace.eq_ignore_ascii_case("veil") {
                return deny(
                    "forbidden",
                    "security policy: `custom/veil/*` is kernel-owned telemetry and cannot be removed by plugins"
                        .into(),
                );
            }
            if namespace.eq_ignore_ascii_case("notice") && key.eq_ignore_ascii_case("owner") {
                return deny(
                    "forbidden",
                    "security policy: `custom/notice/owner` is reserved for the human owner".into(),
                );
            }
        }

        // ---- Layout registration (`layout.provide`) ----
        IpcRequest::RegisterLayout { layout } => {
            if !has(PluginPermission::LayoutProvide) {
                return deny(
                    "permission_denied",
                    format!("plugin `{plugin_id}` lacks `layout.provide` permission"),
                );
            }
            if layout.id.starts_with("builtin:") {
                return deny(
                    "forbidden",
                    "plugins cannot overwrite `builtin:*` layout IDs".into(),
                );
            }
            // Enforce canonical namespace ownership so Plugin A cannot overwrite Plugin C.
            layout.provider = plugin_id.to_string();
            if !layout.id.starts_with(&format!("{plugin_id}:")) {
                layout.id = format!("{plugin_id}:{}", layout.id);
            }
        }
        IpcRequest::UnregisterLayout { id } => {
            if !has(PluginPermission::LayoutProvide) {
                return deny(
                    "permission_denied",
                    format!("plugin `{plugin_id}` lacks `layout.provide` permission"),
                );
            }
            if !id.starts_with(&format!("{plugin_id}:")) {
                return deny(
                    "forbidden",
                    format!("plugin `{plugin_id}` may only unregister its own layouts"),
                );
            }
        }

        // ---- Session control (`session.lock` / `session.keep_awake`) ----
        IpcRequest::Lock { .. } => {
            if !has(PluginPermission::SessionLock) {
                return deny(
                    "permission_denied",
                    format!("plugin `{plugin_id}` lacks `session.lock` permission"),
                );
            }
        }
        IpcRequest::SetKeepAwake { .. } => {
            if !has(PluginPermission::KeepAwake) {
                return deny(
                    "permission_denied",
                    format!("plugin `{plugin_id}` lacks `session.keep_awake` permission"),
                );
            }
        }
        IpcRequest::WakeDisplay { .. } => {
            if !has(PluginPermission::DisplayWake) {
                return deny(
                    "permission_denied",
                    format!("plugin `{plugin_id}` lacks `display.wake` permission"),
                );
            }
        }

        // ---- Unlocked Panel orchestration (explicitly user-granted capabilities) ----
        IpcRequest::ControlPanel { .. } => {
            if !(has(PluginPermission::PanelControl) || has(PluginPermission::PanelManage)) {
                return deny(
                    "permission_denied",
                    format!(
                        "plugin `{plugin_id}` lacks user-granted `panel.control` permission (grant via Control Center -> Plugins or `veil plugin grant {plugin_id} panel.control`)"
                    ),
                );
            }
        }
        IpcRequest::UpsertPanel { .. }
        | IpcRequest::RemovePanel { .. }
        | IpcRequest::ClearEphemeralPanels => {
            if !has(PluginPermission::PanelManage) {
                return deny(
                    "permission_denied",
                    format!(
                        "plugin `{plugin_id}` lacks user-granted `panel.manage` permission (grant via Control Center -> Plugins or `veil plugin grant {plugin_id} panel.manage`)"
                    ),
                );
            }
        }
        IpcRequest::Batch { requests } => {
            const MAX_BATCH: usize = 32;
            if requests.len() > MAX_BATCH {
                return deny(
                    "batch_too_large",
                    format!("batch exceeds maximum size of {MAX_BATCH} requests"),
                );
            }
            let mut authorized = Vec::with_capacity(requests.len());
            for inner in requests.drain(..) {
                if matches!(inner, IpcRequest::Batch { .. }) {
                    return deny(
                        "nested_batch",
                        "nested batch requests are not allowed".into(),
                    );
                }
                authorized.push(authorize_plugin_request(plugin_id, granted, inner)?);
            }
            *requests = authorized;
        }
    }

    Ok(req)
}

#[cfg(test)]
mod tests {
    use super::*;
    use veil_protocol::{LayoutDocument, LayoutNode, LayoutRegistration, MonitorRole, SurfaceKind};

    #[test]
    fn security_red_lines_always_blocked() {
        let all_perms = vec![
            PluginPermission::BusPublish,
            PluginPermission::BusSubscribe,
            PluginPermission::LayoutProvide,
            PluginPermission::ThemeProvide,
            PluginPermission::SessionLock,
            PluginPermission::KeepAwake,
        ];

        assert!(
            authorize_plugin_request(
                "evil",
                &all_perms,
                IpcRequest::Unlock {
                    password: "guess".into()
                }
            )
            .is_err()
        );
        assert!(authorize_plugin_request("evil", &all_perms, IpcRequest::Shutdown).is_err());
        assert!(
            authorize_plugin_request(
                "evil",
                &all_perms,
                IpcRequest::SetActiveLayout {
                    surface: SurfaceKind::Lock,
                    monitor_role: MonitorRole::Primary,
                    layout_id: "evil:hijack".into(),
                }
            )
            .is_err()
        );
    }

    #[test]
    fn layout_registration_enforces_namespace_ownership() {
        let perms = vec![PluginPermission::LayoutProvide];
        let req = IpcRequest::RegisterLayout {
            layout: LayoutRegistration {
                id: "custom".into(),
                name: "Custom".into(),
                provider: "spoofed".into(),
                surface: SurfaceKind::Lock,
                monitor_role: MonitorRole::Primary,
                document: LayoutDocument {
                    background: None,
                    opacity: None,
                    padding: [8.0, 8.0],
                    scale: None,
                    root: LayoutNode::SlotUnlockHud,
                },
            },
        };
        let authorized = authorize_plugin_request("my-plugin", &perms, req).expect("allowed");
        match authorized {
            IpcRequest::RegisterLayout { layout } => {
                assert_eq!(layout.provider, "my-plugin");
                assert_eq!(layout.id, "my-plugin:custom");
            }
            _ => unreachable!(),
        }
    }

    #[test]
    fn display_wake_requires_explicit_permission_not_bus_publish() {
        let bus_only = vec![PluginPermission::BusPublish];
        let req = IpcRequest::WakeDisplay {
            duration_secs: Some(60),
            reason: Some("test".into()),
        };
        assert!(authorize_plugin_request("telemetry-only", &bus_only, req.clone()).is_err());

        let with_wake = vec![PluginPermission::BusPublish, PluginPermission::DisplayWake];
        assert!(authorize_plugin_request("wake-enabled", &with_wake, req).is_ok());
    }

    #[test]
    fn protected_kernel_and_owner_channels_blocked_for_plugins() {
        let perms = vec![PluginPermission::BusPublish];
        let make_pub = |ns: &str, key: &str| IpcRequest::PublishChannel {
            entry: serde_json::from_value(serde_json::json!({
                "namespace": ns,
                "key": key,
                "value": { "spoof": true },
            }))
            .expect("channel entry"),
        };

        assert!(
            authorize_plugin_request("evil", &perms, make_pub("veil", "geometry:lock:D1")).is_err()
        );
        assert!(
            authorize_plugin_request("evil", &perms, make_pub("veil", "hover:lock:D1")).is_err()
        );
        assert!(authorize_plugin_request("evil", &perms, make_pub("notice", "owner")).is_err());
        assert!(
            authorize_plugin_request(
                "evil",
                &perms,
                IpcRequest::RemoveChannel {
                    namespace: "veil".into(),
                    key: "geometry:lock:D1".into(),
                }
            )
            .is_err()
        );
        assert!(
            authorize_plugin_request(
                "evil",
                &perms,
                IpcRequest::RemoveChannel {
                    namespace: "notice".into(),
                    key: "owner".into(),
                }
            )
            .is_err()
        );

        // Agent-scoped notices & cross-plugin sprite channels remain allowed.
        assert!(authorize_plugin_request("agent", &perms, make_pub("notice", "claude")).is_ok());
        assert!(authorize_plugin_request("agent", &perms, make_pub("cat-paw", "sprite")).is_ok());
    }

    #[test]
    fn panel_orchestration_and_self_grant_enforced_strictly() {
        use veil_protocol::{PanelControlPatch, PanelSpec};

        let bus_only = vec![PluginPermission::BusPublish];
        let with_control = vec![PluginPermission::BusPublish, PluginPermission::PanelControl];
        let with_manage = vec![PluginPermission::BusPublish, PluginPermission::PanelManage];

        // Read-only topology listing is always allowed.
        assert!(authorize_plugin_request("bridge", &bus_only, IpcRequest::ListPanels).is_ok());

        // Plugins can NEVER grant permissions to themselves or others.
        assert!(
            authorize_plugin_request(
                "evil",
                &with_manage,
                IpcRequest::SetPluginGrant {
                    plugin_id: "evil".into(),
                    permission: PluginPermission::PanelManage,
                    granted: true,
                }
            )
            .is_err()
        );

        let ctl_req = IpcRequest::ControlPanel {
            id: "panel-1".into(),
            patch: PanelControlPatch {
                visible: Some(true),
                ..Default::default()
            },
        };
        assert!(authorize_plugin_request("bridge", &bus_only, ctl_req.clone()).is_err());
        assert!(authorize_plugin_request("bridge", &with_control, ctl_req.clone()).is_ok());
        assert!(authorize_plugin_request("bridge", &with_manage, ctl_req).is_ok());

        let upsert_req = IpcRequest::UpsertPanel {
            panel: PanelSpec::new("dyn-1", "Dynamic Panel"),
        };
        assert!(authorize_plugin_request("bridge", &with_control, upsert_req.clone()).is_err());
        assert!(authorize_plugin_request("bridge", &with_manage, upsert_req).is_ok());

        let remove_req = IpcRequest::RemovePanel { id: "dyn-1".into() };
        assert!(authorize_plugin_request("bridge", &with_control, remove_req.clone()).is_err());
        assert!(authorize_plugin_request("bridge", &with_manage, remove_req).is_ok());
    }
}
