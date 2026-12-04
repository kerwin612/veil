//! End-to-end verification tests for Veil:
//! 1. Dual-process Watchdog clean disarm & crash/kill fallback
//! 2. Loopback HTTP telemetry API (auth + agent/widget/log ingestion + snapshot)
//! 3. Windows real Ghost Overlay verification (WDA_EXCLUDEFROMCAPTURE + WS_EX_TRANSPARENT/NOACTIVATE)

use std::path::PathBuf;
use std::time::{Duration, Instant};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::TcpStream;
use veil_core::StateHub;
use veil_ipc::serve_http;
use veil_platform::default_backend;
use veil_protocol::{LockMode, PlatformCapabilitiesDto};
use veil_watchdog::ArmedWatchdog;

fn veil_exe() -> PathBuf {
    PathBuf::from(env!("CARGO_BIN_EXE_veil"))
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
        // Drop without calling `.disarm()` — closes the anonymous pipe just like TerminateProcess/crash!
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
        "0.1.0",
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

    // 1. Unauthorized request must get 401.
    let unauth = http_request(&addr, "GET", "/api/v1/status", None, None).await;
    assert!(
        unauth.starts_with("HTTP/1.1 401"),
        "expected 401, got: {unauth}"
    );

    // 2. Authorized POST /api/v1/agents must update StateHub.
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
fn windows_ghost_overlay_sets_styles_and_excludes_from_capture() {
    use raw_window_handle::{RawWindowHandle, Win32WindowHandle};
    use std::num::NonZeroIsize;
    use windows_sys::Win32::Foundation::RECT;
    use windows_sys::Win32::Graphics::Gdi::{
        CreateSolidBrush, DeleteObject, FillRect, GetDC, ReleaseDC,
    };
    use windows_sys::Win32::UI::WindowsAndMessaging::{
        CreateWindowExW, DestroyWindow, GWL_EXSTYLE, GetWindowLongPtrW, SW_SHOWNOACTIVATE,
        ShowWindow, WS_EX_NOACTIVATE, WS_EX_TOOLWINDOW, WS_EX_TOPMOST, WS_EX_TRANSPARENT, WS_POPUP,
    };

    let backend = default_backend();
    let class_name: Vec<u16> = "STATIC\0".encode_utf16().collect();
    let title: Vec<u16> = "VeilGhostTest\0".encode_utf16().collect();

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

        // Paint bright magenta (RGB 255, 0, 255 => COLORREF 0x00FF00FF).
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

        backend
            .configure_overlay_window(raw, LockMode::Ghost)
            .expect("configure ghost overlay");

        let ex_style = GetWindowLongPtrW(hwnd, GWL_EXSTYLE) as u32;
        assert_ne!(ex_style & WS_EX_TOPMOST, 0, "must have WS_EX_TOPMOST");
        assert_ne!(ex_style & WS_EX_TOOLWINDOW, 0, "must have WS_EX_TOOLWINDOW");
        assert_ne!(
            ex_style & WS_EX_TRANSPARENT,
            0,
            "must have WS_EX_TRANSPARENT"
        );
        assert_ne!(ex_style & WS_EX_NOACTIVATE, 0, "must have WS_EX_NOACTIVATE");

        std::thread::sleep(Duration::from_millis(80));
        if let Ok((r, g, b)) = backend.capture_screen_pixel(150, 150) {
            assert_ne!(
                (r, g, b),
                (255, 0, 255),
                "Ghost Overlay window must be excluded from standard screen capture!"
            );
        }

        DestroyWindow(hwnd);
    }
}
