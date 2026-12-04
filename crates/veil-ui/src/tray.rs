//! System tray icon, quick-action menu, and hot-reloadable multi-hotkey thread
//! with live registration / conflict reporting back to `StateHub`.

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
use veil_protocol::{HotkeyStatusDto, LockMode, SurfaceKind};

pub struct TrayHotkeys {
    pub lock_hotkey: String,
    pub hud_hotkey: String,
    pub desktop_hotkey: String,
}

#[derive(Default)]
struct BoundHotkeys {
    lock: Option<HotKey>,
    hud: Option<HotKey>,
    desktop: Option<HotKey>,
}

/// Spawn a dedicated background thread hosting the OS tray icon and hot-reloadable global hotkeys.
pub fn spawn_tray_and_hotkey(hub: StateHub, hotkeys: TrayHotkeys, default_mode: LockMode) {
    let _ = thread::Builder::new()
        .name("veil-tray".into())
        .spawn(move || {
            run_tray_thread(hub, hotkeys, default_mode);
        });
}

fn run_tray_thread(hub: StateHub, initial_hotkeys: TrayHotkeys, default_mode: LockMode) {
    let menu = Menu::new();
    let item_open_manager = MenuItem::new("Open Veil Control Center", true, None);
    let item_preview_lock = MenuItem::new("Safe Preview Lock Screen", true, None);
    let item_lock_ghost = MenuItem::new("Lock Screen (Ghost Mode)", true, None);
    let item_lock_strict = MenuItem::new("Lock Screen (Strict Mode)", true, None);
    let item_toggle_hud = MenuItem::new("Toggle Floating HUD", true, None);
    let item_edit_hud = MenuItem::new("Unlock / Pin HUD Position", true, None);
    let item_toggle_desktop = MenuItem::new("Toggle Desktop Board", true, None);
    let item_edit_desktop = MenuItem::new("Unlock / Pin Desktop Position", true, None);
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
    let _ = menu.append(&item_edit_hud);
    let _ = menu.append(&item_toggle_desktop);
    let _ = menu.append(&item_edit_desktop);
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
    let mut bound = BoundHotkeys::default();
    rebind_hotkeys(&hotkey_manager, &mut bound, &initial_hotkeys, &hub);

    let mut hub_rx = hub.subscribe();
    let menu_rx = MenuEvent::receiver();
    let tray_rx = TrayIconEvent::receiver();
    let hotkey_rx = GlobalHotKeyEvent::receiver();

    loop {
        #[cfg(target_os = "windows")]
        pump_windows_messages();

        // Check for hot-reloadable shortcut updates from Control Center.
        loop {
            match hub_rx.try_recv() {
                Ok(HubEvent::HotkeysUpdated {
                    lock_hotkey,
                    hud_hotkey,
                    desktop_hotkey,
                }) => {
                    let next = TrayHotkeys {
                        lock_hotkey,
                        hud_hotkey,
                        desktop_hotkey,
                    };
                    rebind_hotkeys(&hotkey_manager, &mut bound, &next, &hub);
                }
                Ok(HubEvent::ShutdownRequested) => return,
                Ok(_) => continue,
                Err(tokio::sync::broadcast::error::TryRecvError::Lagged(_)) => continue,
                Err(_) => break,
            }
        }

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
            } else if ev.id == item_edit_hud.id() {
                hub.emit(HubEvent::SurfaceEditToggled {
                    surface: SurfaceKind::Hud,
                });
            } else if ev.id == item_toggle_desktop.id() {
                let current = hub.status().desktop_enabled;
                hub.set_surface_enabled(SurfaceKind::Desktop, !current);
            } else if ev.id == item_edit_desktop.id() {
                hub.emit(HubEvent::SurfaceEditToggled {
                    surface: SurfaceKind::Desktop,
                });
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
            if bound.lock.is_some_and(|h| h.id() == ev.id) {
                hub.emit(HubEvent::LockRequested { mode: default_mode });
            } else if bound.hud.is_some_and(|h| h.id() == ev.id) {
                let current = hub.status().hud_enabled;
                hub.set_surface_enabled(SurfaceKind::Hud, !current);
            } else if bound.desktop.is_some_and(|h| h.id() == ev.id) {
                let current = hub.status().desktop_enabled;
                hub.set_surface_enabled(SurfaceKind::Desktop, !current);
            }
        }

        thread::sleep(Duration::from_millis(25));
    }
}

fn rebind_hotkeys(
    mgr: &Option<GlobalHotKeyManager>,
    bound: &mut BoundHotkeys,
    spec: &TrayHotkeys,
    hub: &StateHub,
) {
    if let Some(m) = mgr {
        if let Some(old) = bound.lock.take() {
            let _ = m.unregister(old);
        }
        if let Some(old) = bound.hud.take() {
            let _ = m.unregister(old);
        }
        if let Some(old) = bound.desktop.take() {
            let _ = m.unregister(old);
        }
    }

    let (lock_hk, lock_err) = register_one(mgr, &spec.lock_hotkey, "lock");
    let (hud_hk, hud_err) = register_one(mgr, &spec.hud_hotkey, "hud");
    let (desktop_hk, desktop_err) = register_one(mgr, &spec.desktop_hotkey, "desktop");

    bound.lock = lock_hk;
    bound.hud = hud_hk;
    bound.desktop = desktop_hk;

    hub.set_hotkey_status(HotkeyStatusDto {
        lock_registered: bound.lock.is_some(),
        lock_error: lock_err,
        hud_registered: bound.hud.is_some(),
        hud_error: hud_err,
        desktop_registered: bound.desktop.is_some(),
        desktop_error: desktop_err,
    });
}

fn register_one(
    mgr: &Option<GlobalHotKeyManager>,
    spec: &str,
    label: &str,
) -> (Option<HotKey>, Option<String>) {
    let trimmed = spec.trim();
    if trimmed.is_empty() {
        return (None, Some("Disabled (empty)".into()));
    }
    let Some(mgr) = mgr.as_ref() else {
        return (None, Some("OS hotkey manager unavailable".into()));
    };
    let Some(hk) = parse_hotkey(trimmed) else {
        return (None, Some(format!("Invalid shortcut `{trimmed}`")));
    };
    match mgr.register(hk) {
        Ok(()) => {
            info!(label, hotkey = trimmed, "registered global hotkey");
            (Some(hk), None)
        }
        Err(err) => {
            warn!(label, hotkey = trimmed, %err, "failed to register global hotkey");
            (None, Some("Already in use by another app".into()))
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
