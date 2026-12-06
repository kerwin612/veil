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
pub const BUILTIN_MOD_STAGE: &str = "builtin:stage";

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
        ModuleRegistration {
            id: BUILTIN_MOD_STAGE.into(),
            name: "Agent Live Stage".into(),
            description: "Programmable broadcast stage where background AI Agents showcase live cards, waveforms, terminal streams & milestones (`custom/stage/*`).".into(),
            provider: "builtin".into(),
            node: LayoutNode::SlotStage {
                namespace: "stage".into(),
                title: None,
                interval_secs: 8,
                empty_text: None,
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
/// Uses zero-scroll viewport-aware `BentoGrid` so every enabled module fits cleanly on screen
/// across portrait, 16:9, and ultrawide monitors with zero scrollbars.
pub fn compose_lock_document(
    order: &[SurfaceModuleConfig],
    registry: &HashMap<String, ModuleRegistration>,
) -> LayoutDocument {
    let enabled_ids: Vec<&str> = order
        .iter()
        .filter(|m| m.enabled && registry.contains_key(&m.id))
        .map(|m| m.id.as_str())
        .collect();

    let count = enabled_ids.len();
    let middle: LayoutNode = match count {
        0 => LayoutNode::Spacer {
            width: LayoutLength::Fill,
            height: LayoutLength::Fill,
        },
        1 => build_lock_tile(enabled_ids[0], registry, 1, true),
        _ => {
            let tiles: Vec<LayoutNode> = enabled_ids
                .iter()
                .enumerate()
                .map(|(idx, &id)| build_lock_tile(id, registry, count, idx == 0 && count <= 3))
                .collect();
            LayoutNode::BentoGrid {
                spacing: if count >= 5 { 14.0 } else { 18.0 },
                max_columns: None,
                children: tiles,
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

/// Build one zero-scroll Bento tile for the Lock Screen.
fn build_lock_tile(
    id: &str,
    registry: &HashMap<String, ModuleRegistration>,
    total_modules: usize,
    is_hero: bool,
) -> LayoutNode {
    let compact = !is_hero || total_modules >= 4;
    let (heading, body) = match id {
        BUILTIN_MOD_AGENTS => (
            "AGENT TELEMETRY".to_string(),
            LayoutNode::SlotAgentList {
                compact,
                max_items: None,
                filter_source: None,
                only_active: false,
                show_empty_hint: true,
            },
        ),
        BUILTIN_MOD_WIDGETS => (
            "WIDGETS & METRICS".to_string(),
            LayoutNode::SlotWidgetGrid {
                max_items: None,
                compact,
            },
        ),
        BUILTIN_MOD_LOGS => (
            "ACTIVITY LOG".to_string(),
            LayoutNode::SlotLogStream {
                limit: if is_hero { 18 } else { 12 },
                filter_source: None,
                height: LayoutLength::Fill,
            },
        ),
        BUILTIN_MOD_STAGE => (
            "AGENT LIVE STAGE".to_string(),
            LayoutNode::SlotStage {
                namespace: "stage".into(),
                title: None,
                interval_secs: 8,
                empty_text: None,
            },
        ),
        other => {
            let reg = &registry[other];
            (reg.name.to_uppercase(), reg.node.clone())
        }
    };

    let tile = LayoutNode::Column {
        spacing: if total_modules >= 5 { 6.0 } else { 8.0 },
        padding: [0.0, 0.0],
        width: LayoutLength::Fill,
        height: LayoutLength::Fill,
        align: LayoutAlign::Start,
        children: vec![
            LayoutNode::Text {
                content: heading,
                size: if total_modules >= 5 { 11.5 } else { 12.5 },
                color: Some(ColorSpec::TextSecondary),
                monospace: false,
            },
            body,
        ],
    };
    LayoutNode::Anchor {
        id: id.to_string(),
        kind: "module".into(),
        child: Box::new(tile),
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
        let node = match entry.id.as_str() {
            BUILTIN_MOD_AGENTS => Some(LayoutNode::SlotAgentList {
                compact: true,
                max_items: Some(max_items),
                filter_source: None,
                only_active: false,
                show_empty_hint: false,
            }),
            BUILTIN_MOD_WIDGETS => Some(LayoutNode::SlotWidgetGrid {
                max_items: Some(max_items),
                compact: true,
            }),
            BUILTIN_MOD_LOGS => Some(LayoutNode::SlotLogStream {
                limit: 14,
                filter_source: None,
                height: LayoutLength::Fixed(log_height),
            }),
            other => registry.get(other).map(|reg| reg.node.clone()),
        };
        if let Some(child) = node {
            children.push(LayoutNode::Anchor {
                id: entry.id.clone(),
                kind: "module".into(),
                child: Box::new(child),
            });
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
