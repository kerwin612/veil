//! Universal native GPU `LayoutDocument` renderer for Veil's surfaces (`Lock` and `Panel`).
//! Uses Veil's unified typography, glowing status indicators, shadows, and thin scrollbars.

use crate::design::{
    ButtonTone, FONT_BOLD, FONT_LIGHT, FONT_MONO, FONT_MONO_SEMIBOLD, FONT_SEMIBOLD, FONT_UI,
    Palette, badge, chip, status_dot, styled_button, styled_scrollable, to_color, veil_logo,
    with_alpha,
};
use crate::overlay::{AnchorBox, GeometryCollector};
use chrono::{DateTime, Local, Utc};
use iced::widget::canvas::{self, Canvas, Frame, Geometry, Path, Stroke};
use iced::widget::{
    Column, Row, column, container, mouse_area, progress_bar, responsive, row, space, text,
};
use iced::{
    Alignment, Border, Color, Element, Length, Padding, Point, Rectangle, Renderer, Shadow, Size,
    Theme, Vector,
};
use std::collections::HashMap;
use veil_core::{Rgba, VeilConfig, VeilTheme};
use veil_protocol::{
    AgentListFit, AgentReport, AgentStatus, ColorSpec, DashboardSnapshot, LayoutAlign,
    LayoutDocument, LayoutLength, LayoutNode, LockMode, LogEntry, LogLevel, PixelFrame,
    SurfaceKind, WidgetItem, WidgetTone, matches_pattern,
};

/// Interactive UI events emitted by declarative `LayoutNode::ActionButton`, `PixelCanvas`, or Ambient Display HUD.
#[derive(Debug, Clone)]
pub enum SurfaceUiEvent {
    PluginAction { plugin_id: String, action: String },
    ExitAmbientDisplay,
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
    pub viewport_width: f32,
    pub viewport_height: f32,
    pub geometry: Option<GeometryCollector>,
}

fn wrap_anchor<'a>(
    ctx: &ViewContext<'a>,
    id: impl Into<String>,
    kind: impl Into<String>,
    elem: Element<'a, SurfaceUiEvent>,
) -> Element<'a, SurfaceUiEvent> {
    if let Some(collector) = &ctx.geometry {
        AnchorBox::new(id, kind, collector.clone(), elem).into()
    } else {
        elem
    }
}

fn anchor_slug(raw: &str) -> String {
    let mut slug = String::new();
    let mut prev_dash = false;
    for ch in raw.chars() {
        if ch.is_ascii_alphanumeric() {
            slug.push(ch.to_ascii_lowercase());
            prev_dash = false;
        } else if !prev_dash && !slug.is_empty() {
            slug.push('-');
            prev_dash = true;
        }
    }
    slug.trim_end_matches('-').to_string()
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

fn is_portrait_or_narrow(viewport_width: f32, viewport_height: f32) -> bool {
    viewport_height > viewport_width * 1.08 || viewport_width < 780.0
}

fn effective_lock_padding(
    doc_padding: [f32; 2],
    viewport_width: f32,
    viewport_height: f32,
) -> [f32; 2] {
    let v = if viewport_height < 640.0 {
        doc_padding[0].min(12.0)
    } else if viewport_height < 820.0 {
        doc_padding[0].min(20.0)
    } else {
        doc_padding[0]
    };
    let h = if viewport_width < 780.0 {
        doc_padding[1].min(16.0)
    } else {
        doc_padding[1]
    };
    [v.max(0.0), h.max(0.0)]
}

fn lock_available_bounds(ctx: &ViewContext<'_>, pad: [f32; 2]) -> (f32, f32) {
    let w = (ctx.viewport_width - pad[1] * 2.0).max(240.0);
    let h = (ctx.viewport_height - pad[0] * 2.0).max(200.0);
    (w, h)
}

fn resolve_width_for_surface(ctx: &ViewContext<'_>, len: LayoutLength, avail_w: f32) -> Length {
    match len {
        LayoutLength::Fixed(px) if ctx.surface == SurfaceKind::Lock => {
            Length::Fixed(px.min(avail_w).max(0.0))
        }
        other => resolve_length(other),
    }
}

fn resolve_height_for_surface(ctx: &ViewContext<'_>, len: LayoutLength, avail_h: f32) -> Length {
    match len {
        LayoutLength::Fixed(px) if ctx.surface == SurfaceKind::Lock => {
            Length::Fixed(px.min((avail_h * 0.55).max(120.0)).max(0.0))
        }
        other => resolve_length(other),
    }
}

fn scale_clock_size(requested: f32, viewport_width: f32, surface: SurfaceKind) -> f32 {
    if surface == SurfaceKind::Lock && viewport_width < 680.0 {
        requested.min((viewport_width * 0.11).clamp(28.0, requested))
    } else {
        requested
    }
}

fn is_structural_row_child(node: &LayoutNode) -> bool {
    matches!(
        node,
        LayoutNode::Column { .. }
            | LayoutNode::Row { .. }
            | LayoutNode::Card { .. }
            | LayoutNode::Scroll { .. }
            | LayoutNode::BentoGrid { .. }
            | LayoutNode::Carousel { .. }
            | LayoutNode::SlotClock { .. }
            | LayoutNode::SlotAgentList { .. }
            | LayoutNode::SlotWidgetGrid { .. }
            | LayoutNode::SlotLogStream { .. }
            | LayoutNode::SlotStage { .. }
            | LayoutNode::SlotChannelFeed { .. }
            | LayoutNode::SlotChannelView { .. }
            | LayoutNode::TerminalFeed { .. }
            | LayoutNode::PixelCanvas { .. }
            | LayoutNode::Sparkline { .. }
            | LayoutNode::Anchor { .. }
    )
}

/// On portrait or narrow Lock viewports, automatically reflow multi-pane horizontal `Row`
/// containers (such as 58/42 split dashboards or clock+metadata headers) into vertical `Column`s
/// so custom / plugin Lock layouts remain readable and never crush columns into slivers.
/// Lightweight inline micro-rows (e.g. `[Text, Spacer, Text]` or `[Badge, Badge]`) stay horizontal.
fn should_reflow_row_to_column(
    surface: SurfaceKind,
    children: &[LayoutNode],
    viewport_width: f32,
    viewport_height: f32,
) -> bool {
    if surface != SurfaceKind::Lock || !is_portrait_or_narrow(viewport_width, viewport_height) {
        return false;
    }
    let substantive: Vec<&LayoutNode> = children
        .iter()
        .filter(|c| !matches!(c, LayoutNode::Spacer { .. } | LayoutNode::Divider { .. }))
        .collect();
    substantive.len() >= 2 && substantive.iter().any(|c| is_structural_row_child(c))
}

fn is_horizontal_only_spacer(node: &LayoutNode) -> bool {
    matches!(
        node,
        LayoutNode::Spacer {
            height: LayoutLength::Shrink,
            ..
        }
    )
}

fn adapt_child_for_reflowed_column(node: &LayoutNode) -> LayoutNode {
    match node {
        LayoutNode::Column {
            spacing,
            padding,
            width,
            height,
            align,
            children,
        } => LayoutNode::Column {
            spacing: *spacing,
            padding: *padding,
            width: match width {
                LayoutLength::FillPortion(_) => LayoutLength::Fill,
                other => *other,
            },
            height: *height,
            align: if *align == LayoutAlign::End {
                LayoutAlign::Start
            } else {
                *align
            },
            children: children.clone(),
        },
        LayoutNode::Card {
            title,
            padding,
            width,
            height,
            background,
            border,
            radius,
            child,
        } => LayoutNode::Card {
            title: title.clone(),
            padding: *padding,
            width: match width {
                LayoutLength::FillPortion(_) => LayoutLength::Fill,
                other => *other,
            },
            height: *height,
            background: background.clone(),
            border: border.clone(),
            radius: *radius,
            child: child.clone(),
        },
        LayoutNode::Scroll {
            width,
            height,
            child,
        } => LayoutNode::Scroll {
            width: match width {
                LayoutLength::FillPortion(_) => LayoutLength::Fill,
                other => *other,
            },
            height: *height,
            child: child.clone(),
        },
        LayoutNode::Carousel {
            interval_secs,
            show_indicator,
            width,
            height,
            children,
        } => LayoutNode::Carousel {
            interval_secs: *interval_secs,
            show_indicator: *show_indicator,
            width: match width {
                LayoutLength::FillPortion(_) => LayoutLength::Fill,
                other => *other,
            },
            height: *height,
            children: children.clone(),
        },
        other => other.clone(),
    }
}

/// Remove `SlotUnlockHud` from anywhere inside a custom layout AST so the kernel can pin it
/// unconditionally at the bottom of the primary Lock screen outside the clipped body stage.
/// Guarantees that even tall/rotated/overflowing custom Lock layouts can NEVER push the unlock
/// feedback bar off-screen.
fn strip_unlock_hud(node: &LayoutNode) -> Option<LayoutNode> {
    match node {
        LayoutNode::SlotUnlockHud => None,
        LayoutNode::Column {
            spacing,
            padding,
            width,
            height,
            align,
            children,
        } => Some(LayoutNode::Column {
            spacing: *spacing,
            padding: *padding,
            width: *width,
            height: *height,
            align: *align,
            children: children.iter().filter_map(strip_unlock_hud).collect(),
        }),
        LayoutNode::Row {
            spacing,
            padding,
            width,
            height,
            align,
            children,
        } => Some(LayoutNode::Row {
            spacing: *spacing,
            padding: *padding,
            width: *width,
            height: *height,
            align: *align,
            children: children.iter().filter_map(strip_unlock_hud).collect(),
        }),
        LayoutNode::Card {
            title,
            padding,
            width,
            height,
            background,
            border,
            radius,
            child,
        } => strip_unlock_hud(child).map(|inner| LayoutNode::Card {
            title: title.clone(),
            padding: *padding,
            width: *width,
            height: *height,
            background: background.clone(),
            border: border.clone(),
            radius: *radius,
            child: Box::new(inner),
        }),
        LayoutNode::Anchor { id, kind, child } => {
            strip_unlock_hud(child).map(|inner| LayoutNode::Anchor {
                id: id.clone(),
                kind: kind.clone(),
                child: Box::new(inner),
            })
        }
        LayoutNode::Scroll {
            width,
            height,
            child,
        } => strip_unlock_hud(child).map(|inner| LayoutNode::Scroll {
            width: *width,
            height: *height,
            child: Box::new(inner),
        }),
        LayoutNode::BentoGrid {
            spacing,
            max_columns,
            children,
        } => Some(LayoutNode::BentoGrid {
            spacing: *spacing,
            max_columns: *max_columns,
            children: children.iter().filter_map(strip_unlock_hud).collect(),
        }),
        LayoutNode::Carousel {
            interval_secs,
            show_indicator,
            width,
            height,
            children,
        } => Some(LayoutNode::Carousel {
            interval_secs: *interval_secs,
            show_indicator: *show_indicator,
            width: *width,
            height: *height,
            children: children.iter().filter_map(strip_unlock_hud).collect(),
        }),
        other => Some(other.clone()),
    }
}

/// Render a declarative `LayoutDocument` onto any surface (`Lock` or `Panel`).
pub fn render_surface<'a>(
    ctx: &ViewContext<'a>,
    document: &'a LayoutDocument,
) -> Element<'a, SurfaceUiEvent> {
    let pal = Palette::from_theme(ctx.theme);
    let default_alpha = match ctx.surface {
        SurfaceKind::Lock => ctx.config.display.opacity.clamp(0.5, 1.0),
        SurfaceKind::Panel => 0.0,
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

    let pad_arr = if ctx.surface == SurfaceKind::Lock {
        effective_lock_padding(document.padding, ctx.viewport_width, ctx.viewport_height)
    } else {
        document.padding
    };
    let (avail_w, avail_h) = lock_available_bounds(ctx, pad_arr);
    let root_flow = RenderFlow::root_with_bounds(avail_w, avail_h);

    // Kernel Security & Orientation Safeguard:
    // On the primary Lock screen, ALWAYS extract `SlotUnlockHud` out of the custom layout body,
    // clip the custom body into a `Length::Fill` stage, and pin the kernel-rendered Unlock HUD
    // at the bottom so rotating a monitor or using an oversized custom layout can NEVER push the
    // unlock bar off-screen.
    let content: Element<'a, SurfaceUiEvent> = if ctx.surface == SurfaceKind::Lock && ctx.is_primary
    {
        let body_node = strip_unlock_hud(&document.root);
        let body_elem: Element<'a, SurfaceUiEvent> = match body_node {
            Some(ref node) => render_node(ctx, pal, node, root_flow),
            None => space().width(Length::Fill).height(Length::Fill).into(),
        };
        column![
            container(body_elem)
                .width(Length::Fill)
                .height(Length::Fill)
                .clip(true),
            wrap_anchor(
                ctx,
                "builtin:unlock_hud",
                "reserved",
                render_unlock_hud(ctx, pal),
            ),
        ]
        .spacing(12)
        .width(Length::Fill)
        .height(Length::Fill)
        .into()
    } else {
        let rendered = render_node(ctx, pal, &document.root, root_flow);
        if ctx.surface == SurfaceKind::Lock {
            container(rendered)
                .width(Length::Fill)
                .height(Length::Fill)
                .clip(true)
                .into()
        } else {
            rendered
        }
    };

    let pad = Padding::from([pad_arr[0], pad_arr[1]]);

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

/// Propagated ancestor layout constraints used by dynamic slots (such as `SlotAgentList`)
/// to decide whether they may claim `Length::Fill` vertically or must size to intrinsic content,
/// plus available Lock viewport bounds for clamping oversized `Fixed` dimensions.
#[derive(Clone, Copy, Debug, PartialEq)]
struct RenderFlow {
    /// True when the ancestor vertical chain from the viewport root (or an enclosing `Fixed`
    /// ancestor) provides a bounded height rather than `LayoutLength::Shrink`.
    height_bounded: bool,
    /// True when inside an actual iced `scrollable` container (Panel `Scroll`), where children
    /// must never request `Length::Fill` vertically.
    in_scroll: bool,
    avail_w: f32,
    avail_h: f32,
}

impl RenderFlow {
    #[cfg(test)]
    const fn root() -> Self {
        Self {
            height_bounded: true,
            in_scroll: false,
            avail_w: 1440.0,
            avail_h: 900.0,
        }
    }

    const fn root_with_bounds(avail_w: f32, avail_h: f32) -> Self {
        Self {
            height_bounded: true,
            in_scroll: false,
            avail_w,
            avail_h,
        }
    }

    const fn shrink() -> Self {
        Self {
            height_bounded: false,
            in_scroll: false,
            avail_w: 1440.0,
            avail_h: 900.0,
        }
    }

    fn with_height(self, height: LayoutLength) -> Self {
        Self {
            height_bounded: child_height_bounded(self.height_bounded, height),
            in_scroll: self.in_scroll,
            avail_w: self.avail_w,
            avail_h: self.avail_h,
        }
    }
}

fn child_height_bounded(parent_bounded: bool, node_height: LayoutLength) -> bool {
    match node_height {
        LayoutLength::Shrink => false,
        LayoutLength::Fixed(_) => true,
        LayoutLength::Fill | LayoutLength::FillPortion(_) => parent_bounded,
    }
}

fn should_fill_agent_list(surface: SurfaceKind, flow: RenderFlow, fit: AgentListFit) -> bool {
    match fit {
        AgentListFit::Auto => {
            surface == SurfaceKind::Lock && flow.height_bounded && !flow.in_scroll
        }
        AgentListFit::Content => false,
        AgentListFit::Fill => !flow.in_scroll,
    }
}

fn render_node<'a>(
    ctx: &ViewContext<'a>,
    pal: Palette,
    node: &LayoutNode,
    flow: RenderFlow,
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
            let child_flow = flow.with_height(*height);
            let mut col = Column::new()
                .spacing(*spacing)
                .padding(Padding::from([padding[0], padding[1]]))
                .width(resolve_width_for_surface(ctx, *width, flow.avail_w))
                .height(resolve_height_for_surface(ctx, *height, flow.avail_h))
                .align_x(resolve_align(*align));
            for child in children {
                col = col.push(render_node(ctx, pal, child, child_flow));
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
            let child_flow = flow.with_height(*height);
            if should_reflow_row_to_column(
                ctx.surface,
                children,
                ctx.viewport_width,
                ctx.viewport_height,
            ) {
                let fills_vertically =
                    matches!(height, LayoutLength::Fill | LayoutLength::FillPortion(_));
                let mut col = Column::new()
                    .spacing(spacing.min(14.0))
                    .padding(Padding::from([padding[0], padding[1]]))
                    .width(resolve_width_for_surface(ctx, *width, flow.avail_w))
                    .height(resolve_height_for_surface(ctx, *height, flow.avail_h))
                    .align_x(Alignment::Start);
                for child in children {
                    if is_horizontal_only_spacer(child) {
                        continue;
                    }
                    let adapted = adapt_child_for_reflowed_column(child);
                    let elem = render_node(ctx, pal, &adapted, child_flow);
                    if fills_vertically {
                        col = col.push(
                            container(elem)
                                .width(Length::Fill)
                                .height(Length::FillPortion(1))
                                .clip(true),
                        );
                    } else {
                        col = col.push(elem);
                    }
                }
                return col.into();
            }

            let mut r = Row::new()
                .spacing(*spacing)
                .padding(Padding::from([padding[0], padding[1]]))
                .width(resolve_width_for_surface(ctx, *width, flow.avail_w))
                .height(resolve_height_for_surface(ctx, *height, flow.avail_h))
                .align_y(resolve_align(*align));
            for child in children {
                r = r.push(render_node(ctx, pal, child, child_flow));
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
            let child_flow = flow.with_height(*height);

            let inner: Element<'a, SurfaceUiEvent> = if let Some(t) = title {
                let heading = interpolate_template(t, ctx);
                column![
                    text(heading)
                        .size(11)
                        .font(FONT_SEMIBOLD)
                        .color(pal.text_muted),
                    space().height(10),
                    render_node(ctx, pal, child, child_flow),
                ]
                .width(Length::Fill)
                .into()
            } else {
                render_node(ctx, pal, child, child_flow)
            };

            let card_elem: Element<'a, SurfaceUiEvent> = container(inner)
                .padding(*padding)
                .width(resolve_width_for_surface(ctx, *width, flow.avail_w))
                .height(resolve_height_for_surface(ctx, *height, flow.avail_h))
                .clip(ctx.surface == SurfaceKind::Lock)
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
                .into();
            if let Some(t) = title {
                let slug = anchor_slug(&interpolate_template(t, ctx));
                if !slug.is_empty() {
                    return wrap_anchor(ctx, format!("card:{slug}"), "card", card_elem);
                }
            }
            card_elem
        }
        LayoutNode::Anchor { id, kind, child } => {
            let rendered = render_node(ctx, pal, child, flow);
            // Only the kernel-rendered `SlotUnlockHud` may declare `kind = "reserved"` or
            // `id = "builtin:unlock_hud"`; plugin-authored Anchor nodes are downgraded safely.
            let safe_kind = if kind.eq_ignore_ascii_case("reserved") {
                "custom".to_string()
            } else {
                kind.clone()
            };
            let safe_id = if id.eq_ignore_ascii_case("builtin:unlock_hud") {
                "custom:unlock_hud".to_string()
            } else {
                id.clone()
            };
            wrap_anchor(ctx, safe_id, safe_kind, rendered)
        }
        LayoutNode::Scroll {
            width,
            height,
            child,
        } => {
            if ctx.surface == SurfaceKind::Lock {
                // Lock Screen is a non-interactive ambient showcase surface: never draw scrollbars.
                let child_flow = flow.with_height(*height);
                container(render_node(ctx, pal, child, child_flow))
                    .width(resolve_length(*width))
                    .height(resolve_length(*height))
                    .into()
            } else {
                let scroll_flow = RenderFlow {
                    height_bounded: false,
                    in_scroll: true,
                    avail_w: flow.avail_w,
                    avail_h: flow.avail_h,
                };
                container(styled_scrollable(
                    container(render_node(ctx, pal, child, scroll_flow))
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
                .into()
            }
        }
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
                FONT_UI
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
            let eff_size = scale_clock_size(*size, ctx.viewport_width, ctx.surface);
            let mut col = column![
                text(time_str)
                    .size(eff_size)
                    .font(if eff_size >= 48.0 {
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
            wrap_anchor(ctx, "builtin:clock", "slot", col.into())
        }
        LayoutNode::SlotAgentList {
            compact,
            max_items,
            filter_source,
            filter_id_prefix,
            filter_tag,
            only_active,
            show_empty_hint,
            fit,
        } => render_agent_list_slot(
            ctx,
            pal,
            *compact,
            *max_items,
            filter_source.as_deref(),
            filter_id_prefix.as_deref(),
            filter_tag.as_deref(),
            *only_active,
            *show_empty_hint,
            *fit,
            flow,
        ),
        LayoutNode::SlotWidgetGrid {
            max_items,
            compact,
            filter_id_prefix,
        } => render_widget_grid_slot(ctx, pal, *max_items, *compact, filter_id_prefix.as_deref()),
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
        LayoutNode::SlotUnlockHud => wrap_anchor(
            ctx,
            "builtin:unlock_hud",
            "reserved",
            render_unlock_hud(ctx, pal),
        ),
        LayoutNode::SlotChannelView {
            namespace,
            key_filter,
            title,
            max_items,
        } => render_channel_view_slot(
            ctx,
            pal,
            namespace,
            key_filter.as_deref(),
            title.as_deref(),
            *max_items,
        ),
        LayoutNode::SlotChannelFeed {
            namespace,
            key_filter,
            title,
            empty_text,
            max_items,
            hero_size,
            item_size,
        } => render_channel_feed_slot(
            ctx,
            pal,
            namespace,
            key_filter.as_deref(),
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
        } => {
            let clamped_height = match height {
                LayoutLength::Fixed(px) if ctx.surface == SurfaceKind::Lock => {
                    LayoutLength::Fixed(px.min((flow.avail_h * 0.34).max(120.0)).max(0.0))
                }
                other => *other,
            };
            render_pixel_canvas(
                ctx,
                pal,
                namespace,
                key,
                *width,
                clamped_height,
                on_click_action.as_deref(),
            )
        }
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
        LayoutNode::BentoGrid {
            spacing,
            max_columns,
            children,
        } => render_bento_grid(ctx, pal, *spacing, *max_columns, children, flow),
        LayoutNode::Carousel {
            interval_secs,
            show_indicator,
            width,
            height,
            children,
        } => render_carousel(
            ctx,
            pal,
            *interval_secs,
            *show_indicator,
            *width,
            *height,
            children,
            flow,
        ),
        LayoutNode::Sparkline {
            namespace,
            key,
            values,
            label,
            unit,
            color,
            height,
            fill,
        } => {
            let eff_h = if ctx.surface == SurfaceKind::Lock {
                height.min((flow.avail_h * 0.28).max(72.0))
            } else {
                *height
            };
            render_sparkline(
                ctx,
                pal,
                namespace.as_deref(),
                key.as_deref(),
                values,
                label.as_deref(),
                unit.as_deref(),
                color.as_ref(),
                eff_h,
                *fill,
            )
        }
        LayoutNode::Ticker {
            namespace,
            key_filter,
            text,
            prefix,
            color,
            speed_chars_per_sec,
        } => render_ticker(
            ctx,
            pal,
            namespace.as_deref(),
            key_filter.as_deref(),
            text.as_deref(),
            prefix.as_deref(),
            color.as_ref(),
            *speed_chars_per_sec,
        ),
        LayoutNode::TerminalFeed {
            namespace,
            key_filter,
            title,
            max_lines,
            accent,
            empty_text,
        } => render_terminal_feed(
            ctx,
            pal,
            namespace,
            key_filter.as_deref(),
            title.as_deref(),
            *max_lines,
            accent.as_ref(),
            empty_text.as_deref(),
        ),
        LayoutNode::SlotStage {
            namespace,
            key_filter,
            title,
            interval_secs,
            empty_text,
        } => render_stage_slot(
            ctx,
            pal,
            namespace,
            key_filter.as_deref(),
            title.as_deref(),
            *interval_secs,
            empty_text.as_deref(),
        ),
        LayoutNode::SlotModule { .. } => space().width(0).height(0).into(),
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
    let is_security_lock = ctx.snapshot.status.capabilities.ghost_capture_exclusion;
    let compact_bar = ctx.viewport_width < 920.0;
    let (mode_label, mode_color) = if !is_security_lock {
        (
            if compact_bar {
                "AMBIENT"
            } else {
                "AMBIENT STATUS DISPLAY"
            },
            pal.accent,
        )
    } else {
        match ctx.snapshot.status.lock_mode {
            LockMode::Ghost => (
                if compact_bar {
                    "GHOST"
                } else {
                    "GHOST · CUA PASSTHROUGH"
                },
                pal.accent,
            ),
            LockMode::Strict => ("STRICT LOCK", pal.warn),
        }
    };

    let mut left_pills = row![
        veil_logo(pal, 22.0),
        text("VEIL").size(13).font(FONT_SEMIBOLD).color(pal.text),
        badge(mode_label, mode_color),
    ]
    .spacing(if compact_bar { 6 } else { 10 })
    .align_y(Alignment::Center);

    if is_security_lock {
        left_pills = left_pills.push(badge(
            if ctx.snapshot.status.watchdog_armed {
                if compact_bar {
                    "WATCHDOG"
                } else {
                    "WATCHDOG ARMED"
                }
            } else if compact_bar {
                "STANDBY"
            } else {
                "WATCHDOG STANDBY"
            },
            if ctx.snapshot.status.watchdog_armed {
                pal.success
            } else {
                pal.text_muted
            },
        ));
    }

    if !compact_bar || ctx.snapshot.status.attention_count == 0 {
        left_pills = left_pills.push(badge(
            if ctx.snapshot.status.keep_awake {
                "AWAKE"
            } else {
                "SLEEP"
            },
            if ctx.snapshot.status.keep_awake {
                pal.success
            } else {
                pal.text_muted
            },
        ));
    }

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

    let elapsed_prefix = if is_security_lock {
        "Locked"
    } else {
        "Display"
    };
    let right_meta = text(format!(
        "{elapsed_prefix} {}  ·  {} display  ·  {} plugins  ·  {}",
        lock_elapsed,
        ctx.snapshot.status.monitors,
        ctx.snapshot.status.active_plugins,
        ctx.theme.name
    ))
    .size(if compact_bar { 11 } else { 12 })
    .font(FONT_MONO)
    .color(pal.text_muted);

    if compact_bar {
        column![left_pills, right_meta]
            .spacing(6)
            .width(Length::Fill)
            .into()
    } else {
        row![left_pills, space().width(Length::Fill), right_meta]
            .width(Length::Fill)
            .align_y(Alignment::Center)
            .into()
    }
}

/// Deterministic time-sliced pagination helper for zero-scroll ambient surfaces.
/// Returns `(start_idx, end_idx, page_idx, total_pages)`.
fn ambient_page_slice(
    total: usize,
    page_size: usize,
    now_secs: i64,
    interval_secs: u64,
) -> (usize, usize, usize, usize) {
    if total == 0 || page_size == 0 || total <= page_size {
        return (0, total, 0, 1);
    }
    let total_pages = total.div_ceil(page_size);
    let interval = interval_secs.max(1);
    let step = (now_secs.max(0) as u64 / interval) as usize;
    let page_idx = step % total_pages;
    let start = page_idx * page_size;
    let end = (start + page_size).min(total);
    (start, end, page_idx, total_pages)
}

fn render_page_indicator<'a, M: 'a>(
    page_idx: usize,
    total_pages: usize,
    extra_label: Option<String>,
    pal: Palette,
) -> Element<'a, M> {
    if total_pages <= 1 {
        return space().width(0).height(0).into();
    }
    let mut dots = Row::new().spacing(4).align_y(Alignment::Center);
    let visible_dots = total_pages.min(6);
    for i in 0..visible_dots {
        let active = i == (page_idx % visible_dots);
        dots = dots.push(
            container(space().width(if active { 14.0 } else { 5.0 }).height(4.0)).style(
                move |_| container::Style {
                    background: Some(
                        if active {
                            pal.accent
                        } else {
                            with_alpha(pal.text_muted, 0.35)
                        }
                        .into(),
                    ),
                    border: Border {
                        radius: 99.0.into(),
                        ..Default::default()
                    },
                    ..Default::default()
                },
            ),
        );
    }

    let mut strip = Row::new()
        .spacing(8)
        .align_y(Alignment::Center)
        .push(space().width(Length::Fill))
        .push(dots)
        .push(
            text(format!("{}/{}", page_idx + 1, total_pages))
                .size(10.5)
                .font(FONT_MONO_SEMIBOLD)
                .color(pal.text_muted),
        );
    if let Some(extra) = extra_label {
        strip = strip.push(
            text(extra)
                .size(10.5)
                .font(FONT_MONO)
                .color(with_alpha(pal.accent, 0.85)),
        );
    }
    strip.width(Length::Fill).into()
}

/// Calm ambient pagination cadence (seconds per page) when agents exceed visible tile capacity.
const AGENT_PAGE_INTERVAL_SECS: u64 = 12;

/// Approximate terminal/UI display column width of a character (CJK/fullwidth/emoji = 2, ASCII = 1).
fn char_display_cols(ch: char) -> usize {
    if ch.is_ascii() {
        1
    } else {
        // CJK Unified Ideographs, punctuation, Kana, Hangul, Fullwidth forms, and wide symbols.
        match ch as u32 {
            0x1100..=0x115F
            | 0x2E80..=0xA4CF
            | 0xAC00..=0xD7A3
            | 0xF900..=0xFAFF
            | 0xFE10..=0xFE19
            | 0xFE30..=0xFE6F
            | 0xFF00..=0xFF60
            | 0xFFE0..=0xFFE6
            | 0x1F300..=0x1FAFF
            | 0x20000..=0x3FFFD => 2,
            _ => 1,
        }
    }
}

fn str_display_cols(s: &str) -> usize {
    s.chars().map(char_display_cols).sum()
}

/// Collapse whitespace/newlines into single spaces and truncate to at most `max_cols` display
/// columns (counting CJK/wide characters as 2 columns), appending `…` when truncated.
fn truncate_to_display_cols(s: &str, max_cols: usize) -> String {
    let normalized = s.split_whitespace().collect::<Vec<_>>().join(" ");
    if max_cols == 0 || normalized.is_empty() {
        return String::new();
    }
    if str_display_cols(&normalized) <= max_cols {
        return normalized;
    }
    let budget = max_cols.saturating_sub(1);
    let mut used = 0usize;
    let mut out = String::new();
    for ch in normalized.chars() {
        let w = char_display_cols(ch);
        if used + w > budget {
            break;
        }
        out.push(ch);
        used += w;
    }
    out.push('…');
    out
}

fn compact_step_max_cols(container_width: f32) -> usize {
    let usable_w = if container_width.is_finite() && container_width > 60.0 {
        (container_width - 20.0).max(120.0)
    } else {
        360.0
    };
    // 11px font: ~6.6px per ASCII column, ~13.2px per CJK 2-column glyph -> guaranteed single line.
    ((usable_w / 6.6).floor() as usize).max(16)
}

/// Display-column budget for a compact card title (12px semibold) on a single line.
/// Reserves room for the status dot, row spacing, and the right-aligned elapsed/progress label.
fn compact_title_max_cols(container_width: f32) -> usize {
    let usable_w = if container_width.is_finite() && container_width > 60.0 {
        (container_width - 20.0 - 62.0).max(80.0)
    } else {
        300.0
    };
    // 12px semibold: ~7.2px per ASCII column, ~14.4px per CJK 2-column glyph.
    ((usable_w / 7.2).floor() as usize).max(10)
}

/// Estimate the rendered logical height of a single agent card given the container's inner width.
fn estimate_agent_card_height(agent: &AgentReport, compact: bool, container_width: f32) -> f32 {
    let step_trimmed = agent
        .step
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty());

    if compact {
        // padding(9)*2 + border(2) + 12px title line.
        // Compact `step` is always truncated to a single display line (`Wrapping::None`),
        // so card height is deterministic and never jitters or overflows on CJK text.
        let mut h = 36.0;
        if step_trimmed.is_some() {
            h += 4.0 + 14.5;
        }
        if agent.progress.is_some() {
            h += 8.0;
        }
        h
    } else {
        let usable_w = if container_width.is_finite() && container_width > 60.0 {
            (container_width - 34.0).max(120.0)
        } else {
            360.0
        };
        // padding(16)*2 + border(2) + 15px title/badges line
        let mut h = 56.0;
        if let Some(step) = step_trimmed {
            let step_cols = str_display_cols(step);
            let cols_per_line = (usable_w / 7.2).max(18.0);
            // Non-compact steps are not line-capped at render time; the 3-line ceiling only keeps
            // the estimate bounded. Built-in Lock layouts all use compact mode (exact heights).
            let lines = ((step_cols as f32) / cols_per_line).ceil().clamp(1.0, 3.0);
            h += 8.0 + lines * 17.5;
        }
        if agent.progress.is_some() {
            h += 24.0;
        }
        h
    }
}

/// Dynamically compute how many agent rows fit inside the container's measured height `bounds`
/// (or a height-proportional fallback when rendered inside an unbounded scrollable Panel).
fn dynamic_agent_page_size(
    agents: &[AgentReport],
    compact: bool,
    bounds: Size,
    surface: SurfaceKind,
    viewport_height: f32,
    max_items: Option<usize>,
) -> usize {
    if agents.is_empty() {
        return 1;
    }
    let hard_cap = max_items.unwrap_or(agents.len()).max(1);
    let effective_total = agents.len().min(hard_cap);

    let avail_h = if bounds.height.is_finite() && bounds.height > 1.0 {
        bounds.height
    } else {
        match surface {
            SurfaceKind::Lock => {
                let body_h = (viewport_height - 230.0).max(160.0);
                if compact { body_h * 0.50 } else { body_h }
            }
            SurfaceKind::Panel => (viewport_height - 140.0).max(180.0),
        }
    };

    let gap = if compact { 7.0 } else { 10.0 };
    let heights: Vec<f32> = agents
        .iter()
        .take(effective_total)
        .map(|a| estimate_agent_card_height(a, compact, bounds.width))
        .collect();

    // If all agents fit cleanly inside the container with zero pagination, show every one of them.
    let all_height: f32 =
        heights.iter().sum::<f32>() + gap * (effective_total.saturating_sub(1) as f32);
    if all_height <= avail_h + 2.0 {
        return effective_total.max(1);
    }

    // Reserve space for the page indicator row (`gap + ~15px` dots/label) and use a stable
    // per-row stride derived from the average card height so page size never jitters across pages.
    const PAGE_INDICATOR_RESERVE: f32 = 22.0;
    let avg_card_h =
        (heights.iter().sum::<f32>() / heights.len() as f32).max(if compact { 52.0 } else { 78.0 });
    let usable_h = (avail_h - PAGE_INDICATOR_RESERVE).max(avg_card_h);
    let fit = ((usable_h + gap) / (avg_card_h + gap)).floor() as usize;
    fit.clamp(1, hard_cap)
}

#[derive(Clone, Copy)]
struct AgentListLayout {
    pal: Palette,
    surface: SurfaceKind,
    compact: bool,
    viewport_height: f32,
    now_ts: i64,
    max_items: Option<usize>,
}

fn build_agent_list_column<'a, M: 'a>(
    filtered: &[AgentReport],
    bounds: Size,
    layout: AgentListLayout,
) -> Element<'a, M> {
    let page_size = dynamic_agent_page_size(
        filtered,
        layout.compact,
        bounds,
        layout.surface,
        layout.viewport_height,
        layout.max_items,
    );

    let (anchored, rotating): (Vec<&AgentReport>, Vec<&AgentReport>) = filtered
        .iter()
        .partition(|a| a.pinned || a.status.needs_attention());

    let anchor_slots = if rotating.is_empty() || page_size == 1 {
        anchored.len().min(page_size)
    } else {
        anchored.len().min(page_size.saturating_sub(1))
    };
    let rotate_slots = page_size.saturating_sub(anchor_slots);

    let (rot_start, rot_end, page_idx, total_pages) = if rotate_slots > 0 {
        ambient_page_slice(
            rotating.len(),
            rotate_slots,
            layout.now_ts,
            AGENT_PAGE_INTERVAL_SECS,
        )
    } else {
        (0, 0, 0, 1)
    };

    let mut visible: Vec<&AgentReport> = Vec::with_capacity(page_size);
    visible.extend(anchored.iter().take(anchor_slots).copied());
    if rotate_slots > 0 && rot_start < rot_end {
        visible.extend(rotating[rot_start..rot_end].iter().copied());
    }

    let total_all = anchored.len() + rotating.len();
    let hidden_count = total_all.saturating_sub(visible.len());
    let effective_compact =
        layout.compact || (layout.surface == SurfaceKind::Lock && visible.len() >= 4);

    let mut list = Column::new()
        .spacing(if effective_compact { 7 } else { 10 })
        .width(Length::Fill);
    for agent in visible {
        list = list.push(render_agent_card(
            agent,
            layout.pal,
            effective_compact,
            bounds.width,
        ));
    }

    if total_pages > 1 {
        list = list.push(render_page_indicator(
            page_idx,
            total_pages,
            (hidden_count > 0).then(|| format!("+{hidden_count} cycling")),
            layout.pal,
        ));
    } else if hidden_count > 0 {
        list = list.push(
            row![
                space().width(Length::Fill),
                text(format!("+{hidden_count} more"))
                    .size(10.5)
                    .font(FONT_MONO)
                    .color(layout.pal.text_muted),
            ]
            .width(Length::Fill),
        );
    }

    list.into()
}

#[allow(clippy::too_many_arguments)]
fn render_agent_list_slot<'a, M: 'a>(
    ctx: &ViewContext<'a>,
    pal: Palette,
    compact: bool,
    max_items: Option<usize>,
    filter_source: Option<&str>,
    filter_id_prefix: Option<&str>,
    filter_tag: Option<&str>,
    only_active: bool,
    show_empty_hint: bool,
    fit: AgentListFit,
    flow: RenderFlow,
) -> Element<'a, M> {
    let use_fill = should_fill_agent_list(ctx.surface, flow, fit);
    let filtered: Vec<AgentReport> = ctx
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
            if let Some(src) = filter_source.map(str::trim).filter(|s| !s.is_empty())
                && !matches_pattern(a.source.as_deref().unwrap_or(""), src)
            {
                return false;
            }
            if let Some(prefix) = filter_id_prefix.map(str::trim).filter(|s| !s.is_empty()) {
                let pat = if prefix.contains('*') || prefix.contains(',') {
                    prefix.to_string()
                } else {
                    format!("{prefix}*")
                };
                if !matches_pattern(&a.id, &pat) {
                    return false;
                }
            }
            if let Some(tag) = filter_tag.map(str::trim).filter(|s| !s.is_empty())
                && !a.tags.iter().any(|t| matches_pattern(t, tag))
            {
                return false;
            }
            true
        })
        .cloned()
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
        return if !compact && use_fill {
            empty_box.height(Length::Fill).center_y(Length::Fill).into()
        } else {
            empty_box.into()
        };
    }

    let layout = AgentListLayout {
        pal,
        surface: ctx.surface,
        compact,
        viewport_height: ctx.viewport_height,
        now_ts: ctx.now.timestamp(),
        max_items,
    };

    // On bounded zero-scroll Lock Screen tiles (or explicit `fit = "fill"`), measure the
    // container's real pixel height with `responsive()` so the list fills every row that fits.
    // Inside `Shrink` containers (e.g. `busy-coder:lock`, third-party rows) or scrollable Panels,
    // size to intrinsic card content (`Length::Shrink`) so siblings are never pushed or squashed.
    if use_fill {
        responsive(move |bounds: Size| build_agent_list_column(&filtered, bounds, layout))
            .width(Length::Fill)
            .height(Length::Fill)
            .into()
    } else {
        build_agent_list_column(
            &filtered,
            Size::new(ctx.viewport_width, f32::INFINITY),
            layout,
        )
    }
}

fn render_agent_card<'a, M: 'a>(
    agent: &AgentReport,
    pal: Palette,
    compact: bool,
    container_width: f32,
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
        .align_y(Alignment::Center)
        .width(Length::Fill);
    header = header.push(status_dot(status_color, if compact { 6.0 } else { 7.5 }));
    let title_text = if compact {
        // Single line keeps compact card height exact (no wrap on long / CJK project names).
        text(truncate_to_display_cols(
            &agent.title,
            compact_title_max_cols(container_width),
        ))
        .size(12)
        .font(FONT_SEMIBOLD)
        .wrapping(text::Wrapping::None)
        .color(pal.text)
    } else {
        text(agent.title.clone())
            .size(15)
            .font(FONT_SEMIBOLD)
            .color(pal.text)
    };
    if compact {
        header = header.push(title_text.width(Length::Fill));
    } else {
        header = header.push(title_text);
        header = header.push(badge(agent.status.label(), status_color));
        if let Some(src) = &agent.source {
            header = header.push(chip(src.clone(), pal));
        }
        header = header.push(space().width(Length::Fill));
    }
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
        .wrapping(text::Wrapping::None)
        .color(if compact {
            status_color
        } else {
            pal.text_muted
        }),
    );

    let mut card_col = Column::new()
        .spacing(if compact { 4 } else { 8 })
        .push(header);

    if let Some(step) = agent
        .step
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
    {
        if compact {
            let line = truncate_to_display_cols(step, compact_step_max_cols(container_width));
            card_col = card_col.push(
                text(line)
                    .size(11)
                    .wrapping(text::Wrapping::None)
                    .color(pal.text_secondary),
            );
        } else {
            card_col = card_col.push(text(step.to_string()).size(13).color(pal.text_secondary));
        }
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
        .clip(true)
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
    filter_id_prefix: Option<&str>,
) -> Element<'a, M> {
    let widgets: Vec<&WidgetItem> = ctx
        .snapshot
        .widgets
        .iter()
        .filter(|w| {
            let Some(prefix) = filter_id_prefix.map(str::trim).filter(|s| !s.is_empty()) else {
                return true;
            };
            let pat = if prefix.contains('*') || prefix.contains(',') {
                prefix.to_string()
            } else {
                format!("{prefix}*")
            };
            matches_pattern(&w.id, &pat)
        })
        .collect();

    if widgets.is_empty() {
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

    let total = widgets.len();
    let two_col = ctx.surface == SurfaceKind::Lock && ctx.viewport_width >= 960.0 && total >= 3;
    let base_cap = match ctx.surface {
        SurfaceKind::Lock => {
            if two_col {
                if ctx.viewport_height >= 900.0 { 6 } else { 4 }
            } else if compact {
                4
            } else {
                5
            }
        }
        SurfaceKind::Panel => {
            if ctx.viewport_height >= 640.0 {
                5
            } else {
                4
            }
        }
    };
    let page_size = max_items
        .map(|m| m.min(base_cap))
        .unwrap_or(base_cap)
        .max(1);
    let (start, end, page_idx, total_pages) =
        ambient_page_slice(total, page_size, ctx.now.timestamp(), 10);
    let page_items = &widgets[start..end];
    let effective_compact = compact || two_col;

    let mut w_col = Column::new()
        .spacing(if effective_compact { 7 } else { 10 })
        .width(Length::Fill);

    if two_col {
        for pair in page_items.chunks(2) {
            let mut r = Row::new().spacing(8).width(Length::Fill);
            for w in pair {
                r = r.push(
                    container(render_widget_card(w, pal, true)).width(Length::FillPortion(1)),
                );
            }
            if pair.len() == 1 {
                r = r.push(space().width(Length::FillPortion(1)));
            }
            w_col = w_col.push(r);
        }
    } else {
        for w in page_items {
            w_col = w_col.push(render_widget_card(w, pal, effective_compact));
        }
    }

    if total_pages > 1 {
        let hidden = total.saturating_sub(page_items.len());
        w_col = w_col.push(render_page_indicator(
            page_idx,
            total_pages,
            (hidden > 0).then(|| format!("+{hidden} metrics")),
            pal,
        ));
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
                .size(if compact { 12 } else { 17 })
                .font(FONT_MONO_SEMIBOLD)
                .color(pal.text)
                .wrapping(text::Wrapping::None),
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
        .filter(|e| {
            filter_source
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .is_none_or(|src| matches_pattern(&e.source, src))
        })
        .collect();

    let total_all = filtered.len();
    let skip_old = total_all.saturating_sub(limit.max(1));
    // Newest logs first so live events always land on Page 1 immediately.
    let recent: Vec<&LogEntry> = filtered.into_iter().skip(skip_old).rev().collect();

    let per_page = match ctx.surface {
        SurfaceKind::Lock => {
            if ctx.viewport_height >= 960.0 {
                7
            } else if ctx.viewport_height >= 760.0 {
                6
            } else {
                5
            }
        }
        SurfaceKind::Panel => {
            if ctx.viewport_height >= 640.0 {
                6
            } else {
                4
            }
        }
    };

    let (start, end, page_idx, total_pages) = if ctx.surface == SurfaceKind::Lock {
        ambient_page_slice(recent.len(), per_page, ctx.now.timestamp(), 8)
    } else {
        (0, recent.len().min(per_page), 0, 1)
    };

    let mut lines = Column::new().spacing(6).width(Length::Fill);
    if recent.is_empty() {
        lines = lines.push(text("Waiting for events...").size(12).color(pal.text_muted));
    } else {
        for entry in &recent[start..end] {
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

    if total_pages > 1 {
        lines = lines.push(space().height(2)).push(render_page_indicator(
            page_idx,
            total_pages,
            None,
            pal,
        ));
    }

    let inner: Element<'a, M> = if ctx.surface == SurfaceKind::Lock {
        lines.into()
    } else {
        styled_scrollable(
            container(lines)
                .padding(Padding {
                    top: 0.0,
                    right: 2.0,
                    bottom: 0.0,
                    left: 0.0,
                })
                .width(Length::Fill),
            pal,
        )
    };

    container(inner)
        .padding(14)
        .width(Length::Fill)
        .height(if ctx.surface == SurfaceKind::Lock {
            Length::Shrink
        } else {
            height
        })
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

fn is_structured_visual_payload(v: &serde_json::Value) -> bool {
    if v.is_array() {
        return true;
    }
    if let Some(obj) = v.as_object() {
        // PixelFrame (`rows` + `palette`), Sparkline series (`values` array), or Stage `node`.
        if (obj.get("rows").is_some() && obj.get("palette").is_some())
            || obj.get("values").is_some_and(|x| x.is_array())
            || obj.get("node").is_some_and(|x| x.is_object())
        {
            return true;
        }
    }
    false
}

fn render_channel_view_slot<'a, M: 'a>(
    ctx: &ViewContext<'a>,
    pal: Palette,
    namespace: &str,
    key_filter: Option<&str>,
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

    let key_pat = key_filter.map(str::trim).filter(|s| !s.is_empty());
    let matched: Vec<(&String, &veil_protocol::ChannelEntry)> = ctx
        .snapshot
        .channels
        .get(namespace)
        .map(|map| {
            map.iter()
                .filter(|(k, e)| {
                    key_pat.is_none_or(|p| matches_pattern(k, p))
                        && !is_structured_visual_payload(&e.value)
                })
                .take(max_items)
                .collect()
        })
        .unwrap_or_default();

    if !matched.is_empty() {
        for (k, entry) in matched {
            let mut val = format_json_value(&entry.value);
            if val.chars().count() > 72 {
                val = format!("{}…", val.chars().take(71).collect::<String>());
            }
            col = col.push(
                row![
                    text(k.as_str())
                        .size(12)
                        .color(pal.text_secondary)
                        .wrapping(text::Wrapping::None),
                    space().width(Length::Fill),
                    text(val).size(12).font(FONT_MONO_SEMIBOLD).color(pal.text),
                ]
                .spacing(12)
                .align_y(Alignment::Center)
                .width(Length::Fill),
            );
        }
    } else {
        col = col.push(
            text(format!("No data on custom/{namespace} yet"))
                .size(12)
                .color(pal.text_muted),
        );
    }

    container(col)
        .padding(14)
        .width(Length::Fill)
        .clip(true)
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
    key_filter: Option<&str>,
    max_items: usize,
) -> Vec<ChannelFeedItem> {
    let Some(map) = channels.get(namespace) else {
        return Vec::new();
    };
    let key_pat = key_filter.map(str::trim).filter(|s| !s.is_empty());
    let mut items: Vec<ChannelFeedItem> = map
        .iter()
        .filter(|(k, _)| key_pat.is_none_or(|p| matches_pattern(k, p)))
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
    key_filter: Option<&str>,
    title: Option<&str>,
    empty_text: Option<&str>,
    max_items: usize,
    hero_size: f32,
    item_size: f32,
) -> Element<'a, M> {
    let items =
        collect_channel_feed_items(&ctx.snapshot.channels, namespace, key_filter, max_items);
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

    let (pinned_items, unpinned_items): (Vec<ChannelFeedItem>, Vec<ChannelFeedItem>) =
        items.into_iter().partition(|i| i.pinned);
    let unpinned_cap = if pinned_items.is_empty() { 3 } else { 2 };
    let unpinned_total = unpinned_items.len();
    let (u_start, u_end, page_idx, total_pages) =
        ambient_page_slice(unpinned_total, unpinned_cap, ctx.now.timestamp(), 8);

    let mut visible_items: Vec<ChannelFeedItem> = Vec::new();
    visible_items.extend(pinned_items);
    if u_start < u_end {
        visible_items.extend(
            unpinned_items
                .into_iter()
                .skip(u_start)
                .take(u_end - u_start),
        );
    }

    for item in visible_items {
        let is_pinned = item.pinned;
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
        let has_author = item.author.is_some();
        let has_meta = item.meta.is_some();
        if let Some(author) = item.author {
            let t = text(author)
                .size(12)
                .font(FONT_SEMIBOLD)
                .color(pal.text_secondary);
            header = header.push(if has_meta { t } else { t.width(Length::Fill) });
        }
        if let Some(meta) = item.meta {
            header = header.push(text(meta).size(12).color(tone_col).width(Length::Fill));
        } else if !has_author {
            header = header.push(space().width(Length::Fill));
        }
        header = header.push(
            text(ts)
                .size(11)
                .font(FONT_MONO)
                .wrapping(text::Wrapping::None)
                .color(pal.text_muted),
        );

        let body_text = if is_pinned {
            text(item.text)
                .size(hero_size)
                .font(FONT_BOLD)
                .color(pal.text)
        } else {
            text(item.text).size(item_size).color(pal.text)
        };

        let bg = if is_pinned { pal.elevated } else { pal.surface };
        let border_col = if is_pinned {
            with_alpha(tone_col, 0.55)
        } else {
            with_alpha(tone_col, 0.28)
        };
        let pad = if is_pinned {
            Padding::from([16, 18])
        } else {
            Padding::from([11, 14])
        };

        let card_el = container(
            column![header, body_text]
                .spacing(if is_pinned { 10 } else { 6 })
                .width(Length::Fill),
        )
        .padding(pad)
        .width(Length::Fill)
        .clip(true)
        .style(move |_| container::Style {
            background: Some(bg.into()),
            border: Border {
                color: border_col,
                width: if is_pinned { 1.25 } else { 1.0 },
                radius: pal.radius.into(),
            },
            ..Default::default()
        });

        root = root.push(card_el);
    }

    if total_pages > 1 {
        let hidden = unpinned_total.saturating_sub(u_end.saturating_sub(u_start));
        root = root.push(render_page_indicator(
            page_idx,
            total_pages,
            (hidden > 0).then(|| format!("+{hidden} notes")),
            pal,
        ));
    }

    root.into()
}

fn render_unlock_hud<'a>(ctx: &ViewContext<'a>, pal: Palette) -> Element<'a, SurfaceUiEvent> {
    let narrow = ctx.viewport_width < 760.0;

    if !ctx.snapshot.status.capabilities.ghost_capture_exclusion {
        let bar: Element<'a, SurfaceUiEvent> = if narrow {
            row![
                column![
                    row![
                        status_dot(pal.accent, 7.5),
                        text("AMBIENT DISPLAY")
                            .size(11)
                            .font(FONT_SEMIBOLD)
                            .color(pal.accent),
                    ]
                    .spacing(6)
                    .align_y(Alignment::Center),
                    text("Press Esc or click Exit to return")
                        .size(12)
                        .color(pal.text_secondary),
                ]
                .spacing(2)
                .width(Length::Fill),
                styled_button(
                    "Exit",
                    ButtonTone::Primary,
                    pal,
                    SurfaceUiEvent::ExitAmbientDisplay,
                ),
            ]
            .spacing(10)
            .align_y(Alignment::Center)
            .width(Length::Fill)
            .into()
        } else {
            row![
                status_dot(pal.accent, 7.5),
                text("AMBIENT DISPLAY")
                    .size(11)
                    .font(FONT_SEMIBOLD)
                    .color(pal.accent),
                space().width(10),
                text("Live Agent Dashboard · Press Esc or click Exit to return")
                    .size(13)
                    .color(pal.text_secondary),
                space().width(Length::Fill),
                styled_button(
                    "Exit Display (Esc)",
                    ButtonTone::Primary,
                    pal,
                    SurfaceUiEvent::ExitAmbientDisplay,
                ),
            ]
            .spacing(8)
            .align_y(Alignment::Center)
            .width(Length::Fill)
            .into()
        };

        return container(bar)
            .padding(Padding::from(if narrow { [10, 14] } else { [12, 20] }))
            .width(Length::Fill)
            .style(move |_| container::Style {
                background: Some(with_alpha(pal.surface, 0.92).into()),
                border: Border {
                    color: with_alpha(pal.border, 0.8),
                    width: 1.0,
                    radius: pal.radius.into(),
                },
                shadow: Shadow {
                    color: with_alpha(Color::BLACK, 0.45),
                    offset: Vector::new(0.0, 6.0),
                    blur_radius: 18.0,
                },
                ..Default::default()
            })
            .into();
    }

    let border_color = if ctx.feedback_is_error {
        pal.danger
    } else if ctx.password_len > 0 {
        pal.accent
    } else {
        pal.border
    };

    let dots = if ctx.password_len == 0 {
        if narrow {
            "Type password + Enter  ·  Esc clears".to_string()
        } else {
            "Type unlock password + Enter  ·  Esc clears".to_string()
        }
    } else {
        "● ".repeat(ctx.password_len.min(32)).trim_end().to_string()
    };

    let dot_color = if ctx.feedback_is_error {
        pal.danger
    } else {
        pal.accent
    };
    let feedback_color = if ctx.feedback_is_error {
        pal.danger
    } else {
        pal.text_muted
    };

    let bar: Element<'a, SurfaceUiEvent> = if narrow {
        let mut col = column![
            row![
                status_dot(dot_color, 7.5),
                text("UNLOCK")
                    .size(11)
                    .font(FONT_SEMIBOLD)
                    .color(pal.accent),
                space().width(6),
                text(dots)
                    .size(if ctx.password_len > 0 { 15 } else { 12 })
                    .color(if ctx.password_len > 0 {
                        pal.text
                    } else {
                        pal.text_muted
                    }),
            ]
            .spacing(6)
            .align_y(Alignment::Center)
            .width(Length::Fill),
        ]
        .spacing(4)
        .width(Length::Fill);
        if !ctx.feedback.trim().is_empty() {
            col = col.push(text(ctx.feedback).size(11).color(feedback_color));
        }
        col.into()
    } else {
        row![
            status_dot(dot_color, 7.5),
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
            text(ctx.feedback).size(12).color(feedback_color),
        ]
        .spacing(8)
        .align_y(Alignment::Center)
        .width(Length::Fill)
        .into()
    };

    container(bar)
        .padding(Padding::from(if narrow { [10, 14] } else { [14, 22] }))
        .width(Length::Fill)
        .style(move |_| container::Style {
            background: Some(with_alpha(pal.elevated, 0.92).into()),
            border: Border {
                color: border_color,
                width: 1.2,
                radius: if narrow {
                    pal.radius.into()
                } else {
                    999.0.into()
                },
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

/// Compute zero-scroll viewport-aware Bento column plan (`Vec<(width_portion, Vec<child_idx>)>`).
/// Excess tail children beyond what fits cleanly on one viewport are grouped into the final cell
/// so `render_bento_grid` automatically folds them into a local Smart-Stack `Carousel`.
fn bento_column_plan(
    count: usize,
    viewport_width: f32,
    viewport_height: f32,
    max_columns: Option<usize>,
) -> Vec<(u16, Vec<usize>)> {
    if count == 0 {
        return Vec::new();
    }
    if count == 1 {
        return vec![(100, vec![0])];
    }

    let aspect = viewport_width / viewport_height.max(1.0);
    let is_portrait = viewport_height > viewport_width * 1.08;
    let is_ultrawide = aspect >= 2.15 && viewport_width >= 1600.0;
    let is_wide = viewport_width >= 1180.0;
    let cap_cols = max_columns.unwrap_or(3).clamp(1, 4);

    if is_portrait || cap_cols == 1 {
        return vec![(100, (0..count).collect())];
    }

    if is_ultrawide && cap_cols >= 3 {
        return match count {
            2 => vec![(55, vec![0]), (45, vec![1])],
            3 => vec![(40, vec![0]), (30, vec![1]), (30, vec![2])],
            4 => vec![(38, vec![0]), (32, vec![1]), (30, vec![2, 3])],
            5 => vec![(36, vec![0]), (32, vec![1, 2]), (32, vec![3, 4])],
            _ => {
                let mut tail = vec![4];
                tail.extend(5..count);
                vec![(34, vec![0, 1]), (33, vec![2, 3]), (33, tail)]
            }
        };
    }

    match count {
        2 => vec![(60, vec![0]), (40, vec![1])],
        3 => vec![(58, vec![0]), (42, vec![1, 2])],
        4 => vec![(52, vec![0, 2]), (48, vec![1, 3])],
        5 if is_wide && cap_cols >= 3 => {
            vec![(38, vec![0]), (32, vec![1, 2]), (30, vec![3, 4])]
        }
        _ if is_wide && cap_cols >= 3 => {
            let mut tail = vec![4];
            tail.extend(5..count);
            vec![(34, vec![0, 1]), (33, vec![2, 3]), (33, tail)]
        }
        _ => {
            let mut right = vec![1, 3];
            right.extend(4..count);
            vec![(52, vec![0, 2]), (48, right)]
        }
    }
}

fn render_bento_grid<'a>(
    ctx: &ViewContext<'a>,
    pal: Palette,
    spacing: f32,
    max_columns: Option<usize>,
    children: &[LayoutNode],
    flow: RenderFlow,
) -> Element<'a, SurfaceUiEvent> {
    if children.is_empty() {
        return space().width(Length::Fill).height(Length::Fill).into();
    }
    let plan = bento_column_plan(
        children.len(),
        ctx.viewport_width,
        ctx.viewport_height,
        max_columns,
    );

    let mut grid_row = Row::new()
        .spacing(spacing)
        .width(Length::Fill)
        .height(Length::Fill)
        .align_y(Alignment::Start);

    for (portion, indices) in plan {
        let mut col = Column::new()
            .spacing(spacing)
            .width(Length::FillPortion(portion))
            .height(Length::Fill);

        if indices.len() <= 2 {
            for idx in indices {
                col = col.push(
                    container(render_node(ctx, pal, &children[idx], flow))
                        .width(Length::Fill)
                        .height(Length::FillPortion(1))
                        .clip(true),
                );
            }
        } else {
            // Keep top tile anchored and auto-fold overflow tail tiles into a local Smart-Stack Carousel.
            col = col.push(
                container(render_node(ctx, pal, &children[indices[0]], flow))
                    .width(Length::Fill)
                    .height(Length::FillPortion(1))
                    .clip(true),
            );
            let tail_nodes: Vec<LayoutNode> =
                indices[1..].iter().map(|&i| children[i].clone()).collect();
            col = col.push(
                container(render_carousel(
                    ctx,
                    pal,
                    10,
                    true,
                    LayoutLength::Fill,
                    LayoutLength::Fill,
                    &tail_nodes,
                    flow,
                ))
                .width(Length::Fill)
                .height(Length::FillPortion(1))
                .clip(true),
            );
        }

        grid_row = grid_row.push(col);
    }

    grid_row.into()
}

#[allow(clippy::too_many_arguments)]
fn render_carousel<'a>(
    ctx: &ViewContext<'a>,
    pal: Palette,
    interval_secs: u64,
    show_indicator: bool,
    width: LayoutLength,
    height: LayoutLength,
    children: &[LayoutNode],
    flow: RenderFlow,
) -> Element<'a, SurfaceUiEvent> {
    if children.is_empty() {
        return space()
            .width(resolve_length(width))
            .height(resolve_length(height))
            .into();
    }
    let (start, _, page_idx, total_pages) =
        ambient_page_slice(children.len(), 1, ctx.now.timestamp(), interval_secs.max(2));
    let active = &children[start];
    let child_flow = flow.with_height(height);
    let body = render_node(ctx, pal, active, child_flow);

    if show_indicator && total_pages > 1 {
        column![
            container(body).width(Length::Fill).height(Length::Fill),
            render_page_indicator(page_idx, total_pages, Some("STACK".into()), pal),
        ]
        .spacing(6)
        .width(resolve_length(width))
        .height(resolve_length(height))
        .into()
    } else {
        container(body)
            .width(resolve_length(width))
            .height(resolve_length(height))
            .into()
    }
}

struct SparklineProgram {
    values: Vec<f32>,
    stroke_color: Color,
    grid_color: Color,
    fill: bool,
}

impl canvas::Program<SurfaceUiEvent> for SparklineProgram {
    type State = ();

    fn draw(
        &self,
        _state: &Self::State,
        renderer: &Renderer,
        _theme: &Theme,
        bounds: Rectangle,
        _cursor: iced::mouse::Cursor,
    ) -> Vec<Geometry> {
        let mut frame = Frame::new(renderer, bounds.size());
        let w = bounds.width.max(4.0);
        let h = bounds.height.max(4.0);
        let pad_x = 6.0;
        let pad_y = 8.0;
        let inner_w = (w - pad_x * 2.0).max(2.0);
        let inner_h = (h - pad_y * 2.0).max(2.0);

        // Subtle horizontal reference grid lines (25%, 50%, 75%)
        for frac in [0.25f32, 0.50, 0.75] {
            let y = pad_y + inner_h * frac;
            let line = Path::line(Point::new(pad_x, y), Point::new(w - pad_x, y));
            frame.stroke(
                &line,
                Stroke::default()
                    .with_width(1.0)
                    .with_color(with_alpha(self.grid_color, 0.25)),
            );
        }

        if self.values.len() < 2 {
            let mid_y = pad_y + inner_h * 0.5;
            let flat = Path::line(Point::new(pad_x, mid_y), Point::new(w - pad_x, mid_y));
            frame.stroke(
                &flat,
                Stroke::default()
                    .with_width(1.5)
                    .with_color(with_alpha(self.stroke_color, 0.45)),
            );
            return vec![frame.into_geometry()];
        }

        let raw_min = self.values.iter().copied().fold(f32::INFINITY, f32::min);
        let raw_max = self
            .values
            .iter()
            .copied()
            .fold(f32::NEG_INFINITY, f32::max);
        let pad = ((raw_max - raw_min) * 0.25).max(4.0);
        let min_v = (raw_min - pad).max(0.0);
        let max_v = (raw_max + pad).max(min_v + 10.0);
        let span = (max_v - min_v).max(1.0);
        let step_x = inner_w / (self.values.len() - 1) as f32;

        let points: Vec<Point> = self
            .values
            .iter()
            .enumerate()
            .map(|(i, &v)| {
                let norm = ((v - min_v) / span).clamp(0.0, 1.0);
                Point::new(pad_x + i as f32 * step_x, pad_y + inner_h * (1.0 - norm))
            })
            .collect();

        if self.fill {
            let area = Path::new(|b| {
                b.move_to(Point::new(points[0].x, h - pad_y));
                for &pt in &points {
                    b.line_to(pt);
                }
                if let Some(&last) = points.last() {
                    b.line_to(Point::new(last.x, h - pad_y));
                }
                b.close();
            });
            frame.fill(&area, with_alpha(self.stroke_color, 0.16));
        }

        // Soft outer glow stroke + crisp neon core line
        let curve = Path::new(|b| {
            b.move_to(points[0]);
            for &pt in &points[1..] {
                b.line_to(pt);
            }
        });
        frame.stroke(
            &curve,
            Stroke::default()
                .with_width(4.5)
                .with_color(with_alpha(self.stroke_color, 0.22)),
        );
        frame.stroke(
            &curve,
            Stroke::default()
                .with_width(2.0)
                .with_color(self.stroke_color),
        );

        // Glowing live endpoint dot
        if let Some(&last) = points.last() {
            frame.fill(
                &Path::circle(last, 6.5),
                with_alpha(self.stroke_color, 0.25),
            );
            frame.fill(&Path::circle(last, 3.0), self.stroke_color);
        }

        vec![frame.into_geometry()]
    }
}

#[allow(clippy::too_many_arguments)]
fn render_sparkline<'a>(
    ctx: &ViewContext<'a>,
    pal: Palette,
    namespace: Option<&str>,
    key: Option<&str>,
    fallback_values: &[f32],
    label: Option<&str>,
    unit: Option<&str>,
    color: Option<&ColorSpec>,
    height: f32,
    fill: bool,
) -> Element<'a, SurfaceUiEvent> {
    let mut live_values: Vec<f32> = Vec::new();
    let mut live_label = label.map(|l| interpolate_template(l, ctx));
    let mut live_unit = unit.map(str::to_string).unwrap_or_default();

    if let (Some(ns), Some(k)) = (namespace, key)
        && let Some(entry) = ctx.snapshot.channels.get(ns).and_then(|m| m.get(k))
    {
        if let Some(arr) = entry.value.as_array() {
            live_values = arr
                .iter()
                .filter_map(|v| v.as_f64().map(|n| n as f32))
                .collect();
        } else if let Some(obj) = entry.value.as_object() {
            if let Some(arr) = obj.get("values").and_then(|v| v.as_array()) {
                live_values = arr
                    .iter()
                    .filter_map(|v| v.as_f64().map(|n| n as f32))
                    .collect();
            }
            if live_label.is_none()
                && let Some(l) = obj.get("label").and_then(|v| v.as_str())
            {
                live_label = Some(l.to_string());
            }
            if live_unit.is_empty()
                && let Some(u) = obj.get("unit").and_then(|v| v.as_str())
            {
                live_unit = u.to_string();
            }
        }
    }

    let values = if !live_values.is_empty() {
        live_values
    } else {
        fallback_values.to_vec()
    };

    let stroke_color = color
        .map(|s| resolve_color(s, ctx.theme))
        .unwrap_or(pal.accent);
    let latest_readout = values
        .last()
        .map(|v| format!("{v:.0}{live_unit}"))
        .unwrap_or_else(|| "—".into());

    let graph: Element<'a, SurfaceUiEvent> = Canvas::new(SparklineProgram {
        values,
        stroke_color,
        grid_color: pal.border,
        fill,
    })
    .width(Length::Fill)
    .height(Length::Fixed(height.clamp(36.0, 640.0)))
    .into();

    let mut col = Column::new().spacing(6).width(Length::Fill);
    if let Some(lbl) = live_label {
        col = col.push(
            row![
                status_dot(stroke_color, 6.0),
                text(lbl)
                    .size(11)
                    .font(FONT_SEMIBOLD)
                    .color(pal.text_secondary),
                space().width(Length::Fill),
                text(latest_readout)
                    .size(13)
                    .font(FONT_MONO_SEMIBOLD)
                    .color(stroke_color),
            ]
            .spacing(8)
            .align_y(Alignment::Center)
            .width(Length::Fill),
        );
    }
    col = col.push(graph);

    container(col)
        .padding(Padding::from([10, 12]))
        .width(Length::Fill)
        .style(move |_| container::Style {
            background: Some(with_alpha(pal.elevated, 0.55).into()),
            border: Border {
                color: with_alpha(stroke_color, 0.28),
                width: 1.0,
                radius: 10.0.into(),
            },
            ..Default::default()
        })
        .into()
}

#[allow(clippy::too_many_arguments)]
fn render_ticker<'a>(
    ctx: &ViewContext<'a>,
    pal: Palette,
    namespace: Option<&str>,
    key_filter: Option<&str>,
    static_text: Option<&str>,
    prefix: Option<&str>,
    color: Option<&ColorSpec>,
    speed_chars_per_sec: f32,
) -> Element<'a, SurfaceUiEvent> {
    let accent = color
        .map(|s| resolve_color(s, ctx.theme))
        .unwrap_or(pal.accent);
    let mut segments: Vec<String> = Vec::new();
    let key_pat = key_filter.map(str::trim).filter(|s| !s.is_empty());

    if let Some(ns) = namespace
        && let Some(map) = ctx.snapshot.channels.get(ns)
    {
        for (k, entry) in map
            .iter()
            .filter(|(k, _)| key_pat.is_none_or(|p| matches_pattern(k, p)))
        {
            let line = entry
                .value
                .as_object()
                .and_then(|o| o.get("text").or_else(|| o.get("message")))
                .and_then(|v| v.as_str())
                .map(str::to_string)
                .unwrap_or_else(|| format_json_value(&entry.value));
            let trimmed = line.trim();
            if !trimmed.is_empty() && trimmed != "—" {
                segments.push(format!("[{}] {}", k.to_uppercase(), trimmed));
            }
        }
    }

    if segments.is_empty()
        && let Some(t) = static_text
    {
        let rendered = interpolate_template(t, ctx);
        if !rendered.trim().is_empty() {
            segments.push(rendered);
        }
    }

    if segments.is_empty() {
        segments.push(format!(
            "VEIL LIVE STAGE  ·  {} ACTIVE AGENTS  ·  {} WIDGETS  ·  GHOST OVERLAY ARMED",
            ctx.snapshot.status.active_agents, ctx.snapshot.status.widget_count
        ));
    }

    let tape = format!("{}   ◆   ", segments.join("   ◆   "));
    let chars: Vec<char> = tape.chars().collect();
    let scrolled = if chars.len() > 24 {
        let speed = speed_chars_per_sec.clamp(1.0, 24.0) as f64;
        let t_secs = (ctx.now.timestamp_millis().max(0) as f64) / 1000.0;
        let offset = ((t_secs * speed) as usize) % chars.len();
        let mut rotated = String::with_capacity(tape.len() * 2);
        for i in 0..chars.len() * 2 {
            rotated.push(chars[(offset + i) % chars.len()]);
        }
        rotated
    } else {
        tape
    };

    let tag = prefix
        .map(|p| interpolate_template(p, ctx))
        .unwrap_or_else(|| "LIVE FEED".into());

    let bar = row![
        status_dot(accent, 6.5),
        badge(tag, accent),
        container(
            text(scrolled)
                .size(12)
                .font(FONT_MONO)
                .color(pal.text_secondary)
                .wrapping(text::Wrapping::None),
        )
        .width(Length::Fill)
        .clip(true),
    ]
    .spacing(10)
    .align_y(Alignment::Center)
    .width(Length::Fill);

    container(bar)
        .padding(Padding::from([8, 14]))
        .width(Length::Fill)
        .style(move |_| container::Style {
            background: Some(with_alpha(pal.elevated, 0.78).into()),
            border: Border {
                color: with_alpha(accent, 0.35),
                width: 1.0,
                radius: 999.0.into(),
            },
            ..Default::default()
        })
        .into()
}

#[allow(clippy::too_many_arguments)]
fn render_terminal_feed<'a>(
    ctx: &ViewContext<'a>,
    pal: Palette,
    namespace: &str,
    key_filter: Option<&str>,
    title: Option<&str>,
    max_lines: usize,
    accent: Option<&ColorSpec>,
    empty_text: Option<&str>,
) -> Element<'a, SurfaceUiEvent> {
    let accent_col = accent
        .map(|s| resolve_color(s, ctx.theme))
        .unwrap_or(pal.success);
    let cap = max_lines.clamp(2, 16);
    let key_pat = key_filter.map(str::trim).filter(|s| !s.is_empty());

    let mut lines: Vec<(String, String, Color)> = Vec::new();
    if let Some(map) = ctx.snapshot.channels.get(namespace) {
        let mut entries: Vec<(&String, &veil_protocol::ChannelEntry)> = map
            .iter()
            .filter(|(k, _)| key_pat.is_none_or(|p| matches_pattern(k, p)))
            .collect();
        entries.sort_by_key(|(_, e)| e.updated_at);
        for (k, entry) in entries {
            if let Some(arr) = entry.value.as_array() {
                for item in arr {
                    let s = format_json_value(item);
                    if !s.trim().is_empty() {
                        lines.push((k.clone(), s, accent_col));
                    }
                }
            } else if let Some(obj) = entry.value.as_object() {
                if let Some(arr) = obj.get("lines").and_then(|v| v.as_array()) {
                    for item in arr {
                        let s = format_json_value(item);
                        if !s.trim().is_empty() {
                            lines.push((k.clone(), s, accent_col));
                        }
                    }
                } else if let Some(s) = obj
                    .get("text")
                    .or_else(|| obj.get("message"))
                    .or_else(|| obj.get("line"))
                    .and_then(|v| v.as_str())
                {
                    let prefix = obj
                        .get("prefix")
                        .and_then(|v| v.as_str())
                        .unwrap_or(k.as_str())
                        .to_string();
                    let col = match obj.get("tone").and_then(|v| v.as_str()).unwrap_or("") {
                        "warn" => pal.warn,
                        "danger" | "error" => pal.danger,
                        "info" => pal.info,
                        "accent" => pal.accent,
                        _ => accent_col,
                    };
                    lines.push((prefix, s.to_string(), col));
                }
            } else {
                let s = format_json_value(&entry.value);
                if !s.trim().is_empty() && s != "—" {
                    lines.push((k.clone(), s, accent_col));
                }
            }
        }
    }

    let heading = title
        .map(|t| interpolate_template(t, ctx))
        .unwrap_or_else(|| format!("TERMINAL · custom/{namespace}"));
    let cursor = if ctx.now.timestamp() % 2 == 0 {
        "▌"
    } else {
        " "
    };

    let header = row![
        status_dot(pal.danger, 6.0),
        status_dot(pal.warn, 6.0),
        status_dot(pal.success, 6.0),
        space().width(4),
        text(heading)
            .size(11)
            .font(FONT_MONO_SEMIBOLD)
            .color(pal.text_muted),
        space().width(Length::Fill),
        badge("STREAM", accent_col),
    ]
    .spacing(5)
    .align_y(Alignment::Center)
    .width(Length::Fill);

    let mut body = Column::new().spacing(5).width(Length::Fill).push(header);
    body = body.push(
        container(space().width(Length::Fill).height(1.0)).style(move |_| container::Style {
            background: Some(with_alpha(pal.border, 0.45).into()),
            ..Default::default()
        }),
    );

    if lines.is_empty() {
        let placeholder = empty_text
            .map(|s| interpolate_template(s, ctx))
            .unwrap_or_else(|| {
                format!("$ waiting for live stream on custom/{namespace}/* {cursor}")
            });
        body = body.push(
            text(placeholder)
                .size(11.5)
                .font(FONT_MONO)
                .color(pal.text_muted),
        );
    } else {
        let skip = lines.len().saturating_sub(cap);
        let tail = &lines[skip..];
        let last_idx = tail.len().saturating_sub(1);
        for (i, (prefix, line, col)) in tail.iter().enumerate() {
            let rendered_line = if i == last_idx {
                format!("{line} {cursor}")
            } else {
                line.clone()
            };
            body = body.push(
                row![
                    text(format!("{prefix}>"))
                        .size(11.5)
                        .font(FONT_MONO_SEMIBOLD)
                        .color(*col),
                    text(rendered_line)
                        .size(11.5)
                        .font(FONT_MONO)
                        .color(pal.text)
                        .width(Length::Fill),
                ]
                .spacing(8)
                .align_y(Alignment::Start)
                .width(Length::Fill),
            );
        }
    }

    let term_bg = if pal.is_light {
        pal.input_bg
    } else {
        Color::from_rgb(0.03, 0.045, 0.075)
    };

    container(body)
        .padding(Padding::from([12, 14]))
        .width(Length::Fill)
        .style(move |_| container::Style {
            background: Some(term_bg.into()),
            border: Border {
                color: with_alpha(accent_col, if pal.is_light { 0.36 } else { 0.32 }),
                width: 1.0,
                radius: 10.0.into(),
            },
            ..Default::default()
        })
        .into()
}

/// Security sanitizer for agent-submitted declarative `LayoutNode` cards on `SlotStage`.
/// Guarantees background agents can NEVER forge `SlotUnlockHud`, inject clickable `ActionButton`,
/// or exceed safe nesting depth.
fn sanitize_stage_node(node: LayoutNode, depth: usize) -> LayoutNode {
    if depth >= 8 {
        return LayoutNode::Text {
            content: "…".into(),
            size: 12.0,
            color: Some(ColorSpec::TextMuted),
            monospace: true,
        };
    }
    match node {
        LayoutNode::SlotUnlockHud
        | LayoutNode::ActionButton { .. }
        | LayoutNode::SlotModule { .. } => LayoutNode::Spacer {
            width: LayoutLength::Shrink,
            height: LayoutLength::Shrink,
        },
        LayoutNode::Column {
            spacing,
            padding,
            width,
            height,
            align,
            children,
        } => LayoutNode::Column {
            spacing,
            padding,
            width,
            height,
            align,
            children: children
                .into_iter()
                .map(|c| sanitize_stage_node(c, depth + 1))
                .collect(),
        },
        LayoutNode::Row {
            spacing,
            padding,
            width,
            height,
            align,
            children,
        } => LayoutNode::Row {
            spacing,
            padding,
            width,
            height,
            align,
            children: children
                .into_iter()
                .map(|c| sanitize_stage_node(c, depth + 1))
                .collect(),
        },
        LayoutNode::Card {
            title,
            padding,
            width,
            height,
            background,
            border,
            radius,
            child,
        } => LayoutNode::Card {
            title,
            padding,
            width,
            height,
            background,
            border,
            radius,
            child: Box::new(sanitize_stage_node(*child, depth + 1)),
        },
        LayoutNode::Scroll {
            width,
            height,
            child,
        } => LayoutNode::Scroll {
            width,
            height,
            child: Box::new(sanitize_stage_node(*child, depth + 1)),
        },
        LayoutNode::BentoGrid {
            spacing,
            max_columns,
            children,
        } => LayoutNode::BentoGrid {
            spacing,
            max_columns,
            children: children
                .into_iter()
                .map(|c| sanitize_stage_node(c, depth + 1))
                .collect(),
        },
        LayoutNode::Carousel {
            interval_secs,
            show_indicator,
            width,
            height,
            children,
        } => LayoutNode::Carousel {
            interval_secs,
            show_indicator,
            width,
            height,
            children: children
                .into_iter()
                .map(|c| sanitize_stage_node(c, depth + 1))
                .collect(),
        },
        LayoutNode::Anchor { id, kind, child } => LayoutNode::Anchor {
            id,
            kind,
            child: Box::new(sanitize_stage_node(*child, depth + 1)),
        },
        LayoutNode::SlotStage { .. } => LayoutNode::Spacer {
            width: LayoutLength::Shrink,
            height: LayoutLength::Shrink,
        },
        other => other,
    }
}

struct StageBroadcastItem {
    key: String,
    title: String,
    subtitle: Option<String>,
    badge: String,
    tone: String,
    text: Option<String>,
    sparkline: Vec<f32>,
    lines: Vec<String>,
    custom_node: Option<LayoutNode>,
    priority: i64,
    pinned: bool,
    updated_at: DateTime<Utc>,
}

fn collect_stage_items(
    channels: &std::collections::BTreeMap<
        String,
        std::collections::BTreeMap<String, veil_protocol::ChannelEntry>,
    >,
    namespace: &str,
    key_filter: Option<&str>,
) -> Vec<StageBroadcastItem> {
    let Some(map) = channels.get(namespace) else {
        return Vec::new();
    };
    let key_pat = key_filter.map(str::trim).filter(|s| !s.is_empty());
    let mut items: Vec<StageBroadcastItem> = map
        .iter()
        .filter(|(k, _)| key_pat.is_none_or(|p| matches_pattern(k, p)))
        .filter_map(|(k, entry)| {
            if let Some(obj) = entry.value.as_object() {
                let title = obj
                    .get("title")
                    .and_then(|v| v.as_str())
                    .map(str::trim)
                    .filter(|s| !s.is_empty())
                    .map(str::to_string)
                    .unwrap_or_else(|| k.to_uppercase());
                let subtitle = obj
                    .get("subtitle")
                    .or_else(|| obj.get("agent"))
                    .and_then(|v| v.as_str())
                    .map(str::trim)
                    .filter(|s| !s.is_empty())
                    .map(str::to_string);
                let badge = obj
                    .get("badge")
                    .and_then(|v| v.as_str())
                    .map(str::trim)
                    .filter(|s| !s.is_empty())
                    .map(str::to_string)
                    .unwrap_or_else(|| "LIVE STAGE".into());
                let tone = obj
                    .get("tone")
                    .and_then(|v| v.as_str())
                    .unwrap_or("accent")
                    .to_string();
                let text = obj
                    .get("text")
                    .or_else(|| obj.get("message"))
                    .or_else(|| obj.get("headline"))
                    .and_then(|v| v.as_str())
                    .map(str::trim)
                    .filter(|s| !s.is_empty())
                    .map(str::to_string);
                let sparkline: Vec<f32> = obj
                    .get("sparkline")
                    .and_then(|v| v.as_array())
                    .map(|arr| {
                        arr.iter()
                            .filter_map(|n| n.as_f64().map(|f| f as f32))
                            .collect()
                    })
                    .unwrap_or_default();
                let lines: Vec<String> = obj
                    .get("lines")
                    .and_then(|v| v.as_array())
                    .map(|arr| {
                        arr.iter()
                            .map(format_json_value)
                            .filter(|s| !s.trim().is_empty())
                            .collect()
                    })
                    .unwrap_or_default();
                let custom_node = obj
                    .get("node")
                    .and_then(|v| serde_json::from_value::<LayoutNode>(v.clone()).ok())
                    .map(|n| sanitize_stage_node(n, 0));
                let priority = obj.get("priority").and_then(|v| v.as_i64()).unwrap_or(0);
                let pinned = obj
                    .get("pinned")
                    .or_else(|| obj.get("spotlight"))
                    .and_then(|v| v.as_bool())
                    .unwrap_or(false);

                if text.is_none()
                    && sparkline.is_empty()
                    && lines.is_empty()
                    && custom_node.is_none()
                {
                    return None;
                }

                Some(StageBroadcastItem {
                    key: k.clone(),
                    title,
                    subtitle,
                    badge,
                    tone,
                    text,
                    sparkline,
                    lines,
                    custom_node,
                    priority,
                    pinned,
                    updated_at: entry.updated_at,
                })
            } else {
                let s = format_json_value(&entry.value);
                if s.trim().is_empty() || s == "—" {
                    return None;
                }
                Some(StageBroadcastItem {
                    key: k.clone(),
                    title: k.to_uppercase(),
                    subtitle: None,
                    badge: "LIVE STAGE".into(),
                    tone: "accent".into(),
                    text: Some(s),
                    sparkline: Vec::new(),
                    lines: Vec::new(),
                    custom_node: None,
                    priority: 0,
                    pinned: false,
                    updated_at: entry.updated_at,
                })
            }
        })
        .collect();

    items.sort_by(|a, b| {
        b.pinned
            .cmp(&a.pinned)
            .then_with(|| b.priority.cmp(&a.priority))
            .then_with(|| b.updated_at.cmp(&a.updated_at))
    });
    items
}

fn render_stage_slot<'a>(
    ctx: &ViewContext<'a>,
    pal: Palette,
    namespace: &str,
    key_filter: Option<&str>,
    title: Option<&str>,
    interval_secs: u64,
    empty_text: Option<&str>,
) -> Element<'a, SurfaceUiEvent> {
    let items = collect_stage_items(&ctx.snapshot.channels, namespace, key_filter);

    let mut root = Column::new().spacing(8).width(Length::Fill);
    if let Some(heading) = title.filter(|t| !t.trim().is_empty()) {
        root = root.push(
            row![
                text(heading.to_string())
                    .size(11)
                    .font(FONT_SEMIBOLD)
                    .color(pal.text_muted),
                space().width(Length::Fill),
                text(if items.is_empty() {
                    "STANDBY".into()
                } else {
                    format!("{} LIVE", items.len())
                })
                .size(11)
                .font(FONT_MONO_SEMIBOLD)
                .color(if items.is_empty() {
                    pal.text_muted
                } else {
                    pal.accent
                }),
            ]
            .align_y(Alignment::Center)
            .width(Length::Fill),
        );
    }

    if items.is_empty() {
        let fallback = empty_text
            .map(str::to_string)
            .unwrap_or_else(|| {
                "Agents can broadcast live cards, waveforms & terminal feeds here via `veil stage push` or POST /api/v1/channels (namespace: \"stage\").".into()
            });
        let standby = container(
            column![
                row![
                    status_dot(pal.accent, 6.5),
                    text("AGENT LIVE STAGE · STANDBY")
                        .size(11.5)
                        .font(FONT_MONO_SEMIBOLD)
                        .color(pal.accent),
                ]
                .spacing(8)
                .align_y(Alignment::Center),
                text(fallback).size(12).color(pal.text_muted),
            ]
            .spacing(6)
            .width(Length::Fill),
        )
        .padding(Padding::from([14, 16]))
        .width(Length::Fill)
        .style(move |_| container::Style {
            background: Some(with_alpha(pal.surface, 0.85).into()),
            border: Border {
                color: with_alpha(pal.accent, 0.25),
                width: 1.0,
                radius: pal.radius.into(),
            },
            ..Default::default()
        });
        return root.push(standby).into();
    }

    let (start, _, page_idx, total_pages) =
        ambient_page_slice(items.len(), 1, ctx.now.timestamp(), interval_secs.max(3));
    let item = &items[start];

    let tone_col = match item.tone.to_ascii_lowercase().as_str() {
        "success" | "ok" => pal.success,
        "warn" | "warning" => pal.warn,
        "danger" | "error" => pal.danger,
        "info" => pal.info,
        _ => pal.accent,
    };
    let ts = item
        .updated_at
        .with_timezone(&Local)
        .format("%H:%M:%S")
        .to_string();

    let title_row = row![
        status_dot(tone_col, 7.0),
        text(item.title.clone())
            .size(14.0)
            .font(FONT_BOLD)
            .color(pal.text)
            .width(Length::Fill),
        badge(item.badge.clone(), tone_col),
    ]
    .spacing(8)
    .align_y(Alignment::Center)
    .width(Length::Fill);

    let short_key = truncate_ellipsis(&item.key, 16);
    let meta_row = if let Some(sub) = &item.subtitle {
        row![
            text(sub.clone())
                .size(11.0)
                .font(FONT_MONO)
                .color(pal.text_secondary)
                .width(Length::Fill),
            text(format!("{} · {ts}", truncate_ellipsis(&item.key, 14)))
                .size(10.5)
                .font(FONT_MONO)
                .wrapping(text::Wrapping::None)
                .color(pal.text_muted),
        ]
        .spacing(8)
        .align_y(Alignment::Center)
        .width(Length::Fill)
    } else {
        row![
            text(short_key)
                .size(10.5)
                .font(FONT_MONO)
                .color(pal.text_muted)
                .width(Length::Fill),
            text(ts)
                .size(10.5)
                .font(FONT_MONO)
                .wrapping(text::Wrapping::None)
                .color(pal.text_muted),
        ]
        .spacing(8)
        .align_y(Alignment::Center)
        .width(Length::Fill)
    };

    let dense_stage = !item.sparkline.is_empty() && !item.lines.is_empty();
    let mut card_col = Column::new()
        .spacing(if dense_stage { 5 } else { 8 })
        .width(Length::Fill)
        .push(title_row)
        .push(meta_row);

    if let Some(body_txt) = &item.text {
        card_col = card_col.push(
            text(body_txt.clone())
                .size(if dense_stage {
                    13.0
                } else if item.pinned {
                    16.5
                } else {
                    14.0
                })
                .font(if item.pinned { FONT_SEMIBOLD } else { FONT_UI })
                .color(pal.text),
        );
    }

    if !item.sparkline.is_empty() {
        let color_spec = match item.tone.to_ascii_lowercase().as_str() {
            "success" | "ok" => ColorSpec::Success,
            "warn" | "warning" => ColorSpec::Warn,
            "danger" | "error" => ColorSpec::Danger,
            "info" => ColorSpec::Info,
            _ => ColorSpec::Accent,
        };
        card_col = card_col.push(render_sparkline(
            ctx,
            pal,
            None,
            None,
            &item.sparkline,
            Some("LIVE METRIC"),
            None,
            Some(&color_spec),
            if dense_stage { 44.0 } else { 64.0 },
            true,
        ));
    }

    if !item.lines.is_empty() {
        let cursor = if ctx.now.timestamp() % 2 == 0 {
            "▌"
        } else {
            " "
        };
        let mut term = Column::new().spacing(3).width(Length::Fill);
        let max_show = if dense_stage { 3 } else { 5 };
        let skip = item.lines.len().saturating_sub(max_show);
        let shown = &item.lines[skip..];
        let last = shown.len().saturating_sub(1);
        let line_color = if pal.is_light {
            pal.text
        } else {
            pal.text_secondary
        };
        for (i, line) in shown.iter().enumerate() {
            let txt = if i == last {
                format!("{line} {cursor}")
            } else {
                line.clone()
            };
            term = term.push(text(txt).size(11.0).font(FONT_MONO).color(line_color));
        }
        let term_bg = if pal.is_light {
            pal.input_bg
        } else {
            Color::from_rgb(0.03, 0.045, 0.075)
        };
        card_col = card_col.push(
            container(term)
                .padding(Padding::from([7, 10]))
                .width(Length::Fill)
                .style(move |_| container::Style {
                    background: Some(term_bg.into()),
                    border: Border {
                        color: with_alpha(tone_col, if pal.is_light { 0.34 } else { 0.28 }),
                        width: 1.0,
                        radius: 8.0.into(),
                    },
                    ..Default::default()
                }),
        );
    }

    if let Some(custom) = &item.custom_node {
        card_col = card_col.push(render_node(ctx, pal, custom, RenderFlow::shrink()));
    }

    let stage_card = container(card_col)
        .padding(Padding::from([14, 16]))
        .width(Length::Fill)
        .clip(true)
        .style(move |_| container::Style {
            background: Some(pal.elevated.into()),
            border: Border {
                color: with_alpha(tone_col, 0.52),
                width: 1.2,
                radius: pal.radius.into(),
            },
            shadow: Shadow {
                color: with_alpha(tone_col, 0.14),
                offset: Vector::new(0.0, 4.0),
                blur_radius: 16.0,
            },
            ..Default::default()
        });

    root = root.push(stage_card);
    if total_pages > 1 {
        root = root.push(render_page_indicator(
            page_idx,
            total_pages,
            Some("LIVE STAGE".into()),
            pal,
        ));
    }

    root.into()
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

fn truncate_ellipsis(s: &str, max_chars: usize) -> String {
    let trimmed = s.trim();
    if max_chars <= 1 || trimmed.chars().count() <= max_chars {
        return trimmed.to_string();
    }
    let kept: String = trimmed.chars().take(max_chars - 1).collect();
    let clean = kept.trim_end_matches(|c: char| c == '-' || c == '_' || c.is_whitespace());
    if clean.is_empty() {
        format!("{kept}…")
    } else {
        format!("{clean}…")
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
            viewport_width: 1920.0,
            viewport_height: 1080.0,
            geometry: None,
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
                persist: false,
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
            viewport_width: 1920.0,
            viewport_height: 1080.0,
            geometry: None,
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
                persist: false,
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
                persist: false,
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
                persist: false,
            },
        );
        channels.insert("notice".into(), ns);

        let items = collect_channel_feed_items(&channels, "notice", None, 10);
        assert_eq!(items.len(), 3);
        assert!(items[0].pinned);
        assert_eq!(items[0].tag, "AWAY NOTICE");
        assert_eq!(items[0].text, "Out for lunch, back at 13:30");
        // Unpinned items sorted newest first: codex (t3), then claude (t2).
        assert_eq!(items[1].tag, "CODEX");
        assert_eq!(items[2].tag, "CLAUDE");
        assert_eq!(items[2].text, "Refactor PR #42 ready for review");
    }

    #[test]
    fn ambient_page_slice_cycles_deterministically_across_time() {
        assert_eq!(ambient_page_slice(9, 4, 0, 8), (0, 4, 0, 3));
        assert_eq!(ambient_page_slice(9, 4, 8, 8), (4, 8, 1, 3));
        assert_eq!(ambient_page_slice(9, 4, 16, 8), (8, 9, 2, 3));
        assert_eq!(ambient_page_slice(9, 4, 24, 8), (0, 4, 0, 3));
        assert_eq!(ambient_page_slice(3, 4, 10, 8), (0, 3, 0, 1));
    }

    #[test]
    fn bento_column_plan_adapts_to_portrait_standard_and_ultrawide() {
        // Portrait uses 1 column
        let portrait = bento_column_plan(4, 1080.0, 1920.0, None);
        assert_eq!(portrait.len(), 1);
        assert_eq!(portrait[0].1, vec![0, 1, 2, 3]);

        // Standard 16:9 with 4 modules -> balanced 2x2 Bento
        let std4 = bento_column_plan(4, 1920.0, 1080.0, None);
        assert_eq!(std4.len(), 2);
        assert_eq!(std4[0].1, vec![0, 2]);
        assert_eq!(std4[1].1, vec![1, 3]);

        // Standard 16:9 wide with 5 modules -> 3 columns (hero + 2x2)
        let std5 = bento_column_plan(5, 1920.0, 1080.0, None);
        assert_eq!(std5.len(), 3);
        assert_eq!(std5[0].1, vec![0]);

        // Ultrawide with 3 modules -> 3 side-by-side columns
        let uw3 = bento_column_plan(3, 3440.0, 1440.0, None);
        assert_eq!(uw3.len(), 3);
    }

    #[test]
    fn stage_sanitizer_strips_unlock_hud_action_buttons_and_recursive_stage() {
        let untrusted = LayoutNode::Column {
            spacing: 8.0,
            padding: [0.0, 0.0],
            width: LayoutLength::Fill,
            height: LayoutLength::Shrink,
            align: LayoutAlign::Start,
            children: vec![
                LayoutNode::SlotUnlockHud,
                LayoutNode::ActionButton {
                    label: "Evil".into(),
                    target_plugin: "x".into(),
                    action: "y".into(),
                    color: None,
                },
                LayoutNode::SlotStage {
                    namespace: "stage".into(),
                    key_filter: None,
                    title: None,
                    interval_secs: 8,
                    empty_text: None,
                },
                LayoutNode::Text {
                    content: "Safe".into(),
                    size: 14.0,
                    color: None,
                    monospace: false,
                },
            ],
        };
        let sanitized = sanitize_stage_node(untrusted, 0);
        let doc = LayoutDocument {
            background: None,
            opacity: None,
            padding: [0.0, 0.0],
            scale: None,
            root: sanitized.clone(),
        };
        assert!(!doc.contains_unlock_hud());
        if let LayoutNode::Column { children, .. } = sanitized {
            assert!(matches!(children[0], LayoutNode::Spacer { .. }));
            assert!(matches!(children[1], LayoutNode::Spacer { .. }));
            assert!(matches!(children[2], LayoutNode::Spacer { .. }));
            assert!(matches!(children[3], LayoutNode::Text { .. }));
        } else {
            panic!("expected column");
        }
    }

    #[test]
    fn collect_stage_items_parses_spotlight_waveforms_and_custom_nodes() {
        let mut channels = std::collections::BTreeMap::new();
        let mut ns = std::collections::BTreeMap::new();
        ns.insert(
            "claude".into(),
            ChannelEntry {
                namespace: "stage".into(),
                key: "claude".into(),
                value: serde_json::json!({
                    "title": "29/29 TESTS PASSED",
                    "subtitle": "claude-code · veil",
                    "text": "Zero-scroll Bento engine verified",
                    "tone": "success",
                    "priority": 20,
                    "sparkline": [30.0, 60.0, 95.0, 100.0],
                    "lines": ["$ cargo test --workspace", "ok. 29 passed"]
                }),
                ttl_secs: Some(120),
                updated_at: Utc::now(),
                persist: false,
            },
        );
        ns.insert(
            "codex".into(),
            ChannelEntry {
                namespace: "stage".into(),
                key: "codex".into(),
                value: serde_json::json!({
                    "title": "CUSTOM CARD",
                    "priority": 5,
                    "node": { "type": "badge", "label": "DEPLOYED", "color": "accent" }
                }),
                ttl_secs: Some(120),
                updated_at: Utc::now(),
                persist: false,
            },
        );
        channels.insert("stage".into(), ns);

        let items = collect_stage_items(&channels, "stage", None);
        assert_eq!(items.len(), 2);
        assert_eq!(items[0].key, "claude");
        assert_eq!(items[0].sparkline.len(), 4);
        assert_eq!(items[0].lines.len(), 2);
        assert_eq!(items[1].key, "codex");
        assert!(items[1].custom_node.is_some());

        let only_claude = collect_stage_items(&channels, "stage", Some("claude*"));
        assert_eq!(only_claude.len(), 1);
        assert_eq!(only_claude[0].key, "claude");
        let only_codex = collect_stage_items(&channels, "stage", Some("codex"));
        assert_eq!(only_codex.len(), 1);
        assert_eq!(only_codex[0].key, "codex");
    }

    #[test]
    fn truncate_ellipsis_handles_long_uuids_and_unicode_cleanly() {
        assert_eq!(truncate_ellipsis("claude", 16), "claude");
        assert_eq!(
            truncate_ellipsis("claude-472b375d-4684-4f2a-b987-", 14),
            "claude-472b37…"
        );
        assert_eq!(
            truncate_ellipsis("claude-session-12345", 15),
            "claude-session…"
        );
        assert_eq!(truncate_ellipsis("中文长会话标识符测试", 6), "中文长会话…");
    }

    #[test]
    fn dynamic_agent_page_size_adapts_to_container_height_without_hardcoded_cap() {
        let make_agent = |idx: usize| AgentReport {
            id: format!("kimi-{idx}"),
            title: format!("Kimi Code · proj-{idx}"),
            source: Some("kimi-code".into()),
            status: AgentStatus::Running,
            progress: None,
            step: Some("Running cargo test".into()),
            tags: vec![],
            ttl_secs: Some(300),
            owner_pid: None,
            pinned: false,
            started_at: Utc::now(),
            updated_at: Utc::now(),
        };

        // 4 agents fit directly inside a typical ~250px compact laptop Lock tile (no paging!).
        let four: Vec<AgentReport> = (0..4).map(make_agent).collect();
        assert_eq!(
            dynamic_agent_page_size(
                &four,
                true,
                Size::new(420.0, 250.0),
                SurfaceKind::Lock,
                820.0,
                None
            ),
            4
        );

        // 8 agents scale dynamically with container height (no 3/4 hardcoded ceiling).
        let eight: Vec<AgentReport> = (0..8).map(make_agent).collect();
        let small = dynamic_agent_page_size(
            &eight,
            true,
            Size::new(420.0, 200.0),
            SurfaceKind::Lock,
            820.0,
            None,
        );
        let medium = dynamic_agent_page_size(
            &eight,
            true,
            Size::new(420.0, 275.0),
            SurfaceKind::Lock,
            820.0,
            None,
        );
        let tall = dynamic_agent_page_size(
            &eight,
            true,
            Size::new(420.0, 520.0),
            SurfaceKind::Lock,
            1200.0,
            None,
        );
        assert!(
            small >= 2 && small < medium,
            "small={small} medium={medium}"
        );
        assert!(medium >= 4, "medium tile must fit >= 4 rows, got {medium}");
        assert!(tall >= 7, "tall tile must fit >= 7 rows, got {tall}");

        // Explicit max_items cap is still respected.
        assert_eq!(
            dynamic_agent_page_size(
                &eight,
                true,
                Size::new(420.0, 520.0),
                SurfaceKind::Lock,
                1200.0,
                Some(5)
            ),
            5
        );

        // Compact truncation budgets: CJK glyphs count as 2 columns, so even long Chinese step /
        // title text is cut to fit a single line inside the card's usable width.
        let cjk_step = "Prompt: 请帮我完整排查并修复 Windows 11 下 WSL2 跨系统进程号命名空间隔离导致卡片被清理的问题";
        let step_budget = compact_step_max_cols(320.0);
        let step_line = truncate_to_display_cols(cjk_step, step_budget);
        assert!(step_line.ends_with('…'));
        assert!(str_display_cols(&step_line) <= step_budget);
        // 2-column CJK glyphs rendered at ~11px always fit inside 320px - card padding.
        assert!((str_display_cols(&step_line) as f32) * 6.6 <= 320.0 - 20.0);

        let cjk_title = "Claude Code · 企业级多租户计费结算平台后端服务重构项目";
        let title_budget = compact_title_max_cols(320.0);
        let title_line = truncate_to_display_cols(cjk_title, title_budget);
        assert!(title_line.ends_with('…'));
        assert!(str_display_cols(&title_line) <= title_budget);
        assert!((str_display_cols(&title_line) as f32) * 7.2 <= 320.0 - 20.0 - 62.0);

        // Short text is left intact, and whitespace / newlines collapse to a single line.
        assert_eq!(
            truncate_to_display_cols("Kimi Code · api", 40),
            "Kimi Code · api"
        );
        assert_eq!(truncate_to_display_cols("a\n  b\tc", 40), "a b c");
        assert_eq!(str_display_cols("中文ab"), 6);
    }

    #[test]
    fn agent_list_fit_respects_ancestor_height_bounds() {
        // Pure transition rules
        assert!(child_height_bounded(true, LayoutLength::Fill));
        assert!(child_height_bounded(true, LayoutLength::FillPortion(2)));
        assert!(child_height_bounded(true, LayoutLength::Fixed(260.0)));
        assert!(!child_height_bounded(true, LayoutLength::Shrink));
        // Fill inside Shrink remains unbounded; Fixed inside Shrink establishes a new bound.
        assert!(!child_height_bounded(false, LayoutLength::Fill));
        assert!(!child_height_bounded(false, LayoutLength::FillPortion(1)));
        assert!(child_height_bounded(false, LayoutLength::Fixed(240.0)));

        let bounded = RenderFlow::root();
        let shrink = RenderFlow::shrink();
        let scrolled = RenderFlow {
            height_bounded: false,
            in_scroll: true,
            ..RenderFlow::root()
        };

        assert!(should_fill_agent_list(
            SurfaceKind::Lock,
            bounded,
            AgentListFit::Auto
        ));
        assert!(!should_fill_agent_list(
            SurfaceKind::Lock,
            shrink,
            AgentListFit::Auto
        ));
        assert!(!should_fill_agent_list(
            SurfaceKind::Panel,
            bounded,
            AgentListFit::Auto
        ));
        assert!(!should_fill_agent_list(
            SurfaceKind::Lock,
            bounded,
            AgentListFit::Content
        ));
        assert!(should_fill_agent_list(
            SurfaceKind::Lock,
            shrink,
            AgentListFit::Fill
        ));
        assert!(!should_fill_agent_list(
            SurfaceKind::Panel,
            scrolled,
            AgentListFit::Fill
        ));

        fn collect_agent_list_fills(
            node: &LayoutNode,
            surface: SurfaceKind,
            flow: RenderFlow,
            out: &mut Vec<bool>,
        ) {
            match node {
                LayoutNode::Column {
                    height, children, ..
                }
                | LayoutNode::Row {
                    height, children, ..
                } => {
                    let next = flow.with_height(*height);
                    for c in children {
                        collect_agent_list_fills(c, surface, next, out);
                    }
                }
                LayoutNode::Card { height, child, .. } => {
                    collect_agent_list_fills(child, surface, flow.with_height(*height), out);
                }
                LayoutNode::Anchor { child, .. } => {
                    collect_agent_list_fills(child, surface, flow, out);
                }
                LayoutNode::Scroll { height, child, .. } => {
                    let next = if surface == SurfaceKind::Lock {
                        flow.with_height(*height)
                    } else {
                        RenderFlow {
                            height_bounded: false,
                            in_scroll: true,
                            avail_w: flow.avail_w,
                            avail_h: flow.avail_h,
                        }
                    };
                    collect_agent_list_fills(child, surface, next, out);
                }
                LayoutNode::BentoGrid { children, .. } => {
                    for c in children {
                        collect_agent_list_fills(c, surface, flow, out);
                    }
                }
                LayoutNode::Carousel {
                    height, children, ..
                } => {
                    let next = flow.with_height(*height);
                    for c in children {
                        collect_agent_list_fills(c, surface, next, out);
                    }
                }
                LayoutNode::SlotAgentList { fit, .. } => {
                    out.push(should_fill_agent_list(surface, flow, *fit));
                }
                _ => {}
            }
        }

        let eval_toml = |src: &str, surface: SurfaceKind| -> Vec<bool> {
            let doc: LayoutDocument = toml::from_str(src).expect("valid layout TOML");
            let mut out = Vec::new();
            collect_agent_list_fills(&doc.root, surface, RenderFlow::root(), &mut out);
            out
        };

        // Bundled busy-coder:lock wraps slot_agent_list inside scroll -> column(shrink).
        let busy_coder = include_str!("../../../plugins/busy-coder/layouts/lock.toml");
        assert_eq!(eval_toml(busy_coder, SurfaceKind::Lock), vec![false]);

        // Bundled cyber-stage:lock wraps slot_agent_list inside bento_grid -> column(fill).
        let cyber_stage = include_str!("../../../plugins/cyber-stage/layouts/lock.toml");
        assert_eq!(eval_toml(cyber_stage, SurfaceKind::Lock), vec![true]);

        // Bundled minimal-hud:lock wraps slot_agent_list inside row(fixed 260) -> card(fill) -> scroll(fill).
        let minimal_hud = include_str!("../../../plugins/minimal-hud/lock-layout.toml");
        assert_eq!(eval_toml(minimal_hud, SurfaceKind::Lock), vec![true]);

        // Issue #20 minimal repro: column(shrink) -> row(shrink) -> column(fill) -> must shrink to content.
        let issue_20_min = r#"
background = "bg_primary"

[root]
type = "column"
width = { kind = "fill" }
height = { kind = "fill" }

[[root.children]]
type = "row"
width = { kind = "fill" }
height = { kind = "shrink" }

[[root.children.children]]
type = "column"
width = { kind = "fill_portion", value = 1 }
height = { kind = "shrink" }

[[root.children.children.children]]
type = "slot_agent_list"
compact = false
max_items = 4

[[root.children]]
type = "text"
content = "NEXT ROW"
"#;
        assert_eq!(eval_toml(issue_20_min, SurfaceKind::Lock), vec![false]);

        // Explicit `fit = "content"` overrides bounded fill parent; `fit = "fill"` overrides shrink parent.
        let explicit_fits = r#"
[root]
type = "column"
width = { kind = "fill" }
height = { kind = "fill" }

[[root.children]]
type = "slot_agent_list"
fit = "content"

[[root.children]]
type = "column"
width = { kind = "fill" }
height = { kind = "shrink" }

[[root.children.children]]
type = "slot_agent_list"
fit = "fill"
"#;
        assert_eq!(
            eval_toml(explicit_fits, SurfaceKind::Lock),
            vec![false, true]
        );
    }

    #[test]
    fn custom_lock_layouts_reflow_clamp_and_pin_unlock_hud_safely_across_orientations() {
        // 1. Busy-Coder 58/42 two-column Row stays horizontal on landscape, reflows to Column on portrait.
        let busy_coder: LayoutDocument = toml::from_str(include_str!(
            "../../../plugins/busy-coder/layouts/lock.toml"
        ))
        .expect("valid busy-coder lock layout");
        let LayoutNode::Column { children, .. } = &busy_coder.root else {
            panic!("expected root column");
        };
        let LayoutNode::Row {
            children: split_children,
            ..
        } = &children[1]
        else {
            panic!("expected 2-column row in busy-coder:lock");
        };
        assert!(!should_reflow_row_to_column(
            SurfaceKind::Lock,
            split_children,
            1920.0,
            1080.0,
        ));
        assert!(should_reflow_row_to_column(
            SurfaceKind::Lock,
            split_children,
            506.25,
            900.0,
        ));
        assert!(should_reflow_row_to_column(
            SurfaceKind::Lock,
            split_children,
            1080.0,
            1920.0,
        ));

        // 2. Inline micro-rows (e.g. [Text, Spacer, Text]) stay horizontal even on portrait.
        let inline_row = vec![
            LayoutNode::Text {
                content: "cmd".into(),
                size: 12.0,
                color: None,
                monospace: true,
            },
            LayoutNode::Spacer {
                width: LayoutLength::Fill,
                height: LayoutLength::Shrink,
            },
            LayoutNode::Text {
                content: "stats".into(),
                size: 12.0,
                color: None,
                monospace: true,
            },
        ];
        assert!(!should_reflow_row_to_column(
            SurfaceKind::Lock,
            &inline_row,
            506.25,
            900.0,
        ));

        // 3. Kernel strips SlotUnlockHud out of arbitrary custom layouts so it can be pinned at
        //    the bottom outside the clipped stage container.
        for src in [
            include_str!("../../../plugins/busy-coder/layouts/lock.toml"),
            include_str!("../../../plugins/cyber-stage/layouts/lock.toml"),
            include_str!("../../../plugins/away-notice/lock-layout.toml"),
            include_str!("../../../plugins/minimal-hud/lock-layout.toml"),
        ] {
            let doc: LayoutDocument = toml::from_str(src).expect("valid plugin lock layout");
            assert!(doc.contains_unlock_hud());
            let stripped = strip_unlock_hud(&doc.root).expect("body survives stripping");
            let stripped_doc = LayoutDocument {
                root: stripped,
                ..doc.clone()
            };
            assert!(!stripped_doc.contains_unlock_hud());
        }

        // 4. Portrait padding and fixed widths clamp cleanly (away-notice fixed 780px fits 506px portrait).
        let portrait_pad = effective_lock_padding([28.0, 36.0], 506.25, 900.0);
        assert!(portrait_pad[1] <= 16.0);
        let avail_w = (506.25 - portrait_pad[1] * 2.0).max(240.0);
        assert!(avail_w < 780.0);
        assert_eq!(
            scale_clock_size(72.0, 506.25, SurfaceKind::Lock),
            (506.25 * 0.11_f32).clamp(28.0, 72.0)
        );
        assert_eq!(scale_clock_size(72.0, 1440.0, SurfaceKind::Lock), 72.0);
    }
}
