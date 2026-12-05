//! Universal native GPU `LayoutDocument` renderer for all 3 Veil surfaces (`Lock`, `Hud`, `Desktop`).
//! Uses Veil's unified typography, glowing status indicators, shadows, and thin scrollbars.

use crate::design::{
    ButtonTone, FONT_BOLD, FONT_LIGHT, FONT_MONO, FONT_MONO_SEMIBOLD, FONT_SEMIBOLD, Palette,
    badge, chip, status_dot, styled_button, styled_scrollable, to_color, veil_logo, with_alpha,
};
use chrono::{DateTime, Local, Utc};
use iced::widget::canvas::{self, Canvas, Frame, Geometry};
use iced::widget::{Column, Row, column, container, mouse_area, progress_bar, row, space, text};
use iced::{
    Alignment, Border, Color, Element, Length, Padding, Point, Rectangle, Renderer, Shadow, Size,
    Theme, Vector,
};
use std::collections::HashMap;
use veil_core::{Rgba, VeilConfig, VeilTheme};
use veil_protocol::{
    AgentReport, AgentStatus, ColorSpec, DashboardSnapshot, LayoutAlign, LayoutDocument,
    LayoutLength, LayoutNode, LockMode, LogEntry, LogLevel, PixelFrame, SurfaceKind, WidgetItem,
    WidgetTone,
};

/// Interactive UI events emitted by declarative `LayoutNode::ActionButton` or `LayoutNode::PixelCanvas`.
#[derive(Debug, Clone)]
pub enum SurfaceUiEvent {
    PluginAction { plugin_id: String, action: String },
}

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

fn resolve_color(spec: &ColorSpec, theme: &VeilTheme) -> Color {
    match spec {
        ColorSpec::BgPrimary => to_color(theme.bg_primary_rgba()),
        ColorSpec::BgSurface => to_color(theme.bg_surface_rgba()),
        ColorSpec::BgElevated => to_color(theme.bg_elevated_rgba()),
        ColorSpec::Border => to_color(theme.border_rgba()),
        ColorSpec::TextPrimary => to_color(theme.text_primary_rgba()),
        ColorSpec::TextSecondary => to_color(theme.text_secondary_rgba()),
        ColorSpec::TextMuted => to_color(theme.text_muted_rgba()),
        ColorSpec::Accent => to_color(theme.accent_rgba()),
        ColorSpec::Info => to_color(theme.info_rgba()),
        ColorSpec::Success => to_color(theme.success_rgba()),
        ColorSpec::Warn => to_color(theme.warn_rgba()),
        ColorSpec::Danger => to_color(theme.danger_rgba()),
        ColorSpec::Transparent => Color::TRANSPARENT,
        ColorSpec::Hex(hex) => Rgba::from_hex(hex).map(to_color).unwrap_or(Color::WHITE),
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
pub fn render_surface<'a>(
    ctx: &ViewContext<'a>,
    document: &'a LayoutDocument,
) -> Element<'a, SurfaceUiEvent> {
    let pal = Palette::from_theme(ctx.theme);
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
        None => with_alpha(pal.canvas, alpha),
    };

    let mut content = render_node(ctx, pal, &document.root);

    // Kernel Security Guarantee: primary Lock screen ALWAYS renders a safety Unlock HUD.
    if ctx.surface == SurfaceKind::Lock && ctx.is_primary && !document.contains_unlock_hud() {
        content = column![
            container(content).width(Length::Fill).height(Length::Fill),
            space().height(12),
            render_unlock_hud(ctx, pal),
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

fn render_node<'a>(
    ctx: &ViewContext<'a>,
    pal: Palette,
    node: &'a LayoutNode,
) -> Element<'a, SurfaceUiEvent> {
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
                col = col.push(render_node(ctx, pal, child));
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
                r = r.push(render_node(ctx, pal, child));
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
                .unwrap_or(pal.surface);
            let border_col = border
                .as_ref()
                .map(|s| resolve_color(s, ctx.theme))
                .unwrap_or(pal.border_subtle);
            let rad = radius.unwrap_or(pal.radius);

            let inner: Element<'a, SurfaceUiEvent> = if let Some(t) = title {
                let heading = interpolate_template(t, ctx);
                column![
                    text(heading)
                        .size(11)
                        .font(FONT_SEMIBOLD)
                        .color(pal.text_muted),
                    space().height(10),
                    render_node(ctx, pal, child),
                ]
                .width(Length::Fill)
                .into()
            } else {
                render_node(ctx, pal, child)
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
                    shadow: Shadow {
                        color: with_alpha(Color::BLACK, 0.35),
                        offset: Vector::new(0.0, 6.0),
                        blur_radius: 18.0,
                    },
                    ..Default::default()
                })
                .into()
        }
        LayoutNode::Scroll {
            width,
            height,
            child,
        } => container(styled_scrollable(
            container(render_node(ctx, pal, child))
                .padding(Padding {
                    top: 0.0,
                    right: 2.0,
                    bottom: 2.0,
                    left: 0.0,
                })
                .width(Length::Fill),
            pal,
        ))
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
                .unwrap_or(pal.border_subtle);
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
            monospace,
        } => {
            let rendered = interpolate_template(content, ctx);
            if rendered.trim().is_empty() {
                return space().width(0).height(0).into();
            }
            let col = color
                .as_ref()
                .map(|s| resolve_color(s, ctx.theme))
                .unwrap_or(pal.text);
            let font = if *monospace {
                FONT_MONO
            } else if content.contains("{{now.") {
                FONT_MONO_SEMIBOLD
            } else if *size <= 12.0 {
                FONT_SEMIBOLD
            } else {
                iced::Font::DEFAULT
            };
            text(rendered).size(*size).font(font).color(col).into()
        }
        LayoutNode::Badge { label, color } => {
            let rendered = interpolate_template(label, ctx);
            if rendered.trim().is_empty() {
                return space().width(0).height(0).into();
            }
            let col = color
                .as_ref()
                .map(|s| resolve_color(s, ctx.theme))
                .unwrap_or(pal.accent);
            badge(rendered, col)
        }
        LayoutNode::ProgressBar {
            value,
            girth,
            color,
        } => {
            let col = color
                .as_ref()
                .map(|s| resolve_color(s, ctx.theme))
                .unwrap_or(pal.accent);
            let bg = pal.input_bg;
            progress_bar(0.0..=100.0, value.clamp(0.0, 100.0))
                .girth(*girth)
                .style(move |_| progress_bar::Style {
                    background: bg.into(),
                    bar: col.into(),
                    border: Border {
                        radius: 99.0.into(),
                        ..Default::default()
                    },
                })
                .into()
        }
        LayoutNode::SlotStatusBar => render_top_status_bar(ctx, pal),
        LayoutNode::SlotClock {
            size,
            show_date,
            show_seconds,
            align,
        } => {
            let use_secs = *show_seconds && ctx.config.display.show_seconds;
            let time_str = ctx
                .now
                .format(if use_secs { "%H:%M:%S" } else { "%H:%M" })
                .to_string();
            let mut col = column![
                text(time_str)
                    .size(*size)
                    .font(if *size >= 48.0 {
                        FONT_LIGHT
                    } else {
                        FONT_MONO_SEMIBOLD
                    })
                    .color(pal.text)
            ]
            .align_x(resolve_align(*align))
            .spacing(4);
            if *show_date {
                let date_str = ctx.now.format("%A, %B %d, %Y").to_string();
                col = col.push(text(date_str).size(14).color(pal.text_secondary));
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
            pal,
            *compact,
            *max_items,
            filter_source.as_deref(),
            *only_active,
            *show_empty_hint,
        ),
        LayoutNode::SlotWidgetGrid { max_items, compact } => {
            render_widget_grid_slot(ctx, pal, *max_items, *compact)
        }
        LayoutNode::SlotLogStream {
            limit,
            filter_source,
            height,
        } => render_log_panel(
            ctx,
            pal,
            *limit,
            filter_source.as_deref(),
            resolve_length(*height),
        ),
        LayoutNode::SlotUnlockHud => render_unlock_hud(ctx, pal),
        LayoutNode::SlotChannelView {
            namespace,
            title,
            max_items,
        } => render_channel_view_slot(ctx, pal, namespace, title.as_deref(), *max_items),
        LayoutNode::SlotChannelFeed {
            namespace,
            title,
            empty_text,
            max_items,
            hero_size,
            item_size,
        } => render_channel_feed_slot(
            ctx,
            pal,
            namespace,
            title.as_deref(),
            empty_text.as_deref(),
            *max_items,
            *hero_size,
            *item_size,
        ),
        LayoutNode::PixelCanvas {
            namespace,
            key,
            width,
            height,
            on_click_action,
        } => render_pixel_canvas(
            ctx,
            pal,
            namespace,
            key,
            *width,
            *height,
            on_click_action.as_deref(),
        ),
        LayoutNode::ActionButton {
            label,
            target_plugin,
            action,
            color,
        } => {
            let rendered = interpolate_template(label, ctx);
            let col = color
                .as_ref()
                .map(|s| resolve_color(s, ctx.theme))
                .unwrap_or(pal.accent);
            styled_button(
                rendered,
                ButtonTone::Tinted(col),
                pal,
                SurfaceUiEvent::PluginAction {
                    plugin_id: target_plugin.clone(),
                    action: action.clone(),
                },
            )
        }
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

    while let Some(start) = out.find("{{channel.") {
        let rest = &out[start + 10..];
        let Some(end) = rest.find("}}") else {
            break;
        };
        let raw_expr = &rest[..end];
        let (path, fallback) = match raw_expr.split_once('|') {
            Some((p, fb)) => (p.trim(), fb),
            None => (raw_expr.trim(), "—"),
        };
        let replacement = if let Some((ns, key)) = path.split_once('.') {
            ctx.snapshot
                .channels
                .get(ns)
                .and_then(|m| m.get(key))
                .map(|entry| format_json_value(&entry.value))
                .filter(|s| !s.trim().is_empty() && s != "—")
                .unwrap_or_else(|| fallback.to_string())
        } else {
            fallback.to_string()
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

fn render_top_status_bar<'a, M: 'a>(ctx: &ViewContext<'a>, pal: Palette) -> Element<'a, M> {
    let (mode_label, mode_color) = match ctx.snapshot.status.lock_mode {
        LockMode::Ghost => ("GHOST · CUA PASSTHROUGH", pal.accent),
        LockMode::Strict => ("STRICT LOCK", pal.warn),
    };

    let mut left_pills = row![
        veil_logo(pal, 22.0),
        text("VEIL").size(13).font(FONT_SEMIBOLD).color(pal.text),
        badge(mode_label, mode_color),
        badge(
            if ctx.snapshot.status.watchdog_armed {
                "WATCHDOG ARMED"
            } else {
                "WATCHDOG STANDBY"
            },
            if ctx.snapshot.status.watchdog_armed {
                pal.success
            } else {
                pal.text_muted
            }
        ),
        badge(
            if ctx.snapshot.status.keep_awake {
                "AWAKE"
            } else {
                "SLEEP NORMAL"
            },
            if ctx.snapshot.status.keep_awake {
                pal.success
            } else {
                pal.text_muted
            }
        ),
    ]
    .spacing(10)
    .align_y(Alignment::Center);

    if ctx.snapshot.status.attention_count > 0 {
        left_pills = left_pills.push(badge(
            format!("{} ATTENTION", ctx.snapshot.status.attention_count),
            pal.warn,
        ));
    }

    let lock_elapsed = ctx
        .snapshot
        .status
        .locked_since
        .map(format_elapsed)
        .unwrap_or_else(|| "0s".into());

    let right_meta = text(format!(
        "Locked {}  ·  {} display  ·  {} plugins  ·  {}",
        lock_elapsed,
        ctx.snapshot.status.monitors,
        ctx.snapshot.status.active_plugins,
        ctx.theme.name
    ))
    .size(12)
    .font(FONT_MONO)
    .color(pal.text_muted);

    row![left_pills, space().width(Length::Fill), right_meta]
        .width(Length::Fill)
        .align_y(Alignment::Center)
        .into()
}

fn render_agent_list_slot<'a, M: 'a>(
    ctx: &ViewContext<'a>,
    pal: Palette,
    compact: bool,
    max_items: Option<usize>,
    filter_source: Option<&str>,
    only_active: bool,
    show_empty_hint: bool,
) -> Element<'a, M> {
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
            return text("No active agents")
                .size(12)
                .color(pal.text_muted)
                .into();
        }
        let empty_box = container(
            column![
                text("No active agents reporting")
                    .size(if compact { 13 } else { 16 })
                    .font(FONT_SEMIBOLD)
                    .color(pal.text_secondary),
                space().height(4),
                text("Plugins like agent-radar or CLI calls (`veil report ...`) stream here live.")
                    .size(if compact { 11 } else { 12 })
                    .color(pal.text_muted),
            ]
            .align_x(Alignment::Center)
            .spacing(2),
        )
        .padding(if compact { 16 } else { 24 })
        .width(Length::Fill)
        .center_x(Length::Fill)
        .style(move |_| container::Style {
            background: Some(with_alpha(pal.surface, 0.85).into()),
            border: Border {
                color: pal.border_subtle,
                width: 1.0,
                radius: pal.radius.into(),
            },
            ..Default::default()
        });
        return if compact {
            empty_box.into()
        } else {
            empty_box.height(Length::Fill).center_y(Length::Fill).into()
        };
    }

    let mut list = Column::new()
        .spacing(if compact { 7 } else { 12 })
        .width(Length::Fill);
    for agent in filtered {
        list = list.push(render_agent_card(agent, pal, compact));
    }

    if compact {
        list.into()
    } else {
        styled_scrollable(list, pal)
    }
}

fn render_agent_card<'a, M: 'a>(
    agent: &'a AgentReport,
    pal: Palette,
    compact: bool,
) -> Element<'a, M> {
    let radius = if compact { 9.0 } else { pal.radius };
    let status_color = match agent.status {
        AgentStatus::Running => pal.info,
        AgentStatus::WaitingAttention => pal.warn,
        AgentStatus::Done => pal.success,
        AgentStatus::Failed => pal.danger,
        AgentStatus::Pending => pal.text_secondary,
        AgentStatus::Stale => pal.text_muted,
    };

    let border_color = if agent.status.needs_attention() {
        with_alpha(status_color, 0.72)
    } else {
        pal.border_subtle
    };

    let mut header = Row::new()
        .spacing(if compact { 7 } else { 10 })
        .align_y(Alignment::Center);
    header = header.push(status_dot(status_color, if compact { 6.0 } else { 7.5 }));
    header = header.push(
        text(agent.title.as_str())
            .size(if compact { 12 } else { 15 })
            .font(FONT_SEMIBOLD)
            .color(pal.text),
    );
    if !compact {
        header = header.push(badge(agent.status.label(), status_color));
        if let Some(src) = &agent.source {
            header = header.push(chip(src.as_str(), pal));
        }
    }
    header = header.push(space().width(Length::Fill));
    header = header.push(
        text(if compact {
            agent
                .progress
                .map(|p| format!("{p:.0}%"))
                .unwrap_or_else(|| format_elapsed(agent.started_at))
        } else {
            format!("{} elapsed", format_elapsed(agent.started_at))
        })
        .size(11)
        .font(FONT_MONO)
        .color(if compact {
            status_color
        } else {
            pal.text_muted
        }),
    );

    let mut card_col = Column::new()
        .spacing(if compact { 4 } else { 8 })
        .push(header);

    if let Some(step) = &agent.step {
        card_col = card_col.push(
            text(step.as_str())
                .size(if compact { 11 } else { 13 })
                .color(pal.text_secondary),
        );
    }

    if let Some(pct) = agent.progress {
        let track = pal.input_bg;
        let bar = progress_bar(0.0..=100.0, pct)
            .girth(if compact { 4 } else { 6 })
            .style(move |_| progress_bar::Style {
                background: track.into(),
                bar: status_color.into(),
                border: Border {
                    radius: 99.0.into(),
                    ..Default::default()
                },
            });
        if compact {
            card_col = card_col.push(bar);
        } else {
            card_col = card_col.push(
                row![
                    bar,
                    space().width(10),
                    text(format!("{pct:.0}%"))
                        .size(12)
                        .font(FONT_MONO_SEMIBOLD)
                        .color(status_color),
                ]
                .align_y(Alignment::Center),
            );
        }
    }

    let bg = if compact {
        with_alpha(pal.elevated, 0.55)
    } else {
        pal.surface
    };

    container(card_col)
        .padding(if compact { 9 } else { 16 })
        .width(Length::Fill)
        .style(move |_| container::Style {
            background: Some(bg.into()),
            border: Border {
                color: border_color,
                width: 1.0,
                radius: radius.into(),
            },
            ..Default::default()
        })
        .into()
}

fn render_widget_grid_slot<'a, M: 'a>(
    ctx: &ViewContext<'a>,
    pal: Palette,
    max_items: Option<usize>,
    compact: bool,
) -> Element<'a, M> {
    if ctx.snapshot.widgets.is_empty() {
        if compact {
            return space().height(0).into();
        }
        return container(
            text("No custom metrics yet (`veil widget set ...`)")
                .size(12)
                .color(pal.text_muted),
        )
        .padding(14)
        .width(Length::Fill)
        .style(move |_| container::Style {
            background: Some(pal.surface.into()),
            border: Border {
                color: pal.border_subtle,
                width: 1.0,
                radius: pal.radius.into(),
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
        w_col = w_col.push(render_widget_card(w, pal, compact));
    }
    w_col.into()
}

fn render_widget_card<'a, M: 'a>(w: &'a WidgetItem, pal: Palette, compact: bool) -> Element<'a, M> {
    let radius = if compact { 9.0 } else { pal.radius };
    let tone_color = match w.tone {
        WidgetTone::Neutral => pal.text_secondary,
        WidgetTone::Info => pal.info,
        WidgetTone::Success => pal.success,
        WidgetTone::Warn => pal.warn,
        WidgetTone::Danger => pal.danger,
    };

    let mut content = column![
        row![
            text(w.label.as_str())
                .size(if compact { 10 } else { 11 })
                .font(FONT_SEMIBOLD)
                .color(pal.text_muted),
            space().width(Length::Fill),
            text(w.value.as_str())
                .size(if compact { 13 } else { 17 })
                .font(FONT_MONO_SEMIBOLD)
                .color(pal.text),
        ]
        .align_y(Alignment::Center),
    ]
    .spacing(if compact { 4 } else { 6 });

    if !compact && let Some(sub) = &w.subtext {
        content = content.push(text(sub.as_str()).size(12).color(tone_color));
    }

    if let Some(pct) = w.progress {
        let track = pal.input_bg;
        content = content.push(
            progress_bar(0.0..=100.0, pct)
                .girth(if compact { 4 } else { 5 })
                .style(move |_| progress_bar::Style {
                    background: track.into(),
                    bar: tone_color.into(),
                    border: Border {
                        radius: 99.0.into(),
                        ..Default::default()
                    },
                }),
        );
    }

    let bg = if compact {
        with_alpha(pal.elevated, 0.55)
    } else {
        pal.surface
    };

    container(content)
        .padding(if compact { 9 } else { 14 })
        .width(Length::Fill)
        .style(move |_| container::Style {
            background: Some(bg.into()),
            border: Border {
                color: pal.border_subtle,
                width: 1.0,
                radius: radius.into(),
            },
            ..Default::default()
        })
        .into()
}

fn render_log_panel<'a, M: 'a>(
    ctx: &ViewContext<'a>,
    pal: Palette,
    limit: usize,
    filter_source: Option<&str>,
    height: Length,
) -> Element<'a, M> {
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
        lines = lines.push(text("Waiting for events...").size(12).color(pal.text_muted));
    } else {
        for entry in filtered.into_iter().skip(skip) {
            let ts = entry
                .timestamp
                .with_timezone(&Local)
                .format("%H:%M:%S")
                .to_string();
            let lvl_color = match entry.level {
                LogLevel::Info => pal.text_secondary,
                LogLevel::Success => pal.success,
                LogLevel::Warn => pal.warn,
                LogLevel::Error => pal.danger,
            };
            lines = lines.push(
                row![
                    status_dot(lvl_color, 5.0),
                    text(ts).size(11).font(FONT_MONO).color(pal.text_muted),
                    text(entry.source.as_str())
                        .size(11)
                        .font(FONT_MONO_SEMIBOLD)
                        .color(lvl_color),
                    text(entry.message.as_str())
                        .size(12)
                        .color(pal.text_secondary)
                        .width(Length::Fill),
                ]
                .spacing(8)
                .align_y(Alignment::Center)
                .width(Length::Fill),
            );
        }
    }

    container(styled_scrollable(
        container(lines)
            .padding(Padding {
                top: 0.0,
                right: 2.0,
                bottom: 0.0,
                left: 0.0,
            })
            .width(Length::Fill),
        pal,
    ))
    .padding(14)
    .width(Length::Fill)
    .height(height)
    .style(move |_| container::Style {
        background: Some(pal.surface.into()),
        border: Border {
            color: pal.border_subtle,
            width: 1.0,
            radius: pal.radius.into(),
        },
        ..Default::default()
    })
    .into()
}

fn render_channel_view_slot<'a, M: 'a>(
    ctx: &ViewContext<'a>,
    pal: Palette,
    namespace: &str,
    title: Option<&str>,
    max_items: usize,
) -> Element<'a, M> {
    let heading = title
        .map(str::to_string)
        .unwrap_or_else(|| format!("CHANNEL · custom/{namespace}"));

    let mut col = Column::new().spacing(8).width(Length::Fill).push(
        text(heading)
            .size(11)
            .font(FONT_SEMIBOLD)
            .color(pal.text_muted),
    );

    match ctx.snapshot.channels.get(namespace) {
        Some(map) if !map.is_empty() => {
            for (k, entry) in map
                .iter()
                .filter(|(_, e)| {
                    !(e.value.is_object()
                        && e.value.get("rows").is_some()
                        && e.value.get("palette").is_some())
                })
                .take(max_items)
            {
                col = col.push(
                    row![
                        text(k.as_str()).size(12).color(pal.text_secondary),
                        space().width(Length::Fill),
                        text(format_json_value(&entry.value))
                            .size(12)
                            .font(FONT_MONO_SEMIBOLD)
                            .color(pal.text),
                    ]
                    .align_y(Alignment::Center),
                );
            }
        }
        _ => {
            col = col.push(
                text(format!("No data on custom/{namespace} yet"))
                    .size(12)
                    .color(pal.text_muted),
            );
        }
    }

    container(col)
        .padding(14)
        .width(Length::Fill)
        .style(move |_| container::Style {
            background: Some(pal.surface.into()),
            border: Border {
                color: pal.border_subtle,
                width: 1.0,
                radius: pal.radius.into(),
            },
            ..Default::default()
        })
        .into()
}

struct ChannelFeedItem {
    tag: String,
    author: Option<String>,
    text: String,
    meta: Option<String>,
    pinned: bool,
    tone: String,
    updated_at: chrono::DateTime<chrono::Utc>,
}

fn collect_channel_feed_items(
    channels: &std::collections::BTreeMap<
        String,
        std::collections::BTreeMap<String, veil_protocol::ChannelEntry>,
    >,
    namespace: &str,
    max_items: usize,
) -> Vec<ChannelFeedItem> {
    let Some(map) = channels.get(namespace) else {
        return Vec::new();
    };
    let mut items: Vec<ChannelFeedItem> = map
        .iter()
        .filter_map(|(k, entry)| {
            // Skip raw PixelFrame frames if a namespace mixes pixel canvases and text entries.
            if entry.value.is_object()
                && entry.value.get("rows").is_some()
                && entry.value.get("palette").is_some()
            {
                return None;
            }
            if let Some(obj) = entry.value.as_object() {
                let text = obj
                    .get("text")
                    .or_else(|| obj.get("message"))
                    .and_then(|v| v.as_str())
                    .map(str::trim)
                    .unwrap_or("")
                    .to_string();
                if text.is_empty() {
                    return None;
                }
                let tag = obj
                    .get("tag")
                    .and_then(|v| v.as_str())
                    .map(str::trim)
                    .filter(|s| !s.is_empty())
                    .map(str::to_string)
                    .unwrap_or_else(|| k.to_uppercase());
                let author = obj
                    .get("author")
                    .and_then(|v| v.as_str())
                    .map(str::trim)
                    .filter(|s| !s.is_empty())
                    .map(str::to_string);
                let meta = obj
                    .get("meta")
                    .or_else(|| obj.get("eta"))
                    .or_else(|| obj.get("contact"))
                    .and_then(|v| v.as_str())
                    .map(str::trim)
                    .filter(|s| !s.is_empty())
                    .map(str::to_string);
                let pinned = obj
                    .get("pinned")
                    .and_then(|v| {
                        v.as_bool().or_else(|| {
                            v.as_str().map(|s| {
                                matches!(
                                    s.trim().to_ascii_lowercase().as_str(),
                                    "true" | "1" | "yes"
                                )
                            })
                        })
                    })
                    .unwrap_or(false);
                let tone = obj
                    .get("tone")
                    .and_then(|v| v.as_str())
                    .unwrap_or(if pinned { "warn" } else { "info" })
                    .to_string();
                Some(ChannelFeedItem {
                    tag,
                    author,
                    text,
                    meta,
                    pinned,
                    tone,
                    updated_at: entry.updated_at,
                })
            } else {
                let text = format_json_value(&entry.value);
                if text.trim().is_empty() {
                    return None;
                }
                Some(ChannelFeedItem {
                    tag: k.to_uppercase(),
                    author: None,
                    text,
                    meta: None,
                    pinned: false,
                    tone: "info".into(),
                    updated_at: entry.updated_at,
                })
            }
        })
        .collect();

    // Pinned entries always render first, then newest updated_at first.
    items.sort_by(|a, b| {
        b.pinned
            .cmp(&a.pinned)
            .then_with(|| b.updated_at.cmp(&a.updated_at))
    });
    items.truncate(max_items.max(1));
    items
}

#[allow(clippy::too_many_arguments)]
fn render_channel_feed_slot<'a, M: 'a>(
    ctx: &ViewContext<'a>,
    pal: Palette,
    namespace: &str,
    title: Option<&str>,
    empty_text: Option<&str>,
    max_items: usize,
    hero_size: f32,
    item_size: f32,
) -> Element<'a, M> {
    let items = collect_channel_feed_items(&ctx.snapshot.channels, namespace, max_items);
    let mut root = Column::new().spacing(10).width(Length::Fill);

    if let Some(heading) = title.filter(|t| !t.trim().is_empty()) {
        root = root.push(
            row![
                text(heading.to_string())
                    .size(11)
                    .font(FONT_SEMIBOLD)
                    .color(pal.text_muted),
                space().width(Length::Fill),
                text(format!("{} active", items.len()))
                    .size(11)
                    .font(FONT_MONO)
                    .color(pal.text_muted),
            ]
            .align_y(Alignment::Center)
            .width(Length::Fill),
        );
    }

    if items.is_empty() {
        let fallback = empty_text
            .map(str::to_string)
            .unwrap_or_else(|| format!("No live entries on custom/{namespace}"));
        let empty_card = container(text(fallback).size(13).color(pal.text_muted))
            .padding(Padding::from([14, 16]))
            .width(Length::Fill)
            .style(move |_| container::Style {
                background: Some(pal.surface.into()),
                border: Border {
                    color: pal.border_subtle,
                    width: 1.0,
                    radius: pal.radius.into(),
                },
                ..Default::default()
            });
        return root.push(empty_card).into();
    }

    for item in items {
        let tone_col = match item.tone.to_ascii_lowercase().as_str() {
            "warn" | "warning" => pal.warn,
            "danger" | "error" => pal.danger,
            "success" | "ok" => pal.success,
            "accent" => pal.accent,
            _ => pal.info,
        };
        let ts = item
            .updated_at
            .with_timezone(&Local)
            .format("%H:%M")
            .to_string();

        let mut header = row![badge(item.tag, tone_col)]
            .spacing(8)
            .align_y(Alignment::Center)
            .width(Length::Fill);
        if let Some(author) = item.author {
            header = header.push(
                text(author)
                    .size(12)
                    .font(FONT_SEMIBOLD)
                    .color(pal.text_secondary),
            );
        }
        if let Some(meta) = item.meta {
            header = header.push(text(meta).size(12).color(tone_col));
        }
        header = header
            .push(space().width(Length::Fill))
            .push(text(ts).size(11).font(FONT_MONO).color(pal.text_muted));

        let body_text = if item.pinned {
            text(item.text)
                .size(hero_size)
                .font(FONT_BOLD)
                .color(pal.text)
        } else {
            text(item.text).size(item_size).color(pal.text)
        };

        let bg = if item.pinned {
            pal.elevated
        } else {
            pal.surface
        };
        let border_col = if item.pinned {
            with_alpha(tone_col, 0.55)
        } else {
            with_alpha(tone_col, 0.28)
        };
        let pad = if item.pinned {
            Padding::from([16, 18])
        } else {
            Padding::from([11, 14])
        };

        let card_el = container(
            column![header, body_text]
                .spacing(if item.pinned { 10 } else { 6 })
                .width(Length::Fill),
        )
        .padding(pad)
        .width(Length::Fill)
        .style(move |_| container::Style {
            background: Some(bg.into()),
            border: Border {
                color: border_col,
                width: if item.pinned { 1.25 } else { 1.0 },
                radius: pal.radius.into(),
            },
            ..Default::default()
        });

        root = root.push(card_el);
    }

    root.into()
}

fn render_unlock_hud<'a, M: 'a>(ctx: &ViewContext<'a>, pal: Palette) -> Element<'a, M> {
    let border_color = if ctx.feedback_is_error {
        pal.danger
    } else if ctx.password_len > 0 {
        pal.accent
    } else {
        pal.border
    };

    let dots = if ctx.password_len == 0 {
        "Type unlock password + Enter  ·  Esc clears".to_string()
    } else {
        "● ".repeat(ctx.password_len.min(32)).trim_end().to_string()
    };

    let bar = row![
        status_dot(
            if ctx.feedback_is_error {
                pal.danger
            } else {
                pal.accent
            },
            7.5
        ),
        text("UNLOCK")
            .size(11)
            .font(FONT_SEMIBOLD)
            .color(pal.accent),
        space().width(10),
        text(dots)
            .size(if ctx.password_len > 0 { 16 } else { 13 })
            .color(if ctx.password_len > 0 {
                pal.text
            } else {
                pal.text_muted
            }),
        space().width(Length::Fill),
        text(ctx.feedback).size(12).color(if ctx.feedback_is_error {
            pal.danger
        } else {
            pal.text_muted
        }),
    ]
    .spacing(8)
    .align_y(Alignment::Center)
    .width(Length::Fill);

    container(bar)
        .padding(Padding::from([14, 22]))
        .width(Length::Fill)
        .style(move |_| container::Style {
            background: Some(with_alpha(pal.elevated, 0.92).into()),
            border: Border {
                color: border_color,
                width: 1.2,
                radius: 999.0.into(),
            },
            shadow: Shadow {
                color: with_alpha(Color::BLACK, 0.40),
                offset: Vector::new(0.0, 6.0),
                blur_radius: 18.0,
            },
            ..Default::default()
        })
        .into()
}

struct PixelCanvasProgram {
    frame: Option<PixelFrame>,
    fallback_bg: Color,
}

impl canvas::Program<SurfaceUiEvent> for PixelCanvasProgram {
    type State = ();

    fn draw(
        &self,
        _state: &Self::State,
        renderer: &Renderer,
        _theme: &Theme,
        bounds: Rectangle,
        _cursor: iced::mouse::Cursor,
    ) -> Vec<Geometry> {
        let mut canvas_frame = Frame::new(renderer, bounds.size());

        let bg = self
            .frame
            .as_ref()
            .and_then(|f| f.bg.as_deref())
            .and_then(Rgba::from_hex)
            .map(to_color)
            .unwrap_or(self.fallback_bg);
        canvas_frame.fill_rectangle(Point::ORIGIN, bounds.size(), bg);

        let Some(pf) = &self.frame else {
            return vec![canvas_frame.into_geometry()];
        };
        if pf.width == 0 || pf.height == 0 || pf.rows.is_empty() {
            return vec![canvas_frame.into_geometry()];
        }

        let gw = pf.width as f32;
        let gh = pf.height as f32;
        let cell = (bounds.width / gw).min(bounds.height / gh).max(1.0);
        let draw_w = cell * gw;
        let draw_h = cell * gh;
        let ox = ((bounds.width - draw_w) * 0.5).floor();
        let oy = ((bounds.height - draw_h) * 0.5).floor();

        let mut palette_colors: HashMap<char, Color> = HashMap::with_capacity(pf.palette.len());
        for (k, hex) in &pf.palette {
            if let Some(ch) = k.chars().next()
                && let Some(rgba) = Rgba::from_hex(hex)
            {
                palette_colors.insert(ch, to_color(rgba));
            }
        }

        // Batch horizontal runs of identical pixels for fast crisp GPU rendering.
        for (y, row_str) in pf.rows.iter().take(pf.height as usize).enumerate() {
            let mut run_char: Option<char> = None;
            let mut run_start: usize = 0;
            let mut run_len: usize = 0;

            for (x, ch) in row_str.chars().take(pf.width as usize).enumerate() {
                if ch == '.' || ch == ' ' {
                    if let Some(prev) = run_char.take()
                        && let Some(&col) = palette_colors.get(&prev)
                    {
                        canvas_frame.fill_rectangle(
                            Point::new(ox + run_start as f32 * cell, oy + y as f32 * cell),
                            Size::new(run_len as f32 * cell + 0.35, cell + 0.35),
                            col,
                        );
                    }
                    run_len = 0;
                } else if run_char == Some(ch) {
                    run_len += 1;
                } else {
                    if let Some(prev) = run_char
                        && let Some(&col) = palette_colors.get(&prev)
                    {
                        canvas_frame.fill_rectangle(
                            Point::new(ox + run_start as f32 * cell, oy + y as f32 * cell),
                            Size::new(run_len as f32 * cell + 0.35, cell + 0.35),
                            col,
                        );
                    }
                    run_char = Some(ch);
                    run_start = x;
                    run_len = 1;
                }
            }
            if let Some(prev) = run_char
                && let Some(&col) = palette_colors.get(&prev)
            {
                canvas_frame.fill_rectangle(
                    Point::new(ox + run_start as f32 * cell, oy + y as f32 * cell),
                    Size::new(run_len as f32 * cell + 0.35, cell + 0.35),
                    col,
                );
            }
        }

        vec![canvas_frame.into_geometry()]
    }
}

fn render_pixel_canvas<'a>(
    ctx: &ViewContext<'a>,
    pal: Palette,
    namespace: &str,
    key: &str,
    width: LayoutLength,
    height: LayoutLength,
    on_click_action: Option<&str>,
) -> Element<'a, SurfaceUiEvent> {
    let parsed_frame = ctx
        .snapshot
        .channels
        .get(namespace)
        .and_then(|m| m.get(key))
        .and_then(|entry| serde_json::from_value::<PixelFrame>(entry.value.clone()).ok());

    let canvas: Element<'a, SurfaceUiEvent> = Canvas::new(PixelCanvasProgram {
        frame: parsed_frame,
        fallback_bg: pal.input_bg,
    })
    .width(Length::Fill)
    .height(Length::Fill)
    .into();

    let stage = container(canvas)
        .width(resolve_length(width))
        .height(resolve_length(height))
        .padding(2)
        .style(move |_| container::Style {
            background: Some(pal.input_bg.into()),
            border: Border {
                color: pal.border_subtle,
                width: 1.0,
                radius: 8.0.into(),
            },
            ..Default::default()
        });

    if let Some(action) = on_click_action {
        mouse_area(stage)
            .on_press(SurfaceUiEvent::PluginAction {
                plugin_id: namespace.to_string(),
                action: action.to_string(),
            })
            .into()
    } else {
        stage.into()
    }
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

#[cfg(test)]
mod tests {
    use super::*;
    use veil_core::StateHub;
    use veil_protocol::{ChannelEntry, PlatformCapabilitiesDto};

    #[test]
    fn interpolate_channel_supports_default_fallback_and_live_values() {
        let hub = StateHub::new(
            "0.1.0",
            LockMode::Ghost,
            true,
            20,
            60,
            PlatformCapabilitiesDto::default(),
        );
        let mut snap = hub.snapshot();
        let cfg = VeilConfig::default();
        let theme = VeilTheme::obsidian();
        let now = Local::now();

        let ctx = ViewContext {
            surface: SurfaceKind::Lock,
            snapshot: &snap,
            config: &cfg,
            theme: &theme,
            now,
            password_len: 0,
            feedback: "",
            feedback_is_error: false,
            is_primary: true,
            monitor_name: "DISPLAY1",
        };

        assert_eq!(
            interpolate_template("{{channel.notice.message}}", &ctx),
            "—"
        );
        assert_eq!(
            interpolate_template("{{channel.notice.message|Back in 10 mins}}", &ctx),
            "Back in 10 mins"
        );
        assert_eq!(
            interpolate_template("{{channel.notice.contact|}}", &ctx),
            ""
        );

        snap.channels.entry("notice".into()).or_default().insert(
            "message".into(),
            ChannelEntry {
                namespace: "notice".into(),
                key: "message".into(),
                value: serde_json::json!("In a meeting until 15:30"),
                ttl_secs: None,
                updated_at: Utc::now(),
            },
        );
        let ctx_live = ViewContext {
            surface: SurfaceKind::Lock,
            snapshot: &snap,
            config: &cfg,
            theme: &theme,
            now,
            password_len: 0,
            feedback: "",
            feedback_is_error: false,
            is_primary: true,
            monitor_name: "DISPLAY1",
        };
        assert_eq!(
            interpolate_template("{{channel.notice.message|Back in 10 mins}}", &ctx_live),
            "In a meeting until 15:30"
        );
    }

    #[test]
    fn channel_feed_orders_pinned_first_and_keeps_multiple_sources_isolated() {
        let mut channels = std::collections::BTreeMap::new();
        let mut ns = std::collections::BTreeMap::new();
        let t1 = Utc::now() - chrono::Duration::seconds(120);
        let t2 = Utc::now() - chrono::Duration::seconds(30);
        let t3 = Utc::now();

        ns.insert(
            "owner".into(),
            ChannelEntry {
                namespace: "notice".into(),
                key: "owner".into(),
                value: serde_json::json!({
                    "text": "Out for lunch, back at 13:30",
                    "tag": "AWAY NOTICE",
                    "meta": "Call on WeChat",
                    "pinned": true,
                    "tone": "warn"
                }),
                ttl_secs: None,
                updated_at: t1, // older than agent notes, but pinned -> must still be first!
            },
        );
        ns.insert(
            "claude".into(),
            ChannelEntry {
                namespace: "notice".into(),
                key: "claude".into(),
                value: serde_json::json!("Refactor PR #42 ready for review"),
                ttl_secs: None,
                updated_at: t2,
            },
        );
        ns.insert(
            "codex".into(),
            ChannelEntry {
                namespace: "notice".into(),
                key: "codex".into(),
                value: serde_json::json!({
                    "text": "Nightly tests green (27/27)",
                    "tag": "CODEX",
                    "tone": "success"
                }),
                ttl_secs: None,
                updated_at: t3,
            },
        );
        channels.insert("notice".into(), ns);

        let items = collect_channel_feed_items(&channels, "notice", 10);
        assert_eq!(items.len(), 3);
        assert!(items[0].pinned);
        assert_eq!(items[0].tag, "AWAY NOTICE");
        assert_eq!(items[0].text, "Out for lunch, back at 13:30");
        // Unpinned items sorted newest first: codex (t3), then claude (t2).
        assert_eq!(items[1].tag, "CODEX");
        assert_eq!(items[2].tag, "CLAUDE");
        assert_eq!(items[2].text, "Refactor PR #42 ready for review");
    }
}
