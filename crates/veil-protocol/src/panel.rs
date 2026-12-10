//! Unified multi-instance unlocked Panel schema, Z-order/visibility policies, and runtime DTOs.
//!
//! Veil models all unlocked windows under a single orthogonal `PanelSpec` abstraction
//! with dynamic Z-order, visibility lifecycles, and module-level `ModuleScope` routing.

use crate::layout::ModuleScope;
use serde::{Deserialize, Serialize};

/// OS Z-order layer for an unlocked Panel window.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PanelZOrder {
    /// Always-on-top floating layer (`HWND_TOPMOST`).
    #[default]
    Topmost,
    /// Standard Z-order window (`HWND_TOP` / `HWND_NOTOPMOST`).
    Normal,
    /// Bottom-most ambient layer behind normal windows (`HWND_BOTTOM`).
    Bottom,
}

impl PanelZOrder {
    pub fn label(self) -> &'static str {
        match self {
            Self::Topmost => "Topmost",
            Self::Normal => "Normal",
            Self::Bottom => "Bottom",
        }
    }

    pub fn as_str(self) -> &'static str {
        match self {
            Self::Topmost => "topmost",
            Self::Normal => "normal",
            Self::Bottom => "bottom",
        }
    }
}

/// Visibility lifecycle mode for a Panel instance.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PanelVisibility {
    /// Shown/hidden explicitly via `enabled` (Control Center, hotkey group, or CLI/ControlPanel).
    #[default]
    Manual,
    /// Always visible whenever Veil daemon is running and unlocked.
    Always,
    /// Hidden while idle; automatically appears whenever matching scoped Bus/agent activity arrives
    /// and hides again after `demote_after_secs` of quiet time.
    OnActivity,
}

impl PanelVisibility {
    pub fn label(self) -> &'static str {
        match self {
            Self::Manual => "Manual",
            Self::Always => "Always On",
            Self::OnActivity => "Auto on Activity",
        }
    }

    pub fn as_str(self) -> &'static str {
        match self {
            Self::Manual => "manual",
            Self::Always => "always",
            Self::OnActivity => "on_activity",
        }
    }
}

/// Declarative Bus/agent conditions that temporarily promote a Panel to `Topmost`
/// (and/or surface an `OnActivity` panel) without requiring any imperative plugin permissions.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PanelPromoteTrigger {
    /// Any matching agent is in `waiting_attention` status.
    Attention,
    /// Any matching agent is in `failed` status.
    Failed,
    /// Any matching stage/feed entry is marked `spotlight: true` or `pinned: true`.
    Spotlight,
    /// Any matching scoped agent/channel/widget item is present and active.
    AnyActivity,
}

impl PanelPromoteTrigger {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Attention => "attention",
            Self::Failed => "failed",
            Self::Spotlight => "spotlight",
            Self::AnyActivity => "any_activity",
        }
    }
}

/// Screen corner anchor used when explicit `x`/`y` coordinates have not been dragged/pinned yet.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PanelAnchor {
    TopLeft,
    #[default]
    TopRight,
    BottomLeft,
    BottomRight,
}

/// Ordered module entry inside a Panel (or Lock surface) with optional `slot_id` and `ModuleScope`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PanelModuleSpec {
    pub id: String,
    #[serde(default = "default_true_panel")]
    pub enabled: bool,
    /// Optional unique slot identifier when mounting the same module multiple times in one surface.
    #[serde(default)]
    pub slot_id: Option<String>,
    /// Optional fine-grained routing filter (`namespace`, `key_filter`, `agent_*`, `widget_*`, `title`).
    #[serde(default)]
    pub scope: ModuleScope,
}

impl PanelModuleSpec {
    pub fn new(id: impl Into<String>) -> Self {
        Self {
            id: id.into(),
            enabled: true,
            slot_id: None,
            scope: ModuleScope::default(),
        }
    }

    pub fn effective_slot_id(&self, ordinal: usize) -> String {
        if let Some(custom) = self
            .slot_id
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty())
        {
            return custom.to_string();
        }
        if ordinal == 0 {
            self.id.clone()
        } else {
            format!("{}#{}", self.id, ordinal + 1)
        }
    }
}

/// Canonical specification of one unlocked Panel instance.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct PanelSpec {
    pub id: String,
    pub title: String,
    pub enabled: bool,
    pub base_z: PanelZOrder,
    pub visibility: PanelVisibility,
    pub promote_on: Vec<PanelPromoteTrigger>,
    /// Seconds to keep temporary promotion or `OnActivity` visibility after activity subsides.
    pub demote_after_secs: u64,
    /// Optional dedicated global hotkey to toggle this specific panel (e.g. `"Ctrl+Alt+1"`).
    pub hotkey: Option<String>,
    /// Optional OS monitor device name (e.g. `\\.\DISPLAY2`); defaults to primary monitor.
    pub monitor: Option<String>,
    pub x: Option<i32>,
    pub y: Option<i32>,
    pub width: u32,
    pub height: u32,
    pub margin: i32,
    pub anchor: PanelAnchor,
    pub opacity: f32,
    pub click_through: bool,
    pub capture_excluded: bool,
    pub layout: String,
    pub modules: Vec<PanelModuleSpec>,
    /// Whether plugins holding user-granted `panel.control` may show/hide/move/re-layer this panel.
    pub allow_plugin_control: bool,
    /// Ephemeral runtime panel (not persisted to `config.toml`).
    pub ephemeral: bool,
    /// Optional auto-expiry lifetime in seconds for ephemeral panels.
    pub ttl_secs: Option<u64>,
}

impl Default for PanelSpec {
    fn default() -> Self {
        Self {
            id: "panel-1".into(),
            title: "Panel 1".into(),
            enabled: false,
            base_z: PanelZOrder::Topmost,
            visibility: PanelVisibility::Manual,
            promote_on: Vec::new(),
            demote_after_secs: 15,
            hotkey: None,
            monitor: None,
            x: None,
            y: None,
            width: 380,
            height: 390,
            margin: 24,
            anchor: PanelAnchor::TopRight,
            opacity: 0.94,
            click_through: true,
            capture_excluded: false,
            layout: "builtin:panel-default".into(),
            modules: vec![
                PanelModuleSpec::new("builtin:agents"),
                PanelModuleSpec::new("builtin:widgets"),
            ],
            allow_plugin_control: true,
            ephemeral: false,
            ttl_secs: None,
        }
    }
}

impl PanelSpec {
    /// Normalize ID, bounds, opacity, and defaults into safe ranges.
    pub fn normalized(mut self) -> Self {
        let clean_id: String = self
            .id
            .trim()
            .chars()
            .filter(|c| c.is_ascii_alphanumeric() || *c == '-' || *c == '_')
            .take(48)
            .collect();
        self.id = if clean_id.is_empty() {
            "panel".into()
        } else {
            clean_id.to_ascii_lowercase()
        };
        if self.title.trim().is_empty() {
            self.title = self.id.clone();
        }
        self.width = self.width.clamp(220, 2400);
        self.height = self.height.clamp(120, 1600);
        self.margin = self.margin.clamp(0, 240);
        self.opacity = if self.opacity.is_finite() {
            self.opacity.clamp(0.4, 1.0)
        } else {
            0.94
        };
        self.demote_after_secs = self.demote_after_secs.min(3600);
        self.hotkey = self
            .hotkey
            .map(|h| h.trim().to_string())
            .filter(|h| !h.is_empty());
        self.ttl_secs = self.ttl_secs.filter(|&s| s > 0).map(|s| s.min(86_400));
        if self.layout.trim().is_empty() {
            self.layout = "builtin:panel-default".into();
        }
        self
    }

    /// Create a clean composable Panel instance with sensible neutral defaults.
    pub fn new(id: impl Into<String>, title: impl Into<String>) -> Self {
        Self {
            id: id.into(),
            title: title.into(),
            enabled: true,
            base_z: PanelZOrder::Topmost,
            visibility: PanelVisibility::Manual,
            promote_on: Vec::new(),
            demote_after_secs: 15,
            hotkey: None,
            width: 390,
            height: 320,
            anchor: PanelAnchor::TopRight,
            opacity: 0.94,
            click_through: true,
            layout: "builtin:panel-default".into(),
            modules: vec![
                PanelModuleSpec::new("builtin:stage"),
                PanelModuleSpec::new("builtin:agents"),
            ],
            ..Self::default()
        }
        .normalized()
    }
}

/// Imperative runtime patch accepted by `IpcRequest::ControlPanel`.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct PanelControlPatch {
    pub enabled: Option<bool>,
    pub visible: Option<bool>,
    pub z_order: Option<PanelZOrder>,
    /// Optional duration in seconds for a temporary Z-order / visibility override before reverting.
    pub duration_secs: Option<u64>,
    pub x: Option<i32>,
    pub y: Option<i32>,
    pub width: Option<u32>,
    pub height: Option<u32>,
    pub opacity: Option<f32>,
    pub click_through: Option<bool>,
    pub capture_excluded: Option<bool>,
    pub title: Option<String>,
}

/// Live topology & runtime state snapshot of a Panel instance (returned by `ListPanels`
/// and published to kernel-owned read-only Bus channel `custom/veil/panels`).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct PanelRuntimeDto {
    pub spec: PanelSpec,
    pub visible: bool,
    pub effective_z: PanelZOrder,
    #[serde(default)]
    pub temporary_z_remaining_secs: Option<u64>,
    #[serde(default)]
    pub ttl_remaining_secs: Option<u64>,
    #[serde(default)]
    pub has_matching_activity: bool,
    #[serde(default)]
    pub editable: bool,
}

fn default_true_panel() -> bool {
    true
}
