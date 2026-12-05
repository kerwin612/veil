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
    menu::{Menu, MenuEvent, MenuId, MenuItem, PredefinedMenuItem},
};
use veil_core::{HubEvent, StateHub, UnlockIntent};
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

struct TrayMenuIds {
    unlock_now: Option<MenuId>,
    open_manager: MenuId,
    preview_lock: Option<MenuId>,
    lock_ghost: Option<MenuId>,
    lock_strict: Option<MenuId>,
    toggle_hud: Option<MenuId>,
    edit_hud: Option<MenuId>,
    toggle_desktop: Option<MenuId>,
    edit_desktop: Option<MenuId>,
    toggle_awake: Option<MenuId>,
    reload: Option<MenuId>,
    quit: MenuId,
}

fn build_tray_menu(locked: bool, lock_mode: LockMode) -> (Menu, TrayMenuIds, String) {
    let menu = Menu::new();
    if locked {
        let mode_label = match lock_mode {
            LockMode::Ghost => "Ghost Mode",
            LockMode::Strict => "Strict Mode",
        };
        let status_item = MenuItem::new(format!("[LOCKED] {mode_label} Active"), false, None);
        let item_unlock_now = MenuItem::new("Unlock Veil (Enter Password)...", true, None);
        let item_open_manager = MenuItem::new("Open Control Center (Unlock First)", true, None);
        let item_quit = MenuItem::new("Quit Veil (Unlock First)", true, None);

        let _ = menu.append(&status_item);
        let _ = menu.append(&item_unlock_now);
        let _ = menu.append(&PredefinedMenuItem::separator());
        let _ = menu.append(&item_open_manager);
        let _ = menu.append(&item_quit);

        let ids = TrayMenuIds {
            unlock_now: Some(item_unlock_now.id().clone()),
            open_manager: item_open_manager.id().clone(),
            preview_lock: None,
            lock_ghost: None,
            lock_strict: None,
            toggle_hud: None,
            edit_hud: None,
            toggle_desktop: None,
            edit_desktop: None,
            toggle_awake: None,
            reload: None,
            quit: item_quit.id().clone(),
        };
        let tooltip = format!("Veil · LOCKED ({mode_label}) · Click to Unlock");
        return (menu, ids, tooltip);
    }

    let item_open_manager = MenuItem::new("Open Veil Control Center", true, None);
    let item_preview_lock = MenuItem::new("Safe Preview Lock Screen", true, None);
    let item_lock_ghost = MenuItem::new("Lock Screen (Ghost Mode)", true, None);
    let item_lock_strict = MenuItem::new("Lock Screen (Strict Mode)", true, None);
    let item_toggle_hud = MenuItem::new("Toggle Floating HUD", true, None);
    let item_edit_hud = MenuItem::new("Unlock / Pin HUD Position", true, None);
    let item_toggle_desktop = MenuItem::new("Toggle Desktop Board", true, None);
    let item_edit_desktop = MenuItem::new("Unlock / Pin Desktop Position", true, None);
    let item_toggle_awake = MenuItem::new("Toggle Keep Awake", true, None);
    // Win32 native menus treat a single `&` as a mnemonic accelerator prefix and hide it.
    #[cfg(target_os = "windows")]
    let reload_label = "Reload Config && Theme";
    #[cfg(not(target_os = "windows"))]
    let reload_label = "Reload Config & Theme";
    let item_reload = MenuItem::new(reload_label, true, None);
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

    let ids = TrayMenuIds {
        unlock_now: None,
        open_manager: item_open_manager.id().clone(),
        preview_lock: Some(item_preview_lock.id().clone()),
        lock_ghost: Some(item_lock_ghost.id().clone()),
        lock_strict: Some(item_lock_strict.id().clone()),
        toggle_hud: Some(item_toggle_hud.id().clone()),
        edit_hud: Some(item_edit_hud.id().clone()),
        toggle_desktop: Some(item_toggle_desktop.id().clone()),
        edit_desktop: Some(item_edit_desktop.id().clone()),
        toggle_awake: Some(item_toggle_awake.id().clone()),
        reload: Some(item_reload.id().clone()),
        quit: item_quit.id().clone(),
    };
    let tooltip = "Veil · Left-click for Control Center · Right-click for Menu".to_string();
    (menu, ids, tooltip)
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
    let initial_status = hub.status();
    let mut last_locked = initial_status.locked;
    let mut last_lock_mode = initial_status.lock_mode;
    let (initial_menu, mut ids, initial_tooltip) = build_tray_menu(last_locked, last_lock_mode);

    let icon = build_shield_icon();
    let tray = match TrayIconBuilder::new()
        .with_menu(Box::new(initial_menu))
        .with_menu_on_left_click(false)
        .with_tooltip(initial_tooltip)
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

        // Sync tray menu & tooltip immediately whenever lock state changes so Remote Desktop
        // users clearly see when the physical screen is Ghost-Locked.
        let cur_status = hub.status();
        if cur_status.locked != last_locked || cur_status.lock_mode != last_lock_mode {
            last_locked = cur_status.locked;
            last_lock_mode = cur_status.lock_mode;
            let (next_menu, next_ids, next_tooltip) = build_tray_menu(last_locked, last_lock_mode);
            ids = next_ids;
            if let Some(t) = tray.as_ref() {
                t.set_menu(Some(Box::new(next_menu)));
                let _ = t.set_tooltip(Some(next_tooltip));
            }
        }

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
                Ok(HubEvent::ShutdownRequested) => {
                    if !hub.is_locked() {
                        return;
                    }
                }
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
            {
                if hub.is_locked() {
                    hub.emit(HubEvent::RemoteUnlockRequested {
                        intent: UnlockIntent::OpenManager,
                    });
                } else {
                    hub.emit(HubEvent::OpenManagerRequested);
                }
            }
        }

        while let Ok(ev) = menu_rx.try_recv() {
            if ids.unlock_now.as_ref().is_some_and(|id| *id == ev.id) {
                hub.emit(HubEvent::RemoteUnlockRequested {
                    intent: UnlockIntent::UnlockOnly,
                });
            } else if ev.id == ids.open_manager {
                if hub.is_locked() {
                    hub.emit(HubEvent::RemoteUnlockRequested {
                        intent: UnlockIntent::OpenManager,
                    });
                } else {
                    hub.emit(HubEvent::OpenManagerRequested);
                }
            } else if ids.preview_lock.as_ref().is_some_and(|id| *id == ev.id) {
                hub.emit(HubEvent::PreviewLockRequested);
            } else if ids.lock_ghost.as_ref().is_some_and(|id| *id == ev.id) {
                hub.emit(HubEvent::LockRequested {
                    mode: LockMode::Ghost,
                });
            } else if ids.lock_strict.as_ref().is_some_and(|id| *id == ev.id) {
                hub.emit(HubEvent::LockRequested {
                    mode: LockMode::Strict,
                });
            } else if ids.toggle_hud.as_ref().is_some_and(|id| *id == ev.id) {
                let current = hub.status().hud_enabled;
                hub.set_surface_enabled(SurfaceKind::Hud, !current);
            } else if ids.edit_hud.as_ref().is_some_and(|id| *id == ev.id) {
                hub.emit(HubEvent::SurfaceEditToggled {
                    surface: SurfaceKind::Hud,
                });
            } else if ids.toggle_desktop.as_ref().is_some_and(|id| *id == ev.id) {
                let current = hub.status().desktop_enabled;
                hub.set_surface_enabled(SurfaceKind::Desktop, !current);
            } else if ids.edit_desktop.as_ref().is_some_and(|id| *id == ev.id) {
                hub.emit(HubEvent::SurfaceEditToggled {
                    surface: SurfaceKind::Desktop,
                });
            } else if ids.toggle_awake.as_ref().is_some_and(|id| *id == ev.id) {
                let current = hub.status().keep_awake;
                hub.set_keep_awake(!current);
            } else if ids.reload.as_ref().is_some_and(|id| *id == ev.id) {
                hub.emit(HubEvent::ConfigReloadRequested);
            } else if ev.id == ids.quit {
                if hub.is_locked() {
                    hub.emit(HubEvent::RemoteUnlockRequested {
                        intent: UnlockIntent::Quit,
                    });
                } else {
                    hub.emit(HubEvent::ShutdownRequested);
                    return;
                }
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

        thread::sleep(Duration::from_millis(10));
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
    const SIZE: u32 = 32;
    let rgba = crate::design::build_app_icon_rgba(SIZE);
    Icon::from_rgba(rgba, SIZE, SIZE).expect("valid tray icon")
}
