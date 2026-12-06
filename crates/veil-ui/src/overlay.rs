//! Spatial anchor geometry tracker (`AnchorBox`) and 60fps GPU full-screen overlay engine
//! (`OverlayCanvas`) for Veil surfaces.
//!
//! - `AnchorBox` transparently wraps any module, card, or slot widget and records its exact
//!   Iced-computed logical bounding box `(x, y, width, height)` with zero layout overhead.
//! - `OverlayCanvas` composites plugin-declared `[[overlays]]` (pointer companion sprites,
//!   fading paw-print trails, click ripples, and live hovered-card reactive glow) directly on
//!   the GPU while strictly excluding `reserved` zones (`builtin:unlock_hud`).

use crate::design::{to_color, with_alpha};
use iced::advanced::layout::{self, Layout};
use iced::advanced::renderer;
use iced::advanced::widget::{self, Tree, Widget};
use iced::advanced::{Clipboard, Shell};
use iced::widget::canvas::{self, Frame, Geometry, Path, Stroke};
use iced::{Color, Element, Event, Length, Point, Rectangle, Renderer, Size, Theme, mouse};
use std::collections::{BTreeMap, HashMap, VecDeque};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};
use veil_core::{Rgba, VeilTheme};
use veil_protocol::{
    AnchorRect, ChannelEntry, ColorSpec, OverlayRegistration, OverlaySpec, PixelFrame,
    SurfaceGeometryDto,
};

/// Shared per-window collector populated during `AnchorBox::draw`.
#[derive(Debug, Default)]
pub struct GeometryBuffer {
    anchors: BTreeMap<String, AnchorRect>,
}

#[derive(Debug, Clone, Default)]
pub struct GeometryCollector {
    inner: Arc<Mutex<GeometryBuffer>>,
}

impl GeometryCollector {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn record(&self, id: &str, kind: &str, bounds: Rectangle) {
        if bounds.width <= 0.5 || bounds.height <= 0.5 {
            return;
        }
        let Ok(mut g) = self.inner.lock() else {
            return;
        };
        let rect = AnchorRect {
            id: id.to_string(),
            kind: kind.to_string(),
            x: bounds.x.round(),
            y: bounds.y.round(),
            width: bounds.width.round(),
            height: bounds.height.round(),
        };
        if let Some(existing) = g.anchors.get(id)
            && (existing.x - rect.x).abs() < 1.0
            && (existing.y - rect.y).abs() < 1.0
            && (existing.width - rect.width).abs() < 1.0
            && (existing.height - rect.height).abs() < 1.0
            && existing.kind == rect.kind
        {
            return;
        }
        g.anchors.insert(id.to_string(), rect);
    }

    pub fn anchors(&self) -> Vec<AnchorRect> {
        self.inner
            .lock()
            .map(|g| g.anchors.values().cloned().collect())
            .unwrap_or_default()
    }

    pub fn snapshot_dto(
        &self,
        surface: &str,
        monitor: &str,
        viewport_width: f32,
        viewport_height: f32,
    ) -> SurfaceGeometryDto {
        SurfaceGeometryDto {
            surface: surface.to_string(),
            monitor: monitor.to_string(),
            viewport_width: viewport_width.round(),
            viewport_height: viewport_height.round(),
            anchors: self.anchors(),
        }
    }
}

/// Transparent wrapper widget that records its child's exact final `Rectangle` bounds into
/// a [`GeometryCollector`] during `draw()` without altering layout or interaction.
pub struct AnchorBox<'a, Message> {
    id: String,
    kind: String,
    collector: GeometryCollector,
    child: Element<'a, Message>,
}

impl<'a, Message> AnchorBox<'a, Message> {
    pub fn new(
        id: impl Into<String>,
        kind: impl Into<String>,
        collector: GeometryCollector,
        child: impl Into<Element<'a, Message>>,
    ) -> Self {
        Self {
            id: id.into(),
            kind: kind.into(),
            collector,
            child: child.into(),
        }
    }
}

impl<Message> Widget<Message, Theme, Renderer> for AnchorBox<'_, Message> {
    fn tag(&self) -> widget::tree::Tag {
        self.child.as_widget().tag()
    }

    fn state(&self) -> widget::tree::State {
        self.child.as_widget().state()
    }

    fn children(&self) -> Vec<Tree> {
        self.child.as_widget().children()
    }

    fn diff(&self, tree: &mut Tree) {
        self.child.as_widget().diff(tree);
    }

    fn size(&self) -> Size<Length> {
        self.child.as_widget().size()
    }

    fn size_hint(&self) -> Size<Length> {
        self.child.as_widget().size_hint()
    }

    fn layout(
        &mut self,
        tree: &mut Tree,
        renderer: &Renderer,
        limits: &layout::Limits,
    ) -> layout::Node {
        self.child.as_widget_mut().layout(tree, renderer, limits)
    }

    fn update(
        &mut self,
        tree: &mut Tree,
        event: &Event,
        layout: Layout<'_>,
        cursor: mouse::Cursor,
        renderer: &Renderer,
        clipboard: &mut dyn Clipboard,
        shell: &mut Shell<'_, Message>,
        viewport: &Rectangle,
    ) {
        self.child.as_widget_mut().update(
            tree, event, layout, cursor, renderer, clipboard, shell, viewport,
        );
    }

    fn mouse_interaction(
        &self,
        tree: &Tree,
        layout: Layout<'_>,
        cursor: mouse::Cursor,
        viewport: &Rectangle,
        renderer: &Renderer,
    ) -> mouse::Interaction {
        self.child
            .as_widget()
            .mouse_interaction(tree, layout, cursor, viewport, renderer)
    }

    fn draw(
        &self,
        tree: &Tree,
        renderer: &mut Renderer,
        theme: &Theme,
        style: &renderer::Style,
        layout: Layout<'_>,
        cursor: mouse::Cursor,
        viewport: &Rectangle,
    ) {
        self.collector.record(&self.id, &self.kind, layout.bounds());
        self.child
            .as_widget()
            .draw(tree, renderer, theme, style, layout, cursor, viewport);
    }

    fn operate(
        &mut self,
        tree: &mut Tree,
        layout: Layout<'_>,
        renderer: &Renderer,
        operation: &mut dyn widget::Operation,
    ) {
        self.child
            .as_widget_mut()
            .operate(tree, layout, renderer, operation);
    }

    fn overlay<'b>(
        &'b mut self,
        tree: &'b mut Tree,
        layout: Layout<'b>,
        renderer: &Renderer,
        viewport: &Rectangle,
        translation: iced::Vector,
    ) -> Option<iced::advanced::overlay::Element<'b, Message, Theme, Renderer>> {
        self.child
            .as_widget_mut()
            .overlay(tree, layout, renderer, viewport, translation)
    }
}

impl<'a, Message: 'a> From<AnchorBox<'a, Message>> for Element<'a, Message> {
    fn from(value: AnchorBox<'a, Message>) -> Self {
        Element::new(value)
    }
}

#[derive(Debug, Clone)]
pub struct TrailStamp {
    pub x: f32,
    pub y: f32,
    pub created_at: Instant,
    pub is_click: bool,
}

#[derive(Debug, Clone)]
pub struct ClickRipple {
    pub x: f32,
    pub y: f32,
    pub created_at: Instant,
}

/// Live 60fps overlay animation state maintained inside `VeilDaemon`.
#[derive(Debug, Clone)]
pub struct OverlayRuntimeState {
    pub pointer: Option<(f32, f32)>,
    pub pressed: bool,
    pub last_trail_pos: Option<(f32, f32)>,
    pub trails: VecDeque<TrailStamp>,
    pub ripples: VecDeque<ClickRipple>,
    pub started_at: Instant,
}

impl Default for OverlayRuntimeState {
    fn default() -> Self {
        Self {
            pointer: None,
            pressed: false,
            last_trail_pos: None,
            trails: VecDeque::with_capacity(32),
            ripples: VecDeque::with_capacity(12),
            started_at: Instant::now(),
        }
    }
}

impl OverlayRuntimeState {
    pub fn step(
        &mut self,
        pointer: Option<(f32, f32)>,
        pressed: bool,
        now: Instant,
        trail_spacing_px: f32,
        trail_ttl_ms: u64,
    ) {
        let click_edge = pressed && !self.pressed;
        self.pressed = pressed;
        self.pointer = pointer;

        if let Some((x, y)) = pointer {
            if click_edge {
                if self.ripples.len() >= 10 {
                    self.ripples.pop_front();
                }
                self.ripples.push_back(ClickRipple {
                    x,
                    y,
                    created_at: now,
                });
                if trail_ttl_ms > 0 {
                    if self.trails.len() >= 28 {
                        self.trails.pop_front();
                    }
                    self.trails.push_back(TrailStamp {
                        x,
                        y,
                        created_at: now,
                        is_click: true,
                    });
                    self.last_trail_pos = Some((x, y));
                }
            } else if trail_ttl_ms > 0 {
                let spacing = trail_spacing_px.max(16.0);
                let should_drop = match self.last_trail_pos {
                    Some((lx, ly)) => ((x - lx).hypot(y - ly)) >= spacing,
                    None => true,
                };
                if should_drop {
                    if self.trails.len() >= 28 {
                        self.trails.pop_front();
                    }
                    self.trails.push_back(TrailStamp {
                        x,
                        y,
                        created_at: now,
                        is_click: false,
                    });
                    self.last_trail_pos = Some((x, y));
                }
            }
        }

        let trail_ttl = Duration::from_millis(trail_ttl_ms.max(100));
        while self
            .trails
            .front()
            .is_some_and(|t| now.saturating_duration_since(t.created_at) >= trail_ttl)
        {
            self.trails.pop_front();
        }

        let ripple_ttl = Duration::from_millis(520);
        while self
            .ripples
            .front()
            .is_some_and(|r| now.saturating_duration_since(r.created_at) >= ripple_ttl)
        {
            self.ripples.pop_front();
        }
    }
}

/// Find the tightest non-reserved `AnchorRect` containing `(x, y)` (so nested cards beat outer groups).
pub fn hit_test_anchor(anchors: &[AnchorRect], x: f32, y: f32) -> Option<&AnchorRect> {
    anchors
        .iter()
        .filter(|a| {
            a.kind != "reserved"
                && x >= a.x
                && x <= a.x + a.width
                && y >= a.y
                && y <= a.y + a.height
        })
        .min_by(|a, b| {
            let area_a = a.width * a.height;
            let area_b = b.width * b.height;
            area_a
                .partial_cmp(&area_b)
                .unwrap_or(std::cmp::Ordering::Equal)
        })
}

fn point_in_reserved(anchors: &[AnchorRect], x: f32, y: f32) -> bool {
    anchors.iter().any(|a| {
        a.kind == "reserved"
            && x >= a.x - 4.0
            && x <= a.x + a.width + 4.0
            && y >= a.y - 4.0
            && y <= a.y + a.height + 4.0
    })
}

fn resolve_overlay_color(spec: Option<&ColorSpec>, theme: &VeilTheme) -> Color {
    match spec {
        Some(ColorSpec::Accent) | None => to_color(theme.accent_rgba()),
        Some(ColorSpec::Info) => to_color(theme.info_rgba()),
        Some(ColorSpec::Success) => to_color(theme.success_rgba()),
        Some(ColorSpec::Warn) => to_color(theme.warn_rgba()),
        Some(ColorSpec::Danger) => to_color(theme.danger_rgba()),
        Some(ColorSpec::TextPrimary) => to_color(theme.text_primary_rgba()),
        Some(ColorSpec::TextSecondary) => to_color(theme.text_secondary_rgba()),
        Some(ColorSpec::TextMuted) => to_color(theme.text_muted_rgba()),
        Some(ColorSpec::Border) => to_color(theme.border_rgba()),
        Some(ColorSpec::BgPrimary) => to_color(theme.bg_primary_rgba()),
        Some(ColorSpec::BgSurface) => to_color(theme.bg_surface_rgba()),
        Some(ColorSpec::BgElevated) => to_color(theme.bg_elevated_rgba()),
        Some(ColorSpec::Transparent) => Color::TRANSPARENT,
        Some(ColorSpec::Hex(hex)) => Rgba::from_hex(hex)
            .map(to_color)
            .unwrap_or_else(|| to_color(theme.accent_rgba())),
    }
}

/// GPU full-screen overlay compositor rendered above Lock Screen cards (and strictly avoiding
/// the `builtin:unlock_hud` reserved safe zone).
pub struct OverlayCanvasProgram {
    pub overlays: Vec<OverlayRegistration>,
    pub collector: GeometryCollector,
    pub runtime: OverlayRuntimeState,
    pub theme: VeilTheme,
    pub channels: HashMap<(String, String), PixelFrame>,
    pub now: Instant,
}

pub const MAX_ACTIVE_OVERLAYS: usize = 4;
pub const MAX_SPRITE_GRID_DIM: u16 = 64;
pub const MAX_SPRITE_EXTENT_PX: f32 = 256.0;
pub const MIN_SPRITE_SCALE: f32 = 0.5;
pub const MAX_SPRITE_SCALE: f32 = 8.0;
pub const MIN_HALO_THICKNESS: f32 = 1.0;
pub const MAX_HALO_THICKNESS: f32 = 8.0;

/// Compute a bounded pixel-art scale so no plugin (or dynamic Bus frame) can obscure the Lock Screen.
pub fn clamp_sprite_scale(raw_scale: f32, width: u16, height: u16) -> f32 {
    let base = if raw_scale.is_finite() {
        raw_scale.clamp(MIN_SPRITE_SCALE, MAX_SPRITE_SCALE)
    } else {
        2.0
    };
    let max_dim = width.max(height).clamp(1, MAX_SPRITE_GRID_DIM) as f32;
    let extent_cap = (MAX_SPRITE_EXTENT_PX / max_dim).max(MIN_SPRITE_SCALE);
    base.min(extent_cap)
}

impl OverlayCanvasProgram {
    pub fn extract_channel_frames(
        overlays: &[OverlayRegistration],
        channels: &BTreeMap<String, BTreeMap<String, ChannelEntry>>,
    ) -> HashMap<(String, String), PixelFrame> {
        let mut out = HashMap::new();
        for ov in overlays.iter().take(MAX_ACTIVE_OVERLAYS) {
            if let OverlaySpec::PointerSprite {
                dynamic_namespace: Some(ns),
                dynamic_key: Some(key),
                ..
            } = &ov.spec
                && let Some(entry) = channels.get(ns).and_then(|m| m.get(key))
                && let Ok(frame) = serde_json::from_value::<PixelFrame>(entry.value.clone())
                && frame.width > 0
                && frame.height > 0
                && frame.width <= MAX_SPRITE_GRID_DIM
                && frame.height <= MAX_SPRITE_GRID_DIM
                && frame.rows.len() <= MAX_SPRITE_GRID_DIM as usize
            {
                out.insert((ns.clone(), key.clone()), frame);
            }
        }
        out
    }
}

#[derive(Debug, Default)]
pub struct LocalPreviewRuntime {
    pub active: bool,
    pub state: OverlayRuntimeState,
}

impl<Message> canvas::Program<Message> for OverlayCanvasProgram {
    type State = LocalPreviewRuntime;

    fn update(
        &self,
        local: &mut Self::State,
        event: &Event,
        bounds: Rectangle,
        cursor: mouse::Cursor,
    ) -> Option<canvas::Action<Message>> {
        let (spacing, ttl) = self
            .overlays
            .iter()
            .find_map(|ov| match &ov.spec {
                OverlaySpec::PointerSprite {
                    trail_spacing_px,
                    trail_ttl_ms,
                    ..
                } => Some((*trail_spacing_px, *trail_ttl_ms)),
                _ => None,
            })
            .unwrap_or((52.0, 900));

        match event {
            Event::Mouse(mouse::Event::CursorMoved { .. }) => {
                if let Some(p) = cursor.position_in(bounds) {
                    local.active = true;
                    local.state.step(
                        Some((p.x, p.y)),
                        local.state.pressed,
                        Instant::now(),
                        spacing,
                        ttl,
                    );
                }
            }
            Event::Mouse(mouse::Event::ButtonPressed(mouse::Button::Left)) => {
                if let Some(p) = cursor.position_in(bounds) {
                    local.active = true;
                    local
                        .state
                        .step(Some((p.x, p.y)), true, Instant::now(), spacing, ttl);
                }
            }
            Event::Mouse(mouse::Event::ButtonReleased(mouse::Button::Left)) => {
                if local.active {
                    let pos = cursor
                        .position_in(bounds)
                        .map(|p| (p.x, p.y))
                        .or(local.state.pointer);
                    local.state.step(pos, false, Instant::now(), spacing, ttl);
                }
            }
            Event::Mouse(mouse::Event::CursorLeft) => {
                if local.active {
                    local.state.step(None, false, Instant::now(), spacing, ttl);
                }
            }
            _ => {}
        }
        None
    }

    fn draw(
        &self,
        local: &Self::State,
        renderer: &Renderer,
        _theme: &Theme,
        bounds: Rectangle,
        cursor: mouse::Cursor,
    ) -> Vec<Geometry> {
        let mut frame = Frame::new(renderer, bounds.size());
        let rt = if local.active {
            &local.state
        } else {
            &self.runtime
        };
        let pointer = cursor
            .position_in(bounds)
            .map(|p| (p.x, p.y))
            .or(rt.pointer);

        let local_anchors: Vec<AnchorRect> = self
            .collector
            .anchors()
            .into_iter()
            .map(|a| AnchorRect {
                id: a.id,
                kind: a.kind,
                x: a.x - bounds.x,
                y: a.y - bounds.y,
                width: a.width,
                height: a.height,
            })
            .collect();

        let hovered = pointer.and_then(|(x, y)| hit_test_anchor(&local_anchors, x, y));
        let elapsed_secs = self
            .now
            .saturating_duration_since(rt.started_at)
            .as_secs_f32();
        let pulse_wave = 0.5 + 0.5 * (elapsed_secs * 3.2).sin();

        for ov in self.overlays.iter().take(MAX_ACTIVE_OVERLAYS) {
            match &ov.spec {
                OverlaySpec::PointerSprite {
                    idle_frame,
                    pressed_frame,
                    trail_frame,
                    dynamic_namespace,
                    dynamic_key,
                    scale,
                    hotspot,
                    trail_ttl_ms,
                    hover_card_glow,
                    glow_color,
                    click_ripple,
                    ..
                } => {
                    let accent = resolve_overlay_color(glow_color.as_ref(), &self.theme);

                    // 1. Spatial Card-Hover Reactive Glow (linked to exact AnchorRect!)
                    if *hover_card_glow && let Some(anchor) = hovered {
                        let intensity = if rt.pressed {
                            0.90
                        } else {
                            0.42 + 0.24 * pulse_wave
                        };
                        draw_card_halo(&mut frame, anchor, accent, intensity, 2.0);
                    }

                    // 2. Click Ripples (skip reserved unlock zone)
                    if *click_ripple {
                        for rip in &rt.ripples {
                            if point_in_reserved(&local_anchors, rip.x, rip.y) {
                                continue;
                            }
                            let age = self
                                .now
                                .saturating_duration_since(rip.created_at)
                                .as_secs_f32();
                            if age >= 0.52 {
                                continue;
                            }
                            let t = (age / 0.52).clamp(0.0, 1.0);
                            let radius = 10.0 + t * 44.0;
                            let alpha = (1.0 - t).powi(2) * 0.65;
                            let ring = Path::circle(Point::new(rip.x, rip.y), radius);
                            frame.stroke(
                                &ring,
                                Stroke::default()
                                    .with_color(with_alpha(accent, alpha))
                                    .with_width(2.2 * (1.0 - t * 0.5)),
                            );
                        }
                    }

                    // 3. Fading Trail Stamps (tiny paw prints along path & clicks)
                    if let Some(tf) = trail_frame
                        && *trail_ttl_ms > 0
                    {
                        let ttl_secs = ((*trail_ttl_ms).min(5000) as f32 / 1000.0).max(0.1);
                        let safe_scale = clamp_sprite_scale(*scale, tf.width, tf.height);
                        let base_trail_scale = (safe_scale * 0.58).max(1.5);
                        for stamp in &rt.trails {
                            if point_in_reserved(&local_anchors, stamp.x, stamp.y) {
                                continue;
                            }
                            let age = self
                                .now
                                .saturating_duration_since(stamp.created_at)
                                .as_secs_f32();
                            if age >= ttl_secs {
                                continue;
                            }
                            let t = (age / ttl_secs).clamp(0.0, 1.0);
                            let alpha =
                                (1.0 - t).powi(2) * if stamp.is_click { 0.85 } else { 0.52 };
                            if alpha < 0.03 {
                                continue;
                            }
                            let sc = if stamp.is_click {
                                base_trail_scale * 1.18
                            } else {
                                base_trail_scale
                            };
                            let ox = stamp.x - (tf.width as f32 * sc) * 0.5;
                            let oy = stamp.y - (tf.height as f32 * sc) * 0.5;
                            draw_pixel_sprite(&mut frame, tf, ox, oy, sc, alpha, false);
                        }
                    }

                    // 4. 60fps Live Pointer Companion Sprite (never obscures reserved unlock bar)
                    if let Some((px, py)) = pointer
                        && !point_in_reserved(&local_anchors, px, py)
                    {
                        let dynamic_override = dynamic_namespace
                            .as_ref()
                            .zip(dynamic_key.as_ref())
                            .and_then(|(ns, key)| self.channels.get(&(ns.clone(), key.clone())));

                        let sprite = if rt.pressed {
                            pressed_frame
                                .as_ref()
                                .or(dynamic_override)
                                .unwrap_or(idle_frame)
                        } else {
                            dynamic_override.unwrap_or(idle_frame)
                        };

                        let base_scale = clamp_sprite_scale(*scale, sprite.width, sprite.height);
                        let press_scale = if rt.pressed {
                            clamp_sprite_scale(base_scale * 1.08, sprite.width, sprite.height)
                        } else {
                            base_scale
                        };
                        let press_dy = if rt.pressed { 2.0 } else { 0.0 };
                        let ox = px - hotspot[0] * press_scale;
                        let oy = py - hotspot[1] * press_scale + press_dy;
                        draw_pixel_sprite(&mut frame, sprite, ox, oy, press_scale, 0.96, true);
                    }
                }
                OverlaySpec::AnchorHalo {
                    anchor_ids,
                    color,
                    thickness,
                    pulse,
                } => {
                    let accent = resolve_overlay_color(color.as_ref(), &self.theme);
                    let safe_thickness = if thickness.is_finite() {
                        thickness.clamp(MIN_HALO_THICKNESS, MAX_HALO_THICKNESS)
                    } else {
                        2.0
                    };
                    let intensity = if *pulse {
                        0.40 + 0.35 * pulse_wave
                    } else {
                        0.68
                    };
                    if anchor_ids.is_empty() {
                        if let Some(anchor) = hovered {
                            draw_card_halo(&mut frame, anchor, accent, intensity, safe_thickness);
                        }
                    } else {
                        for anchor in &local_anchors {
                            if anchor.kind != "reserved" && anchor_ids.contains(&anchor.id) {
                                draw_card_halo(
                                    &mut frame,
                                    anchor,
                                    accent,
                                    intensity,
                                    safe_thickness,
                                );
                            }
                        }
                    }
                }
            }
        }

        vec![frame.into_geometry()]
    }
}

fn draw_card_halo(
    frame: &mut Frame,
    anchor: &AnchorRect,
    accent: Color,
    intensity: f32,
    thickness: f32,
) {
    let pad = 3.0;
    let x = (anchor.x - pad).max(1.0);
    let y = (anchor.y - pad).max(1.0);
    let w = anchor.width + pad * 2.0;
    let h = anchor.height + pad * 2.0;

    // Soft outer halo
    let outer = Path::rounded_rectangle(
        Point::new(x - 2.0, y - 2.0),
        Size::new(w + 4.0, h + 4.0),
        14.0.into(),
    );
    frame.stroke(
        &outer,
        Stroke::default()
            .with_color(with_alpha(accent, intensity * 0.22))
            .with_width(thickness + 4.0),
    );

    // Crisp reactive border
    let inner = Path::rounded_rectangle(Point::new(x, y), Size::new(w, h), 12.0.into());
    frame.stroke(
        &inner,
        Stroke::default()
            .with_color(with_alpha(accent, intensity * 0.85))
            .with_width(thickness),
    );

    // Corner indicator ticks for crisp spatial feedback
    let corner = 14.0_f32.min(w * 0.2).min(h * 0.2);
    let tick_stroke = Stroke::default()
        .with_color(with_alpha(accent, (intensity + 0.15).min(1.0)))
        .with_width(thickness + 0.8);
    let tl = Path::new(|b| {
        b.move_to(Point::new(x, y + corner));
        b.line_to(Point::new(x, y));
        b.line_to(Point::new(x + corner, y));
    });
    let tr = Path::new(|b| {
        b.move_to(Point::new(x + w - corner, y));
        b.line_to(Point::new(x + w, y));
        b.line_to(Point::new(x + w, y + corner));
    });
    let bl = Path::new(|b| {
        b.move_to(Point::new(x, y + h - corner));
        b.line_to(Point::new(x, y + h));
        b.line_to(Point::new(x + corner, y + h));
    });
    let br = Path::new(|b| {
        b.move_to(Point::new(x + w - corner, y + h));
        b.line_to(Point::new(x + w, y + h));
        b.line_to(Point::new(x + w, y + h - corner));
    });
    frame.stroke(&tl, tick_stroke);
    frame.stroke(&tr, tick_stroke);
    frame.stroke(&bl, tick_stroke);
    frame.stroke(&br, tick_stroke);
}

fn draw_pixel_sprite(
    frame: &mut Frame,
    sprite: &PixelFrame,
    origin_x: f32,
    origin_y: f32,
    scale: f32,
    alpha: f32,
    drop_shadow: bool,
) {
    if sprite.width == 0 || sprite.height == 0 || sprite.rows.is_empty() {
        return;
    }
    let palette: HashMap<char, Color> = sprite
        .palette
        .iter()
        .filter_map(|(k, hex)| {
            let ch = k.chars().next()?;
            let rgba = Rgba::from_hex(hex)?;
            Some((ch, to_color(rgba)))
        })
        .collect();

    let max_w = (sprite.width.min(MAX_SPRITE_GRID_DIM)) as usize;
    let max_h = (sprite.height.min(MAX_SPRITE_GRID_DIM)) as usize;

    if drop_shadow {
        let shadow_col = Color {
            r: 0.0,
            g: 0.0,
            b: 0.0,
            a: 0.30 * alpha,
        };
        for (ry, row) in sprite.rows.iter().take(max_h).enumerate() {
            for (rx, ch) in row.chars().take(max_w).enumerate() {
                if ch == '.' || ch == ' ' || !palette.contains_key(&ch) {
                    continue;
                }
                frame.fill_rectangle(
                    Point::new(
                        origin_x + rx as f32 * scale + scale * 0.65,
                        origin_y + ry as f32 * scale + scale * 0.85,
                    ),
                    Size::new(scale + 0.25, scale + 0.25),
                    shadow_col,
                );
            }
        }
    }

    for (ry, row) in sprite.rows.iter().take(max_h).enumerate() {
        for (rx, ch) in row.chars().take(max_w).enumerate() {
            if ch == '.' || ch == ' ' {
                continue;
            }
            if let Some(&col) = palette.get(&ch) {
                let tinted = Color {
                    a: col.a * alpha,
                    ..col
                };
                frame.fill_rectangle(
                    Point::new(origin_x + rx as f32 * scale, origin_y + ry as f32 * scale),
                    Size::new(scale + 0.25, scale + 0.25),
                    tinted,
                );
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn hit_test_anchor_prefers_inner_card_and_ignores_reserved_unlock_hud() {
        let anchors = vec![
            AnchorRect {
                id: "outer".into(),
                kind: "module".into(),
                x: 20.0,
                y: 20.0,
                width: 800.0,
                height: 600.0,
            },
            AnchorRect {
                id: "builtin:agents".into(),
                kind: "module".into(),
                x: 40.0,
                y: 60.0,
                width: 300.0,
                height: 240.0,
            },
            AnchorRect {
                id: "builtin:unlock_hud".into(),
                kind: "reserved".into(),
                x: 20.0,
                y: 700.0,
                width: 800.0,
                height: 64.0,
            },
        ];

        assert_eq!(
            hit_test_anchor(&anchors, 120.0, 120.0).map(|a| a.id.as_str()),
            Some("builtin:agents")
        );
        assert_eq!(
            hit_test_anchor(&anchors, 500.0, 500.0).map(|a| a.id.as_str()),
            Some("outer")
        );
        // Reserved unlock bar is never targeted by overlay hover effects.
        assert_eq!(hit_test_anchor(&anchors, 200.0, 720.0), None);
        assert!(point_in_reserved(&anchors, 200.0, 720.0));
    }

    #[test]
    fn overlay_runtime_emits_click_ripples_and_prunes_trails() {
        let mut rt = OverlayRuntimeState::default();
        let t0 = Instant::now();
        rt.step(Some((100.0, 100.0)), false, t0, 50.0, 500);
        assert_eq!(rt.trails.len(), 1);
        assert_eq!(rt.ripples.len(), 0);

        // Moving less than 50px does not spam trail stamps.
        rt.step(
            Some((120.0, 110.0)),
            false,
            t0 + Duration::from_millis(50),
            50.0,
            500,
        );
        assert_eq!(rt.trails.len(), 1);

        // Clicking emits both a ripple and a click stamp.
        rt.step(
            Some((120.0, 110.0)),
            true,
            t0 + Duration::from_millis(80),
            50.0,
            500,
        );
        assert_eq!(rt.ripples.len(), 1);
        assert_eq!(rt.trails.len(), 2);
        assert!(rt.trails.back().unwrap().is_click);

        // After TTL expires, old stamps and ripples are pruned cleanly.
        rt.step(None, false, t0 + Duration::from_millis(900), 50.0, 500);
        assert!(rt.trails.is_empty());
        assert!(rt.ripples.is_empty());
    }

    #[test]
    fn geometry_collector_records_and_deduplicates_rounded_bounds() {
        let c = GeometryCollector::new();
        c.record(
            "builtin:agents",
            "module",
            Rectangle::new(Point::new(36.2, 198.4), Size::new(500.1, 420.2)),
        );
        c.record(
            "builtin:unlock_hud",
            "reserved",
            Rectangle::new(Point::new(36.0, 980.0), Size::new(1200.0, 64.0)),
        );
        let dto = c.snapshot_dto("lock", "DISPLAY1", 1280.0, 1080.0);
        assert_eq!(dto.anchors.len(), 2);
        assert_eq!(dto.anchors[0].id, "builtin:agents");
        assert_eq!(dto.anchors[0].x, 36.0);
        assert_eq!(dto.anchors[1].kind, "reserved");
    }

    #[test]
    fn overlay_scale_and_dynamic_frames_respect_safety_bounds() {
        // Extreme scale values are clamped to MAX_SPRITE_SCALE / MAX_SPRITE_EXTENT_PX.
        let s16 = clamp_sprite_scale(200.0, 16, 16);
        assert!((s16 - MAX_SPRITE_SCALE).abs() < 1e-4);

        let s64 = clamp_sprite_scale(8.0, 64, 64);
        assert!(s64 * 64.0 <= MAX_SPRITE_EXTENT_PX + 0.01);

        let s_nan = clamp_sprite_scale(f32::NAN, 16, 16);
        assert!((MIN_SPRITE_SCALE..=MAX_SPRITE_SCALE).contains(&s_nan));
    }
}
