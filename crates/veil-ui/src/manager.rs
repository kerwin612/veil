//! Interactive Veil Control Center (Main Window GUI) with cleanly separated
//! Surface sub-tabs (`Lock Screen` | `Floating HUD` | `Desktop Board`), dedicated
//! `Appearance` theme gallery, Plugin manager, Startup/Security, and live hotkey conflict indicators.

use crate::design::{
    ButtonTone, FONT_BOLD, FONT_MONO, FONT_MONO_SEMIBOLD, FONT_SEMIBOLD, Palette, badge, card,
    chip, close_icon, hairline, hotkey_keycaps, lighten, permission_chip, setting_row, status_dot,
    styled_button, styled_input, styled_scrollable, styled_slider, styled_toggler, to_color,
    veil_logo, with_alpha,
};
use chrono::Local;
use iced::widget::{
    Column, Row, button, column, container, mouse_area, progress_bar, row, space, stack, text,
};
use iced::{Alignment, Border, Color, Element, Length, Padding, Shadow, Vector};
use std::collections::HashMap;
use veil_core::{
    BUILTIN_DESKTOP_DEFAULT, BUILTIN_HUD_DEFAULT, BUILTIN_LOCK_DEFAULT, ScreenCareMode,
    SurfaceModuleConfig, VeilConfig, VeilTheme,
};
use veil_platform::MonitorRect;
use veil_protocol::{
    ActiveLayoutsDto, AgentStatus, DashboardSnapshot, HotkeyStatusDto, LayoutSummaryDto, LockMode,
    LogLevel, ModuleSummaryDto, MonitorRole, OverlaySummaryDto, PluginActionKind,
    PluginControlDecl, PluginFieldKind, PluginState, PluginStatusDto, SurfaceKind,
};

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum ManagerTab {
    #[default]
    Overview,
    Surfaces,
    Appearance,
    Plugins,
    Security,
    Logs,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum SurfaceSubTab {
    #[default]
    Lock,
    Hud,
    Desktop,
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub enum LockMonitorTarget {
    #[default]
    Primary,
    SecondaryDefault,
    Monitor(String),
}

#[derive(Debug, Clone)]
pub enum ManagerAction {
    SelectTab(ManagerTab),
    SelectSurfaceSubTab(SurfaceSubTab),
    ToggleHud(bool),
    ToggleDesktop(bool),
    ToggleSurfaceEdit(SurfaceKind),
    ResetSurfaceBounds(SurfaceKind),
    SetHudOpacity(f32),
    SetDesktopOpacity(f32),
    SetLockOpacity(f32),
    ToggleHudCaptureExcluded(bool),
    ToggleHudClickThrough(bool),
    ToggleDesktopCaptureExcluded(bool),
    HeadlineChanged(String),
    IdleMinsChanged(String),
    SetIdleAutoLockMins(u64),
    SaveLockBehavior,
    SetScreenCareMode(ScreenCareMode),
    BlackoutMinsChanged(String),
    PulseIntervalMinsChanged(String),
    PulseDurationSecsChanged(String),
    SaveScreenCare,
    ToggleWakeOnAttention(bool),
    ToggleWakeOnOwnerNotice(bool),
    ToggleLockOverlay(String),
    ToggleOledPixelShift(bool),
    ToggleAllowOsDisplaySleep(bool),
    SetTheme(String),
    ToggleShowSeconds(bool),
    UseLayout {
        surface: SurfaceKind,
        role: MonitorRole,
        layout_id: String,
    },
    ToggleSurfaceModule {
        surface: SurfaceKind,
        id: String,
        enabled: bool,
    },
    MoveSurfaceModule {
        surface: SurfaceKind,
        id: String,
        delta: i32,
    },
    ResetSurfaceModules(SurfaceKind),
    PluginAction {
        id: String,
        action: PluginActionKind,
    },
    OpenPluginControls(String),
    ClosePluginControls,
    PluginControlFieldChanged {
        control_key: String,
        field: String,
        value: String,
    },
    PluginControlSubmit {
        plugin_id: String,
        control_id: String,
    },
    PluginControlClearEntry {
        namespace: String,
        entry_key: String,
    },
    PluginControlClearNamespace {
        namespace: String,
    },
    OpenPluginsDir,
    ToggleLaunchAtStartup(bool),
    ToggleOpenManagerOnStart(bool),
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
    SelectLockMonitorTarget(LockMonitorTarget),
    SetLockMonitorLayout {
        target: LockMonitorTarget,
        layout_id: String,
    },
    ToggleLockMonitorModule {
        target: LockMonitorTarget,
        id: String,
        enabled: bool,
    },
    MoveLockMonitorModule {
        target: LockMonitorTarget,
        id: String,
        delta: i32,
    },
    ResetLockMonitorModules(LockMonitorTarget),
    OpenMonitorLockPreview(LockMonitorTarget),
    OpenLockPreview,
    OpenSecondaryLockPreview,
    OpenAllLockPreviews,
    CaptureSurface(SurfaceKind),
    ToggleShareCardStyle(bool),
    ToggleShareWatermark(bool),
    ToggleShareOptions,
    OpenScreenshotsDir,
    EngageRealLock(LockMode),
    PushDemoData,
    ClearDemoData,
    ClearCompletedAgents,
    ClearLogs,
    DismissNotice,
    Noop,
}

pub struct ManagerFormState {
    pub tab: ManagerTab,
    pub surface_sub: SurfaceSubTab,
    pub lock_monitor_target: LockMonitorTarget,
    pub password_input: String,
    pub password_confirm: String,
    pub lock_hotkey_input: String,
    pub hud_hotkey_input: String,
    pub desktop_hotkey_input: String,
    pub headline_input: String,
    pub idle_mins_input: String,
    pub blackout_mins_input: String,
    pub pulse_interval_mins_input: String,
    pub pulse_duration_secs_input: String,
    pub share_card_style: bool,
    pub share_watermark: bool,
    pub share_options_open: bool,
    pub expanded_plugin_controls: Option<String>,
    pub plugin_control_inputs: HashMap<(String, String), String>,
    pub notice: Option<(String, bool)>,
}

impl ManagerFormState {
    pub fn from_config(cfg: &VeilConfig) -> Self {
        Self {
            tab: ManagerTab::Overview,
            surface_sub: SurfaceSubTab::Lock,
            lock_monitor_target: LockMonitorTarget::Primary,
            password_input: String::new(),
            password_confirm: String::new(),
            lock_hotkey_input: cfg.general.lock_hotkey.clone(),
            hud_hotkey_input: cfg.general.hud_hotkey.clone(),
            desktop_hotkey_input: cfg.general.desktop_hotkey.clone(),
            headline_input: cfg.general.headline.clone(),
            idle_mins_input: (cfg.general.idle_auto_lock_secs / 60).to_string(),
            blackout_mins_input: cfg.display.blackout_after_mins.to_string(),
            pulse_interval_mins_input: cfg.display.pulse_interval_mins.to_string(),
            pulse_duration_secs_input: cfg.display.pulse_duration_secs.to_string(),
            share_card_style: true,
            share_watermark: true,
            share_options_open: false,
            expanded_plugin_controls: None,
            plugin_control_inputs: HashMap::new(),
            notice: None,
        }
    }

    /// Re-synchronize all config-backed form fields from the latest effective `VeilConfig`
    /// (called on `reload_config` and when reopening Control Center) without resetting
    /// the active tab, monitor selection, or toast state.
    pub fn sync_from_config(&mut self, cfg: &VeilConfig) {
        self.lock_hotkey_input = cfg.general.lock_hotkey.clone();
        self.hud_hotkey_input = cfg.general.hud_hotkey.clone();
        self.desktop_hotkey_input = cfg.general.desktop_hotkey.clone();
        self.headline_input = cfg.general.headline.clone();
        self.idle_mins_input = (cfg.general.idle_auto_lock_secs / 60).to_string();
        self.blackout_mins_input = cfg.display.blackout_after_mins.to_string();
        self.pulse_interval_mins_input = cfg.display.pulse_interval_mins.to_string();
        self.pulse_duration_secs_input = cfg.display.pulse_duration_secs.to_string();
    }
}

pub struct ManagerViewData<'a> {
    pub form: &'a ManagerFormState,
    pub config: &'a VeilConfig,
    pub theme: &'a VeilTheme,
    pub snapshot: &'a DashboardSnapshot,
    pub monitors: &'a [MonitorRect],
    pub layouts: &'a [LayoutSummaryDto],
    pub active_layouts: &'a ActiveLayoutsDto,
    pub modules: &'a [ModuleSummaryDto],
    pub overlays: &'a [OverlaySummaryDto],
    pub selected_lock_layout: &'a str,
    pub selected_lock_modules: &'a [SurfaceModuleConfig],
    pub selected_lock_has_override: bool,
    pub hud_modules: &'a [SurfaceModuleConfig],
    pub desktop_modules: &'a [SurfaceModuleConfig],
    pub plugins: &'a [PluginStatusDto],
    pub hotkey_status: &'a HotkeyStatusDto,
    pub hud_editing: bool,
    pub desktop_editing: bool,
    pub has_demo_data: bool,
    pub config_path: &'a str,
}

pub fn render_manager<'a>(data: ManagerViewData<'a>) -> Element<'a, ManagerAction> {
    let pal = Palette::from_theme(data.theme);
    let sidebar = render_sidebar(&data, pal);
    let main_body = match data.form.tab {
        ManagerTab::Overview => render_overview(&data, pal),
        ManagerTab::Surfaces => render_surfaces(&data, pal),
        ManagerTab::Appearance => render_appearance(&data, pal),
        ManagerTab::Plugins => render_plugins(&data, pal),
        ManagerTab::Security => render_security(&data, pal),
        ManagerTab::Logs => render_logs(&data, pal),
    };

    let scroll_pane = styled_scrollable(
        container(main_body).padding(Padding {
            top: 0.0,
            right: 10.0,
            bottom: 24.0,
            left: 0.0,
        }),
        pal,
    );

    // IMPORTANT: Keep a stable 3-slot `stack![scroll_pane, modal_layer, toast_layer]` on EVERY
    // frame so Iced's widget tree diff NEVER recreates `scroll_pane` (which would snap scroll back to top).
    let modal_layer: Element<'a, ManagerAction> = if let Some(plugin_id) =
        data.form.expanded_plugin_controls.as_deref()
        && let Some(plugin) = data.plugins.iter().find(|p| {
            p.id == plugin_id && p.state != PluginState::Disabled && !p.controls.is_empty()
        }) {
        render_plugin_controls_modal(plugin, &data, pal)
    } else {
        space().width(0).height(0).into()
    };

    let toast_layer: Element<'a, ManagerAction> = if let Some((msg, is_err)) = &data.form.notice {
        let tone = if *is_err { pal.danger } else { pal.success };
        let bg = lighten(pal.elevated, 0.02);
        let border_col = with_alpha(tone, 0.55);
        let toast = container(
            row![
                status_dot(tone, 7.0),
                text(msg.as_str())
                    .size(12.5)
                    .font(FONT_SEMIBOLD)
                    .color(pal.text)
                    .width(Length::Fill),
                button(
                    container(close_icon(pal.text_secondary, 13.0))
                        .width(Length::Fill)
                        .height(Length::Fill)
                        .center_x(Length::Fill)
                        .center_y(Length::Fill),
                )
                .width(Length::Fixed(24.0))
                .height(Length::Fixed(24.0))
                .padding(0)
                .style(move |_, status| button::Style {
                    background: Some(
                        if matches!(status, button::Status::Hovered) {
                            with_alpha(tone, 0.18)
                        } else {
                            Color::TRANSPARENT
                        }
                        .into(),
                    ),
                    text_color: pal.text,
                    border: Border {
                        radius: 6.0.into(),
                        ..Default::default()
                    },
                    ..Default::default()
                })
                .on_press(ManagerAction::DismissNotice),
            ]
            .spacing(10)
            .align_y(Alignment::Center)
            .width(Length::Fill),
        )
        .padding(Padding::from([10, 14]))
        .max_width(440.0)
        .style(move |_| container::Style {
            background: Some(bg.into()),
            border: Border {
                color: border_col,
                width: 1.0,
                radius: 11.0.into(),
            },
            shadow: Shadow {
                color: Color::from_rgba(0.0, 0.0, 0.0, 0.45),
                offset: Vector::new(0.0, 8.0),
                blur_radius: 22.0,
            },
            ..Default::default()
        });

        container(toast)
            .width(Length::Fill)
            .height(Length::Fill)
            .align_x(iced::alignment::Horizontal::Right)
            .align_y(iced::alignment::Vertical::Bottom)
            .padding(Padding {
                top: 0.0,
                right: 28.0,
                bottom: 22.0,
                left: 28.0,
            })
            .into()
    } else {
        space().width(0).height(0).into()
    };

    let main_pane = stack![
        container(scroll_pane)
            .padding(Padding::from([26, 28]))
            .width(Length::Fill)
            .height(Length::Fill),
        modal_layer,
        toast_layer,
    ]
    .width(Length::Fill)
    .height(Length::Fill);

    let shell = row![sidebar, main_pane]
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

    let nav_items: [(ManagerTab, &str, Option<String>); 6] = [
        (ManagerTab::Overview, "Overview", None),
        (ManagerTab::Surfaces, "Surfaces", None),
        (ManagerTab::Appearance, "Appearance", None),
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
    let keep_awake_btn = button(
        row![
            status_dot(
                if awake_on {
                    pal.success
                } else {
                    pal.text_muted
                },
                7.0
            ),
            text("Keep-Awake")
                .size(12)
                .font(FONT_SEMIBOLD)
                .color(pal.text)
                .wrapping(text::Wrapping::None),
            space().width(Length::Fill),
            badge(
                if awake_on { "ON" } else { "OFF" },
                if awake_on {
                    pal.success
                } else {
                    pal.text_muted
                },
            ),
        ]
        .spacing(8)
        .align_y(Alignment::Center)
        .width(Length::Fill),
    )
    .width(Length::Fill)
    .padding(Padding::from([9, 10]))
    .style(move |_theme, status| {
        let bg = if matches!(status, button::Status::Hovered) {
            with_alpha(pal.elevated, 0.9)
        } else {
            with_alpha(pal.elevated, 0.45)
        };
        let border_col = if matches!(status, button::Status::Hovered) {
            pal.border
        } else {
            pal.border_subtle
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
    .on_press(ManagerAction::ToggleKeepAwake(!awake_on));

    let footer = column![hairline(pal), keep_awake_btn]
        .spacing(10)
        .width(Length::Fill);

    let col = column![
        brand,
        space().height(18),
        hairline(pal),
        space().height(14),
        nav,
        space().height(Length::Fill),
        footer,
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

    let demo_btn = if data.has_demo_data {
        styled_button(
            "Clear Demo Data",
            ButtonTone::Tinted(pal.warn),
            pal,
            ManagerAction::ClearDemoData,
        )
    } else {
        styled_button(
            "Push Demo Data",
            ButtonTone::Secondary,
            pal,
            ManagerAction::PushDemoData,
        )
    };

    let header = row![
        column![
            text("Overview").size(24).font(FONT_BOLD).color(pal.text),
            text(
                "Control desktop surfaces, monitor AI agents & hardware, and preview lock layouts."
            )
            .size(13)
            .color(pal.text_muted),
        ]
        .spacing(4)
        .width(Length::Fill),
        row![
            demo_btn,
            styled_button(
                "Safe Preview Lock",
                ButtonTone::Primary,
                pal,
                ManagerAction::OpenLockPreview
            ),
        ]
        .spacing(10),
    ]
    .spacing(16)
    .align_y(Alignment::Center)
    .width(Length::Fill);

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
        if data.hud_editing {
            "Editing · Drag / Resize"
        } else if status.hud_enabled {
            "Pinned · Always on Top"
        } else {
            "Hidden"
        },
        if data.hud_editing {
            pal.warn
        } else if status.hud_enabled {
            pal.accent
        } else {
            pal.text_muted
        },
        &data.active_layouts.hud,
        &data.config.general.hud_hotkey,
        row![
            styled_button(
                if status.hud_enabled { "Hide" } else { "Show" },
                if status.hud_enabled {
                    ButtonTone::Secondary
                } else {
                    ButtonTone::Tinted(pal.accent)
                },
                pal,
                ManagerAction::ToggleHud(!status.hud_enabled),
            ),
            styled_button(
                if data.hud_editing { "Pin" } else { "Move/Size" },
                if data.hud_editing {
                    ButtonTone::Primary
                } else {
                    ButtonTone::Ghost
                },
                pal,
                ManagerAction::ToggleSurfaceEdit(SurfaceKind::Hud),
            ),
        ]
        .spacing(8)
        .into(),
        pal,
    );

    let desktop_card = surface_hero_card(
        "Desktop Board",
        if data.desktop_editing {
            "Editing · Drag / Resize"
        } else if status.desktop_enabled {
            "Pinned · Behind Windows"
        } else {
            "Hidden"
        },
        if data.desktop_editing {
            pal.warn
        } else if status.desktop_enabled {
            pal.info
        } else {
            pal.text_muted
        },
        &data.active_layouts.desktop,
        &data.config.general.desktop_hotkey,
        row![
            styled_button(
                if status.desktop_enabled {
                    "Hide"
                } else {
                    "Show"
                },
                if status.desktop_enabled {
                    ButtonTone::Secondary
                } else {
                    ButtonTone::Tinted(pal.info)
                },
                pal,
                ManagerAction::ToggleDesktop(!status.desktop_enabled),
            ),
            styled_button(
                if data.desktop_editing {
                    "Pin"
                } else {
                    "Move/Size"
                },
                if data.desktop_editing {
                    ButtonTone::Primary
                } else {
                    ButtonTone::Ghost
                },
                pal,
                ManagerAction::ToggleSurfaceEdit(SurfaceKind::Desktop),
            ),
        ]
        .spacing(8)
        .into(),
        pal,
    );

    let surfaces_grid = row![lock_card, hud_card, desktop_card]
        .spacing(14)
        .width(Length::Fill);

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

    let mut agent_rows = Column::new().spacing(10).width(Length::Fill);
    if data.snapshot.agents.is_empty() {
        agent_rows = agent_rows.push(
            container(
                column![
                    text("No agents reporting yet")
                        .size(14)
                        .font(FONT_SEMIBOLD)
                        .color(pal.text_secondary),
                    text("Click `Push Demo Data` above or enable `agent-radar` in Plugins.")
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

    let has_clearable = data
        .snapshot
        .agents
        .iter()
        .any(|a| a.status.is_terminal() || a.status == AgentStatus::Stale);

    let mut feed_header = row![
        text("LIVE AGENT TELEMETRY")
            .size(11)
            .font(FONT_SEMIBOLD)
            .color(pal.text_muted),
        space().width(Length::Fill),
    ]
    .spacing(8)
    .align_y(Alignment::Center);

    if has_clearable {
        feed_header = feed_header.push(styled_button(
            "Clear Finished",
            ButtonTone::Ghost,
            pal,
            ManagerAction::ClearCompletedAgents,
        ));
    }
    feed_header = feed_header.push(chip("std/agents", pal));

    let feed_card = card(
        column![feed_header, space().height(12), agent_rows].into(),
        pal,
        18.0,
    );

    column![header, surfaces_grid, kpis, feed_card]
        .spacing(18)
        .width(Length::Fill)
        .into()
}

fn render_surfaces<'a>(data: &ManagerViewData<'a>, pal: Palette) -> Element<'a, ManagerAction> {
    let header = column![
        text("Surfaces").size(24).font(FONT_BOLD).color(pal.text),
        text("Configure each desktop surface independently — position, size, opacity, privacy policy, and active layout.")
            .size(13)
            .color(pal.text_muted),
    ]
    .spacing(4);

    // 3-Way Segmented Sub-Tab Bar
    let subtabs = [
        (SurfaceSubTab::Lock, "Lock Screen"),
        (SurfaceSubTab::Hud, "Floating HUD"),
        (SurfaceSubTab::Desktop, "Desktop Board"),
    ];
    let mut seg = Row::new().spacing(6);
    for (sub, label) in subtabs {
        let active = data.form.surface_sub == sub;
        seg = seg.push(
            button(
                text(label)
                    .size(13)
                    .font(if active {
                        FONT_SEMIBOLD
                    } else {
                        iced::Font::DEFAULT
                    })
                    .color(if active { pal.text } else { pal.text_secondary })
                    .wrapping(text::Wrapping::None),
            )
            .padding(Padding::from([8, 18]))
            .style(move |_t, status| {
                let bg = if active {
                    with_alpha(pal.accent, 0.20)
                } else if matches!(status, button::Status::Hovered) {
                    with_alpha(pal.elevated, 0.8)
                } else {
                    Color::TRANSPARENT
                };
                button::Style {
                    background: Some(bg.into()),
                    text_color: pal.text,
                    border: Border {
                        color: if active {
                            with_alpha(pal.accent, 0.55)
                        } else {
                            Color::TRANSPARENT
                        },
                        width: 1.0,
                        radius: 8.0.into(),
                    },
                    ..Default::default()
                }
            })
            .on_press(ManagerAction::SelectSurfaceSubTab(sub)),
        );
    }

    let segmented_bar = container(seg).padding(4).style(move |_| container::Style {
        background: Some(pal.input_bg.into()),
        border: Border {
            color: pal.border_subtle,
            width: 1.0,
            radius: 10.0.into(),
        },
        ..Default::default()
    });

    let body = match data.form.surface_sub {
        SurfaceSubTab::Lock => render_surface_lock_tab(data, pal),
        SurfaceSubTab::Hud => render_surface_hud_tab(data, pal),
        SurfaceSubTab::Desktop => render_surface_desktop_tab(data, pal),
    };

    column![header, segmented_bar, body]
        .spacing(16)
        .width(Length::Fill)
        .into()
}

fn selected_lock_target_label(data: &ManagerViewData<'_>) -> String {
    match &data.form.lock_monitor_target {
        LockMonitorTarget::Primary => "Display 1".into(),
        LockMonitorTarget::SecondaryDefault => "Extra Default".into(),
        LockMonitorTarget::Monitor(name) => data
            .monitors
            .iter()
            .enumerate()
            .find(|(_, m)| m.name == *name)
            .map(|(idx, _)| format!("Display {}", idx + 1))
            .unwrap_or_else(|| name.clone()),
    }
}

fn render_surface_lock_tab<'a>(
    data: &ManagerViewData<'a>,
    pal: Palette,
) -> Element<'a, ManagerAction> {
    let lock_opacity_pct = (data.config.display.opacity * 100.0).round() as u32;

    let action_strip = render_surface_action_strip(SurfaceKind::Lock, data, pal);
    let display_content = render_lock_display_content_card(data, pal);

    let behavior_card = card(
        column![
            text("LOCK BEHAVIOR")
                .size(11)
                .font(FONT_SEMIBOLD)
                .color(pal.text_muted),
            space().height(6),
            row![
                text("Headline")
                    .size(13)
                    .font(FONT_SEMIBOLD)
                    .color(pal.text)
                    .width(Length::Fixed(140.0)),
                styled_input(
                    "WORKSPACE VEILED · AGENTS ACTIVE",
                    &data.form.headline_input,
                    pal,
                    false,
                    ManagerAction::HeadlineChanged,
                ),
            ]
            .spacing(12)
            .align_y(Alignment::Center),
            row![
                text("Idle Auto-Lock (min)")
                    .size(13)
                    .font(FONT_SEMIBOLD)
                    .color(pal.text)
                    .width(Length::Fixed(140.0)),
                container(styled_input(
                    "0 = disabled",
                    &data.form.idle_mins_input,
                    pal,
                    false,
                    ManagerAction::IdleMinsChanged,
                ))
                .width(Length::Fixed(104.0)),
                row([
                    (0u64, "Off"),
                    (3, "3m"),
                    (5, "5m"),
                    (10, "10m"),
                    (15, "15m"),
                    (30, "30m"),
                ]
                .into_iter()
                .map(|(mins, label)| {
                    let active = data.config.general.idle_auto_lock_secs == mins * 60;
                    styled_button(
                        label,
                        if active {
                            ButtonTone::Primary
                        } else {
                            ButtonTone::Ghost
                        },
                        pal,
                        ManagerAction::SetIdleAutoLockMins(mins),
                    )
                }))
                .spacing(6)
                .align_y(Alignment::Center),
            ]
            .spacing(10)
            .align_y(Alignment::Center),
            if data.config.general.idle_auto_lock_secs > 0
                && data.config.security.password_hash.is_none()
            {
                text("Note: Set a lock password in the Security tab first — Idle Auto-Lock requires a password.")
                    .size(12)
                    .color(pal.warn)
            } else {
                text("Automatically engages Veil Lock after no mouse/keyboard input for the chosen duration (0 = disabled).")
                    .size(12)
                    .color(pal.text_muted)
            },
            row![
                styled_button(
                    "Save Lock Settings",
                    ButtonTone::Secondary,
                    pal,
                    ManagerAction::SaveLockBehavior,
                ),
                text("Applies immediately to the next lock screen or preview.")
                    .size(12)
                    .color(pal.text_muted)
                    .width(Length::Fill),
            ]
            .spacing(12)
            .align_y(Alignment::Center),
            hairline(pal),
            row![
                text("Shield Opacity")
                    .size(13)
                    .font(FONT_SEMIBOLD)
                    .color(pal.text)
                    .width(Length::Fixed(140.0)),
                styled_slider(
                    0.60..=1.0,
                    data.config.display.opacity,
                    0.02,
                    pal,
                    ManagerAction::SetLockOpacity,
                ),
                text(format!("{lock_opacity_pct}%"))
                    .size(12)
                    .font(FONT_MONO_SEMIBOLD)
                    .color(pal.accent)
                    .width(Length::Fixed(46.0)),
            ]
            .spacing(12)
            .align_y(Alignment::Center),
        ]
        .spacing(12)
        .into(),
        pal,
        18.0,
    );

    let overlays_card = render_lock_overlays_card(data, pal);
    let screen_care = render_screen_care_card(data, pal);

    column![
        action_strip,
        display_content,
        overlays_card,
        behavior_card,
        screen_care
    ]
    .spacing(16)
    .width(Length::Fill)
    .into()
}

fn render_lock_overlays_card<'a>(
    data: &ManagerViewData<'a>,
    pal: Palette,
) -> Element<'a, ManagerAction> {
    let lock_overlays: Vec<&OverlaySummaryDto> = data
        .overlays
        .iter()
        .filter(|o| o.surface == SurfaceKind::Lock)
        .collect();
    let active_count = lock_overlays
        .iter()
        .filter(|o| data.config.surfaces.lock_overlays.contains(&o.id))
        .count();

    let mut body = Column::new()
        .spacing(10)
        .push(
            row![
                text("SPATIAL LOCK OVERLAYS")
                    .size(11)
                    .font(FONT_SEMIBOLD)
                    .color(pal.text_muted),
                chip(
                    if active_count > 0 {
                        format!("{active_count} active · Remote-Invisible")
                    } else {
                        "Optional · WDA Ghost Layer".into()
                    },
                    pal,
                ),
            ]
            .spacing(8)
            .align_y(Alignment::Center),
        )
        .push(
            text("Full-screen transparent plugin effects (pointer companions, card-reactive halos, trails) rendered above any Lock layout on the physical monitor — 100% invisible to Remote Desktop & Computer-Use agents.")
                .size(12)
                .color(pal.text_muted),
        );

    if lock_overlays.is_empty() {
        body = body.push(
            text("No overlay plugins discovered yet. Install an overlay plugin (e.g. `cat-paw`) into `plugins/`.")
                .size(12)
                .color(pal.text_muted),
        );
    } else {
        body = body.push(hairline(pal));
        for ov in lock_overlays {
            let enabled = data.config.surfaces.lock_overlays.contains(&ov.id);
            let oid = ov.id.clone();
            let desc = if ov.description.is_empty() {
                format!("{} · provided by `{}`", ov.id, ov.provider)
            } else {
                format!("{} (`{}`)", ov.description, ov.id)
            };
            body = body.push(setting_row(
                &ov.name,
                &desc,
                styled_toggler(enabled, pal, move |_| {
                    ManagerAction::ToggleLockOverlay(oid.clone())
                }),
                pal,
            ));
        }
    }

    card(body.into(), pal, 18.0)
}

fn render_screen_care_card<'a>(
    data: &ManagerViewData<'a>,
    pal: Palette,
) -> Element<'a, ManagerAction> {
    let mode = data.config.display.screen_care_mode;
    let is_blackout = mode == ScreenCareMode::SoftBlackout;

    let mode_pills = row![
        styled_button(
            "Always On",
            if !is_blackout {
                ButtonTone::Primary
            } else {
                ButtonTone::Secondary
            },
            pal,
            ManagerAction::SetScreenCareMode(ScreenCareMode::AlwaysOn),
        ),
        styled_button(
            "Soft Blackout (Agent-Safe)",
            if is_blackout {
                ButtonTone::Primary
            } else {
                ButtonTone::Secondary
            },
            pal,
            ManagerAction::SetScreenCareMode(ScreenCareMode::SoftBlackout),
        ),
    ]
    .spacing(8);

    let mut body = Column::new()
        .spacing(12)
        .push(
            row![
                text("SCREEN CARE & DISPLAY WAKE")
                    .size(11)
                    .font(FONT_SEMIBOLD)
                    .color(pal.text_muted),
                chip(
                    if is_blackout {
                        "Pure #000000 · OS Awake"
                    } else {
                        "Always Lit"
                    },
                    pal,
                ),
                space().width(Length::Fill),
                mode_pills,
            ]
            .spacing(8)
            .align_y(Alignment::Center),
        )
        .push(
            text(if is_blackout {
                "Switches the lock surface to pure #000000 after physical inactivity (quiet dark veil for all monitors, zero pixel emission on OLED) while keeping Windows display & DWM 100% awake so CLI, Computer-Use agents, and Remote Desktop never pause. Any physical mouse move, keypress, or active wake lights the lock screen instantly."
            } else {
                "Keeps your Lock Screen dashboard, clock, or away notice illuminated continuously while locked."
            })
            .size(12)
            .color(pal.text_muted),
        );

    if is_blackout {
        body = body
            .push(hairline(pal))
            .push(
                row![
                    text("Blackout After (min)")
                        .size(13)
                        .font(FONT_SEMIBOLD)
                        .color(pal.text)
                        .width(Length::Fixed(155.0)),
                    container(styled_input(
                        "5",
                        &data.form.blackout_mins_input,
                        pal,
                        false,
                        ManagerAction::BlackoutMinsChanged,
                    ))
                    .width(Length::Fixed(90.0)),
                    text("Minutes of physical inactivity (1–120)")
                        .size(12)
                        .color(pal.text_muted)
                        .width(Length::Fill),
                ]
                .spacing(12)
                .align_y(Alignment::Center),
            )
            .push(
                row![
                    text("Periodic Pulse")
                        .size(13)
                        .font(FONT_SEMIBOLD)
                        .color(pal.text)
                        .width(Length::Fixed(155.0)),
                    text("Every").size(12).color(pal.text_secondary),
                    container(styled_input(
                        "0",
                        &data.form.pulse_interval_mins_input,
                        pal,
                        false,
                        ManagerAction::PulseIntervalMinsChanged,
                    ))
                    .width(Length::Fixed(72.0)),
                    text("min, wake for").size(12).color(pal.text_secondary),
                    container(styled_input(
                        "20",
                        &data.form.pulse_duration_secs_input,
                        pal,
                        false,
                        ManagerAction::PulseDurationSecsChanged,
                    ))
                    .width(Length::Fixed(72.0)),
                    text("sec (0 = stay black until touched)")
                        .size(12)
                        .color(pal.text_muted)
                        .width(Length::Fill),
                ]
                .spacing(8)
                .align_y(Alignment::Center),
            )
            .push(
                row![
                    styled_button(
                        "Save Screen Care",
                        ButtonTone::Secondary,
                        pal,
                        ManagerAction::SaveScreenCare,
                    ),
                    text("Agent / Remote Desktop input will never wake the physical blackout.")
                        .size(12)
                        .color(pal.text_muted)
                        .width(Length::Fill),
                ]
                .spacing(12)
                .align_y(Alignment::Center),
            )
            .push(hairline(pal))
            .push(setting_row(
                "Auto-Wake on Agent Attention",
                "Briefly illuminates the lock screen (60s) when an AI Agent enters Waiting for Attention or Error.",
                styled_toggler(
                    data.config.display.wake_on_agent_attention,
                    pal,
                    ManagerAction::ToggleWakeOnAttention,
                ),
                pal,
            ))
            .push(setting_row(
                "Auto-Wake on Owner Notice",
                "Immediately lights the lock screen / display when a new owner notice (`custom/notice/owner`) is posted.",
                styled_toggler(
                    data.config.display.wake_on_owner_notice,
                    pal,
                    ManagerAction::ToggleWakeOnOwnerNotice,
                ),
                pal,
            ));
    }

    body = body
        .push(hairline(pal))
        .push(setting_row(
            "OLED Pixel Shift",
            "Gently shifts lock-screen content by a few pixels every minute to prevent burn-in even when Always On.",
            styled_toggler(
                data.config.display.oled_pixel_shift,
                pal,
                ManagerAction::ToggleOledPixelShift,
            ),
            pal,
        ))
        .push(hairline(pal))
        .push(setting_row(
            "Allow OS Hardware Display Sleep (CLI Agents Only)",
            "Advanced: keeps CPU awake while letting Windows power off the monitor. Keep OFF for Computer-Use GUI agents & Remote Desktop.",
            styled_toggler(
                !data.config.general.keep_awake_display,
                pal,
                ManagerAction::ToggleAllowOsDisplaySleep,
            ),
            pal,
        ));

    card(body.into(), pal, 18.0)
}

fn render_surface_hud_tab<'a>(
    data: &ManagerViewData<'a>,
    pal: Palette,
) -> Element<'a, ManagerAction> {
    let opacity_pct = (data.config.surfaces.hud_opacity * 100.0).round() as u32;
    let bounds_label = match (data.config.surfaces.hud_x, data.config.surfaces.hud_y) {
        (Some(x), Some(y)) => format!(
            "{} × {} @ ({}, {})",
            data.config.surfaces.hud_width, data.config.surfaces.hud_height, x, y
        ),
        _ => format!(
            "{} × {} (default corner)",
            data.config.surfaces.hud_width, data.config.surfaces.hud_height
        ),
    };

    let controls = card(
        column![
            setting_row(
                "Show Floating HUD",
                "Always-on-top compact telemetry card while unlocked.",
                styled_toggler(
                    data.snapshot.status.hud_enabled,
                    pal,
                    ManagerAction::ToggleHud,
                ),
                pal,
            ),
            hairline(pal),
            row![
                column![
                    text("Free Drag & Resize (Pin Lock)")
                        .size(13)
                        .font(FONT_SEMIBOLD)
                        .color(pal.text),
                    text(if data.hud_editing {
                        "UNLOCKED: Drag the top handle bar to move, drag edges/corners to resize, then click Pin."
                    } else {
                        "PINNED: Position & size locked; mouse click-through runs normally."
                    })
                    .size(12)
                    .color(if data.hud_editing { pal.warn } else { pal.text_muted }),
                    row![chip(bounds_label, pal)].spacing(6),
                ]
                .spacing(4)
                .width(Length::Fill),
                row![
                    styled_button(
                        if data.hud_editing {
                            "Pin & Save Position"
                        } else {
                            "Unlock to Drag / Resize"
                        },
                        if data.hud_editing {
                            ButtonTone::Primary
                        } else {
                            ButtonTone::Tinted(pal.accent)
                        },
                        pal,
                        ManagerAction::ToggleSurfaceEdit(SurfaceKind::Hud),
                    ),
                    styled_button(
                        "Reset",
                        ButtonTone::Ghost,
                        pal,
                        ManagerAction::ResetSurfaceBounds(SurfaceKind::Hud),
                    ),
                ]
                .spacing(8),
            ]
            .spacing(16)
            .align_y(Alignment::Center)
            .width(Length::Fill),
            hairline(pal),
            row![
                text("Live Glass Opacity")
                    .size(13)
                    .font(FONT_SEMIBOLD)
                    .color(pal.text)
                    .width(Length::Fixed(150.0)),
                styled_slider(
                    0.45..=1.0,
                    data.config.surfaces.hud_opacity,
                    0.02,
                    pal,
                    ManagerAction::SetHudOpacity,
                ),
                text(format!("{opacity_pct}%"))
                    .size(12)
                    .font(FONT_MONO_SEMIBOLD)
                    .color(pal.accent)
                    .width(Length::Fixed(46.0)),
            ]
            .spacing(12)
            .align_y(Alignment::Center),
            hairline(pal),
            setting_row(
                "Click-Through When Pinned",
                "Mouse clicks pass directly through the HUD to underlying windows.",
                styled_toggler(
                    data.config.surfaces.hud_click_through,
                    pal,
                    ManagerAction::ToggleHudClickThrough,
                ),
                pal,
            ),
            hairline(pal),
            setting_row(
                "Hide HUD from Screen Capture & Sharing",
                "Excludes HUD from screenshots, OBS, and screen sharing (keep OFF to see it in Remote Desktop).",
                styled_toggler(
                    data.config.surfaces.hud_capture_excluded,
                    pal,
                    ManagerAction::ToggleHudCaptureExcluded,
                ),
                pal,
            ),
        ]
        .spacing(12)
        .into(),
        pal,
        18.0,
    );

    let hud_content = render_surface_content_card(
        "FLOATING HUD CONTENT",
        SurfaceKind::Hud,
        &data.active_layouts.hud,
        BUILTIN_HUD_DEFAULT,
        data.hud_modules,
        data.modules,
        data.layouts,
        data.plugins,
        pal,
    );

    let action_strip = render_surface_action_strip(SurfaceKind::Hud, data, pal);

    column![action_strip, controls, hud_content]
        .spacing(16)
        .width(Length::Fill)
        .into()
}

fn render_surface_desktop_tab<'a>(
    data: &ManagerViewData<'a>,
    pal: Palette,
) -> Element<'a, ManagerAction> {
    let opacity_pct = (data.config.surfaces.desktop_opacity * 100.0).round() as u32;
    let bounds_label = match (
        data.config.surfaces.desktop_x,
        data.config.surfaces.desktop_y,
    ) {
        (Some(x), Some(y)) => format!(
            "{} × {} @ ({}, {})",
            data.config.surfaces.desktop_width, data.config.surfaces.desktop_height, x, y
        ),
        _ => format!(
            "{} × {} (default right)",
            data.config.surfaces.desktop_width, data.config.surfaces.desktop_height
        ),
    };

    let controls = card(
        column![
            setting_row(
                "Show Desktop Ambient Board",
                "Ambient telemetry panel pinned behind normal windows (above your desktop wallpaper).",
                styled_toggler(
                    data.snapshot.status.desktop_enabled,
                    pal,
                    ManagerAction::ToggleDesktop,
                ),
                pal,
            ),
            hairline(pal),
            row![
                column![
                    text("Free Drag & Resize (Pin Lock)")
                        .size(13)
                        .font(FONT_SEMIBOLD)
                        .color(pal.text),
                    text(if data.desktop_editing {
                        "UNLOCKED: Temporarily brought to front so you can move & resize edges, then click Pin to return behind windows."
                    } else {
                        "PINNED: Sits quietly behind normal windows and lets mouse clicks pass through."
                    })
                    .size(12)
                    .color(if data.desktop_editing { pal.warn } else { pal.text_muted }),
                    row![chip(bounds_label, pal)].spacing(6),
                ]
                .spacing(4)
                .width(Length::Fill),
                row![
                    styled_button(
                        if data.desktop_editing {
                            "Pin & Save Position"
                        } else {
                            "Unlock to Drag / Resize"
                        },
                        if data.desktop_editing {
                            ButtonTone::Primary
                        } else {
                            ButtonTone::Tinted(pal.info)
                        },
                        pal,
                        ManagerAction::ToggleSurfaceEdit(SurfaceKind::Desktop),
                    ),
                    styled_button(
                        "Reset",
                        ButtonTone::Ghost,
                        pal,
                        ManagerAction::ResetSurfaceBounds(SurfaceKind::Desktop),
                    ),
                ]
                .spacing(8),
            ]
            .spacing(16)
            .align_y(Alignment::Center)
            .width(Length::Fill),
            hairline(pal),
            row![
                text("Live Glass Opacity")
                    .size(13)
                    .font(FONT_SEMIBOLD)
                    .color(pal.text)
                    .width(Length::Fixed(150.0)),
                styled_slider(
                    0.45..=1.0,
                    data.config.surfaces.desktop_opacity,
                    0.02,
                    pal,
                    ManagerAction::SetDesktopOpacity,
                ),
                text(format!("{opacity_pct}%"))
                    .size(12)
                    .font(FONT_MONO_SEMIBOLD)
                    .color(pal.accent)
                    .width(Length::Fixed(46.0)),
            ]
            .spacing(12)
            .align_y(Alignment::Center),
            hairline(pal),
            setting_row(
                "Hide Desktop Board from Screen Capture",
                "Excludes Desktop Board from screenshots and screen sharing (keep OFF for Remote Desktop).",
                styled_toggler(
                    data.config.surfaces.desktop_capture_excluded,
                    pal,
                    ManagerAction::ToggleDesktopCaptureExcluded,
                ),
                pal,
            ),
        ]
        .spacing(12)
        .into(),
        pal,
        18.0,
    );

    let desktop_content = render_surface_content_card(
        "DESKTOP BOARD CONTENT",
        SurfaceKind::Desktop,
        &data.active_layouts.desktop,
        BUILTIN_DESKTOP_DEFAULT,
        data.desktop_modules,
        data.modules,
        data.layouts,
        data.plugins,
        pal,
    );

    let action_strip = render_surface_action_strip(SurfaceKind::Desktop, data, pal);

    column![action_strip, controls, desktop_content]
        .spacing(16)
        .width(Length::Fill)
        .into()
}

fn render_surface_action_strip<'a>(
    surface: SurfaceKind,
    data: &ManagerViewData<'a>,
    pal: Palette,
) -> Element<'a, ManagerAction> {
    let mut left = Row::new().spacing(8).align_y(Alignment::Center);
    match surface {
        SurfaceKind::Lock => {
            let preview_label = format!("Preview {}", selected_lock_target_label(data));
            left = left.push(styled_button(
                preview_label,
                ButtonTone::Primary,
                pal,
                ManagerAction::OpenMonitorLockPreview(data.form.lock_monitor_target.clone()),
            ));
            if data.monitors.len() > 1 {
                left = left.push(styled_button(
                    format!("All Screens ({})", data.monitors.len()),
                    ButtonTone::Tinted(pal.info),
                    pal,
                    ManagerAction::OpenAllLockPreviews,
                ));
            }
        }
        SurfaceKind::Hud => {
            let (label, col) = if data.hud_editing {
                ("Editing · Drag / Resize", pal.warn)
            } else if data.snapshot.status.hud_enabled {
                ("Live · Always on Top", pal.accent)
            } else {
                ("Hidden", pal.text_muted)
            };
            left = left.push(status_dot(col, 7.0)).push(
                text(label)
                    .size(12)
                    .font(FONT_SEMIBOLD)
                    .color(pal.text_secondary),
            );
        }
        SurfaceKind::Desktop => {
            let (label, col) = if data.desktop_editing {
                ("Editing · Drag / Resize", pal.warn)
            } else if data.snapshot.status.desktop_enabled {
                ("Live · Behind Windows", pal.info)
            } else {
                ("Hidden", pal.text_muted)
            };
            left = left.push(status_dot(col, 7.0)).push(
                text(label)
                    .size(12)
                    .font(FONT_SEMIBOLD)
                    .color(pal.text_secondary),
            );
        }
    }

    let options_open = data.form.share_options_open;
    let bar = row![
        left,
        space().width(Length::Fill),
        styled_button(
            "Open Shots",
            ButtonTone::Ghost,
            pal,
            ManagerAction::OpenScreenshotsDir,
        ),
        styled_button(
            "Shot Options",
            if options_open {
                ButtonTone::Secondary
            } else {
                ButtonTone::Ghost
            },
            pal,
            ManagerAction::ToggleShareOptions,
        ),
        styled_button(
            "Capture Shot",
            ButtonTone::Tinted(pal.accent),
            pal,
            ManagerAction::CaptureSurface(surface),
        ),
    ]
    .spacing(8)
    .align_y(Alignment::Center)
    .width(Length::Fill);

    let mut content = Column::new().spacing(12).width(Length::Fill).push(bar);

    if options_open {
        content = content.push(hairline(pal)).push(setting_row(
            "Share Card Frame",
            "Wraps captured screenshots in a themed gradient frame with soft shadow (turn off for 1:1 Raw PNG).",
            styled_toggler(
                data.form.share_card_style,
                pal,
                ManagerAction::ToggleShareCardStyle,
            ),
            pal,
        ));
        if data.form.share_card_style {
            content = content.push(setting_row(
                "Veil Footer Watermark",
                "Adds a subtle Veil attribution footer at the bottom of Share Card exports.",
                styled_toggler(
                    data.form.share_watermark,
                    pal,
                    ManagerAction::ToggleShareWatermark,
                ),
                pal,
            ));
        }
    }

    container(content)
        .padding(Padding::from([10, 14]))
        .width(Length::Fill)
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

fn render_appearance<'a>(data: &ManagerViewData<'a>, pal: Palette) -> Element<'a, ManagerAction> {
    let header = column![
        text("Appearance").size(24).font(FONT_BOLD).color(pal.text),
        text("Hot-reload color themes and typography preferences across Control Center, Lock, HUD, and Desktop.")
            .size(13)
            .color(pal.text_muted),
    ]
    .spacing(4);

    let presets = [
        (
            "obsidian",
            "Obsidian",
            "Deep midnight slate with crisp electric blue accents",
            VeilTheme::obsidian(),
        ),
        (
            "aurora",
            "Aurora",
            "Subtle cyan & emerald dark glass palette",
            VeilTheme::aurora(),
        ),
        (
            "amber",
            "Amber Terminal",
            "High-contrast warm retro phosphor palette",
            VeilTheme::amber(),
        ),
    ];
    let mut swatch_row = Row::new().spacing(14).width(Length::Fill);
    for (id, label, desc, preset_theme) in presets {
        let selected = data.theme.name.eq_ignore_ascii_case(id);
        let c1 = to_color(preset_theme.bg_primary_rgba());
        let c2 = to_color(preset_theme.bg_surface_rgba());
        let c3 = to_color(preset_theme.accent_rgba());
        let c4 = to_color(preset_theme.success_rgba());

        let swatch_dots = row![
            color_swatch(c1),
            color_swatch(c2),
            color_swatch(c3),
            color_swatch(c4),
        ]
        .spacing(6);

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
                space().height(10),
                text(label).size(15).font(FONT_BOLD).color(pal.text),
                text(desc).size(12).color(pal.text_muted),
            ]
            .spacing(4)
            .width(Length::Fill),
        )
        .width(Length::FillPortion(1))
        .padding(16)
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
                    radius: 12.0.into(),
                },
                ..Default::default()
            }
        })
        .on_press(ManagerAction::SetTheme(id.into()));

        swatch_row = swatch_row.push(tile);
    }

    let theme_card = card(
        column![
            text("BUILT-IN THEMES")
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

    let clock_card = card(
        column![
            text("CLOCK & TYPOGRAPHY")
                .size(11)
                .font(FONT_SEMIBOLD)
                .color(pal.text_muted),
            space().height(10),
            setting_row(
                "Show Live Seconds",
                "Displays HH:MM:SS on Lock, HUD, and Desktop clocks.",
                styled_toggler(
                    data.config.display.show_seconds,
                    pal,
                    ManagerAction::ToggleShowSeconds,
                ),
                pal,
            ),
        ]
        .spacing(10)
        .into(),
        pal,
        18.0,
    );

    column![header, theme_card, clock_card]
        .spacing(16)
        .width(Length::Fill)
        .into()
}

fn render_plugins<'a>(data: &ManagerViewData<'a>, pal: Palette) -> Element<'a, ManagerAction> {
    let header = row![
        column![
            text("Microkernel Plugins")
                .size(24)
                .font(FONT_BOLD)
                .color(pal.text),
            text("Out-of-process and declarative plugins running under strict least-privilege permissions.")
                .size(13)
                .color(pal.text_muted),
        ]
        .spacing(4)
        .width(Length::Fill),
        styled_button(
            "Open Plugins Folder",
            ButtonTone::Secondary,
            pal,
            ManagerAction::OpenPluginsDir,
        ),
    ]
    .spacing(16)
    .align_y(Alignment::Center)
    .width(Length::Fill);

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
            if p.state != PluginState::Disabled && !p.controls.is_empty() {
                actions = actions.push(styled_button(
                    "Controls",
                    ButtonTone::Tinted(pal.accent),
                    pal,
                    ManagerAction::OpenPluginControls(p.id.clone()),
                ));
            }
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

fn render_plugin_controls_modal<'a>(
    plugin: &'a PluginStatusDto,
    data: &ManagerViewData<'a>,
    pal: Palette,
) -> Element<'a, ManagerAction> {
    let mut forms = Column::new().spacing(14).width(Length::Fill);
    for ctrl in &plugin.controls {
        forms = forms.push(render_plugin_control_panel(&plugin.id, ctrl, data, pal));
    }

    let modal_header = row![
        column![
            row![
                text(plugin.name.as_str())
                    .size(17)
                    .font(FONT_BOLD)
                    .color(pal.text),
                chip(format!("v{}", plugin.version), pal),
            ]
            .spacing(8)
            .align_y(Alignment::Center),
            text(plugin.description.as_str())
                .size(12)
                .color(pal.text_muted),
        ]
        .spacing(3)
        .width(Length::Fill),
        button(
            container(close_icon(pal.text_secondary, 14.0))
                .width(Length::Fill)
                .height(Length::Fill)
                .center_x(Length::Fill)
                .center_y(Length::Fill),
        )
        .width(Length::Fixed(28.0))
        .height(Length::Fixed(28.0))
        .padding(0)
        .style(move |_, status| button::Style {
            background: Some(
                if matches!(status, button::Status::Hovered) {
                    with_alpha(pal.elevated, 0.95)
                } else {
                    Color::TRANSPARENT
                }
                .into(),
            ),
            text_color: pal.text,
            border: Border {
                color: pal.border_subtle,
                width: 1.0,
                radius: 7.0.into(),
            },
            ..Default::default()
        })
        .on_press(ManagerAction::ClosePluginControls),
    ]
    .spacing(12)
    .align_y(Alignment::Center)
    .width(Length::Fill);

    let modal_card = mouse_area(
        container(
            column![
                modal_header,
                hairline(pal),
                container(styled_scrollable(
                    container(forms).padding(Padding {
                        top: 0.0,
                        right: 6.0,
                        bottom: 4.0,
                        left: 0.0,
                    }),
                    pal,
                ))
                .max_height(460.0),
            ]
            .spacing(14)
            .width(Length::Fill),
        )
        .padding(20)
        .width(Length::Fixed(600.0))
        .style(move |_| container::Style {
            background: Some(pal.surface.into()),
            border: Border {
                color: pal.border,
                width: 1.0,
                radius: 14.0.into(),
            },
            shadow: Shadow {
                color: Color::from_rgba(0.0, 0.0, 0.0, 0.62),
                offset: Vector::new(0.0, 14.0),
                blur_radius: 34.0,
            },
            ..Default::default()
        }),
    )
    .on_press(ManagerAction::Noop);

    mouse_area(
        container(modal_card)
            .width(Length::Fill)
            .height(Length::Fill)
            .center_x(Length::Fill)
            .center_y(Length::Fill)
            .padding(24)
            .style(|_| container::Style {
                background: Some(Color::from_rgba(0.02, 0.03, 0.06, 0.68).into()),
                ..Default::default()
            }),
    )
    .on_press(ManagerAction::ClosePluginControls)
    .into()
}

fn render_plugin_control_panel<'a>(
    plugin_id: &str,
    ctrl: &'a PluginControlDecl,
    data: &ManagerViewData<'a>,
    pal: Palette,
) -> Element<'a, ManagerAction> {
    let control_key = format!("{plugin_id}:{}", ctrl.id);
    let mut panel = Column::new().spacing(10).width(Length::Fill).push(
        row![
            text(ctrl.title.as_str())
                .size(13)
                .font(FONT_SEMIBOLD)
                .color(pal.text),
            chip(format!("custom/{}/{}", ctrl.namespace, ctrl.entry_key), pal),
        ]
        .spacing(8)
        .align_y(Alignment::Center),
    );

    if !ctrl.description.trim().is_empty() {
        panel = panel.push(
            text(ctrl.description.as_str())
                .size(12)
                .color(pal.text_muted),
        );
    }

    for field in &ctrl.fields {
        let cur_val = data
            .form
            .plugin_control_inputs
            .get(&(control_key.clone(), field.key.clone()))
            .map(String::as_str)
            .unwrap_or(field.default_value.as_str());

        let ck = control_key.clone();
        let fk = field.key.clone();

        let field_row: Element<'a, ManagerAction> = match field.kind {
            PluginFieldKind::Toggle => {
                let checked = matches!(
                    cur_val.trim().to_ascii_lowercase().as_str(),
                    "true" | "1" | "yes"
                );
                row![
                    text(field.label.as_str())
                        .size(12.5)
                        .font(FONT_SEMIBOLD)
                        .color(pal.text)
                        .width(Length::Fixed(165.0)),
                    styled_toggler(checked, pal, move |val| {
                        ManagerAction::PluginControlFieldChanged {
                            control_key: ck.clone(),
                            field: fk.clone(),
                            value: if val { "true" } else { "false" }.into(),
                        }
                    }),
                ]
                .spacing(12)
                .align_y(Alignment::Center)
                .into()
            }
            PluginFieldKind::Number => row![
                text(field.label.as_str())
                    .size(12.5)
                    .font(FONT_SEMIBOLD)
                    .color(pal.text)
                    .width(Length::Fixed(165.0)),
                container(styled_input(
                    &field.placeholder,
                    cur_val,
                    pal,
                    false,
                    move |val| ManagerAction::PluginControlFieldChanged {
                        control_key: ck.clone(),
                        field: fk.clone(),
                        value: val,
                    },
                ))
                .width(Length::Fixed(110.0)),
            ]
            .spacing(12)
            .align_y(Alignment::Center)
            .into(),
            PluginFieldKind::Text => row![
                text(field.label.as_str())
                    .size(12.5)
                    .font(FONT_SEMIBOLD)
                    .color(pal.text)
                    .width(Length::Fixed(165.0)),
                styled_input(&field.placeholder, cur_val, pal, false, move |val| {
                    ManagerAction::PluginControlFieldChanged {
                        control_key: ck.clone(),
                        field: fk.clone(),
                        value: val,
                    }
                }),
            ]
            .spacing(12)
            .align_y(Alignment::Center)
            .into(),
        };

        panel = panel.push(field_row);
    }

    let live_entries: Vec<(&String, &veil_protocol::ChannelEntry)> = data
        .snapshot
        .channels
        .get(&ctrl.namespace)
        .map(|m| m.iter().collect())
        .unwrap_or_default();

    let mut btn_row = row![
        styled_button(
            ctrl.submit_label.as_str(),
            ButtonTone::Primary,
            pal,
            ManagerAction::PluginControlSubmit {
                plugin_id: plugin_id.to_string(),
                control_id: ctrl.id.clone(),
            },
        ),
        styled_button(
            "Clear Mine",
            ButtonTone::Secondary,
            pal,
            ManagerAction::PluginControlClearEntry {
                namespace: ctrl.namespace.clone(),
                entry_key: ctrl.entry_key.clone(),
            },
        ),
    ]
    .spacing(8)
    .align_y(Alignment::Center);

    if !live_entries.is_empty() {
        btn_row = btn_row.push(styled_button(
            format!("Clear All ({})", live_entries.len()),
            ButtonTone::Ghost,
            pal,
            ManagerAction::PluginControlClearNamespace {
                namespace: ctrl.namespace.clone(),
            },
        ));
    }

    panel = panel.push(btn_row);

    if !live_entries.is_empty() {
        let mut live_col = Column::new().spacing(6).width(Length::Fill).push(
            text(format!(
                "ACTIVE ENTRIES IN custom/{}/* ({})",
                ctrl.namespace,
                live_entries.len()
            ))
            .size(10.5)
            .font(FONT_SEMIBOLD)
            .color(pal.text_muted),
        );
        for (k, entry) in live_entries {
            let preview = entry
                .value
                .as_object()
                .and_then(|o| o.get("text").or_else(|| o.get("message")))
                .and_then(|v| v.as_str())
                .map(str::to_string)
                .unwrap_or_else(|| match &entry.value {
                    serde_json::Value::String(s) => s.clone(),
                    other => other.to_string(),
                });
            let is_pinned = entry
                .value
                .as_object()
                .and_then(|o| o.get("pinned"))
                .and_then(|v| v.as_bool())
                .unwrap_or(false);
            let ts = entry
                .updated_at
                .with_timezone(&Local)
                .format("%H:%M")
                .to_string();
            let ns_clone = ctrl.namespace.clone();
            let key_clone = k.clone();

            let mut entry_row = row![chip(k.as_str(), pal)]
                .spacing(8)
                .align_y(Alignment::Center)
                .width(Length::Fill);
            if is_pinned {
                entry_row = entry_row.push(badge("PINNED", pal.warn));
            }
            entry_row = entry_row
                .push(
                    text(preview)
                        .size(12)
                        .color(pal.text_secondary)
                        .width(Length::Fill),
                )
                .push(text(ts).size(11).font(FONT_MONO).color(pal.text_muted))
                .push(
                    button(
                        container(close_icon(pal.text_muted, 12.0))
                            .width(Length::Fill)
                            .height(Length::Fill)
                            .center_x(Length::Fill)
                            .center_y(Length::Fill),
                    )
                    .width(Length::Fixed(22.0))
                    .height(Length::Fixed(22.0))
                    .padding(0)
                    .style(move |_, status| button::Style {
                        background: Some(
                            if matches!(status, button::Status::Hovered) {
                                with_alpha(pal.danger, 0.20)
                            } else {
                                Color::TRANSPARENT
                            }
                            .into(),
                        ),
                        text_color: pal.text_muted,
                        border: Border {
                            radius: 6.0.into(),
                            ..Default::default()
                        },
                        ..Default::default()
                    })
                    .on_press(ManagerAction::PluginControlClearEntry {
                        namespace: ns_clone,
                        entry_key: key_clone,
                    }),
                );

            live_col = live_col.push(
                container(entry_row)
                    .padding(Padding::from([6, 10]))
                    .width(Length::Fill)
                    .style(move |_| container::Style {
                        background: Some(pal.input_bg.into()),
                        border: Border {
                            color: pal.border_subtle,
                            width: 1.0,
                            radius: 8.0.into(),
                        },
                        ..Default::default()
                    }),
            );
        }
        panel = panel.push(hairline(pal)).push(live_col);
    }

    container(panel)
        .padding(Padding::from([12, 14]))
        .width(Length::Fill)
        .style(move |_| container::Style {
            background: Some(pal.canvas.into()),
            border: Border {
                color: pal.border_subtle,
                width: 1.0,
                radius: 10.0.into(),
            },
            ..Default::default()
        })
        .into()
}

fn render_security<'a>(data: &ManagerViewData<'a>, pal: Palette) -> Element<'a, ManagerAction> {
    let header = column![
        text("Security, Startup & Hotkeys")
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
                    .color(pal.text_muted)
                    .width(Length::Fill),
            ]
            .spacing(12)
            .align_y(Alignment::Center),
        ]
        .spacing(12)
        .into(),
        pal,
        18.0,
    );

    let startup_and_guards = card(
        column![
            text("STARTUP & SYSTEM GUARDS")
                .size(11)
                .font(FONT_SEMIBOLD)
                .color(pal.text_muted),
            space().height(10),
            setting_row(
                "Launch on Windows Startup",
                "Starts Veil silently in the tray on sign-in (current user, no admin rights needed).",
                styled_toggler(
                    data.config.general.launch_at_startup,
                    pal,
                    ManagerAction::ToggleLaunchAtStartup,
                ),
                pal,
            ),
            hairline(pal),
            setting_row(
                "Open Control Center on Launch",
                "Turn OFF to start minimized directly into the system tray.",
                styled_toggler(
                    data.config.general.open_manager_on_start,
                    pal,
                    ManagerAction::ToggleOpenManagerOnStart,
                ),
                pal,
            ),
            hairline(pal),
            setting_row(
                "Keep Workstation Awake",
                "Prevents Windows sleep & idle lock so CLI and Computer-Use agents never stall.",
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
                "Triggers Windows Win+L in <1ms if Veil crashes or is killed while locked.",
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
                "Escalates immediately to OS Win+L if someone opens the Secure Desktop while locked.",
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

    let hk = data.hotkey_status;
    let hotkeys_card = card(
        column![
            text("GLOBAL SHORTCUTS · INSTANT HOT-RELOAD")
                .size(11)
                .font(FONT_SEMIBOLD)
                .color(pal.text_muted),
            space().height(10),
            hotkey_row(
                "Engage Lock Screen",
                &data.form.lock_hotkey_input,
                "Ctrl+Shift+L",
                hk.lock_registered,
                hk.lock_error.as_deref(),
                pal,
                ManagerAction::LockHotkeyChanged,
            ),
            hotkey_row(
                "Toggle Floating HUD",
                &data.form.hud_hotkey_input,
                "Ctrl+Alt+H",
                hk.hud_registered,
                hk.hud_error.as_deref(),
                pal,
                ManagerAction::HudHotkeyChanged,
            ),
            hotkey_row(
                "Toggle Desktop Board",
                &data.form.desktop_hotkey_input,
                "Ctrl+Alt+D",
                hk.desktop_registered,
                hk.desktop_error.as_deref(),
                pal,
                ManagerAction::DesktopHotkeyChanged,
            ),
            space().height(4),
            row![
                styled_button(
                    "Save & Apply Shortcuts",
                    ButtonTone::Primary,
                    pal,
                    ManagerAction::SaveHotkeys,
                ),
                text("Re-registers OS global shortcuts live without restarting Veil.")
                    .size(12)
                    .color(pal.text_muted)
                    .width(Length::Fill),
            ]
            .spacing(12)
            .align_y(Alignment::Center),
        ]
        .spacing(10)
        .into(),
        pal,
        18.0,
    );

    column![header, pass_card, startup_and_guards, hotkeys_card]
        .spacing(16)
        .width(Length::Fill)
        .into()
}

fn hotkey_row<'a>(
    label: &'a str,
    value: &'a str,
    placeholder: &'a str,
    registered: bool,
    err: Option<&'a str>,
    pal: Palette,
    on_input: fn(String) -> ManagerAction,
) -> Element<'a, ManagerAction> {
    let status_badge = if registered {
        badge("ACTIVE", pal.success)
    } else {
        badge(err.unwrap_or("CONFLICT"), pal.danger)
    };

    row![
        text(label)
            .size(13)
            .font(FONT_SEMIBOLD)
            .color(pal.text)
            .width(Length::Fixed(160.0)),
        container(styled_input(placeholder, value, pal, false, on_input))
            .width(Length::Fixed(170.0)),
        space().width(8),
        hotkey_keycaps(value, pal),
        space().width(Length::Fill),
        status_badge,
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
        .spacing(4)
        .width(Length::Fill),
        styled_button(
            "Clear Logs",
            ButtonTone::Danger,
            pal,
            ManagerAction::ClearLogs
        ),
    ]
    .spacing(16)
    .align_y(Alignment::Center)
    .width(Length::Fill);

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
                    text(ts)
                        .size(12)
                        .font(FONT_MONO)
                        .color(pal.text_muted)
                        .wrapping(text::Wrapping::None),
                    chip(entry.source.as_str(), pal),
                    text(entry.message.as_str())
                        .size(13)
                        .color(col)
                        .width(Length::Fill),
                ]
                .spacing(10)
                .align_y(Alignment::Center)
                .width(Length::Fill),
            );
        }
    }

    column![header, card(lines.into(), pal, 18.0)]
        .spacing(16)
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
            text(title)
                .size(15)
                .font(FONT_BOLD)
                .color(pal.text)
                .wrapping(text::Wrapping::None),
        ]
        .spacing(8)
        .align_y(Alignment::Center),
        text(status_text)
            .size(12)
            .font(FONT_SEMIBOLD)
            .color(status_color),
        space().height(4),
        row![
            text("Layout")
                .size(11)
                .color(pal.text_muted)
                .width(Length::Fixed(48.0)),
            chip(layout_id, pal),
        ]
        .spacing(6)
        .align_y(Alignment::Center),
        row![
            text("Hotkey")
                .size(11)
                .color(pal.text_muted)
                .width(Length::Fixed(48.0)),
            hotkey_keycaps(hotkey, pal),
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

/// Unified surface content selector with explicit two-mode hierarchy:
/// - `Modular`: freely mix, toggle, and reorder built-in & plugin modules.
/// - `Standalone Preset`: replace the entire surface with one dedicated layout (hides dead module toggles).
#[allow(clippy::too_many_arguments)]
fn render_surface_content_card<'a>(
    title: &'a str,
    surface: SurfaceKind,
    active_layout_id: &'a str,
    composable_default_id: &'a str,
    ordered: &'a [SurfaceModuleConfig],
    registry: &'a [ModuleSummaryDto],
    layouts: &'a [LayoutSummaryDto],
    plugins: &'a [PluginStatusDto],
    pal: Palette,
) -> Element<'a, ManagerAction> {
    let is_modular = active_layout_id == composable_default_id;
    let standalone_layouts: Vec<&LayoutSummaryDto> = layouts
        .iter()
        .filter(|l| l.surface == surface && l.id != composable_default_id)
        .collect();
    let enabled_count = ordered.iter().filter(|m| m.enabled).count();

    let first_standalone_id = standalone_layouts
        .first()
        .map(|l| l.id.clone())
        .unwrap_or_else(|| active_layout_id.to_string());

    let mut mode_pills = row![styled_button(
        "Modular",
        if is_modular {
            ButtonTone::Primary
        } else {
            ButtonTone::Secondary
        },
        pal,
        ManagerAction::UseLayout {
            surface,
            role: MonitorRole::Primary,
            layout_id: composable_default_id.into(),
        },
    )]
    .spacing(8);

    if !standalone_layouts.is_empty() {
        mode_pills = mode_pills.push(styled_button(
            "Standalone Preset",
            if !is_modular {
                ButtonTone::Primary
            } else {
                ButtonTone::Secondary
            },
            pal,
            ManagerAction::UseLayout {
                surface,
                role: MonitorRole::Primary,
                layout_id: if is_modular {
                    first_standalone_id
                } else {
                    active_layout_id.to_string()
                },
            },
        ));
    }

    let mode_chip = if is_modular {
        format!("Modular · {enabled_count} active")
    } else {
        let name = standalone_layouts
            .iter()
            .find(|l| l.id == active_layout_id)
            .map(|l| l.name.as_str())
            .unwrap_or(active_layout_id);
        format!("Preset · {name}")
    };

    let mut body = Column::new().spacing(12).width(Length::Fill).push(
        row![
            text(title)
                .size(11)
                .font(FONT_SEMIBOLD)
                .color(pal.text_muted),
            chip(mode_chip, pal),
            space().width(Length::Fill),
            mode_pills,
        ]
        .spacing(8)
        .align_y(Alignment::Center)
        .width(Length::Fill),
    );

    if is_modular {
        let total = ordered.len();
        body = body.push(
            row![
                text(if surface == SurfaceKind::Lock {
                    "Freely toggle and reorder built-in & plugin modules. With 4+ active modules, Veil balances them across both columns automatically."
                } else {
                    "Freely toggle and reorder built-in & plugin modules stacked inside this surface (changes apply live)."
                })
                .size(12)
                .color(pal.text_muted)
                .width(Length::Fill),
                styled_button(
                    "Reset Order",
                    ButtonTone::Ghost,
                    pal,
                    ManagerAction::ResetSurfaceModules(surface),
                ),
            ]
            .spacing(12)
            .align_y(Alignment::Center)
            .width(Length::Fill),
        );

        let first_enabled_idx = ordered.iter().position(|m| m.enabled);
        let mut rows = Column::new().spacing(8).width(Length::Fill);

        for (idx, entry) in ordered.iter().enumerate() {
            let meta = registry.iter().find(|m| m.id == entry.id);
            let name = meta.map(|m| m.name.as_str()).unwrap_or(entry.id.as_str());
            let desc = meta.map(|m| m.description.as_str()).unwrap_or("");
            let provider = meta.map(|m| m.provider.as_str()).unwrap_or("plugin");

            let mut title_row = row![
                chip(format!("#{}", idx + 1), pal),
                text(name)
                    .size(13)
                    .font(FONT_SEMIBOLD)
                    .color(if entry.enabled {
                        pal.text
                    } else {
                        pal.text_muted
                    }),
            ]
            .spacing(8)
            .align_y(Alignment::Center);

            if provider != "builtin" {
                title_row = title_row.push(badge(provider, pal.accent));
            }
            if surface == SurfaceKind::Lock && enabled_count <= 3 && Some(idx) == first_enabled_idx
            {
                title_row = title_row.push(badge("PRIMARY COL", pal.info));
            }

            let up_btn: Element<'a, ManagerAction> = if idx > 0 {
                styled_button(
                    "↑",
                    ButtonTone::Secondary,
                    pal,
                    ManagerAction::MoveSurfaceModule {
                        surface,
                        id: entry.id.clone(),
                        delta: -1,
                    },
                )
            } else {
                container(
                    text("↑")
                        .size(13)
                        .font(FONT_SEMIBOLD)
                        .color(with_alpha(pal.text_muted, 0.35))
                        .wrapping(text::Wrapping::None),
                )
                .padding(Padding::from([8, 14]))
                .into()
            };

            let down_btn: Element<'a, ManagerAction> = if idx + 1 < total {
                styled_button(
                    "↓",
                    ButtonTone::Secondary,
                    pal,
                    ManagerAction::MoveSurfaceModule {
                        surface,
                        id: entry.id.clone(),
                        delta: 1,
                    },
                )
            } else {
                container(
                    text("↓")
                        .size(13)
                        .font(FONT_SEMIBOLD)
                        .color(with_alpha(pal.text_muted, 0.35))
                        .wrapping(text::Wrapping::None),
                )
                .padding(Padding::from([8, 14]))
                .into()
            };

            let has_controls = provider != "builtin"
                && plugins
                    .iter()
                    .any(|p| p.id == provider && !p.controls.is_empty());

            let mut mod_controls = Row::new().spacing(6).align_y(Alignment::Center);
            if has_controls && entry.enabled {
                mod_controls = mod_controls.push(styled_button(
                    "Input",
                    ButtonTone::Tinted(pal.accent),
                    pal,
                    ManagerAction::OpenPluginControls(provider.to_string()),
                ));
            }
            let mod_id = entry.id.clone();
            mod_controls = mod_controls
                .push(up_btn)
                .push(down_btn)
                .push(space().width(4))
                .push(styled_toggler(entry.enabled, pal, move |val| {
                    ManagerAction::ToggleSurfaceModule {
                        surface,
                        id: mod_id.clone(),
                        enabled: val,
                    }
                }));

            let item = container(
                row![
                    column![
                        title_row,
                        text(desc).size(11.5).color(if entry.enabled {
                            pal.text_secondary
                        } else {
                            pal.text_muted
                        }),
                    ]
                    .spacing(3)
                    .width(Length::Fill),
                    mod_controls,
                ]
                .spacing(12)
                .align_y(Alignment::Center)
                .width(Length::Fill),
            )
            .padding(Padding::from([10, 12]))
            .width(Length::Fill)
            .style(move |_| container::Style {
                background: Some(
                    if entry.enabled {
                        with_alpha(pal.elevated, 0.62)
                    } else {
                        with_alpha(pal.elevated, 0.25)
                    }
                    .into(),
                ),
                border: Border {
                    color: if entry.enabled {
                        pal.border_subtle
                    } else {
                        with_alpha(pal.border_subtle, 0.5)
                    },
                    width: 1.0,
                    radius: 10.0.into(),
                },
                ..Default::default()
            });

            rows = rows.push(item);
        }

        body = body.push(rows);
    } else {
        body = body.push(
            text("Replaces this surface with one dedicated layout. Switch back to Modular anytime to mix multiple modules together.")
                .size(12)
                .color(pal.text_muted),
        );

        let mut list = Column::new().spacing(8).width(Length::Fill);
        for l in standalone_layouts {
            let is_active = l.id == active_layout_id;
            let has_controls = l.provider != "builtin"
                && plugins
                    .iter()
                    .any(|p| p.id == l.provider && !p.controls.is_empty());

            let select_btn = button(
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
                role: MonitorRole::Primary,
                layout_id: l.id.clone(),
            });

            if is_active && has_controls {
                list = list.push(
                    row![
                        select_btn,
                        styled_button(
                            "Input",
                            ButtonTone::Tinted(pal.accent),
                            pal,
                            ManagerAction::OpenPluginControls(l.provider.clone()),
                        ),
                    ]
                    .spacing(8)
                    .align_y(Alignment::Center)
                    .width(Length::Fill),
                );
            } else {
                list = list.push(select_btn);
            }
        }
        body = body.push(list);
    }

    card(body.into(), pal, 18.0)
}

/// Unified N-Monitor Lock Screen content card:
/// - Automatically lists every connected physical display (1..N) — or Primary + Extra Monitors (Default) on single-display setups.
/// - Every display is 100% symmetric and supports both `Modular` (per-monitor module selection/order) and `Standalone Preset`.
fn render_lock_display_content_card<'a>(
    data: &ManagerViewData<'a>,
    pal: Palette,
) -> Element<'a, ManagerAction> {
    let target = &data.form.lock_monitor_target;
    let active_layout_id = data.selected_lock_layout;
    let ordered = data.selected_lock_modules;
    let is_modular = active_layout_id == BUILTIN_LOCK_DEFAULT;
    let standalone_layouts: Vec<&LayoutSummaryDto> = data
        .layouts
        .iter()
        .filter(|l| l.surface == SurfaceKind::Lock && l.id != BUILTIN_LOCK_DEFAULT)
        .collect();
    let enabled_count = ordered.iter().filter(|m| m.enabled).count();

    let first_standalone_id = standalone_layouts
        .first()
        .map(|l| l.id.clone())
        .unwrap_or_else(|| active_layout_id.to_string());

    // 1. Live auto-detected N-monitor tab strip
    let mut monitor_tabs = Row::new().spacing(6).align_y(Alignment::Center);
    let make_monitor_tab = |label: String, is_selected: bool, tab_target: LockMonitorTarget| {
        button(
            text(label)
                .size(12)
                .font(if is_selected {
                    FONT_SEMIBOLD
                } else {
                    iced::Font::DEFAULT
                })
                .color(if is_selected {
                    pal.text
                } else {
                    pal.text_secondary
                })
                .wrapping(text::Wrapping::None),
        )
        .padding(Padding::from([6, 12]))
        .style(move |_t, status| {
            let bg = if is_selected {
                with_alpha(pal.accent, 0.20)
            } else if matches!(status, button::Status::Hovered) {
                with_alpha(pal.elevated, 0.85)
            } else {
                Color::TRANSPARENT
            };
            button::Style {
                background: Some(bg.into()),
                text_color: pal.text,
                border: Border {
                    color: if is_selected {
                        with_alpha(pal.accent, 0.55)
                    } else {
                        Color::TRANSPARENT
                    },
                    width: 1.0,
                    radius: 7.0.into(),
                },
                ..Default::default()
            }
        })
        .on_press(ManagerAction::SelectLockMonitorTarget(tab_target))
    };

    if data.monitors.len() > 1 {
        for (idx, m) in data.monitors.iter().enumerate() {
            let tab_target = if m.is_primary {
                LockMonitorTarget::Primary
            } else {
                LockMonitorTarget::Monitor(m.name.clone())
            };
            let is_selected = *target == tab_target;
            let custom_dot =
                if !m.is_primary && data.config.surfaces.lock_monitors.contains_key(&m.name) {
                    " · Custom"
                } else {
                    ""
                };
            let label = if m.is_primary {
                format!("Display {} · Primary ({}×{})", idx + 1, m.width, m.height)
            } else {
                format!("Display {} ({}×{}){custom_dot}", idx + 1, m.width, m.height)
            };
            monitor_tabs = monitor_tabs.push(make_monitor_tab(label, is_selected, tab_target));
        }
    } else {
        let primary_res = data
            .monitors
            .first()
            .map(|m| format!(" ({}×{})", m.width, m.height))
            .unwrap_or_default();
        monitor_tabs = monitor_tabs
            .push(make_monitor_tab(
                format!("Display 1 · Primary{primary_res}"),
                *target == LockMonitorTarget::Primary,
                LockMonitorTarget::Primary,
            ))
            .push(make_monitor_tab(
                "Extra Monitors (Default)".into(),
                *target == LockMonitorTarget::SecondaryDefault,
                LockMonitorTarget::SecondaryDefault,
            ));
    }

    let monitor_strip = container(monitor_tabs)
        .padding(4)
        .style(move |_| container::Style {
            background: Some(pal.input_bg.into()),
            border: Border {
                color: pal.border_subtle,
                width: 1.0,
                radius: 9.0.into(),
            },
            ..Default::default()
        });

    // 2. Symmetric Modular | Standalone Preset mode switcher for the selected display
    let mut mode_pills = row![styled_button(
        "Modular",
        if is_modular {
            ButtonTone::Primary
        } else {
            ButtonTone::Secondary
        },
        pal,
        ManagerAction::SetLockMonitorLayout {
            target: target.clone(),
            layout_id: BUILTIN_LOCK_DEFAULT.into(),
        },
    )]
    .spacing(8);

    if !standalone_layouts.is_empty() {
        mode_pills = mode_pills.push(styled_button(
            "Standalone Preset",
            if !is_modular {
                ButtonTone::Primary
            } else {
                ButtonTone::Secondary
            },
            pal,
            ManagerAction::SetLockMonitorLayout {
                target: target.clone(),
                layout_id: if is_modular {
                    first_standalone_id
                } else {
                    active_layout_id.to_string()
                },
            },
        ));
    }

    let mode_chip = if is_modular {
        format!("Modular · {enabled_count} active")
    } else {
        let name = standalone_layouts
            .iter()
            .find(|l| l.id == active_layout_id)
            .map(|l| l.name.as_str())
            .unwrap_or(active_layout_id);
        format!("Preset · {name}")
    };

    let monitor_count_chip = if data.monitors.len() > 1 {
        format!("{} displays detected", data.monitors.len())
    } else {
        "1 display detected".into()
    };

    let mut header_row = row![
        text("DISPLAY CONTENT")
            .size(11)
            .font(FONT_SEMIBOLD)
            .color(pal.text_muted),
        chip(monitor_count_chip, pal),
        chip(mode_chip, pal),
        space().width(Length::Fill),
    ]
    .spacing(8)
    .align_y(Alignment::Center)
    .width(Length::Fill);

    if data.selected_lock_has_override {
        header_row = header_row.push(styled_button(
            "Inherit Default",
            ButtonTone::Ghost,
            pal,
            ManagerAction::ResetLockMonitorModules(target.clone()),
        ));
    }
    header_row = header_row.push(mode_pills);

    let mut body = Column::new()
        .spacing(12)
        .width(Length::Fill)
        .push(header_row)
        .push(monitor_strip)
        .push(hairline(pal));

    if is_modular {
        let total = ordered.len();
        let hint = match target {
            LockMonitorTarget::Primary => {
                "Freely toggle and reorder built-in & plugin modules for your primary lock display. With 4+ active modules, Veil balances them across both columns."
            }
            LockMonitorTarget::SecondaryDefault => {
                "Default modular layout used automatically whenever additional monitors are connected (unless overridden per display)."
            }
            LockMonitorTarget::Monitor(_) if data.selected_lock_has_override => {
                "Custom modular configuration saved specifically for this monitor. Click Inherit Default anytime to return to the shared secondary layout."
            }
            LockMonitorTarget::Monitor(_) => {
                "Currently inheriting the shared Extra Monitors default. Any toggle or reorder below creates an independent config for this display."
            }
        };

        let reset_label = if matches!(target, LockMonitorTarget::Monitor(_)) {
            if data.selected_lock_has_override {
                "Inherit Default"
            } else {
                "Reset Default"
            }
        } else {
            "Reset Order"
        };

        body = body.push(
            row![
                text(hint)
                    .size(12)
                    .color(pal.text_muted)
                    .width(Length::Fill),
                styled_button(
                    reset_label,
                    ButtonTone::Ghost,
                    pal,
                    ManagerAction::ResetLockMonitorModules(target.clone()),
                ),
            ]
            .spacing(12)
            .align_y(Alignment::Center)
            .width(Length::Fill),
        );

        let first_enabled_idx = ordered.iter().position(|m| m.enabled);
        let mut rows = Column::new().spacing(8).width(Length::Fill);

        for (idx, entry) in ordered.iter().enumerate() {
            let meta = data.modules.iter().find(|m| m.id == entry.id);
            let name = meta.map(|m| m.name.as_str()).unwrap_or(entry.id.as_str());
            let desc = meta.map(|m| m.description.as_str()).unwrap_or("");
            let provider = meta.map(|m| m.provider.as_str()).unwrap_or("plugin");

            let mut title_row = row![
                chip(format!("#{}", idx + 1), pal),
                text(name)
                    .size(13)
                    .font(FONT_SEMIBOLD)
                    .color(if entry.enabled {
                        pal.text
                    } else {
                        pal.text_muted
                    }),
            ]
            .spacing(8)
            .align_y(Alignment::Center);

            if provider != "builtin" {
                title_row = title_row.push(badge(provider, pal.accent));
            }
            if enabled_count <= 3 && Some(idx) == first_enabled_idx {
                title_row = title_row.push(badge("PRIMARY COL", pal.info));
            }

            let up_btn: Element<'a, ManagerAction> = if idx > 0 {
                styled_button(
                    "↑",
                    ButtonTone::Secondary,
                    pal,
                    ManagerAction::MoveLockMonitorModule {
                        target: target.clone(),
                        id: entry.id.clone(),
                        delta: -1,
                    },
                )
            } else {
                container(
                    text("↑")
                        .size(13)
                        .font(FONT_SEMIBOLD)
                        .color(with_alpha(pal.text_muted, 0.35))
                        .wrapping(text::Wrapping::None),
                )
                .padding(Padding::from([8, 14]))
                .into()
            };

            let down_btn: Element<'a, ManagerAction> = if idx + 1 < total {
                styled_button(
                    "↓",
                    ButtonTone::Secondary,
                    pal,
                    ManagerAction::MoveLockMonitorModule {
                        target: target.clone(),
                        id: entry.id.clone(),
                        delta: 1,
                    },
                )
            } else {
                container(
                    text("↓")
                        .size(13)
                        .font(FONT_SEMIBOLD)
                        .color(with_alpha(pal.text_muted, 0.35))
                        .wrapping(text::Wrapping::None),
                )
                .padding(Padding::from([8, 14]))
                .into()
            };

            let has_controls = provider != "builtin"
                && data
                    .plugins
                    .iter()
                    .any(|p| p.id == provider && !p.controls.is_empty());

            let mut mod_controls = Row::new().spacing(6).align_y(Alignment::Center);
            if has_controls && entry.enabled {
                mod_controls = mod_controls.push(styled_button(
                    "Input",
                    ButtonTone::Tinted(pal.accent),
                    pal,
                    ManagerAction::OpenPluginControls(provider.to_string()),
                ));
            }
            let mod_id = entry.id.clone();
            let toggle_target = target.clone();
            mod_controls = mod_controls
                .push(up_btn)
                .push(down_btn)
                .push(space().width(4))
                .push(styled_toggler(entry.enabled, pal, move |val| {
                    ManagerAction::ToggleLockMonitorModule {
                        target: toggle_target.clone(),
                        id: mod_id.clone(),
                        enabled: val,
                    }
                }));

            let item = container(
                row![
                    column![
                        title_row,
                        text(desc).size(11.5).color(if entry.enabled {
                            pal.text_secondary
                        } else {
                            pal.text_muted
                        }),
                    ]
                    .spacing(3)
                    .width(Length::Fill),
                    mod_controls,
                ]
                .spacing(12)
                .align_y(Alignment::Center)
                .width(Length::Fill),
            )
            .padding(Padding::from([10, 12]))
            .width(Length::Fill)
            .style(move |_| container::Style {
                background: Some(
                    if entry.enabled {
                        with_alpha(pal.elevated, 0.62)
                    } else {
                        with_alpha(pal.elevated, 0.25)
                    }
                    .into(),
                ),
                border: Border {
                    color: if entry.enabled {
                        pal.border_subtle
                    } else {
                        with_alpha(pal.border_subtle, 0.5)
                    },
                    width: 1.0,
                    radius: 10.0.into(),
                },
                ..Default::default()
            });

            rows = rows.push(item);
        }

        body = body.push(rows);
    } else {
        body = body.push(
            text("Replaces this display with one dedicated full-screen preset. Switch back to Modular anytime to compose multiple modules together.")
                .size(12)
                .color(pal.text_muted),
        );

        let mut list = Column::new().spacing(8).width(Length::Fill);
        for l in standalone_layouts {
            let is_active = l.id == active_layout_id;
            let has_controls = l.provider != "builtin"
                && data
                    .plugins
                    .iter()
                    .any(|p| p.id == l.provider && !p.controls.is_empty());

            let select_btn = button(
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
            .on_press(ManagerAction::SetLockMonitorLayout {
                target: target.clone(),
                layout_id: l.id.clone(),
            });

            if is_active && has_controls {
                list = list.push(
                    row![
                        select_btn,
                        styled_button(
                            "Input",
                            ButtonTone::Tinted(pal.accent),
                            pal,
                            ManagerAction::OpenPluginControls(l.provider.clone()),
                        ),
                    ]
                    .spacing(8)
                    .align_y(Alignment::Center)
                    .width(Length::Fill),
                );
            } else {
                list = list.push(select_btn);
            }
        }
        body = body.push(list);
    }

    card(body.into(), pal, 18.0)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn form_state_initializes_and_syncs_screen_care_and_behavior_from_config() {
        let initial_toml = r#"
[general]
headline = "INITIAL HEADLINE"
idle_auto_lock_secs = 600
lock_hotkey = "Ctrl+Alt+L"

[display]
screen_care_mode = "soft_blackout"
blackout_after_mins = 5
pulse_interval_mins = 10
pulse_duration_secs = 120
"#;
        let cfg: VeilConfig = toml::from_str(initial_toml).expect("parse initial config");
        let mut form = ManagerFormState::from_config(&cfg);
        assert_eq!(form.headline_input, "INITIAL HEADLINE");
        assert_eq!(form.idle_mins_input, "10");
        assert_eq!(form.blackout_mins_input, "5");
        assert_eq!(form.pulse_interval_mins_input, "10");
        assert_eq!(form.pulse_duration_secs_input, "120");

        // Navigate away and reload an externally edited config.toml -> all 8 form fields must
        // update while preserving UI navigation state.
        form.tab = ManagerTab::Surfaces;
        form.surface_sub = SurfaceSubTab::Lock;
        form.lock_monitor_target = LockMonitorTarget::SecondaryDefault;

        let reloaded_toml = r#"
[general]
headline = "UPDATED HEADLINE"
idle_auto_lock_secs = 900
lock_hotkey = "Ctrl+Shift+L"
hud_hotkey = "Ctrl+Shift+H"
desktop_hotkey = "Ctrl+Shift+D"

[display]
screen_care_mode = "soft_blackout"
blackout_after_mins = 12
pulse_interval_mins = 15
pulse_duration_secs = 45
"#;
        let reloaded: VeilConfig = toml::from_str(reloaded_toml).expect("parse reloaded config");
        form.sync_from_config(&reloaded);

        assert_eq!(form.headline_input, "UPDATED HEADLINE");
        assert_eq!(form.idle_mins_input, "15");
        assert_eq!(form.lock_hotkey_input, "Ctrl+Shift+L");
        assert_eq!(form.hud_hotkey_input, "Ctrl+Shift+H");
        assert_eq!(form.desktop_hotkey_input, "Ctrl+Shift+D");
        assert_eq!(form.blackout_mins_input, "12");
        assert_eq!(form.pulse_interval_mins_input, "15");
        assert_eq!(form.pulse_duration_secs_input, "45");
        assert_eq!(form.tab, ManagerTab::Surfaces);
        assert_eq!(
            form.lock_monitor_target,
            LockMonitorTarget::SecondaryDefault
        );
    }
}
