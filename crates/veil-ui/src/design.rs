//! Cohesive custom design system for Veil (Linear / Raycast / macOS dark aesthetic).
//! Provides unified typography, theme-aware color tokens, vector emblem, and styled
//! interactive controls (buttons with hover/press, recessed inputs, slim toggles, thin scrollbars).

use iced::alignment::{Horizontal, Vertical};
use iced::widget::canvas::{self, Canvas, Frame, Geometry, Path};
use iced::widget::{
    Row, button, container, row, scrollable, slider, space, stack, text, text_input, toggler,
};
use iced::{
    Alignment, Border, Color, Element, Font, Length, Padding, Point, Rectangle, Renderer, Shadow,
    Theme, Vector, font,
};
use veil_core::{Rgba, VeilTheme};
use veil_protocol::PluginPermission;

/// Embedded Inter v4.1 static weights (SIL OFL 1.1) for macOS & Linux.
/// Inter's OpenType vertical metrics are engineered with `top_gap == descent` (`+0.000em` drift),
/// eliminating the upward baseline bias of macOS `.SF NS` / `Helvetica` in `cosmic-text`.
#[cfg(not(target_os = "windows"))]
pub const INTER_LIGHT_TTF: &[u8] = include_bytes!("../assets/fonts/Inter-Light.ttf");
#[cfg(not(target_os = "windows"))]
pub const INTER_REGULAR_TTF: &[u8] = include_bytes!("../assets/fonts/Inter-Regular.ttf");
#[cfg(not(target_os = "windows"))]
pub const INTER_SEMIBOLD_TTF: &[u8] = include_bytes!("../assets/fonts/Inter-SemiBold.ttf");
#[cfg(not(target_os = "windows"))]
pub const INTER_BOLD_TTF: &[u8] = include_bytes!("../assets/fonts/Inter-Bold.ttf");

#[cfg(target_os = "windows")]
pub const FONT_UI: Font = Font::DEFAULT;
#[cfg(not(target_os = "windows"))]
pub const FONT_UI: Font = Font::with_name("Inter");

pub const FONT_LIGHT: Font = Font {
    weight: font::Weight::Light,
    ..FONT_UI
};

pub const FONT_SEMIBOLD: Font = Font {
    weight: font::Weight::Semibold,
    ..FONT_UI
};

pub const FONT_BOLD: Font = Font {
    weight: font::Weight::Bold,
    ..FONT_UI
};

#[cfg(target_os = "macos")]
pub const FONT_MONO: Font = Font::with_name("Menlo");
#[cfg(not(target_os = "macos"))]
pub const FONT_MONO: Font = Font::MONOSPACE;

pub const FONT_MONO_SEMIBOLD: Font = Font {
    weight: font::Weight::Semibold,
    ..FONT_MONO
};

/// Theme-derived concrete color tokens used across all windows and widgets.
#[derive(Debug, Clone, Copy)]
pub struct Palette {
    pub canvas: Color,
    pub sidebar: Color,
    pub surface: Color,
    pub elevated: Color,
    pub input_bg: Color,
    pub border: Color,
    pub border_subtle: Color,
    pub text: Color,
    pub text_secondary: Color,
    pub text_muted: Color,
    pub accent: Color,
    pub info: Color,
    pub success: Color,
    pub warn: Color,
    pub danger: Color,
    pub radius: f32,
    pub is_light: bool,
}

impl Palette {
    pub fn from_theme(theme: &VeilTheme) -> Self {
        let canvas = to_color(theme.bg_primary_rgba());
        let surface = to_color(theme.bg_surface_rgba());
        let elevated = to_color(theme.bg_elevated_rgba());
        let border = to_color(theme.border_rgba());
        let is_light = theme.is_light();

        Self {
            canvas,
            sidebar: if is_light {
                mix(canvas, elevated, 0.45)
            } else {
                mix(canvas, surface, 0.55)
            },
            surface,
            elevated,
            input_bg: if is_light {
                darken(canvas, 0.035)
            } else {
                darken(canvas, 0.15)
            },
            border,
            border_subtle: Color::from_rgba(
                border.r,
                border.g,
                border.b,
                if is_light { 0.72 } else { 0.45 },
            ),
            text: to_color(theme.text_primary_rgba()),
            text_secondary: to_color(theme.text_secondary_rgba()),
            text_muted: to_color(theme.text_muted_rgba()),
            accent: to_color(theme.accent_rgba()),
            info: to_color(theme.info_rgba()),
            success: to_color(theme.success_rgba()),
            warn: to_color(theme.warn_rgba()),
            danger: to_color(theme.danger_rgba()),
            radius: theme.card_radius,
            is_light,
        }
    }

    /// Optimal high-contrast foreground text color on top of `pal.accent`.
    pub fn on_accent(&self) -> Color {
        let luma = 0.299 * self.accent.r + 0.587 * self.accent.g + 0.114 * self.accent.b;
        if luma > 0.54 {
            Color::from_rgb(0.04, 0.06, 0.10)
        } else {
            Color::WHITE
        }
    }
}

pub fn to_color(rgba: Rgba) -> Color {
    Color::from_rgba(rgba.r, rgba.g, rgba.b, rgba.a)
}

pub fn with_alpha(c: Color, a: f32) -> Color {
    Color::from_rgba(c.r, c.g, c.b, a.clamp(0.0, 1.0))
}

pub fn mix(a: Color, b: Color, t: f32) -> Color {
    let t = t.clamp(0.0, 1.0);
    Color::from_rgba(
        a.r + (b.r - a.r) * t,
        a.g + (b.g - a.g) * t,
        a.b + (b.b - a.b) * t,
        a.a + (b.a - a.a) * t,
    )
}

pub fn lighten(c: Color, amount: f32) -> Color {
    mix(c, Color::WHITE, amount)
}

pub fn darken(c: Color, amount: f32) -> Color {
    mix(c, Color::BLACK, amount)
}

// ---- Crisp Vector Brand Emblem ----

struct VeilLogoProgram {
    accent: Color,
    info: Color,
}

impl<M> canvas::Program<M> for VeilLogoProgram {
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
        let cx = bounds.width / 2.0;
        let cy = bounds.height / 2.0;
        let r = (bounds.width.min(bounds.height) / 2.0) - 1.5;

        // Soft ambient glow halo
        let halo = Path::circle(Point::new(cx, cy), r);
        frame.fill(&halo, with_alpha(self.accent, 0.14));

        // Outer shield diamond
        let outer = Path::new(|p| {
            p.move_to(Point::new(cx, cy - r * 0.85));
            p.line_to(Point::new(cx + r * 0.82, cy));
            p.line_to(Point::new(cx, cy + r * 0.85));
            p.line_to(Point::new(cx - r * 0.82, cy));
            p.close();
        });
        frame.stroke(
            &outer,
            canvas::Stroke::default()
                .with_color(with_alpha(self.accent, 0.9))
                .with_width(1.6),
        );

        // Inner translucent veil crystal
        let inner = Path::new(|p| {
            p.move_to(Point::new(cx, cy - r * 0.48));
            p.line_to(Point::new(cx + r * 0.46, cy));
            p.line_to(Point::new(cx, cy + r * 0.48));
            p.line_to(Point::new(cx - r * 0.46, cy));
            p.close();
        });
        frame.fill(&inner, with_alpha(self.info, 0.85));

        vec![frame.into_geometry()]
    }
}

pub fn veil_logo<'a, M: 'a>(pal: Palette, size: f32) -> Element<'a, M> {
    Canvas::new(VeilLogoProgram {
        accent: pal.accent,
        info: pal.info,
    })
    .width(Length::Fixed(size))
    .height(Length::Fixed(size))
    .into()
}

/// Render Veil's unified obsidian squircle + faceted diamond crystal icon into raw RGBA8 bytes
/// (visually identical to `assets/veil.ico`) for window title bars, taskbar, and system tray.
pub fn build_app_icon_rgba(size: u32) -> Vec<u8> {
    build_tray_icon_rgba(size, false)
}

/// Render the Veil shield icon for system tray / Menu Bar.
/// When `locked` is true, renders a warm amber rim and a high-contrast amber status badge dot in
/// the bottom-right corner so Remote Desktop users can tell at a glance that Veil Lock is active.
pub fn build_tray_icon_rgba(size: u32, locked: bool) -> Vec<u8> {
    fn mix_f(a: f32, b: f32, t: f32) -> f32 {
        a + (b - a) * t.clamp(0.0, 1.0)
    }

    fn sample(nx: f32, ny: f32, locked: bool) -> [f32; 4] {
        if locked {
            // High-contrast bottom-right status badge (visible even at 16px in menu bar / RDP).
            let bd = (nx - 0.56).hypot(ny - 0.56);
            if bd <= 0.34 {
                // Bright amber core (#F59E0B) with subtle top highlight (#FCD34D).
                let hi = ((0.56 - ny) / 0.68 + 0.5).clamp(0.0, 1.0);
                return [
                    mix_f(245.0, 252.0, hi * 0.45),
                    mix_f(158.0, 211.0, hi * 0.45),
                    mix_f(11.0, 77.0, hi * 0.45),
                    255.0,
                ];
            }
            if bd <= 0.46 {
                // Dark cutout ring so the amber dot pops on both light and dark taskbars.
                return [11.0, 17.0, 32.0, 255.0];
            }
        }

        let r = 0.28_f32;
        let qx = nx.abs() - (0.90 - r);
        let qy = ny.abs() - (0.90 - r);
        let sd_box = qx.max(0.0).hypot(qy.max(0.0)) + qx.max(qy).min(0.0) - r;
        if sd_box > 0.0 {
            return [0.0, 0.0, 0.0, 0.0];
        }

        let grad = (ny + 1.0) * 0.5;
        let mut cr = mix_f(17.0, 9.0, grad);
        let mut cg = mix_f(26.0, 14.0, grad);
        let mut cb = mix_f(46.0, 26.0, grad);

        let glow_dist = nx.hypot(ny + 0.15);
        let glow = (-glow_dist * glow_dist * 2.8).exp() * 0.30;
        if locked {
            cr = mix_f(cr, 245.0, glow);
            cg = mix_f(cg, 158.0, glow);
            cb = mix_f(cb, 11.0, glow);
        } else {
            cr = mix_f(cr, 56.0, glow);
            cg = mix_f(cg, 189.0, glow);
            cb = mix_f(cb, 248.0, glow);
        }

        let rim_w = if locked { 0.085 } else { 0.045 };
        if sd_box > -rim_w {
            let rim_t = ((sd_box + rim_w) / rim_w).clamp(0.0, 1.0);
            if locked {
                cr = mix_f(cr, 245.0, 0.85 * rim_t);
                cg = mix_f(cg, 158.0, 0.85 * rim_t);
                cb = mix_f(cb, 11.0, 0.85 * rim_t);
            } else {
                cr = mix_f(cr, 96.0, 0.48 * rim_t);
                cg = mix_f(cg, 165.0, 0.48 * rim_t);
                cb = mix_f(cb, 250.0, 0.48 * rim_t);
            }
        }

        let d_outer = nx.abs() / 0.58 + ny.abs() / 0.64;
        if (0.84..=1.0).contains(&d_outer) {
            let st = (nx + 0.6) / 1.2;
            cr = mix_f(96.0, 56.0, st);
            cg = mix_f(165.0, 212.0, st);
            cb = mix_f(250.0, 248.0, st);
        } else if d_outer < 0.84 {
            cr = mix_f(cr, 59.0, 0.22);
            cg = mix_f(cg, 130.0, 0.22);
            cb = mix_f(cb, 246.0, 0.22);
        }

        let d_inner = nx.abs() / 0.32 + ny.abs() / 0.36;
        if d_inner <= 1.0 {
            let f = (ny + 0.36) / 0.72;
            if nx < 0.0 {
                cr = mix_f(186.0, 96.0, f);
                cg = mix_f(230.0, 195.0, f);
                cb = 255.0;
            } else {
                cr = mix_f(56.0, 37.0, f);
                cg = mix_f(189.0, 130.0, f);
                cb = mix_f(248.0, 246.0, f);
            }
        }

        [cr, cg, cb, 255.0]
    }

    let s = size as usize;
    let mut rgba = vec![0u8; s * s * 4];
    const SS: usize = 2;
    let n = (SS * SS) as f32;

    for y in 0..s {
        for x in 0..s {
            let mut acc = [0.0f32; 4];
            for sy in 0..SS {
                for sx in 0..SS {
                    let nx = ((x as f32 + (sx as f32 + 0.5) / SS as f32) / s as f32) * 2.0 - 1.0;
                    let ny = ((y as f32 + (sy as f32 + 0.5) / SS as f32) / s as f32) * 2.0 - 1.0;
                    let p = sample(nx, ny, locked);
                    let a = p[3] / 255.0;
                    acc[0] += p[0] * a;
                    acc[1] += p[1] * a;
                    acc[2] += p[2] * a;
                    acc[3] += p[3];
                }
            }
            let alpha = acc[3] / n;
            let idx = (y * s + x) * 4;
            if alpha > 0.5 {
                let inv = 255.0 / alpha;
                rgba[idx] = ((acc[0] / n) * inv).clamp(0.0, 255.0).round() as u8;
                rgba[idx + 1] = ((acc[1] / n) * inv).clamp(0.0, 255.0).round() as u8;
                rgba[idx + 2] = ((acc[2] / n) * inv).clamp(0.0, 255.0).round() as u8;
                rgba[idx + 3] = alpha.clamp(0.0, 255.0).round() as u8;
            }
        }
    }
    rgba
}

// ---- Visual Primitives ----

/// Glowing status indicator dot.
pub fn status_dot<'a, M: 'a>(color: Color, size: f32) -> Element<'a, M> {
    container(space().width(size).height(size))
        .style(move |_| container::Style {
            background: Some(color.into()),
            border: Border {
                color: with_alpha(color, 0.35),
                width: 2.0,
                radius: 999.0.into(),
            },
            shadow: Shadow {
                color: with_alpha(color, 0.45),
                offset: Vector::new(0.0, 0.0),
                blur_radius: 6.0,
            },
            ..Default::default()
        })
        .into()
}

/// Sleek status pill badge with translucent tinted backdrop.
pub fn badge<'a, M: 'a>(label: impl Into<String>, color: Color) -> Element<'a, M> {
    let bg = with_alpha(color, 0.13);
    let border = with_alpha(color, 0.38);
    container(
        text(label.into())
            .size(11)
            .font(FONT_SEMIBOLD)
            .color(color)
            .line_height(text::LineHeight::Relative(1.15))
            .align_y(iced::alignment::Vertical::Center)
            .wrapping(text::Wrapping::None),
    )
    .align_y(Alignment::Center)
    .padding(Padding::from([3, 9]))
    .style(move |_| container::Style {
        background: Some(bg.into()),
        border: Border {
            color: border,
            width: 1.0,
            radius: 999.0.into(),
        },
        ..Default::default()
    })
    .into()
}

/// Neutral subtle chip for tags, permissions, or metadata.
pub fn chip<'a, M: 'a>(label: impl Into<String>, pal: Palette) -> Element<'a, M> {
    container(
        text(label.into())
            .size(11)
            .font(FONT_MONO)
            .color(pal.text_secondary)
            .line_height(text::LineHeight::Relative(1.15))
            .align_y(iced::alignment::Vertical::Center)
            .wrapping(text::Wrapping::None),
    )
    .align_y(Alignment::Center)
    .padding(Padding::from([3, 8]))
    .style(move |_| container::Style {
        background: Some(with_alpha(pal.elevated, 0.9).into()),
        border: Border {
            color: pal.border_subtle,
            width: 1.0,
            radius: 6.0.into(),
        },
        ..Default::default()
    })
    .into()
}

/// Render a hotkey string like `"Ctrl+Alt+H"` as sleek keyboard keycaps (`[Ctrl] [Alt] [H]`).
pub fn hotkey_keycaps<'a, M: 'a>(spec: &str, pal: Palette) -> Element<'a, M> {
    let mut r = Row::new().spacing(4).align_y(Alignment::Center);
    for part in spec.split('+').map(str::trim).filter(|s| !s.is_empty()) {
        let cap = container(
            text(part.to_string())
                .size(11)
                .font(FONT_MONO_SEMIBOLD)
                .color(pal.text)
                .line_height(text::LineHeight::Relative(1.15))
                .align_y(iced::alignment::Vertical::Center)
                .wrapping(text::Wrapping::None),
        )
        .align_y(Alignment::Center)
        .padding(Padding::from([2, 7]))
        .style(move |_| container::Style {
            background: Some(pal.elevated.into()),
            border: Border {
                color: pal.border,
                width: 1.0,
                radius: 5.0.into(),
            },
            shadow: Shadow {
                color: with_alpha(Color::BLACK, if pal.is_light { 0.10 } else { 0.45 }),
                offset: Vector::new(0.0, 1.5),
                blur_radius: 0.0,
            },
            ..Default::default()
        });
        r = r.push(cap);
    }
    r.into()
}

/// Human-friendly label for a plugin permission (no raw Rust Debug strings!).
pub fn human_permission_label(perm: PluginPermission) -> (&'static str, &'static str) {
    match perm {
        PluginPermission::BusPublish => ("Bus Publish", "info"),
        PluginPermission::BusSubscribe => ("Bus Subscribe", "accent"),
        PluginPermission::LayoutProvide => ("Layout Provider", "success"),
        PluginPermission::ThemeProvide => ("Theme Provider", "accent"),
        PluginPermission::SessionLock => ("Can Lock", "warn"),
        PluginPermission::KeepAwake => ("Keep Awake", "warn"),
        PluginPermission::DisplayWake => ("Display Wake", "info"),
        PluginPermission::PanelControl => ("Panel Control", "warn"),
        PluginPermission::PanelManage => ("Panel Manage", "warn"),
    }
}

pub fn permission_chip<'a, M: 'a>(perm: PluginPermission, pal: Palette) -> Element<'a, M> {
    let (label, tone) = human_permission_label(perm);
    let col = match tone {
        "info" => pal.info,
        "success" => pal.success,
        "warn" => pal.warn,
        _ => pal.accent,
    };
    badge(label, col)
}

/// Subtle horizontal hairline divider.
pub fn hairline<'a, M: 'a>(pal: Palette) -> Element<'a, M> {
    container(space())
        .width(Length::Fill)
        .height(Length::Fixed(1.0))
        .style(move |_| container::Style {
            background: Some(pal.border_subtle.into()),
            ..Default::default()
        })
        .into()
}

/// Shared ambient elevation shadow for Control Center cards and stat tiles.
pub fn card_shadow(pal: Palette) -> Shadow {
    Shadow {
        color: with_alpha(Color::BLACK, if pal.is_light { 0.08 } else { 0.28 }),
        offset: Vector::new(0.0, 4.0),
        blur_radius: if pal.is_light { 12.0 } else { 14.0 },
    }
}

/// Elevated surface container with crisp hairline border and subtle ambient shadow.
pub fn card<'a, M: 'a>(content: Element<'a, M>, pal: Palette, padding: f32) -> Element<'a, M> {
    container(content)
        .padding(padding)
        .width(Length::Fill)
        .style(move |_| container::Style {
            background: Some(pal.surface.into()),
            border: Border {
                color: pal.border_subtle,
                width: 1.0,
                radius: pal.radius.into(),
            },
            shadow: card_shadow(pal),
            ..Default::default()
        })
        .into()
}

// ---- Interactive Styled Widgets (with real Hover / Active / Focus states) ----

pub enum ButtonTone {
    Primary,
    Secondary,
    Ghost,
    Tinted(Color),
    Danger,
}

pub fn styled_button<'a, M: Clone + 'a>(
    label: impl Into<String>,
    tone: ButtonTone,
    pal: Palette,
    on_press: M,
) -> Element<'a, M> {
    let text_col = match tone {
        ButtonTone::Primary => pal.on_accent(),
        ButtonTone::Secondary => pal.text,
        ButtonTone::Ghost => pal.text_secondary,
        ButtonTone::Tinted(col) => col,
        ButtonTone::Danger => pal.danger,
    };

    button(
        container(
            text(label.into())
                .size(13)
                .font(FONT_SEMIBOLD)
                .color(text_col)
                .line_height(text::LineHeight::Relative(1.15))
                .align_y(iced::alignment::Vertical::Center)
                .wrapping(text::Wrapping::None),
        )
        .align_y(Alignment::Center),
    )
    .padding(Padding::from([8, 14]))
    .style(move |_theme, status| button_style(&tone, pal, status))
    .on_press(on_press)
    .into()
}

fn button_style(tone: &ButtonTone, pal: Palette, status: button::Status) -> button::Style {
    let (base_bg, hover_bg, press_bg, base_border, hover_border, text_col) = match *tone {
        ButtonTone::Primary => (
            pal.accent,
            if pal.is_light {
                darken(pal.accent, 0.08)
            } else {
                lighten(pal.accent, 0.12)
            },
            darken(pal.accent, 0.15),
            pal.accent,
            if pal.is_light {
                darken(pal.accent, 0.10)
            } else {
                lighten(pal.accent, 0.15)
            },
            pal.on_accent(),
        ),
        ButtonTone::Secondary => (
            pal.elevated,
            if pal.is_light {
                darken(pal.elevated, 0.045)
            } else {
                lighten(pal.elevated, 0.07)
            },
            darken(pal.elevated, 0.08),
            pal.border_subtle,
            pal.border,
            pal.text,
        ),
        ButtonTone::Ghost => (
            Color::TRANSPARENT,
            with_alpha(pal.elevated, 0.75),
            with_alpha(pal.elevated, 0.95),
            Color::TRANSPARENT,
            pal.border_subtle,
            pal.text_secondary,
        ),
        ButtonTone::Tinted(col) => (
            with_alpha(col, 0.14),
            with_alpha(col, 0.24),
            with_alpha(col, 0.30),
            with_alpha(col, 0.40),
            with_alpha(col, 0.72),
            col,
        ),
        ButtonTone::Danger => (
            with_alpha(pal.danger, 0.14),
            with_alpha(pal.danger, 0.25),
            with_alpha(pal.danger, 0.34),
            with_alpha(pal.danger, 0.45),
            pal.danger,
            pal.danger,
        ),
    };

    let (bg, border) = match status {
        button::Status::Active => (base_bg, base_border),
        button::Status::Hovered => (hover_bg, hover_border),
        button::Status::Pressed => (press_bg, hover_border),
        button::Status::Disabled => (with_alpha(base_bg, 0.4), with_alpha(base_border, 0.3)),
    };

    button::Style {
        background: Some(bg.into()),
        text_color: text_col,
        border: Border {
            color: border,
            width: 1.0,
            radius: 9.0.into(),
        },
        ..Default::default()
    }
}

/// Custom recessed dark text input matching Veil's theme with glowing focus border.
pub fn styled_input<'a, M: Clone + 'a>(
    placeholder: &str,
    value: &str,
    pal: Palette,
    secure: bool,
    on_input: impl Fn(String) -> M + 'a,
) -> Element<'a, M> {
    text_input(placeholder, value)
        .secure(secure)
        .padding(Padding::from([10, 14]))
        .size(13)
        .font(if secure { FONT_MONO } else { FONT_UI })
        .style(move |_theme, status| {
            let (bg, border_col, border_w) = match status {
                text_input::Status::Active => (pal.input_bg, pal.border_subtle, 1.0),
                text_input::Status::Hovered => (
                    if pal.is_light {
                        darken(pal.input_bg, 0.02)
                    } else {
                        lighten(pal.input_bg, 0.02)
                    },
                    pal.border,
                    1.0,
                ),
                text_input::Status::Focused { .. } => (
                    if pal.is_light {
                        pal.surface
                    } else {
                        lighten(pal.input_bg, 0.03)
                    },
                    with_alpha(pal.accent, 0.85),
                    1.5,
                ),
                text_input::Status::Disabled => {
                    (with_alpha(pal.input_bg, 0.5), pal.border_subtle, 1.0)
                }
            };
            text_input::Style {
                background: bg.into(),
                border: Border {
                    color: border_col,
                    width: border_w,
                    radius: 9.0.into(),
                },
                icon: pal.text_muted,
                placeholder: pal.text_muted,
                value: pal.text,
                selection: with_alpha(pal.accent, 0.32),
            }
        })
        .on_input(on_input)
        .into()
}

fn password_visibility_button<'a, M: Clone + 'a>(
    pal: Palette,
    visible: bool,
    on_toggle: M,
) -> Element<'a, M> {
    let icon_color = if visible { pal.accent } else { pal.text_muted };
    let hover_bg = if pal.is_light {
        Color::from_rgba(0.0, 0.0, 0.0, 0.06)
    } else {
        Color::from_rgba(1.0, 1.0, 1.0, 0.08)
    };
    let btn = button(
        container(eye_icon(icon_color, 16.0, visible))
            .width(Length::Fixed(24.0))
            .height(Length::Fixed(24.0))
            .align_x(Horizontal::Center)
            .align_y(Vertical::Center),
    )
    .padding(0)
    .style(move |_theme, status| button::Style {
        background: match status {
            button::Status::Hovered | button::Status::Pressed => Some(hover_bg.into()),
            _ => None,
        },
        text_color: icon_color,
        border: Border {
            color: Color::TRANSPARENT,
            width: 0.0,
            radius: 6.0.into(),
        },
        shadow: Shadow::default(),
        snap: true,
    })
    .on_press(on_toggle);

    container(btn)
        .width(Length::Fill)
        .height(Length::Fill)
        .align_x(Horizontal::Right)
        .align_y(Vertical::Center)
        .padding(Padding {
            top: 0.0,
            right: 7.0,
            bottom: 0.0,
            left: 0.0,
        })
        .into()
}

fn input_box_style(pal: Palette, status: text_input::Status) -> text_input::Style {
    let (bg, border_col, border_w) = match status {
        text_input::Status::Active => (pal.input_bg, pal.border_subtle, 1.0),
        text_input::Status::Hovered => (
            if pal.is_light {
                darken(pal.input_bg, 0.02)
            } else {
                lighten(pal.input_bg, 0.02)
            },
            pal.border,
            1.0,
        ),
        text_input::Status::Focused { .. } => (
            if pal.is_light {
                pal.surface
            } else {
                lighten(pal.input_bg, 0.03)
            },
            with_alpha(pal.accent, 0.85),
            1.5,
        ),
        text_input::Status::Disabled => (with_alpha(pal.input_bg, 0.5), pal.border_subtle, 1.0),
    };
    text_input::Style {
        background: bg.into(),
        border: Border {
            color: border_col,
            width: border_w,
            radius: 9.0.into(),
        },
        icon: pal.text_muted,
        placeholder: pal.text_muted,
        value: pal.text,
        selection: with_alpha(pal.accent, 0.32),
    }
}

/// Recessed password input with an integrated trailing show/hide eye toggle button.
pub fn styled_password_input<'a, M: Clone + 'a>(
    placeholder: &str,
    value: &str,
    pal: Palette,
    visible: bool,
    on_input: impl Fn(String) -> M + 'a,
    on_toggle_visible: M,
) -> Element<'a, M> {
    let field = text_input(placeholder, value)
        .secure(!visible)
        .padding(Padding {
            top: 10.0,
            right: 38.0,
            bottom: 10.0,
            left: 14.0,
        })
        .size(13)
        .font(FONT_MONO)
        .width(Length::Fill)
        .style(move |_theme, status| input_box_style(pal, status))
        .on_input(on_input);

    stack![
        field,
        password_visibility_button(pal, visible, on_toggle_visible)
    ]
    .width(Length::Fill)
    .into()
}

/// Recessed password input with explicit focus ID, Enter-to-submit, and trailing eye toggle.
#[allow(clippy::too_many_arguments)]
pub fn styled_submit_password_input<'a, M: Clone + 'a>(
    id: iced::widget::Id,
    placeholder: &str,
    value: &str,
    pal: Palette,
    visible: bool,
    on_input: impl Fn(String) -> M + 'a,
    on_submit: M,
    on_toggle_visible: M,
) -> Element<'a, M> {
    let field = text_input(placeholder, value)
        .id(id)
        .secure(!visible)
        .padding(Padding {
            top: 10.0,
            right: 38.0,
            bottom: 10.0,
            left: 14.0,
        })
        .size(13)
        .font(FONT_MONO)
        .width(Length::Fill)
        .style(move |_theme, status| input_box_style(pal, status))
        .on_input(on_input)
        .on_submit(on_submit);

    stack![
        field,
        password_visibility_button(pal, visible, on_toggle_visible)
    ]
    .width(Length::Fill)
    .into()
}

/// Custom recessed dark text input with explicit focus ID and Enter-to-submit support.
pub fn styled_submit_input<'a, M: Clone + 'a>(
    id: iced::widget::Id,
    placeholder: &str,
    value: &str,
    pal: Palette,
    secure: bool,
    on_input: impl Fn(String) -> M + 'a,
    on_submit: M,
) -> Element<'a, M> {
    text_input(placeholder, value)
        .id(id)
        .secure(secure)
        .padding(Padding::from([10, 14]))
        .size(13)
        .font(if secure { FONT_MONO } else { FONT_UI })
        .style(move |_theme, status| {
            let (bg, border_col, border_w) = match status {
                text_input::Status::Active => (pal.input_bg, pal.border_subtle, 1.0),
                text_input::Status::Hovered => (
                    if pal.is_light {
                        darken(pal.input_bg, 0.02)
                    } else {
                        lighten(pal.input_bg, 0.02)
                    },
                    pal.border,
                    1.0,
                ),
                text_input::Status::Focused { .. } => (
                    if pal.is_light {
                        pal.surface
                    } else {
                        lighten(pal.input_bg, 0.03)
                    },
                    with_alpha(pal.accent, 0.85),
                    1.5,
                ),
                text_input::Status::Disabled => {
                    (with_alpha(pal.input_bg, 0.5), pal.border_subtle, 1.0)
                }
            };
            text_input::Style {
                background: bg.into(),
                border: Border {
                    color: border_col,
                    width: border_w,
                    radius: 9.0.into(),
                },
                icon: pal.text_muted,
                placeholder: pal.text_muted,
                value: pal.text,
                selection: with_alpha(pal.accent, 0.32),
            }
        })
        .on_input(on_input)
        .on_submit(on_submit)
        .into()
}

/// Custom slim pill toggler matching Veil's obsidian/aurora/amber palette.
pub fn styled_toggler<'a, M: 'a>(
    is_checked: bool,
    pal: Palette,
    on_toggle: impl Fn(bool) -> M + 'a,
) -> Element<'a, M> {
    toggler(is_checked)
        .size(20.0)
        .on_toggle(on_toggle)
        .style(move |_theme, status| {
            let (bg, border, fg) = match status {
                toggler::Status::Active { is_toggled } => {
                    if is_toggled {
                        (pal.accent, pal.accent, Color::WHITE)
                    } else if pal.is_light {
                        (pal.border, pal.border, Color::WHITE)
                    } else {
                        (pal.input_bg, pal.border, pal.text_secondary)
                    }
                }
                toggler::Status::Hovered { is_toggled } => {
                    if is_toggled {
                        (
                            if pal.is_light {
                                darken(pal.accent, 0.08)
                            } else {
                                lighten(pal.accent, 0.1)
                            },
                            if pal.is_light {
                                darken(pal.accent, 0.10)
                            } else {
                                lighten(pal.accent, 0.15)
                            },
                            Color::WHITE,
                        )
                    } else if pal.is_light {
                        (
                            darken(pal.border, 0.08),
                            darken(pal.border, 0.12),
                            Color::WHITE,
                        )
                    } else {
                        (
                            lighten(pal.input_bg, 0.06),
                            lighten(pal.border, 0.15),
                            pal.text,
                        )
                    }
                }
                toggler::Status::Disabled { is_toggled } => {
                    if is_toggled {
                        (
                            with_alpha(pal.accent, 0.4),
                            pal.border_subtle,
                            pal.text_muted,
                        )
                    } else {
                        (
                            with_alpha(pal.input_bg, 0.5),
                            pal.border_subtle,
                            pal.text_muted,
                        )
                    }
                }
            };

            toggler::Style {
                background: bg.into(),
                background_border_width: 1.0,
                background_border_color: border,
                foreground: fg.into(),
                foreground_border_width: 0.0,
                foreground_border_color: Color::TRANSPARENT,
                text_color: Some(pal.text),
                border_radius: Some(999.0.into()),
                padding_ratio: 0.16,
            }
        })
        .into()
}

/// Clean macOS / Linear style setting row: title + subtitle on left, control on right.
pub fn setting_row<'a, M: 'a>(
    title: impl Into<String>,
    subtitle: impl Into<String>,
    control: Element<'a, M>,
    pal: Palette,
) -> Element<'a, M> {
    row![
        iced::widget::column![
            text(title.into())
                .size(13)
                .font(FONT_SEMIBOLD)
                .color(pal.text),
            text(subtitle.into()).size(12).color(pal.text_muted),
        ]
        .spacing(2)
        .width(Length::Fill),
        space().width(16),
        control,
    ]
    .align_y(Alignment::Center)
    .width(Length::Fill)
    .into()
}

/// Sleek custom horizontal slider matching Veil's dark palette.
pub fn styled_slider<'a, M: Clone + 'a>(
    range: std::ops::RangeInclusive<f32>,
    value: f32,
    step: f32,
    pal: Palette,
    on_change: impl Fn(f32) -> M + 'a,
) -> Element<'a, M> {
    slider(range, value, on_change)
        .step(step)
        .width(Length::Fill)
        .style(move |_theme, status| {
            let handle_bg = match status {
                slider::Status::Active => pal.text,
                slider::Status::Hovered => lighten(pal.accent, 0.25),
                slider::Status::Dragged => pal.accent,
            };
            slider::Style {
                rail: slider::Rail {
                    backgrounds: (pal.accent.into(), pal.input_bg.into()),
                    width: 5.0,
                    border: Border {
                        color: pal.border_subtle,
                        width: 1.0,
                        radius: 999.0.into(),
                    },
                },
                handle: slider::Handle {
                    shape: slider::HandleShape::Circle { radius: 8.0 },
                    background: handle_bg.into(),
                    border_width: 2.0,
                    border_color: pal.accent,
                },
            }
        })
        .into()
}

/// Sleek macOS-style floating overlay scrollbar: hidden by default, fades in on mouse hover.
pub fn styled_scrollable<'a, M: 'a>(
    content: impl Into<Element<'a, M>>,
    pal: Palette,
) -> Element<'a, M> {
    styled_scrollable_impl(content, pal, None)
}

/// Same as [`styled_scrollable`], with an explicit widget `Id` for programmatic scroll reset.
pub fn styled_scrollable_with_id<'a, M: 'a>(
    content: impl Into<Element<'a, M>>,
    pal: Palette,
    id: iced::widget::Id,
) -> Element<'a, M> {
    styled_scrollable_impl(content, pal, Some(id))
}

fn styled_scrollable_impl<'a, M: 'a>(
    content: impl Into<Element<'a, M>>,
    pal: Palette,
    id: Option<iced::widget::Id>,
) -> Element<'a, M> {
    let vbar = scrollable::Scrollbar::new()
        .width(5)
        .scroller_width(5)
        .margin(2);

    let mut s = scrollable(content)
        .direction(scrollable::Direction::Vertical(vbar))
        .width(Length::Fill)
        .height(Length::Fill);
    if let Some(scroll_id) = id {
        s = s.id(scroll_id);
    }
    s.style(move |_theme, status| {
        let scroller_color = match status {
            scrollable::Status::Active { .. } => Color::TRANSPARENT,
            scrollable::Status::Hovered {
                is_vertical_scrollbar_hovered: true,
                ..
            } => with_alpha(pal.text_secondary, 0.82),
            scrollable::Status::Hovered { .. } => with_alpha(pal.text_muted, 0.45),
            scrollable::Status::Dragged { .. } => with_alpha(pal.accent, 0.92),
        };
        let rail = scrollable::Rail {
            background: None,
            border: Border::default(),
            scroller: scrollable::Scroller {
                background: scroller_color.into(),
                border: Border {
                    radius: 999.0.into(),
                    ..Default::default()
                },
            },
        };
        scrollable::Style {
            container: container::Style::default(),
            vertical_rail: rail,
            horizontal_rail: rail,
            gap: None,
            auto_scroll: scrollable::AutoScroll {
                background: pal.elevated.into(),
                border: Border {
                    color: pal.border,
                    width: 1.0,
                    radius: 999.0.into(),
                },
                shadow: Shadow::default(),
                icon: pal.text,
            },
        }
    })
    .into()
}

/// Mathematically centered crisp vector `×` icon (avoids font baseline/ascender vertical drift).
pub fn close_icon<'a, M: 'a>(color: Color, size: f32) -> Element<'a, M> {
    Canvas::new(CloseIconProgram { color })
        .width(Length::Fixed(size))
        .height(Length::Fixed(size))
        .into()
}

struct CloseIconProgram {
    color: Color,
}

impl<M> canvas::Program<M> for CloseIconProgram {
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
        let w = bounds.width;
        let h = bounds.height;
        let pad = (w.min(h) * 0.22).max(2.0);
        let stroke = canvas::Stroke::default()
            .with_color(self.color)
            .with_width(1.7)
            .with_line_cap(canvas::LineCap::Round);
        frame.stroke(
            &Path::line(Point::new(pad, pad), Point::new(w - pad, h - pad)),
            stroke,
        );
        frame.stroke(
            &Path::line(Point::new(w - pad, pad), Point::new(pad, h - pad)),
            stroke,
        );
        vec![frame.into_geometry()]
    }
}

/// Crisp vector eye / eye-off icon for password visibility toggles.
/// When `visible` is `true` (plaintext shown), draws a diagonal slash indicating "click to hide".
pub fn eye_icon<'a, M: 'a>(color: Color, size: f32, visible: bool) -> Element<'a, M> {
    Canvas::new(EyeIconProgram { color, visible })
        .width(Length::Fixed(size))
        .height(Length::Fixed(size))
        .into()
}

struct EyeIconProgram {
    color: Color,
    visible: bool,
}

impl<M> canvas::Program<M> for EyeIconProgram {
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
        let w = bounds.width;
        let h = bounds.height;
        let cx = w * 0.5;
        let cy = h * 0.5;
        let left = Point::new(w * 0.12, cy);
        let right = Point::new(w * 0.88, cy);
        let stroke = canvas::Stroke::default()
            .with_color(self.color)
            .with_width(1.5)
            .with_line_cap(canvas::LineCap::Round)
            .with_line_join(canvas::LineJoin::Round);

        let outline = Path::new(|b| {
            b.move_to(left);
            b.quadratic_curve_to(Point::new(cx, h * 0.14), right);
            b.quadratic_curve_to(Point::new(cx, h * 0.86), left);
        });
        frame.stroke(&outline, stroke);

        let pupil = Path::circle(Point::new(cx, cy), (w.min(h) * 0.15).max(1.8));
        if self.visible {
            frame.stroke(&pupil, stroke);
            frame.stroke(
                &Path::line(
                    Point::new(w * 0.20, h * 0.80),
                    Point::new(w * 0.80, h * 0.20),
                ),
                stroke,
            );
        } else {
            frame.fill(&pupil, self.color);
        }

        vec![frame.into_geometry()]
    }
}
