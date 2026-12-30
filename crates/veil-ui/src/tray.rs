//! Cross-platform system tray icon, dynamic per-panel quick-action menu, and
//! hot-reloadable global hotkeys with live registration / conflict reporting back to `StateHub`.
//!
//! Platform architecture:
//! - **Windows**: Dedicated background thread hosting `tray-icon` + `global-hotkey` + Win32 message pump.
//! - **macOS**: Main-thread `MainThreadTrayHost` polled inside `VeilDaemon` (AppKit requires `NSStatusItem`
//!   & `NSMenu` on the main thread alongside `winit`/`iced`).
//! - **Ubuntu Linux**: Pure-Rust D-Bus `StatusNotifierItem` (`ksni`, zero GTK dependency, works on both
//!   Ubuntu GNOME AppIndicators & KDE/Wayland/X11) + `global-hotkey` on X11.

use global_hotkey::{
    GlobalHotKeyEvent, GlobalHotKeyManager, HotKeyState,
    hotkey::{Code, HotKey, Modifiers},
};
use std::collections::BTreeMap;
#[cfg(not(target_os = "macos"))]
use std::thread;
#[cfg(not(target_os = "macos"))]
use std::time::Duration;
use tracing::{info, warn};
#[cfg(target_os = "windows")]
use tray_icon::MouseButtonState;
#[cfg(any(target_os = "windows", target_os = "macos"))]
use tray_icon::{
    Icon, MouseButton, TrayIcon, TrayIconBuilder, TrayIconEvent,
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

#[derive(Debug, Clone, PartialEq, Eq)]
struct PanelMenuSnapshot {
    id: String,
    title: String,
    visible: bool,
    ephemeral: bool,
    hotkey: Option<String>,
}

fn snapshot_panels(panels: &[PanelRuntimeDto]) -> Vec<PanelMenuSnapshot> {
    panels
        .iter()
        .map(|p| PanelMenuSnapshot {
            id: p.spec.id.clone(),
            title: p.spec.title.clone(),
            visible: p.visible,
            ephemeral: p.spec.ephemeral,
            hotkey: p.spec.hotkey.clone(),
        })
        .collect()
}

// ============================================================================
// Shared tray-icon menu builder (Windows & macOS)
// ============================================================================

#[cfg(any(target_os = "windows", target_os = "macos"))]
struct TrayMenuIds {
    setup_permissions: Option<MenuId>,
    unlock_now: Option<MenuId>,
    open_manager: MenuId,
    preview_lock: Option<MenuId>,
    lock_ghost: Option<MenuId>,
    panel_toggles: Vec<(MenuId, String)>,
    toggle_all_panels: Option<MenuId>,
    dismiss_ephemeral: Option<MenuId>,
    toggle_awake: Option<MenuId>,
    reload: Option<MenuId>,
    quit: MenuId,
}

#[cfg(any(target_os = "windows", target_os = "macos"))]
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

#[cfg(any(target_os = "windows", target_os = "macos"))]
fn build_tray_menu(
    locked: bool,
    rdp_lock_suspended: bool,
    panels: &[PanelMenuSnapshot],
    permissions_missing: bool,
) -> (Menu, TrayMenuIds, String) {
    let menu = Menu::new();
    if locked {
        let status_item = MenuItem::new("[LOCKED] Veil Lock Active", false, None);
        let item_unlock_now = MenuItem::new("Unlock Veil (Enter Password)...", true, None);
        let item_open_manager = MenuItem::new("Open Control Center (Unlock First)", true, None);
        let item_quit = MenuItem::new("Quit Veil (Unlock First)", true, None);

        let _ = menu.append(&status_item);
        let _ = menu.append(&item_unlock_now);
        let _ = menu.append(&PredefinedMenuItem::separator());
        let _ = menu.append(&item_open_manager);
        let _ = menu.append(&item_quit);

        let ids = TrayMenuIds {
            setup_permissions: None,
            unlock_now: Some(item_unlock_now.id().clone()),
            open_manager: item_open_manager.id().clone(),
            preview_lock: None,
            lock_ghost: None,
            panel_toggles: Vec::new(),
            toggle_all_panels: None,
            dismiss_ephemeral: None,
            toggle_awake: None,
            reload: None,
            quit: item_quit.id().clone(),
        };
        let tooltip = "Veil · LOCKED · Click to Unlock".to_string();
        return (menu, ids, tooltip);
    }

    let setup_permissions = if permissions_missing {
        let item = MenuItem::new("[!] Grant Permissions Required...", true, None);
        let id = item.id().clone();
        let _ = menu.append(&item);
        let _ = menu.append(&PredefinedMenuItem::separator());
        Some(id)
    } else {
        None
    };

    let (unlock_now, lock_ghost_id) = if rdp_lock_suspended {
        let status_item = MenuItem::new(
            "[RDP YIELDED] Ghost Lock Armed (Re-locks on Console)",
            false,
            None,
        );
        let item_disarm = MenuItem::new(escape_menu_label("Unlock & Disarm Lock..."), true, None);
        let disarm_id = item_disarm.id().clone();
        let _ = menu.append(&status_item);
        let _ = menu.append(&item_disarm);
        let _ = menu.append(&PredefinedMenuItem::separator());
        (Some(disarm_id), None)
    } else {
        (None, None)
    };

    let item_open_manager = MenuItem::new("Open Veil Control Center", true, None);
    let item_preview_lock = MenuItem::new("Safe Preview Lock Screen", true, None);
    let _ = menu.append(&item_open_manager);
    let _ = menu.append(&item_preview_lock);
    let _ = menu.append(&PredefinedMenuItem::separator());

    let lock_ghost_id = if rdp_lock_suspended {
        lock_ghost_id
    } else {
        let lock_label = if permissions_missing {
            "Lock Screen · Setup Needed"
        } else {
            "Lock Screen"
        };
        let item_lock_ghost = MenuItem::new(lock_label, true, None);
        let id = item_lock_ghost.id().clone();
        let _ = menu.append(&item_lock_ghost);
        let _ = menu.append(&PredefinedMenuItem::separator());
        Some(id)
    };
    let item_toggle_awake = MenuItem::new("Toggle Keep Awake", true, None);
    let item_reload = MenuItem::new(escape_menu_label("Reload Config & Theme"), true, None);
    let item_quit = MenuItem::new(
        if rdp_lock_suspended {
            "Quit Veil (Unlock First)"
        } else {
            "Quit Veil"
        },
        true,
        None,
    );

    let mut panel_toggles = Vec::new();
    let mut toggle_all_panels = None;
    let mut dismiss_ephemeral = None;
    let user_panels: Vec<&PanelMenuSnapshot> = panels.iter().filter(|p| !p.ephemeral).collect();
    let ephemeral_count = panels.iter().filter(|p| p.ephemeral).count();
    if user_panels.is_empty() && ephemeral_count == 0 {
        let empty_item = MenuItem::new("No Panels Configured", false, None);
        let _ = menu.append(&empty_item);
    } else {
        for p in &user_panels {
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
        if user_panels.len() > 1 {
            let any_visible = user_panels.iter().any(|p| p.visible);
            let all_label = if any_visible {
                "Hide All Panels"
            } else {
                "Show All Panels"
            };
            let item_all = MenuItem::new(all_label, true, None);
            toggle_all_panels = Some(item_all.id().clone());
            let _ = menu.append(&item_all);
        }
        if ephemeral_count > 0 {
            let item_dismiss = MenuItem::new(
                format!("Dismiss Temporary Panels ({ephemeral_count})"),
                true,
                None,
            );
            dismiss_ephemeral = Some(item_dismiss.id().clone());
            let _ = menu.append(&item_dismiss);
        }
    }

    let _ = menu.append(&PredefinedMenuItem::separator());
    let _ = menu.append(&item_toggle_awake);
    let _ = menu.append(&item_reload);
    let _ = menu.append(&PredefinedMenuItem::separator());
    let _ = menu.append(&item_quit);

    let ids = TrayMenuIds {
        setup_permissions,
        unlock_now,
        open_manager: item_open_manager.id().clone(),
        preview_lock: Some(item_preview_lock.id().clone()),
        lock_ghost: lock_ghost_id,
        panel_toggles,
        toggle_all_panels,
        dismiss_ephemeral,
        toggle_awake: Some(item_toggle_awake.id().clone()),
        reload: Some(item_reload.id().clone()),
        quit: item_quit.id().clone(),
    };
    let tooltip = if rdp_lock_suspended {
        "Veil · Ghost Lock Armed (RDP Yielded · Re-locks on Console)".to_string()
    } else {
        #[cfg(target_os = "macos")]
        {
            "Veil · Click for Menu".to_string()
        }
        #[cfg(not(target_os = "macos"))]
        {
            "Veil · Left-click for Control Center · Right-click for Menu".to_string()
        }
    };
    (menu, ids, tooltip)
}

#[cfg(any(target_os = "windows", target_os = "macos"))]
fn handle_menu_event(ev_id: &MenuId, ids: &TrayMenuIds, hub: &StateHub) -> bool {
    if ids.setup_permissions.as_ref().is_some_and(|id| id == ev_id) {
        hub.emit(HubEvent::PermissionSetupRequested);
    } else if ids.unlock_now.as_ref().is_some_and(|id| id == ev_id) {
        hub.emit(HubEvent::RemoteUnlockRequested {
            intent: UnlockIntent::UnlockOnly,
        });
    } else if *ev_id == ids.open_manager {
        if hub.is_locked() {
            hub.emit(HubEvent::RemoteUnlockRequested {
                intent: UnlockIntent::OpenManager,
            });
        } else {
            hub.emit(HubEvent::OpenManagerRequested);
        }
    } else if ids.preview_lock.as_ref().is_some_and(|id| id == ev_id) {
        hub.emit(HubEvent::PreviewLockRequested);
    } else if ids.lock_ghost.as_ref().is_some_and(|id| id == ev_id) {
        veil_platform::preclaim_lock_foreground();
        hub.emit(HubEvent::LockRequested {
            mode: LockMode::Ghost,
        });
    } else if let Some((_, panel_id)) = ids.panel_toggles.iter().find(|(mid, _)| mid == ev_id) {
        hub.toggle_panel(panel_id);
    } else if ids.toggle_all_panels.as_ref().is_some_and(|id| id == ev_id) {
        hub.toggle_all_panels();
    } else if ids.dismiss_ephemeral.as_ref().is_some_and(|id| id == ev_id) {
        hub.clear_ephemeral_panels();
    } else if ids.toggle_awake.as_ref().is_some_and(|id| id == ev_id) {
        let current = hub.status().keep_awake;
        hub.set_keep_awake(!current);
    } else if ids.reload.as_ref().is_some_and(|id| id == ev_id) {
        hub.emit(HubEvent::ConfigReloadRequested);
    } else if *ev_id == ids.quit {
        if hub.is_locked() || hub.status().rdp_lock_suspended {
            hub.emit(HubEvent::RemoteUnlockRequested {
                intent: UnlockIntent::Quit,
            });
        } else {
            hub.emit(HubEvent::ShutdownRequested);
            return true;
        }
    }
    false
}

#[cfg(any(target_os = "windows", target_os = "macos"))]
fn build_shield_icon(locked: bool) -> Icon {
    const SIZE: u32 = 32;
    let rgba = crate::design::build_tray_icon_rgba(SIZE, locked);
    Icon::from_rgba(rgba, SIZE, SIZE).expect("valid tray icon")
}

// ============================================================================
// Public Entry Points: Background Thread (Windows / Linux) & Main Thread (macOS)
// ============================================================================

/// Spawn the background tray/hotkey thread on Windows and Linux.
/// On macOS this is a no-op because AppKit requires `MainThreadTrayHost` on the main thread.
pub fn spawn_tray_and_hotkey(hub: StateHub, hotkeys: TrayHotkeys, default_mode: LockMode) {
    #[cfg(target_os = "windows")]
    {
        let _ = thread::Builder::new()
            .name("veil-tray".into())
            .spawn(move || {
                run_windows_tray_thread(hub, hotkeys, default_mode);
            });
    }
    #[cfg(target_os = "linux")]
    {
        let _ = thread::Builder::new()
            .name("veil-tray-linux".into())
            .spawn(move || {
                run_linux_tray_thread(hub, hotkeys, default_mode);
            });
    }
    #[cfg(target_os = "macos")]
    {
        let _ = (hub, hotkeys, default_mode);
    }
}

/// Main-thread tray & hotkey host polled inside `VeilDaemon`.
/// Active on macOS (AppKit main thread requirement); zero-cost no-op on Windows & Linux.
#[cfg(target_os = "macos")]
pub struct MainThreadTrayHost {
    hub: StateHub,
    default_mode: LockMode,
    tray: Option<TrayIcon>,
    ids: TrayMenuIds,
    hotkey_manager: Option<GlobalHotKeyManager>,
    bound: BoundHotkeys,
    hub_rx: tokio::sync::broadcast::Receiver<HubEvent>,
    last_locked: bool,
    last_lock_mode: LockMode,
    last_panels: Vec<PanelMenuSnapshot>,
    last_permissions_missing: bool,
    current_hotkeys: TrayHotkeys,
}

#[cfg(target_os = "macos")]
impl MainThreadTrayHost {
    pub fn new(
        hub: StateHub,
        initial_hotkeys: TrayHotkeys,
        default_mode: LockMode,
        permissions_missing: bool,
    ) -> Self {
        let initial_status = hub.status();
        let last_locked = initial_status.locked;
        let last_lock_mode = initial_status.lock_mode;
        let last_panels = snapshot_panels(&hub.list_panels());
        let (initial_menu, ids, initial_tooltip) =
            build_tray_menu(last_locked, false, &last_panels, permissions_missing);

        let icon = build_shield_icon(last_locked);
        let tray = match TrayIconBuilder::new()
            .with_menu(Box::new(initial_menu))
            .with_menu_on_left_click(true)
            .with_tooltip(initial_tooltip)
            .with_icon(icon)
            .build()
        {
            Ok(t) => Some(t),
            Err(err) => {
                warn!(%err, "failed to create macOS Menu Bar status item");
                None
            }
        };

        let hotkey_manager = GlobalHotKeyManager::new().ok();
        let mut bound = BoundHotkeys::default();
        rebind_hotkeys(
            &hotkey_manager,
            &mut bound,
            &initial_hotkeys,
            &last_panels,
            &hub,
        );
        let hub_rx = hub.subscribe();

        Self {
            hub,
            default_mode,
            tray,
            ids,
            hotkey_manager,
            bound,
            hub_rx,
            last_locked,
            last_lock_mode,
            last_panels,
            last_permissions_missing: permissions_missing,
            current_hotkeys: initial_hotkeys,
        }
    }

    /// Poll menu clicks, global hotkeys, and live lock/panel menu updates on the macOS main thread.
    pub fn poll(&mut self, permissions_missing: bool) {
        let cur_status = self.hub.status();
        let cur_panels = snapshot_panels(&self.hub.list_panels());
        let panel_hotkeys_changed = cur_panels
            .iter()
            .map(|p| (&p.id, &p.hotkey))
            .ne(self.last_panels.iter().map(|p| (&p.id, &p.hotkey)));
        if cur_status.locked != self.last_locked
            || cur_status.lock_mode != self.last_lock_mode
            || cur_panels != self.last_panels
            || permissions_missing != self.last_permissions_missing
        {
            let locked_changed = cur_status.locked != self.last_locked;
            self.last_locked = cur_status.locked;
            self.last_lock_mode = cur_status.lock_mode;
            self.last_panels = cur_panels;
            self.last_permissions_missing = permissions_missing;
            let (next_menu, next_ids, next_tooltip) = build_tray_menu(
                self.last_locked,
                false,
                &self.last_panels,
                self.last_permissions_missing,
            );
            self.ids = next_ids;
            if let Some(t) = self.tray.as_ref() {
                t.set_menu(Some(Box::new(next_menu)));
                let _ = t.set_tooltip(Some(next_tooltip));
                if locked_changed {
                    let _ = t.set_icon(Some(build_shield_icon(self.last_locked)));
                }
            }
            if panel_hotkeys_changed {
                rebind_hotkeys(
                    &self.hotkey_manager,
                    &mut self.bound,
                    &self.current_hotkeys,
                    &self.last_panels,
                    &self.hub,
                );
            }
        }

        loop {
            match self.hub_rx.try_recv() {
                Ok(HubEvent::HotkeysUpdated {
                    lock_hotkey,
                    panels_hotkey,
                }) => {
                    self.current_hotkeys = TrayHotkeys {
                        lock_hotkey,
                        panels_hotkey,
                    };
                    rebind_hotkeys(
                        &self.hotkey_manager,
                        &mut self.bound,
                        &self.current_hotkeys,
                        &self.last_panels,
                        &self.hub,
                    );
                }
                Ok(_) => continue,
                Err(tokio::sync::broadcast::error::TryRecvError::Lagged(_)) => continue,
                Err(_) => break,
            }
        }

        let tray_rx = TrayIconEvent::receiver();
        while let Ok(ev) = tray_rx.try_recv() {
            if let TrayIconEvent::DoubleClick {
                button: MouseButton::Left,
                ..
            } = ev
            {
                if self.hub.is_locked() {
                    self.hub.emit(HubEvent::RemoteUnlockRequested {
                        intent: UnlockIntent::OpenManager,
                    });
                } else {
                    self.hub.emit(HubEvent::OpenManagerRequested);
                }
            }
        }

        let menu_rx = MenuEvent::receiver();
        while let Ok(ev) = menu_rx.try_recv() {
            let _ = handle_menu_event(&ev.id, &self.ids, &self.hub);
        }

        let hotkey_rx = GlobalHotKeyEvent::receiver();
        while let Ok(ev) = hotkey_rx.try_recv() {
            dispatch_hotkey_event(&ev, &self.bound, &self.hub, self.default_mode);
        }
    }
}

#[cfg(not(target_os = "macos"))]
pub struct MainThreadTrayHost;

#[cfg(not(target_os = "macos"))]
impl MainThreadTrayHost {
    pub fn new(
        _hub: StateHub,
        _initial_hotkeys: TrayHotkeys,
        _default_mode: LockMode,
        _permissions_missing: bool,
    ) -> Self {
        Self
    }

    pub fn poll(&mut self, _permissions_missing: bool) {}
}

// ============================================================================
// Windows Background Tray Thread
// ============================================================================

#[cfg(target_os = "windows")]
fn run_windows_tray_thread(hub: StateHub, initial_hotkeys: TrayHotkeys, default_mode: LockMode) {
    let initial_status = hub.status();
    let mut last_locked = initial_status.locked;
    let mut last_rdp_suspended = initial_status.rdp_lock_suspended;
    let mut last_lock_mode = initial_status.lock_mode;
    let mut last_panels = snapshot_panels(&hub.list_panels());
    let mut current_hotkeys = initial_hotkeys;
    let (initial_menu, mut ids, initial_tooltip) =
        build_tray_menu(last_locked, last_rdp_suspended, &last_panels, false);

    let icon = build_shield_icon(last_locked || last_rdp_suspended);
    let tray: Option<TrayIcon> = match TrayIconBuilder::new()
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
    let mut state_sync_needed = false;
    let mut last_safety_sync = std::time::Instant::now();

    loop {
        pump_windows_messages();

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
                    state_sync_needed = true;
                }
                Ok(HubEvent::ShutdownRequested) => {
                    if !hub.is_locked() && !hub.is_rdp_lock_suspended() {
                        return;
                    }
                }
                Ok(
                    HubEvent::PanelsChanged
                    | HubEvent::LockRequested { .. }
                    | HubEvent::UnlockRequested { .. }
                    | HubEvent::RemoteUnlockRequested { .. }
                    | HubEvent::ConfigReloadRequested,
                ) => {
                    state_sync_needed = true;
                }
                Ok(HubEvent::SnapshotChanged { .. }) => {
                    if hub.is_locked() != last_locked
                        || hub.is_rdp_lock_suspended() != last_rdp_suspended
                    {
                        state_sync_needed = true;
                    }
                }
                Ok(_) => continue,
                Err(tokio::sync::broadcast::error::TryRecvError::Lagged(_)) => {
                    state_sync_needed = true;
                    continue;
                }
                Err(_) => break,
            }
        }

        if state_sync_needed || last_safety_sync.elapsed() >= Duration::from_secs(2) {
            state_sync_needed = false;
            last_safety_sync = std::time::Instant::now();
            let cur_status = hub.status();
            let cur_panels = snapshot_panels(&hub.list_panels());
            let panel_hotkeys_changed = cur_panels
                .iter()
                .map(|p| (&p.id, &p.hotkey))
                .ne(last_panels.iter().map(|p| (&p.id, &p.hotkey)));
            if cur_status.locked != last_locked
                || cur_status.rdp_lock_suspended != last_rdp_suspended
                || cur_status.lock_mode != last_lock_mode
                || cur_panels != last_panels
            {
                let prev_badge = last_locked || last_rdp_suspended;
                let next_badge = cur_status.locked || cur_status.rdp_lock_suspended;
                let icon_changed = prev_badge != next_badge;
                last_locked = cur_status.locked;
                last_rdp_suspended = cur_status.rdp_lock_suspended;
                last_lock_mode = cur_status.lock_mode;
                last_panels = cur_panels;
                let (next_menu, next_ids, next_tooltip) =
                    build_tray_menu(last_locked, last_rdp_suspended, &last_panels, false);
                ids = next_ids;
                if let Some(t) = tray.as_ref() {
                    t.set_menu(Some(Box::new(next_menu)));
                    let _ = t.set_tooltip(Some(next_tooltip));
                    if icon_changed {
                        let _ = t.set_icon(Some(build_shield_icon(next_badge)));
                    }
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
            if handle_menu_event(&ev.id, &ids, &hub) {
                return;
            }
        }

        while let Ok(ev) = hotkey_rx.try_recv() {
            dispatch_hotkey_event(&ev, &bound, &hub, default_mode);
        }

        thread::sleep(Duration::from_millis(50));
    }
}

// ============================================================================
// Ubuntu Linux Pure-Rust D-Bus StatusNotifierItem (`ksni`) + X11 Global Hotkeys
// ============================================================================

#[cfg(target_os = "linux")]
struct LinuxVeilTray {
    hub: StateHub,
    locked: bool,
    lock_mode: LockMode,
    panels: Vec<PanelMenuSnapshot>,
    icon_argb32: Vec<u8>,
}

#[cfg(target_os = "linux")]
impl ksni::Tray for LinuxVeilTray {
    fn id(&self) -> String {
        "io.veil-rs.veil".into()
    }

    fn title(&self) -> String {
        if self.locked {
            "Veil (Ambient Display)".into()
        } else {
            "Veil".into()
        }
    }

    fn icon_pixmap(&self) -> Vec<ksni::Icon> {
        vec![ksni::Icon {
            width: 32,
            height: 32,
            data: self.icon_argb32.clone(),
        }]
    }

    fn activate(&mut self, _x: i32, _y: i32) {
        if self.hub.is_locked() {
            self.hub.emit(HubEvent::RemoteUnlockRequested {
                intent: UnlockIntent::OpenManager,
            });
        } else {
            self.hub.emit(HubEvent::OpenManagerRequested);
        }
    }

    fn menu(&self) -> Vec<ksni::MenuItem<Self>> {
        use ksni::menu::*;
        if self.locked {
            return vec![
                StandardItem {
                    label: "[AMBIENT] Status Display Active".into(),
                    enabled: false,
                    ..Default::default()
                }
                .into(),
                StandardItem {
                    label: "Exit Ambient Display".into(),
                    activate: Box::new(|this: &mut Self| {
                        this.hub.emit(HubEvent::RemoteUnlockRequested {
                            intent: UnlockIntent::UnlockOnly,
                        });
                    }),
                    ..Default::default()
                }
                .into(),
                ksni::MenuItem::Separator,
                StandardItem {
                    label: "Open Veil Control Center".into(),
                    activate: Box::new(|this: &mut Self| {
                        this.hub.emit(HubEvent::RemoteUnlockRequested {
                            intent: UnlockIntent::OpenManager,
                        });
                    }),
                    ..Default::default()
                }
                .into(),
                StandardItem {
                    label: "Quit Veil".into(),
                    activate: Box::new(|this: &mut Self| {
                        this.hub.emit(HubEvent::RemoteUnlockRequested {
                            intent: UnlockIntent::Quit,
                        });
                    }),
                    ..Default::default()
                }
                .into(),
            ];
        }

        let mut items: Vec<ksni::MenuItem<Self>> = vec![
            StandardItem {
                label: "Open Veil Control Center".into(),
                activate: Box::new(|this: &mut Self| {
                    this.hub.emit(HubEvent::OpenManagerRequested);
                }),
                ..Default::default()
            }
            .into(),
            StandardItem {
                label: "Ambient Display Preview".into(),
                activate: Box::new(|this: &mut Self| {
                    this.hub.emit(HubEvent::PreviewLockRequested);
                }),
                ..Default::default()
            }
            .into(),
            ksni::MenuItem::Separator,
            StandardItem {
                label: "Enter Ambient Display".into(),
                activate: Box::new(|this: &mut Self| {
                    this.hub.emit(HubEvent::LockRequested {
                        mode: LockMode::Strict,
                    });
                }),
                ..Default::default()
            }
            .into(),
            ksni::MenuItem::Separator,
        ];

        let user_panels: Vec<&PanelMenuSnapshot> =
            self.panels.iter().filter(|p| !p.ephemeral).collect();
        let ephemeral_count = self.panels.iter().filter(|p| p.ephemeral).count();
        if user_panels.is_empty() && ephemeral_count == 0 {
            items.push(
                StandardItem {
                    label: "No Panels Configured".into(),
                    enabled: false,
                    ..Default::default()
                }
                .into(),
            );
        } else {
            for p in &user_panels {
                let verb = if p.visible { "Hide" } else { "Show" };
                let label = match p.hotkey.as_deref() {
                    Some(hk) if !hk.is_empty() => format!("{verb} {} ({hk})", p.title),
                    _ => format!("{verb} {}", p.title),
                };
                let pid = p.id.clone();
                items.push(
                    StandardItem {
                        label,
                        activate: Box::new(move |this: &mut Self| {
                            this.hub.toggle_panel(&pid);
                        }),
                        ..Default::default()
                    }
                    .into(),
                );
            }
            if user_panels.len() > 1 {
                let any_visible = user_panels.iter().any(|p| p.visible);
                items.push(
                    StandardItem {
                        label: if any_visible {
                            "Hide All Panels".into()
                        } else {
                            "Show All Panels".into()
                        },
                        activate: Box::new(|this: &mut Self| {
                            this.hub.toggle_all_panels();
                        }),
                        ..Default::default()
                    }
                    .into(),
                );
            }
            if ephemeral_count > 0 {
                items.push(
                    StandardItem {
                        label: format!("Dismiss Temporary Panels ({ephemeral_count})"),
                        activate: Box::new(|this: &mut Self| {
                            this.hub.clear_ephemeral_panels();
                        }),
                        ..Default::default()
                    }
                    .into(),
                );
            }
        }

        items.push(ksni::MenuItem::Separator);
        items.push(
            StandardItem {
                label: "Toggle Keep Awake".into(),
                activate: Box::new(|this: &mut Self| {
                    let cur = this.hub.status().keep_awake;
                    this.hub.set_keep_awake(!cur);
                }),
                ..Default::default()
            }
            .into(),
        );
        items.push(
            StandardItem {
                label: "Reload Config & Theme".into(),
                activate: Box::new(|this: &mut Self| {
                    this.hub.emit(HubEvent::ConfigReloadRequested);
                }),
                ..Default::default()
            }
            .into(),
        );
        items.push(ksni::MenuItem::Separator);
        items.push(
            StandardItem {
                label: "Quit Veil".into(),
                activate: Box::new(|this: &mut Self| {
                    if this.hub.is_locked() {
                        this.hub.emit(HubEvent::RemoteUnlockRequested {
                            intent: UnlockIntent::Quit,
                        });
                    } else {
                        this.hub.emit(HubEvent::ShutdownRequested);
                    }
                }),
                ..Default::default()
            }
            .into(),
        );
        items
    }
}

#[cfg(target_os = "linux")]
fn build_argb32_shield_icon(locked: bool) -> Vec<u8> {
    const SIZE: u32 = 32;
    let rgba = crate::design::build_tray_icon_rgba(SIZE, locked);
    let mut argb = Vec::with_capacity(rgba.len());
    for px in rgba.chunks_exact(4) {
        argb.push(px[3]); // A
        argb.push(px[0]); // R
        argb.push(px[1]); // G
        argb.push(px[2]); // B
    }
    argb
}

#[cfg(target_os = "linux")]
fn run_linux_tray_thread(hub: StateHub, initial_hotkeys: TrayHotkeys, default_mode: LockMode) {
    use ksni::blocking::TrayMethods;

    let initial_status = hub.status();
    let mut last_locked = initial_status.locked;
    let mut last_lock_mode = initial_status.lock_mode;
    let mut last_panels = snapshot_panels(&hub.list_panels());
    let mut current_hotkeys = initial_hotkeys;

    let tray_service = LinuxVeilTray {
        hub: hub.clone(),
        locked: last_locked,
        lock_mode: last_lock_mode,
        panels: last_panels.clone(),
        icon_argb32: build_argb32_shield_icon(last_locked),
    };
    let handle = match tray_service.spawn() {
        Ok(h) => Some(h),
        Err(err) => {
            warn!(%err, "failed to register Linux D-Bus StatusNotifierItem tray");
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
    let hotkey_rx = GlobalHotKeyEvent::receiver();

    loop {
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
            let locked_changed = cur_status.locked != last_locked;
            last_locked = cur_status.locked;
            last_lock_mode = cur_status.lock_mode;
            last_panels = cur_panels;
            if let Some(h) = handle.as_ref() {
                let locked_copy = last_locked;
                let mode_copy = last_lock_mode;
                let panels_copy = last_panels.clone();
                let next_icon = locked_changed.then(|| build_argb32_shield_icon(locked_copy));
                h.update(move |tray: &mut LinuxVeilTray| {
                    tray.locked = locked_copy;
                    tray.lock_mode = mode_copy;
                    tray.panels = panels_copy;
                    if let Some(icon) = next_icon {
                        tray.icon_argb32 = icon;
                    }
                });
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
                        if let Some(h) = handle {
                            h.shutdown();
                        }
                        return;
                    }
                }
                Ok(_) => continue,
                Err(tokio::sync::broadcast::error::TryRecvError::Lagged(_)) => continue,
                Err(_) => break,
            }
        }

        while let Ok(ev) = hotkey_rx.try_recv() {
            dispatch_hotkey_event(&ev, &bound, &hub, default_mode);
        }

        thread::sleep(Duration::from_millis(20));
    }
}

// ============================================================================
// Shared Hotkey Registration & Parsing
// ============================================================================

fn dispatch_hotkey_event(
    ev: &GlobalHotKeyEvent,
    bound: &BoundHotkeys,
    hub: &StateHub,
    default_mode: LockMode,
) {
    if ev.state != HotKeyState::Pressed {
        return;
    }
    let locked = hub.is_locked();
    if locked {
        // On macOS & Ubuntu (Ambient Status Display, no security lock), let the primary hotkey
        // toggle Ambient Display off cleanly. On Windows, ignore all global hotkeys while locked.
        if !hub.status().capabilities.ghost_capture_exclusion
            && bound.lock.is_some_and(|h| h.id() == ev.id)
        {
            hub.emit(HubEvent::LockRequested { mode: default_mode });
        }
        return;
    }
    if bound.lock.is_some_and(|h| h.id() == ev.id) {
        veil_platform::preclaim_lock_foreground();
        hub.emit(HubEvent::LockRequested { mode: default_mode });
    } else if bound.panels.is_some_and(|h| h.id() == ev.id) {
        hub.toggle_all_panels();
    } else if let Some((panel_id, _)) = bound.per_panel.iter().find(|(_, h)| h.id() == ev.id) {
        hub.toggle_panel(panel_id);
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

/// Parse simple hotkey strings like `Ctrl+Alt+L`, `Cmd+Option+L`, `Ctrl+Shift+K`.
pub fn parse_hotkey(spec: &str) -> Option<HotKey> {
    let mut mods = Modifiers::empty();
    let mut code: Option<Code> = None;

    for part in spec.split('+').map(|s| s.trim().to_ascii_lowercase()) {
        match part.as_str() {
            "ctrl" | "control" => mods |= Modifiers::CONTROL,
            "alt" | "option" | "opt" => mods |= Modifiers::ALT,
            "shift" => mods |= Modifiers::SHIFT,
            "win" | "super" | "meta" | "cmd" | "command" => mods |= Modifiers::META,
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

#[cfg(all(test, target_os = "windows"))]
mod tests {
    use super::*;

    #[test]
    fn tray_menu_aligns_with_unlocked_rdp_yielded_and_locked_states() {
        let (_m_open, ids_open, tip_open) = build_tray_menu(false, false, &[], false);
        assert!(ids_open.lock_ghost.is_some());
        assert!(ids_open.unlock_now.is_none());
        assert!(!tip_open.contains("RDP Yielded"));

        let (_m_rdp, ids_rdp, tip_rdp) = build_tray_menu(false, true, &[], false);
        assert!(
            ids_rdp.lock_ghost.is_none(),
            "RDP-yielded tray menu should hide Lock Screen once Ghost Lock is armed"
        );
        assert!(
            ids_rdp.unlock_now.is_some(),
            "RDP-yielded tray menu must expose Unlock & Disarm Lock"
        );
        assert!(tip_rdp.contains("RDP Yielded"));

        let (_m_locked, ids_locked, tip_locked) = build_tray_menu(true, false, &[], false);
        assert!(ids_locked.lock_ghost.is_none());
        assert!(ids_locked.unlock_now.is_some());
        assert!(tip_locked.contains("LOCKED"));
    }
}
