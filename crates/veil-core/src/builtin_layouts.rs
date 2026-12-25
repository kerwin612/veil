//! Official built-in layouts and dynamic module composer built on the exact same
//! `LayoutDocument` AST available to third-party Layout & Module plugins (100% parity).

use crate::config::{SurfaceModuleConfig, default_lock_modules, default_panel_modules};
use std::collections::HashMap;
use veil_protocol::{
    ColorSpec, LayoutAlign, LayoutDocument, LayoutLength, LayoutNode, LayoutRegistration,
    ModuleRegistration, ModuleScope, MonitorRole, PanelSpec, PanelZOrder, SurfaceKind,
};

pub const BUILTIN_LOCK_DEFAULT: &str = "builtin:lock-default";
pub const BUILTIN_LOCK_CLOCK: &str = "builtin:lock-clock";
pub const BUILTIN_LOCK_LOGS: &str = "builtin:lock-logs";
pub const BUILTIN_LOCK_BLACKOUT: &str = "builtin:lock-blackout";
/// Canonical composable Panel layout.
pub const BUILTIN_PANEL_DEFAULT: &str = "builtin:panel-default";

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
                filter_id_prefix: None,
                filter_tag: None,
                only_active: false,
                show_empty_hint: false,
                fit: Default::default(),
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
                filter_id_prefix: None,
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
                key_filter: None,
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
            id: BUILTIN_PANEL_DEFAULT.into(),
            name: "Composable Panel (Modular)".into(),
            provider: "builtin".into(),
            surface: SurfaceKind::Panel,
            monitor_role: MonitorRole::Primary,
            document: compose_panel_document(
                &{
                    let mut p = PanelSpec::new("panel-1", "Panel 1");
                    p.modules = default_panel_modules();
                    p
                },
                &default_mods,
            ),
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
    let enabled_entries: Vec<&SurfaceModuleConfig> = order
        .iter()
        .filter(|m| m.enabled && registry.contains_key(&m.id))
        .collect();

    let count = enabled_entries.len();
    let mut ordinals: HashMap<&str, usize> = HashMap::new();
    let middle: LayoutNode = match count {
        0 => LayoutNode::Spacer {
            width: LayoutLength::Fill,
            height: LayoutLength::Fill,
        },
        1 => {
            let entry = enabled_entries[0];
            let slot_id = entry.effective_slot_id(0);
            build_lock_tile(entry, &slot_id, registry, 1, true)
        }
        _ => {
            let tiles: Vec<LayoutNode> = enabled_entries
                .iter()
                .enumerate()
                .map(|(idx, entry)| {
                    let ord = ordinals.entry(entry.id.as_str()).or_insert(0);
                    let slot_id = entry.effective_slot_id(*ord);
                    *ord += 1;
                    build_lock_tile(entry, &slot_id, registry, count, idx == 0 && count <= 3)
                })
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
        scale: None,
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

/// Recursively inject a `ModuleScope` into any built-in or plugin `LayoutNode` fragment.
pub fn apply_module_scope(node: &mut LayoutNode, scope: &ModuleScope) {
    if scope.is_empty() {
        return;
    }
    let clean = |opt: &Option<String>| {
        opt.as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(str::to_string)
    };
    let ns_override = clean(&scope.namespace);
    let key_override = clean(&scope.key_filter);
    let title_override = clean(&scope.title);
    let agent_src = clean(&scope.agent_source);
    let agent_prefix = clean(&scope.agent_id_prefix);
    let agent_tag = clean(&scope.agent_tag);
    let widget_prefix = clean(&scope.widget_id_prefix);

    match node {
        LayoutNode::SlotAgentList {
            filter_source,
            filter_id_prefix,
            filter_tag,
            ..
        } => {
            if let Some(v) = agent_src {
                *filter_source = Some(v);
            }
            if let Some(v) = agent_prefix {
                *filter_id_prefix = Some(v);
            }
            if let Some(v) = agent_tag {
                *filter_tag = Some(v);
            }
        }
        LayoutNode::SlotWidgetGrid {
            filter_id_prefix, ..
        } => {
            if let Some(v) = widget_prefix {
                *filter_id_prefix = Some(v);
            }
        }
        LayoutNode::SlotLogStream { filter_source, .. } => {
            if let Some(v) = agent_src {
                *filter_source = Some(v);
            }
        }
        LayoutNode::SlotChannelView {
            namespace,
            key_filter,
            title,
            ..
        } => {
            if let Some(v) = ns_override {
                *namespace = v;
            }
            if let Some(v) = key_override {
                *key_filter = Some(v);
            }
            if let Some(v) = title_override {
                *title = Some(v);
            }
        }
        LayoutNode::SlotChannelFeed {
            namespace,
            key_filter,
            title,
            ..
        } => {
            if let Some(v) = ns_override {
                *namespace = v;
            }
            if let Some(v) = key_override {
                *key_filter = Some(v);
            }
            if let Some(v) = title_override {
                *title = Some(v);
            }
        }
        LayoutNode::SlotStage {
            namespace,
            key_filter,
            title,
            ..
        } => {
            if let Some(v) = ns_override {
                *namespace = v;
            }
            if let Some(v) = key_override {
                *key_filter = Some(v);
            }
            if let Some(v) = title_override {
                *title = Some(v);
            }
        }
        LayoutNode::TerminalFeed {
            namespace,
            key_filter,
            title,
            ..
        } => {
            if let Some(v) = ns_override {
                *namespace = v;
            }
            if let Some(v) = key_override {
                *key_filter = Some(v);
            }
            if let Some(v) = title_override {
                *title = Some(v);
            }
        }
        LayoutNode::Ticker {
            namespace,
            key_filter,
            ..
        } => {
            if let Some(v) = ns_override {
                *namespace = Some(v);
            }
            if let Some(v) = key_override {
                *key_filter = Some(v);
            }
        }
        LayoutNode::Column { children, .. }
        | LayoutNode::Row { children, .. }
        | LayoutNode::BentoGrid { children, .. }
        | LayoutNode::Carousel { children, .. } => {
            for child in children {
                apply_module_scope(child, scope);
            }
        }
        LayoutNode::Card { child, .. }
        | LayoutNode::Scroll { child, .. }
        | LayoutNode::Anchor { child, .. } => {
            apply_module_scope(child, scope);
        }
        LayoutNode::Spacer { .. }
        | LayoutNode::Divider { .. }
        | LayoutNode::Text { .. }
        | LayoutNode::Badge { .. }
        | LayoutNode::ProgressBar { .. }
        | LayoutNode::SlotStatusBar
        | LayoutNode::SlotClock { .. }
        | LayoutNode::SlotUnlockHud
        | LayoutNode::PixelCanvas { .. }
        | LayoutNode::ActionButton { .. }
        | LayoutNode::Sparkline { .. }
        | LayoutNode::SlotModule { .. } => {}
    }
}

/// Recursively expand `LayoutNode::SlotModule` nodes against the live module registry,
/// applying optional `ModuleScope` overrides and wrapping each expanded fragment in an
/// `Anchor { id, kind: "module" }` so spatial overlays (`cat-paw:roamer`, etc.) and
/// `GET /api/v1/geometry` automatically discover it.
pub fn expand_slot_modules(node: &mut LayoutNode, registry: &HashMap<String, ModuleRegistration>) {
    expand_slot_modules_inner(node, registry, 0);
}

fn expand_slot_modules_inner(
    node: &mut LayoutNode,
    registry: &HashMap<String, ModuleRegistration>,
    depth: usize,
) {
    const MAX_DEPTH: usize = 4;
    match node {
        LayoutNode::SlotModule { id, scope } => {
            if depth >= MAX_DEPTH {
                *node = LayoutNode::Spacer {
                    width: LayoutLength::Shrink,
                    height: LayoutLength::Shrink,
                };
                return;
            }
            if let Some(reg) = registry.get(id.as_str()) {
                let mut child = reg.node.clone();
                if let Some(sc) = scope.as_ref() {
                    apply_module_scope(&mut child, sc);
                }
                expand_slot_modules_inner(&mut child, registry, depth + 1);
                let anchor_id = id.clone();
                *node = LayoutNode::Anchor {
                    id: anchor_id,
                    kind: "module".into(),
                    child: Box::new(child),
                };
            } else {
                *node = LayoutNode::Spacer {
                    width: LayoutLength::Shrink,
                    height: LayoutLength::Shrink,
                };
            }
        }
        LayoutNode::Column { children, .. }
        | LayoutNode::Row { children, .. }
        | LayoutNode::BentoGrid { children, .. }
        | LayoutNode::Carousel { children, .. } => {
            for child in children {
                expand_slot_modules_inner(child, registry, depth);
            }
        }
        LayoutNode::Card { child, .. }
        | LayoutNode::Scroll { child, .. }
        | LayoutNode::Anchor { child, .. } => {
            expand_slot_modules_inner(child, registry, depth);
        }
        _ => {}
    }
}

/// Build one zero-scroll Bento tile for the Lock Screen.
fn build_lock_tile(
    entry: &SurfaceModuleConfig,
    slot_id: &str,
    registry: &HashMap<String, ModuleRegistration>,
    total_modules: usize,
    is_hero: bool,
) -> LayoutNode {
    let compact = !is_hero || total_modules >= 4;
    let (default_heading, mut body) = match entry.id.as_str() {
        BUILTIN_MOD_AGENTS => (
            "AGENT TELEMETRY".to_string(),
            LayoutNode::SlotAgentList {
                compact,
                max_items: None,
                filter_source: None,
                filter_id_prefix: None,
                filter_tag: None,
                only_active: false,
                show_empty_hint: true,
                fit: Default::default(),
            },
        ),
        BUILTIN_MOD_WIDGETS => (
            "WIDGETS & METRICS".to_string(),
            LayoutNode::SlotWidgetGrid {
                max_items: None,
                compact,
                filter_id_prefix: None,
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
                key_filter: None,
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
    apply_module_scope(&mut body, &entry.scope);
    let heading = entry
        .scope
        .title
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(|s| s.to_uppercase())
        .unwrap_or(default_heading);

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
        id: slot_id.to_string(),
        kind: "module".into(),
        child: Box::new(tile),
    }
}

/// Compose any unlocked multi-instance Panel dynamically from its ordered scoped module list.
pub fn compose_panel_document(
    panel: &PanelSpec,
    registry: &HashMap<String, ModuleRegistration>,
) -> LayoutDocument {
    let spacious = panel.base_z == PanelZOrder::Bottom;
    let padding = if spacious { 20.0 } else { 16.0 };
    let spacing = if spacious { 14.0 } else { 10.0 };
    let max_items = if spacious { 12 } else { 10 };
    let log_height = if spacious { 185.0 } else { 155.0 };
    let body_children = build_compact_module_stack(&panel.modules, registry, max_items, log_height);

    let badge_label = if panel.title.trim().is_empty() {
        "VEIL PANEL".to_string()
    } else {
        panel.title.trim().to_uppercase()
    };

    let mut header_children = vec![LayoutNode::Badge {
        label: badge_label,
        color: Some(ColorSpec::Accent),
    }];
    let shows_agents = panel
        .modules
        .iter()
        .any(|m| m.enabled && m.id == BUILTIN_MOD_AGENTS);
    if !spacious && shows_agents {
        header_children.push(LayoutNode::Text {
            content: "{{status.active_agents}} active".into(),
            size: 12.0,
            color: Some(ColorSpec::TextSecondary),
            monospace: false,
        });
    }
    header_children.push(LayoutNode::Spacer {
        width: LayoutLength::Fill,
        height: LayoutLength::Shrink,
    });
    header_children.push(LayoutNode::Text {
        content: "{{now.time}}".into(),
        size: if spacious { 15.0 } else { 12.0 },
        color: Some(if spacious {
            ColorSpec::TextPrimary
        } else {
            ColorSpec::TextMuted
        }),
        monospace: true,
    });

    LayoutDocument {
        background: Some(ColorSpec::BgSurface),
        opacity: Some(1.0),
        padding: [0.0, 0.0],
        scale: None,
        root: LayoutNode::Card {
            title: None,
            padding,
            width: LayoutLength::Fill,
            height: LayoutLength::Fill,
            background: Some(ColorSpec::BgSurface),
            border: Some(ColorSpec::Border),
            radius: Some(8.0),
            child: Box::new(LayoutNode::Column {
                spacing,
                padding: [0.0, 0.0],
                width: LayoutLength::Fill,
                height: LayoutLength::Fill,
                align: LayoutAlign::Start,
                children: vec![
                    LayoutNode::Row {
                        spacing: if spacious { 10.0 } else { 8.0 },
                        padding: [0.0, 0.0],
                        width: LayoutLength::Fill,
                        height: LayoutLength::Shrink,
                        align: LayoutAlign::Center,
                        children: header_children,
                    },
                    LayoutNode::Divider {
                        color: Some(ColorSpec::Border),
                        thickness: 1.0,
                    },
                    LayoutNode::Scroll {
                        width: LayoutLength::Fill,
                        height: LayoutLength::Fill,
                        child: Box::new(LayoutNode::Column {
                            spacing: if spacious { 12.0 } else { 10.0 },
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
    let mut ordinals: HashMap<&str, usize> = HashMap::new();
    for entry in order {
        if !entry.enabled {
            continue;
        }
        let ord = ordinals.entry(entry.id.as_str()).or_insert(0);
        let slot_id = entry.effective_slot_id(*ord);
        *ord += 1;

        let mut node = match entry.id.as_str() {
            BUILTIN_MOD_AGENTS => Some(LayoutNode::SlotAgentList {
                compact: true,
                max_items: Some(max_items),
                filter_source: None,
                filter_id_prefix: None,
                filter_tag: None,
                only_active: false,
                show_empty_hint: false,
                fit: Default::default(),
            }),
            BUILTIN_MOD_WIDGETS => Some(LayoutNode::SlotWidgetGrid {
                max_items: Some(max_items),
                compact: true,
                filter_id_prefix: None,
            }),
            BUILTIN_MOD_LOGS => Some(LayoutNode::SlotLogStream {
                limit: 14,
                filter_source: None,
                height: LayoutLength::Fixed(log_height),
            }),
            BUILTIN_MOD_STAGE => Some(LayoutNode::SlotStage {
                namespace: "stage".into(),
                key_filter: None,
                title: None,
                interval_secs: 8,
                empty_text: None,
            }),
            other => registry.get(other).map(|reg| reg.node.clone()),
        };
        if let Some(ref mut child) = node {
            apply_module_scope(child, &entry.scope);
            let custom_title = entry
                .scope
                .title
                .as_deref()
                .map(str::trim)
                .filter(|s| !s.is_empty());
            let wrapped_child = if let Some(heading) = custom_title {
                // Only prepend a section heading for slots that do not render their own title header.
                let needs_heading = matches!(
                    child,
                    LayoutNode::SlotAgentList { .. }
                        | LayoutNode::SlotWidgetGrid { .. }
                        | LayoutNode::SlotLogStream { .. }
                );
                if needs_heading {
                    LayoutNode::Column {
                        spacing: 4.0,
                        padding: [0.0, 0.0],
                        width: LayoutLength::Fill,
                        height: LayoutLength::Shrink,
                        align: LayoutAlign::Start,
                        children: vec![
                            LayoutNode::Text {
                                content: heading.to_uppercase(),
                                size: 11.0,
                                color: Some(ColorSpec::TextSecondary),
                                monospace: false,
                            },
                            child.clone(),
                        ],
                    }
                } else {
                    child.clone()
                }
            } else {
                child.clone()
            };
            children.push(LayoutNode::Anchor {
                id: slot_id,
                kind: "module".into(),
                child: Box::new(wrapped_child),
            });
        }
    }
    if children.is_empty() {
        children.push(LayoutNode::Text {
            content: "No modules enabled — configure modules in Control Center → Panels.".into(),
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
        scale: None,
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
        scale: None,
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
        scale: None,
        root: LayoutNode::Spacer {
            width: LayoutLength::Fill,
            height: LayoutLength::Fill,
        },
    }
}
