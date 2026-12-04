//! System tray icon, quick-action menu, and multi-hotkey background thread.

use global_hotkey::{
    GlobalHotKeyEvent, GlobalHotKeyManager, HotKeyState,
    hotkey::{Code, HotKey, Modifiers},
};
use std::thread;
use std::time::Duration;
use tracing::{info, warn};
use tray_icon::{
    Icon, MouseButton, MouseButtonState, TrayIconBuilder, TrayIconEvent,
    menu::{Menu, MenuEvent, MenuItem, PredefinedMenuItem},
};
use veil_core::{HubEvent, StateHub};
use veil_protocol::{LockMode, SurfaceKind};

pub struct TrayHotkeys {
    pub lock_hotkey: String,
    pub hud_hotkey: String,
    pub desktop_hotkey: String,
}

/// Spawn a dedicated background thread hosting the OS tray icon and global hotkeys.
pub fn spawn_tray_and_hotkey(hub: StateHub, hotkeys: TrayHotkeys, default_mode: LockMode) {
    let _ = thread::Builder::new()
        .name("veil-tray".into())
        .spawn(move || {
            run_tray_thread(hub, &hotkeys, default_mode);
        });
}

fn run_tray_thread(hub: StateHub, hotkeys: &TrayHotkeys, default_mode: LockMode) {
    let menu = Menu::new();
    let item_open_manager = MenuItem::new("Open Veil Control Center", true, None);
    let item_preview_lock = MenuItem::new("Safe Preview Lock Screen", true, None);
    let item_lock_ghost = MenuItem::new(
        format!("Lock Screen (Ghost) · {}", hotkeys.lock_hotkey),
        true,
        None,
    );
    let item_lock_strict = MenuItem::new("Lock Screen (Strict)", true, None);
    let item_toggle_hud = MenuItem::new(
        format!("Toggle Floating HUD · {}", hotkeys.hud_hotkey),
        true,
        None,
    );
    let item_toggle_desktop = MenuItem::new(
        format!("Toggle Desktop Board · {}", hotkeys.desktop_hotkey),
        true,
        None,
    );
    let item_toggle_awake = MenuItem::new("Toggle Keep Awake", true, None);
    let item_reload = MenuItem::new("Reload Config & Theme", true, None);
    let item_quit = MenuItem::new("Quit Veil", true, None);

    let _ = menu.append(&item_open_manager);
    let _ = menu.append(&item_preview_lock);
    let _ = menu.append(&PredefinedMenuItem::separator());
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
        .with_tooltip("Veil · Control Center & Ghost Surfaces")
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
    let lock_hk_id = register_one(&hotkey_manager, &hotkeys.lock_hotkey, "lock");
    let hud_hk_id = register_one(&hotkey_manager, &hotkeys.hud_hotkey, "hud");
    let desktop_hk_id = register_one(&hotkey_manager, &hotkeys.desktop_hotkey, "desktop");

    let menu_rx = MenuEvent::receiver();
    let tray_rx = TrayIconEvent::receiver();
    let hotkey_rx = GlobalHotKeyEvent::receiver();

    loop {
        #[cfg(target_os = "windows")]
        pump_windows_messages();

        while let Ok(ev) = tray_rx.try_recv() {
            if let TrayIconEvent::Click {
                button: MouseButton::Left,
                button_state: MouseButtonState::Up,
                ..
            } = ev
                && !hub.is_locked()
            {
                hub.emit(HubEvent::OpenManagerRequested);
            }
        }

        while let Ok(ev) = menu_rx.try_recv() {
            if ev.id == item_open_manager.id() {
                if !hub.is_locked() {
                    hub.emit(HubEvent::OpenManagerRequested);
                }
            } else if ev.id == item_preview_lock.id() {
                if !hub.is_locked() {
                    hub.emit(HubEvent::PreviewLockRequested);
                }
            } else if ev.id == item_lock_ghost.id() {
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
            if ev.state != HotKeyState::Pressed || hub.is_locked() {
                continue;
            }
            if Some(ev.id) == lock_hk_id {
                hub.emit(HubEvent::LockRequested { mode: default_mode });
            } else if Some(ev.id) == hud_hk_id {
                let current = hub.status().hud_enabled;
                hub.set_surface_enabled(SurfaceKind::Hud, !current);
            } else if Some(ev.id) == desktop_hk_id {
                let current = hub.status().desktop_enabled;
                hub.set_surface_enabled(SurfaceKind::Desktop, !current);
            }
        }

        thread::sleep(Duration::from_millis(25));
    }
}

fn register_one(mgr: &Option<GlobalHotKeyManager>, spec: &str, label: &str) -> Option<u32> {
    if spec.trim().is_empty() {
        return None;
    }
    let mgr = mgr.as_ref()?;
    let hk = parse_hotkey(spec)?;
    match mgr.register(hk) {
        Ok(()) => {
            info!(label, hotkey = spec, "registered global hotkey");
            Some(hk.id())
        }
        Err(err) => {
            warn!(label, hotkey = spec, %err, "failed to register global hotkey");
            None
        }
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

/// Parse simple hotkey strings like `Ctrl+Alt+L`, `Ctrl+Alt+H`, `Ctrl+Shift+K`.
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

/// Programmatically draw a crisp 32x32 Veil emblem RGBA icon.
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
                let (r, g, b, a) = if diamond <= 6.5 {
                    (96u8, 165u8, 250u8, 255u8)
                } else if diamond <= 8.5 {
                    (56, 189, 248, 255)
                } else if dist >= 13.0 {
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
