//! Theme definitions and hot-reloadable TOML color tokens.

use serde::{Deserialize, Serialize};
use std::fs;
use std::path::Path;

/// RGBA color normalized to `[0.0, 1.0]`.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Rgba {
    pub r: f32,
    pub g: f32,
    pub b: f32,
    pub a: f32,
}

impl Rgba {
    pub const fn new(r: f32, g: f32, b: f32, a: f32) -> Self {
        Self { r, g, b, a }
    }

    pub fn with_alpha(self, a: f32) -> Self {
        Self {
            a: a.clamp(0.0, 1.0),
            ..self
        }
    }

    /// Parse `#RRGGBB` or `#RRGGBBAA` hex string.
    pub fn from_hex(hex: &str) -> Option<Self> {
        let s = hex.trim().strip_prefix('#').unwrap_or(hex.trim());
        match s.len() {
            6 => {
                let r = u8::from_str_radix(&s[0..2], 16).ok()?;
                let g = u8::from_str_radix(&s[2..4], 16).ok()?;
                let b = u8::from_str_radix(&s[4..6], 16).ok()?;
                Some(Self::new(
                    r as f32 / 255.0,
                    g as f32 / 255.0,
                    b as f32 / 255.0,
                    1.0,
                ))
            }
            8 => {
                let r = u8::from_str_radix(&s[0..2], 16).ok()?;
                let g = u8::from_str_radix(&s[2..4], 16).ok()?;
                let b = u8::from_str_radix(&s[4..6], 16).ok()?;
                let a = u8::from_str_radix(&s[6..8], 16).ok()?;
                Some(Self::new(
                    r as f32 / 255.0,
                    g as f32 / 255.0,
                    b as f32 / 255.0,
                    a as f32 / 255.0,
                ))
            }
            _ => None,
        }
    }
}

/// Customizable theme palette serialized as `theme.toml`.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct VeilTheme {
    pub name: String,
    pub bg_primary: String,
    pub bg_surface: String,
    pub bg_surface_elevated: String,
    pub border_subtle: String,
    pub text_primary: String,
    pub text_secondary: String,
    pub text_muted: String,
    pub accent: String,
    pub info: String,
    pub success: String,
    pub warn: String,
    pub danger: String,
    pub card_radius: f32,
}

impl Default for VeilTheme {
    fn default() -> Self {
        Self::obsidian()
    }
}

impl VeilTheme {
    /// Sleek obsidian dark theme (default).
    pub fn obsidian() -> Self {
        Self {
            name: "obsidian".into(),
            bg_primary: "#090B10".into(),
            bg_surface: "#111622".into(),
            bg_surface_elevated: "#182032".into(),
            border_subtle: "#26314A".into(),
            text_primary: "#F3F6FC".into(),
            text_secondary: "#A9B5CC".into(),
            text_muted: "#6B7894".into(),
            accent: "#60A5FA".into(),
            info: "#38BDF8".into(),
            success: "#34D399".into(),
            warn: "#FBBF24".into(),
            danger: "#F87171".into(),
            card_radius: 14.0,
        }
    }

    /// Deep midnight emerald/cyan aurora theme.
    pub fn aurora() -> Self {
        Self {
            name: "aurora".into(),
            bg_primary: "#061014".into(),
            bg_surface: "#0C1C22".into(),
            bg_surface_elevated: "#122932".into(),
            border_subtle: "#1E4250".into(),
            text_primary: "#ECFEFF".into(),
            text_secondary: "#94C5CE".into(),
            text_muted: "#5A8690".into(),
            accent: "#2DD4BF".into(),
            info: "#38BDF8".into(),
            success: "#4ADE80".into(),
            warn: "#FACC15".into(),
            danger: "#FB7185".into(),
            card_radius: 16.0,
        }
    }

    /// Warm amber terminal-inspired high-contrast theme.
    pub fn amber() -> Self {
        Self {
            name: "amber".into(),
            bg_primary: "#0D0A06".into(),
            bg_surface: "#17120B".into(),
            bg_surface_elevated: "#221A10".into(),
            border_subtle: "#3E2E1A".into(),
            text_primary: "#FEF3C7".into(),
            text_secondary: "#D6B783".into(),
            text_muted: "#8C7046".into(),
            accent: "#F59E0B".into(),
            info: "#FBBF24".into(),
            success: "#84CC16".into(),
            warn: "#FB923C".into(),
            danger: "#EF4444".into(),
            card_radius: 10.0,
        }
    }

    /// Crisp editorial daylight theme — airy alabaster canvas, pure white cards, sapphire cobalt accents.
    pub fn daylight() -> Self {
        Self {
            name: "daylight".into(),
            bg_primary: "#F4F6FA".into(),
            bg_surface: "#FFFFFF".into(),
            bg_surface_elevated: "#EDF1F8".into(),
            border_subtle: "#CBD5E1".into(),
            text_primary: "#0F172A".into(),
            text_secondary: "#475569".into(),
            text_muted: "#64748B".into(),
            accent: "#2563EB".into(),
            info: "#0284C7".into(),
            success: "#059669".into(),
            warn: "#D97706".into(),
            danger: "#DC2626".into(),
            card_radius: 14.0,
        }
    }

    /// Returns true when the theme's primary canvas is light (luminance > 0.55).
    pub fn is_light(&self) -> bool {
        let c = self.bg_primary_rgba();
        (0.299 * c.r + 0.587 * c.g + 0.114 * c.b) > 0.55
    }

    /// Resolve a preset name or custom TOML file path.
    pub fn resolve(spec: &str, default_theme_file: Option<&Path>) -> Self {
        match spec.to_ascii_lowercase().as_str() {
            "obsidian" => Self::obsidian(),
            "aurora" => Self::aurora(),
            "amber" => Self::amber(),
            "daylight" | "light" => Self::daylight(),
            _ => {
                let candidate = Path::new(spec);
                let path = if candidate.exists() {
                    Some(candidate)
                } else {
                    default_theme_file.filter(|p| p.exists())
                };
                if let Some(p) = path {
                    if let Ok(raw) = fs::read_to_string(p) {
                        if let Ok(parsed) = toml::from_str::<Self>(&raw) {
                            return parsed;
                        }
                    }
                }
                Self::obsidian()
            }
        }
    }

    pub fn color(&self, value: &str, fallback: Rgba) -> Rgba {
        Rgba::from_hex(value).unwrap_or(fallback)
    }

    pub fn bg_primary_rgba(&self) -> Rgba {
        self.color(&self.bg_primary, Rgba::new(0.035, 0.043, 0.063, 1.0))
    }

    pub fn bg_surface_rgba(&self) -> Rgba {
        self.color(&self.bg_surface, Rgba::new(0.067, 0.086, 0.133, 1.0))
    }

    pub fn bg_elevated_rgba(&self) -> Rgba {
        self.color(
            &self.bg_surface_elevated,
            Rgba::new(0.094, 0.125, 0.196, 1.0),
        )
    }

    pub fn border_rgba(&self) -> Rgba {
        self.color(&self.border_subtle, Rgba::new(0.149, 0.192, 0.29, 1.0))
    }

    pub fn text_primary_rgba(&self) -> Rgba {
        self.color(&self.text_primary, Rgba::new(0.95, 0.96, 0.99, 1.0))
    }

    pub fn text_secondary_rgba(&self) -> Rgba {
        self.color(&self.text_secondary, Rgba::new(0.66, 0.71, 0.80, 1.0))
    }

    pub fn text_muted_rgba(&self) -> Rgba {
        self.color(&self.text_muted, Rgba::new(0.42, 0.47, 0.58, 1.0))
    }

    pub fn accent_rgba(&self) -> Rgba {
        self.color(&self.accent, Rgba::new(0.376, 0.647, 0.98, 1.0))
    }

    pub fn info_rgba(&self) -> Rgba {
        self.color(&self.info, Rgba::new(0.22, 0.74, 0.97, 1.0))
    }

    pub fn success_rgba(&self) -> Rgba {
        self.color(&self.success, Rgba::new(0.20, 0.83, 0.60, 1.0))
    }

    pub fn warn_rgba(&self) -> Rgba {
        self.color(&self.warn, Rgba::new(0.98, 0.75, 0.14, 1.0))
    }

    pub fn danger_rgba(&self) -> Rgba {
        self.color(&self.danger, Rgba::new(0.97, 0.44, 0.44, 1.0))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn hex_parsing_works() {
        let c = Rgba::from_hex("#38BDF8").expect("valid");
        assert!((c.r - 0x38 as f32 / 255.0).abs() < 1e-5);
        assert!((c.a - 1.0).abs() < 1e-5);

        let c2 = Rgba::from_hex("#11223380").expect("valid alpha");
        assert!((c2.a - 0x80 as f32 / 255.0).abs() < 1e-5);
    }
}
