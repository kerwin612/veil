//! Interactive Veil Control Center (Main Window GUI) built on the two core
//! Veil surface primitives (`Lock Screen` | `Panels`), dedicated `Appearance`
//! theme gallery, Plugin & permission grant manager, Security & Hotkeys, and Activity Log.

use crate::design::{
    ButtonTone, FONT_BOLD, FONT_MONO, FONT_MONO_SEMIBOLD, FONT_SEMIBOLD, FONT_UI, Palette, badge,
    card, card_shadow, chip, close_icon, hairline, hotkey_keycaps, lighten, mix, permission_chip,
    setting_row, status_dot, styled_button, styled_input, styled_password_input, styled_scrollable,
    styled_scrollable_with_id, styled_slider, styled_toggler, to_color, veil_logo, with_alpha,
};
use chrono::Local;
use iced::widget::{
    Column, Row, button, column, container, mouse_area, progress_bar, row, space, stack, text,
};
use iced::{Alignment, Border, Color, Element, Length, Padding, Shadow, Vector};
use std::collections::HashMap;
use veil_core::{
    BUILTIN_LOCK_DEFAULT, BUILTIN_PANEL_DEFAULT, RdpSessionPolicy, ScreenCareMode,
    SurfaceModuleConfig, VeilConfig, VeilTheme,
};
use veil_platform::{MonitorRect, PermissionKind, PlatformPermissionStatus};
use veil_protocol::{
    ActiveLayoutsDto, AgentStatus, DashboardSnapshot, HotkeyStatusDto, LayoutSummaryDto, LockMode,
    LogLevel, ModuleSummaryDto, MonitorRole, OverlaySummaryDto, PanelPromoteTrigger,
    PanelRuntimeDto, PanelVisibility, PanelZOrder, PluginActionKind, PluginControlDecl,
    PluginFieldKind, PluginPermission, PluginState, PluginStatusDto, SurfaceKind,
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
    Panels,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ScopeField {
    Title,
    Namespace,
    KeyFilter,
    AgentSource,
    AgentIdPrefix,
    AgentTag,
    WidgetIdPrefix,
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
    SetLockOpacity(f32),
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
    SetPluginGrant {
        plugin_id: String,
        permission: PluginPermission,
        granted: bool,
    },
    SelectPanel(String),
    OpenPanelSettings(Option<String>),
    CreatePanel,
    DeletePanel(String),
    DismissAllEphemeralPanels,
    PersistEphemeralPanel(String),
    PanelTitleChanged(String),
    SavePanelTitle(String),
    TogglePanelEnabled(String, bool),
    TogglePanelEdit(String),
    ResetPanelBounds(String),
    CapturePanel(String),
    SetPanelZOrder(String, PanelZOrder),
    SetPanelVisibility(String, PanelVisibility),
    TogglePanelPromoteTrigger(String, PanelPromoteTrigger),
    SetPanelDemoteSecs(String, u64),
    PanelHotkeyChanged(String),
    SavePanelHotkey(String),
    SetPanelOpacity(String, f32),
    TogglePanelClickThrough(String, bool),
    TogglePanelCaptureExcluded(String, bool),
    TogglePanelAllowPluginControl(String, bool),
    SetPanelLayout(String, String),
    TogglePanelModule {
        panel_id: String,
        index: usize,
        enabled: bool,
    },
    MovePanelModule {
        panel_id: String,
        index: usize,
        delta: i32,
    },
    DuplicatePanelModule {
        panel_id: String,
        index: usize,
    },
    RemovePanelModule {
        panel_id: String,
        index: usize,
    },
    AddPanelModule {
        panel_id: String,
        module_id: String,
    },
    TogglePanelModuleScopeEditor(usize),
    UpdatePanelModuleScope {
        panel_id: String,
        index: usize,
        field: ScopeField,
        value: String,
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
    SetRdpSessionPolicy(RdpSessionPolicy),
    DisarmRdpSuspendedLock,
    PasswordCurrentChanged(String),
    PasswordInputChanged(String),
    PasswordConfirmChanged(String),
    ToggleShowCurrentPassword,
    ToggleShowNewPassword,
    ToggleShowConfirmPassword,
    SavePassword,
    LockHotkeyChanged(String),
    PanelsHotkeyChanged(String),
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
    RequestPermission(PermissionKind),
    ResetPermissions,
    RecheckPermissions,
    DismissNotice,
    Noop,
}

pub struct ManagerFormState {
    pub tab: ManagerTab,
    pub surface_sub: SurfaceSubTab,
    pub lock_monitor_target: LockMonitorTarget,
    pub selected_panel_id: String,
    pub panel_title_input: String,
    pub panel_hotkey_input: String,
    pub expanded_panel_module_scope: Option<usize>,
    pub password_current: String,
    pub password_input: String,
    pub password_confirm: String,
    pub show_password_current: bool,
    pub show_password_input: bool,
    pub show_password_confirm: bool,
    pub lock_hotkey_input: String,
    pub panels_hotkey_input: String,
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
            selected_panel_id: cfg
                .surfaces
                .normalized_panels()
                .first()
                .map(|p| p.id.clone())
                .unwrap_or_else(|| "panel-1".into()),
            panel_title_input: cfg
                .surfaces
                .normalized_panels()
                .first()
                .map(|p| p.title.clone())
                .unwrap_or_else(|| "Panel 1".into()),
            panel_hotkey_input: cfg
                .surfaces
                .normalized_panels()
                .first()
                .and_then(|p| p.hotkey.clone())
                .unwrap_or_default(),
            expanded_panel_module_scope: None,
            password_current: String::new(),
            password_input: String::new(),
            password_confirm: String::new(),
            show_password_current: false,
            show_password_input: false,
            show_password_confirm: false,
            lock_hotkey_input: cfg.general.lock_hotkey.clone(),
            panels_hotkey_input: cfg.general.panels_hotkey.clone(),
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
        self.panels_hotkey_input = cfg.general.panels_hotkey.clone();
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
    pub panels: &'a [PanelRuntimeDto],
    pub plugins: &'a [PluginStatusDto],
    pub hotkey_status: &'a HotkeyStatusDto,
    pub permissions: &'a PlatformPermissionStatus,
    pub has_demo_data: bool,
    pub config_path: &'a str,
}

pub fn manager_scroll_id() -> iced::widget::Id {
    iced::widget::Id::new("veil-manager-scroll")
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

    let scroll_pane = styled_scrollable_with_id(
        container(main_body).padding(Padding {
            top: 18.0,
            right: 16.0,
            bottom: 18.0,
            left: 16.0,
        }),
        pal,
        manager_scroll_id(),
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
                right: 18.0,
                bottom: 16.0,
                left: 18.0,
            })
            .into()
    } else {
        space().width(0).height(0).into()
    };

    let main_pane = stack![
        container(scroll_pane)
            .padding(Padding {
                top: 0.0,
                right: 2.0,
                bottom: 0.0,
                left: 0.0,
            })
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
            text(
                if data.snapshot.status.capabilities.ghost_capture_exclusion {
                    "Ghost Surface Runtime"
                } else {
                    "Agent Command Center"
                },
            )
            .size(11)
            .color(pal.text_muted),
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
                .font(if active { FONT_SEMIBOLD } else { FONT_UI })
                .line_height(text::LineHeight::Relative(1.15))
                .align_y(iced::alignment::Vertical::Center)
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
                .line_height(text::LineHeight::Relative(1.15))
                .align_y(iced::alignment::Vertical::Center)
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

    let sidebar_card = container(col)
        .height(Length::Fill)
        .style(move |_| container::Style {
            background: Some(if pal.is_light {
                pal.surface.into()
            } else {
                pal.sidebar.into()
            }),
            border: Border {
                color: pal.border_subtle,
                width: 1.0,
                radius: pal.radius.into(),
            },
            shadow: card_shadow(pal),
            ..Default::default()
        });

    container(sidebar_card)
        .height(Length::Fill)
        .padding(Padding {
            top: 14.0,
            right: 0.0,
            bottom: 14.0,
            left: 14.0,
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

    let caps = &data.snapshot.status.capabilities;
    let security_lock_os = caps.ghost_capture_exclusion;
    let header = row![
        column![
            text("Overview").size(24).font(FONT_BOLD).color(pal.text),
            text(if security_lock_os {
                "Control desktop surfaces, monitor AI agents & hardware, and preview lock layouts."
            } else {
                "Control desktop panels, monitor AI agents & hardware, and launch Ambient Display or native OS Lock."
            })
            .size(13)
            .color(pal.text_muted),
        ]
        .spacing(4)
        .width(Length::Fill),
        row![
            demo_btn,
            styled_button(
                if security_lock_os {
                    "Safe Preview Lock"
                } else {
                    "Ambient Preview"
                },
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

    let display_count_label = if data.monitors.len() == 1 {
        "1 display".to_string()
    } else {
        format!("{} displays", data.monitors.len().max(1))
    };
    let lock_status_color = if !security_lock_os {
        pal.success
    } else if status.rdp_lock_suspended {
        pal.accent
    } else if !password_set || !data.permissions.all_granted {
        pal.warn
    } else {
        pal.success
    };
    let lock_status_label = if !security_lock_os {
        "Zero-Permission Ready"
    } else if status.rdp_lock_suspended {
        "RDP Yielded"
    } else if !password_set {
        "Set Password First"
    } else if !data.permissions.all_granted {
        "Permission Required"
    } else {
        "Ready"
    };
    let banner_title = if security_lock_os {
        "Lock Screen"
    } else {
        "Ambient Status Display"
    };

    let banner_actions: Element<'a, ManagerAction> = if !security_lock_os {
        row![
            styled_button(
                "Configure",
                ButtonTone::Ghost,
                pal,
                ManagerAction::SelectTab(ManagerTab::Surfaces),
            ),
            styled_button(
                "Enter Display",
                ButtonTone::Primary,
                pal,
                ManagerAction::EngageRealLock(LockMode::Strict),
            ),
        ]
        .spacing(8)
        .align_y(Alignment::Center)
        .into()
    } else {
        let lock_cta = if status.rdp_lock_suspended {
            styled_button(
                "Unlock & Disarm",
                ButtonTone::Tinted(pal.warn),
                pal,
                ManagerAction::DisarmRdpSuspendedLock,
            )
        } else if !password_set {
            styled_button(
                "Set Password →",
                ButtonTone::Tinted(pal.warn),
                pal,
                ManagerAction::SelectTab(ManagerTab::Security),
            )
        } else if !data.permissions.all_granted {
            styled_button(
                "Grant Permissions →",
                ButtonTone::Tinted(pal.warn),
                pal,
                ManagerAction::RequestPermission(PermissionKind::AllMissing),
            )
        } else {
            styled_button(
                "Engage Lock",
                ButtonTone::Tinted(pal.warn),
                pal,
                ManagerAction::EngageRealLock(LockMode::Ghost),
            )
        };
        row![
            styled_button(
                "Configure",
                ButtonTone::Ghost,
                pal,
                ManagerAction::SelectTab(ManagerTab::Surfaces),
            ),
            lock_cta,
        ]
        .spacing(8)
        .align_y(Alignment::Center)
        .into()
    };

    let lock_banner = card(
        row![
            column![
                row![
                    status_dot(lock_status_color, 8.0),
                    text(banner_title)
                        .size(15)
                        .font(FONT_BOLD)
                        .color(pal.text)
                        .wrapping(text::Wrapping::None),
                    badge(lock_status_label, lock_status_color),
                    chip(display_count_label, pal),
                ]
                .spacing(8)
                .align_y(Alignment::Center),
                row![
                    text("Layout").size(11).color(pal.text_muted),
                    chip(&data.active_layouts.lock_primary, pal),
                    space().width(Length::Fixed(10.0)),
                    text("Hotkey").size(11).color(pal.text_muted),
                    hotkey_keycaps(&data.config.general.lock_hotkey, pal),
                ]
                .spacing(6)
                .align_y(Alignment::Center),
            ]
            .spacing(8)
            .width(Length::Fill),
            banner_actions,
        ]
        .spacing(16)
        .align_y(Alignment::Center)
        .width(Length::Fill)
        .into(),
        pal,
        16.0,
    );

    let visible_panel_count = data.panels.iter().filter(|p| p.visible).count();
    let panels_status_color = if visible_panel_count > 0 {
        pal.accent
    } else {
        pal.text_muted
    };
    let mut panel_rows = Column::new().spacing(8).width(Length::Fill);
    if data.panels.is_empty() {
        panel_rows = panel_rows.push(
            container(
                column![
                    text("No panels configured yet")
                        .size(13)
                        .font(FONT_SEMIBOLD)
                        .color(pal.text_secondary),
                    text(
                        "Click `+ New Panel` above to create an unlocked desktop or floating panel."
                    )
                    .size(12)
                    .color(pal.text_muted),
                ]
                .spacing(4)
                .align_x(Alignment::Center),
            )
            .padding(16)
            .width(Length::Fill)
            .center_x(Length::Fill),
        );
    } else {
        for p in data.panels.iter().take(6) {
            let dot_col = if p.editable || p.temporary_z_remaining_secs.is_some() {
                pal.warn
            } else if p.visible {
                pal.success
            } else {
                pal.text_muted
            };
            let pid_toggle = p.spec.id.clone();
            let pid_edit = p.spec.id.clone();
            let pid_open = p.spec.id.clone();
            let mut meta_row = Row::new()
                .spacing(8)
                .align_y(Alignment::Center)
                .width(Length::Fill)
                .push(status_dot(dot_col, 7.0))
                .push(
                    text(p.spec.title.as_str())
                        .size(13)
                        .font(FONT_SEMIBOLD)
                        .color(pal.text)
                        .wrapping(text::Wrapping::None),
                )
                .push(chip(p.effective_z.label(), pal));
            if p.spec.visibility == PanelVisibility::OnActivity {
                meta_row = meta_row.push(badge("AUTO", pal.info));
            }
            if p.spec.ephemeral {
                meta_row = meta_row.push(badge("EPHEMERAL", pal.info));
            }
            if let Some(hk) = p.spec.hotkey.as_deref()
                && !hk.is_empty()
            {
                meta_row = meta_row.push(hotkey_keycaps(hk, pal));
            }
            if let Some(rem) = p.temporary_z_remaining_secs {
                meta_row = meta_row.push(badge(format!("PROMOTED {rem}s"), pal.warn));
            }
            meta_row = meta_row
                .push(space().width(Length::Fill))
                .push(styled_button(
                    if p.spec.enabled { "Hide" } else { "Show" },
                    if p.spec.enabled {
                        ButtonTone::Secondary
                    } else {
                        ButtonTone::Tinted(pal.accent)
                    },
                    pal,
                    ManagerAction::TogglePanelEnabled(pid_toggle, !p.spec.enabled),
                ))
                .push(styled_button(
                    if p.editable { "Pin" } else { "Move/Size" },
                    if p.editable {
                        ButtonTone::Primary
                    } else {
                        ButtonTone::Ghost
                    },
                    pal,
                    ManagerAction::TogglePanelEdit(pid_edit),
                ))
                .push(styled_button(
                    "Edit",
                    ButtonTone::Ghost,
                    pal,
                    ManagerAction::OpenPanelSettings(Some(pid_open)),
                ));

            panel_rows = panel_rows.push(
                container(meta_row)
                    .padding(Padding::from([8, 10]))
                    .width(Length::Fill)
                    .style(move |_| container::Style {
                        background: Some(with_alpha(pal.elevated, 0.55).into()),
                        border: Border {
                            color: pal.border_subtle,
                            width: 1.0,
                            radius: 9.0.into(),
                        },
                        ..Default::default()
                    }),
            );
        }
        if data.panels.len() > 6 {
            panel_rows = panel_rows.push(
                text(format!(
                    "+ {} more panels — open Manage to configure all instances.",
                    data.panels.len() - 6
                ))
                .size(11)
                .color(pal.text_muted),
            );
        }
    }

    let panels_card = card(
        column![
            row![
                status_dot(panels_status_color, 8.0),
                text("Panels")
                    .size(15)
                    .font(FONT_BOLD)
                    .color(pal.text)
                    .wrapping(text::Wrapping::None),
                text(format!(
                    "{visible_panel_count} visible · {} total",
                    data.panels.len()
                ))
                .size(12)
                .font(FONT_SEMIBOLD)
                .color(panels_status_color),
                space().width(Length::Fixed(8.0)),
                hotkey_keycaps(&data.config.general.panels_hotkey, pal),
                space().width(Length::Fill),
                styled_button(
                    "Manage",
                    ButtonTone::Ghost,
                    pal,
                    ManagerAction::OpenPanelSettings(None),
                ),
                styled_button(
                    "+ New Panel",
                    ButtonTone::Tinted(pal.accent),
                    pal,
                    ManagerAction::CreatePanel,
                ),
            ]
            .spacing(8)
            .align_y(Alignment::Center)
            .width(Length::Fill),
            panel_rows,
        ]
        .spacing(12)
        .width(Length::Fill)
        .into(),
        pal,
        18.0,
    );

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

    let mut page = Column::new().spacing(16).width(Length::Fill).push(header);

    if !data.permissions.all_granted {
        let ax_ok = data.permissions.accessibility_granted;
        let im_ok = data.permissions.input_monitoring_granted;

        let perm_row = |title: &'static str,
                        desc: &'static str,
                        granted: bool,
                        btn_label: &'static str,
                        kind: PermissionKind| {
            let dot_col = if granted { pal.success } else { pal.warn };
            let mut r = row![
                status_dot(dot_col, 7.0),
                column![
                    row![
                        text(title)
                            .size(13)
                            .font(FONT_SEMIBOLD)
                            .color(pal.text)
                            .wrapping(text::Wrapping::None),
                        badge(if granted { "Granted" } else { "Required" }, dot_col),
                    ]
                    .spacing(8)
                    .align_y(Alignment::Center),
                    text(desc).size(11.5).color(pal.text_muted),
                ]
                .spacing(2)
                .width(Length::Fill),
            ]
            .spacing(10)
            .align_y(Alignment::Center)
            .width(Length::Fill);

            if !granted {
                r = r.push(styled_button(
                    btn_label,
                    ButtonTone::Tinted(pal.warn),
                    pal,
                    ManagerAction::RequestPermission(kind),
                ));
            }
            container(r)
                .padding(Padding::from([10, 12]))
                .width(Length::Fill)
                .style(move |_| container::Style {
                    background: Some(with_alpha(pal.elevated, 0.55).into()),
                    border: Border {
                        color: if granted {
                            with_alpha(pal.success, 0.28)
                        } else {
                            with_alpha(pal.warn, 0.35)
                        },
                        width: 1.0,
                        radius: 10.0.into(),
                    },
                    ..Default::default()
                })
        };

        let perm_subtitle = data.permissions.guidance.as_deref().unwrap_or(
            "Approve Veil in System Settings → Privacy & Security so the full-screen Lock Screen can intercept keyboard/mouse input while keeping your Mac awake for background AI coding agents.",
        );
        let perm_card = container(
            column![
                row![
                    status_dot(pal.warn, 8.0),
                    text("System Permissions Required for Lock Screen")
                        .size(14)
                        .font(FONT_BOLD)
                        .color(pal.text),
                    space().width(Length::Fill),
                    styled_button(
                        "Reset Stale Entry",
                        ButtonTone::Secondary,
                        pal,
                        ManagerAction::ResetPermissions,
                    ),
                    styled_button(
                        "Re-check",
                        ButtonTone::Ghost,
                        pal,
                        ManagerAction::RecheckPermissions,
                    ),
                ]
                .spacing(8)
                .align_y(Alignment::Center)
                .width(Length::Fill),
                text(perm_subtitle)
                .size(12)
                .color(pal.text_secondary),
                perm_row(
                    "Accessibility",
                    "Allows Veil to intercept keyboard/mouse input and protect full-screen Lock windows.",
                    ax_ok,
                    "Grant Accessibility",
                    PermissionKind::Accessibility,
                ),
                perm_row(
                    "Input Monitoring",
                    "Allows Veil to capture unlock keystrokes cleanly without leaking them to background apps.",
                    im_ok,
                    "Grant Input Monitoring",
                    PermissionKind::InputMonitoring,
                ),
                text(
                    "Already toggled ON in System Settings? Click `Reset Stale Entry` to clear cached signatures from earlier builds, then approve Veil again. Status refreshes automatically."
                )
                .size(11)
                .color(pal.text_muted),
            ]
            .spacing(10)
            .width(Length::Fill),
        )
        .padding(16.0)
        .width(Length::Fill)
        .style(move |_| container::Style {
            background: Some(mix(pal.surface, pal.warn, if pal.is_light { 0.05 } else { 0.08 }).into()),
            border: Border {
                color: with_alpha(pal.warn, 0.45),
                width: 1.0,
                radius: pal.radius.into(),
            },
            shadow: card_shadow(pal),
            ..Default::default()
        });

        page = page.push(perm_card);
    }

    page.push(lock_banner)
        .push(kpis)
        .push(panels_card)
        .push(feed_card)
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

    // 2-Way Binary Convergence Bar: Lock Screen / Ambient Display + Unified Multi-Instance Panels
    let primary_surface_label = if data.snapshot.status.capabilities.ghost_capture_exclusion {
        "Lock Screen"
    } else {
        "Ambient Display"
    };
    let subtabs = [
        (SurfaceSubTab::Lock, primary_surface_label),
        (SurfaceSubTab::Panels, "Panels"),
    ];
    let mut seg = Row::new().spacing(6);
    for (sub, label) in subtabs {
        let active = data.form.surface_sub == sub;
        seg = seg.push(
            button(
                container(
                    text(label)
                        .size(13)
                        .font(if active { FONT_SEMIBOLD } else { FONT_UI })
                        .line_height(text::LineHeight::Relative(1.15))
                        .align_y(iced::alignment::Vertical::Center)
                        .color(if active { pal.text } else { pal.text_secondary })
                        .wrapping(text::Wrapping::None),
                )
                .align_y(Alignment::Center),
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
        SurfaceSubTab::Panels => render_surface_panels_tab(data, pal),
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

    let security_lock_os = data.snapshot.status.capabilities.ghost_capture_exclusion;
    let behavior_card = card(
        column![
            text(if security_lock_os {
                "LOCK BEHAVIOR"
            } else {
                "AMBIENT DISPLAY BEHAVIOR"
            })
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
                text(if security_lock_os {
                    "Idle Auto-Lock (min)"
                } else {
                    "Idle Auto-Display (min)"
                })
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
            if security_lock_os
                && data.config.general.idle_auto_lock_secs > 0
                && data.config.security.password_hash.is_none()
            {
                text("Note: Set a lock password in the Security tab first — Idle Auto-Lock requires a password.")
                    .size(12)
                    .color(pal.warn)
            } else if security_lock_os {
                text("Automatically engages Veil Lock after no mouse/keyboard input for the chosen duration (0 = disabled).")
                    .size(12)
                    .color(pal.text_muted)
            } else {
                text("Automatically launches the full-screen Ambient Status Display after no input for the chosen duration (press Esc to exit; 0 = disabled).")
                    .size(12)
                    .color(pal.text_muted)
            },
            row![
                styled_button(
                    if security_lock_os {
                        "Save Lock Settings"
                    } else {
                        "Save Display Settings"
                    },
                    ButtonTone::Secondary,
                    pal,
                    ManagerAction::SaveLockBehavior,
                ),
                text(if security_lock_os {
                    "Applies immediately to the next lock screen or preview."
                } else {
                    "Applies immediately to the next Ambient Display or preview."
                })
                .size(12)
                .color(pal.text_muted)
                .width(Length::Fill),
            ]
            .spacing(12)
            .align_y(Alignment::Center),
            hairline(pal),
            row![
                text(if security_lock_os {
                    "Shield Opacity"
                } else {
                    "Display Opacity"
                })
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

    let security_lock_os = data.snapshot.status.capabilities.ghost_capture_exclusion;
    let mut body = Column::new()
        .spacing(10)
        .push(
            row![
                text(if security_lock_os {
                    "SPATIAL LOCK OVERLAYS"
                } else {
                    "SPATIAL DISPLAY OVERLAYS"
                })
                .size(11)
                .font(FONT_SEMIBOLD)
                .color(pal.text_muted),
                chip(
                    if active_count > 0 {
                        if security_lock_os {
                            format!("{active_count} active · Remote-Invisible")
                        } else {
                            format!("{active_count} active")
                        }
                    } else if security_lock_os {
                        "Optional · WDA Ghost Layer".into()
                    } else {
                        "Optional · Full-Screen Layer".into()
                    },
                    pal,
                ),
            ]
            .spacing(8)
            .align_y(Alignment::Center),
        )
        .push(
            text(if security_lock_os {
                "Full-screen transparent plugin effects (pointer companions, card-reactive halos, trails) rendered above any Lock layout on the physical monitor — 100% invisible to Remote Desktop & Computer-Use agents."
            } else {
                "Full-screen transparent plugin effects (pointer companions, card-reactive halos, trails) rendered above your Ambient Status Display."
            })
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

fn render_surface_panels_tab<'a>(
    data: &ManagerViewData<'a>,
    pal: Palette,
) -> Element<'a, ManagerAction> {
    let mut selector_row = Row::new().spacing(8).align_y(Alignment::Center);
    for p in data.panels {
        let active = p.spec.id == data.form.selected_panel_id;
        let dot_color = if p.temporary_z_remaining_secs.is_some() {
            pal.warn
        } else if p.visible {
            pal.success
        } else {
            pal.text_muted
        };
        let pid = p.spec.id.clone();
        let mut pill_row = row![
            status_dot(dot_color, 7.0),
            text(p.spec.title.as_str())
                .size(12)
                .font(if active { FONT_SEMIBOLD } else { FONT_UI })
                .line_height(text::LineHeight::Relative(1.15))
                .align_y(iced::alignment::Vertical::Center)
                .color(if active { pal.text } else { pal.text_secondary })
                .wrapping(text::Wrapping::None),
        ]
        .spacing(6)
        .align_y(Alignment::Center);
        if p.spec.ephemeral {
            pill_row = pill_row.push(badge("TEMP", pal.warn));
        }
        selector_row = selector_row.push(
            button(pill_row)
                .padding(Padding::from([7, 12]))
                .style(move |_t, status| {
                    let bg = if active {
                        with_alpha(pal.accent, 0.22)
                    } else if matches!(status, button::Status::Hovered) {
                        pal.elevated
                    } else {
                        pal.input_bg
                    };
                    button::Style {
                        background: Some(bg.into()),
                        text_color: pal.text,
                        border: Border {
                            color: if active {
                                with_alpha(pal.accent, 0.65)
                            } else {
                                pal.border_subtle
                            },
                            width: 1.0,
                            radius: 8.0.into(),
                        },
                        ..Default::default()
                    }
                })
                .on_press(ManagerAction::SelectPanel(pid)),
        );
    }

    let ephemeral_count = data.panels.iter().filter(|p| p.spec.ephemeral).count();
    let mut create_row = row![
        text(format!(
            "PANEL INSTANCES ({} / {})",
            data.panels.len(),
            data.config.surfaces.effective_max_panels()
        ))
        .size(11)
        .font(FONT_SEMIBOLD)
        .color(pal.text_muted),
        space().width(Length::Fill),
    ]
    .spacing(8)
    .align_y(Alignment::Center)
    .width(Length::Fill);
    if ephemeral_count > 0 {
        create_row = create_row.push(styled_button(
            format!("Dismiss Temporary ({ephemeral_count})"),
            ButtonTone::Danger,
            pal,
            ManagerAction::DismissAllEphemeralPanels,
        ));
    }
    create_row = create_row.push(styled_button(
        "+ New Panel",
        ButtonTone::Primary,
        pal,
        ManagerAction::CreatePanel,
    ));

    let selector_card = card(
        column![
            create_row,
            styled_scrollable(container(selector_row).padding(Padding::from([2, 0])), pal),
        ]
        .spacing(10)
        .into(),
        pal,
        14.0,
    );

    let Some(panel) = data
        .panels
        .iter()
        .find(|p| p.spec.id == data.form.selected_panel_id)
        .or_else(|| data.panels.first())
    else {
        return column![
            selector_card,
            card(
                text("No panels yet — click `+ New Panel` above to create one.")
                    .size(13)
                    .color(pal.text_muted)
                    .into(),
                pal,
                18.0
            )
        ]
        .spacing(16)
        .width(Length::Fill)
        .into();
    };

    let spec = &panel.spec;
    let pid = spec.id.clone();
    let opacity_pct = (spec.opacity * 100.0).round() as u32;
    let bounds_label = match (spec.x, spec.y) {
        (Some(x), Some(y)) => format!("{} × {} @ ({}, {})", spec.width, spec.height, x, y),
        _ => format!("{} × {} ({:?})", spec.width, spec.height, spec.anchor),
    };

    let live_badge_text = if let Some(rem) = panel.temporary_z_remaining_secs {
        format!(
            "PROMOTED {} · {rem}s",
            panel.effective_z.label().to_uppercase()
        )
    } else if panel.visible {
        format!("VISIBLE · {}", panel.effective_z.label().to_uppercase())
    } else if spec.visibility == PanelVisibility::OnActivity && spec.enabled {
        "ARMED · WAITING FOR ACTIVITY".into()
    } else {
        "HIDDEN".into()
    };
    let live_badge_col = if panel.temporary_z_remaining_secs.is_some() {
        pal.warn
    } else if panel.visible {
        pal.success
    } else {
        pal.text_muted
    };

    let pid_title_save = pid.clone();
    let pid_cap = pid.clone();
    let pid_edit = pid.clone();
    let pid_reset = pid.clone();
    let pid_del = pid.clone();

    let mut action_btns = Row::new()
        .spacing(8)
        .align_y(Alignment::Center)
        .width(Length::Fill);
    action_btns = action_btns
        .push(styled_button(
            if panel.editable {
                "Pin & Save Position"
            } else {
                "Unlock to Drag / Resize"
            },
            if panel.editable {
                ButtonTone::Primary
            } else {
                ButtonTone::Tinted(pal.accent)
            },
            pal,
            ManagerAction::TogglePanelEdit(pid_edit),
        ))
        .push(styled_button(
            "Reset Bounds",
            ButtonTone::Ghost,
            pal,
            ManagerAction::ResetPanelBounds(pid_reset),
        ))
        .push(styled_button(
            "Capture",
            ButtonTone::Secondary,
            pal,
            ManagerAction::CapturePanel(pid_cap),
        ));
    if spec.ephemeral {
        action_btns = action_btns.push(styled_button(
            "Save as User Panel",
            ButtonTone::Tinted(pal.success),
            pal,
            ManagerAction::PersistEphemeralPanel(pid.clone()),
        ));
    }
    if spec.ephemeral || data.panels.len() > 1 {
        action_btns = action_btns
            .push(space().width(Length::Fill))
            .push(styled_button(
                if spec.ephemeral { "Dismiss" } else { "Delete" },
                ButtonTone::Danger,
                pal,
                ManagerAction::DeletePanel(pid_del),
            ));
    }

    let pid_en = pid.clone();
    let pid_op = pid.clone();
    let pid_ct = pid.clone();
    let pid_ce = pid.clone();
    let pid_pc = pid.clone();

    // Z-order segmented pills
    let mut z_row = Row::new().spacing(6).align_y(Alignment::Center);
    for z in [
        PanelZOrder::Topmost,
        PanelZOrder::Normal,
        PanelZOrder::Bottom,
    ] {
        let active = spec.base_z == z;
        let p_id = pid.clone();
        z_row = z_row.push(styled_button(
            z.label(),
            if active {
                ButtonTone::Primary
            } else {
                ButtonTone::Secondary
            },
            pal,
            ManagerAction::SetPanelZOrder(p_id, z),
        ));
    }

    // Visibility pills
    let mut vis_row = Row::new().spacing(6).align_y(Alignment::Center);
    for vis in [
        PanelVisibility::Manual,
        PanelVisibility::Always,
        PanelVisibility::OnActivity,
    ] {
        let active = spec.visibility == vis;
        let p_id = pid.clone();
        vis_row = vis_row.push(styled_button(
            vis.label(),
            if active {
                ButtonTone::Primary
            } else {
                ButtonTone::Secondary
            },
            pal,
            ManagerAction::SetPanelVisibility(p_id, vis),
        ));
    }

    // Auto-Promote trigger toggles
    let mut prom_row = Row::new().spacing(6).align_y(Alignment::Center);
    for (trig, label) in [
        (PanelPromoteTrigger::Attention, "Attention"),
        (PanelPromoteTrigger::Failed, "Failed"),
        (PanelPromoteTrigger::Spotlight, "Spotlight"),
        (PanelPromoteTrigger::AnyActivity, "Any Activity"),
    ] {
        let active = spec.promote_on.contains(&trig);
        let p_id = pid.clone();
        prom_row = prom_row.push(styled_button(
            label,
            if active {
                ButtonTone::Tinted(pal.warn)
            } else {
                ButtonTone::Ghost
            },
            pal,
            ManagerAction::TogglePanelPromoteTrigger(p_id, trig),
        ));
    }

    // Hold / Demote duration presets
    let mut hold_row = Row::new().spacing(6).align_y(Alignment::Center);
    for secs in [10u64, 15, 30, 60] {
        let active = spec.demote_after_secs == secs;
        let p_id = pid.clone();
        hold_row = hold_row.push(styled_button(
            format!("{secs}s"),
            if active {
                ButtonTone::Primary
            } else {
                ButtonTone::Secondary
            },
            pal,
            ManagerAction::SetPanelDemoteSecs(p_id, secs),
        ));
    }

    // Optional per-panel dedicated global hotkey input
    let pid_hk_save = pid.clone();
    let panel_hk_err = data.hotkey_status.panel_errors.get(&spec.id);
    let hk_badge = if let Some(err) = panel_hk_err {
        badge(err.as_str(), pal.danger)
    } else if spec.hotkey.is_some() {
        badge("ACTIVE", pal.success)
    } else {
        badge("NONE", pal.text_muted)
    };
    let hk_row = row![
        container(styled_input(
            "e.g. Ctrl+Alt+1 (optional)",
            &data.form.panel_hotkey_input,
            pal,
            false,
            ManagerAction::PanelHotkeyChanged,
        ))
        .width(Length::Fixed(180.0)),
        styled_button(
            "Apply",
            ButtonTone::Secondary,
            pal,
            ManagerAction::SavePanelHotkey(pid_hk_save),
        ),
        hk_badge,
    ]
    .spacing(8)
    .align_y(Alignment::Center);

    let mut header_badges = Row::new()
        .spacing(8)
        .align_y(Alignment::Center)
        .push(chip(format!("id: {}", spec.id), pal))
        .push(badge(live_badge_text, live_badge_col))
        .push(chip(bounds_label, pal));
    if spec.ephemeral {
        header_badges = header_badges.push(badge("EPHEMERAL", pal.info));
    }

    let panel_controls = card(
        column![
            row![
                container(styled_input(
                    "Panel Title",
                    &data.form.panel_title_input,
                    pal,
                    false,
                    ManagerAction::PanelTitleChanged,
                ))
                .width(Length::Fixed(210.0)),
                styled_button(
                    "Rename",
                    ButtonTone::Secondary,
                    pal,
                    ManagerAction::SavePanelTitle(pid_title_save),
                ),
                space().width(Length::Fill),
                header_badges,
            ]
            .spacing(8)
            .align_y(Alignment::Center)
            .width(Length::Fill),
            action_btns,
            hairline(pal),
            setting_row(
                "Enable Panel",
                "Show this panel (or arm it when Visibility is set to Auto on Activity).",
                styled_toggler(spec.enabled, pal, move |v| {
                    ManagerAction::TogglePanelEnabled(pid_en.clone(), v)
                }),
                pal,
            ),
            hairline(pal),
            setting_row(
                "Base Z-Order Layer",
                "Topmost floats above apps; Bottom sits quietly behind windows; Normal behaves like a regular window.",
                z_row.into(),
                pal,
            ),
            hairline(pal),
            setting_row(
                "Visibility Lifecycle",
                "Auto on Activity keeps the panel closed (0 GPU) until matching scoped Bus/agent data arrives.",
                vis_row.into(),
                pal,
            ),
            hairline(pal),
            setting_row(
                "Auto-Promote to Topmost On",
                "Temporarily floats a Bottom/Normal panel to Topmost without stealing focus when selected events hit.",
                prom_row.into(),
                pal,
            ),
            setting_row(
                "Hold / Demote Timeout",
                "Seconds to keep a promoted or Auto-on-Activity panel up after events settle.",
                hold_row.into(),
                pal,
            ),
            hairline(pal),
            setting_row(
                "Dedicated Hotkey",
                "Optional global shortcut to toggle just this panel (leave blank to use Toggle All Panels).",
                hk_row.into(),
                pal,
            ),
            hairline(pal),
            row![
                text("Live Glass Opacity")
                    .size(13)
                    .font(FONT_SEMIBOLD)
                    .color(pal.text)
                    .width(Length::Fixed(150.0)),
                styled_slider(0.45..=1.0, spec.opacity, 0.02, pal, move |v| {
                    ManagerAction::SetPanelOpacity(pid_op.clone(), v)
                }),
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
                "Mouse clicks pass straight through this panel to underlying windows (turn OFF for interactive buttons).",
                styled_toggler(spec.click_through, pal, move |v| {
                    ManagerAction::TogglePanelClickThrough(pid_ct.clone(), v)
                }),
                pal,
            ),
            hairline(pal),
            if data.snapshot.status.capabilities.platform == "windows" {
                setting_row(
                    "Hide from Screen Capture & Sharing",
                    "Excludes this panel from screenshots, OBS, and screen sharing (keep OFF to see it in Remote Desktop).",
                    styled_toggler(spec.capture_excluded, pal, move |v| {
                        ManagerAction::TogglePanelCaptureExcluded(pid_ce.clone(), v)
                    }),
                    pal,
                )
            } else {
                setting_row(
                    "Hide from Screen Capture & Sharing",
                    "Unavailable for floating Panels on macOS 15+ (ScreenCaptureKit) and Ubuntu — Ghost Lock on macOS uses Virtual Display isolation instead.",
                    badge("Windows Only", pal.text_muted),
                    pal,
                )
            },
            hairline(pal),
            setting_row(
                "Allow Plugin Orchestration",
                "Permits plugins that you explicitly granted `panel.control` / `panel.manage` to show, hide, move, or re-layer this panel.",
                styled_toggler(spec.allow_plugin_control, pal, move |v| {
                    ManagerAction::TogglePanelAllowPluginControl(pid_pc.clone(), v)
                }),
                pal,
            ),
        ]
        .spacing(12)
        .into(),
        pal,
        18.0,
    );

    // Clean Panel Layout Selector (every layout with `surface == SurfaceKind::Panel`)
    let is_composable = spec.layout == BUILTIN_PANEL_DEFAULT;
    let mut layout_row = Row::new().spacing(8).align_y(Alignment::Center);
    for l in data
        .layouts
        .iter()
        .filter(|l| l.surface == SurfaceKind::Panel)
    {
        let active = spec.layout == l.id;
        let p_id = pid.clone();
        let l_id = l.id.clone();
        layout_row = layout_row.push(styled_button(
            l.name.as_str(),
            if active {
                ButtonTone::Primary
            } else {
                ButtonTone::Secondary
            },
            pal,
            ManagerAction::SetPanelLayout(p_id, l_id),
        ));
    }

    // Scoped Modules Editor (supports duplicate mounts + fine-grained ModuleScope routing!)
    let mut mod_list = Column::new().spacing(8).width(Length::Fill);
    let mod_count = spec.modules.len();
    for (idx, entry) in spec.modules.iter().enumerate() {
        let mod_name = data
            .modules
            .iter()
            .find(|m| m.id == entry.id)
            .map(|m| m.name.as_str())
            .unwrap_or(entry.id.as_str());
        let has_scope = !entry.scope.is_empty();
        let is_expanded = data.form.expanded_panel_module_scope == Some(idx);

        let p_tog = pid.clone();
        let p_up = pid.clone();
        let p_dn = pid.clone();
        let p_dup = pid.clone();
        let p_rm = pid.clone();

        let mut scope_summary = String::new();
        if let Some(ns) = entry.scope.namespace.as_deref().filter(|s| !s.is_empty()) {
            scope_summary.push_str(&format!("ns={ns} "));
        }
        if let Some(kf) = entry.scope.key_filter.as_deref().filter(|s| !s.is_empty()) {
            scope_summary.push_str(&format!("key={kf} "));
        }
        if let Some(aid) = entry
            .scope
            .agent_id_prefix
            .as_deref()
            .filter(|s| !s.is_empty())
        {
            scope_summary.push_str(&format!("agent={aid} "));
        }
        if let Some(src) = entry
            .scope
            .agent_source
            .as_deref()
            .filter(|s| !s.is_empty())
        {
            scope_summary.push_str(&format!("src={src} "));
        }
        if let Some(tag) = entry.scope.agent_tag.as_deref().filter(|s| !s.is_empty()) {
            scope_summary.push_str(&format!("tag={tag} "));
        }
        if let Some(wid) = entry
            .scope
            .widget_id_prefix
            .as_deref()
            .filter(|s| !s.is_empty())
        {
            scope_summary.push_str(&format!("widget={wid} "));
        }

        let mut header_row = Row::new()
            .spacing(8)
            .align_y(Alignment::Center)
            .width(Length::Fill)
            .push(styled_toggler(entry.enabled, pal, move |v| {
                ManagerAction::TogglePanelModule {
                    panel_id: p_tog.clone(),
                    index: idx,
                    enabled: v,
                }
            }))
            .push(
                text(
                    entry
                        .scope
                        .title
                        .as_deref()
                        .filter(|s| !s.trim().is_empty())
                        .unwrap_or(mod_name),
                )
                .size(13)
                .font(FONT_SEMIBOLD)
                .color(pal.text),
            )
            .push(chip(entry.id.as_str(), pal));

        if has_scope && !scope_summary.is_empty() {
            header_row = header_row.push(badge(scope_summary.trim().to_string(), pal.info));
        }

        header_row = header_row
            .push(space().width(Length::Fill))
            .push(styled_button(
                if is_expanded { "Close Scope" } else { "Scope" },
                if has_scope || is_expanded {
                    ButtonTone::Tinted(pal.info)
                } else {
                    ButtonTone::Ghost
                },
                pal,
                ManagerAction::TogglePanelModuleScopeEditor(idx),
            ))
            .push(styled_button(
                "+ Dup",
                ButtonTone::Ghost,
                pal,
                ManagerAction::DuplicatePanelModule {
                    panel_id: p_dup,
                    index: idx,
                },
            ));
        if idx > 0 {
            header_row = header_row.push(styled_button(
                "Up",
                ButtonTone::Ghost,
                pal,
                ManagerAction::MovePanelModule {
                    panel_id: p_up,
                    index: idx,
                    delta: -1,
                },
            ));
        }
        if idx + 1 < mod_count {
            header_row = header_row.push(styled_button(
                "Down",
                ButtonTone::Ghost,
                pal,
                ManagerAction::MovePanelModule {
                    panel_id: p_dn,
                    index: idx,
                    delta: 1,
                },
            ));
        }
        header_row = header_row.push(styled_button(
            "×",
            ButtonTone::Danger,
            pal,
            ManagerAction::RemovePanelModule {
                panel_id: p_rm,
                index: idx,
            },
        ));

        let mut item_col = Column::new()
            .spacing(8)
            .width(Length::Fill)
            .push(header_row);

        if is_expanded {
            let make_field = |label: &'static str,
                              placeholder: &'static str,
                              current: Option<&str>,
                              field: ScopeField| {
                let p_f = pid.clone();
                row![
                    text(label)
                        .size(11)
                        .font(FONT_SEMIBOLD)
                        .color(pal.text_secondary)
                        .width(Length::Fixed(110.0)),
                    styled_input(placeholder, current.unwrap_or(""), pal, false, move |val| {
                        ManagerAction::UpdatePanelModuleScope {
                            panel_id: p_f.clone(),
                            index: idx,
                            field,
                            value: val,
                        }
                    },),
                ]
                .spacing(8)
                .align_y(Alignment::Center)
                .width(Length::Fill)
            };

            let scope_box = container(
                column![
                    text("MODULE SCOPE ROUTING (EMPTY = GLOBAL · SUPPORTS WILDCARDS LIKE `claude-*` OR `a*,b*`)")
                        .size(10)
                        .font(FONT_SEMIBOLD)
                        .color(pal.text_muted),
                    make_field("Title Override", "e.g. Claude Code Live", entry.scope.title.as_deref(), ScopeField::Title),
                    make_field("Namespace", "e.g. stage or notice", entry.scope.namespace.as_deref(), ScopeField::Namespace),
                    make_field("Key Filter", "e.g. claude-* or owner", entry.scope.key_filter.as_deref(), ScopeField::KeyFilter),
                    make_field("Agent Source", "e.g. claude-code", entry.scope.agent_source.as_deref(), ScopeField::AgentSource),
                    make_field("Agent ID Prefix", "e.g. claude- or agent1", entry.scope.agent_id_prefix.as_deref(), ScopeField::AgentIdPrefix),
                    make_field("Agent Tag", "e.g. prod or backend", entry.scope.agent_tag.as_deref(), ScopeField::AgentTag),
                    make_field("Widget Prefix", "e.g. cpu,mem or disk-*", entry.scope.widget_id_prefix.as_deref(), ScopeField::WidgetIdPrefix),
                ]
                .spacing(6),
            )
            .padding(12)
            .width(Length::Fill)
            .style(move |_| container::Style {
                background: Some(pal.input_bg.into()),
                border: Border {
                    color: with_alpha(pal.info, 0.35),
                    width: 1.0,
                    radius: 8.0.into(),
                },
                ..Default::default()
            });
            item_col = item_col.push(scope_box);
        }

        mod_list = mod_list.push(container(item_col).padding(10).width(Length::Fill).style(
            move |_| container::Style {
                background: Some(with_alpha(pal.elevated, 0.55).into()),
                border: Border {
                    color: pal.border_subtle,
                    width: 1.0,
                    radius: 8.0.into(),
                },
                ..Default::default()
            },
        ));
    }

    // Quick "+ Add Module" row from all registered builtin + plugin modules
    let mut add_mod_row = Row::new().spacing(6).align_y(Alignment::Center);
    for m in data.modules {
        let p_id = pid.clone();
        let m_id = m.id.clone();
        add_mod_row = add_mod_row.push(styled_button(
            format!("+ {}", m.name),
            ButtonTone::Ghost,
            pal,
            ManagerAction::AddPanelModule {
                panel_id: p_id,
                module_id: m_id,
            },
        ));
    }

    let mut content_col = column![
        text("LAYOUT & SCOPED MODULES")
            .size(11)
            .font(FONT_SEMIBOLD)
            .color(pal.text_muted),
        styled_scrollable(layout_row, pal),
        hairline(pal),
    ]
    .spacing(12);

    if is_composable {
        content_col = content_col
            .push(
                text("Mounted Modules (you can mount the same module multiple times with independent Scopes)")
                    .size(12)
                    .color(pal.text_secondary),
            )
            .push(mod_list)
            .push(styled_scrollable(add_mod_row, pal));
    } else {
        content_col = content_col.push(
            row![
                text("This panel uses a standalone plugin layout. Switch to Composable Panel (Modular) to mount and scope individual modules.")
                    .size(12)
                    .color(pal.text_muted)
                    .width(Length::Fill),
                styled_button(
                    "Use Composable Panel",
                    ButtonTone::Tinted(pal.accent),
                    pal,
                    ManagerAction::SetPanelLayout(pid.clone(), BUILTIN_PANEL_DEFAULT.into()),
                ),
            ]
            .spacing(12)
            .align_y(Alignment::Center)
            .width(Length::Fill),
        );
    }

    let content_card = card(content_col.into(), pal, 18.0);

    column![selector_card, panel_controls, content_card]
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
        SurfaceKind::Panel => {}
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
        text("Hot-reload color themes and typography preferences across Control Center, Lock Screen, and Panels.")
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
        (
            "daylight",
            "Daylight",
            "Airy alabaster paper with pure white cards & sapphire cobalt accents",
            VeilTheme::daylight(),
        ),
    ];
    let make_tile =
        |(id, label, desc, preset_theme): (&'static str, &'static str, &'static str, VeilTheme)| {
            let selected = data.theme.name.eq_ignore_ascii_case(id);
            let c1 = to_color(preset_theme.bg_primary_rgba());
            let c2 = to_color(preset_theme.bg_surface_rgba());
            let c3 = to_color(preset_theme.accent_rgba());
            let c4 = to_color(preset_theme.success_rgba());

            let swatch_dots = row![
                color_swatch(c1, pal),
                color_swatch(c2, pal),
                color_swatch(c3, pal),
                color_swatch(c4, pal),
            ]
            .spacing(6);

            button(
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
                    if pal.is_light {
                        mix(pal.elevated, pal.border, 0.25)
                    } else {
                        lighten(pal.elevated, 0.03)
                    }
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
            .on_press(ManagerAction::SetTheme(id.into()))
        };

    let mut tiles: Vec<_> = presets.into_iter().map(make_tile).collect();
    let row_b = row![tiles.remove(2), tiles.remove(2)]
        .spacing(14)
        .width(Length::Fill);
    let row_a = row![tiles.remove(0), tiles.remove(0)]
        .spacing(14)
        .width(Length::Fill);

    let theme_card = card(
        column![
            text("BUILT-IN THEMES")
                .size(11)
                .font(FONT_SEMIBOLD)
                .color(pal.text_muted),
            space().height(12),
            row_a,
            space().height(14),
            row_b,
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
                "Displays HH:MM:SS on Lock Screen and Panel clocks.",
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

            if !p.optional_permissions.is_empty() {
                let mut grant_rows = Column::new().spacing(8).width(Length::Fill);
                grant_rows = grant_rows.push(
                    text("OPTIONAL CAPABILITIES (USER-GRANTED · OFF BY DEFAULT)")
                        .size(10)
                        .font(FONT_SEMIBOLD)
                        .color(pal.text_muted),
                );
                for &opt_perm in &p.optional_permissions {
                    let is_granted = p.granted_permissions.contains(&opt_perm);
                    let pid = p.id.clone();
                    let desc = match opt_perm {
                        PluginPermission::PanelControl => {
                            "Show/hide, move, resize, and dynamically re-layer existing Panels (`panel.control`)."
                        }
                        PluginPermission::PanelManage => {
                            "Create, update, and remove unlocked Panel instances including TTL boards (`panel.manage`)."
                        }
                        _ => "Optional capability explicitly granted by the user.",
                    };
                    grant_rows = grant_rows.push(
                        row![
                            permission_chip(opt_perm, pal),
                            text(desc)
                                .size(12)
                                .color(pal.text_secondary)
                                .width(Length::Fill),
                            styled_toggler(is_granted, pal, move |next| {
                                ManagerAction::SetPluginGrant {
                                    plugin_id: pid.clone(),
                                    permission: opt_perm,
                                    granted: next,
                                }
                            }),
                        ]
                        .spacing(10)
                        .align_y(Alignment::Center)
                        .width(Length::Fill),
                    );
                }
                body = body.push(hairline(pal)).push(grant_rows);
            }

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

    let caps = &data.snapshot.status.capabilities;
    let security_lock_os = caps.ghost_capture_exclusion;
    let pass_set = data.config.security.password_hash.is_some();
    let pass_card: Element<'a, ManagerAction> = if security_lock_os {
        let mut pass_col = Column::new()
            .spacing(12)
            .push(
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
            )
            .push(space().height(6));

        if pass_set {
            pass_col = pass_col.push(styled_password_input(
                "Enter current lock password",
                &data.form.password_current,
                pal,
                data.form.show_password_current,
                ManagerAction::PasswordCurrentChanged,
                ManagerAction::ToggleShowCurrentPassword,
            ));
        }

        pass_col = pass_col
            .push(
                row![
                    styled_password_input(
                        "Enter new lock password",
                        &data.form.password_input,
                        pal,
                        data.form.show_password_input,
                        ManagerAction::PasswordInputChanged,
                        ManagerAction::ToggleShowNewPassword,
                    ),
                    styled_password_input(
                        "Confirm new password",
                        &data.form.password_confirm,
                        pal,
                        data.form.show_password_confirm,
                        ManagerAction::PasswordConfirmChanged,
                        ManagerAction::ToggleShowConfirmPassword,
                    ),
                ]
                .spacing(12)
                .width(Length::Fill),
            )
            .push(
                row![
                    styled_button(
                        if pass_set {
                            "Update Password"
                        } else {
                            "Set Password"
                        },
                        ButtonTone::Primary,
                        pal,
                        ManagerAction::SavePassword
                    ),
                    text(if pass_set {
                        "Stored locally as an Argon2id hash. Forgot it? Reset via `veil passwd` in terminal."
                    } else {
                        "Stored locally as an Argon2id salted hash. Plugins can never read it."
                    })
                    .size(12)
                    .color(pal.text_muted)
                    .width(Length::Fill),
                ]
                .spacing(12)
                .align_y(Alignment::Center),
            );

        card(pass_col.into(), pal, 18.0)
    } else {
        card(
            column![
                row![
                    text("AMBIENT STATUS DISPLAY")
                        .size(11)
                        .font(FONT_SEMIBOLD)
                        .color(pal.text_muted),
                    space().width(Length::Fill),
                    badge("ZERO PERMISSIONS", pal.success),
                ]
                .align_y(Alignment::Center),
                text("On Ubuntu Linux, Veil runs as a zero-permission Ambient Status Display (press Esc to exit) while Keep-Awake keeps background AI coding agents online.")
                    .size(12.5)
                    .color(pal.text_secondary),
            ]
            .spacing(12)
            .into(),
            pal,
            18.0,
        )
    };

    let (startup_title, startup_desc, awake_desc, watchdog_desc) = match caps.platform.as_str() {
        "macos" => (
            "Launch at macOS Login",
            "Installs a user LaunchAgent (~/Library/LaunchAgents) to start Veil silently in the Menu Bar.",
            "Holds an IOKit IOPMAssertion to prevent macOS sleep while background AI coding agents work.",
            "Triggers macOS Lock Screen (⌘⌃Q) in <1ms if Veil crashes or is killed while locked.",
        ),
        "linux" => (
            "Launch on Desktop Login",
            "Writes ~/.config/autostart/veil.desktop to start Veil silently in the Ubuntu tray on login.",
            "Uses systemd-inhibit to prevent Ubuntu sleep while background AI coding agents work.",
            "Triggers `loginctl lock-session` in <1ms if Veil crashes or is killed while locked.",
        ),
        _ => (
            "Launch on Windows Startup",
            "Starts Veil silently in the tray on sign-in (current user, no admin rights needed).",
            "Prevents Windows sleep & idle lock so CLI and Computer-Use agents never stall.",
            "Triggers Windows Win+L in <1ms if Veil crashes or is killed while locked.",
        ),
    };

    let mut guards_col = column![
        text("STARTUP & SYSTEM GUARDS")
            .size(11)
            .font(FONT_SEMIBOLD)
            .color(pal.text_muted),
        space().height(10),
        setting_row(
            startup_title,
            startup_desc,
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
            awake_desc,
            styled_toggler(
                data.snapshot.status.keep_awake,
                pal,
                ManagerAction::ToggleKeepAwake,
            ),
            pal,
        ),
    ]
    .spacing(12);

    if caps.dual_process_watchdog {
        guards_col = guards_col.push(hairline(pal)).push(setting_row(
            "Dual-Process Watchdog Fallback",
            watchdog_desc,
            styled_toggler(
                data.config.security.fallback_lock_on_kill,
                pal,
                ManagerAction::ToggleWatchdogFallback,
            ),
            pal,
        ));
    }

    if caps.secure_desktop_detection {
        let rdp_policy = data.config.security.rdp_session_policy;
        let rdp_selector = row![
            styled_button(
                "Yield & Re-Lock",
                if rdp_policy == RdpSessionPolicy::Suspend {
                    ButtonTone::Primary
                } else {
                    ButtonTone::Secondary
                },
                pal,
                ManagerAction::SetRdpSessionPolicy(RdpSessionPolicy::Suspend),
            ),
            styled_button(
                "Auto-Unlock",
                if rdp_policy == RdpSessionPolicy::Unlock {
                    ButtonTone::Primary
                } else {
                    ButtonTone::Secondary
                },
                pal,
                ManagerAction::SetRdpSessionPolicy(RdpSessionPolicy::Unlock),
            ),
            styled_button(
                "Keep Locked",
                if rdp_policy == RdpSessionPolicy::KeepLocked {
                    ButtonTone::Primary
                } else {
                    ButtonTone::Secondary
                },
                pal,
                ManagerAction::SetRdpSessionPolicy(RdpSessionPolicy::KeepLocked),
            ),
        ]
        .spacing(6);

        guards_col = guards_col
            .push(hairline(pal))
            .push(setting_row(
                "Ctrl+Alt+Del Secure Desktop Escalation",
                "Escalates immediately to OS Win+L if someone opens the Secure Desktop while locked.",
                styled_toggler(
                    data.config.security.fallback_lock_on_secure_desktop,
                    pal,
                    ManagerAction::ToggleSecureDesktopFallback,
                ),
                pal,
            ))
            .push(hairline(pal))
            .push(setting_row(
                "Windows Remote Desktop (RDP) Ghost Policy",
                "Windows RDP natively locks the physical monitor via LogonUI. Yield & Re-Lock pauses Ghost Lock while RDP is active and immediately re-engages it upon returning to the physical console. Strict mode always stays locked.",
                rdp_selector.into(),
                pal,
            ));
    }

    if !data.permissions.all_granted {
        let guidance = data.permissions.guidance.as_deref().unwrap_or(
            "Grant OS Accessibility & Input Monitoring permissions so Veil can intercept physical input during Lock Screen.",
        );
        guards_col = guards_col.push(hairline(pal)).push(setting_row(
            "OS Privacy Permissions",
            guidance,
            styled_button(
                "Request & Open Settings",
                ButtonTone::Tinted(pal.warn),
                pal,
                ManagerAction::RequestPermission(PermissionKind::AllMissing),
            ),
            pal,
        ));
    }

    let startup_and_guards = card(guards_col.into(), pal, 18.0);

    let hk = data.hotkey_status;
    let hotkeys_card = card(
        column![
            text("GLOBAL SHORTCUTS · INSTANT HOT-RELOAD")
                .size(11)
                .font(FONT_SEMIBOLD)
                .color(pal.text_muted),
            space().height(10),
            hotkey_row(
                if security_lock_os {
                    "Engage Lock Screen"
                } else {
                    "Toggle Ambient Display"
                },
                &data.form.lock_hotkey_input,
                "Ctrl+Shift+L",
                hk.lock_registered,
                hk.lock_error.as_deref(),
                pal,
                ManagerAction::LockHotkeyChanged,
            ),
            hotkey_row(
                "Toggle All Panels",
                &data.form.panels_hotkey_input,
                "Ctrl+Alt+P",
                hk.panels_registered,
                hk.panels_error.as_deref(),
                pal,
                ManagerAction::PanelsHotkeyChanged,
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
            radius: pal.radius.into(),
        },
        shadow: card_shadow(pal),
        ..Default::default()
    })
    .into()
}

fn color_swatch<'a>(col: Color, pal: Palette) -> Element<'a, ManagerAction> {
    container(space().width(16).height(16))
        .style(move |_| container::Style {
            background: Some(col.into()),
            border: Border {
                color: if pal.is_light {
                    with_alpha(pal.border, 0.85)
                } else {
                    with_alpha(Color::WHITE, 0.22)
                },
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
#[allow(dead_code)]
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
        "Standalone Preset".to_string()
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
            container(
                text(label)
                    .size(12)
                    .font(if is_selected { FONT_SEMIBOLD } else { FONT_UI })
                    .line_height(text::LineHeight::Relative(1.15))
                    .align_y(iced::alignment::Vertical::Center)
                    .color(if is_selected {
                        pal.text
                    } else {
                        pal.text_secondary
                    })
                    .wrapping(text::Wrapping::None),
            )
            .align_y(Alignment::Center),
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
        "Standalone Preset".to_string()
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
panels_hotkey = "Ctrl+Shift+P"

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
        assert_eq!(form.panels_hotkey_input, "Ctrl+Shift+P");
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
