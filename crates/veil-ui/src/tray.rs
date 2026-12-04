//! System tray icon and global hotkey thread.

use global_hotkey::{
    GlobalHotKeyEvent, GlobalHotKeyManager, HotKeyState,
    hotkey::{Code, HotKey, Modifiers},
};
use std::thread;
use std::time::Duration;
use tracing::{info, warn};
use tray_icon::{
    Icon, TrayIconBuilder,
    menu::{Menu, MenuEvent, MenuItem, PredefinedMenuItem},
};
use veil_core::{HubEvent, StateHub};
use veil_protocol::{LockMode, SurfaceKind};

/// Spawn a dedicated background thread hosting the OS tray icon and global lock hotkey.
pub fn spawn_tray_and_hotkey(hub: StateHub, hotkey_spec: String, default_mode: LockMode) {
    let _ = thread::Builder::new()
        .name("veil-tray".into())
        .spawn(move || {
            run_tray_thread(hub, &hotkey_spec, default_mode);
        });
}

fn run_tray_thread(hub: StateHub, hotkey_spec: &str, default_mode: LockMode) {
    let menu = Menu::new();
    let item_lock_ghost = MenuItem::new("Lock Screen (Ghost Mode)", true, None);
    let item_lock_strict = MenuItem::new("Lock Screen (Strict Mode)", true, None);
    let item_toggle_hud = MenuItem::new("Toggle Ghost HUD (Floating)", true, None);
    let item_toggle_desktop = MenuItem::new("Toggle Desktop Board (Bottom)", true, None);
    let item_toggle_awake = MenuItem::new("Toggle Keep Awake", true, None);
    let item_reload = MenuItem::new("Reload Config & Theme", true, None);
    let item_quit = MenuItem::new("Quit Veil", true, None);

    let _ = menu.append(&item_lock_ghost);
    let _ = menu.append(&item_lock_strict);
    let _ = menu.append(&PredefinedMenuItem::separator());
    let _ = menu.append(&item_toggle_hud);
    let _ = menu.append(&item_toggle_desktop);
    let _ = menu.append(&PredefinedMenuItem::separator());
    let _ = menu.append(&item_toggle_awake);
    let _ = menu.append(&item_reload);
    let _ = menu.append(&PredefinedMenuItem::separator());
    let _ = menu.append(&item_quit);

    let icon = build_shield_icon();
    let _tray = match TrayIconBuilder::new()
        .with_menu(Box::new(menu))
        .with_tooltip("Veil · Ghost Lock & Agent Dashboard")
        .with_icon(icon)
        .build()
    {
        Ok(t) => Some(t),
        Err(err) => {
            warn!(%err, "failed to create system tray icon");
            None
        }
    };

    let hotkey_manager = GlobalHotKeyManager::new().ok();
    let registered_hotkey = parse_hotkey(hotkey_spec);
    let hotkey_id = if let (Some(mgr), Some(hk)) = (&hotkey_manager, registered_hotkey) {
        match mgr.register(hk) {
            Ok(()) => {
                info!(hotkey = hotkey_spec, "registered global lock hotkey");
                Some(hk.id())
            }
            Err(err) => {
                warn!(%err, hotkey = hotkey_spec, "failed to register global hotkey");
                None
            }
        }
    } else {
        None
    };

    let menu_rx = MenuEvent::receiver();
    let hotkey_rx = GlobalHotKeyEvent::receiver();

    loop {
        #[cfg(target_os = "windows")]
        pump_windows_messages();

        while let Ok(ev) = menu_rx.try_recv() {
            if ev.id == item_lock_ghost.id() {
                hub.emit(HubEvent::LockRequested {
                    mode: LockMode::Ghost,
                });
            } else if ev.id == item_lock_strict.id() {
                hub.emit(HubEvent::LockRequested {
                    mode: LockMode::Strict,
                });
            } else if ev.id == item_toggle_hud.id() {
                let current = hub.status().hud_enabled;
                hub.set_surface_enabled(SurfaceKind::Hud, !current);
            } else if ev.id == item_toggle_desktop.id() {
                let current = hub.status().desktop_enabled;
                hub.set_surface_enabled(SurfaceKind::Desktop, !current);
            } else if ev.id == item_toggle_awake.id() {
                let current = hub.status().keep_awake;
                hub.set_keep_awake(!current);
            } else if ev.id == item_reload.id() {
                hub.emit(HubEvent::ConfigReloadRequested);
            } else if ev.id == item_quit.id() && !hub.is_locked() {
                hub.emit(HubEvent::ShutdownRequested);
                return;
            }
        }

        while let Ok(ev) = hotkey_rx.try_recv() {
            if ev.state == HotKeyState::Pressed && Some(ev.id) == hotkey_id && !hub.is_locked() {
                hub.emit(HubEvent::LockRequested { mode: default_mode });
            }
        }

        thread::sleep(Duration::from_millis(25));
    }
}

#[cfg(target_os = "windows")]
fn pump_windows_messages() {
    use std::mem::zeroed;
    use windows_sys::Win32::UI::WindowsAndMessaging::{
        DispatchMessageW, MSG, PM_REMOVE, PeekMessageW, TranslateMessage,
    };

    unsafe {
        let mut msg: MSG = zeroed();
        while PeekMessageW(&mut msg, std::ptr::null_mut(), 0, 0, PM_REMOVE) != 0 {
            TranslateMessage(&msg);
            DispatchMessageW(&msg);
        }
    }
}

/// Parse simple hotkey strings like `Ctrl+Alt+L`, `Ctrl+Shift+K`, `Super+Shift+L`.
pub fn parse_hotkey(spec: &str) -> Option<HotKey> {
    let mut mods = Modifiers::empty();
    let mut code: Option<Code> = None;

    for part in spec.split('+').map(|s| s.trim().to_ascii_lowercase()) {
        match part.as_str() {
            "ctrl" | "control" => mods |= Modifiers::CONTROL,
            "alt" | "option" => mods |= Modifiers::ALT,
            "shift" => mods |= Modifiers::SHIFT,
            "win" | "super" | "meta" | "cmd" => mods |= Modifiers::META,
            "a" => code = Some(Code::KeyA),
            "b" => code = Some(Code::KeyB),
            "c" => code = Some(Code::KeyC),
            "d" => code = Some(Code::KeyD),
            "e" => code = Some(Code::KeyE),
            "f" => code = Some(Code::KeyF),
            "g" => code = Some(Code::KeyG),
            "h" => code = Some(Code::KeyH),
            "i" => code = Some(Code::KeyI),
            "j" => code = Some(Code::KeyJ),
            "k" => code = Some(Code::KeyK),
            "l" => code = Some(Code::KeyL),
            "m" => code = Some(Code::KeyM),
            "n" => code = Some(Code::KeyN),
            "o" => code = Some(Code::KeyO),
            "p" => code = Some(Code::KeyP),
            "q" => code = Some(Code::KeyQ),
            "r" => code = Some(Code::KeyR),
            "s" => code = Some(Code::KeyS),
            "t" => code = Some(Code::KeyT),
            "u" => code = Some(Code::KeyU),
            "v" => code = Some(Code::KeyV),
            "w" => code = Some(Code::KeyW),
            "x" => code = Some(Code::KeyX),
            "y" => code = Some(Code::KeyY),
            "z" => code = Some(Code::KeyZ),
            "f1" => code = Some(Code::F1),
            "f2" => code = Some(Code::F2),
            "f3" => code = Some(Code::F3),
            "f4" => code = Some(Code::F4),
            "f5" => code = Some(Code::F5),
            "f6" => code = Some(Code::F6),
            "f7" => code = Some(Code::F7),
            "f8" => code = Some(Code::F8),
            "f9" => code = Some(Code::F9),
            "f10" => code = Some(Code::F10),
            "f11" => code = Some(Code::F11),
            "f12" => code = Some(Code::F12),
            _ => {}
        }
    }

    let key = code?;
    Some(HotKey::new(
        if mods.is_empty() { None } else { Some(mods) },
        key,
    ))
}

/// Programmatically draw a crisp 32x32 Veil emblem RGBA icon (no external asset files needed).
fn build_shield_icon() -> Icon {
    const SIZE: usize = 32;
    let mut rgba = vec![0u8; SIZE * SIZE * 4];
    let center = (SIZE as f32 - 1.0) / 2.0;

    for y in 0..SIZE {
        for x in 0..SIZE {
            let dx = x as f32 - center;
            let dy = y as f32 - center;
            let dist = (dx * dx + dy * dy).sqrt();
            let diamond = dx.abs() + dy.abs();

            let idx = (y * SIZE + x) * 4;
            if dist <= 14.5 {
                // Dark obsidian badge
                let (r, g, b, a) = if diamond <= 6.5 {
                    // Glowing cyan inner veil diamond
                    (96u8, 165u8, 250u8, 255u8)
                } else if diamond <= 8.5 {
                    (56, 189, 248, 255)
                } else if dist >= 13.0 {
                    // Outer accent ring
                    (56, 189, 248, 230)
                } else {
                    (15, 23, 42, 255)
                };
                rgba[idx] = r;
                rgba[idx + 1] = g;
                rgba[idx + 2] = b;
                rgba[idx + 3] = a;
            }
        }
    }

    Icon::from_rgba(rgba, SIZE as u32, SIZE as u32).expect("valid tray icon")
}
