//! Universal native GPU `LayoutDocument` renderer for all 3 Veil surfaces (`Lock`, `Hud`, `Desktop`).
//! Both official built-in layouts and third-party Layout plugins render through this exact same pipeline.

use chrono::{DateTime, Local, Utc};
use iced::widget::{Column, Row, column, container, progress_bar, row, scrollable, space, text};
use iced::{Alignment, Border, Color, Element, Length, Padding};
use veil_core::{Rgba, VeilConfig, VeilTheme};
use veil_protocol::{
    AgentReport, AgentStatus, ColorSpec, DashboardSnapshot, LayoutAlign, LayoutDocument,
    LayoutLength, LayoutNode, LockMode, LogEntry, LogLevel, SurfaceKind, WidgetItem, WidgetTone,
};

pub struct ViewContext<'a> {
    pub surface: SurfaceKind,
    pub snapshot: &'a DashboardSnapshot,
    pub config: &'a VeilConfig,
    pub theme: &'a VeilTheme,
    pub now: DateTime<Local>,
    pub password_len: usize,
    pub feedback: &'a str,
    pub feedback_is_error: bool,
    pub is_primary: bool,
    pub monitor_name: &'a str,
}

fn c(rgba: Rgba) -> Color {
    Color::from_rgba(rgba.r, rgba.g, rgba.b, rgba.a)
}

fn resolve_color(spec: &ColorSpec, theme: &VeilTheme) -> Color {
    match spec {
        ColorSpec::BgPrimary => c(theme.bg_primary_rgba()),
        ColorSpec::BgSurface => c(theme.bg_surface_rgba()),
        ColorSpec::BgElevated => c(theme.bg_elevated_rgba()),
        ColorSpec::Border => c(theme.border_rgba()),
        ColorSpec::TextPrimary => c(theme.text_primary_rgba()),
        ColorSpec::TextSecondary => c(theme.text_secondary_rgba()),
        ColorSpec::TextMuted => c(theme.text_muted_rgba()),
        ColorSpec::Accent => c(theme.accent_rgba()),
        ColorSpec::Info => c(theme.info_rgba()),
        ColorSpec::Success => c(theme.success_rgba()),
        ColorSpec::Warn => c(theme.warn_rgba()),
        ColorSpec::Danger => c(theme.danger_rgba()),
        ColorSpec::Transparent => Color::TRANSPARENT,
        ColorSpec::Hex(hex) => Rgba::from_hex(hex).map(c).unwrap_or(Color::WHITE),
    }
}

fn resolve_length(len: LayoutLength) -> Length {
    match len {
        LayoutLength::Shrink => Length::Shrink,
        LayoutLength::Fill => Length::Fill,
        LayoutLength::FillPortion(p) => Length::FillPortion(p.max(1)),
        LayoutLength::Fixed(px) => Length::Fixed(px.max(0.0)),
    }
}

fn resolve_align(align: LayoutAlign) -> Alignment {
    match align {
        LayoutAlign::Start => Alignment::Start,
        LayoutAlign::Center => Alignment::Center,
        LayoutAlign::End => Alignment::End,
    }
}

/// Render a declarative `LayoutDocument` onto any surface (`Lock`, `Hud`, `Desktop`).
pub fn render_surface<'a, M: 'a>(
    ctx: &ViewContext<'a>,
    document: &'a LayoutDocument,
) -> Element<'a, M> {
    let default_alpha = match ctx.surface {
        SurfaceKind::Lock => ctx.config.display.opacity.clamp(0.5, 1.0),
        SurfaceKind::Hud | SurfaceKind::Desktop => 0.0,
    };
    let alpha = document.opacity.unwrap_or(default_alpha).clamp(0.0, 1.0);
    let bg_color = match &document.background {
        Some(ColorSpec::Transparent) => Color::TRANSPARENT,
        Some(spec) => {
            let mut col = resolve_color(spec, ctx.theme);
            col.a = alpha;
            col
        }
        None => c(ctx.theme.bg_primary_rgba().with_alpha(alpha)),
    };

    let mut content = render_node(ctx, &document.root);

    // Kernel Security Guarantee: a third-party Lock Layout Plugin can NEVER lock the user out
    // by omitting `SlotUnlockHud` on the primary monitor.
    if ctx.surface == SurfaceKind::Lock && ctx.is_primary && !document.contains_unlock_hud() {
        content = column![
            container(content)
                .width(Length::Fill)
                .height(Length::Fill),
            space().height(12),
            render_unlock_hud(ctx),
        ]
        .width(Length::Fill)
        .height(Length::Fill)
        .into();
    }

    let pad = Padding::from([document.padding[0], document.padding[1]]);

    container(content)
        .padding(pad)
        .width(Length::Fill)
        .height(Length::Fill)
        .style(move |_| container::Style {
            background: if bg_color.a > 0.001 {
                Some(bg_color.into())
            } else {
                None
            },
            ..Default::default()
        })
        .into()
}

fn render_node<'a, M: 'a>(ctx: &ViewContext<'a>, node: &'a LayoutNode) -> Element<'a, M> {
    match node {
        LayoutNode::Column {
            spacing,
            padding,
            width,
            height,
            align,
            children,
        } => {
            let mut col = Column::new()
                .spacing(*spacing)
                .padding(Padding::from([padding[0], padding[1]]))
                .width(resolve_length(*width))
                .height(resolve_length(*height))
                .align_x(resolve_align(*align));
            for child in children {
                col = col.push(render_node(ctx, child));
            }
            col.into()
        }
        LayoutNode::Row {
            spacing,
            padding,
            width,
            height,
            align,
            children,
        } => {
            let mut r = Row::new()
                .spacing(*spacing)
                .padding(Padding::from([padding[0], padding[1]]))
                .width(resolve_length(*width))
                .height(resolve_length(*height))
                .align_y(resolve_align(*align));
            for child in children {
                r = r.push(render_node(ctx, child));
            }
            r.into()
        }
        LayoutNode::Card {
            title,
            padding,
            width,
            height,
            background,
            border,
            radius,
            child,
        } => {
            let bg = background
                .as_ref()
                .map(|s| resolve_color(s, ctx.theme))
                .unwrap_or_else(|| c(ctx.theme.bg_surface_rgba()));
            let border_col = border
                .as_ref()
                .map(|s| resolve_color(s, ctx.theme))
                .unwrap_or_else(|| c(ctx.theme.border_rgba()));
            let rad = radius.unwrap_or(ctx.theme.card_radius);

            let inner: Element<'a, M> = if let Some(t) = title {
                let heading = interpolate_template(t, ctx);
                column![
                    text(heading)
                        .size(12)
                        .color(c(ctx.theme.text_secondary_rgba())),
                    space().height(8),
                    render_node(ctx, child),
                ]
                .width(Length::Fill)
                .into()
            } else {
                render_node(ctx, child)
            };

            container(inner)
                .padding(*padding)
                .width(resolve_length(*width))
                .height(resolve_length(*height))
                .style(move |_| container::Style {
                    background: Some(bg.into()),
                    border: Border {
                        color: border_col,
                        width: 1.0,
                        radius: rad.into(),
                    },
                    ..Default::default()
                })
                .into()
        }
        LayoutNode::Scroll {
            width,
            height,
            child,
        } => scrollable(render_node(ctx, child))
            .width(resolve_length(*width))
            .height(resolve_length(*height))
            .into(),
        LayoutNode::Spacer { width, height } => space()
            .width(resolve_length(*width))
            .height(resolve_length(*height))
            .into(),
        LayoutNode::Divider { color, thickness } => {
            let col = color
                .as_ref()
                .map(|s| resolve_color(s, ctx.theme))
                .unwrap_or_else(|| c(ctx.theme.border_rgba()));
            container(space())
                .width(Length::Fill)
                .height(Length::Fixed(thickness.max(1.0)))
                .style(move |_| container::Style {
                    background: Some(col.into()),
                    ..Default::default()
                })
                .into()
        }
        LayoutNode::Text {
            content,
            size,
            color,
        } => {
            let rendered = interpolate_template(content, ctx);
            let col = color
                .as_ref()
                .map(|s| resolve_color(s, ctx.theme))
                .unwrap_or_else(|| c(ctx.theme.text_primary_rgba()));
            text(rendered).size(*size).color(col).into()
        }
        LayoutNode::Badge { label, color } => {
            let rendered = interpolate_template(label, ctx);
            let col = color
                .as_ref()
                .map(|s| resolve_color(s, ctx.theme))
                .unwrap_or_else(|| c(ctx.theme.accent_rgba()));
            pill(rendered, col)
        }
        LayoutNode::ProgressBar {
            value,
            girth,
            color,
        } => {
            let col = color
                .as_ref()
                .map(|s| resolve_color(s, ctx.theme))
                .unwrap_or_else(|| c(ctx.theme.accent_rgba()));
            let bg = c(ctx.theme.bg_elevated_rgba());
            progress_bar(0.0..=100.0, value.clamp(0.0, 100.0))
                .girth(*girth)
                .style(move |_| progress_bar::Style {
                    background: bg.into(),
                    bar: col.into(),
                    border: Border {
                        radius: (girth / 2.0).into(),
                        ..Default::default()
                    },
                })
                .into()
        }
        LayoutNode::SlotStatusBar => render_top_status_bar(ctx),
        LayoutNode::SlotClock {
            size,
            show_date,
            show_seconds,
            align,
        } => {
            let txt = c(ctx.theme.text_primary_rgba());
            let secondary = c(ctx.theme.text_secondary_rgba());
            let use_secs = *show_seconds && ctx.config.display.show_seconds;
            let time_str = ctx
                .now
                .format(if use_secs { "%H:%M:%S" } else { "%H:%M" })
                .to_string();
            let mut col = column![text(time_str).size(*size).color(txt)]
                .align_x(resolve_align(*align))
                .spacing(2);
            if *show_date {
                let date_str = ctx.now.format("%A, %B %d, %Y").to_string();
                col = col.push(text(date_str).size(15).color(secondary));
            }
            col.into()
        }
        LayoutNode::SlotAgentList {
            compact,
            max_items,
            filter_source,
            only_active,
            show_empty_hint,
        } => render_agent_list_slot(
            ctx,
            *compact,
            *max_items,
            filter_source.as_deref(),
            *only_active,
            *show_empty_hint,
        ),
        LayoutNode::SlotWidgetGrid { max_items, compact } => {
            render_widget_grid_slot(ctx, *max_items, *compact)
        }
        LayoutNode::SlotLogStream {
            limit,
            filter_source,
        } => render_log_panel(ctx, *limit, filter_source.as_deref()),
        LayoutNode::SlotUnlockHud => render_unlock_hud(ctx),
        LayoutNode::SlotChannelView {
            namespace,
            title,
            max_items,
        } => render_channel_view_slot(ctx, namespace, title.as_deref(), *max_items),
    }
}

/// Interpolate live `{{...}}` template tokens against the current Bus snapshot.
pub fn interpolate_template(template: &str, ctx: &ViewContext<'_>) -> String {
    if !template.contains("{{") {
        return template.to_string();
    }

    let time_fmt = if ctx.config.display.show_seconds {
        "%H:%M:%S"
    } else {
        "%H:%M"
    };
    let locked_elapsed = ctx
        .snapshot
        .status
        .locked_since
        .map(format_elapsed)
        .unwrap_or_else(|| "0s".into());

    let mut out = template
        .replace("{{now.time}}", &ctx.now.format(time_fmt).to_string())
        .replace("{{now.date}}", &ctx.now.format("%Y-%m-%d").to_string())
        .replace("{{headline}}", &ctx.config.general.headline)
        .replace("{{monitor}}", ctx.monitor_name)
        .replace("{{theme}}", &ctx.theme.name)
        .replace(
            "{{status.active_agents}}",
            &ctx.snapshot.status.active_agents.to_string(),
        )
        .replace(
            "{{status.total_agents}}",
            &ctx.snapshot.agents.len().to_string(),
        )
        .replace(
            "{{status.attention_count}}",
            &ctx.snapshot.status.attention_count.to_string(),
        )
        .replace(
            "{{status.widget_count}}",
            &ctx.snapshot.widgets.len().to_string(),
        )
        .replace(
            "{{status.active_plugins}}",
            &ctx.snapshot.status.active_plugins.to_string(),
        )
        .replace("{{status.locked_elapsed}}", &locked_elapsed);

    // Resolve `{{channel.<namespace>.<key>}}` tokens dynamically from custom Bus channels.
    while let Some(start) = out.find("{{channel.") {
        let rest = &out[start + 10..];
        let Some(end) = rest.find("}}") else {
            break;
        };
        let path = &rest[..end];
        let replacement = if let Some((ns, key)) = path.split_once('.') {
            ctx.snapshot
                .channels
                .get(ns)
                .and_then(|m| m.get(key))
                .map(|entry| format_json_value(&entry.value))
                .unwrap_or_else(|| "—".into())
        } else {
            "—".into()
        };
        out.replace_range(start..start + 10 + end + 2, &replacement);
    }

    out
}

fn format_json_value(v: &serde_json::Value) -> String {
    match v {
        serde_json::Value::String(s) => s.clone(),
        serde_json::Value::Null => "—".into(),
        other => other.to_string(),
    }
}

fn render_top_status_bar<'a, M: 'a>(ctx: &ViewContext<'a>) -> Element<'a, M> {
    let accent = c(ctx.theme.accent_rgba());
    let success = c(ctx.theme.success_rgba());
    let warn = c(ctx.theme.warn_rgba());
    let muted = c(ctx.theme.text_muted_rgba());

    let (mode_label, mode_color) = match ctx.snapshot.status.lock_mode {
        LockMode::Ghost => ("GHOST OVERLAY · CUA PASSTHROUGH", accent),
        LockMode::Strict => ("STRICT OVERLAY · ALL INPUT BLOCKED", warn),
    };

    let watchdog_pill = if ctx.snapshot.status.watchdog_armed {
        pill("WATCHDOG ARMED", success)
    } else {
        pill("WATCHDOG OFF", muted)
    };

    let awake_pill = if ctx.snapshot.status.keep_awake {
        pill("KEEP-AWAKE ON", success)
    } else {
        pill("KEEP-AWAKE OFF", muted)
    };

    let mut left_pills = row![
        pill("VEIL", accent),
        pill(mode_label, mode_color),
        watchdog_pill,
        awake_pill,
    ]
    .spacing(10)
    .align_y(Alignment::Center);

    if ctx.snapshot.status.attention_count > 0 {
        left_pills = left_pills.push(pill(
            format!("{} NEEDS ATTENTION", ctx.snapshot.status.attention_count),
            warn,
        ));
    }

    let lock_elapsed = ctx
        .snapshot
        .status
        .locked_since
        .map(format_elapsed)
        .unwrap_or_else(|| "0s".into());

    let right_meta = text(format!(
        "Locked {} · {} monitor(s) · {} plugin(s) · theme: {}",
        lock_elapsed,
        ctx.snapshot.status.monitors,
        ctx.snapshot.status.active_plugins,
        ctx.theme.name
    ))
    .size(13)
    .color(muted);

    row![left_pills, space().width(Length::Fill), right_meta]
        .width(Length::Fill)
        .align_y(Alignment::Center)
        .into()
}

fn render_agent_list_slot<'a, M: 'a>(
    ctx: &ViewContext<'a>,
    compact: bool,
    max_items: Option<usize>,
    filter_source: Option<&str>,
    only_active: bool,
    show_empty_hint: bool,
) -> Element<'a, M> {
    let secondary = c(ctx.theme.text_secondary_rgba());
    let muted = c(ctx.theme.text_muted_rgba());
    let surface = c(ctx.theme.bg_surface_rgba());
    let border = c(ctx.theme.border_rgba());
    let radius = ctx.theme.card_radius;

    let filtered: Vec<&AgentReport> = ctx
        .snapshot
        .agents
        .iter()
        .filter(|a| {
            if only_active
                && !matches!(
                    a.status,
                    AgentStatus::Running | AgentStatus::WaitingAttention | AgentStatus::Pending
                )
            {
                return false;
            }
            if let Some(src) = filter_source {
                return a.source.as_deref() == Some(src);
            }
            true
        })
        .take(max_items.unwrap_or(usize::MAX))
        .collect();

    if filtered.is_empty() {
        if !show_empty_hint {
            return text("No active agents").size(12).color(muted).into();
        }
        return container(
            column![
                text("No active agents reporting yet")
                    .size(18)
                    .color(secondary),
                space().height(8),
                text("Push live status from any CLI, Plugin (e.g. agent-radar), or HTTP endpoint:")
                    .size(13)
                    .color(muted),
                space().height(6),
                text("veil report --id claude-1 --title \"Claude Code\" --status running --progress 65 --step \"Running tests\"")
                    .size(12)
                    .color(c(ctx.theme.accent_rgba())),
            ]
            .align_x(Alignment::Center)
            .spacing(2),
        )
        .width(Length::Fill)
        .height(Length::Fill)
        .center_x(Length::Fill)
        .center_y(Length::Fill)
        .style(move |_| container::Style {
            background: Some(surface.into()),
            border: Border {
                color: border,
                width: 1.0,
                radius: radius.into(),
            },
            ..Default::default()
        })
        .into();
    }

    let mut list = Column::new()
        .spacing(if compact { 8 } else { 12 })
        .width(Length::Fill);
    for agent in filtered {
        list = list.push(render_agent_card(agent, ctx.theme, compact));
    }

    if compact {
        list.into()
    } else {
        scrollable(list)
            .width(Length::Fill)
            .height(Length::Fill)
            .into()
    }
}

fn render_agent_card<'a, M: 'a>(
    agent: &'a AgentReport,
    theme: &'a VeilTheme,
    compact: bool,
) -> Element<'a, M> {
    let surface = c(theme.bg_surface_rgba());
    let txt = c(theme.text_primary_rgba());
    let secondary = c(theme.text_secondary_rgba());
    let muted = c(theme.text_muted_rgba());
    let radius = if compact { 10.0 } else { theme.card_radius };

    let status_color = match agent.status {
        AgentStatus::Running => c(theme.info_rgba()),
        AgentStatus::WaitingAttention => c(theme.warn_rgba()),
        AgentStatus::Done => c(theme.success_rgba()),
        AgentStatus::Failed => c(theme.danger_rgba()),
        AgentStatus::Pending => c(theme.text_secondary_rgba()),
        AgentStatus::Stale => c(theme.text_muted_rgba()),
    };

    let border_color = if agent.status.needs_attention() {
        status_color
    } else {
        c(theme.border_rgba())
    };
    let border_width = if agent.status.needs_attention() {
        1.5
    } else {
        1.0
    };

    let mut header = Row::new()
        .spacing(if compact { 6 } else { 10 })
        .align_y(Alignment::Center);
    header = header.push(pill(agent.status.label(), status_color));
    header = header.push(
        text(agent.title.as_str())
            .size(if compact { 13 } else { 16 })
            .color(txt),
    );
    if !compact && let Some(src) = &agent.source {
        header = header.push(text(format!("[{src}]")).size(12).color(muted));
    }
    if !compact && agent.pinned {
        header = header.push(text("PINNED").size(11).color(c(theme.accent_rgba())));
    }
    header = header.push(space().width(Length::Fill));
    header = header.push(
        text(if compact {
            format_elapsed(agent.started_at)
        } else {
            format!(
                "elapsed {} · updated {} ago",
                format_elapsed(agent.started_at),
                format_elapsed(agent.updated_at)
            )
        })
        .size(if compact { 11 } else { 12 })
        .color(muted),
    );

    let mut card = Column::new()
        .spacing(if compact { 4 } else { 8 })
        .push(header);

    if let Some(step) = &agent.step {
        card = card.push(
            text(step.as_str())
                .size(if compact { 11 } else { 14 })
                .color(secondary),
        );
    }

    if let Some(pct) = agent.progress {
        let bar_bg = c(theme.bg_elevated_rgba());
        let bar = progress_bar(0.0..=100.0, pct)
            .girth(if compact { 5 } else { 8 })
            .style(move |_| progress_bar::Style {
                background: bar_bg.into(),
                bar: status_color.into(),
                border: Border {
                    radius: 4.0.into(),
                    ..Default::default()
                },
            });
        card = card.push(
            row![
                bar,
                space().width(8),
                text(format!("{pct:.0}%"))
                    .size(if compact { 11 } else { 13 })
                    .color(status_color),
            ]
            .align_y(Alignment::Center),
        );
    }

    if !compact && !agent.tags.is_empty() {
        let tags_line = agent
            .tags
            .iter()
            .map(|t| format!("#{t}"))
            .collect::<Vec<_>>()
            .join("  ");
        card = card.push(text(tags_line).size(11).color(muted));
    }

    container(card)
        .padding(if compact { 10 } else { 16 })
        .width(Length::Fill)
        .style(move |_| container::Style {
            background: Some(surface.into()),
            border: Border {
                color: border_color,
                width: border_width,
                radius: radius.into(),
            },
            ..Default::default()
        })
        .into()
}

fn render_widget_grid_slot<'a, M: 'a>(
    ctx: &ViewContext<'a>,
    max_items: Option<usize>,
    compact: bool,
) -> Element<'a, M> {
    let muted = c(ctx.theme.text_muted_rgba());
    let surface = c(ctx.theme.bg_surface_rgba());
    let border = c(ctx.theme.border_rgba());
    let radius = ctx.theme.card_radius;

    if ctx.snapshot.widgets.is_empty() {
        if compact {
            return space().height(0).into();
        }
        return container(
            text("No custom widgets pushed (`veil widget set ...`)")
                .size(12)
                .color(muted),
        )
        .padding(14)
        .width(Length::Fill)
        .style(move |_| container::Style {
            background: Some(surface.into()),
            border: Border {
                color: border,
                width: 1.0,
                radius: radius.into(),
            },
            ..Default::default()
        })
        .into();
    }

    let mut w_col = Column::new()
        .spacing(if compact { 6 } else { 10 })
        .width(Length::Fill);
    for w in ctx
        .snapshot
        .widgets
        .iter()
        .take(max_items.unwrap_or(usize::MAX))
    {
        w_col = w_col.push(render_widget_card(w, ctx.theme, compact));
    }
    w_col.into()
}

fn render_widget_card<'a, M: 'a>(
    w: &'a WidgetItem,
    theme: &'a VeilTheme,
    compact: bool,
) -> Element<'a, M> {
    let surface = c(theme.bg_surface_rgba());
    let txt = c(theme.text_primary_rgba());
    let muted = c(theme.text_muted_rgba());
    let radius = if compact { 8.0 } else { theme.card_radius };

    let tone_color = match w.tone {
        WidgetTone::Neutral => c(theme.text_secondary_rgba()),
        WidgetTone::Info => c(theme.info_rgba()),
        WidgetTone::Success => c(theme.success_rgba()),
        WidgetTone::Warn => c(theme.warn_rgba()),
        WidgetTone::Danger => c(theme.danger_rgba()),
    };

    let mut content = column![
        row![
            text(w.label.as_str())
                .size(if compact { 11 } else { 12 })
                .color(muted),
            space().width(Length::Fill),
            text(w.value.as_str())
                .size(if compact { 14 } else { 18 })
                .color(txt),
        ]
        .align_y(Alignment::Center),
    ]
    .spacing(if compact { 4 } else { 6 });

    if !compact && let Some(sub) = &w.subtext {
        content = content.push(text(sub.as_str()).size(12).color(tone_color));
    }

    if let Some(pct) = w.progress {
        let bar_bg = c(theme.bg_elevated_rgba());
        content = content.push(
            progress_bar(0.0..=100.0, pct)
                .girth(if compact { 4 } else { 6 })
                .style(move |_| progress_bar::Style {
                    background: bar_bg.into(),
                    bar: tone_color.into(),
                    border: Border {
                        radius: 3.0.into(),
                        ..Default::default()
                    },
                }),
        );
    }

    let border = c(theme.border_rgba());
    container(content)
        .padding(if compact { 10 } else { 14 })
        .width(Length::Fill)
        .style(move |_| container::Style {
            background: Some(surface.into()),
            border: Border {
                color: border,
                width: 1.0,
                radius: radius.into(),
            },
            ..Default::default()
        })
        .into()
}

fn render_log_panel<'a, M: 'a>(
    ctx: &ViewContext<'a>,
    limit: usize,
    filter_source: Option<&str>,
) -> Element<'a, M> {
    let surface = c(ctx.theme.bg_surface_rgba());
    let border = c(ctx.theme.border_rgba());
    let muted = c(ctx.theme.text_muted_rgba());
    let radius = ctx.theme.card_radius;

    let filtered: Vec<&LogEntry> = ctx
        .snapshot
        .logs
        .iter()
        .filter(|e| filter_source.is_none_or(|src| e.source == src))
        .collect();

    let mut lines = Column::new().spacing(6).width(Length::Fill);
    let total = filtered.len();
    let skip = total.saturating_sub(limit);

    if total == 0 {
        lines = lines.push(text("Waiting for events...").size(12).color(muted));
    } else {
        for entry in filtered.into_iter().skip(skip) {
            lines = lines.push(render_log_line(entry, ctx.theme));
        }
    }

    container(scrollable(lines).width(Length::Fill).height(Length::Fill))
        .padding(14)
        .width(Length::Fill)
        .height(Length::Fill)
        .style(move |_| container::Style {
            background: Some(surface.into()),
            border: Border {
                color: border,
                width: 1.0,
                radius: radius.into(),
            },
            ..Default::default()
        })
        .into()
}

fn render_log_line<'a, M: 'a>(entry: &'a LogEntry, theme: &'a VeilTheme) -> Element<'a, M> {
    let ts = entry
        .timestamp
        .with_timezone(&Local)
        .format("%H:%M:%S")
        .to_string();
    let lvl_color = match entry.level {
        LogLevel::Info => c(theme.text_secondary_rgba()),
        LogLevel::Success => c(theme.success_rgba()),
        LogLevel::Warn => c(theme.warn_rgba()),
        LogLevel::Error => c(theme.danger_rgba()),
    };
    let muted = c(theme.text_muted_rgba());

    row![
        text(ts).size(11).color(muted),
        text(format!("[{}]", entry.source))
            .size(11)
            .color(lvl_color),
        text(entry.message.as_str()).size(12).color(lvl_color),
    ]
    .spacing(8)
    .into()
}

fn render_channel_view_slot<'a, M: 'a>(
    ctx: &ViewContext<'a>,
    namespace: &str,
    title: Option<&str>,
    max_items: usize,
) -> Element<'a, M> {
    let surface = c(ctx.theme.bg_surface_rgba());
    let border = c(ctx.theme.border_rgba());
    let txt = c(ctx.theme.text_primary_rgba());
    let secondary = c(ctx.theme.text_secondary_rgba());
    let muted = c(ctx.theme.text_muted_rgba());
    let radius = ctx.theme.card_radius;

    let heading = title
        .map(str::to_string)
        .unwrap_or_else(|| format!("CHANNEL · custom/{namespace}"));

    let mut col = Column::new()
        .spacing(6)
        .width(Length::Fill)
        .push(text(heading).size(12).color(secondary));

    match ctx.snapshot.channels.get(namespace) {
        Some(map) if !map.is_empty() => {
            for (k, entry) in map.iter().take(max_items) {
                col = col.push(
                    row![
                        text(k.as_str()).size(12).color(muted),
                        space().width(Length::Fill),
                        text(format_json_value(&entry.value)).size(12).color(txt),
                    ]
                    .align_y(Alignment::Center),
                );
            }
        }
        _ => {
            col = col.push(
                text(format!("No messages on custom/{namespace} yet"))
                    .size(12)
                    .color(muted),
            );
        }
    }

    container(col)
        .padding(14)
        .width(Length::Fill)
        .style(move |_| container::Style {
            background: Some(surface.into()),
            border: Border {
                color: border,
                width: 1.0,
                radius: radius.into(),
            },
            ..Default::default()
        })
        .into()
}

fn render_unlock_hud<'a, M: 'a>(ctx: &ViewContext<'a>) -> Element<'a, M> {
    let surface = c(ctx.theme.bg_elevated_rgba());
    let accent = c(ctx.theme.accent_rgba());
    let danger = c(ctx.theme.danger_rgba());
    let muted = c(ctx.theme.text_muted_rgba());
    let radius = ctx.theme.card_radius;

    let border_color = if ctx.feedback_is_error {
        danger
    } else if ctx.password_len > 0 {
        accent
    } else {
        c(ctx.theme.border_rgba())
    };

    let dots = if ctx.password_len == 0 {
        "Type unlock password + Enter  (Esc clears)".to_string()
    } else {
        "● ".repeat(ctx.password_len.min(32)).trim_end().to_string()
    };

    let dots_color = if ctx.password_len == 0 {
        muted
    } else {
        c(ctx.theme.text_primary_rgba())
    };

    let feedback_color = if ctx.feedback_is_error { danger } else { muted };

    let bar = row![
        text("UNLOCK").size(12).color(accent),
        space().width(16),
        text(dots).size(16).color(dots_color),
        space().width(Length::Fill),
        text(ctx.feedback).size(13).color(feedback_color),
    ]
    .align_y(Alignment::Center)
    .width(Length::Fill);

    container(bar)
        .padding(Padding::from([14, 20]))
        .width(Length::Fill)
        .style(move |_| container::Style {
            background: Some(surface.into()),
            border: Border {
                color: border_color,
                width: 1.2,
                radius: radius.into(),
            },
            ..Default::default()
        })
        .into()
}

fn pill<'a, M: 'a>(label: impl Into<String>, color: Color) -> Element<'a, M> {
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

fn format_elapsed(since: DateTime<Utc>) -> String {
    let secs = (Utc::now() - since).num_seconds().max(0);
    if secs < 60 {
        format!("{secs}s")
    } else if secs < 3600 {
        format!("{}m {:02}s", secs / 60, secs % 60)
    } else {
        format!("{}h {:02}m", secs / 3600, (secs % 3600) / 60)
    }
}
