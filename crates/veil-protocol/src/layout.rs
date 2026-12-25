//! Declarative GPU Layout AST (`LayoutDocument` & `LayoutNode`) shared by built-in
//! surfaces and third-party Layout plugins for 100% native rendering parity.

use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

/// Fine-grained per-module routing & filtering scope usable on ANY Lock or Panel module slot.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct ModuleScope {
    /// Optional header title override (e.g. `"CLAUDE LIVE"` when mounting `builtin:stage` twice).
    pub title: Option<String>,
    /// Optional Bus namespace override for channel/stage/feed/terminal/ticker slots.
    pub namespace: Option<String>,
    /// Optional key pattern (`"claude-*"`, `"*prod*"`, `"owner"`, or comma-separated OR list).
    pub key_filter: Option<String>,
    /// Optional `source` filter for `SlotAgentList` / `SlotLogStream`.
    pub agent_source: Option<String>,
    /// Optional agent `id` prefix/wildcard filter for `SlotAgentList`.
    pub agent_id_prefix: Option<String>,
    /// Optional agent tag matcher for `SlotAgentList`.
    pub agent_tag: Option<String>,
    /// Optional widget `id` prefix/wildcard filter for `SlotWidgetGrid`.
    pub widget_id_prefix: Option<String>,
}

impl ModuleScope {
    pub fn is_empty(&self) -> bool {
        self.title.as_deref().is_none_or(|s| s.trim().is_empty())
            && self
                .namespace
                .as_deref()
                .is_none_or(|s| s.trim().is_empty())
            && self
                .key_filter
                .as_deref()
                .is_none_or(|s| s.trim().is_empty())
            && self
                .agent_source
                .as_deref()
                .is_none_or(|s| s.trim().is_empty())
            && self
                .agent_id_prefix
                .as_deref()
                .is_none_or(|s| s.trim().is_empty())
            && self
                .agent_tag
                .as_deref()
                .is_none_or(|s| s.trim().is_empty())
            && self
                .widget_id_prefix
                .as_deref()
                .is_none_or(|s| s.trim().is_empty())
    }
}

/// Case-insensitive lightweight matcher supporting exact, `prefix*`, `*suffix`, `*contains*`,
/// and comma-separated OR lists (e.g. `"claude-*,codex-*"`).
pub fn matches_pattern(value: &str, pattern: &str) -> bool {
    let val = value.trim().to_ascii_lowercase();
    let mut any_non_empty = false;
    for raw_part in pattern.split(',') {
        let pat = raw_part.trim().to_ascii_lowercase();
        if pat.is_empty() {
            continue;
        }
        any_non_empty = true;
        if pat == "*" {
            return true;
        }
        let starts_star = pat.starts_with('*');
        let ends_star = pat.ends_with('*');
        let inner = pat.trim_matches('*');
        if inner.is_empty() {
            return true;
        }
        let matched = match (starts_star, ends_star) {
            (true, true) => val.contains(inner),
            (true, false) => val.ends_with(inner),
            (false, true) => val.starts_with(inner),
            (false, false) => val == pat,
        };
        if matched {
            return true;
        }
    }
    !any_non_empty
}

/// Which OS surface primitive a layout or module targets.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SurfaceKind {
    /// Fullscreen multi-monitor privacy veil with InputGate + Watchdog armed.
    #[default]
    Lock,
    /// Unlocked multi-instance Panel surface with dynamic Topmost / Normal / Bottom Z-order.
    Panel,
}

impl SurfaceKind {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Lock => "lock",
            Self::Panel => "panel",
        }
    }
}

/// Which monitor role a layout binding applies to.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum MonitorRole {
    #[default]
    Primary,
    Secondary,
    All,
}

/// Color reference: either a semantic theme token or an explicit `#RRGGBB` / `#RRGGBBAA` hex color.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ColorSpec {
    BgPrimary,
    BgSurface,
    BgElevated,
    Border,
    TextPrimary,
    TextSecondary,
    TextMuted,
    Accent,
    Info,
    Success,
    Warn,
    Danger,
    Transparent,
    Hex(String),
}

/// Flexible length specifier mapped directly to `iced::Length`.
#[derive(Debug, Clone, Copy, Default, PartialEq, Serialize, Deserialize)]
#[serde(tag = "kind", content = "value", rename_all = "snake_case")]
pub enum LayoutLength {
    #[default]
    Shrink,
    Fill,
    FillPortion(u16),
    Fixed(f32),
}

/// Cross-axis alignment mapped to `iced::Alignment`.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum LayoutAlign {
    #[default]
    Start,
    Center,
    End,
}

/// Vertical sizing behavior for `LayoutNode::SlotAgentList`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum AgentListFit {
    /// Automatically fill and dynamically measure height when placed inside a bounded
    /// Lock-surface container (`Fill` / `FillPortion` / `Fixed`), and size to intrinsic
    /// content (`Length::Shrink`) when inside a `Shrink` container or scrollable Panel.
    #[default]
    Auto,
    /// Always size to intrinsic card content (`Length::Shrink`), never expanding to fill
    /// remaining vertical space.
    Content,
    /// Always fill available vertical space (`Length::Fill`) and compute rows dynamically
    /// from the measured container bounds (unless inside a scrollable Panel).
    Fill,
}

/// Complete declarative GPU layout document rendered natively by Veil's Surface Engine.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct LayoutDocument {
    /// Optional override for surface background color (defaults to theme `bg_primary`).
    #[serde(default)]
    pub background: Option<ColorSpec>,
    /// Optional surface background opacity override in `[0.0, 1.0]`.
    #[serde(default)]
    pub opacity: Option<f32>,
    /// Outer padding `[vertical, horizontal]` in logical pixels.
    #[serde(default = "default_doc_padding")]
    pub padding: [f32; 2],
    /// Optional document-level UI scale multiplier (e.g. `1.25` for 1440p/4K displays, clamped `0.5..=2.5`).
    /// When omitted on Lock surfaces, Veil applies gentle automatic scaling on large logical viewports.
    #[serde(default)]
    pub scale: Option<f32>,
    /// Root layout tree node.
    pub root: LayoutNode,
}

fn default_doc_padding() -> [f32; 2] {
    [24.0, 32.0]
}

/// Declarative GPU layout node supporting arbitrary composition + live Bus data slots.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum LayoutNode {
    Column {
        #[serde(default)]
        spacing: f32,
        #[serde(default)]
        padding: [f32; 2],
        #[serde(default)]
        width: LayoutLength,
        #[serde(default)]
        height: LayoutLength,
        #[serde(default)]
        align: LayoutAlign,
        #[serde(default)]
        children: Vec<LayoutNode>,
    },
    Row {
        #[serde(default)]
        spacing: f32,
        #[serde(default)]
        padding: [f32; 2],
        #[serde(default)]
        width: LayoutLength,
        #[serde(default)]
        height: LayoutLength,
        #[serde(default)]
        align: LayoutAlign,
        #[serde(default)]
        children: Vec<LayoutNode>,
    },
    Card {
        #[serde(default)]
        title: Option<String>,
        #[serde(default = "default_card_padding")]
        padding: f32,
        #[serde(default)]
        width: LayoutLength,
        #[serde(default)]
        height: LayoutLength,
        #[serde(default)]
        background: Option<ColorSpec>,
        #[serde(default)]
        border: Option<ColorSpec>,
        #[serde(default)]
        radius: Option<f32>,
        child: Box<LayoutNode>,
    },
    Scroll {
        #[serde(default = "default_fill")]
        width: LayoutLength,
        #[serde(default = "default_fill")]
        height: LayoutLength,
        child: Box<LayoutNode>,
    },
    /// Transparent spatial anchor wrapper: records the child's exact rendered `(x, y, width, height)`
    /// bounding box into `SurfaceGeometryDto` so overlays, plugins, and AI agents can interact with it.
    Anchor {
        id: String,
        #[serde(default = "default_anchor_kind")]
        kind: String,
        child: Box<LayoutNode>,
    },
    Spacer {
        #[serde(default)]
        width: LayoutLength,
        #[serde(default)]
        height: LayoutLength,
    },
    Divider {
        #[serde(default)]
        color: Option<ColorSpec>,
        #[serde(default = "default_one")]
        thickness: f32,
    },
    /// Static or template-interpolated text.
    /// Supports `{{now.time}}`, `{{now.date}}`, `{{headline}}`, `{{monitor}}`,
    /// `{{status.active_agents}}`, `{{status.attention_count}}`, `{{status.locked_elapsed}}`,
    /// and `{{channel.<namespace>.<key>}}`.
    Text {
        content: String,
        #[serde(default = "default_font_size")]
        size: f32,
        #[serde(default)]
        color: Option<ColorSpec>,
        #[serde(default)]
        monospace: bool,
    },
    Badge {
        label: String,
        #[serde(default)]
        color: Option<ColorSpec>,
    },
    ProgressBar {
        /// Literal percentage `[0.0, 100.0]` or template/channel binding handled at render time.
        value: f32,
        #[serde(default = "default_bar_girth")]
        girth: f32,
        #[serde(default)]
        color: Option<ColorSpec>,
    },
    /// Built-in top status bar with mode, watchdog, keep-awake, attention pills, and elapsed time.
    SlotStatusBar,
    /// Live clock widget bound to local time.
    SlotClock {
        #[serde(default = "default_clock_size")]
        size: f32,
        #[serde(default = "default_true")]
        show_date: bool,
        #[serde(default = "default_true")]
        show_seconds: bool,
        #[serde(default)]
        align: LayoutAlign,
    },
    /// Live `std/agents` list with optional filtering and compact rendering mode.
    SlotAgentList {
        #[serde(default)]
        compact: bool,
        #[serde(default)]
        max_items: Option<usize>,
        #[serde(default)]
        filter_source: Option<String>,
        #[serde(default)]
        filter_id_prefix: Option<String>,
        #[serde(default)]
        filter_tag: Option<String>,
        #[serde(default)]
        only_active: bool,
        #[serde(default = "default_true")]
        show_empty_hint: bool,
        #[serde(default)]
        fit: AgentListFit,
    },
    /// Live `std/widgets` metric cards.
    SlotWidgetGrid {
        #[serde(default)]
        max_items: Option<usize>,
        #[serde(default)]
        compact: bool,
        #[serde(default)]
        filter_id_prefix: Option<String>,
    },
    /// Live `std/logs` activity log stream.
    SlotLogStream {
        #[serde(default = "default_log_limit")]
        limit: usize,
        #[serde(default)]
        filter_source: Option<String>,
        #[serde(default = "default_fill")]
        height: LayoutLength,
    },
    /// Desensitized unlock HUD (displays password dot count + feedback only; never raw keys).
    SlotUnlockHud,
    /// Renders all key-value entries published to a custom Bus namespace (`custom/<namespace>`).
    SlotChannelView {
        namespace: String,
        #[serde(default)]
        key_filter: Option<String>,
        #[serde(default)]
        title: Option<String>,
        #[serde(default = "default_channel_limit")]
        max_items: usize,
    },
    /// Renders all live entries in a custom Bus namespace (`custom/<namespace>/*`) as a
    /// multi-source card feed: `pinned: true` entries appear first in large hero style,
    /// followed by unpinned entries sorted by `updated_at` descending (never overwriting each other).
    SlotChannelFeed {
        namespace: String,
        #[serde(default)]
        key_filter: Option<String>,
        #[serde(default)]
        title: Option<String>,
        #[serde(default)]
        empty_text: Option<String>,
        #[serde(default = "default_channel_limit")]
        max_items: usize,
        #[serde(default = "default_feed_hero_size")]
        hero_size: f32,
        #[serde(default = "default_font_size")]
        item_size: f32,
    },
    /// Generic GPU-accelerated pixel-grid canvas bound to a `custom/<namespace>/<key>` channel
    /// carrying a serialized [`PixelFrame`]. Any plugin can use this for pixel pets, waveforms,
    /// mini-charts, or status animations.
    PixelCanvas {
        namespace: String,
        key: String,
        #[serde(default = "default_fill")]
        width: LayoutLength,
        #[serde(default = "default_pixel_height")]
        height: LayoutLength,
        /// Optional `ui_action` name dispatched to `namespace` plugin when clicked
        /// (active when the surface is not click-through).
        #[serde(default)]
        on_click_action: Option<String>,
    },
    /// Interactive button that dispatches a `ui_action` event back to `target_plugin`
    /// when clicked on a non-click-through surface.
    ActionButton {
        label: String,
        target_plugin: String,
        action: String,
        #[serde(default)]
        color: Option<ColorSpec>,
    },
    /// Viewport-aware zero-scroll Bento grid that automatically chooses column counts and
    /// proportions from live viewport aspect ratio (portrait / 16:9 / ultrawide) and
    /// folds excess tail tiles into a local Smart-Stack Carousel so nothing overflows off-screen.
    BentoGrid {
        #[serde(default = "default_bento_spacing")]
        spacing: f32,
        #[serde(default)]
        max_columns: Option<usize>,
        #[serde(default)]
        children: Vec<LayoutNode>,
    },
    /// Card-level local Smart-Stack Carousel that rotates through its children on a timer
    /// without forcing full-screen slides. Any card, plugin, or agent broadcast can use it.
    Carousel {
        #[serde(default = "default_carousel_interval")]
        interval_secs: u64,
        #[serde(default = "default_true")]
        show_indicator: bool,
        #[serde(default = "default_fill")]
        width: LayoutLength,
        #[serde(default)]
        height: LayoutLength,
        #[serde(default)]
        children: Vec<LayoutNode>,
    },
    /// GPU-accelerated glowing neon sparkline / area waveform chart bound either to static
    /// values or live numeric history published at `custom/<namespace>/<key>`.
    Sparkline {
        #[serde(default)]
        namespace: Option<String>,
        #[serde(default)]
        key: Option<String>,
        #[serde(default)]
        values: Vec<f32>,
        #[serde(default)]
        label: Option<String>,
        #[serde(default)]
        unit: Option<String>,
        #[serde(default)]
        color: Option<ColorSpec>,
        #[serde(default = "default_sparkline_height")]
        height: f32,
        #[serde(default = "default_true")]
        fill: bool,
    },
    /// Single-line cyberpunk scrolling marquee bar streaming entries from `custom/<namespace>/*`
    /// or templated static text — infinite horizontal density with zero vertical overflow.
    Ticker {
        #[serde(default)]
        namespace: Option<String>,
        #[serde(default)]
        key_filter: Option<String>,
        #[serde(default)]
        text: Option<String>,
        #[serde(default)]
        prefix: Option<String>,
        #[serde(default)]
        color: Option<ColorSpec>,
        #[serde(default = "default_ticker_speed")]
        speed_chars_per_sec: f32,
    },
    /// Zero-scroll monospace live terminal stream displaying the latest lines pushed onto
    /// `custom/<namespace>/*` with colored prefixes and a pulsing cursor.
    TerminalFeed {
        namespace: String,
        #[serde(default)]
        key_filter: Option<String>,
        #[serde(default)]
        title: Option<String>,
        #[serde(default = "default_terminal_lines")]
        max_lines: usize,
        #[serde(default)]
        accent: Option<ColorSpec>,
        #[serde(default)]
        empty_text: Option<String>,
    },
    /// Sandboxed Agent Live Stage: renders ephemeral declarative `LayoutNode` cards,
    /// milestone spotlights, waveforms, or live terminal streams published by background
    /// AI Agents onto `custom/<namespace>/*` (default `"stage"`), auto-rotating via
    /// local Smart-Stack Carousel when multiple agents broadcast simultaneously.
    SlotStage {
        #[serde(default = "default_stage_namespace")]
        namespace: String,
        #[serde(default)]
        key_filter: Option<String>,
        #[serde(default)]
        title: Option<String>,
        #[serde(default = "default_carousel_interval")]
        interval_secs: u64,
        #[serde(default)]
        empty_text: Option<String>,
    },
    /// Embed any registered composable `[[modules]]` fragment (e.g. `"away-notice:banner"` or
    /// `"busy-coder:stage"`) by ID inside a standalone layout, automatically applying optional
    /// `scope` overrides and wrapping it in an `Anchor { id, kind: "module" }` for spatial overlays.
    SlotModule {
        id: String,
        #[serde(default)]
        scope: Option<ModuleScope>,
    },
}

/// Typed pixel-grid frame published by plugins onto `custom/<namespace>/<key>`
/// and rendered natively on GPU by [`LayoutNode::PixelCanvas`].
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PixelFrame {
    pub width: u16,
    pub height: u16,
    /// Optional stage background color (`#RRGGBB` or `#RRGGBBAA`).
    #[serde(default)]
    pub bg: Option<String>,
    /// Mapping from single-character pixel glyph (e.g. `"g"`, `"c"`, `"w"`) to `#RRGGBB`/`#RRGGBBAA`.
    /// `.` and space are always treated as transparent.
    pub palette: BTreeMap<String, String>,
    /// Row-major pixel strings of length `width` (`height` rows).
    pub rows: Vec<String>,
}

fn default_pixel_height() -> LayoutLength {
    LayoutLength::Fixed(130.0)
}

fn default_card_padding() -> f32 {
    16.0
}
fn default_fill() -> LayoutLength {
    LayoutLength::Fill
}
fn default_one() -> f32 {
    1.0
}
fn default_font_size() -> f32 {
    14.0
}
fn default_bar_girth() -> f32 {
    8.0
}
fn default_clock_size() -> f32 {
    56.0
}
fn default_true() -> bool {
    true
}
fn default_log_limit() -> usize {
    16
}
fn default_channel_limit() -> usize {
    12
}
fn default_feed_hero_size() -> f32 {
    24.0
}
fn default_bento_spacing() -> f32 {
    16.0
}
fn default_carousel_interval() -> u64 {
    8
}
fn default_sparkline_height() -> f32 {
    72.0
}
fn default_ticker_speed() -> f32 {
    7.0
}
fn default_terminal_lines() -> usize {
    7
}
fn default_stage_namespace() -> String {
    "stage".into()
}

/// Layout candidate registered by either Veil built-ins or a plugin with `layout.provide`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct LayoutRegistration {
    /// Unique identifier, e.g. `builtin:lock-default` or `minimal-hud:lock`.
    pub id: String,
    /// Human-readable display name.
    pub name: String,
    /// Owning plugin ID (`"builtin"` for built-in defaults).
    pub provider: String,
    /// Target surface (`lock`, `hud`, `desktop`).
    pub surface: SurfaceKind,
    /// Preferred monitor role.
    #[serde(default)]
    pub monitor_role: MonitorRole,
    /// Declarative GPU layout tree.
    pub document: LayoutDocument,
}

/// Reusable composable surface module fragment registered by Veil built-ins or a
/// `layout.provide` plugin (e.g. `busy-coder:stage`), freely toggleable and reorderable
/// by the user across Lock, HUD, and Desktop surfaces.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ModuleRegistration {
    /// Unique identifier, e.g. `builtin:agents` or `busy-coder:stage`.
    pub id: String,
    /// Human-readable display name.
    pub name: String,
    /// Short one-line description shown in Control Center.
    #[serde(default)]
    pub description: String,
    /// Owning plugin ID (`"builtin"` for built-in modules).
    pub provider: String,
    /// Self-contained declarative GPU layout fragment (must be scroll-safe / `Shrink` height).
    pub node: LayoutNode,
}

/// Lightweight metadata summary of a composable module for Control Center & CLI.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ModuleSummaryDto {
    pub id: String,
    pub name: String,
    pub description: String,
    pub provider: String,
}

/// Rendered logical bounding box of a card, composable module, or reserved slot on a surface.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct AnchorRect {
    /// Stable identifier (e.g. `builtin:agents`, `away-notice:banner`, `builtin:clock`, `builtin:unlock_hud`).
    pub id: String,
    /// Semantic kind: `"module"`, `"card"`, `"slot"`, or `"reserved"`.
    pub kind: String,
    pub x: f32,
    pub y: f32,
    pub width: f32,
    pub height: f32,
}

/// Complete live layout geometry snapshot for a rendered surface window.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct SurfaceGeometryDto {
    pub surface: String,
    pub monitor: String,
    pub viewport_width: f32,
    pub viewport_height: f32,
    pub anchors: Vec<AnchorRect>,
}

/// Anchor alignment corner/edge used by `OverlaySpec::SpatialActor` and `SpatialActorCommand`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum AnchorAlign {
    Center,
    TopLeft,
    #[default]
    TopRight,
    BottomLeft,
    BottomRight,
    TopCenter,
}

/// Declarative event trigger rule usable by zero-code `OverlaySpec::SpatialActor` plugins.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ActorEventRule {
    /// Generic trigger expression evaluated by the Veil overlay engine:
    /// - `"agent_attention"` — any agent in `std/agents` is `waiting_attention`
    /// - `"agent_failed"` — any agent in `std/agents` is `failed`
    /// - `"agent_done"` — an agent entered `done` within `active_secs`
    /// - `"channel:<namespace>"` — any entry in `custom/<namespace>/*` updated within `active_secs`
    /// - `"channel:<namespace>/<key>"` — specific `custom/<namespace>/<key>` updated within `active_secs`
    pub when: String,
    /// Target `AnchorBox` ID (comma-separated fallback IDs supported, e.g. `"away-notice:banner,builtin:clock"`).
    pub target_anchor: String,
    #[serde(default)]
    pub align: AnchorAlign,
    #[serde(default)]
    pub offset: [f32; 2],
    /// Pose while reacting (`"idle"`, `"move"`, `"tap"`). `"tap"` emits ripples + `tap_frame`.
    #[serde(default = "default_tap_pose")]
    pub pose: String,
    /// Optional short floating micro-badge shown near the sprite (truncated to 28 chars).
    #[serde(default)]
    pub bubble: Option<String>,
    /// How long a channel/`agent_done` trigger remains active in seconds (default `20`).
    #[serde(default = "default_rule_active_secs")]
    pub active_secs: u64,
    /// Higher priority wins when multiple rules match simultaneously.
    #[serde(default)]
    pub priority: i32,
}

/// Bus director payload published to `custom/<actor_namespace>/<actor_key>` by any process plugin,
/// CLI command, or AI Agent to steer a `SpatialActor` overlay with zero 60fps IPC spam.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct SpatialActorCommand {
    /// Semantic target `AnchorBox` ID (supports comma-separated fallback list).
    #[serde(default)]
    pub target_anchor: Option<String>,
    /// Optional explicit logical viewport X coordinate (used if `target_anchor` is absent/missing).
    #[serde(default)]
    pub x: Option<f32>,
    /// Optional explicit logical viewport Y coordinate (used if `target_anchor` is absent/missing).
    #[serde(default)]
    pub y: Option<f32>,
    #[serde(default)]
    pub align: AnchorAlign,
    #[serde(default)]
    pub offset: [f32; 2],
    /// Optional pose (`"idle"`, `"move"`, `"tap"` / `"pressed"`).
    #[serde(default)]
    pub pose: Option<String>,
    /// Highlight the target anchor's exact `AnchorBox` border with `glow_color`.
    #[serde(default = "default_true_overlay")]
    pub glow_target: bool,
    /// Optional short floating micro-badge next to the sprite (truncated to 28 chars).
    #[serde(default)]
    pub bubble: Option<String>,
    /// Optional one-shot live `PixelFrame` override (still bounded to `<= 64x64`).
    #[serde(default)]
    pub frame: Option<PixelFrame>,
}

/// Declarative full-screen transparent overlay specification orthogonal to `[[layouts]]` and `[[modules]]`.
/// Rendered above surface cards and strictly respecting the `builtin:unlock_hud` reserved safe zone.
#[allow(clippy::large_enum_variant)]
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum OverlaySpec {
    /// Zero-latency 60fps GPU pointer companion sprite with click-press animation, fading trail stamps,
    /// and spatial card-hover / card-click interaction driven by live `AnchorRect` geometry.
    PointerSprite {
        /// Default resting sprite (`PixelFrame`).
        idle_frame: PixelFrame,
        /// Optional sprite shown while primary mouse button is pressed (falls back to `idle_frame`).
        #[serde(default)]
        pressed_frame: Option<PixelFrame>,
        /// Optional sprite stamped along cursor motion & clicks, fading out smoothly.
        #[serde(default)]
        trail_frame: Option<PixelFrame>,
        /// Optional Bus channel `namespace` + `key` that can dynamically override `idle_frame` at runtime.
        #[serde(default)]
        dynamic_namespace: Option<String>,
        #[serde(default)]
        dynamic_key: Option<String>,
        /// Pixel scale multiplier (default `3.0`).
        #[serde(default = "default_overlay_scale")]
        scale: f32,
        /// Sprite hotspot offset in sprite pixels `[x, y]` anchored to the pointer tip.
        #[serde(default)]
        hotspot: [f32; 2],
        /// Trail fade lifetime in ms (`0` disables trail; default `950`).
        #[serde(default = "default_trail_ttl_ms")]
        trail_ttl_ms: u64,
        /// Minimum travel distance in px before dropping a new trail stamp (default `54.0`).
        #[serde(default = "default_trail_spacing_px")]
        trail_spacing_px: f32,
        /// Highlight the exact hovered card/module's `AnchorRect` border with a soft reactive glow.
        #[serde(default = "default_true_overlay")]
        hover_card_glow: bool,
        /// Accent color for card-hover glow & click ripples.
        #[serde(default)]
        glow_color: Option<ColorSpec>,
        /// Emit an expanding ring ripple on mouse click.
        #[serde(default = "default_true_overlay")]
        click_ripple: bool,
    },
    /// Event-driven or Bus-directed full-screen spatial actor that glides smoothly between live
    /// `AnchorBox` card targets or explicit `(x, y)` coordinates at 60fps — completely independent
    /// of the OS mouse! Works in real Lock Screen, Safe Preview, and zero-input `veil capture lock`.
    SpatialActor {
        /// Default resting sprite (`PixelFrame`).
        idle_frame: PixelFrame,
        /// Optional sprite shown while gliding toward a target (falls back to `idle_frame`).
        #[serde(default)]
        move_frame: Option<PixelFrame>,
        /// Optional sprite shown when tapping/reacting at a target card (falls back to `idle_frame`).
        #[serde(default)]
        tap_frame: Option<PixelFrame>,
        /// Optional trail sprite stamped along the actor's movement path, fading out smoothly.
        #[serde(default)]
        trail_frame: Option<PixelFrame>,
        /// Optional Bus channel (`custom/<actor_namespace>/<actor_key>`) accepting `SpatialActorCommand`
        /// JSON overrides from any process plugin, CLI, or AI Agent (highest priority).
        #[serde(default)]
        actor_namespace: Option<String>,
        #[serde(default)]
        actor_key: Option<String>,
        /// Optional Bus channel for dynamic live `PixelFrame` animation override.
        #[serde(default)]
        dynamic_namespace: Option<String>,
        #[serde(default)]
        dynamic_key: Option<String>,
        /// Pixel scale multiplier (clamped `0.5..=8.0`, max `256px` drawn extent).
        #[serde(default = "default_overlay_scale")]
        scale: f32,
        /// Sprite hotspot offset in sprite pixels `[x, y]`.
        #[serde(default)]
        hotspot: [f32; 2],
        /// Smooth glide speed in logical pixels/sec (clamped `40..=1200`, default `320`).
        #[serde(default = "default_actor_speed")]
        speed_px_per_sec: f32,
        /// Autonomously patrol non-reserved anchored cards when no rule/director command is active.
        #[serde(default = "default_true_overlay")]
        idle_wander: bool,
        /// Seconds between autonomous idle wander target switches (`3..=60`, default `7`).
        #[serde(default = "default_wander_interval")]
        wander_interval_secs: u64,
        /// Trail fade lifetime in ms (`0` disables trail; clamped `<= 5000`).
        #[serde(default = "default_trail_ttl_ms")]
        trail_ttl_ms: u64,
        /// Minimum travel distance in px before dropping a trail stamp.
        #[serde(default = "default_trail_spacing_px")]
        trail_spacing_px: f32,
        /// Highlight the actor's target card `AnchorRect` border with `glow_color`.
        #[serde(default = "default_true_overlay")]
        target_card_glow: bool,
        /// Accent color for target-card glow, tap ripples, and speech bubble border.
        #[serde(default)]
        glow_color: Option<ColorSpec>,
        /// Emit expanding ripple rings when performing `"tap"` pose at a target card.
        #[serde(default = "default_true_overlay")]
        tap_ripple: bool,
        /// Optional declarative event rules evaluated in priority order (capped at 16 rules).
        #[serde(default)]
        rules: Vec<ActorEventRule>,
    },
    /// Spatial halo / border highlight targeting specific anchor IDs (or whichever card is hovered).
    AnchorHalo {
        #[serde(default)]
        anchor_ids: Vec<String>,
        #[serde(default)]
        color: Option<ColorSpec>,
        #[serde(default = "default_halo_thickness")]
        thickness: f32,
        #[serde(default = "default_true_overlay")]
        pulse: bool,
    },
}

/// Full-screen overlay registered by a `layout.provide` plugin via `[[overlays]]` in `plugin.toml`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct OverlayRegistration {
    /// Unique identifier, e.g. `cat-paw:cursor`.
    pub id: String,
    pub name: String,
    #[serde(default)]
    pub description: String,
    pub provider: String,
    #[serde(default = "default_lock_surface")]
    pub surface: SurfaceKind,
    pub spec: OverlaySpec,
}

/// Lightweight metadata summary of a registered overlay for Control Center, CLI & HTTP API.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct OverlaySummaryDto {
    pub id: String,
    pub name: String,
    pub description: String,
    pub provider: String,
    pub surface: SurfaceKind,
}

fn default_anchor_kind() -> String {
    "card".into()
}

fn default_tap_pose() -> String {
    "tap".into()
}

fn default_rule_active_secs() -> u64 {
    20
}

fn default_actor_speed() -> f32 {
    320.0
}

fn default_wander_interval() -> u64 {
    7
}

fn default_overlay_scale() -> f32 {
    3.0
}

fn default_trail_ttl_ms() -> u64 {
    950
}

fn default_trail_spacing_px() -> f32 {
    54.0
}

fn default_halo_thickness() -> f32 {
    2.0
}

fn default_true_overlay() -> bool {
    true
}

fn default_lock_surface() -> SurfaceKind {
    SurfaceKind::Lock
}

impl LayoutDocument {
    /// Returns true if any node in the tree includes `LayoutNode::SlotUnlockHud`.
    pub fn contains_unlock_hud(&self) -> bool {
        node_contains_unlock_hud(&self.root)
    }
}

fn node_contains_unlock_hud(node: &LayoutNode) -> bool {
    match node {
        LayoutNode::SlotUnlockHud => true,
        LayoutNode::Column { children, .. }
        | LayoutNode::Row { children, .. }
        | LayoutNode::BentoGrid { children, .. }
        | LayoutNode::Carousel { children, .. } => children.iter().any(node_contains_unlock_hud),
        LayoutNode::Card { child, .. }
        | LayoutNode::Scroll { child, .. }
        | LayoutNode::Anchor { child, .. } => node_contains_unlock_hud(child),
        _ => false,
    }
}
