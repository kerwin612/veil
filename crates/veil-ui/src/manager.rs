//! Interactive Veil Control Center (Main Window GUI) built on Veil's custom dark design system.

use crate::design::{
    ButtonTone, FONT_BOLD, FONT_MONO, FONT_MONO_SEMIBOLD, FONT_SEMIBOLD, Palette, badge, card,
    chip, hairline, hotkey_keycaps, lighten, permission_chip, setting_row, status_dot,
    styled_button, styled_input, styled_scrollable, styled_toggler, to_color, veil_logo,
    with_alpha,
};
use chrono::Local;
use iced::widget::{Column, Row, button, column, container, progress_bar, row, space, text};
use iced::{Alignment, Border, Color, Element, Length, Padding, Shadow, Vector};
use veil_core::{HudAnchor, VeilConfig, VeilTheme};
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

pub fn render_manager<'a>(data: ManagerViewData<'a>) -> Element<'a, ManagerAction> {
    let pal = Palette::from_theme(data.theme);
    let sidebar = render_sidebar(&data, pal);
    let main_body = match data.form.tab {
        ManagerTab::Overview => render_overview(&data, pal),
        ManagerTab::Surfaces => render_surfaces(&data, pal),
        ManagerTab::Plugins => render_plugins(&data, pal),
        ManagerTab::Security => render_security(&data, pal),
        ManagerTab::Logs => render_logs(&data, pal),
    };

    let mut content_col = Column::new()
        .spacing(16)
        .width(Length::Fill)
        .height(Length::Fill);

    if let Some((msg, is_err)) = &data.form.notice {
        let tone = if *is_err { pal.danger } else { pal.success };
        let bg = with_alpha(tone, 0.12);
        let border_col = with_alpha(tone, 0.45);
        content_col = content_col.push(
            container(
                row![
                    status_dot(tone, 7.0),
                    text(msg.as_str()).size(13).font(FONT_SEMIBOLD).color(tone),
                ]
                .spacing(10)
                .align_y(Alignment::Center),
            )
            .padding(Padding::from([10, 14]))
            .width(Length::Fill)
            .style(move |_| container::Style {
                background: Some(bg.into()),
                border: Border {
                    color: border_col,
                    width: 1.0,
                    radius: 10.0.into(),
                },
                ..Default::default()
            }),
        );
    }

    content_col = content_col.push(styled_scrollable(
        container(main_body).padding(Padding {
            top: 0.0,
            right: 10.0,
            bottom: 16.0,
            left: 0.0,
        }),
        pal,
    ));

    let shell = row![
        sidebar,
        container(content_col)
            .padding(Padding::from([26, 28]))
            .width(Length::Fill)
            .height(Length::Fill),
    ]
    .width(Length::Fill)
    .height(Length::Fill);

    container(shell)
        .width(Length::Fill)
        .height(Length::Fill)
        .style(move |_| container::Style {
            background: Some(pal.canvas.into()),
            ..Default::default()
        })
        .into()
}

fn render_sidebar<'a>(data: &ManagerViewData<'a>, pal: Palette) -> Element<'a, ManagerAction> {
    let brand = row![
        veil_logo(pal, 30.0),
        column![
            row![
                text("VEIL").size(16).font(FONT_BOLD).color(pal.text),
                chip(format!("v{}", data.snapshot.status.version), pal),
            ]
            .spacing(8)
            .align_y(Alignment::Center),
            text("Ghost Surface Runtime").size(11).color(pal.text_muted),
        ]
        .spacing(1),
    ]
    .spacing(12)
    .align_y(Alignment::Center);

    let active_plugins = data.snapshot.status.active_plugins;
    let log_count = data.snapshot.logs.len();

    let nav_items: [(ManagerTab, &str, Option<String>); 5] = [
        (ManagerTab::Overview, "Overview", None),
        (ManagerTab::Surfaces, "Surfaces & Layouts", None),
        (
            ManagerTab::Plugins,
            "Plugins",
            Some(active_plugins.to_string()),
        ),
        (ManagerTab::Security, "Security & Hotkeys", None),
        (
            ManagerTab::Logs,
            "Activity Log",
            (log_count > 0).then(|| log_count.to_string()),
        ),
    ];

    let mut nav = Column::new().spacing(4).width(Length::Fill);
    for (tab, label, count) in nav_items {
        let active = data.form.tab == tab;
        let indicator = container(space().width(3).height(16)).style(move |_| container::Style {
            background: Some(
                if active {
                    pal.accent
                } else {
                    Color::TRANSPARENT
                }
                .into(),
            ),
            border: Border {
                radius: 99.0.into(),
                ..Default::default()
            },
            ..Default::default()
        });

        let mut inner = row![
            indicator,
            text(label)
                .size(13)
                .font(if active {
                    FONT_SEMIBOLD
                } else {
                    iced::Font::DEFAULT
                })
                .color(if active { pal.text } else { pal.text_secondary }),
            space().width(Length::Fill),
        ]
        .spacing(10)
        .align_y(Alignment::Center)
        .width(Length::Fill);

        if let Some(cnt) = count {
            inner = inner.push(chip(cnt, pal));
        }

        nav = nav.push(
            button(inner)
                .width(Length::Fill)
                .padding(Padding::from([9, 10]))
                .style(move |_theme, status| {
                    let bg = if active {
                        with_alpha(pal.accent, 0.13)
                    } else if matches!(status, button::Status::Hovered) {
                        with_alpha(pal.elevated, 0.7)
                    } else {
                        Color::TRANSPARENT
                    };
                    let border_col = if active {
                        with_alpha(pal.accent, 0.28)
                    } else {
                        Color::TRANSPARENT
                    };
                    button::Style {
                        background: Some(bg.into()),
                        text_color: pal.text,
                        border: Border {
                            color: border_col,
                            width: 1.0,
                            radius: 9.0.into(),
                        },
                        ..Default::default()
                    }
                })
                .on_press(ManagerAction::SelectTab(tab)),
        );
    }

    let awake_on = data.snapshot.status.keep_awake;
    let footer_card = container(
        column![
            row![
                status_dot(
                    if awake_on {
                        pal.success
                    } else {
                        pal.text_muted
                    },
                    7.0
                ),
                text(if awake_on {
                    "Keep-Awake Active"
                } else {
                    "Keep-Awake Paused"
                })
                .size(12)
                .font(FONT_SEMIBOLD)
                .color(pal.text),
            ]
            .spacing(8)
            .align_y(Alignment::Center),
            text(format!(
                "{} monitor · theme: {}",
                data.snapshot.status.monitors, data.theme.name
            ))
            .size(11)
            .color(pal.text_muted),
            space().height(4),
            text("Closing hides to system tray")
                .size(11)
                .color(pal.text_muted),
        ]
        .spacing(4),
    )
    .padding(12)
    .width(Length::Fill)
    .style(move |_| container::Style {
        background: Some(with_alpha(pal.canvas, 0.65).into()),
        border: Border {
            color: pal.border_subtle,
            width: 1.0,
            radius: 10.0.into(),
        },
        ..Default::default()
    });

    let col = column![
        brand,
        space().height(18),
        hairline(pal),
        space().height(14),
        nav,
        space().height(Length::Fill),
        footer_card,
    ]
    .padding(18)
    .width(Length::Fixed(248.0))
    .height(Length::Fill);

    container(col)
        .height(Length::Fill)
        .style(move |_| container::Style {
            background: Some(pal.sidebar.into()),
            border: Border {
                color: pal.border_subtle,
                width: 1.0,
                radius: 0.0.into(),
            },
            ..Default::default()
        })
        .into()
}

fn render_overview<'a>(data: &ManagerViewData<'a>, pal: Palette) -> Element<'a, ManagerAction> {
    let status = &data.snapshot.status;
    let password_set = data.config.security.password_hash.is_some();

    let header = row![
        column![
            text("Overview").size(24).font(FONT_BOLD).color(pal.text),
            text("Manage live desktop surfaces, monitor AI agent telemetry, and preview lock layouts.")
                .size(13)
                .color(pal.text_muted),
        ]
        .spacing(4),
        space().width(Length::Fill),
        row![
            styled_button("Push Demo Data", ButtonTone::Secondary, pal, ManagerAction::PushDemoData),
            styled_button("Safe Preview Lock", ButtonTone::Primary, pal, ManagerAction::OpenLockPreview),
        ]
        .spacing(10),
    ]
    .align_y(Alignment::Center)
    .width(Length::Fill);

    // 3 Hero Surface Cards side-by-side
    let lock_card = surface_hero_card(
        "Lock Screen",
        if password_set {
            "Ghost Mode Ready"
        } else {
            "Set Password First"
        },
        if password_set { pal.success } else { pal.warn },
        &data.active_layouts.lock_primary,
        &data.config.general.lock_hotkey,
        if password_set {
            styled_button(
                "Engage Lock",
                ButtonTone::Tinted(pal.warn),
                pal,
                ManagerAction::EngageRealLock(LockMode::Ghost),
            )
        } else {
            styled_button(
                "Set Password →",
                ButtonTone::Tinted(pal.warn),
                pal,
                ManagerAction::SelectTab(ManagerTab::Security),
            )
        },
        pal,
    );

    let hud_card = surface_hero_card(
        "Floating HUD",
        if status.hud_enabled {
            "Visible on Desktop"
        } else {
            "Hidden"
        },
        if status.hud_enabled {
            pal.accent
        } else {
            pal.text_muted
        },
        &data.active_layouts.hud,
        &data.config.general.hud_hotkey,
        styled_button(
            if status.hud_enabled {
                "Hide HUD"
            } else {
                "Show HUD"
            },
            if status.hud_enabled {
                ButtonTone::Secondary
            } else {
                ButtonTone::Tinted(pal.accent)
            },
            pal,
            ManagerAction::ToggleHud(!status.hud_enabled),
        ),
        pal,
    );

    let desktop_card = surface_hero_card(
        "Desktop Board",
        if status.desktop_enabled {
            "Pinned to Bottom"
        } else {
            "Hidden"
        },
        if status.desktop_enabled {
            pal.info
        } else {
            pal.text_muted
        },
        &data.active_layouts.desktop,
        &data.config.general.desktop_hotkey,
        styled_button(
            if status.desktop_enabled {
                "Hide Board"
            } else {
                "Show Board"
            },
            if status.desktop_enabled {
                ButtonTone::Secondary
            } else {
                ButtonTone::Tinted(pal.info)
            },
            pal,
            ManagerAction::ToggleDesktop(!status.desktop_enabled),
        ),
        pal,
    );

    let surfaces_grid = row![lock_card, hud_card, desktop_card]
        .spacing(14)
        .width(Length::Fill);

    // Compact KPI telemetry strip
    let kpis = row![
        kpi_tile(
            "ACTIVE AGENTS",
            status.active_agents.to_string(),
            format!(
                "{} total · {} alerts",
                data.snapshot.agents.len(),
                status.attention_count
            ),
            pal.info,
            pal,
        ),
        kpi_tile(
            "LIVE WIDGETS",
            status.widget_count.to_string(),
            format!("{} custom channels", status.channel_namespaces),
            pal.success,
            pal,
        ),
        kpi_tile(
            "PLUGINS",
            status.active_plugins.to_string(),
            format!("{} layouts available", data.layouts.len()),
            pal.accent,
            pal,
        ),
    ]
    .spacing(14)
    .width(Length::Fill);

    // Live Agent Feed
    let mut agent_rows = Column::new().spacing(10).width(Length::Fill);
    if data.snapshot.agents.is_empty() {
        agent_rows = agent_rows.push(
            container(
                column![
                    text("No agents reporting yet")
                        .size(14)
                        .font(FONT_SEMIBOLD)
                        .color(pal.text_secondary),
                    text("Click `Push Demo Data` above or run `veil report` from any CLI/Agent.")
                        .size(12)
                        .color(pal.text_muted),
                ]
                .spacing(4)
                .align_x(Alignment::Center),
            )
            .padding(24)
            .width(Length::Fill)
            .center_x(Length::Fill),
        );
    } else {
        for a in data.snapshot.agents.iter().take(6) {
            let st_col = match a.status {
                AgentStatus::Running => pal.info,
                AgentStatus::WaitingAttention => pal.warn,
                AgentStatus::Done => pal.success,
                AgentStatus::Failed => pal.danger,
                _ => pal.text_muted,
            };

            let mut item_col = column![
                row![
                    status_dot(st_col, 7.0),
                    text(a.title.as_str())
                        .size(14)
                        .font(FONT_SEMIBOLD)
                        .color(pal.text),
                    badge(a.status.label(), st_col),
                    space().width(Length::Fill),
                    text(
                        a.progress
                            .map(|p| format!("{p:.0}%"))
                            .unwrap_or_else(|| "LIVE".into())
                    )
                    .size(12)
                    .font(FONT_MONO_SEMIBOLD)
                    .color(st_col),
                ]
                .spacing(10)
                .align_y(Alignment::Center),
            ]
            .spacing(6);

            if let Some(step) = &a.step {
                item_col = item_col.push(text(step.as_str()).size(12).color(pal.text_secondary));
            }
            if let Some(pct) = a.progress {
                let track = pal.input_bg;
                item_col =
                    item_col.push(progress_bar(0.0..=100.0, pct).girth(5).style(move |_| {
                        progress_bar::Style {
                            background: track.into(),
                            bar: st_col.into(),
                            border: Border {
                                radius: 99.0.into(),
                                ..Default::default()
                            },
                        }
                    }));
            }

            agent_rows =
                agent_rows.push(container(item_col).padding(12).width(Length::Fill).style(
                    move |_| container::Style {
                        background: Some(with_alpha(pal.elevated, 0.55).into()),
                        border: Border {
                            color: pal.border_subtle,
                            width: 1.0,
                            radius: 10.0.into(),
                        },
                        ..Default::default()
                    },
                ));
        }
    }

    let feed_card = card(
        column![
            row![
                text("LIVE AGENT TELEMETRY")
                    .size(11)
                    .font(FONT_SEMIBOLD)
                    .color(pal.text_muted),
                space().width(Length::Fill),
                chip("std/agents", pal),
            ]
            .align_y(Alignment::Center),
            space().height(12),
            agent_rows,
        ]
        .into(),
        pal,
        18.0,
    );

    column![header, surfaces_grid, kpis, feed_card]
        .spacing(18)
        .width(Length::Fill)
        .into()
}

fn surface_hero_card<'a>(
    title: &'a str,
    status_text: &'a str,
    status_color: Color,
    layout_id: &'a str,
    hotkey: &'a str,
    cta: Element<'a, ManagerAction>,
    pal: Palette,
) -> Element<'a, ManagerAction> {
    let body = column![
        row![
            status_dot(status_color, 8.0),
            text(title).size(15).font(FONT_BOLD).color(pal.text),
            space().width(Length::Fill),
            hotkey_keycaps(hotkey, pal),
        ]
        .spacing(8)
        .align_y(Alignment::Center),
        text(status_text).size(12).color(status_color),
        space().height(4),
        row![
            text("Layout:").size(11).color(pal.text_muted),
            chip(layout_id, pal),
        ]
        .spacing(6)
        .align_y(Alignment::Center),
        space().height(10),
        cta,
    ]
    .spacing(5)
    .width(Length::Fill);

    container(body)
        .padding(16)
        .width(Length::FillPortion(1))
        .style(move |_| container::Style {
            background: Some(pal.surface.into()),
            border: Border {
                color: pal.border_subtle,
                width: 1.0,
                radius: pal.radius.into(),
            },
            shadow: Shadow {
                color: with_alpha(Color::BLACK, 0.25),
                offset: Vector::new(0.0, 4.0),
                blur_radius: 12.0,
            },
            ..Default::default()
        })
        .into()
}

fn kpi_tile<'a>(
    label: &'a str,
    value: String,
    sub: String,
    accent: Color,
    pal: Palette,
) -> Element<'a, ManagerAction> {
    let bar = container(space().width(3).height(36)).style(move |_| container::Style {
        background: Some(accent.into()),
        border: Border {
            radius: 99.0.into(),
            ..Default::default()
        },
        ..Default::default()
    });

    container(
        row![
            bar,
            column![
                text(label)
                    .size(10)
                    .font(FONT_SEMIBOLD)
                    .color(pal.text_muted),
                text(value)
                    .size(22)
                    .font(FONT_MONO_SEMIBOLD)
                    .color(pal.text),
                text(sub).size(11).color(pal.text_secondary),
            ]
            .spacing(2),
        ]
        .spacing(12)
        .align_y(Alignment::Center),
    )
    .padding(14)
    .width(Length::FillPortion(1))
    .style(move |_| container::Style {
        background: Some(pal.surface.into()),
        border: Border {
            color: pal.border_subtle,
            width: 1.0,
            radius: 12.0.into(),
        },
        ..Default::default()
    })
    .into()
}

fn render_surfaces<'a>(data: &ManagerViewData<'a>, pal: Palette) -> Element<'a, ManagerAction> {
    let header = column![
        text("Surfaces, Layouts & Themes")
            .size(24)
            .font(FONT_BOLD)
            .color(pal.text),
        text("Configure floating HUD / desktop board behavior, visual themes, and explicit layout bindings.")
            .size(13)
            .color(pal.text_muted),
    ]
    .spacing(4);

    // Visual 2x2 Monitor Corner Picker for HUD
    let corner_grid = column![
        text("HUD SCREEN POSITION")
            .size(11)
            .font(FONT_SEMIBOLD)
            .color(pal.text_muted),
        space().height(6),
        container(
            column![
                row![
                    corner_cell(
                        "Top Left",
                        HudAnchor::TopLeft,
                        data.config.surfaces.hud_anchor,
                        pal
                    ),
                    space().width(Length::Fill),
                    corner_cell(
                        "Top Right",
                        HudAnchor::TopRight,
                        data.config.surfaces.hud_anchor,
                        pal
                    ),
                ]
                .width(Length::Fill),
                space().height(14),
                row![
                    corner_cell(
                        "Bottom Left",
                        HudAnchor::BottomLeft,
                        data.config.surfaces.hud_anchor,
                        pal
                    ),
                    space().width(Length::Fill),
                    corner_cell(
                        "Bottom Right",
                        HudAnchor::BottomRight,
                        data.config.surfaces.hud_anchor,
                        pal
                    ),
                ]
                .width(Length::Fill),
            ]
            .padding(10)
        )
        .width(Length::Fill)
        .style(move |_| container::Style {
            background: Some(pal.input_bg.into()),
            border: Border {
                color: pal.border_subtle,
                width: 1.0,
                radius: 10.0.into(),
            },
            ..Default::default()
        }),
    ];

    let surface_settings = card(
        column![
            text("UNLOCKED SURFACES")
                .size(11)
                .font(FONT_SEMIBOLD)
                .color(pal.text_muted),
            space().height(12),
            setting_row(
                "Floating Ghost HUD",
                "Always-on-top compact telemetry overlay while working at your desk.",
                styled_toggler(
                    data.snapshot.status.hud_enabled,
                    pal,
                    ManagerAction::ToggleHud
                ),
                pal,
            ),
            hairline(pal),
            setting_row(
                "HUD Click-Through",
                "Mouse clicks pass straight through the HUD to underlying windows.",
                styled_toggler(
                    data.config.surfaces.hud_click_through,
                    pal,
                    ManagerAction::ToggleHudClickThrough,
                ),
                pal,
            ),
            hairline(pal),
            setting_row(
                "Hide HUD from Screen Capture / Sharing",
                "Applies WDA_EXCLUDEFROMCAPTURE (turn OFF to see HUD in Remote Desktop / OBS).",
                styled_toggler(
                    data.config.surfaces.hud_capture_excluded,
                    pal,
                    ManagerAction::ToggleHudCaptureExcluded,
                ),
                pal,
            ),
            hairline(pal),
            corner_grid,
            hairline(pal),
            setting_row(
                "Desktop Ambient Board",
                "Bottom-most HWND_BOTTOM dashboard pinned cleanly behind application windows.",
                styled_toggler(
                    data.snapshot.status.desktop_enabled,
                    pal,
                    ManagerAction::ToggleDesktop,
                ),
                pal,
            ),
        ]
        .spacing(12)
        .into(),
        pal,
        18.0,
    );

    // Visual Theme Swatches
    let presets = [
        ("obsidian", "Obsidian", VeilTheme::obsidian()),
        ("aurora", "Aurora", VeilTheme::aurora()),
        ("amber", "Amber Terminal", VeilTheme::amber()),
    ];
    let mut swatch_row = Row::new().spacing(12).width(Length::Fill);
    for (id, label, preset_theme) in presets {
        let selected = data.theme.name.eq_ignore_ascii_case(id);
        let c1 = to_color(preset_theme.bg_primary_rgba());
        let c2 = to_color(preset_theme.bg_surface_rgba());
        let c3 = to_color(preset_theme.accent_rgba());

        let swatch_dots = row![color_swatch(c1), color_swatch(c2), color_swatch(c3)].spacing(6);
        let tile = button(
            column![
                row![
                    swatch_dots,
                    space().width(Length::Fill),
                    if selected {
                        badge("ACTIVE", pal.accent)
                    } else {
                        space().into()
                    }
                ]
                .align_y(Alignment::Center),
                space().height(8),
                text(label).size(14).font(FONT_SEMIBOLD).color(pal.text),
            ]
            .width(Length::Fill),
        )
        .width(Length::FillPortion(1))
        .padding(14)
        .style(move |_t, status| {
            let border_col = if selected {
                pal.accent
            } else if matches!(status, button::Status::Hovered) {
                pal.border
            } else {
                pal.border_subtle
            };
            let bg = if selected {
                with_alpha(pal.accent, 0.10)
            } else if matches!(status, button::Status::Hovered) {
                lighten(pal.elevated, 0.03)
            } else {
                pal.elevated
            };
            button::Style {
                background: Some(bg.into()),
                text_color: pal.text,
                border: Border {
                    color: border_col,
                    width: if selected { 1.5 } else { 1.0 },
                    radius: 10.0.into(),
                },
                ..Default::default()
            }
        })
        .on_press(ManagerAction::SetTheme(id.into()));

        swatch_row = swatch_row.push(tile);
    }

    let theme_card = card(
        column![
            text("THEME PRESETS · INSTANT HOT-RELOAD")
                .size(11)
                .font(FONT_SEMIBOLD)
                .color(pal.text_muted),
            space().height(12),
            swatch_row,
        ]
        .into(),
        pal,
        18.0,
    );

    let lock_picker = render_layout_picker(
        "LOCK SURFACE LAYOUT (PRIMARY MONITOR)",
        SurfaceKind::Lock,
        MonitorRole::Primary,
        &data.active_layouts.lock_primary,
        data.layouts,
        pal,
    );
    let hud_picker = render_layout_picker(
        "FLOATING HUD LAYOUT",
        SurfaceKind::Hud,
        MonitorRole::Primary,
        &data.active_layouts.hud,
        data.layouts,
        pal,
    );
    let desktop_picker = render_layout_picker(
        "DESKTOP BOARD LAYOUT",
        SurfaceKind::Desktop,
        MonitorRole::Primary,
        &data.active_layouts.desktop,
        data.layouts,
        pal,
    );

    column![
        header,
        surface_settings,
        theme_card,
        lock_picker,
        hud_picker,
        desktop_picker
    ]
    .spacing(16)
    .width(Length::Fill)
    .into()
}

fn corner_cell<'a>(
    label: &'a str,
    anchor: HudAnchor,
    current: HudAnchor,
    pal: Palette,
) -> Element<'a, ManagerAction> {
    let selected = anchor == current;
    button(
        text(label)
            .size(12)
            .font(if selected {
                FONT_SEMIBOLD
            } else {
                iced::Font::DEFAULT
            })
            .color(if selected {
                pal.accent
            } else {
                pal.text_secondary
            }),
    )
    .padding(Padding::from([6, 12]))
    .style(move |_t, status| {
        let bg = if selected {
            with_alpha(pal.accent, 0.18)
        } else if matches!(status, button::Status::Hovered) {
            pal.elevated
        } else {
            with_alpha(pal.surface, 0.9)
        };
        button::Style {
            background: Some(bg.into()),
            text_color: pal.text,
            border: Border {
                color: if selected {
                    pal.accent
                } else {
                    pal.border_subtle
                },
                width: 1.0,
                radius: 7.0.into(),
            },
            ..Default::default()
        }
    })
    .on_press(ManagerAction::SetHudAnchor(anchor))
    .into()
}

fn color_swatch<'a>(col: Color) -> Element<'a, ManagerAction> {
    container(space().width(16).height(16))
        .style(move |_| container::Style {
            background: Some(col.into()),
            border: Border {
                color: with_alpha(Color::WHITE, 0.22),
                width: 1.0,
                radius: 999.0.into(),
            },
            ..Default::default()
        })
        .into()
}

fn render_layout_picker<'a>(
    title: &'a str,
    surface: SurfaceKind,
    role: MonitorRole,
    active_id: &'a str,
    layouts: &'a [LayoutSummaryDto],
    pal: Palette,
) -> Element<'a, ManagerAction> {
    let mut list = Column::new().spacing(8).width(Length::Fill);
    let matching: Vec<&LayoutSummaryDto> =
        layouts.iter().filter(|l| l.surface == surface).collect();

    for l in matching {
        let is_active = l.id == active_id;
        let item_btn = button(
            row![
                status_dot(if is_active { pal.accent } else { pal.border }, 8.0),
                column![
                    text(l.name.as_str())
                        .size(14)
                        .font(FONT_SEMIBOLD)
                        .color(pal.text),
                    row![
                        chip(l.id.as_str(), pal),
                        text(format!("by {}", l.provider))
                            .size(11)
                            .color(pal.text_muted),
                    ]
                    .spacing(8)
                    .align_y(Alignment::Center),
                ]
                .spacing(4),
                space().width(Length::Fill),
                if is_active {
                    badge("ACTIVE", pal.accent)
                } else {
                    text("Select").size(12).color(pal.text_muted).into()
                },
            ]
            .spacing(12)
            .align_y(Alignment::Center)
            .width(Length::Fill),
        )
        .width(Length::Fill)
        .padding(12)
        .style(move |_t, status| {
            let bg = if is_active {
                with_alpha(pal.accent, 0.11)
            } else if matches!(status, button::Status::Hovered) {
                lighten(pal.elevated, 0.03)
            } else {
                with_alpha(pal.elevated, 0.5)
            };
            button::Style {
                background: Some(bg.into()),
                text_color: pal.text,
                border: Border {
                    color: if is_active {
                        with_alpha(pal.accent, 0.65)
                    } else {
                        pal.border_subtle
                    },
                    width: 1.0,
                    radius: 10.0.into(),
                },
                ..Default::default()
            }
        })
        .on_press(ManagerAction::UseLayout {
            surface,
            role,
            layout_id: l.id.clone(),
        });

        list = list.push(item_btn);
    }

    card(
        column![
            text(title)
                .size(11)
                .font(FONT_SEMIBOLD)
                .color(pal.text_muted),
            space().height(10),
            list,
        ]
        .into(),
        pal,
        18.0,
    )
}

fn render_plugins<'a>(data: &ManagerViewData<'a>, pal: Palette) -> Element<'a, ManagerAction> {
    let header = column![
        text("Microkernel Plugins")
            .size(24)
            .font(FONT_BOLD)
            .color(pal.text),
        text("Out-of-process and declarative extensions running with explicit least-privilege permissions.")
            .size(13)
            .color(pal.text_muted),
    ]
    .spacing(4);

    let mut list = Column::new().spacing(14).width(Length::Fill);
    if data.plugins.is_empty() {
        list = list.push(card(
            text("No plugins discovered in your Veil plugins directory.")
                .size(13)
                .color(pal.text_muted)
                .into(),
            pal,
            18.0,
        ));
    } else {
        for p in data.plugins {
            let (st_label, st_col) = match p.state {
                PluginState::Running => ("RUNNING", pal.success),
                PluginState::StaticLoaded => ("LOADED", pal.accent),
                PluginState::Disabled => ("DISABLED", pal.text_muted),
                PluginState::Stopped => ("STOPPED", pal.warn),
                PluginState::Crashed => ("CRASHED", pal.danger),
            };

            let mut perm_row = Row::new().spacing(6).align_y(Alignment::Center);
            for &perm in &p.permissions {
                perm_row = perm_row.push(permission_chip(perm, pal));
            }
            for layout_id in &p.provided_layouts {
                perm_row = perm_row.push(chip(layout_id.as_str(), pal));
            }

            let mut actions = Row::new().spacing(8);
            if p.state == PluginState::Disabled {
                actions = actions.push(styled_button(
                    "Enable",
                    ButtonTone::Tinted(pal.success),
                    pal,
                    ManagerAction::PluginAction {
                        id: p.id.clone(),
                        action: PluginActionKind::Enable,
                    },
                ));
            } else {
                actions = actions.push(styled_button(
                    "Restart",
                    ButtonTone::Secondary,
                    pal,
                    ManagerAction::PluginAction {
                        id: p.id.clone(),
                        action: PluginActionKind::Restart,
                    },
                ));
                actions = actions.push(styled_button(
                    "Disable",
                    ButtonTone::Tinted(pal.warn),
                    pal,
                    ManagerAction::PluginAction {
                        id: p.id.clone(),
                        action: PluginActionKind::Disable,
                    },
                ));
            }

            let mut body = column![
                row![
                    status_dot(st_col, 8.0),
                    text(p.name.as_str())
                        .size(16)
                        .font(FONT_BOLD)
                        .color(pal.text),
                    chip(format!("v{}", p.version), pal),
                    badge(st_label, st_col),
                    space().width(Length::Fill),
                    actions,
                ]
                .spacing(10)
                .align_y(Alignment::Center),
                text(p.description.as_str())
                    .size(13)
                    .color(pal.text_secondary),
                space().height(4),
                perm_row,
            ]
            .spacing(6);

            if let Some(err) = &p.last_error {
                body = body.push(
                    text(format!("Last error: {err}"))
                        .size(12)
                        .color(pal.danger),
                );
            }

            list = list.push(card(body.into(), pal, 18.0));
        }
    }

    column![header, list].spacing(18).width(Length::Fill).into()
}

fn render_security<'a>(data: &ManagerViewData<'a>, pal: Palette) -> Element<'a, ManagerAction> {
    let header = column![
        text("Security, Password & Hotkeys")
            .size(24)
            .font(FONT_BOLD)
            .color(pal.text),
        text(format!("Persisted in {}", data.config_path))
            .size(12)
            .font(FONT_MONO)
            .color(pal.text_muted),
    ]
    .spacing(4);

    let pass_set = data.config.security.password_hash.is_some();
    let pass_card = card(
        column![
            row![
                text("UNLOCK PASSWORD · ARGON2ID")
                    .size(11)
                    .font(FONT_SEMIBOLD)
                    .color(pal.text_muted),
                space().width(Length::Fill),
                badge(
                    if pass_set { "CONFIGURED" } else { "NOT SET" },
                    if pass_set { pal.success } else { pal.warn }
                ),
            ]
            .align_y(Alignment::Center),
            space().height(6),
            row![
                styled_input(
                    "Enter new lock password",
                    &data.form.password_input,
                    pal,
                    true,
                    ManagerAction::PasswordInputChanged,
                ),
                styled_input(
                    "Confirm password",
                    &data.form.password_confirm,
                    pal,
                    true,
                    ManagerAction::PasswordConfirmChanged,
                ),
            ]
            .spacing(12)
            .width(Length::Fill),
            row![
                styled_button(
                    "Save Password",
                    ButtonTone::Primary,
                    pal,
                    ManagerAction::SavePassword
                ),
                text("Stored locally as an Argon2id salted hash. Plugins can never read it.")
                    .size(12)
                    .color(pal.text_muted),
            ]
            .spacing(12)
            .align_y(Alignment::Center),
        ]
        .spacing(12)
        .into(),
        pal,
        18.0,
    );

    let guards_card = card(
        column![
            text("SYSTEM GUARDS & ANTI-TAMPER FALLBACKS")
                .size(11)
                .font(FONT_SEMIBOLD)
                .color(pal.text_muted),
            space().height(10),
            setting_row(
                "Keep Workstation Awake",
                "Prevents Windows sleep & idle lock so background and CUA agents run uninterrupted.",
                styled_toggler(
                    data.snapshot.status.keep_awake,
                    pal,
                    ManagerAction::ToggleKeepAwake,
                ),
                pal,
            ),
            hairline(pal),
            setting_row(
                "Dual-Process Watchdog Fallback",
                "Triggers Windows Win+L in <1ms if Veil crashes or is killed via Task Manager while locked.",
                styled_toggler(
                    data.config.security.fallback_lock_on_kill,
                    pal,
                    ManagerAction::ToggleWatchdogFallback,
                ),
                pal,
            ),
            hairline(pal),
            setting_row(
                "Ctrl+Alt+Del Secure Desktop Escalation",
                "Immediately escalates to OS Win+L if someone opens the Secure Desktop while locked.",
                styled_toggler(
                    data.config.security.fallback_lock_on_secure_desktop,
                    pal,
                    ManagerAction::ToggleSecureDesktopFallback,
                ),
                pal,
            ),
        ]
        .spacing(12)
        .into(),
        pal,
        18.0,
    );

    let hotkeys_card = card(
        column![
            text("GLOBAL SHORTCUTS")
                .size(11)
                .font(FONT_SEMIBOLD)
                .color(pal.text_muted),
            space().height(10),
            hotkey_row(
                "Engage Lock Screen",
                &data.form.lock_hotkey_input,
                "Ctrl+Shift+L",
                pal,
                ManagerAction::LockHotkeyChanged,
            ),
            hotkey_row(
                "Toggle Floating HUD",
                &data.form.hud_hotkey_input,
                "Ctrl+Alt+H",
                pal,
                ManagerAction::HudHotkeyChanged,
            ),
            hotkey_row(
                "Toggle Desktop Board",
                &data.form.desktop_hotkey_input,
                "Ctrl+Alt+D",
                pal,
                ManagerAction::DesktopHotkeyChanged,
            ),
            space().height(4),
            row![
                styled_button(
                    "Save Shortcuts",
                    ButtonTone::Primary,
                    pal,
                    ManagerAction::SaveHotkeys
                ),
                text("Restart Veil from tray to apply updated OS global shortcuts.")
                    .size(12)
                    .color(pal.text_muted),
            ]
            .spacing(12)
            .align_y(Alignment::Center),
        ]
        .spacing(10)
        .into(),
        pal,
        18.0,
    );

    column![header, pass_card, guards_card, hotkeys_card]
        .spacing(16)
        .width(Length::Fill)
        .into()
}

fn hotkey_row<'a>(
    label: &'a str,
    value: &'a str,
    placeholder: &'a str,
    pal: Palette,
    on_input: fn(String) -> ManagerAction,
) -> Element<'a, ManagerAction> {
    row![
        text(label)
            .size(13)
            .font(FONT_SEMIBOLD)
            .color(pal.text)
            .width(Length::Fixed(165.0)),
        container(styled_input(placeholder, value, pal, false, on_input))
            .width(Length::Fixed(185.0)),
        space().width(10),
        hotkey_keycaps(value, pal),
    ]
    .align_y(Alignment::Center)
    .width(Length::Fill)
    .into()
}

fn render_logs<'a>(data: &ManagerViewData<'a>, pal: Palette) -> Element<'a, ManagerAction> {
    let header = row![
        column![
            text("Activity Log")
                .size(24)
                .font(FONT_BOLD)
                .color(pal.text),
            text("Real-time telemetry and lifecycle events streamed on std/logs.")
                .size(13)
                .color(pal.text_muted),
        ]
        .spacing(4),
        space().width(Length::Fill),
        styled_button(
            "Clear Logs",
            ButtonTone::Danger,
            pal,
            ManagerAction::ClearLogs
        ),
    ]
    .align_y(Alignment::Center);

    let mut lines = Column::new().spacing(8).width(Length::Fill);
    if data.snapshot.logs.is_empty() {
        lines = lines.push(
            text("No log entries recorded yet.")
                .size(13)
                .color(pal.text_muted),
        );
    } else {
        for entry in data.snapshot.logs.iter().rev() {
            let ts = entry
                .timestamp
                .with_timezone(&Local)
                .format("%H:%M:%S")
                .to_string();
            let col = match entry.level {
                LogLevel::Info => pal.text_secondary,
                LogLevel::Success => pal.success,
                LogLevel::Warn => pal.warn,
                LogLevel::Error => pal.danger,
            };
            lines = lines.push(
                row![
                    status_dot(col, 6.0),
                    text(ts).size(12).font(FONT_MONO).color(pal.text_muted),
                    chip(entry.source.as_str(), pal),
                    text(entry.message.as_str()).size(13).color(col),
                ]
                .spacing(10)
                .align_y(Alignment::Center),
            );
        }
    }

    column![header, card(lines.into(), pal, 18.0)]
        .spacing(16)
        .width(Length::Fill)
        .into()
}
