//! Official built-in layouts and dynamic module composer built on the exact same
//! `LayoutDocument` AST available to third-party Layout & Module plugins (100% parity).

use crate::config::{
    SurfaceModuleConfig, default_desktop_modules, default_hud_modules, default_lock_modules,
};
use std::collections::HashMap;
use veil_protocol::{
    ColorSpec, LayoutAlign, LayoutDocument, LayoutLength, LayoutNode, LayoutRegistration,
    ModuleRegistration, MonitorRole, SurfaceKind,
};

pub const BUILTIN_LOCK_DEFAULT: &str = "builtin:lock-default";
pub const BUILTIN_LOCK_CLOCK: &str = "builtin:lock-clock";
pub const BUILTIN_LOCK_LOGS: &str = "builtin:lock-logs";
pub const BUILTIN_LOCK_BLACKOUT: &str = "builtin:lock-blackout";
pub const BUILTIN_HUD_DEFAULT: &str = "builtin:hud-default";
pub const BUILTIN_DESKTOP_DEFAULT: &str = "builtin:desktop-default";

pub const BUILTIN_MOD_AGENTS: &str = "builtin:agents";
pub const BUILTIN_MOD_WIDGETS: &str = "builtin:widgets";
pub const BUILTIN_MOD_LOGS: &str = "builtin:logs";

/// Return all built-in composable surface modules seeded into `StateHub` at startup.
pub fn builtin_modules() -> Vec<ModuleRegistration> {
    vec![
        ModuleRegistration {
            id: BUILTIN_MOD_AGENTS.into(),
            name: "AI Agents".into(),
            description: "Live running & attention-seeking AI agent tasks (`std/agents`).".into(),
            provider: "builtin".into(),
            node: LayoutNode::SlotAgentList {
                compact: true,
                max_items: Some(10),
                filter_source: None,
                only_active: false,
                show_empty_hint: false,
            },
        },
        ModuleRegistration {
            id: BUILTIN_MOD_WIDGETS.into(),
            name: "Metrics & Disks".into(),
            description: "CPU, memory, disk volumes, and custom metric cards (`std/widgets`)."
                .into(),
            provider: "builtin".into(),
            node: LayoutNode::SlotWidgetGrid {
                max_items: Some(12),
                compact: true,
            },
        },
        ModuleRegistration {
            id: BUILTIN_MOD_LOGS.into(),
            name: "Activity Log".into(),
            description: "Live event stream from Veil and active plugins (`std/logs`).".into(),
            provider: "builtin".into(),
            node: LayoutNode::SlotLogStream {
                limit: 16,
                filter_source: None,
                height: LayoutLength::Fixed(165.0),
            },
        },
    ]
}

/// Return all built-in layout registrations seeded into `StateHub` at startup.
pub fn builtin_layouts() -> Vec<LayoutRegistration> {
    let default_mods: HashMap<String, ModuleRegistration> = builtin_modules()
        .into_iter()
        .map(|m| (m.id.clone(), m))
        .collect();

    vec![
        LayoutRegistration {
            id: BUILTIN_LOCK_DEFAULT.into(),
            name: "Default Agent Dashboard (Composable)".into(),
            provider: "builtin".into(),
            surface: SurfaceKind::Lock,
            monitor_role: MonitorRole::Primary,
            document: compose_lock_document(&default_lock_modules(), &default_mods),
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
            name: "Default Floating HUD (Composable)".into(),
            provider: "builtin".into(),
            surface: SurfaceKind::Hud,
            monitor_role: MonitorRole::Primary,
            document: compose_hud_document(&default_hud_modules(), &default_mods),
        },
        LayoutRegistration {
            id: BUILTIN_DESKTOP_DEFAULT.into(),
            name: "Default Desktop Board (Composable)".into(),
            provider: "builtin".into(),
            surface: SurfaceKind::Desktop,
            monitor_role: MonitorRole::Primary,
            document: compose_desktop_document(&default_desktop_modules(), &default_mods),
        },
    ]
}

/// Compose the built-in Lock Screen layout dynamically from the user's ordered module list.
pub fn compose_lock_document(
    order: &[SurfaceModuleConfig],
    registry: &HashMap<String, ModuleRegistration>,
) -> LayoutDocument {
    let enabled_ids: Vec<&str> = order
        .iter()
        .filter(|m| m.enabled && registry.contains_key(&m.id))
        .map(|m| m.id.as_str())
        .collect();

    let middle: LayoutNode = match enabled_ids.len() {
        0 => LayoutNode::Spacer {
            width: LayoutLength::Fill,
            height: LayoutLength::Fill,
        },
        1 => {
            let id = enabled_ids[0];
            build_lock_hero_column(id, registry, 100)
        }
        2 | 3 => {
            let left = build_lock_hero_column(enabled_ids[0], registry, 62);
            let right_ids = &enabled_ids[1..];
            let right = build_lock_side_column(right_ids, registry, 38);
            LayoutNode::Row {
                spacing: 20.0,
                padding: [0.0, 0.0],
                width: LayoutLength::Fill,
                height: LayoutLength::Fill,
                align: LayoutAlign::Start,
                children: vec![left, right],
            }
        }
        _ => {
            // Balance 4+ enabled modules across BOTH columns so plugin modules (e.g. Notice Board,
            // Busy Coder) stay visible on one lock screen without overflowing off-screen.
            let left_ids: Vec<&str> = enabled_ids
                .iter()
                .enumerate()
                .filter_map(|(i, &id)| (i % 2 == 0).then_some(id))
                .collect();
            let right_ids: Vec<&str> = enabled_ids
                .iter()
                .enumerate()
                .filter_map(|(i, &id)| (i % 2 == 1).then_some(id))
                .collect();
            let left = build_lock_side_column(&left_ids, registry, 54);
            let right = build_lock_side_column(&right_ids, registry, 46);
            LayoutNode::Row {
                spacing: 20.0,
                padding: [0.0, 0.0],
                width: LayoutLength::Fill,
                height: LayoutLength::Fill,
                align: LayoutAlign::Start,
                children: vec![left, right],
            }
        }
    };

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
                middle,
                LayoutNode::SlotUnlockHud,
            ],
        },
    }
}

fn build_lock_hero_column(
    id: &str,
    registry: &HashMap<String, ModuleRegistration>,
    portion: u16,
) -> LayoutNode {
    let (heading, body) = match id {
        BUILTIN_MOD_AGENTS => (
            "AGENT TELEMETRY".to_string(),
            LayoutNode::SlotAgentList {
                compact: false,
                max_items: None,
                filter_source: None,
                only_active: false,
                show_empty_hint: true,
            },
        ),
        BUILTIN_MOD_WIDGETS => (
            "WIDGETS & METRICS".to_string(),
            LayoutNode::Scroll {
                width: LayoutLength::Fill,
                height: LayoutLength::Fill,
                child: Box::new(LayoutNode::SlotWidgetGrid {
                    max_items: Some(16),
                    compact: false,
                }),
            },
        ),
        BUILTIN_MOD_LOGS => (
            "ACTIVITY LOG".to_string(),
            LayoutNode::SlotLogStream {
                limit: 32,
                filter_source: None,
                height: LayoutLength::Fill,
            },
        ),
        other => {
            let reg = &registry[other];
            (
                reg.name.to_uppercase(),
                LayoutNode::Scroll {
                    width: LayoutLength::Fill,
                    height: LayoutLength::Fill,
                    child: Box::new(reg.node.clone()),
                },
            )
        }
    };

    LayoutNode::Column {
        spacing: 10.0,
        padding: [0.0, 0.0],
        width: LayoutLength::FillPortion(portion),
        height: LayoutLength::Fill,
        align: LayoutAlign::Start,
        children: vec![
            LayoutNode::Text {
                content: heading,
                size: 13.0,
                color: Some(ColorSpec::TextSecondary),
                monospace: false,
            },
            body,
        ],
    }
}

fn build_lock_side_column(
    ids: &[&str],
    registry: &HashMap<String, ModuleRegistration>,
    portion: u16,
) -> LayoutNode {
    if ids.len() == 1 {
        return build_lock_hero_column(ids[0], registry, portion);
    }

    // Classic 2-module split (`widgets` + `logs`): independent 55/45 scroll panes.
    if ids.len() == 2 && ids[0] == BUILTIN_MOD_WIDGETS && ids[1] == BUILTIN_MOD_LOGS {
        return LayoutNode::Column {
            spacing: 12.0,
            padding: [0.0, 0.0],
            width: LayoutLength::FillPortion(portion),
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
                            height: LayoutLength::Fill,
                        },
                    ],
                },
            ],
        };
    }

    // General N-module side column: every item is scroll-safe (`Shrink` or `Fixed` height).
    let mut children = Vec::new();
    for &id in ids {
        let (heading, node) = match id {
            BUILTIN_MOD_AGENTS => (
                "AI AGENTS".to_string(),
                LayoutNode::SlotAgentList {
                    compact: true,
                    max_items: Some(8),
                    filter_source: None,
                    only_active: false,
                    show_empty_hint: true,
                },
            ),
            BUILTIN_MOD_WIDGETS => (
                "WIDGETS & METRICS".to_string(),
                LayoutNode::SlotWidgetGrid {
                    max_items: Some(12),
                    compact: ids.len() >= 2,
                },
            ),
            BUILTIN_MOD_LOGS => (
                "ACTIVITY LOG".to_string(),
                LayoutNode::SlotLogStream {
                    limit: 18,
                    filter_source: None,
                    height: LayoutLength::Fixed(if ids.len() >= 3 { 150.0 } else { 200.0 }),
                },
            ),
            other => {
                let reg = &registry[other];
                (reg.name.to_uppercase(), reg.node.clone())
            }
        };
        children.push(LayoutNode::Text {
            content: heading,
            size: 12.0,
            color: Some(ColorSpec::TextSecondary),
            monospace: false,
        });
        children.push(node);
    }

    LayoutNode::Scroll {
        width: LayoutLength::FillPortion(portion),
        height: LayoutLength::Fill,
        child: Box::new(LayoutNode::Column {
            spacing: 12.0,
            padding: [0.0, 0.0],
            width: LayoutLength::Fill,
            height: LayoutLength::Shrink,
            align: LayoutAlign::Start,
            children,
        }),
    }
}

/// Compose the built-in Floating HUD dynamically from the user's ordered module list.
pub fn compose_hud_document(
    order: &[SurfaceModuleConfig],
    registry: &HashMap<String, ModuleRegistration>,
) -> LayoutDocument {
    let body_children = build_compact_module_stack(order, registry, 10, 155.0);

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
                            children: body_children,
                        }),
                    },
                ],
            }),
        },
    }
}

/// Compose the built-in Desktop Board dynamically from the user's ordered module list.
pub fn compose_desktop_document(
    order: &[SurfaceModuleConfig],
    registry: &HashMap<String, ModuleRegistration>,
) -> LayoutDocument {
    let body_children = build_compact_module_stack(order, registry, 12, 185.0);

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
                            children: body_children,
                        }),
                    },
                ],
            }),
        },
    }
}

fn build_compact_module_stack(
    order: &[SurfaceModuleConfig],
    registry: &HashMap<String, ModuleRegistration>,
    max_items: usize,
    log_height: f32,
) -> Vec<LayoutNode> {
    let mut children = Vec::new();
    for entry in order {
        if !entry.enabled {
            continue;
        }
        match entry.id.as_str() {
            BUILTIN_MOD_AGENTS => children.push(LayoutNode::SlotAgentList {
                compact: true,
                max_items: Some(max_items),
                filter_source: None,
                only_active: false,
                show_empty_hint: false,
            }),
            BUILTIN_MOD_WIDGETS => children.push(LayoutNode::SlotWidgetGrid {
                max_items: Some(max_items),
                compact: true,
            }),
            BUILTIN_MOD_LOGS => children.push(LayoutNode::SlotLogStream {
                limit: 14,
                filter_source: None,
                height: LayoutLength::Fixed(log_height),
            }),
            other => {
                if let Some(reg) = registry.get(other) {
                    children.push(reg.node.clone());
                }
            }
        }
    }
    if children.is_empty() {
        children.push(LayoutNode::Text {
            content: "No modules enabled — configure modules in Control Center → Surfaces.".into(),
            size: 12.0,
            color: Some(ColorSpec::TextMuted),
            monospace: false,
        });
    }
    children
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
                    height: LayoutLength::Fill,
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
