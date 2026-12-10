//! Spatial anchor geometry tracker (`AnchorBox`) and 60fps GPU full-screen overlay engine
//! (`OverlayCanvas`) for Veil surfaces.
//!
//! - `AnchorBox` transparently wraps any module, card, or slot widget and records its exact
//!   Iced-computed logical bounding box `(x, y, width, height)` with zero layout overhead.
//! - `OverlayCanvas` composites plugin-declared `[[overlays]]` (pointer companion sprites,
//!   fading paw-print trails, click ripples, and live hovered-card reactive glow) directly on
//!   the GPU while strictly excluding `reserved` zones (`builtin:unlock_hud`).

use crate::design::{FONT_SEMIBOLD, to_color, with_alpha};
use chrono::{DateTime, Utc};
use iced::advanced::layout::{self, Layout};
use iced::advanced::renderer;
use iced::advanced::widget::{self, Tree, Widget};
use iced::advanced::{Clipboard, Shell};
use iced::widget::canvas::{self, Frame, Geometry, Path, Stroke, Text as CanvasText};
use iced::{Color, Element, Event, Length, Point, Rectangle, Renderer, Size, Theme, mouse};
use std::collections::{BTreeMap, HashMap, VecDeque};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};
use veil_core::{Rgba, VeilTheme};
use veil_protocol::{
    ActorEventRule, AgentStatus, AnchorAlign, AnchorRect, ChannelEntry, ColorSpec,
    DashboardSnapshot, OverlayRegistration, OverlaySpec, PixelFrame, SpatialActorCommand,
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

/// Resolved spatial target & pose for a single `OverlaySpec::SpatialActor` frame.
#[derive(Debug, Clone)]
pub struct ActorGoal {
    pub target_pos: (f32, f32),
    pub target_anchor_id: Option<String>,
    pub pose: String,
    pub glow_target: bool,
    pub bubble: Option<String>,
    pub frame_override: Option<PixelFrame>,
    pub is_event: bool,
}

/// Live 60fps state for a single autonomous / Bus-directed `OverlaySpec::SpatialActor`.
#[derive(Debug, Clone)]
pub struct ActorRuntimeState {
    pub pos: Option<(f32, f32)>,
    pub target_pos: Option<(f32, f32)>,
    pub target_anchor_id: Option<String>,
    pub active_pose: String,
    pub active_bubble: Option<String>,
    pub frame_override: Option<PixelFrame>,
    pub glow_target: bool,
    pub arrived: bool,
    pub tapping_now: bool,
    pub last_step_at: Instant,
    pub last_wander_at: Instant,
    pub wander_index: usize,
    pub last_tap_pulse_at: Instant,
    pub last_trail_pos: Option<(f32, f32)>,
    pub trails: VecDeque<TrailStamp>,
    pub ripples: VecDeque<ClickRipple>,
}

impl Default for ActorRuntimeState {
    fn default() -> Self {
        let now = Instant::now();
        Self {
            pos: None,
            target_pos: None,
            target_anchor_id: None,
            active_pose: "idle".into(),
            active_bubble: None,
            frame_override: None,
            glow_target: true,
            arrived: false,
            tapping_now: false,
            last_step_at: now,
            last_wander_at: now,
            wander_index: 0,
            last_tap_pulse_at: now.checked_sub(Duration::from_secs(5)).unwrap_or(now),
            last_trail_pos: None,
            trails: VecDeque::with_capacity(32),
            ripples: VecDeque::with_capacity(12),
        }
    }
}

/// Rendered pixel footprint of a sprite relative to its logical hotspot `(px, py)`.
#[derive(Debug, Clone, Copy)]
pub struct SpriteFootprint {
    pub width: f32,
    pub height: f32,
    pub above_h: f32,
    pub below_h: f32,
}

pub fn sprite_footprint(frame: &PixelFrame, raw_scale: f32, hotspot: [f32; 2]) -> SpriteFootprint {
    let sc = clamp_sprite_scale(raw_scale, frame.width, frame.height);
    let w = frame.width.min(MAX_SPRITE_GRID_DIM) as f32 * sc;
    let h = frame.height.min(MAX_SPRITE_GRID_DIM) as f32 * sc;
    let hy = if hotspot[1].is_finite() {
        hotspot[1].clamp(0.0, frame.height as f32)
    } else {
        frame.height as f32 * 0.5
    };
    let above_h = hy * sc;
    let below_h = (h - above_h).max(0.0);
    SpriteFootprint {
        width: w,
        height: h,
        above_h,
        below_h,
    }
}

/// Compute a safe exterior border-perch target point for a given `AnchorRect`, alignment, and
/// pixel offset so the companion stands ON TOP OF / OUTSIDE the target card's glowing border
/// rather than obscuring the target card's interior content.
pub fn resolve_anchor_point(
    anchor: &AnchorRect,
    align: AnchorAlign,
    offset: [f32; 2],
    footprint: SpriteFootprint,
    anchors: &[AnchorRect],
) -> (f32, f32) {
    let halo_pad = 3.0;
    let border_top = anchor.y - halo_pad;
    let border_bottom = anchor.y + anchor.height + halo_pad;
    let edge_inset_x = (footprint.width * 0.5 + 10.0).min(anchor.width * 0.35);

    let top_perch_y = border_top - footprint.below_h;
    let bottom_perch_y = border_bottom + footprint.above_h;

    let choose_top_or_flip = |bx: f32| -> f32 {
        let top_fits =
            top_perch_y - footprint.above_h >= 6.0 && !point_in_reserved(anchors, bx, top_perch_y);
        if top_fits {
            top_perch_y
        } else if !point_in_reserved(anchors, bx, bottom_perch_y + footprint.below_h * 0.5) {
            bottom_perch_y
        } else {
            top_perch_y.max(footprint.above_h + 6.0)
        }
    };

    let choose_bottom_or_flip = |bx: f32| -> f32 {
        let bottom_safe = !point_in_reserved(anchors, bx, bottom_perch_y)
            && !point_in_reserved(anchors, bx, bottom_perch_y + footprint.below_h);
        if bottom_safe {
            bottom_perch_y
        } else {
            choose_top_or_flip(bx)
        }
    };

    let (bx, by) = match align {
        AnchorAlign::Center => (
            anchor.x + anchor.width * 0.5,
            anchor.y + anchor.height * 0.5,
        ),
        AnchorAlign::TopLeft => {
            let x = anchor.x + edge_inset_x;
            (x, choose_top_or_flip(x))
        }
        AnchorAlign::TopRight => {
            let x = anchor.x + anchor.width - edge_inset_x;
            (x, choose_top_or_flip(x))
        }
        AnchorAlign::TopCenter => {
            let x = anchor.x + anchor.width * 0.5;
            (x, choose_top_or_flip(x))
        }
        AnchorAlign::BottomLeft => {
            let x = anchor.x + edge_inset_x;
            (x, choose_bottom_or_flip(x))
        }
        AnchorAlign::BottomRight => {
            let x = anchor.x + anchor.width - edge_inset_x;
            (x, choose_bottom_or_flip(x))
        }
    };
    let ox = if offset[0].is_finite() {
        offset[0].clamp(-240.0, 240.0)
    } else {
        0.0
    };
    let oy = if offset[1].is_finite() {
        offset[1].clamp(-240.0, 240.0)
    } else {
        0.0
    };
    (bx + ox, by + oy)
}

fn find_anchor_by_candidates<'a>(anchors: &'a [AnchorRect], spec: &str) -> Option<&'a AnchorRect> {
    for candidate in spec.split(',').map(str::trim).filter(|s| !s.is_empty()) {
        if let Some(found) = anchors
            .iter()
            .find(|a| a.kind != "reserved" && a.id == candidate)
        {
            return Some(found);
        }
    }
    None
}

fn rule_matches(
    rule: &ActorEventRule,
    snapshot: &DashboardSnapshot,
    utc_now: DateTime<Utc>,
) -> bool {
    let when = rule.when.trim();
    let window = rule.active_secs.clamp(2, 3600) as i64;
    if when.eq_ignore_ascii_case("agent_attention") {
        return snapshot
            .agents
            .iter()
            .any(|a| a.status == AgentStatus::WaitingAttention);
    }
    if when.eq_ignore_ascii_case("agent_failed") {
        return snapshot
            .agents
            .iter()
            .any(|a| a.status == AgentStatus::Failed);
    }
    if when.eq_ignore_ascii_case("agent_done") {
        return snapshot.agents.iter().any(|a| {
            a.status == AgentStatus::Done
                && utc_now.signed_duration_since(a.updated_at).num_seconds() <= window
        });
    }
    if let Some(rest) = when.strip_prefix("channel:") {
        if let Some((ns, key)) = rest.split_once('/') {
            return snapshot
                .channels
                .get(ns)
                .and_then(|m| m.get(key))
                .is_some_and(|e| {
                    utc_now.signed_duration_since(e.updated_at).num_seconds() <= window
                });
        }
        return snapshot.channels.get(rest).is_some_and(|m| {
            m.values()
                .any(|e| utc_now.signed_duration_since(e.updated_at).num_seconds() <= window)
        });
    }
    false
}

fn is_valid_dynamic_frame(frame: &PixelFrame) -> bool {
    frame.width > 0
        && frame.height > 0
        && frame.width <= MAX_SPRITE_GRID_DIM
        && frame.height <= MAX_SPRITE_GRID_DIM
        && frame.rows.len() <= MAX_SPRITE_GRID_DIM as usize
}

/// Evaluate Priority 1 (Bus director command) -> Priority 2 (declarative `rules`) -> Priority 3
/// (`idle_wander`) to pick the live semantic goal for a `SpatialActor`.
pub fn resolve_actor_goal(
    spec: &OverlaySpec,
    anchors: &[AnchorRect],
    snapshot: &DashboardSnapshot,
    utc_now: DateTime<Utc>,
    wander_index: usize,
) -> Option<ActorGoal> {
    let OverlaySpec::SpatialActor {
        idle_frame,
        scale,
        hotspot,
        actor_namespace,
        actor_key,
        idle_wander,
        rules,
        ..
    } = spec
    else {
        return None;
    };
    let footprint = sprite_footprint(idle_frame, *scale, *hotspot);

    // Priority 1: Explicit Bus Director Command (`custom/<actor_namespace>/<actor_key>`)
    if let (Some(ns), Some(key)) = (actor_namespace.as_ref(), actor_key.as_ref())
        && let Some(entry) = snapshot.channels.get(ns).and_then(|m| m.get(key))
        && let Ok(cmd) = serde_json::from_value::<SpatialActorCommand>(entry.value.clone())
    {
        let resolved_anchor = cmd
            .target_anchor
            .as_deref()
            .and_then(|spec_ids| find_anchor_by_candidates(anchors, spec_ids));
        let target_pos = if let Some(a) = resolved_anchor {
            Some(resolve_anchor_point(
                a, cmd.align, cmd.offset, footprint, anchors,
            ))
        } else if let (Some(x), Some(y)) = (cmd.x, cmd.y)
            && x.is_finite()
            && y.is_finite()
        {
            Some((x, y))
        } else {
            None
        };
        if let Some(pos) = target_pos
            && !point_in_reserved(anchors, pos.0, pos.1)
        {
            let pose = cmd
                .pose
                .unwrap_or_else(|| "tap".into())
                .to_ascii_lowercase();
            let frame_override = cmd.frame.filter(is_valid_dynamic_frame);
            return Some(ActorGoal {
                target_pos: pos,
                target_anchor_id: resolved_anchor.map(|a| a.id.clone()),
                pose,
                glow_target: cmd.glow_target,
                bubble: cmd.bubble,
                frame_override,
                is_event: true,
            });
        }
    }

    // Priority 2: Declarative event rules (highest `priority` wins)
    let mut matching: Vec<&ActorEventRule> = rules
        .iter()
        .take(16)
        .filter(|r| rule_matches(r, snapshot, utc_now))
        .collect();
    matching.sort_by_key(|a| std::cmp::Reverse(a.priority));

    for rule in matching {
        let anchor = find_anchor_by_candidates(anchors, &rule.target_anchor).or_else(|| {
            anchors
                .iter()
                .find(|a| a.kind != "reserved" && a.kind == "module")
                .or_else(|| anchors.iter().find(|a| a.kind != "reserved"))
        });
        if let Some(a) = anchor {
            let pos = resolve_anchor_point(a, rule.align, rule.offset, footprint, anchors);
            if !point_in_reserved(anchors, pos.0, pos.1) {
                return Some(ActorGoal {
                    target_pos: pos,
                    target_anchor_id: Some(a.id.clone()),
                    pose: rule.pose.to_ascii_lowercase(),
                    glow_target: true,
                    bubble: rule.bubble.clone(),
                    frame_override: None,
                    is_event: true,
                });
            }
        }
    }

    // Priority 3: Autonomous idle wander across non-reserved anchored cards/modules
    if *idle_wander {
        let mut patrol: Vec<&AnchorRect> = anchors
            .iter()
            .filter(|a| a.kind != "reserved" && a.width >= 80.0 && a.height >= 40.0)
            .collect();
        if patrol.is_empty() {
            patrol = anchors.iter().filter(|a| a.kind != "reserved").collect();
        }
        if !patrol.is_empty() {
            let chosen = patrol[wander_index % patrol.len()];
            let pos = resolve_anchor_point(
                chosen,
                AnchorAlign::TopRight,
                [0.0, 0.0],
                footprint,
                anchors,
            );
            if !point_in_reserved(anchors, pos.0, pos.1) {
                return Some(ActorGoal {
                    target_pos: pos,
                    target_anchor_id: Some(chosen.id.clone()),
                    pose: "idle".into(),
                    glow_target: true,
                    bubble: None,
                    frame_override: None,
                    is_event: false,
                });
            }
        }
    }

    None
}

impl ActorRuntimeState {
    pub fn step(
        &mut self,
        spec: &OverlaySpec,
        anchors: &[AnchorRect],
        snapshot: &DashboardSnapshot,
        now: Instant,
        utc_now: DateTime<Utc>,
    ) {
        let OverlaySpec::SpatialActor {
            speed_px_per_sec,
            wander_interval_secs,
            trail_ttl_ms,
            trail_spacing_px,
            tap_ripple,
            ..
        } = spec
        else {
            return;
        };

        let dt = now
            .saturating_duration_since(self.last_step_at)
            .as_secs_f32()
            .clamp(0.0, 0.1);
        self.last_step_at = now;

        let wander_interval = Duration::from_secs((*wander_interval_secs).clamp(3, 60));
        if now.saturating_duration_since(self.last_wander_at) >= wander_interval {
            self.last_wander_at = now;
            self.wander_index = self.wander_index.wrapping_add(1);
        }

        let safe_ttl = (*trail_ttl_ms).min(5000);
        let safe_spacing = trail_spacing_px.clamp(16.0, 240.0);
        let safe_speed = speed_px_per_sec.clamp(40.0, 1200.0);

        if let Some(goal) = resolve_actor_goal(spec, anchors, snapshot, utc_now, self.wander_index)
        {
            self.target_pos = Some(goal.target_pos);
            self.target_anchor_id = goal.target_anchor_id;
            self.active_pose = goal.pose;
            self.active_bubble = goal.bubble;
            self.frame_override = goal.frame_override;
            self.glow_target = goal.glow_target;

            let (tx, ty) = goal.target_pos;
            let is_tap_pose = self.active_pose == "tap" || self.active_pose == "pressed";

            if self.pos.is_none() {
                // First spawn (including one-shot `veil capture lock`!): seed a natural short
                // approach trail leading right into the target card so zero-mouse captures show
                // both the companion sprite and fading approach footprints cleanly.
                let approach_dx: f32 = if tx > 220.0 { -1.0 } else { 1.0 };
                let approach_dy: f32 = if ty > 70.0 { -0.45 } else { 0.45 };
                let norm = approach_dx.hypot(approach_dy).max(0.001);
                let ux = approach_dx / norm;
                let uy = approach_dy / norm;

                if safe_ttl > 0 {
                    for step_i in (1..=3).rev() {
                        let dist = step_i as f32 * safe_spacing.min(48.0);
                        let sx = tx + ux * dist;
                        let sy = ty + uy * dist;
                        if !point_in_reserved(anchors, sx, sy) {
                            let age_ms = (step_i as u64) * 160;
                            self.trails.push_back(TrailStamp {
                                x: sx,
                                y: sy,
                                created_at: now
                                    .checked_sub(Duration::from_millis(age_ms))
                                    .unwrap_or(now),
                                is_click: false,
                            });
                        }
                    }
                }
                self.pos = Some((tx, ty));
                self.last_trail_pos = Some((tx, ty));
                self.arrived = true;
                self.tapping_now = is_tap_pose;
                if is_tap_pose && *tap_ripple {
                    self.last_tap_pulse_at = now;
                    self.ripples.push_back(ClickRipple {
                        x: tx,
                        y: ty,
                        created_at: now.checked_sub(Duration::from_millis(120)).unwrap_or(now),
                    });
                }
            } else if let Some((cx, cy)) = self.pos {
                let dx = tx - cx;
                let dy = ty - cy;
                let dist = dx.hypot(dy);
                if dist <= 3.0 {
                    let just_arrived = !self.arrived;
                    self.pos = Some((tx, ty));
                    self.arrived = true;

                    let tap_pulse_due = is_tap_pose
                        && (just_arrived
                            || now.saturating_duration_since(self.last_tap_pulse_at)
                                >= Duration::from_millis(1800));
                    if tap_pulse_due {
                        self.last_tap_pulse_at = now;
                        if *tap_ripple {
                            if self.ripples.len() >= 10 {
                                self.ripples.pop_front();
                            }
                            self.ripples.push_back(ClickRipple {
                                x: tx,
                                y: ty,
                                created_at: now,
                            });
                        }
                        if safe_ttl > 0 {
                            if self.trails.len() >= 28 {
                                self.trails.pop_front();
                            }
                            self.trails.push_back(TrailStamp {
                                x: tx,
                                y: ty,
                                created_at: now,
                                is_click: true,
                            });
                            self.last_trail_pos = Some((tx, ty));
                        }
                    }
                    // Brief squish window (260ms) right after each tap pulse
                    self.tapping_now = is_tap_pose
                        && now.saturating_duration_since(self.last_tap_pulse_at)
                            < Duration::from_millis(260);
                } else {
                    self.arrived = false;
                    self.tapping_now = false;
                    let ease = if dist < 48.0 {
                        (dist / 48.0).clamp(0.35, 1.0)
                    } else {
                        1.0
                    };
                    let step_len = (safe_speed * ease * dt).min(dist);
                    let nx = cx + (dx / dist) * step_len;
                    let ny = cy + (dy / dist) * step_len;
                    self.pos = Some((nx, ny));

                    if safe_ttl > 0 {
                        let should_drop = match self.last_trail_pos {
                            Some((lx, ly)) => (nx - lx).hypot(ny - ly) >= safe_spacing,
                            None => true,
                        };
                        if should_drop && !point_in_reserved(anchors, nx, ny) {
                            if self.trails.len() >= 28 {
                                self.trails.pop_front();
                            }
                            self.trails.push_back(TrailStamp {
                                x: nx,
                                y: ny,
                                created_at: now,
                                is_click: false,
                            });
                            self.last_trail_pos = Some((nx, ny));
                        }
                    }
                }
            }
        }

        let trail_ttl = Duration::from_millis(safe_ttl.max(100));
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

/// GPU full-screen overlay compositor rendered above Lock Screen cards (and strictly avoiding
/// the `builtin:unlock_hud` reserved safe zone).
pub struct OverlayCanvasProgram {
    pub overlays: Vec<OverlayRegistration>,
    pub collector: GeometryCollector,
    pub runtime: OverlayRuntimeState,
    pub actors: HashMap<String, ActorRuntimeState>,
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
            let dyn_pair = match &ov.spec {
                OverlaySpec::PointerSprite {
                    dynamic_namespace: Some(ns),
                    dynamic_key: Some(key),
                    ..
                }
                | OverlaySpec::SpatialActor {
                    dynamic_namespace: Some(ns),
                    dynamic_key: Some(key),
                    ..
                } => Some((ns, key)),
                _ => None,
            };
            if let Some((ns, key)) = dyn_pair
                && let Some(entry) = channels.get(ns).and_then(|m| m.get(key))
                && let Ok(frame) = serde_json::from_value::<PixelFrame>(entry.value.clone())
                && is_valid_dynamic_frame(&frame)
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
            Event::Mouse(mouse::Event::ButtonReleased(mouse::Button::Left)) if local.active => {
                let pos = cursor
                    .position_in(bounds)
                    .map(|p| (p.x, p.y))
                    .or(local.state.pointer);
                local.state.step(pos, false, Instant::now(), spacing, ttl);
            }
            Event::Mouse(mouse::Event::CursorLeft) if local.active => {
                local.state.step(None, false, Instant::now(), spacing, ttl);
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
                OverlaySpec::SpatialActor {
                    idle_frame,
                    move_frame,
                    tap_frame,
                    trail_frame,
                    dynamic_namespace,
                    dynamic_key,
                    scale,
                    hotspot,
                    trail_ttl_ms,
                    target_card_glow,
                    glow_color,
                    tap_ripple,
                    ..
                } => {
                    let Some(actor_rt) = self.actors.get(&ov.id) else {
                        continue;
                    };
                    let accent = resolve_overlay_color(glow_color.as_ref(), &self.theme);

                    // 1. Target card reactive AnchorBox glow
                    if *target_card_glow
                        && actor_rt.glow_target
                        && let Some(tid) = actor_rt.target_anchor_id.as_deref()
                        && let Some(anchor) = local_anchors
                            .iter()
                            .find(|a| a.kind != "reserved" && a.id == tid)
                    {
                        let intensity = if actor_rt.tapping_now {
                            0.92
                        } else {
                            0.44 + 0.24 * pulse_wave
                        };
                        draw_card_halo(&mut frame, anchor, accent, intensity, 2.0);
                    }

                    // 2. Tap ripples (translated to canvas-local space, skipping reserved zone)
                    if *tap_ripple {
                        for rip in &actor_rt.ripples {
                            let rx = rip.x - bounds.x;
                            let ry = rip.y - bounds.y;
                            if point_in_reserved(&local_anchors, rx, ry) {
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
                            let alpha = (1.0 - t).powi(2) * 0.68;
                            let ring = Path::circle(Point::new(rx, ry), radius);
                            frame.stroke(
                                &ring,
                                Stroke::default()
                                    .with_color(with_alpha(accent, alpha))
                                    .with_width(2.2 * (1.0 - t * 0.5)),
                            );
                        }
                    }

                    // 3. Fading trail stamps along the actor's autonomous/event flight path
                    if let Some(tf) = trail_frame
                        && *trail_ttl_ms > 0
                    {
                        let ttl_secs = ((*trail_ttl_ms).min(5000) as f32 / 1000.0).max(0.1);
                        let safe_scale = clamp_sprite_scale(*scale, tf.width, tf.height);
                        let base_trail_scale = (safe_scale * 0.58).max(1.5);
                        for stamp in &actor_rt.trails {
                            let sx = stamp.x - bounds.x;
                            let sy = stamp.y - bounds.y;
                            if point_in_reserved(&local_anchors, sx, sy) {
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
                                (1.0 - t).powi(2) * if stamp.is_click { 0.85 } else { 0.54 };
                            if alpha < 0.03 {
                                continue;
                            }
                            let sc = if stamp.is_click {
                                base_trail_scale * 1.16
                            } else {
                                base_trail_scale
                            };
                            let ox = sx - (tf.width as f32 * sc) * 0.5;
                            let oy = sy - (tf.height as f32 * sc) * 0.5;
                            draw_pixel_sprite(&mut frame, tf, ox, oy, sc, alpha, false);
                        }
                    }

                    // 4. Actor sprite + optional floating micro-bubble (never obscures unlock bar)
                    if let Some((ax, ay)) = actor_rt.pos {
                        let px = ax - bounds.x;
                        let py = ay - bounds.y;
                        if !point_in_reserved(&local_anchors, px, py) {
                            let dynamic_override = dynamic_namespace
                                .as_ref()
                                .zip(dynamic_key.as_ref())
                                .and_then(|(ns, key)| {
                                    self.channels.get(&(ns.clone(), key.clone()))
                                });

                            let sprite = if let Some(ov_f) = actor_rt.frame_override.as_ref() {
                                ov_f
                            } else if actor_rt.tapping_now {
                                tap_frame
                                    .as_ref()
                                    .or(dynamic_override)
                                    .unwrap_or(idle_frame)
                            } else if !actor_rt.arrived {
                                move_frame
                                    .as_ref()
                                    .or(dynamic_override)
                                    .unwrap_or(idle_frame)
                            } else {
                                dynamic_override.unwrap_or(idle_frame)
                            };

                            let base_scale =
                                clamp_sprite_scale(*scale, sprite.width, sprite.height);
                            let active_scale = if actor_rt.tapping_now {
                                clamp_sprite_scale(base_scale * 1.08, sprite.width, sprite.height)
                            } else {
                                base_scale
                            };
                            let bob_dy = if actor_rt.tapping_now {
                                1.0
                            } else if !actor_rt.arrived {
                                (elapsed_secs * 12.0).sin() * 2.5
                            } else {
                                -(elapsed_secs * 2.8).sin().abs() * 3.0
                            };
                            let sprite_w =
                                sprite.width.min(MAX_SPRITE_GRID_DIM) as f32 * active_scale;
                            let sprite_h =
                                sprite.height.min(MAX_SPRITE_GRID_DIM) as f32 * active_scale;
                            let ox = px - hotspot[0] * active_scale;
                            let oy = py - hotspot[1] * active_scale + bob_dy;
                            draw_pixel_sprite(&mut frame, sprite, ox, oy, active_scale, 0.97, true);

                            if let Some(bubble) = actor_rt.active_bubble.as_deref()
                                && !bubble.trim().is_empty()
                            {
                                let target_rect =
                                    actor_rt.target_anchor_id.as_deref().and_then(|tid| {
                                        local_anchors
                                            .iter()
                                            .find(|a| a.kind != "reserved" && a.id == tid)
                                    });
                                draw_actor_bubble(
                                    &mut frame,
                                    Rectangle::new(
                                        Point::new(ox, oy),
                                        Size::new(sprite_w, sprite_h),
                                    ),
                                    target_rect,
                                    bubble.trim(),
                                    accent,
                                    bounds.size(),
                                    &local_anchors,
                                );
                            }
                        }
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

fn draw_actor_bubble(
    frame: &mut Frame,
    sprite_rect: Rectangle,
    target_anchor: Option<&AnchorRect>,
    raw_label: &str,
    accent: Color,
    canvas_size: Size,
    local_anchors: &[AnchorRect],
) {
    let label: String = raw_label.chars().take(28).collect();
    let est_w = (label.chars().count() as f32 * 7.2 + 18.0).clamp(54.0, 220.0);
    let h = 22.0;
    let gap = 8.0;

    // Place the bubble horizontally beside the perched sprite along the exterior border
    // (left of sprite when on the right side of the card/screen, else right of sprite),
    // keeping it strictly outside the target card's interior content box!
    let sprite_cx = sprite_rect.x + sprite_rect.width * 0.5;
    let prefer_left = target_anchor
        .map(|a| sprite_cx >= a.x + a.width * 0.5)
        .unwrap_or(sprite_cx >= canvas_size.width * 0.5);

    let x_left = sprite_rect.x - gap - est_w;
    let x_right = sprite_rect.x + sprite_rect.width + gap;
    let x = if prefer_left {
        if x_left >= 8.0 {
            x_left
        } else {
            x_right.min((canvas_size.width - est_w - 8.0).max(8.0))
        }
    } else if x_right + est_w <= canvas_size.width - 8.0 {
        x_right
    } else {
        x_left.max(8.0)
    };

    // Rest the pill cleanly near the sprite's lower half, flush above `target_anchor.y - 5.0`
    // when perched on the top border (or flush below `target_anchor.y + h + 5.0` on bottom border).
    let mut y = sprite_rect.y + sprite_rect.height - h - 4.0;
    if let Some(a) = target_anchor {
        let perched_above = sprite_rect.y + sprite_rect.height <= a.y + 4.0;
        let perched_below = sprite_rect.y >= a.y + a.height - 4.0;
        if perched_above {
            y = (a.y - 6.0 - h).min(y);
        } else if perched_below {
            y = (a.y + a.height + 6.0).max(sprite_rect.y + 4.0);
        }
    }
    y = y.clamp(8.0, (canvas_size.height - h - 8.0).max(8.0));
    if point_in_reserved(local_anchors, x + est_w * 0.5, y + h * 0.5) {
        y = (y - 44.0).max(8.0);
    }

    let pill = Path::rounded_rectangle(Point::new(x, y), Size::new(est_w, h), 8.0.into());
    frame.fill(&pill, Color::from_rgba(0.05, 0.08, 0.14, 0.92));
    frame.stroke(
        &pill,
        Stroke::default()
            .with_color(with_alpha(accent, 0.88))
            .with_width(1.2),
    );
    frame.fill_text(CanvasText {
        content: label,
        position: Point::new(x + est_w * 0.5, y + h * 0.5),
        color: Color::from_rgb(0.96, 0.97, 0.99),
        size: 11.0.into(),
        font: FONT_SEMIBOLD,
        align_x: iced::alignment::Horizontal::Center.into(),
        align_y: iced::alignment::Vertical::Center,
        ..CanvasText::default()
    });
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

    #[test]
    fn spatial_actor_prioritizes_bus_director_over_rules_and_idle_wander() {
        let now_utc = Utc::now();
        let anchors = vec![
            AnchorRect {
                id: "builtin:agents".into(),
                kind: "module".into(),
                x: 40.0,
                y: 120.0,
                width: 600.0,
                height: 400.0,
            },
            AnchorRect {
                id: "away-notice:banner".into(),
                kind: "module".into(),
                x: 680.0,
                y: 120.0,
                width: 480.0,
                height: 220.0,
            },
            AnchorRect {
                id: "builtin:unlock_hud".into(),
                kind: "reserved".into(),
                x: 40.0,
                y: 680.0,
                width: 1120.0,
                height: 64.0,
            },
        ];
        let tiny_frame = PixelFrame {
            width: 2,
            height: 2,
            bg: None,
            palette: [("P".into(), "#FF8FAB".into())].into_iter().collect(),
            rows: vec!["PP".into(), "PP".into()],
        };
        let spec = OverlaySpec::SpatialActor {
            idle_frame: tiny_frame.clone(),
            move_frame: None,
            tap_frame: None,
            trail_frame: Some(tiny_frame),
            actor_namespace: Some("my-pet".into()),
            actor_key: Some("actor".into()),
            dynamic_namespace: None,
            dynamic_key: None,
            scale: 3.0,
            hotspot: [1.0, 1.0],
            speed_px_per_sec: 400.0,
            idle_wander: true,
            wander_interval_secs: 5,
            trail_ttl_ms: 1200,
            trail_spacing_px: 40.0,
            target_card_glow: true,
            glow_color: None,
            tap_ripple: true,
            rules: vec![
                ActorEventRule {
                    when: "channel:notice/owner".into(),
                    target_anchor: "away-notice:banner".into(),
                    align: AnchorAlign::TopRight,
                    offset: [0.0, 0.0],
                    pose: "tap".into(),
                    bubble: Some("NEW NOTICE".into()),
                    active_secs: 30,
                    priority: 20,
                },
                ActorEventRule {
                    when: "agent_attention".into(),
                    target_anchor: "builtin:agents".into(),
                    align: AnchorAlign::TopRight,
                    offset: [0.0, 0.0],
                    pose: "tap".into(),
                    bubble: Some("NEEDS YOU!".into()),
                    active_secs: 30,
                    priority: 25,
                },
            ],
        };

        // 1. Empty snapshot -> falls back to idle_wander across non-reserved anchors (never unlock_hud).
        let hub = veil_core::StateHub::new(
            "0.2.8",
            veil_protocol::LockMode::Ghost,
            false,
            50,
            60,
            veil_protocol::PlatformCapabilitiesDto::default(),
        );
        let mut snap = hub.snapshot();
        let g_idle = resolve_actor_goal(&spec, &anchors, &snap, now_utc, 0).expect("idle goal");
        assert_eq!(g_idle.target_anchor_id.as_deref(), Some("builtin:agents"));
        assert!(!g_idle.is_event);

        // 2. Owner notice published -> matches channel:notice/owner rule & targets away-notice:banner.
        snap.channels.entry("notice".into()).or_default().insert(
            "owner".into(),
            ChannelEntry {
                namespace: "notice".into(),
                key: "owner".into(),
                value: serde_json::json!({"text": "Back in 10m"}),
                ttl_secs: None,
                updated_at: now_utc,
                persist: false,
            },
        );
        let g_notice = resolve_actor_goal(&spec, &anchors, &snap, now_utc, 0).expect("notice goal");
        assert_eq!(
            g_notice.target_anchor_id.as_deref(),
            Some("away-notice:banner")
        );
        assert_eq!(g_notice.bubble.as_deref(), Some("NEW NOTICE"));

        // 3. Higher-priority agent_attention beats notice rule.
        snap.agents.push(veil_protocol::AgentReport {
            id: "a1".into(),
            title: "Claude".into(),
            source: None,
            status: AgentStatus::WaitingAttention,
            progress: None,
            step: None,
            tags: vec![],
            ttl_secs: None,
            owner_pid: None,
            pinned: false,
            started_at: now_utc,
            updated_at: now_utc,
        });
        let g_attn = resolve_actor_goal(&spec, &anchors, &snap, now_utc, 0).expect("attn goal");
        assert_eq!(g_attn.target_anchor_id.as_deref(), Some("builtin:agents"));
        assert_eq!(g_attn.bubble.as_deref(), Some("NEEDS YOU!"));

        // 4. Explicit Bus Director command overrides all rules!
        snap.channels.entry("my-pet".into()).or_default().insert(
            "actor".into(),
            ChannelEntry {
                namespace: "my-pet".into(),
                key: "actor".into(),
                value: serde_json::json!({
                    "target_anchor": "away-notice:banner",
                    "pose": "tap",
                    "bubble": "DIRECTOR!"
                }),
                ttl_secs: None,
                updated_at: now_utc,
                persist: false,
            },
        );
        let g_dir = resolve_actor_goal(&spec, &anchors, &snap, now_utc, 0).expect("director goal");
        assert_eq!(
            g_dir.target_anchor_id.as_deref(),
            Some("away-notice:banner")
        );
        assert_eq!(g_dir.bubble.as_deref(), Some("DIRECTOR!"));

        // 5. Stepping runtime spawns with approach trail + tap ripple even with zero mouse input!
        let mut rt = ActorRuntimeState::default();
        let t0 = Instant::now();
        rt.step(&spec, &anchors, &snap, t0, now_utc);
        assert!(rt.pos.is_some());
        assert_eq!(rt.trails.len(), 3);
        assert_eq!(rt.ripples.len(), 1);
        assert!(rt.tapping_now);
    }

    #[test]
    fn spatial_actor_perches_outside_target_card_border_without_covering_content() {
        let card = AnchorRect {
            id: "away-notice:banner".into(),
            kind: "module".into(),
            x: 680.0,
            y: 180.0,
            width: 480.0,
            height: 220.0,
        };
        let top_edge_card = AnchorRect {
            id: "top-banner".into(),
            kind: "module".into(),
            x: 100.0,
            y: 10.0,
            width: 400.0,
            height: 120.0,
        };
        let unlock = AnchorRect {
            id: "builtin:unlock_hud".into(),
            kind: "reserved".into(),
            x: 40.0,
            y: 680.0,
            width: 1120.0,
            height: 64.0,
        };
        let anchors = vec![card.clone(), top_edge_card.clone(), unlock];
        let frame = PixelFrame {
            width: 16,
            height: 16,
            bg: None,
            palette: Default::default(),
            rows: vec![],
        };
        let fp = sprite_footprint(&frame, 2.8, [8.0, 8.0]);

        // Normal card: perched flush ON TOP OF the top border — sprite bottom <= card.y!
        let (_px, py) =
            resolve_anchor_point(&card, AnchorAlign::TopRight, [0.0, 0.0], fp, &anchors);
        let sprite_bottom = py + fp.below_h;
        assert!(
            sprite_bottom <= card.y,
            "sprite bottom ({sprite_bottom}) must not overlap target card interior (y={})",
            card.y
        );

        // Card touching top of screen: auto-flips to bottom exterior border (sprite top >= card bottom)!
        let (_px2, py2) = resolve_anchor_point(
            &top_edge_card,
            AnchorAlign::TopRight,
            [0.0, 0.0],
            fp,
            &anchors,
        );
        let sprite_top = py2 - fp.above_h;
        assert!(
            sprite_top >= top_edge_card.y + top_edge_card.height,
            "flipped sprite top ({sprite_top}) must stay outside target card bottom ({})",
            top_edge_card.y + top_edge_card.height
        );
    }
}
