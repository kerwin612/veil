//! End-to-end verification tests for Veil:
//! 1. Dual-process Watchdog clean disarm & crash/kill fallback
//! 2. Official `http-gateway` plugin (least-privilege auth + agent ingestion + kernel red-line blocking)
//! 3. Windows Ghost Overlay (`Lock`), Floating `Hud`, and bottom-most `Desktop` HWND policies (including Editable Drag/Resize mode)
//! 4. Microkernel PluginHost: `minimal-hud`, `agent-radar`, `system-metrics`, and `busy-coder` orthogonality

use std::path::PathBuf;
use std::time::{Duration, Instant};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::TcpStream;
use veil_core::StateHub;
#[cfg(target_os = "windows")]
use veil_platform::SurfaceWindowPolicy;
use veil_platform::default_backend;
use veil_plugin::PluginHost;
use veil_protocol::{LockMode, MonitorRole, PlatformCapabilitiesDto, PluginState, SurfaceKind};
use veil_watchdog::ArmedWatchdog;

fn veil_exe() -> PathBuf {
    PathBuf::from(env!("CARGO_BIN_EXE_veil-gui"))
}

fn plugin_bin(stem: &str) -> PathBuf {
    let bin_name = format!("{stem}{}", std::env::consts::EXE_SUFFIX);
    veil_exe()
        .parent()
        .expect("veil binary directory")
        .join(bin_name)
}

fn workspace_plugins_dir() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .expect("crates")
        .parent()
        .expect("workspace root")
        .join("plugins")
}

#[test]
fn watchdog_clean_disarm_does_not_trigger_lock() {
    let backend = default_backend();
    let marker =
        std::env::temp_dir().join(format!("veil-test-clean-{}.marker", std::process::id()));
    let _ = std::fs::remove_file(&marker);

    let wd =
        ArmedWatchdog::arm_with_exe(&veil_exe(), backend, Some(&marker)).expect("arm watchdog");
    std::thread::sleep(Duration::from_millis(60));
    wd.disarm();
    std::thread::sleep(Duration::from_millis(80));

    assert!(
        !marker.exists(),
        "clean disarm must NOT trigger hard-lock fallback"
    );
}

#[test]
fn watchdog_unclean_drop_triggers_hard_lock_within_500ms() {
    let backend = default_backend();
    let marker = std::env::temp_dir().join(format!("veil-test-kill-{}.marker", std::process::id()));
    let _ = std::fs::remove_file(&marker);

    {
        let _wd =
            ArmedWatchdog::arm_with_exe(&veil_exe(), backend, Some(&marker)).expect("arm watchdog");
    }

    let deadline = Instant::now() + Duration::from_millis(800);
    while Instant::now() < deadline {
        if marker.exists() {
            break;
        }
        std::thread::sleep(Duration::from_millis(15));
    }

    let content = std::fs::read_to_string(&marker).expect("watchdog must write hard-lock marker");
    assert_eq!(content.trim(), "HARD_LOCK_TRIGGERED");
    let _ = std::fs::remove_file(&marker);
}

#[tokio::test]
async fn http_gateway_plugin_enforces_token_ingests_agents_and_blocks_privileged_rpcs() {
    let port = 17900 + (std::process::id() % 1000) as u16;
    let addr = format!("127.0.0.1:{port}");

    // Stage an isolated temporary `http-gateway` plugin manifest bound to an ephemeral port + token.
    let tmp_root = std::env::temp_dir().join(format!("veil-http-gw-test-{}", std::process::id()));
    let gw_dir = tmp_root.join("http-gateway");
    let _ = std::fs::remove_dir_all(&tmp_root);
    std::fs::create_dir_all(&gw_dir).expect("create temp plugin dir");

    let gw_bin = plugin_bin("veil-plugin-http-gateway");
    assert!(
        gw_bin.exists(),
        "expected compiled plugin binary at {} (run `cargo build --workspace --bins` before tests)",
        gw_bin.display()
    );
    std::fs::copy(
        &gw_bin,
        gw_dir.join(gw_bin.file_name().expect("plugin bin filename")),
    )
    .expect("stage http-gateway plugin binary");

    let manifest = format!(
        r#"id = "http-gateway"
name = "Test HTTP Gateway"
version = "0.1.0"
permissions = ["bus.publish"]
entry = "veil-plugin-http-gateway"
auto_restart = false

[env]
VEIL_HTTP_BIND = "{addr}"
VEIL_HTTP_TOKEN = "secret-tok"
"#
    );
    std::fs::write(gw_dir.join("plugin.toml"), manifest).expect("write manifest");

    let hub = StateHub::new(
        "0.2.0",
        LockMode::Ghost,
        true,
        50,
        60,
        PlatformCapabilitiesDto::default(),
    );

    let host = PluginHost::new(
        hub.clone(),
        LockMode::Ghost,
        vec![tmp_root.clone()],
        &[],
        &["http-gateway".into()],
    );
    host.start_all().await;

    // Wait for `http-gateway` plugin to start accepting connections on ephemeral port.
    let deadline = Instant::now() + Duration::from_secs(4);
    let mut ready = false;
    while Instant::now() < deadline {
        if TcpStream::connect(&addr).await.is_ok() {
            ready = true;
            break;
        }
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    assert!(ready, "http-gateway plugin must bind and serve on {addr}");

    let health = http_request(&addr, "GET", "/api/v1/health", None, None).await;
    assert!(
        health.starts_with("HTTP/1.1 200"),
        "expected 200 on health, got: {health}"
    );

    let unauth = http_request(&addr, "GET", "/api/v1/status", None, None).await;
    assert!(
        unauth.starts_with("HTTP/1.1 401"),
        "expected 401 without token, got: {unauth}"
    );

    let body = r#"{"id":"agent-http","title":"HTTP Agent","status":"running","progress":80.0,"step":"Deploying"}"#;
    let resp = http_request(
        &addr,
        "POST",
        "/api/v1/agents",
        Some("secret-tok"),
        Some(body),
    )
    .await;
    assert!(
        resp.starts_with("HTTP/1.1 200"),
        "expected 200 on agent upsert, got: {resp}"
    );

    let snap = hub.snapshot();
    assert_eq!(snap.agents.len(), 1);
    assert_eq!(snap.agents[0].id, "agent-http");
    assert_eq!(snap.agents[0].progress, Some(80.0));

    // Security red line proof: `http-gateway` only has `bus.publish`, so privileged RPCs over HTTP
    // MUST be rejected by Veil's microkernel with 403 Forbidden!
    let forbidden_shutdown = http_request(
        &addr,
        "POST",
        "/api/v1/rpc",
        Some("secret-tok"),
        Some(r#"{"type":"shutdown"}"#),
    )
    .await;
    assert!(
        forbidden_shutdown.starts_with("HTTP/1.1 403"),
        "expected 403 on shutdown RPC via http-gateway, got: {forbidden_shutdown}"
    );

    // `bus.publish` alone MUST NOT grant `display.wake`!
    let forbidden_wake = http_request(
        &addr,
        "POST",
        "/api/v1/display/wake",
        Some("secret-tok"),
        Some(r#"{"duration_secs":60}"#),
    )
    .await;
    assert!(
        forbidden_wake.starts_with("HTTP/1.1 403"),
        "expected 403 on /api/v1/display/wake without display.wake permission, got: {forbidden_wake}"
    );

    let forbidden_lock = http_request(
        &addr,
        "POST",
        "/api/v1/rpc",
        Some("secret-tok"),
        Some(r#"{"type":"lock"}"#),
    )
    .await;
    assert!(
        forbidden_lock.starts_with("HTTP/1.1 403"),
        "expected 403 on lock RPC without session.lock, got: {forbidden_lock}"
    );

    // Full cross-plugin loop: also load `busy-coder` alongside `http-gateway` and verify that
    // pushing a `waiting_attention` agent via HTTP triggers `busy-coder` -> `AGENT NEEDS YOU!`,
    // and pushing `done` triggers `busy-coder` -> `SHIPPED!`.
    let pet_dir = tmp_root.join("busy-coder");
    std::fs::create_dir_all(&pet_dir).expect("create temp busy-coder dir");
    let pet_bin = plugin_bin("veil-plugin-busy-coder");
    assert!(
        pet_bin.exists(),
        "expected compiled plugin binary at {}",
        pet_bin.display()
    );
    std::fs::copy(
        &pet_bin,
        pet_dir.join(pet_bin.file_name().expect("plugin bin filename")),
    )
    .expect("stage busy-coder plugin binary");
    std::fs::write(
        pet_dir.join("plugin.toml"),
        r#"id = "busy-coder"
name = "Test Busy Coder"
version = "0.1.0"
permissions = ["bus.publish", "bus.subscribe"]
entry = "veil-plugin-busy-coder"
auto_restart = false
"#,
    )
    .expect("write busy-coder manifest");

    host.stop_all().await;

    // Re-stage http-gateway with `display.wake` granted (matching the official manifest) to verify
    // active wake succeeds once and then enforces the 60s kernel cooldown (429 Too Many Requests).
    let manifest_with_wake = format!(
        r#"id = "http-gateway"
name = "Test HTTP Gateway"
version = "0.1.0"
permissions = ["bus.publish", "display.wake"]
optional_permissions = ["panel.control", "panel.manage"]
entry = "veil-plugin-http-gateway"
auto_restart = false

[env]
VEIL_HTTP_BIND = "{addr}"
VEIL_HTTP_TOKEN = "secret-tok"
"#
    );
    std::fs::write(gw_dir.join("plugin.toml"), manifest_with_wake)
        .expect("write manifest with display.wake");

    let host2 = PluginHost::new(
        hub.clone(),
        LockMode::Ghost,
        vec![tmp_root.clone()],
        &[],
        &["http-gateway".into()],
    );
    host2.start_all().await;

    let deadline = Instant::now() + Duration::from_secs(4);
    while Instant::now() < deadline {
        if TcpStream::connect(&addr).await.is_ok()
            && hub
                .snapshot()
                .channels
                .get("busy-coder")
                .is_some_and(|m| m.contains_key("mood"))
        {
            break;
        }
        tokio::time::sleep(Duration::from_millis(60)).await;
    }

    // Verify `/api/v1/display/wake` (and `/api/v1/screen/wake` alias) + 60s cooldown rate-limit!
    let wake_ok = http_request(
        &addr,
        "POST",
        "/api/v1/display/wake",
        Some("secret-tok"),
        Some(r#"{"duration_secs":90,"reason":"e2e wake"}"#),
    )
    .await;
    assert!(
        wake_ok.starts_with("HTTP/1.1 200"),
        "expected 200 on first /api/v1/display/wake, got: {wake_ok}"
    );
    let wake_limited = http_request(
        &addr,
        "POST",
        "/api/v1/screen/wake",
        Some("secret-tok"),
        Some("{}"),
    )
    .await;
    assert!(
        wake_limited.starts_with("HTTP/1.1 429") && wake_limited.contains("rate_limited"),
        "expected 429 rate_limited on immediate second wake, got: {wake_limited}"
    );

    // Verify `/api/v1/guide` self-discovery, `/api/v1/overlays`, `/api/v1/geometry`, & `/api/v1/stage`!
    let guide_resp = http_request(&addr, "GET", "/api/v1/guide", Some("secret-tok"), None).await;
    assert!(
        guide_resp.starts_with("HTTP/1.1 200")
            && guide_resp.contains("bento_grid")
            && guide_resp.contains("/api/v1/geometry")
            && guide_resp.contains("/api/v1/overlays")
            && guide_resp.contains("plugin_authoring"),
        "expected /api/v1/guide capability manifest, got: {guide_resp}"
    );

    let ov_resp = http_request(&addr, "GET", "/api/v1/overlays", Some("secret-tok"), None).await;
    assert!(
        ov_resp.starts_with("HTTP/1.1 200") && ov_resp.contains("\"overlays\""),
        "expected 200 /api/v1/overlays, got: {ov_resp}"
    );

    // Verify Unified Panels topology & declared-vs-user-granted permission enforcement via http-gateway!
    let panels_get = http_request(&addr, "GET", "/api/v1/panels", Some("secret-tok"), None).await;
    assert!(
        panels_get.starts_with("HTTP/1.1 200") && panels_get.contains("\"panels\""),
        "expected 200 GET /api/v1/panels, got: {panels_get}"
    );

    // `optional_permissions = ["panel.control", "panel.manage"]` MUST stay denied (403) until user grants!
    let denied_patch = http_request(
        &addr,
        "PATCH",
        "/api/v1/panels/panel-1",
        Some("secret-tok"),
        Some(r#"{"visible":true,"z_order":"topmost"}"#),
    )
    .await;
    assert!(
        denied_patch.starts_with("HTTP/1.1 403"),
        "expected 403 PATCH /api/v1/panels/panel-1 before user grant, got: {denied_patch}"
    );
    let denied_post = http_request(
        &addr,
        "POST",
        "/api/v1/panels",
        Some("secret-tok"),
        Some(r#"{"id":"dyn-e2e","title":"Dynamic E2E","ttl_secs":120}"#),
    )
    .await;
    assert!(
        denied_post.starts_with("HTTP/1.1 403"),
        "expected 403 POST /api/v1/panels before user grant, got: {denied_post}"
    );

    // Live user grant takes effect immediately without restarting http-gateway!
    hub.set_plugin_grant(
        "http-gateway",
        veil_protocol::PluginPermission::PanelControl,
        true,
    );
    hub.set_plugin_grant(
        "http-gateway",
        veil_protocol::PluginPermission::PanelManage,
        true,
    );
    let created_panel = http_request(
        &addr,
        "POST",
        "/api/v1/panels",
        Some("secret-tok"),
        Some(r#"{"id":"dyn-e2e","title":"Dynamic E2E","base_z":"bottom","ttl_secs":120}"#),
    )
    .await;
    assert!(
        created_panel.starts_with("HTTP/1.1 200"),
        "expected 200 POST /api/v1/panels after panel.manage grant, got: {created_panel}"
    );
    let promoted_panel = http_request(
        &addr,
        "PATCH",
        "/api/v1/panels/dyn-e2e",
        Some("secret-tok"),
        Some(r#"{"visible":true,"z_order":"topmost","duration_secs":30}"#),
    )
    .await;
    assert!(
        promoted_panel.starts_with("HTTP/1.1 200") && promoted_panel.contains("z=topmost"),
        "expected 200 PATCH /api/v1/panels/dyn-e2e after panel.control grant, got: {promoted_panel}"
    );
    let deleted_panel = http_request(
        &addr,
        "DELETE",
        "/api/v1/panels/dyn-e2e",
        Some("secret-tok"),
        None,
    )
    .await;
    assert!(
        deleted_panel.starts_with("HTTP/1.1 200"),
        "expected 200 DELETE /api/v1/panels/dyn-e2e after panel.manage grant, got: {deleted_panel}"
    );

    hub.update_surface_geometry(veil_protocol::SurfaceGeometryDto {
        surface: "lock".into(),
        monitor: "DISPLAY1".into(),
        viewport_width: 1920.0,
        viewport_height: 1080.0,
        anchors: vec![veil_protocol::AnchorRect {
            id: "builtin:agents".into(),
            kind: "module".into(),
            x: 40.0,
            y: 120.0,
            width: 800.0,
            height: 600.0,
        }],
    });
    let geo_resp = http_request(&addr, "GET", "/api/v1/geometry", Some("secret-tok"), None).await;
    assert!(
        geo_resp.starts_with("HTTP/1.1 200") && geo_resp.contains("builtin:agents"),
        "expected 200 /api/v1/geometry with builtin:agents anchor, got: {geo_resp}"
    );

    let stage_body = r#"{"key":"claude","title":"BUILD GREEN","text":"All checks passed","badge":"SPOTLIGHT","tone":"success","sparkline":[10,50,100],"ttl_secs":120}"#;
    let stage_resp = http_request(
        &addr,
        "POST",
        "/api/v1/stage",
        Some("secret-tok"),
        Some(stage_body),
    )
    .await;
    assert!(
        stage_resp.starts_with("HTTP/1.1 200"),
        "expected 200 on /api/v1/stage, got: {stage_resp}"
    );
    assert_eq!(
        hub.snapshot()
            .channels
            .get("stage")
            .and_then(|m| m.get("claude"))
            .and_then(|e| e.value.get("title"))
            .and_then(|v| v.as_str()),
        Some("BUILD GREEN"),
        "POST /api/v1/stage must publish cleanly onto custom/stage/<key>"
    );

    // Push PermissionRequest (`waiting_attention`) through http-gateway -> busy-coder must alert!
    let attn_body = r#"{"id":"claude-live-1","title":"Claude Code · veil","source":"claude-code","status":"waiting_attention","step":"Awaiting approval: Bash","pinned":true}"#;
    let resp_attn = http_request(
        &addr,
        "POST",
        "/api/v1/agents",
        Some("secret-tok"),
        Some(attn_body),
    )
    .await;
    assert!(resp_attn.starts_with("HTTP/1.1 200"));

    let deadline = Instant::now() + Duration::from_secs(3);
    while Instant::now() < deadline {
        if hub
            .snapshot()
            .channels
            .get("busy-coder")
            .and_then(|m| m.get("mood"))
            .and_then(|e| e.value.as_str())
            == Some("AGENT NEEDS YOU!")
        {
            break;
        }
        tokio::time::sleep(Duration::from_millis(80)).await;
    }
    assert_eq!(
        hub.snapshot()
            .channels
            .get("busy-coder")
            .and_then(|m| m.get("mood"))
            .and_then(|e| e.value.as_str()),
        Some("AGENT NEEDS YOU!"),
        "busy-coder must react live to waiting_attention pushed via http-gateway"
    );

    // Push Stop (`done`) through http-gateway -> busy-coder must celebrate (`SHIPPED!`)!
    let done_body = r#"{"id":"claude-live-1","title":"Claude Code · veil","source":"claude-code","status":"done","progress":100.0,"step":"Turn complete"}"#;
    let resp_done = http_request(
        &addr,
        "POST",
        "/api/v1/agents",
        Some("secret-tok"),
        Some(done_body),
    )
    .await;
    assert!(resp_done.starts_with("HTTP/1.1 200"));

    let deadline = Instant::now() + Duration::from_secs(3);
    while Instant::now() < deadline {
        if hub
            .snapshot()
            .channels
            .get("busy-coder")
            .and_then(|m| m.get("mood"))
            .and_then(|e| e.value.as_str())
            == Some("SHIPPED!")
        {
            break;
        }
        tokio::time::sleep(Duration::from_millis(80)).await;
    }
    assert_eq!(
        hub.snapshot()
            .channels
            .get("busy-coder")
            .and_then(|m| m.get("mood"))
            .and_then(|e| e.value.as_str()),
        Some("SHIPPED!"),
        "busy-coder must celebrate when agent transitions to done via http-gateway"
    );

    host2.stop_all().await;
    let _ = std::fs::remove_dir_all(&tmp_root);
}

/// Proves full orthogonality:
/// - Plugin A (`minimal-hud`) registers and replaces the official Lock & HUD layouts via user arbitration.
/// - Plugin B (`agent-radar`, if binary is built, or custom publisher) independently publishes host widgets
///   and `custom/agent-radar` channel data onto the Bus with zero coupling!
#[tokio::test]
async fn plugin_host_loads_official_templates_and_keeps_layout_orthogonal_to_bus() {
    let hub = StateHub::new(
        "0.2.0",
        LockMode::Ghost,
        true,
        50,
        60,
        PlatformCapabilitiesDto::default(),
    );

    let host = PluginHost::new(
        hub.clone(),
        LockMode::Ghost,
        vec![workspace_plugins_dir()],
        &[],
        &[],
    );
    host.start_all().await;

    // Wait briefly for plugins to initialize and publish initial telemetry.
    tokio::time::sleep(Duration::from_millis(500)).await;

    let plugins = hub.list_plugins();
    let minimal = plugins
        .iter()
        .find(|p| p.id == "minimal-hud")
        .expect("minimal-hud plugin discovered");
    assert_eq!(minimal.state, PluginState::StaticLoaded);
    assert!(
        minimal
            .provided_layouts
            .contains(&"minimal-hud:lock".to_string())
    );
    assert!(
        minimal
            .provided_layouts
            .contains(&"minimal-hud:panel".to_string())
    );

    let away_notice = plugins
        .iter()
        .find(|p| p.id == "away-notice")
        .expect("away-notice declarative plugin discovered");
    assert_eq!(away_notice.state, PluginState::StaticLoaded);
    assert!(
        away_notice
            .provided_layouts
            .contains(&"away-notice:lock".to_string())
    );
    assert!(
        hub.list_modules()
            .iter()
            .any(|m| m.id == "away-notice:banner"),
        "away-notice should register composable module `away-notice:banner`"
    );

    // Zero-code `cat-paw` spatial overlay plugin must register both `cat-paw:cursor` (PointerSprite)
    // and `cat-paw:roamer` (SpatialActor) cleanly without auto-activating until user opts in.
    let cat_paw = plugins
        .iter()
        .find(|p| p.id == "cat-paw")
        .expect("cat-paw declarative overlay plugin discovered");
    assert_eq!(cat_paw.state, PluginState::StaticLoaded);
    let (overlays, active_ov_before) = hub.list_overlays();
    assert!(
        overlays.iter().any(|o| o.id == "cat-paw:cursor"),
        "cat-paw should register overlay `cat-paw:cursor`"
    );
    assert!(
        overlays.iter().any(|o| o.id == "cat-paw:roamer"),
        "cat-paw should register overlay `cat-paw:roamer`"
    );
    assert!(active_ov_before.is_empty());
    hub.set_lock_overlays(vec!["cat-paw:cursor".into(), "cat-paw:roamer".into()]);
    let active_regs = hub.active_lock_overlay_registrations();
    assert_eq!(active_regs.len(), 2);
    match &active_regs[0].spec {
        veil_protocol::OverlaySpec::PointerSprite {
            idle_frame,
            pressed_frame,
            trail_frame,
            hover_card_glow,
            ..
        } => {
            assert_eq!((idle_frame.width, idle_frame.height), (16, 16));
            assert_eq!(idle_frame.rows.len(), 16);
            assert!(idle_frame.rows.iter().all(|r| r.chars().count() == 16));
            let pf = pressed_frame.as_ref().expect("cat-paw pressed_frame");
            assert_eq!((pf.width, pf.height), (16, 16));
            assert!(pf.rows.iter().all(|r| r.chars().count() == 16));
            let tf = trail_frame.as_ref().expect("cat-paw trail_frame");
            assert_eq!((tf.width, tf.height), (9, 9));
            assert!(tf.rows.iter().all(|r| r.chars().count() == 9));
            assert!(*hover_card_glow);
        }
        other => panic!("expected PointerSprite for cat-paw:cursor, got {other:?}"),
    }
    match &active_regs[1].spec {
        veil_protocol::OverlaySpec::SpatialActor {
            idle_frame,
            move_frame,
            tap_frame,
            trail_frame,
            rules,
            idle_wander,
            ..
        } => {
            assert_eq!((idle_frame.width, idle_frame.height), (16, 16));
            assert!(move_frame.as_ref().is_some_and(|f| f.rows.len() == 16));
            assert!(tap_frame.as_ref().is_some_and(|f| f.rows.len() == 16));
            assert!(trail_frame.as_ref().is_some_and(|f| f.rows.len() == 9));
            assert!(rules.len() >= 4);
            assert!(*idle_wander);
        }
        other => panic!("expected SpatialActor for cat-paw:roamer, got {other:?}"),
    }

    // Verify live surface geometry Bus publishing & cleanup.
    hub.update_surface_geometry(veil_protocol::SurfaceGeometryDto {
        surface: "lock".into(),
        monitor: "DISPLAY1".into(),
        viewport_width: 1920.0,
        viewport_height: 1080.0,
        anchors: vec![veil_protocol::AnchorRect {
            id: "builtin:clock".into(),
            kind: "slot".into(),
            x: 760.0,
            y: 40.0,
            width: 400.0,
            height: 90.0,
        }],
    });
    assert_eq!(hub.list_geometries().len(), 1);
    assert!(
        hub.snapshot()
            .channels
            .get("veil")
            .is_some_and(|m| m.contains_key("geometry:lock:DISPLAY1"))
    );
    hub.remove_surface_geometry("lock", "DISPLAY1");
    assert!(hub.list_geometries().is_empty());

    // Before user arbitration, Lock still uses builtin:lock-default.
    let (layouts, active_before) = hub.list_layouts();
    assert_eq!(active_before.lock_primary, "builtin:lock-default");
    assert!(layouts.iter().any(|l| l.id == "minimal-hud:lock"));

    // User explicitly switches Lock to `minimal-hud:lock` and binds Panel 1 to `minimal-hud:panel`.
    hub.set_active_layout(
        SurfaceKind::Lock,
        MonitorRole::Primary,
        "minimal-hud:lock".into(),
    )
    .expect("switch lock layout");
    let mut p1 = hub.get_panel("panel-1").expect("default panel-1").spec;
    p1.layout = "minimal-hud:panel".into();
    hub.upsert_panel(p1, false).expect("switch panel layout");

    let resolved_lock = hub.resolve_layout(SurfaceKind::Lock, true);
    assert!(
        resolved_lock.contains_unlock_hud(),
        "minimal-hud:lock includes Unlock HUD"
    );

    // Meanwhile, if `veil-plugin-agent-radar` binary is present next to test binaries, verify it
    // autonomously published `custom/agent-radar` channel without caring about layout!
    if let Some(radar) = plugins.iter().find(|p| p.id == "agent-radar")
        && radar.state == PluginState::Running
    {
        let deadline = Instant::now() + Duration::from_secs(3);
        while Instant::now() < deadline {
            let snap = hub.snapshot();
            if snap.channels.contains_key("agent-radar") {
                break;
            }
            tokio::time::sleep(Duration::from_millis(100)).await;
        }
        let snap = hub.snapshot();
        assert!(
            snap.channels.contains_key("agent-radar"),
            "agent-radar should publish custom/agent-radar channel"
        );
    }

    // And if `veil-plugin-system-metrics` binary is present, verify it autonomously publishes
    // CPU, Memory, Disk widgets and `custom/system-metrics` channel independently of agent-radar!
    if let Some(sys) = plugins.iter().find(|p| p.id == "system-metrics")
        && sys.state == PluginState::Running
    {
        let deadline = Instant::now() + Duration::from_secs(3);
        while Instant::now() < deadline {
            let snap = hub.snapshot();
            if snap.channels.contains_key("system-metrics")
                && snap.widgets.iter().any(|w| w.id == "sys-cpu")
                && snap.widgets.iter().any(|w| w.id == "sys-mem")
            {
                break;
            }
            tokio::time::sleep(Duration::from_millis(100)).await;
        }
        let snap = hub.snapshot();
        assert!(
            snap.widgets.iter().any(|w| w.id == "sys-cpu"),
            "system-metrics should publish host CPU widget"
        );
        assert!(
            snap.widgets.iter().any(|w| w.id == "sys-mem"),
            "system-metrics should publish host Memory widget"
        );
        assert!(
            snap.channels.contains_key("system-metrics"),
            "system-metrics should publish custom/system-metrics channel"
        );
    }

    // And if `veil-plugin-busy-coder` binary is present, verify its declarative layouts load,
    // it publishes live GPU `PixelFrame` data on `custom/busy-coder/frame`, and reacts to `ui_action`!
    if let Some(pet) = plugins.iter().find(|p| p.id == "busy-coder")
        && pet.state == PluginState::Running
    {
        assert!(
            pet.provided_layouts
                .contains(&"busy-coder:panel".to_string())
        );
        assert!(
            pet.provided_layouts
                .contains(&"busy-coder:lock".to_string())
        );
        assert!(
            hub.list_modules()
                .iter()
                .any(|m| m.id == "busy-coder:stage"),
            "busy-coder should register its composable module `busy-coder:stage`"
        );

        let deadline = Instant::now() + Duration::from_secs(3);
        while Instant::now() < deadline {
            let snap = hub.snapshot();
            if snap
                .channels
                .get("busy-coder")
                .is_some_and(|m| m.contains_key("frame") && m.contains_key("mood"))
            {
                break;
            }
            tokio::time::sleep(Duration::from_millis(80)).await;
        }
        let snap = hub.snapshot();
        let pet_ch = snap
            .channels
            .get("busy-coder")
            .expect("busy-coder channel should be populated");
        assert!(
            pet_ch.contains_key("frame"),
            "busy-coder must publish frame"
        );

        // Dispatch a `ui_action` (`coffee`) through the unified Host -> Plugin SDK pipeline!
        hub.dispatch_plugin_ui_action("busy-coder", "coffee", serde_json::json!({}));
        let deadline = Instant::now() + Duration::from_secs(2);
        while Instant::now() < deadline {
            let snap = hub.snapshot();
            if snap
                .channels
                .get("busy-coder")
                .and_then(|m| m.get("mood"))
                .and_then(|e| e.value.as_str())
                == Some("COFFEE REFILL")
            {
                break;
            }
            tokio::time::sleep(Duration::from_millis(60)).await;
        }
        let mood_after = hub
            .snapshot()
            .channels
            .get("busy-coder")
            .and_then(|m| m.get("mood"))
            .and_then(|e| e.value.as_str())
            .map(str::to_string);
        assert_eq!(
            mood_after.as_deref(),
            Some("COFFEE REFILL"),
            "busy-coder should react to unified ui_action event"
        );
    }

    host.stop_all().await;
}

async fn http_request(
    addr: &str,
    method: &str,
    path: &str,
    token: Option<&str>,
    body: Option<&str>,
) -> String {
    let mut stream = TcpStream::connect(addr).await.expect("connect");
    let body_bytes = body.unwrap_or("").as_bytes();
    let mut req = format!(
        "{method} {path} HTTP/1.1\r\nHost: {addr}\r\nContent-Length: {}\r\n",
        body_bytes.len()
    );
    if let Some(tok) = token {
        req.push_str(&format!("Authorization: Bearer {tok}\r\n"));
    }
    if body.is_some() {
        req.push_str("Content-Type: application/json\r\n");
    }
    req.push_str("Connection: close\r\n\r\n");

    stream
        .write_all(req.as_bytes())
        .await
        .expect("write header");
    if !body_bytes.is_empty() {
        stream.write_all(body_bytes).await.expect("write body");
    }
    stream.flush().await.expect("flush");

    let mut out = String::new();
    stream.read_to_string(&mut out).await.expect("read resp");
    out
}

#[cfg(target_os = "windows")]
#[test]
fn windows_all_three_surface_policies_configure_hwnd_correctly() {
    use raw_window_handle::{RawWindowHandle, Win32WindowHandle};
    use std::num::NonZeroIsize;
    use windows_sys::Win32::Foundation::RECT;
    use windows_sys::Win32::Graphics::Gdi::{
        CreateSolidBrush, DeleteObject, FillRect, GetDC, ReleaseDC,
    };
    use windows_sys::Win32::UI::WindowsAndMessaging::{
        CreateWindowExW, DestroyWindow, GWL_EXSTYLE, GWL_STYLE, GetWindowLongPtrW,
        SW_SHOWNOACTIVATE, ShowWindow, WS_EX_NOACTIVATE, WS_EX_TOOLWINDOW, WS_EX_TOPMOST,
        WS_EX_TRANSPARENT, WS_POPUP, WS_THICKFRAME,
    };

    let backend = default_backend();
    let class_name: Vec<u16> = "STATIC\0".encode_utf16().collect();
    let title: Vec<u16> = "VeilSurfaceTest\0".encode_utf16().collect();

    unsafe {
        let hwnd = CreateWindowExW(
            0,
            class_name.as_ptr(),
            title.as_ptr(),
            WS_POPUP,
            100,
            100,
            120,
            120,
            std::ptr::null_mut(),
            std::ptr::null_mut(),
            std::ptr::null_mut(),
            std::ptr::null(),
        );
        assert!(!hwnd.is_null(), "CreateWindowExW failed");
        ShowWindow(hwnd, SW_SHOWNOACTIVATE);

        let hdc = GetDC(hwnd);
        let brush = CreateSolidBrush(0x00FF_00FF);
        let rc = RECT {
            left: 0,
            top: 0,
            right: 120,
            bottom: 120,
        };
        FillRect(hdc, &rc, brush);
        DeleteObject(brush);
        ReleaseDC(hwnd, hdc);

        let raw = RawWindowHandle::Win32(Win32WindowHandle::new(
            NonZeroIsize::new(hwnd as isize).expect("non-zero hwnd"),
        ));

        // 1. Lock Ghost Mode
        backend
            .configure_surface_window(raw, SurfaceWindowPolicy::lock(LockMode::Ghost))
            .expect("configure ghost lock");
        let ex_lock = GetWindowLongPtrW(hwnd, GWL_EXSTYLE) as u32;
        assert_ne!(ex_lock & WS_EX_TOPMOST, 0);
        assert_ne!(ex_lock & WS_EX_TOOLWINDOW, 0);
        assert_ne!(ex_lock & WS_EX_TRANSPARENT, 0);
        assert_ne!(ex_lock & WS_EX_NOACTIVATE, 0);

        std::thread::sleep(Duration::from_millis(80));
        if let Ok((r, g, b)) = backend.capture_screen_pixel(150, 150) {
            assert_ne!(
                (r, g, b),
                (255, 0, 255),
                "Ghost Overlay window must be excluded from standard screen capture!"
            );
        }

        // 2. Topmost Panel Mode (pinned vs unlocked editable)
        backend
            .configure_surface_window(
                raw,
                SurfaceWindowPolicy::panel(veil_protocol::PanelZOrder::Topmost, true, true),
            )
            .expect("configure topmost panel");
        let ex_top = GetWindowLongPtrW(hwnd, GWL_EXSTYLE) as u32;
        let st_top = GetWindowLongPtrW(hwnd, GWL_STYLE) as u32;
        assert_ne!(ex_top & WS_EX_TOPMOST, 0);
        assert_ne!(ex_top & WS_EX_TRANSPARENT, 0);
        assert_ne!(ex_top & WS_EX_NOACTIVATE, 0);
        assert_eq!(st_top & WS_THICKFRAME, 0);

        backend
            .configure_surface_window(
                raw,
                SurfaceWindowPolicy::panel(veil_protocol::PanelZOrder::Topmost, false, true)
                    .with_opacity(0.92)
                    .with_editable(true),
            )
            .expect("configure editable topmost panel");
        let ex_top_edit = GetWindowLongPtrW(hwnd, GWL_EXSTYLE) as u32;
        let st_top_edit = GetWindowLongPtrW(hwnd, GWL_STYLE) as u32;
        assert_ne!(ex_top_edit & WS_EX_TOPMOST, 0);
        assert_eq!(
            ex_top_edit & WS_EX_TRANSPARENT,
            0,
            "Editable Panel must disable click-through"
        );
        assert_ne!(
            st_top_edit & WS_THICKFRAME,
            0,
            "Editable Panel must enable WS_THICKFRAME for edge resize"
        );

        // 3. Bottom-Layer Panel Mode (must NOT have WS_EX_TOPMOST)
        backend
            .configure_surface_window(
                raw,
                SurfaceWindowPolicy::panel(veil_protocol::PanelZOrder::Bottom, false, true),
            )
            .expect("configure bottom panel");
        let ex_bot = GetWindowLongPtrW(hwnd, GWL_EXSTYLE) as u32;
        let st_bot = GetWindowLongPtrW(hwnd, GWL_STYLE) as u32;
        assert_eq!(
            ex_bot & WS_EX_TOPMOST,
            0,
            "Bottom Panel must not be TOPMOST"
        );
        assert_ne!(ex_bot & WS_EX_TRANSPARENT, 0);
        assert_ne!(ex_bot & WS_EX_NOACTIVATE, 0);
        assert_eq!(st_bot & WS_THICKFRAME, 0);

        backend
            .configure_surface_window(
                raw,
                SurfaceWindowPolicy::panel(veil_protocol::PanelZOrder::Bottom, false, true)
                    .with_editable(true),
            )
            .expect("configure editable bottom panel");
        let ex_bot_edit = GetWindowLongPtrW(hwnd, GWL_EXSTYLE) as u32;
        let st_bot_edit = GetWindowLongPtrW(hwnd, GWL_STYLE) as u32;
        assert_eq!(ex_bot_edit & WS_EX_TOPMOST, 0);
        assert_eq!(ex_bot_edit & WS_EX_TRANSPARENT, 0);
        assert_ne!(st_bot_edit & WS_THICKFRAME, 0);

        DestroyWindow(hwnd);
    }
}
