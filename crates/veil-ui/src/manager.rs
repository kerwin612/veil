//! Interactive Veil Control Center (Main Window GUI) for managing surfaces, layouts,
//! themes, plugins, security passwords, hotkeys, and safe lock screen preview.

use chrono::Local;
use iced::widget::{
    Column, Row, button, column, container, row, scrollable, space, text, text_input, toggler,
};
use iced::{Alignment, Border, Color, Element, Length, Padding};
use veil_core::{HudAnchor, Rgba, VeilConfig, VeilTheme};
use veil_protocol::{
    ActiveLayoutsDto, AgentStatus, DashboardSnapshot, LayoutSummaryDto, LockMode, LogLevel,
    MonitorRole, PluginActionKind, PluginState, PluginStatusDto, SurfaceKind,
};

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum ManagerTab {
    #[default]
    Overview,
    Surfaces,
    Plugins,
    Security,
    Logs,
}

#[derive(Debug, Clone)]
pub enum ManagerAction {
    SelectTab(ManagerTab),
    ToggleHud(bool),
    ToggleDesktop(bool),
    ToggleHudCaptureExcluded(bool),
    ToggleHudClickThrough(bool),
    SetHudAnchor(HudAnchor),
    SetTheme(String),
    UseLayout {
        surface: SurfaceKind,
        role: MonitorRole,
        layout_id: String,
    },
    PluginAction {
        id: String,
        action: PluginActionKind,
    },
    ToggleKeepAwake(bool),
    ToggleWatchdogFallback(bool),
    ToggleSecureDesktopFallback(bool),
    PasswordInputChanged(String),
    PasswordConfirmChanged(String),
    SavePassword,
    LockHotkeyChanged(String),
    HudHotkeyChanged(String),
    DesktopHotkeyChanged(String),
    SaveHotkeys,
    OpenLockPreview,
    EngageRealLock(LockMode),
    PushDemoData,
    ClearLogs,
}

pub struct ManagerFormState {
    pub tab: ManagerTab,
    pub password_input: String,
    pub password_confirm: String,
    pub lock_hotkey_input: String,
    pub hud_hotkey_input: String,
    pub desktop_hotkey_input: String,
    pub notice: Option<(String, bool)>,
}

impl ManagerFormState {
    pub fn from_config(cfg: &VeilConfig) -> Self {
        Self {
            tab: ManagerTab::Overview,
            password_input: String::new(),
            password_confirm: String::new(),
            lock_hotkey_input: cfg.general.lock_hotkey.clone(),
            hud_hotkey_input: cfg.general.hud_hotkey.clone(),
            desktop_hotkey_input: cfg.general.desktop_hotkey.clone(),
            notice: None,
        }
    }
}

pub struct ManagerViewData<'a> {
    pub form: &'a ManagerFormState,
    pub config: &'a VeilConfig,
    pub theme: &'a VeilTheme,
    pub snapshot: &'a DashboardSnapshot,
    pub layouts: &'a [LayoutSummaryDto],
    pub active_layouts: &'a ActiveLayoutsDto,
    pub plugins: &'a [PluginStatusDto],
    pub config_path: &'a str,
}

fn c(rgba: Rgba) -> Color {
    Color::from_rgba(rgba.r, rgba.g, rgba.b, rgba.a)
}

pub fn render_manager<'a>(data: ManagerViewData<'a>) -> Element<'a, ManagerAction> {
    let bg = c(data.theme.bg_primary_rgba());
    let sidebar = render_sidebar(&data);
    let main_body = match data.form.tab {
        ManagerTab::Overview => render_overview(&data),
        ManagerTab::Surfaces => render_surfaces(&data),
        ManagerTab::Plugins => render_plugins(&data),
        ManagerTab::Security => render_security(&data),
        ManagerTab::Logs => render_logs(&data),
    };

    let mut content_col = Column::new()
        .spacing(16)
        .width(Length::Fill)
        .height(Length::Fill);

    if let Some((msg, is_err)) = &data.form.notice {
        let col = if *is_err {
            c(data.theme.danger_rgba())
        } else {
            c(data.theme.success_rgba())
        };
        let bg_pill = Color::from_rgba(col.r, col.g, col.b, 0.14);
        content_col = content_col.push(
            container(text(msg.as_str()).size(13).color(col))
                .padding(Padding::from([10, 14]))
                .width(Length::Fill)
                .style(move |_| container::Style {
                    background: Some(bg_pill.into()),
                    border: Border {
                        color: col,
                        width: 1.0,
                        radius: 10.0.into(),
                    },
                    ..Default::default()
                }),
        );
    }

    content_col = content_col.push(
        scrollable(main_body)
            .width(Length::Fill)
            .height(Length::Fill),
    );

    let shell = row![
        sidebar,
        container(content_col)
            .padding(24)
            .width(Length::Fill)
            .height(Length::Fill),
    ]
    .width(Length::Fill)
    .height(Length::Fill);

    container(shell)
        .width(Length::Fill)
        .height(Length::Fill)
        .style(move |_| container::Style {
            background: Some(bg.into()),
            ..Default::default()
        })
        .into()
}

fn render_sidebar<'a>(data: &ManagerViewData<'a>) -> Element<'a, ManagerAction> {
    let surface = c(data.theme.bg_surface_rgba());
    let border = c(data.theme.border_rgba());
    let accent = c(data.theme.accent_rgba());
    let txt = c(data.theme.text_primary_rgba());
    let muted = c(data.theme.text_muted_rgba());

    let tabs = [
        (ManagerTab::Overview, "Overview"),
        (ManagerTab::Surfaces, "Surfaces & Layouts"),
        (ManagerTab::Plugins, "Plugins"),
        (ManagerTab::Security, "Security & Hotkeys"),
        (ManagerTab::Logs, "Activity Log"),
    ];

    let mut nav = Column::new().spacing(6).width(Length::Fill);
    for (tab, label) in tabs {
        let active = data.form.tab == tab;
        let btn_bg = if active {
            Color::from_rgba(accent.r, accent.g, accent.b, 0.16)
        } else {
            Color::TRANSPARENT
        };
        let btn_txt = if active { accent } else { txt };
        let btn_border = if active {
            Color::from_rgba(accent.r, accent.g, accent.b, 0.5)
        } else {
            Color::TRANSPARENT
        };

        nav = nav.push(
            button(text(label).size(14).color(btn_txt))
                .width(Length::Fill)
                .padding(Padding::from([10, 14]))
                .style(move |_, _| button::Style {
                    background: Some(btn_bg.into()),
                    text_color: btn_txt,
                    border: Border {
                        color: btn_border,
                        width: 1.0,
                        radius: 10.0.into(),
                    },
                    ..Default::default()
                })
                .on_press(ManagerAction::SelectTab(tab)),
        );
    }

    let footer = column![
        text(format!("Veil v{}", data.snapshot.status.version))
            .size(12)
            .color(muted),
        text("Close window minimizes to tray").size(11).color(muted),
    ]
    .spacing(2);

    let col = column![
        row![
            pill("VEIL", accent),
            text("Control Center").size(16).color(txt),
        ]
        .spacing(10)
        .align_y(Alignment::Center),
        space().height(18),
        nav,
        space().height(Length::Fill),
        footer,
    ]
    .padding(20)
    .width(Length::Fixed(225.0))
    .height(Length::Fill);

    container(col)
        .height(Length::Fill)
        .style(move |_| container::Style {
            background: Some(surface.into()),
            border: Border {
                color: border,
                width: 1.0,
                radius: 0.0.into(),
            },
            ..Default::default()
        })
        .into()
}

fn render_overview<'a>(data: &ManagerViewData<'a>) -> Element<'a, ManagerAction> {
    let txt = c(data.theme.text_primary_rgba());
    let secondary = c(data.theme.text_secondary_rgba());
    let muted = c(data.theme.text_muted_rgba());
    let accent = c(data.theme.accent_rgba());
    let success = c(data.theme.success_rgba());
    let warn = c(data.theme.warn_rgba());
    let info = c(data.theme.info_rgba());

    let status = &data.snapshot.status;
    let password_set = data.config.security.password_hash.is_some();

    let header = column![
        text("Dashboard Overview").size(24).color(txt),
        text("Ghost Surface Runtime · Lock / Floating HUD / Desktop Ambient Board")
            .size(13)
            .color(muted),
    ]
    .spacing(4);

    let stats = row![
        stat_card(
            "AGENTS",
            format!("{} active", status.active_agents),
            format!(
                "{} total · {} alert",
                data.snapshot.agents.len(),
                status.attention_count
            ),
            info,
            data.theme
        ),
        stat_card(
            "PLUGINS",
            format!("{} active", status.active_plugins),
            format!("{} discovered", data.plugins.len()),
            accent,
            data.theme
        ),
        stat_card(
            "SURFACES",
            format!(
                "HUD {} · Desk {}",
                if status.hud_enabled { "ON" } else { "OFF" },
                if status.desktop_enabled { "ON" } else { "OFF" }
            ),
            format!("{} monitor(s)", status.monitors),
            success,
            data.theme
        ),
        stat_card(
            "SECURITY",
            if password_set {
                "Password Ready"
            } else {
                "No Password"
            },
            if data.config.security.fallback_lock_on_kill {
                "Watchdog armed on lock"
            } else {
                "Watchdog disabled"
            },
            if password_set { success } else { warn },
            data.theme
        ),
    ]
    .spacing(12)
    .width(Length::Fill);

    // Quick actions
    let mut actions_row = row![
        action_btn(
            if status.hud_enabled {
                "Hide Floating HUD"
            } else {
                "Show Floating HUD"
            },
            accent,
            ManagerAction::ToggleHud(!status.hud_enabled)
        ),
        action_btn(
            if status.desktop_enabled {
                "Hide Desktop Board"
            } else {
                "Show Desktop Board"
            },
            info,
            ManagerAction::ToggleDesktop(!status.desktop_enabled)
        ),
        action_btn(
            "Safe Preview Lock (RDP-Safe)",
            success,
            ManagerAction::OpenLockPreview
        ),
        action_btn(
            "Push Demo Telemetry",
            secondary,
            ManagerAction::PushDemoData
        ),
    ]
    .spacing(10)
    .align_y(Alignment::Center);

    if password_set {
        actions_row = actions_row.push(action_btn(
            "Lock Now (Ghost)",
            warn,
            ManagerAction::EngageRealLock(LockMode::Ghost),
        ));
    }

    let rdp_hint = text(
        "Tip (Remote Desktop): Floating HUD & Desktop Board are visible in RDP by default. Use `Safe Preview Lock` to test Lock layouts over RDP without hooking keyboard or triggering Win+L.",
    )
    .size(12)
    .color(muted);

    let quick_card = panel_card(
        "QUICK ACTIONS",
        column![actions_row, space().height(8), rdp_hint]
            .spacing(4)
            .into(),
        data.theme,
    );

    // Live agent preview
    let mut agents_col = Column::new().spacing(8).width(Length::Fill);
    if data.snapshot.agents.is_empty() {
        agents_col = agents_col.push(
            text("No agents reporting yet — click `Push Demo Telemetry` or run `veil report ...`.")
                .size(13)
                .color(muted),
        );
    } else {
        for a in data.snapshot.agents.iter().take(6) {
            let st_col = match a.status {
                AgentStatus::Running => info,
                AgentStatus::WaitingAttention => warn,
                AgentStatus::Done => success,
                AgentStatus::Failed => c(data.theme.danger_rgba()),
                _ => muted,
            };
            let pct_txt = a
                .progress
                .map(|p| format!("{p:.0}%"))
                .unwrap_or_else(|| "—".into());
            agents_col = agents_col.push(
                row![
                    pill(a.status.label(), st_col),
                    text(a.title.as_str()).size(14).color(txt),
                    text(a.step.as_deref().unwrap_or("")).size(12).color(muted),
                    space().width(Length::Fill),
                    text(pct_txt).size(13).color(st_col),
                ]
                .spacing(10)
                .align_y(Alignment::Center),
            );
        }
    }

    let agents_card = panel_card("LIVE BUS · std/agents", agents_col.into(), data.theme);

    column![header, stats, quick_card, agents_card]
        .spacing(16)
        .width(Length::Fill)
        .into()
}

fn render_surfaces<'a>(data: &ManagerViewData<'a>) -> Element<'a, ManagerAction> {
    let txt = c(data.theme.text_primary_rgba());
    let muted = c(data.theme.text_muted_rgba());
    let accent = c(data.theme.accent_rgba());

    let header = column![
        text("Surfaces, Layouts & Themes").size(24).color(txt),
        text("Control unlocked surfaces (HUD / Desktop) and explicitly arbitrate which layout owns each surface.")
            .size(13)
            .color(muted),
    ]
    .spacing(4);

    let anchors = [
        (HudAnchor::TopLeft, "Top-Left"),
        (HudAnchor::TopRight, "Top-Right"),
        (HudAnchor::BottomLeft, "Bottom-Left"),
        (HudAnchor::BottomRight, "Bottom-Right"),
    ];
    let mut anchor_row = Row::new().spacing(8).align_y(Alignment::Center);
    anchor_row = anchor_row.push(text("HUD Corner:").size(13).color(muted));
    for (anc, label) in anchors {
        let selected = data.config.surfaces.hud_anchor == anc;
        anchor_row = anchor_row.push(choice_btn(
            label,
            selected,
            accent,
            data.theme,
            ManagerAction::SetHudAnchor(anc),
        ));
    }

    let surface_controls = panel_card(
        "UNLOCKED SURFACES",
        column![
            toggler(data.snapshot.status.hud_enabled)
                .label("Floating Ghost HUD (always-on-top corner overlay while unlocked)")
                .on_toggle(ManagerAction::ToggleHud),
            toggler(data.config.surfaces.hud_capture_excluded)
                .label("Hide HUD from Screen Capture / OBS / Zoom / Remote Desktop (WDA_EXCLUDEFROMCAPTURE)")
                .on_toggle(ManagerAction::ToggleHudCaptureExcluded),
            toggler(data.config.surfaces.hud_click_through)
                .label("HUD Click-Through (mouse clicks pass straight through to windows underneath)")
                .on_toggle(ManagerAction::ToggleHudClickThrough),
            anchor_row,
            space().height(6),
            toggler(data.snapshot.status.desktop_enabled)
                .label("Desktop Ambient Board (bottom-most HWND_BOTTOM layer while unlocked)")
                .on_toggle(ManagerAction::ToggleDesktop),
        ]
        .spacing(10)
        .into(),
        data.theme,
    );

    let themes = ["obsidian", "aurora", "amber"];
    let mut theme_row = Row::new().spacing(10).align_y(Alignment::Center);
    for preset in themes {
        let active = data.theme.name.eq_ignore_ascii_case(preset);
        theme_row = theme_row.push(choice_btn(
            preset,
            active,
            accent,
            data.theme,
            ManagerAction::SetTheme(preset.into()),
        ));
    }
    let theme_card = panel_card("THEME PRESET (HOT-RELOAD)", theme_row.into(), data.theme);

    let lock_layouts = render_layout_picker(
        "LOCK SURFACE (PRIMARY MONITOR)",
        SurfaceKind::Lock,
        MonitorRole::Primary,
        &data.active_layouts.lock_primary,
        data.layouts,
        data.theme,
    );
    let hud_layouts = render_layout_picker(
        "HUD SURFACE (FLOATING)",
        SurfaceKind::Hud,
        MonitorRole::Primary,
        &data.active_layouts.hud,
        data.layouts,
        data.theme,
    );
    let desktop_layouts = render_layout_picker(
        "DESKTOP SURFACE (BOTTOM-MOST)",
        SurfaceKind::Desktop,
        MonitorRole::Primary,
        &data.active_layouts.desktop,
        data.layouts,
        data.theme,
    );

    column![
        header,
        surface_controls,
        theme_card,
        lock_layouts,
        hud_layouts,
        desktop_layouts
    ]
    .spacing(16)
    .width(Length::Fill)
    .into()
}

fn render_layout_picker<'a>(
    title: &'a str,
    surface: SurfaceKind,
    role: MonitorRole,
    active_id: &'a str,
    layouts: &'a [LayoutSummaryDto],
    theme: &'a VeilTheme,
) -> Element<'a, ManagerAction> {
    let accent = c(theme.accent_rgba());
    let txt = c(theme.text_primary_rgba());
    let muted = c(theme.text_muted_rgba());

    let mut list = Column::new().spacing(8).width(Length::Fill);
    let matching: Vec<&LayoutSummaryDto> =
        layouts.iter().filter(|l| l.surface == surface).collect();

    if matching.is_empty() {
        list = list.push(
            text("No layouts registered for this surface.")
                .size(13)
                .color(muted),
        );
    } else {
        for l in matching {
            let is_active = l.id == active_id;
            list = list.push(
                row![
                    choice_btn(
                        if is_active { "Active" } else { "Use" },
                        is_active,
                        accent,
                        theme,
                        ManagerAction::UseLayout {
                            surface,
                            role,
                            layout_id: l.id.clone(),
                        }
                    ),
                    column![
                        text(format!("{}  ({})", l.name, l.id)).size(14).color(txt),
                        text(format!("provider: {}", l.provider))
                            .size(11)
                            .color(muted),
                    ]
                    .spacing(2),
                ]
                .spacing(12)
                .align_y(Alignment::Center),
            );
        }
    }

    panel_card(title, list.into(), theme)
}

fn render_plugins<'a>(data: &ManagerViewData<'a>) -> Element<'a, ManagerAction> {
    let txt = c(data.theme.text_primary_rgba());
    let muted = c(data.theme.text_muted_rgba());
    let accent = c(data.theme.accent_rgba());
    let success = c(data.theme.success_rgba());
    let warn = c(data.theme.warn_rgba());
    let danger = c(data.theme.danger_rgba());

    let header = column![
        text("Microkernel Plugins").size(24).color(txt),
        text("All plugins run with explicit least-privilege permissions and zero access to passwords or raw physical keys.")
            .size(13)
            .color(muted),
    ]
    .spacing(4);

    let mut list = Column::new().spacing(12).width(Length::Fill);
    if data.plugins.is_empty() {
        list = list.push(panel_card(
            "NO PLUGINS DISCOVERED",
            text("Place plugin folders containing `plugin.toml` into your Veil plugins directory or set `VEIL_PLUGINS_DIR`.")
                .size(13)
                .color(muted)
                .into(),
            data.theme,
        ));
    } else {
        for p in data.plugins {
            let (st_label, st_col) = match p.state {
                PluginState::Running => ("RUNNING", success),
                PluginState::StaticLoaded => ("LOADED", accent),
                PluginState::Disabled => ("DISABLED", muted),
                PluginState::Stopped => ("STOPPED", warn),
                PluginState::Crashed => ("CRASHED", danger),
            };

            let perms = if p.permissions.is_empty() {
                "none".into()
            } else {
                format!("{:?}", p.permissions)
            };

            let mut btns = Row::new().spacing(8);
            if p.state == PluginState::Disabled {
                btns = btns.push(action_btn(
                    "Enable",
                    success,
                    ManagerAction::PluginAction {
                        id: p.id.clone(),
                        action: PluginActionKind::Enable,
                    },
                ));
            } else {
                btns = btns.push(action_btn(
                    "Restart",
                    accent,
                    ManagerAction::PluginAction {
                        id: p.id.clone(),
                        action: PluginActionKind::Restart,
                    },
                ));
                btns = btns.push(action_btn(
                    "Disable",
                    warn,
                    ManagerAction::PluginAction {
                        id: p.id.clone(),
                        action: PluginActionKind::Disable,
                    },
                ));
            }

            let mut body = column![
                row![
                    pill(st_label, st_col),
                    text(format!("{} ({}) v{}", p.name, p.id, p.version))
                        .size(15)
                        .color(txt),
                    space().width(Length::Fill),
                    btns,
                ]
                .spacing(10)
                .align_y(Alignment::Center),
                text(p.description.as_str())
                    .size(13)
                    .color(c(data.theme.text_secondary_rgba())),
                text(format!(
                    "Permissions: {perms}  ·  Layouts: {:?}",
                    p.provided_layouts
                ))
                .size(12)
                .color(muted),
            ]
            .spacing(6);

            if let Some(err) = &p.last_error {
                body = body.push(text(format!("Last error: {err}")).size(12).color(danger));
            }

            list = list.push(panel_card("PLUGIN", body.into(), data.theme));
        }
    }

    column![header, list].spacing(16).width(Length::Fill).into()
}

fn render_security<'a>(data: &ManagerViewData<'a>) -> Element<'a, ManagerAction> {
    let txt = c(data.theme.text_primary_rgba());
    let muted = c(data.theme.text_muted_rgba());
    let accent = c(data.theme.accent_rgba());
    let success = c(data.theme.success_rgba());

    let header = column![
        text("Security, Password & Hotkeys").size(24).color(txt),
        text(format!("Config file: {}", data.config_path))
            .size(12)
            .color(muted),
    ]
    .spacing(4);

    let pass_status = if data.config.security.password_hash.is_some() {
        "Password configured (Argon2id salted hash)"
    } else {
        "No password configured yet — set one below before using Real Lock"
    };

    let pass_card = panel_card(
        "LOCK PASSWORD (ARGON2ID)",
        column![
            text(pass_status)
                .size(13)
                .color(if data.config.security.password_hash.is_some() {
                    success
                } else {
                    c(data.theme.warn_rgba())
                }),
            text_input("New password", &data.form.password_input)
                .secure(true)
                .padding(10)
                .on_input(ManagerAction::PasswordInputChanged),
            text_input("Confirm password", &data.form.password_confirm)
                .secure(true)
                .padding(10)
                .on_input(ManagerAction::PasswordConfirmChanged),
            action_btn("Save Password", accent, ManagerAction::SavePassword),
        ]
        .spacing(10)
        .into(),
        data.theme,
    );

    let guard_card = panel_card(
        "SYSTEM GUARDS & FALLBACKS",
        column![
            toggler(data.snapshot.status.keep_awake)
                .label("Keep Computer Awake (replaces PowerToys Awake)")
                .on_toggle(ManagerAction::ToggleKeepAwake),
            toggler(data.config.security.fallback_lock_on_kill)
                .label("Dual-Process Watchdog: trigger Windows Win+L if Veil is killed while locked")
                .on_toggle(ManagerAction::ToggleWatchdogFallback),
            toggler(data.config.security.fallback_lock_on_secure_desktop)
                .label("Secure Desktop Detection: escalate to Win+L if Ctrl+Alt+Del is pressed while locked")
                .on_toggle(ManagerAction::ToggleSecureDesktopFallback),
        ]
        .spacing(10)
        .into(),
        data.theme,
    );

    let hotkey_card = panel_card(
        "GLOBAL HOTKEYS (SAVED TO CONFIG.TOML)",
        column![
            row![
                text("Lock Screen:")
                    .width(Length::Fixed(150.0))
                    .size(13)
                    .color(muted),
                text_input("Ctrl+Alt+L", &data.form.lock_hotkey_input)
                    .padding(8)
                    .on_input(ManagerAction::LockHotkeyChanged),
            ]
            .spacing(10)
            .align_y(Alignment::Center),
            row![
                text("Toggle Floating HUD:")
                    .width(Length::Fixed(150.0))
                    .size(13)
                    .color(muted),
                text_input("Ctrl+Alt+H", &data.form.hud_hotkey_input)
                    .padding(8)
                    .on_input(ManagerAction::HudHotkeyChanged),
            ]
            .spacing(10)
            .align_y(Alignment::Center),
            row![
                text("Toggle Desktop Board:")
                    .width(Length::Fixed(150.0))
                    .size(13)
                    .color(muted),
                text_input("Ctrl+Alt+D", &data.form.desktop_hotkey_input)
                    .padding(8)
                    .on_input(ManagerAction::DesktopHotkeyChanged),
            ]
            .spacing(10)
            .align_y(Alignment::Center),
            row![
                action_btn("Save Hotkeys", accent, ManagerAction::SaveHotkeys),
                text("Restart Veil to re-register updated OS global hotkeys.")
                    .size(12)
                    .color(muted),
            ]
            .spacing(12)
            .align_y(Alignment::Center),
        ]
        .spacing(10)
        .into(),
        data.theme,
    );

    column![header, pass_card, guard_card, hotkey_card]
        .spacing(16)
        .width(Length::Fill)
        .into()
}

fn render_logs<'a>(data: &ManagerViewData<'a>) -> Element<'a, ManagerAction> {
    let txt = c(data.theme.text_primary_rgba());
    let muted = c(data.theme.text_muted_rgba());

    let header = row![
        text("Activity Log (std/logs)").size(24).color(txt),
        space().width(Length::Fill),
        action_btn(
            "Clear Logs",
            c(data.theme.warn_rgba()),
            ManagerAction::ClearLogs
        ),
    ]
    .align_y(Alignment::Center);

    let mut lines = Column::new().spacing(6).width(Length::Fill);
    if data.snapshot.logs.is_empty() {
        lines = lines.push(text("No log entries yet.").size(13).color(muted));
    } else {
        for entry in data.snapshot.logs.iter().rev() {
            let ts = entry
                .timestamp
                .with_timezone(&Local)
                .format("%H:%M:%S")
                .to_string();
            let col = match entry.level {
                LogLevel::Info => c(data.theme.text_secondary_rgba()),
                LogLevel::Success => c(data.theme.success_rgba()),
                LogLevel::Warn => c(data.theme.warn_rgba()),
                LogLevel::Error => c(data.theme.danger_rgba()),
            };
            lines = lines.push(
                row![
                    text(ts).size(12).color(muted),
                    text(format!("[{}]", entry.source)).size(12).color(col),
                    text(entry.message.as_str()).size(13).color(col),
                ]
                .spacing(10),
            );
        }
    }

    column![header, panel_card("LIVE STREAM", lines.into(), data.theme)]
        .spacing(16)
        .width(Length::Fill)
        .into()
}

fn stat_card<'a>(
    label: &'a str,
    value: impl Into<String>,
    sub: impl Into<String>,
    accent: Color,
    theme: &'a VeilTheme,
) -> Element<'a, ManagerAction> {
    let surface = c(theme.bg_surface_rgba());
    let border = c(theme.border_rgba());
    let txt = c(theme.text_primary_rgba());
    let muted = c(theme.text_muted_rgba());

    container(
        column![
            text(label).size(11).color(muted),
            text(value.into()).size(18).color(txt),
            text(sub.into()).size(11).color(accent),
        ]
        .spacing(4),
    )
    .padding(14)
    .width(Length::FillPortion(1))
    .style(move |_| container::Style {
        background: Some(surface.into()),
        border: Border {
            color: border,
            width: 1.0,
            radius: 12.0.into(),
        },
        ..Default::default()
    })
    .into()
}

fn panel_card<'a>(
    title: &'a str,
    content: Element<'a, ManagerAction>,
    theme: &'a VeilTheme,
) -> Element<'a, ManagerAction> {
    let surface = c(theme.bg_surface_rgba());
    let border = c(theme.border_rgba());
    let secondary = c(theme.text_secondary_rgba());

    container(
        column![
            text(title).size(12).color(secondary),
            space().height(10),
            content
        ]
        .width(Length::Fill),
    )
    .padding(18)
    .width(Length::Fill)
    .style(move |_| container::Style {
        background: Some(surface.into()),
        border: Border {
            color: border,
            width: 1.0,
            radius: 12.0.into(),
        },
        ..Default::default()
    })
    .into()
}

fn action_btn<'a>(
    label: impl Into<String>,
    color: Color,
    msg: ManagerAction,
) -> Element<'a, ManagerAction> {
    let bg = Color::from_rgba(color.r, color.g, color.b, 0.16);
    let border = Color::from_rgba(color.r, color.g, color.b, 0.55);
    button(text(label.into()).size(13).color(color))
        .padding(Padding::from([8, 14]))
        .style(move |_, _| button::Style {
            background: Some(bg.into()),
            text_color: color,
            border: Border {
                color: border,
                width: 1.0,
                radius: 8.0.into(),
            },
            ..Default::default()
        })
        .on_press(msg)
        .into()
}

fn choice_btn<'a>(
    label: impl Into<String>,
    selected: bool,
    accent: Color,
    theme: &'a VeilTheme,
    msg: ManagerAction,
) -> Element<'a, ManagerAction> {
    let txt = if selected {
        accent
    } else {
        c(theme.text_secondary_rgba())
    };
    let bg = if selected {
        Color::from_rgba(accent.r, accent.g, accent.b, 0.18)
    } else {
        c(theme.bg_elevated_rgba())
    };
    let border = if selected {
        accent
    } else {
        c(theme.border_rgba())
    };
    button(text(label.into()).size(12).color(txt))
        .padding(Padding::from([6, 12]))
        .style(move |_, _| button::Style {
            background: Some(bg.into()),
            text_color: txt,
            border: Border {
                color: border,
                width: 1.0,
                radius: 8.0.into(),
            },
            ..Default::default()
        })
        .on_press(msg)
        .into()
}

fn pill<'a>(label: impl Into<String>, color: Color) -> Element<'a, ManagerAction> {
    let bg = Color::from_rgba(color.r, color.g, color.b, 0.14);
    container(text(label.into()).size(11).color(color))
        .padding(Padding::from([4, 10]))
        .style(move |_| container::Style {
            background: Some(bg.into()),
            border: Border {
                color: Color::from_rgba(color.r, color.g, color.b, 0.45),
                width: 1.0,
                radius: 999.0.into(),
            },
            ..Default::default()
        })
        .into()
}
