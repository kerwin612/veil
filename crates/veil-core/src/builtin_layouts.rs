//! Official built-in layouts constructed using the exact same `LayoutDocument` AST
//! available to third-party Layout plugins (100% capability parity).

use veil_protocol::{
    ColorSpec, LayoutAlign, LayoutDocument, LayoutLength, LayoutNode, LayoutRegistration,
    MonitorRole, SurfaceKind,
};

pub const BUILTIN_LOCK_DEFAULT: &str = "builtin:lock-default";
pub const BUILTIN_LOCK_CLOCK: &str = "builtin:lock-clock";
pub const BUILTIN_LOCK_LOGS: &str = "builtin:lock-logs";
pub const BUILTIN_LOCK_BLACKOUT: &str = "builtin:lock-blackout";
pub const BUILTIN_HUD_DEFAULT: &str = "builtin:hud-default";
pub const BUILTIN_DESKTOP_DEFAULT: &str = "builtin:desktop-default";

/// Return all built-in layout registrations seeded into `StateHub` at startup.
pub fn builtin_layouts() -> Vec<LayoutRegistration> {
    vec![
        LayoutRegistration {
            id: BUILTIN_LOCK_DEFAULT.into(),
            name: "Default Agent Dashboard".into(),
            provider: "builtin".into(),
            surface: SurfaceKind::Lock,
            monitor_role: MonitorRole::Primary,
            document: lock_default_document(),
        },
        LayoutRegistration {
            id: BUILTIN_LOCK_CLOCK.into(),
            name: "Minimal Secondary Clock".into(),
            provider: "builtin".into(),
            surface: SurfaceKind::Lock,
            monitor_role: MonitorRole::Secondary,
            document: lock_clock_document(),
        },
        LayoutRegistration {
            id: BUILTIN_LOCK_LOGS.into(),
            name: "Full-Screen Activity Log".into(),
            provider: "builtin".into(),
            surface: SurfaceKind::Lock,
            monitor_role: MonitorRole::Secondary,
            document: lock_logs_document(),
        },
        LayoutRegistration {
            id: BUILTIN_LOCK_BLACKOUT.into(),
            name: "OLED Privacy Blackout".into(),
            provider: "builtin".into(),
            surface: SurfaceKind::Lock,
            monitor_role: MonitorRole::Secondary,
            document: lock_blackout_document(),
        },
        LayoutRegistration {
            id: BUILTIN_HUD_DEFAULT.into(),
            name: "Default Ghost Floating HUD".into(),
            provider: "builtin".into(),
            surface: SurfaceKind::Hud,
            monitor_role: MonitorRole::Primary,
            document: hud_default_document(),
        },
        LayoutRegistration {
            id: BUILTIN_DESKTOP_DEFAULT.into(),
            name: "Default Desktop Ambient Board".into(),
            provider: "builtin".into(),
            surface: SurfaceKind::Desktop,
            monitor_role: MonitorRole::Primary,
            document: desktop_default_document(),
        },
    ]
}

fn lock_default_document() -> LayoutDocument {
    LayoutDocument {
        background: Some(ColorSpec::BgPrimary),
        opacity: None,
        padding: [26.0, 36.0],
        root: LayoutNode::Column {
            spacing: 18.0,
            padding: [0.0, 0.0],
            width: LayoutLength::Fill,
            height: LayoutLength::Fill,
            align: LayoutAlign::Start,
            children: vec![
                LayoutNode::SlotStatusBar,
                LayoutNode::Row {
                    spacing: 12.0,
                    padding: [0.0, 0.0],
                    width: LayoutLength::Fill,
                    height: LayoutLength::Shrink,
                    align: LayoutAlign::End,
                    children: vec![
                        LayoutNode::SlotClock {
                            size: 56.0,
                            show_date: true,
                            show_seconds: true,
                            align: LayoutAlign::Start,
                        },
                        LayoutNode::Spacer {
                            width: LayoutLength::Fill,
                            height: LayoutLength::Shrink,
                        },
                        LayoutNode::Column {
                            spacing: 4.0,
                            padding: [0.0, 0.0],
                            width: LayoutLength::Shrink,
                            height: LayoutLength::Shrink,
                            align: LayoutAlign::End,
                            children: vec![
                                LayoutNode::Text {
                                    content: "{{headline}}".into(),
                                    size: 15.0,
                                    color: Some(ColorSpec::TextSecondary),
                                    monospace: false,
                                },
                                LayoutNode::Text {
                                    content: "{{status.active_agents}} running · {{status.total_agents}} task(s) · {{status.widget_count}} widget(s)".into(),
                                    size: 13.0,
                                    color: Some(ColorSpec::TextMuted),
                                    monospace: false,
                                },
                            ],
                        },
                    ],
                },
                LayoutNode::Row {
                    spacing: 20.0,
                    padding: [0.0, 0.0],
                    width: LayoutLength::Fill,
                    height: LayoutLength::Fill,
                    align: LayoutAlign::Start,
                    children: vec![
                        LayoutNode::Column {
                            spacing: 10.0,
                            padding: [0.0, 0.0],
                            width: LayoutLength::FillPortion(65),
                            height: LayoutLength::Fill,
                            align: LayoutAlign::Start,
                            children: vec![
                                LayoutNode::Text {
                                    content: "AGENT TELEMETRY".into(),
                                    size: 13.0,
                                    color: Some(ColorSpec::TextSecondary),
                                    monospace: false,
                                },
                                LayoutNode::SlotAgentList {
                                    compact: false,
                                    max_items: None,
                                    filter_source: None,
                                    only_active: false,
                                    show_empty_hint: true,
                                },
                            ],
                        },
                        LayoutNode::Column {
                            spacing: 12.0,
                            padding: [0.0, 0.0],
                            width: LayoutLength::FillPortion(35),
                            height: LayoutLength::Fill,
                            align: LayoutAlign::Start,
                            children: vec![
                                LayoutNode::Column {
                                    spacing: 8.0,
                                    padding: [0.0, 0.0],
                                    width: LayoutLength::Fill,
                                    height: LayoutLength::FillPortion(55),
                                    align: LayoutAlign::Start,
                                    children: vec![
                                        LayoutNode::Text {
                                            content: "WIDGETS & METRICS".into(),
                                            size: 13.0,
                                            color: Some(ColorSpec::TextSecondary),
                                            monospace: false,
                                        },
                                        LayoutNode::Scroll {
                                            width: LayoutLength::Fill,
                                            height: LayoutLength::Fill,
                                            child: Box::new(LayoutNode::SlotWidgetGrid {
                                                max_items: Some(12),
                                                compact: false,
                                            }),
                                        },
                                    ],
                                },
                                LayoutNode::Column {
                                    spacing: 8.0,
                                    padding: [0.0, 0.0],
                                    width: LayoutLength::Fill,
                                    height: LayoutLength::FillPortion(45),
                                    align: LayoutAlign::Start,
                                    children: vec![
                                        LayoutNode::Text {
                                            content: "ACTIVITY LOG".into(),
                                            size: 13.0,
                                            color: Some(ColorSpec::TextSecondary),
                                            monospace: false,
                                        },
                                        LayoutNode::SlotLogStream {
                                            limit: 24,
                                            filter_source: None,
                                        },
                                    ],
                                },
                            ],
                        },
                    ],
                },
                LayoutNode::SlotUnlockHud,
            ],
        },
    }
}

fn lock_clock_document() -> LayoutDocument {
    LayoutDocument {
        background: Some(ColorSpec::BgPrimary),
        opacity: None,
        padding: [32.0, 32.0],
        root: LayoutNode::Column {
            spacing: 10.0,
            padding: [0.0, 0.0],
            width: LayoutLength::Fill,
            height: LayoutLength::Fill,
            align: LayoutAlign::Center,
            children: vec![
                LayoutNode::Spacer {
                    width: LayoutLength::Shrink,
                    height: LayoutLength::Fill,
                },
                LayoutNode::SlotClock {
                    size: 84.0,
                    show_date: true,
                    show_seconds: true,
                    align: LayoutAlign::Center,
                },
                LayoutNode::Spacer {
                    width: LayoutLength::Shrink,
                    height: LayoutLength::Fixed(10.0),
                },
                LayoutNode::Text {
                    content: "{{status.active_agents}} active agent(s) · {{status.attention_count}} alert(s)".into(),
                    size: 15.0,
                    color: Some(ColorSpec::Accent),
                    monospace: false,
                },
                LayoutNode::Text {
                    content: "VEIL · {{monitor}}".into(),
                    size: 12.0,
                    color: Some(ColorSpec::TextMuted),
                    monospace: false,
                },
                LayoutNode::Spacer {
                    width: LayoutLength::Shrink,
                    height: LayoutLength::Fill,
                },
            ],
        },
    }
}

fn lock_logs_document() -> LayoutDocument {
    LayoutDocument {
        background: Some(ColorSpec::BgPrimary),
        opacity: None,
        padding: [28.0, 32.0],
        root: LayoutNode::Column {
            spacing: 14.0,
            padding: [0.0, 0.0],
            width: LayoutLength::Fill,
            height: LayoutLength::Fill,
            align: LayoutAlign::Start,
            children: vec![
                LayoutNode::Row {
                    spacing: 12.0,
                    padding: [0.0, 0.0],
                    width: LayoutLength::Fill,
                    height: LayoutLength::Shrink,
                    align: LayoutAlign::Center,
                    children: vec![
                        LayoutNode::Text {
                            content: "VEIL · LIVE AGENT LOG STREAM".into(),
                            size: 16.0,
                            color: Some(ColorSpec::TextPrimary),
                            monospace: false,
                        },
                        LayoutNode::Spacer {
                            width: LayoutLength::Fill,
                            height: LayoutLength::Shrink,
                        },
                        LayoutNode::Text {
                            content: "{{now.time}}".into(),
                            size: 16.0,
                            color: Some(ColorSpec::TextMuted),
                            monospace: true,
                        },
                    ],
                },
                LayoutNode::SlotLogStream {
                    limit: 40,
                    filter_source: None,
                },
            ],
        },
    }
}

fn lock_blackout_document() -> LayoutDocument {
    LayoutDocument {
        background: Some(ColorSpec::Hex("#020204".into())),
        opacity: Some(1.0),
        padding: [0.0, 0.0],
        root: LayoutNode::Spacer {
            width: LayoutLength::Fill,
            height: LayoutLength::Fill,
        },
    }
}

fn hud_default_document() -> LayoutDocument {
    LayoutDocument {
        background: Some(ColorSpec::Hex("#0B101C".into())),
        opacity: Some(1.0),
        padding: [0.0, 0.0],
        root: LayoutNode::Card {
            title: None,
            padding: 16.0,
            width: LayoutLength::Fill,
            height: LayoutLength::Fill,
            background: Some(ColorSpec::Hex("#0B101C".into())),
            border: Some(ColorSpec::Hex("#3B5278".into())),
            radius: Some(8.0),
            child: Box::new(LayoutNode::Column {
                spacing: 10.0,
                padding: [0.0, 0.0],
                width: LayoutLength::Fill,
                height: LayoutLength::Fill,
                align: LayoutAlign::Start,
                children: vec![
                    LayoutNode::Row {
                        spacing: 8.0,
                        padding: [0.0, 0.0],
                        width: LayoutLength::Fill,
                        height: LayoutLength::Shrink,
                        align: LayoutAlign::Center,
                        children: vec![
                            LayoutNode::Badge {
                                label: "VEIL HUD".into(),
                                color: Some(ColorSpec::Accent),
                            },
                            LayoutNode::Text {
                                content: "{{status.active_agents}} active".into(),
                                size: 12.0,
                                color: Some(ColorSpec::TextSecondary),
                                monospace: false,
                            },
                            LayoutNode::Spacer {
                                width: LayoutLength::Fill,
                                height: LayoutLength::Shrink,
                            },
                            LayoutNode::Text {
                                content: "{{now.time}}".into(),
                                size: 12.0,
                                color: Some(ColorSpec::TextMuted),
                                monospace: true,
                            },
                        ],
                    },
                    LayoutNode::Divider {
                        color: Some(ColorSpec::Hex("#26314A88".into())),
                        thickness: 1.0,
                    },
                    LayoutNode::Scroll {
                        width: LayoutLength::Fill,
                        height: LayoutLength::Fill,
                        child: Box::new(LayoutNode::Column {
                            spacing: 10.0,
                            padding: [0.0, 0.0],
                            width: LayoutLength::Fill,
                            height: LayoutLength::Shrink,
                            align: LayoutAlign::Start,
                            children: vec![
                                LayoutNode::SlotAgentList {
                                    compact: true,
                                    max_items: Some(10),
                                    filter_source: None,
                                    only_active: false,
                                    show_empty_hint: false,
                                },
                                LayoutNode::SlotWidgetGrid {
                                    max_items: Some(10),
                                    compact: true,
                                },
                            ],
                        }),
                    },
                ],
            }),
        },
    }
}

fn desktop_default_document() -> LayoutDocument {
    LayoutDocument {
        background: Some(ColorSpec::Hex("#0B101C".into())),
        opacity: Some(1.0),
        padding: [0.0, 0.0],
        root: LayoutNode::Card {
            title: None,
            padding: 20.0,
            width: LayoutLength::Fill,
            height: LayoutLength::Fill,
            background: Some(ColorSpec::Hex("#0B101C".into())),
            border: Some(ColorSpec::Hex("#3B5278".into())),
            radius: Some(8.0),
            child: Box::new(LayoutNode::Column {
                spacing: 14.0,
                padding: [0.0, 0.0],
                width: LayoutLength::Fill,
                height: LayoutLength::Fill,
                align: LayoutAlign::Start,
                children: vec![
                    LayoutNode::Row {
                        spacing: 10.0,
                        padding: [0.0, 0.0],
                        width: LayoutLength::Fill,
                        height: LayoutLength::Shrink,
                        align: LayoutAlign::Center,
                        children: vec![
                            LayoutNode::Badge {
                                label: "VEIL DESKTOP".into(),
                                color: Some(ColorSpec::Accent),
                            },
                            LayoutNode::Spacer {
                                width: LayoutLength::Fill,
                                height: LayoutLength::Shrink,
                            },
                            LayoutNode::Text {
                                content: "{{now.time}}".into(),
                                size: 15.0,
                                color: Some(ColorSpec::TextPrimary),
                                monospace: true,
                            },
                        ],
                    },
                    LayoutNode::Divider {
                        color: Some(ColorSpec::Hex("#26314A88".into())),
                        thickness: 1.0,
                    },
                    LayoutNode::Scroll {
                        width: LayoutLength::Fill,
                        height: LayoutLength::Fill,
                        child: Box::new(LayoutNode::Column {
                            spacing: 12.0,
                            padding: [0.0, 0.0],
                            width: LayoutLength::Fill,
                            height: LayoutLength::Shrink,
                            align: LayoutAlign::Start,
                            children: vec![
                                LayoutNode::SlotAgentList {
                                    compact: true,
                                    max_items: Some(12),
                                    filter_source: None,
                                    only_active: false,
                                    show_empty_hint: false,
                                },
                                LayoutNode::SlotWidgetGrid {
                                    max_items: Some(12),
                                    compact: true,
                                },
                            ],
                        }),
                    },
                ],
            }),
        },
    }
}
