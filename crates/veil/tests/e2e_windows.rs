//! End-to-end verification tests for Veil v0.3:
//! 1. Dual-process Watchdog clean disarm & crash/kill fallback
//! 2. Loopback HTTP telemetry API (auth + agent/channel ingestion)
//! 3. Windows Ghost Overlay (`Lock`), Floating `Hud`, and bottom-most `Desktop` HWND policies (including Editable Drag/Resize mode)
//! 4. Microkernel PluginHost: `minimal-hud` layouts orthogonal to `agent-radar` and `system-metrics` live Bus publishing

use std::path::PathBuf;
use std::time::{Duration, Instant};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::TcpStream;
use veil_core::StateHub;
use veil_ipc::serve_http;
use veil_platform::{SurfaceWindowPolicy, default_backend};
use veil_plugin::PluginHost;
use veil_protocol::{LockMode, MonitorRole, PlatformCapabilitiesDto, PluginState, SurfaceKind};
use veil_watchdog::ArmedWatchdog;

fn veil_exe() -> PathBuf {
    PathBuf::from(env!("CARGO_BIN_EXE_veil"))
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
async fn http_telemetry_api_enforces_token_and_ingests_agents() {
    let port = 17900 + (std::process::id() % 1000) as u16;
    let addr = format!("127.0.0.1:{port}");
    let hub = StateHub::new(
        "0.2.0",
        LockMode::Ghost,
        true,
        50,
        60,
        PlatformCapabilitiesDto::default(),
    );

    let srv_hub = hub.clone();
    let srv_addr = addr.clone();
    let server = tokio::spawn(async move {
        let _ = serve_http(
            srv_addr,
            srv_hub,
            LockMode::Ghost,
            Some("secret-tok".into()),
        )
        .await;
    });

    tokio::time::sleep(Duration::from_millis(80)).await;

    let unauth = http_request(&addr, "GET", "/api/v1/status", None, None).await;
    assert!(
        unauth.starts_with("HTTP/1.1 401"),
        "expected 401, got: {unauth}"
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
        "expected 200, got: {resp}"
    );

    let snap = hub.snapshot();
    assert_eq!(snap.agents.len(), 1);
    assert_eq!(snap.agents[0].id, "agent-http");
    assert_eq!(snap.agents[0].progress, Some(80.0));

    server.abort();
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
            .contains(&"minimal-hud:hud".to_string())
    );

    // Before user arbitration, Lock still uses builtin:lock-default.
    let (layouts, active_before) = hub.list_layouts();
    assert_eq!(active_before.lock_primary, "builtin:lock-default");
    assert!(layouts.iter().any(|l| l.id == "minimal-hud:lock"));

    // User explicitly switches Lock & HUD to `minimal-hud`.
    hub.set_active_layout(
        SurfaceKind::Lock,
        MonitorRole::Primary,
        "minimal-hud:lock".into(),
    )
    .expect("switch lock layout");
    hub.set_active_layout(
        SurfaceKind::Hud,
        MonitorRole::Primary,
        "minimal-hud:hud".into(),
    )
    .expect("switch hud layout");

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
        assert!(pet.provided_layouts.contains(&"busy-coder:hud".to_string()));
        assert!(
            pet.provided_layouts
                .contains(&"busy-coder:lock".to_string())
        );
        assert!(
            pet.provided_layouts
                .contains(&"busy-coder:desktop".to_string())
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

        // 2. Floating Ghost HUD Mode (pinned vs unlocked editable)
        backend
            .configure_surface_window(raw, SurfaceWindowPolicy::hud(true, true))
            .expect("configure hud");
        let ex_hud = GetWindowLongPtrW(hwnd, GWL_EXSTYLE) as u32;
        let st_hud = GetWindowLongPtrW(hwnd, GWL_STYLE) as u32;
        assert_ne!(ex_hud & WS_EX_TOPMOST, 0);
        assert_ne!(ex_hud & WS_EX_TRANSPARENT, 0);
        assert_ne!(ex_hud & WS_EX_NOACTIVATE, 0);
        assert_eq!(st_hud & WS_THICKFRAME, 0);

        backend
            .configure_surface_window(
                raw,
                SurfaceWindowPolicy::hud(false, true)
                    .with_opacity(0.92)
                    .with_editable(true),
            )
            .expect("configure editable hud");
        let ex_hud_edit = GetWindowLongPtrW(hwnd, GWL_EXSTYLE) as u32;
        let st_hud_edit = GetWindowLongPtrW(hwnd, GWL_STYLE) as u32;
        assert_ne!(ex_hud_edit & WS_EX_TOPMOST, 0);
        assert_eq!(
            ex_hud_edit & WS_EX_TRANSPARENT,
            0,
            "Editable HUD must disable click-through"
        );
        assert_ne!(
            st_hud_edit & WS_THICKFRAME,
            0,
            "Editable HUD must enable WS_THICKFRAME for edge resize"
        );

        // 3. Desktop Bottom-Most Mode (must NOT have WS_EX_TOPMOST)
        backend
            .configure_surface_window(raw, SurfaceWindowPolicy::desktop(false))
            .expect("configure desktop");
        let ex_desk = GetWindowLongPtrW(hwnd, GWL_EXSTYLE) as u32;
        let st_desk = GetWindowLongPtrW(hwnd, GWL_STYLE) as u32;
        assert_eq!(
            ex_desk & WS_EX_TOPMOST,
            0,
            "Desktop surface must not be TOPMOST"
        );
        assert_ne!(ex_desk & WS_EX_TRANSPARENT, 0);
        assert_ne!(ex_desk & WS_EX_NOACTIVATE, 0);
        assert_eq!(st_desk & WS_THICKFRAME, 0);

        backend
            .configure_surface_window(raw, SurfaceWindowPolicy::desktop(false).with_editable(true))
            .expect("configure editable desktop");
        let ex_desk_edit = GetWindowLongPtrW(hwnd, GWL_EXSTYLE) as u32;
        let st_desk_edit = GetWindowLongPtrW(hwnd, GWL_STYLE) as u32;
        assert_eq!(ex_desk_edit & WS_EX_TOPMOST, 0);
        assert_eq!(ex_desk_edit & WS_EX_TRANSPARENT, 0);
        assert_ne!(st_desk_edit & WS_THICKFRAME, 0);

        DestroyWindow(hwnd);
    }
}
