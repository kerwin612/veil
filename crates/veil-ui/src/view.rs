//! Iced GPU lock screen dashboard renderer (primary + secondary monitor layouts).

use chrono::{DateTime, Local, Utc};
use iced::widget::{Column, Row, column, container, progress_bar, row, scrollable, space, text};
use iced::{Alignment, Border, Color, Element, Length, Padding};
use veil_core::{Rgba, SecondaryMonitorMode, VeilConfig, VeilTheme};
use veil_protocol::{
    AgentReport, AgentStatus, DashboardSnapshot, LockMode, LogEntry, LogLevel, WidgetItem,
    WidgetTone,
};

pub struct ViewContext<'a> {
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

/// Render either the primary Agent Telemetry Dashboard or a secondary monitor view.
pub fn render_lock_screen<'a, M: 'a>(ctx: ViewContext<'a>) -> Element<'a, M> {
    if !ctx.is_primary {
        match ctx.config.display.secondary_mode {
            SecondaryMonitorMode::Blackout => return render_blackout(&ctx),
            SecondaryMonitorMode::Clock => return render_secondary_clock(&ctx),
            SecondaryMonitorMode::Logs => return render_secondary_logs(&ctx),
            SecondaryMonitorMode::Mirror => {}
        }
    }
    render_primary_dashboard(&ctx)
}

fn render_blackout<'a, M: 'a>(ctx: &ViewContext<'a>) -> Element<'a, M> {
    let opacity = ctx.config.display.opacity.clamp(0.5, 1.0);
    container(space())
        .width(Length::Fill)
        .height(Length::Fill)
        .style(move |_| container::Style {
            background: Some(Color::from_rgba(0.01, 0.01, 0.015, opacity).into()),
            ..Default::default()
        })
        .into()
}

fn render_secondary_clock<'a, M: 'a>(ctx: &ViewContext<'a>) -> Element<'a, M> {
    let bg = c(ctx
        .theme
        .bg_primary_rgba()
        .with_alpha(ctx.config.display.opacity));
    let txt = c(ctx.theme.text_primary_rgba());
    let muted = c(ctx.theme.text_muted_rgba());
    let accent = c(ctx.theme.accent_rgba());

    let time_fmt = if ctx.config.display.show_seconds {
        "%H:%M:%S"
    } else {
        "%H:%M"
    };
    let time_str = ctx.now.format(time_fmt).to_string();
    let date_str = ctx.now.format("%A · %Y-%m-%d").to_string();
    let agent_summary = format!(
        "{} active agent(s) · {} alert(s)",
        ctx.snapshot.status.active_agents, ctx.snapshot.status.attention_count
    );

    let body = column![
        text(time_str).size(84).color(txt),
        text(date_str).size(20).color(muted),
        space().height(16),
        text(agent_summary).size(15).color(accent),
        space().height(8),
        text(format!("VEIL · {}", ctx.monitor_name))
            .size(12)
            .color(muted),
    ]
    .align_x(Alignment::Center)
    .spacing(6);

    container(body)
        .width(Length::Fill)
        .height(Length::Fill)
        .center_x(Length::Fill)
        .center_y(Length::Fill)
        .style(move |_| container::Style {
            background: Some(bg.into()),
            ..Default::default()
        })
        .into()
}

fn render_secondary_logs<'a, M: 'a>(ctx: &ViewContext<'a>) -> Element<'a, M> {
    let bg = c(ctx
        .theme
        .bg_primary_rgba()
        .with_alpha(ctx.config.display.opacity));
    let txt = c(ctx.theme.text_primary_rgba());
    let muted = c(ctx.theme.text_muted_rgba());

    let header = row![
        text("VEIL · LIVE AGENT LOG STREAM").size(16).color(txt),
        space().width(Length::Fill),
        text(ctx.now.format("%H:%M:%S").to_string())
            .size(16)
            .color(muted),
    ]
    .align_y(Alignment::Center);

    let log_panel = render_log_panel(ctx, 40);

    let content = column![header, space().height(16), log_panel]
        .padding(32)
        .width(Length::Fill)
        .height(Length::Fill);

    container(content)
        .width(Length::Fill)
        .height(Length::Fill)
        .style(move |_| container::Style {
            background: Some(bg.into()),
            ..Default::default()
        })
        .into()
}

fn render_primary_dashboard<'a, M: 'a>(ctx: &ViewContext<'a>) -> Element<'a, M> {
    let bg = c(ctx
        .theme
        .bg_primary_rgba()
        .with_alpha(ctx.config.display.opacity));

    let top_bar = render_top_status_bar(ctx);
    let hero = render_hero_header(ctx);

    let left_agents = render_agents_column(ctx);
    let right_sidebar = render_right_column(ctx);

    let main_grid = row![
        container(left_agents)
            .width(Length::FillPortion(65))
            .height(Length::Fill),
        space().width(20),
        container(right_sidebar)
            .width(Length::FillPortion(35))
            .height(Length::Fill),
    ]
    .width(Length::Fill)
    .height(Length::Fill);

    let unlock_bar = render_unlock_hud(ctx);

    let root = column![
        top_bar,
        space().height(18),
        hero,
        space().height(20),
        main_grid,
        space().height(18),
        unlock_bar,
    ]
    .padding(Padding::from([26, 36]))
    .width(Length::Fill)
    .height(Length::Fill);

    container(root)
        .width(Length::Fill)
        .height(Length::Fill)
        .style(move |_| container::Style {
            background: Some(bg.into()),
            ..Default::default()
        })
        .into()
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
        pill("WATCHDOG ARMED", success, ctx.theme)
    } else {
        pill("WATCHDOG OFF", muted, ctx.theme)
    };

    let awake_pill = if ctx.snapshot.status.keep_awake {
        pill("KEEP-AWAKE ON", success, ctx.theme)
    } else {
        pill("KEEP-AWAKE OFF", muted, ctx.theme)
    };

    let mut left_pills = row![
        pill("VEIL", accent, ctx.theme),
        pill(mode_label, mode_color, ctx.theme),
        watchdog_pill,
        awake_pill,
    ]
    .spacing(10)
    .align_y(Alignment::Center);

    if ctx.snapshot.status.attention_count > 0 {
        left_pills = left_pills.push(pill(
            format!("{} NEEDS ATTENTION", ctx.snapshot.status.attention_count),
            c(ctx.theme.warn_rgba()),
            ctx.theme,
        ));
    }

    let lock_elapsed = ctx
        .snapshot
        .status
        .locked_since
        .map(format_elapsed)
        .unwrap_or_else(|| "0s".into());

    let right_meta = text(format!(
        "Locked {} · {} monitor(s) · theme: {}",
        lock_elapsed, ctx.snapshot.status.monitors, ctx.theme.name
    ))
    .size(13)
    .color(muted);

    row![left_pills, space().width(Length::Fill), right_meta]
        .width(Length::Fill)
        .align_y(Alignment::Center)
        .into()
}

fn render_hero_header<'a, M: 'a>(ctx: &ViewContext<'a>) -> Element<'a, M> {
    let txt = c(ctx.theme.text_primary_rgba());
    let secondary = c(ctx.theme.text_secondary_rgba());
    let muted = c(ctx.theme.text_muted_rgba());

    let time_fmt = if ctx.config.display.show_seconds {
        "%H:%M:%S"
    } else {
        "%H:%M"
    };
    let time_str = ctx.now.format(time_fmt).to_string();
    let date_str = ctx.now.format("%A, %B %d, %Y").to_string();

    row![
        column![
            text(time_str).size(56).color(txt),
            text(date_str).size(15).color(secondary),
        ]
        .spacing(2),
        space().width(Length::Fill),
        column![
            text(ctx.config.general.headline.as_str())
                .size(15)
                .color(secondary),
            text(format!(
                "{} running · {} total task(s) · {} widget(s)",
                ctx.snapshot.status.active_agents,
                ctx.snapshot.agents.len(),
                ctx.snapshot.widgets.len()
            ))
            .size(13)
            .color(muted),
        ]
        .align_x(Alignment::End)
        .spacing(4),
    ]
    .width(Length::Fill)
    .align_y(Alignment::End)
    .into()
}

fn render_agents_column<'a, M: 'a>(ctx: &ViewContext<'a>) -> Element<'a, M> {
    let secondary = c(ctx.theme.text_secondary_rgba());
    let muted = c(ctx.theme.text_muted_rgba());
    let surface = c(ctx.theme.bg_surface_rgba());
    let border = c(ctx.theme.border_rgba());
    let radius = ctx.theme.card_radius;

    let title_row = row![
        text("AGENT TELEMETRY").size(13).color(secondary),
        space().width(Length::Fill),
        text(format!("rev #{}", ctx.snapshot.revision))
            .size(12)
            .color(muted),
    ];

    let body: Element<'a, M> = if ctx.snapshot.agents.is_empty() {
        container(
            column![
                text("No active agents reporting yet")
                    .size(18)
                    .color(secondary),
                space().height(8),
                text("Push live status from any CLI, Coding Agent, or Computer-Use script:")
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
        .into()
    } else {
        let mut list = Column::new().spacing(12).width(Length::Fill);
        for agent in &ctx.snapshot.agents {
            list = list.push(render_agent_card(agent, ctx.theme));
        }
        scrollable(list)
            .width(Length::Fill)
            .height(Length::Fill)
            .into()
    };

    column![title_row, space().height(10), body]
        .width(Length::Fill)
        .height(Length::Fill)
        .into()
}

fn render_agent_card<'a, M: 'a>(agent: &'a AgentReport, theme: &'a VeilTheme) -> Element<'a, M> {
    let surface = c(theme.bg_surface_rgba());
    let txt = c(theme.text_primary_rgba());
    let secondary = c(theme.text_secondary_rgba());
    let muted = c(theme.text_muted_rgba());
    let radius = theme.card_radius;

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

    let mut header = Row::new().spacing(10).align_y(Alignment::Center);
    header = header.push(pill(agent.status.label(), status_color, theme));
    header = header.push(text(agent.title.as_str()).size(16).color(txt));
    if let Some(src) = &agent.source {
        header = header.push(text(format!("[{src}]")).size(12).color(muted));
    }
    if agent.pinned {
        header = header.push(text("PINNED").size(11).color(c(theme.accent_rgba())));
    }
    header = header.push(space().width(Length::Fill));
    header = header.push(
        text(format!(
            "elapsed {} · updated {} ago",
            format_elapsed(agent.started_at),
            format_elapsed(agent.updated_at)
        ))
        .size(12)
        .color(muted),
    );

    let mut card = Column::new().spacing(8).push(header);

    if let Some(step) = &agent.step {
        card = card.push(text(step.as_str()).size(14).color(secondary));
    }

    if let Some(pct) = agent.progress {
        let bar_bg = c(theme.bg_elevated_rgba());
        let bar = progress_bar(0.0..=100.0, pct)
            .girth(8)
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
                space().width(10),
                text(format!("{pct:.0}%")).size(13).color(status_color),
            ]
            .align_y(Alignment::Center),
        );
    }

    if !agent.tags.is_empty() {
        let tags_line = agent
            .tags
            .iter()
            .map(|t| format!("#{t}"))
            .collect::<Vec<_>>()
            .join("  ");
        card = card.push(text(tags_line).size(11).color(muted));
    }

    container(card)
        .padding(16)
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

fn render_right_column<'a, M: 'a>(ctx: &ViewContext<'a>) -> Element<'a, M> {
    let secondary = c(ctx.theme.text_secondary_rgba());
    let muted = c(ctx.theme.text_muted_rgba());

    let mut col = Column::new()
        .spacing(12)
        .width(Length::Fill)
        .height(Length::Fill);

    col = col.push(text("WIDGETS & METRICS").size(13).color(secondary));

    if ctx.snapshot.widgets.is_empty() {
        let surface = c(ctx.theme.bg_surface_rgba());
        let border = c(ctx.theme.border_rgba());
        let radius = ctx.theme.card_radius;
        col = col.push(
            container(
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
            }),
        );
    } else {
        let mut w_col = Column::new().spacing(10).width(Length::Fill);
        for w in ctx.snapshot.widgets.iter().take(6) {
            w_col = w_col.push(render_widget_card(w, ctx.theme));
        }
        col = col.push(w_col);
    }

    if ctx.config.display.show_logs_on_primary {
        col = col.push(space().height(6));
        col = col.push(text("ACTIVITY LOG").size(13).color(secondary));
        col = col.push(render_log_panel(ctx, 14));
    }

    col.into()
}

fn render_widget_card<'a, M: 'a>(w: &'a WidgetItem, theme: &'a VeilTheme) -> Element<'a, M> {
    let surface = c(theme.bg_surface_rgba());
    let txt = c(theme.text_primary_rgba());
    let muted = c(theme.text_muted_rgba());
    let radius = theme.card_radius;

    let tone_color = match w.tone {
        WidgetTone::Neutral => c(theme.text_secondary_rgba()),
        WidgetTone::Info => c(theme.info_rgba()),
        WidgetTone::Success => c(theme.success_rgba()),
        WidgetTone::Warn => c(theme.warn_rgba()),
        WidgetTone::Danger => c(theme.danger_rgba()),
    };

    let mut content = column![
        row![
            text(w.label.as_str()).size(12).color(muted),
            space().width(Length::Fill),
            text(w.value.as_str()).size(18).color(txt),
        ]
        .align_y(Alignment::Center),
    ]
    .spacing(6);

    if let Some(sub) = &w.subtext {
        content = content.push(text(sub.as_str()).size(12).color(tone_color));
    }

    if let Some(pct) = w.progress {
        let bar_bg = c(theme.bg_elevated_rgba());
        content = content.push(
            progress_bar(0.0..=100.0, pct)
                .girth(6)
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

fn render_log_panel<'a, M: 'a>(ctx: &ViewContext<'a>, limit: usize) -> Element<'a, M> {
    let surface = c(ctx.theme.bg_surface_rgba());
    let border = c(ctx.theme.border_rgba());
    let muted = c(ctx.theme.text_muted_rgba());
    let radius = ctx.theme.card_radius;

    let mut lines = Column::new().spacing(6).width(Length::Fill);
    let total = ctx.snapshot.logs.len();
    let skip = total.saturating_sub(limit);

    if total == 0 {
        lines = lines.push(text("Waiting for events...").size(12).color(muted));
    } else {
        for entry in ctx.snapshot.logs.iter().skip(skip) {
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
        text(format!("[{}]", entry.source)).size(11).color(lvl_color),
        text(entry.message.as_str()).size(12).color(lvl_color),
    ]
    .spacing(8)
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

    let feedback_color = if ctx.feedback_is_error {
        danger
    } else {
        muted
    };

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

fn pill<'a, M: 'a>(label: impl Into<String>, color: Color, theme: &'a VeilTheme) -> Element<'a, M> {
    let bg = Color::from_rgba(color.r, color.g, color.b, 0.14);
    let _ = theme;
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
