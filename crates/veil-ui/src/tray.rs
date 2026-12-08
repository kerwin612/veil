//! System tray icon, quick-action menu, and hot-reloadable multi-hotkey thread
//! with live registration / conflict reporting back to `StateHub`.

use global_hotkey::{
    GlobalHotKeyEvent, GlobalHotKeyManager, HotKeyState,
    hotkey::{Code, HotKey, Modifiers},
};
use std::collections::BTreeMap;
use std::thread;
use std::time::Duration;
use tracing::{info, warn};
use tray_icon::{
    Icon, MouseButton, MouseButtonState, TrayIconBuilder, TrayIconEvent,
    menu::{Menu, MenuEvent, MenuId, MenuItem, PredefinedMenuItem},
};
use veil_core::{HubEvent, StateHub, UnlockIntent};
use veil_protocol::{HotkeyStatusDto, LockMode, PanelRuntimeDto};

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TrayHotkeys {
    pub lock_hotkey: String,
    pub panels_hotkey: String,
}

#[derive(Default)]
struct BoundHotkeys {
    lock: Option<HotKey>,
    panels: Option<HotKey>,
    per_panel: Vec<(String, HotKey)>,
}

struct TrayMenuIds {
    unlock_now: Option<MenuId>,
    open_manager: MenuId,
    preview_lock: Option<MenuId>,
    lock_ghost: Option<MenuId>,
    lock_strict: Option<MenuId>,
    panel_toggles: Vec<(MenuId, String)>,
    toggle_all_panels: Option<MenuId>,
    toggle_awake: Option<MenuId>,
    reload: Option<MenuId>,
    quit: MenuId,
}

#[derive(Debug, Clone, PartialEq, Eq)]
struct PanelMenuSnapshot {
    id: String,
    title: String,
    visible: bool,
    hotkey: Option<String>,
}

fn snapshot_panels(panels: &[PanelRuntimeDto]) -> Vec<PanelMenuSnapshot> {
    panels
        .iter()
        .map(|p| PanelMenuSnapshot {
            id: p.spec.id.clone(),
            title: p.spec.title.clone(),
            visible: p.visible,
            hotkey: p.spec.hotkey.clone(),
        })
        .collect()
}

fn escape_menu_label(label: &str) -> String {
    // Win32 native menus treat a single `&` as a mnemonic accelerator prefix and hide it.
    #[cfg(target_os = "windows")]
    {
        label.replace('&', "&&")
    }
    #[cfg(not(target_os = "windows"))]
    {
        label.to_string()
    }
}

fn build_tray_menu(
    locked: bool,
    lock_mode: LockMode,
    panels: &[PanelMenuSnapshot],
) -> (Menu, TrayMenuIds, String) {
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
            panel_toggles: Vec::new(),
            toggle_all_panels: None,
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
    let item_toggle_awake = MenuItem::new("Toggle Keep Awake", true, None);
    let item_reload = MenuItem::new(escape_menu_label("Reload Config & Theme"), true, None);
    let item_quit = MenuItem::new("Quit Veil", true, None);

    let _ = menu.append(&item_open_manager);
    let _ = menu.append(&item_preview_lock);
    let _ = menu.append(&PredefinedMenuItem::separator());
    let _ = menu.append(&item_lock_ghost);
    let _ = menu.append(&item_lock_strict);
    let _ = menu.append(&PredefinedMenuItem::separator());

    let mut panel_toggles = Vec::new();
    let mut toggle_all_panels = None;
    if panels.is_empty() {
        let empty_item = MenuItem::new("No Panels Configured", false, None);
        let _ = menu.append(&empty_item);
    } else {
        for p in panels {
            let verb = if p.visible { "Hide" } else { "Show" };
            let title = escape_menu_label(&p.title);
            let label = match p.hotkey.as_deref() {
                Some(hk) if !hk.is_empty() => format!("{verb} {title} ({hk})"),
                _ => format!("{verb} {title}"),
            };
            let item = MenuItem::new(label, true, None);
            panel_toggles.push((item.id().clone(), p.id.clone()));
            let _ = menu.append(&item);
        }
        if panels.len() > 1 {
            let any_visible = panels.iter().any(|p| p.visible);
            let all_label = if any_visible {
                "Hide All Panels"
            } else {
                "Show All Panels"
            };
            let item_all = MenuItem::new(all_label, true, None);
            toggle_all_panels = Some(item_all.id().clone());
            let _ = menu.append(&item_all);
        }
    }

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
        panel_toggles,
        toggle_all_panels,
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
    let mut last_panels = snapshot_panels(&hub.list_panels());
    let mut current_hotkeys = initial_hotkeys;
    let (initial_menu, mut ids, initial_tooltip) =
        build_tray_menu(last_locked, last_lock_mode, &last_panels);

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
    rebind_hotkeys(
        &hotkey_manager,
        &mut bound,
        &current_hotkeys,
        &last_panels,
        &hub,
    );

    let mut hub_rx = hub.subscribe();
    let menu_rx = MenuEvent::receiver();
    let tray_rx = TrayIconEvent::receiver();
    let hotkey_rx = GlobalHotKeyEvent::receiver();

    loop {
        #[cfg(target_os = "windows")]
        pump_windows_messages();

        // Sync tray menu & tooltip immediately whenever lock state or panels change.
        let cur_status = hub.status();
        let cur_panels = snapshot_panels(&hub.list_panels());
        let panel_hotkeys_changed = cur_panels
            .iter()
            .map(|p| (&p.id, &p.hotkey))
            .ne(last_panels.iter().map(|p| (&p.id, &p.hotkey)));
        if cur_status.locked != last_locked
            || cur_status.lock_mode != last_lock_mode
            || cur_panels != last_panels
        {
            last_locked = cur_status.locked;
            last_lock_mode = cur_status.lock_mode;
            last_panels = cur_panels;
            let (next_menu, next_ids, next_tooltip) =
                build_tray_menu(last_locked, last_lock_mode, &last_panels);
            ids = next_ids;
            if let Some(t) = tray.as_ref() {
                t.set_menu(Some(Box::new(next_menu)));
                let _ = t.set_tooltip(Some(next_tooltip));
            }
            if panel_hotkeys_changed {
                rebind_hotkeys(
                    &hotkey_manager,
                    &mut bound,
                    &current_hotkeys,
                    &last_panels,
                    &hub,
                );
            }
        }

        // Check for hot-reloadable shortcut updates from Control Center.
        loop {
            match hub_rx.try_recv() {
                Ok(HubEvent::HotkeysUpdated {
                    lock_hotkey,
                    panels_hotkey,
                }) => {
                    current_hotkeys = TrayHotkeys {
                        lock_hotkey,
                        panels_hotkey,
                    };
                    rebind_hotkeys(
                        &hotkey_manager,
                        &mut bound,
                        &current_hotkeys,
                        &last_panels,
                        &hub,
                    );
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
            } else if let Some((_, panel_id)) =
                ids.panel_toggles.iter().find(|(mid, _)| *mid == ev.id)
            {
                hub.toggle_panel(panel_id);
            } else if ids
                .toggle_all_panels
                .as_ref()
                .is_some_and(|id| *id == ev.id)
            {
                hub.toggle_all_panels();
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
            } else if bound.panels.is_some_and(|h| h.id() == ev.id) {
                hub.toggle_all_panels();
            } else if let Some((panel_id, _)) =
                bound.per_panel.iter().find(|(_, h)| h.id() == ev.id)
            {
                hub.toggle_panel(panel_id);
            }
        }

        thread::sleep(Duration::from_millis(10));
    }
}

fn rebind_hotkeys(
    mgr: &Option<GlobalHotKeyManager>,
    bound: &mut BoundHotkeys,
    spec: &TrayHotkeys,
    panels: &[PanelMenuSnapshot],
    hub: &StateHub,
) {
    if let Some(m) = mgr {
        if let Some(old) = bound.lock.take() {
            let _ = m.unregister(old);
        }
        if let Some(old) = bound.panels.take() {
            let _ = m.unregister(old);
        }
        for (_, old) in bound.per_panel.drain(..) {
            let _ = m.unregister(old);
        }
    } else {
        bound.per_panel.clear();
    }

    let (lock_hk, lock_err) = register_one(mgr, &spec.lock_hotkey, "lock");
    let (panels_hk, panels_err) = register_one(mgr, &spec.panels_hotkey, "panels");

    let mut panel_errors = BTreeMap::new();
    for p in panels {
        if let Some(hk_str) = p.hotkey.as_deref()
            && !hk_str.trim().is_empty()
        {
            let (hk, err) = register_one(mgr, hk_str, &format!("panel:{}", p.id));
            if let Some(h) = hk {
                bound.per_panel.push((p.id.clone(), h));
            }
            if let Some(e) = err {
                panel_errors.insert(p.id.clone(), e);
            }
        }
    }

    bound.lock = lock_hk;
    bound.panels = panels_hk;

    hub.set_hotkey_status(HotkeyStatusDto {
        lock_registered: bound.lock.is_some(),
        lock_error: lock_err,
        panels_registered: bound.panels.is_some(),
        panels_error: panels_err,
        panel_errors,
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
            "0" => code = Some(Code::Digit0),
            "1" => code = Some(Code::Digit1),
            "2" => code = Some(Code::Digit2),
            "3" => code = Some(Code::Digit3),
            "4" => code = Some(Code::Digit4),
            "5" => code = Some(Code::Digit5),
            "6" => code = Some(Code::Digit6),
            "7" => code = Some(Code::Digit7),
            "8" => code = Some(Code::Digit8),
            "9" => code = Some(Code::Digit9),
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
