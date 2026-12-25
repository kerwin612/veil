//! Native GPU surface screenshot compositor & Share Card exporter.
//!
//! Captures RGBA framebuffers directly from Iced/wgpu (works even when `WDA_EXCLUDEFROMCAPTURE`
//! is enabled or over RDP), optionally wraps them in a sleek theme-matched Raycast-style Share
//! Card with soft shadow and minimal footer badge, saves a crisp PNG, and copies to OS clipboard.

use chrono::Local;
use std::fs::File;
use std::io::BufWriter;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use veil_core::VeilTheme;
use veil_platform::PlatformBackend;

static SHOT_SEQ: AtomicU64 = AtomicU64::new(1);

#[derive(Debug, Clone)]
pub struct ShareOptions {
    pub card_style: bool,
    pub watermark: bool,
    pub copy_to_clipboard: bool,
    pub save: bool,
    pub out_path: Option<PathBuf>,
    pub surface_slug: String,
    pub theme: VeilTheme,
}

#[derive(Debug, Clone)]
pub struct SavedShot {
    pub path: Option<PathBuf>,
    pub width: u32,
    pub height: u32,
    pub copied_to_clipboard: bool,
}

/// Resolve the default screenshots output folder (`Pictures/Veil`, falling back to `<config_dir>/screenshots`).
pub fn screenshots_dir(config_path: &Path) -> PathBuf {
    if let Some(user_dirs) = directories::UserDirs::new()
        && let Some(pics) = user_dirs.picture_dir()
    {
        return pics.join("Veil");
    }
    config_path
        .parent()
        .map(|d| d.join("screenshots"))
        .unwrap_or_else(|| PathBuf::from("screenshots"))
}

/// Compose raw RGBA framebuffer pixels into either a raw 1:1 image or a themed Share Card,
/// encode as PNG, write to disk, and copy to the OS clipboard.
pub fn save_and_copy_shot(
    raw_rgba: &[u8],
    width: u32,
    height: u32,
    opts: &ShareOptions,
    config_path: &Path,
    backend: &dyn PlatformBackend,
) -> Result<SavedShot, String> {
    if width == 0 || height == 0 || raw_rgba.len() < (width as usize * height as usize * 4) {
        return Err("empty or invalid GPU framebuffer capture".into());
    }

    let (final_rgba, out_w, out_h) = compose_share_image(raw_rgba, width, height, opts);

    let saved_path = if opts.save {
        let stamp = Local::now().format("%Y%m%d-%H%M%S-%3f");
        let seq = SHOT_SEQ.fetch_add(1, Ordering::Relaxed);
        let (out_path, tmp_path) = if let Some(custom) = &opts.out_path {
            let parent = custom
                .parent()
                .filter(|p| !p.as_os_str().is_empty())
                .unwrap_or_else(|| Path::new("."));
            std::fs::create_dir_all(parent)
                .map_err(|e| format!("failed to create {}: {e}", parent.display()))?;
            (
                custom.clone(),
                parent.join(format!(".veil-tmp-{stamp}-{seq}.png")),
            )
        } else {
            let dir = screenshots_dir(config_path);
            std::fs::create_dir_all(&dir)
                .map_err(|e| format!("failed to create {}: {e}", dir.display()))?;
            let filename = format!("veil-{}-{stamp}-{seq}.png", opts.surface_slug);
            (
                dir.join(filename),
                dir.join(format!(".veil-tmp-{stamp}-{seq}.png")),
            )
        };

        if let Err(err) = write_png(&tmp_path, &final_rgba, out_w, out_h) {
            let _ = std::fs::remove_file(&tmp_path);
            return Err(err);
        }
        if let Err(err) = std::fs::rename(&tmp_path, &out_path) {
            let _ = std::fs::remove_file(&tmp_path);
            return Err(format!("failed to finalize {}: {err}", out_path.display()));
        }
        Some(out_path)
    } else {
        None
    };

    let copied_to_clipboard = if opts.copy_to_clipboard {
        backend
            .copy_image_to_clipboard(&final_rgba, out_w, out_h)
            .is_ok()
    } else {
        false
    };

    Ok(SavedShot {
        path: saved_path,
        width: out_w,
        height: out_h,
        copied_to_clipboard,
    })
}

/// Compose the final RGBA buffer: either clean 1:1 raw image or themed Raycast-style Share Card.
pub fn compose_share_image(
    raw_rgba: &[u8],
    src_w: u32,
    src_h: u32,
    opts: &ShareOptions,
) -> (Vec<u8>, u32, u32) {
    let base = rgba_to_u8(opts.theme.bg_primary_rgba());
    if !opts.card_style {
        // Flatten any transparent edge pixels cleanly onto theme canvas.
        let mut flat = vec![0u8; src_w as usize * src_h as usize * 4];
        for (s, d) in raw_rgba.chunks_exact(4).zip(flat.chunks_exact_mut(4)) {
            let a = s[3] as f32 / 255.0;
            d[0] = blend_u8(base[0], s[0], a);
            d[1] = blend_u8(base[1], s[1], a);
            d[2] = blend_u8(base[2], s[2], a);
            d[3] = 255;
        }
        return (flat, src_w, src_h);
    }

    let min_dim = src_w.min(src_h) as f32;
    let pad_x = (min_dim * 0.10).clamp(44.0, 88.0).round() as u32;
    let pad_top = (min_dim * 0.09).clamp(40.0, 76.0).round() as u32;
    let pad_bottom = if opts.watermark {
        (min_dim * 0.12).clamp(52.0, 92.0).round() as u32
    } else {
        pad_top
    };

    let out_w = src_w + pad_x * 2;
    let out_h = src_h + pad_top + pad_bottom;
    let mut canvas = vec![0u8; out_w as usize * out_h as usize * 4];

    let accent = rgba_to_u8(opts.theme.accent_rgba());
    let info = rgba_to_u8(opts.theme.info_rgba());
    let is_light = opts.theme.is_light();
    let (bg_r, bg_g, bg_b) = if is_light {
        (
            (base[0] as f32 * 0.92).clamp(210.0, 238.0),
            (base[1] as f32 * 0.93).clamp(216.0, 242.0),
            (base[2] as f32 * 0.96).clamp(228.0, 250.0),
        )
    } else {
        (
            (base[0] as f32 * 0.65).clamp(4.0, 40.0),
            (base[1] as f32 * 0.65).clamp(6.0, 46.0),
            (base[2] as f32 * 0.72).clamp(12.0, 62.0),
        )
    };

    // 1. Sleek diagonal ambient gradient backdrop harmonized with active theme.
    let fw = out_w.max(1) as f32;
    let fh = out_h.max(1) as f32;
    for y in 0..out_h {
        let ny = y as f32 / fh;
        for x in 0..out_w {
            let nx = x as f32 / fw;
            let diag = (nx * 0.55 + ny * 0.45).clamp(0.0, 1.0);

            // Soft top-left accent glow + bottom-right info glow.
            let d1 = ((nx - 0.14).powi(2) + (ny - 0.12).powi(2)).sqrt();
            let glow1 =
                (1.0 - (d1 / 0.85)).clamp(0.0, 1.0).powi(2) * if is_light { 0.14 } else { 0.32 };

            let d2 = ((nx - 0.88).powi(2) + (ny - 0.90).powi(2)).sqrt();
            let glow2 =
                (1.0 - (d2 / 0.85)).clamp(0.0, 1.0).powi(2) * if is_light { 0.11 } else { 0.24 };

            let (r, g, b) = if is_light {
                let r = (bg_r * (1.0 - glow1 - glow2)
                    + accent[0] as f32 * glow1
                    + info[0] as f32 * glow2
                    - diag * 8.0)
                    .clamp(0.0, 255.0) as u8;
                let g = (bg_g * (1.0 - glow1 - glow2)
                    + accent[1] as f32 * glow1
                    + info[1] as f32 * glow2
                    - diag * 6.0)
                    .clamp(0.0, 255.0) as u8;
                let b = (bg_b * (1.0 - glow1 - glow2)
                    + accent[2] as f32 * glow1
                    + info[2] as f32 * glow2
                    - diag * 2.0)
                    .clamp(0.0, 255.0) as u8;
                (r, g, b)
            } else {
                let r = (bg_r + diag * 10.0 + glow1 * accent[0] as f32 + glow2 * info[0] as f32)
                    .clamp(0.0, 255.0) as u8;
                let g = (bg_g + diag * 12.0 + glow1 * accent[1] as f32 + glow2 * info[1] as f32)
                    .clamp(0.0, 255.0) as u8;
                let b = (bg_b + diag * 18.0 + glow1 * accent[2] as f32 + glow2 * info[2] as f32)
                    .clamp(0.0, 255.0) as u8;
                (r, g, b)
            };

            let idx = (y as usize * out_w as usize + x as usize) * 4;
            canvas[idx] = r;
            canvas[idx + 1] = g;
            canvas[idx + 2] = b;
            canvas[idx + 3] = 255;
        }
    }

    // 2. Soft drop shadow + rounded-corner clipped surface + subtle 1px highlight rim.
    let card_x = pad_x as f32;
    let card_y = pad_top as f32;
    let card_w = src_w as f32;
    let card_h = src_h as f32;
    let radius = 14.0_f32.min(card_w * 0.12).min(card_h * 0.12);
    let shadow_spread = 26.0_f32;
    let shadow_dy = 12.0_f32;

    let y_min = pad_top.saturating_sub(shadow_spread as u32);
    let y_max = (pad_top + src_h + shadow_spread as u32 + shadow_dy as u32).min(out_h);
    let x_min = pad_x.saturating_sub(shadow_spread as u32);
    let x_max = (pad_x + src_w + shadow_spread as u32).min(out_w);

    for y in y_min..y_max {
        for x in x_min..x_max {
            let fx = x as f32 + 0.5;
            let fy = y as f32 + 0.5;
            let idx = (y as usize * out_w as usize + x as usize) * 4;

            // Shadow signed distance (offset slightly downward).
            let sd_shadow = rounded_rect_sdf(
                fx - (card_x + card_w * 0.5),
                fy - (card_y + card_h * 0.5 + shadow_dy),
                card_w * 0.5,
                card_h * 0.5,
                radius,
            );
            if sd_shadow < shadow_spread {
                let t = (1.0 - (sd_shadow.max(0.0) / shadow_spread)).clamp(0.0, 1.0);
                let shadow_alpha = t * t * if is_light { 0.18 } else { 0.52 };
                canvas[idx] = blend_u8(canvas[idx], 0, shadow_alpha);
                canvas[idx + 1] = blend_u8(canvas[idx + 1], 0, shadow_alpha);
                canvas[idx + 2] = blend_u8(canvas[idx + 2], 0, shadow_alpha);
            }

            // Card surface SDF with 1px anti-aliased edge.
            let sd_card = rounded_rect_sdf(
                fx - (card_x + card_w * 0.5),
                fy - (card_y + card_h * 0.5),
                card_w * 0.5,
                card_h * 0.5,
                radius,
            );
            if sd_card <= 0.75 {
                let sx = (x.saturating_sub(pad_x)).min(src_w - 1) as usize;
                let sy = (y.saturating_sub(pad_top)).min(src_h - 1) as usize;
                let sidx = (sy * src_w as usize + sx) * 4;
                let src_a = raw_rgba[sidx + 3] as f32 / 255.0;
                let sr = blend_u8(base[0], raw_rgba[sidx], src_a);
                let sg = blend_u8(base[1], raw_rgba[sidx + 1], src_a);
                let sb = blend_u8(base[2], raw_rgba[sidx + 2], src_a);

                let cov = (0.75 - sd_card).clamp(0.0, 1.0);
                canvas[idx] = blend_u8(canvas[idx], sr, cov);
                canvas[idx + 1] = blend_u8(canvas[idx + 1], sg, cov);
                canvas[idx + 2] = blend_u8(canvas[idx + 2], sb, cov);

                // Crisp 1.2px translucent glass rim along the border.
                if sd_card > -1.35 && sd_card < 0.35 {
                    let rim = (1.0 - ((sd_card + 0.5).abs() / 0.9)).clamp(0.0, 1.0) * 0.24;
                    canvas[idx] = blend_u8(canvas[idx], 255, rim);
                    canvas[idx + 1] = blend_u8(canvas[idx + 1], 255, rim);
                    canvas[idx + 2] = blend_u8(canvas[idx + 2], 255, rim);
                }
            }
        }
    }

    // 3. Minimal bottom-right footer watermark (`VEIL · GITHUB.COM/KERWIN612/VEIL`).
    if opts.watermark {
        let label = if out_w >= 620 {
            "VEIL  GITHUB.COM/KERWIN612/VEIL"
        } else {
            "VEIL"
        };
        let scale: u32 = if out_w >= 960 { 2 } else { 1 };
        let text_w = measure_bitmap_text(label, scale);
        let text_h = 7 * scale;
        let tx = out_w.saturating_sub(pad_x).saturating_sub(text_w);
        let ty = pad_top + src_h + (pad_bottom.saturating_sub(text_h)) / 2;
        let muted = rgba_to_u8(opts.theme.text_secondary_rgba());
        draw_bitmap_text(&mut canvas, out_w, out_h, tx, ty, label, scale, muted, 0.78);
    }

    (canvas, out_w, out_h)
}

#[inline]
fn rgba_to_u8(c: veil_core::Rgba) -> [u8; 3] {
    [
        (c.r * 255.0).round().clamp(0.0, 255.0) as u8,
        (c.g * 255.0).round().clamp(0.0, 255.0) as u8,
        (c.b * 255.0).round().clamp(0.0, 255.0) as u8,
    ]
}

fn rounded_rect_sdf(px: f32, py: f32, half_w: f32, half_h: f32, r: f32) -> f32 {
    let qx = px.abs() - (half_w - r);
    let qy = py.abs() - (half_h - r);
    let outside = (qx.max(0.0).powi(2) + qy.max(0.0).powi(2)).sqrt();
    let inside = qx.max(qy).min(0.0);
    outside + inside - r
}

#[inline]
fn blend_u8(bg: u8, fg: u8, alpha: f32) -> u8 {
    let a = alpha.clamp(0.0, 1.0);
    (bg as f32 * (1.0 - a) + fg as f32 * a)
        .round()
        .clamp(0.0, 255.0) as u8
}

fn write_png(path: &Path, rgba: &[u8], width: u32, height: u32) -> Result<(), String> {
    let file =
        File::create(path).map_err(|e| format!("failed to create {}: {e}", path.display()))?;
    let writer = BufWriter::new(file);
    let mut encoder = png::Encoder::new(writer, width, height);
    encoder.set_color(png::ColorType::Rgba);
    encoder.set_depth(png::BitDepth::Eight);
    let mut png_writer = encoder
        .write_header()
        .map_err(|e| format!("PNG header error: {e}"))?;
    png_writer
        .write_image_data(rgba)
        .map_err(|e| format!("PNG write error: {e}"))
}

// ---- Minimal crisp 5x7 pixel font for dependency-free Share Card footer ----

fn measure_bitmap_text(text: &str, scale: u32) -> u32 {
    let count = text.chars().count() as u32;
    if count == 0 {
        0
    } else {
        (count * 6 - 1) * scale
    }
}

#[allow(clippy::too_many_arguments)]
fn draw_bitmap_text(
    canvas: &mut [u8],
    canvas_w: u32,
    canvas_h: u32,
    x0: u32,
    y0: u32,
    text: &str,
    scale: u32,
    rgb: [u8; 3],
    alpha: f32,
) {
    let mut cx = x0;
    for ch in text.chars() {
        let rows = glyph_5x7(ch.to_ascii_uppercase());
        for (ry, &bits) in rows.iter().enumerate() {
            for rx in 0..5u32 {
                if (bits & (1 << (4 - rx))) != 0 {
                    for sy in 0..scale {
                        for sx in 0..scale {
                            let px = cx + rx * scale + sx;
                            let py = y0 + ry as u32 * scale + sy;
                            if px < canvas_w && py < canvas_h {
                                let idx = (py as usize * canvas_w as usize + px as usize) * 4;
                                canvas[idx] = blend_u8(canvas[idx], rgb[0], alpha);
                                canvas[idx + 1] = blend_u8(canvas[idx + 1], rgb[1], alpha);
                                canvas[idx + 2] = blend_u8(canvas[idx + 2], rgb[2], alpha);
                            }
                        }
                    }
                }
            }
        }
        cx += 6 * scale;
    }
}

fn glyph_5x7(ch: char) -> [u8; 7] {
    match ch {
        'A' => [0x0E, 0x11, 0x11, 0x1F, 0x11, 0x11, 0x11],
        'B' => [0x1E, 0x11, 0x11, 0x1E, 0x11, 0x11, 0x1E],
        'C' => [0x0E, 0x11, 0x10, 0x10, 0x10, 0x11, 0x0E],
        'D' => [0x1C, 0x12, 0x11, 0x11, 0x11, 0x12, 0x1C],
        'E' => [0x1F, 0x10, 0x10, 0x1E, 0x10, 0x10, 0x1F],
        'F' => [0x1F, 0x10, 0x10, 0x1E, 0x10, 0x10, 0x10],
        'G' => [0x0E, 0x11, 0x10, 0x17, 0x11, 0x11, 0x0F],
        'H' => [0x11, 0x11, 0x11, 0x1F, 0x11, 0x11, 0x11],
        'I' => [0x0E, 0x04, 0x04, 0x04, 0x04, 0x04, 0x0E],
        'K' => [0x11, 0x12, 0x14, 0x18, 0x14, 0x12, 0x11],
        'L' => [0x10, 0x10, 0x10, 0x10, 0x10, 0x10, 0x1F],
        'M' => [0x11, 0x1B, 0x15, 0x15, 0x11, 0x11, 0x11],
        'N' => [0x11, 0x19, 0x15, 0x13, 0x11, 0x11, 0x11],
        'O' => [0x0E, 0x11, 0x11, 0x11, 0x11, 0x11, 0x0E],
        'P' => [0x1E, 0x11, 0x11, 0x1E, 0x10, 0x10, 0x10],
        'R' => [0x1E, 0x11, 0x11, 0x1E, 0x14, 0x12, 0x11],
        'S' => [0x0F, 0x10, 0x10, 0x0E, 0x01, 0x01, 0x1E],
        'T' => [0x1F, 0x04, 0x04, 0x04, 0x04, 0x04, 0x04],
        'U' => [0x11, 0x11, 0x11, 0x11, 0x11, 0x11, 0x0E],
        'V' => [0x11, 0x11, 0x11, 0x11, 0x11, 0x0A, 0x04],
        'W' => [0x11, 0x11, 0x11, 0x15, 0x15, 0x1B, 0x11],
        '1' => [0x04, 0x0C, 0x04, 0x04, 0x04, 0x04, 0x0E],
        '2' => [0x0E, 0x11, 0x01, 0x02, 0x04, 0x08, 0x1F],
        '6' => [0x0E, 0x10, 0x10, 0x1E, 0x11, 0x11, 0x0E],
        '.' => [0x00, 0x00, 0x00, 0x00, 0x00, 0x0C, 0x0C],
        '/' => [0x01, 0x02, 0x02, 0x04, 0x08, 0x08, 0x10],
        '-' => [0x00, 0x00, 0x00, 0x1F, 0x00, 0x00, 0x00],
        _ => [0x00; 7],
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn share_card_and_raw_mode_produce_valid_dimensions_and_png() {
        let src_w = 120;
        let src_h = 80;
        let mut raw = vec![0u8; src_w as usize * src_h as usize * 4];
        for px in raw.chunks_exact_mut(4) {
            px.copy_from_slice(&[30, 45, 70, 255]);
        }

        let card_opts = ShareOptions {
            card_style: true,
            watermark: true,
            copy_to_clipboard: false,
            save: true,
            out_path: None,
            surface_slug: "hud".into(),
            theme: VeilTheme::obsidian(),
        };
        let (card_rgba, cw, ch) = compose_share_image(&raw, src_w, src_h, &card_opts);
        assert!(cw > src_w && ch > src_h);
        assert_eq!(card_rgba.len(), cw as usize * ch as usize * 4);

        let raw_opts = ShareOptions {
            card_style: false,
            ..card_opts.clone()
        };
        let (raw_out, rw, rh) = compose_share_image(&raw, src_w, src_h, &raw_opts);
        assert_eq!((rw, rh), (src_w, src_h));
        assert_eq!(raw_out.len(), src_w as usize * src_h as usize * 4);

        let tmp = std::env::temp_dir().join(format!("veil-share-test-{}.png", std::process::id()));
        write_png(&tmp, &card_rgba, cw, ch).expect("encode valid png");
        let bytes = std::fs::read(&tmp).expect("read png");
        assert_eq!(&bytes[..8], b"\x89PNG\r\n\x1a\n");
        let _ = std::fs::remove_file(&tmp);

        // Issue #22: `--out` writes directly to the requested path and `--no-save` writes nothing.
        let backend = veil_platform::default_backend();
        let fake_cfg = std::env::temp_dir()
            .join("veil-share-cfg")
            .join("config.toml");
        let custom_dir =
            std::env::temp_dir().join(format!("veil-share-out-{}", std::process::id()));
        let custom_file = custom_dir.join("custom.png");
        let saved_custom = save_and_copy_shot(
            &raw,
            src_w,
            src_h,
            &ShareOptions {
                card_style: false,
                watermark: false,
                copy_to_clipboard: false,
                save: true,
                out_path: Some(custom_file.clone()),
                surface_slug: "lock-primary".into(),
                theme: VeilTheme::obsidian(),
            },
            &fake_cfg,
            backend.as_ref(),
        )
        .expect("save directly to custom out_path");
        assert_eq!(saved_custom.path.as_deref(), Some(custom_file.as_path()));
        assert!(custom_file.is_file());
        let _ = std::fs::remove_dir_all(&custom_dir);

        let not_saved = save_and_copy_shot(
            &raw,
            src_w,
            src_h,
            &ShareOptions {
                card_style: false,
                watermark: false,
                copy_to_clipboard: false,
                save: false,
                out_path: None,
                surface_slug: "lock-primary".into(),
                theme: VeilTheme::obsidian(),
            },
            &fake_cfg,
            backend.as_ref(),
        )
        .expect("capture without saving");
        assert!(not_saved.path.is_none());
        assert_eq!((not_saved.width, not_saved.height), (src_w, src_h));
    }
}
