//! Bilder für Overlays (Mac: `Overlays.swift`): Textblock mit Schatten, Kasten oder Balken,
//! und Logos aus Dateien. Ergebnis: RGBA mit geradem Alpha, sRGB.

use ab_glyph::{Font, FontVec, PxScale, ScaleFont};
use mc_model::settings::{LogoOverlaySettings, Rgb, TextFont, TextOverlaySettings, TextStyle};
use std::path::PathBuf;
use std::sync::OnceLock;

pub struct Rgba {
    pub width: u32,
    pub height: u32,
    pub pixels: Vec<u8>,
}

/// Abstand eines Overlays vom Bildrand: 5 % der kürzeren Seite.
pub fn margin(w: u32, h: u32) -> f32 {
    (w.min(h) as f32 * 0.05).round()
}

/// A font by fontconfig pattern ("sans-serif", "serif", "monospace").
fn load_font(pattern: &str) -> Option<FontVec> {
    let (bytes, index) = crate::platform::fonts::load(pattern)?;
    FontVec::try_from_vec_and_index(bytes, index).ok()
}

/// The bold cut of a font. A variable font answers with the same file for every weight: there the
/// weight axis is set instead.
fn load_bold(pattern: &str) -> Option<FontVec> {
    use crate::platform::fonts::find;
    use ab_glyph::VariableFont;
    let mut font = load_font(&format!("{pattern}:bold"))?;
    if let (Some(regular), Some(bold)) = (find(pattern), find(&format!("{pattern}:bold"))) {
        if regular.path == bold.path && regular.index == bold.index {
            font.set_variation(b"wght", 700.0);
        }
    }
    Some(font)
}

/// A rounded face if one is installed (Mac: SF Rounded), otherwise the standard one.
fn rounded() -> String {
    const ROUNDED: [&str; 6] = ["Nunito", "Varela Round", "Quicksand", "Comfortaa", "M PLUS Rounded 1c", "Baloo 2"];
    crate::platform::fonts::find_family(&ROUNDED, "").map(|f| f.family.split(',').next().unwrap_or("sans-serif").to_string()).unwrap_or_else(|| "sans-serif".into())
}

struct Fonts {
    regular: [Option<FontVec>; 4],
    bold: [Option<FontVec>; 4],
}

fn fonts() -> &'static Fonts {
    static F: OnceLock<Fonts> = OnceLock::new();
    F.get_or_init(|| {
        let rounded = rounded();
        Fonts {
            regular: [load_font("sans-serif"), load_font(&rounded), load_font("serif"), load_font("monospace")],
            bold: [load_bold("sans-serif"), load_bold(&rounded), load_bold("serif"), load_bold("monospace")],
        }
    })
}

fn font_index(f: TextFont) -> usize {
    match f {
        TextFont::Standard => 0,
        TextFont::Rounded => 1,
        TextFont::Serif => 2,
        TextFont::Monospaced => 3,
    }
}

struct Line {
    text: String,
    bold: bool,
    size: f32,
}

fn line_width(font: &FontVec, size: f32, text: &str) -> f32 {
    let f = font.as_scaled(PxScale::from(size));
    let mut w = 0.0;
    let mut prev = None;
    for c in text.chars() {
        let id = f.glyph_id(c);
        if let Some(p) = prev {
            w += f.kern(p, id);
        }
        w += f.h_advance(id);
        prev = Some(id);
    }
    w
}

fn truncate(font: &FontVec, size: f32, text: &str, max: f32) -> String {
    if line_width(font, size, text) <= max {
        return text.to_string();
    }
    let mut s: String = text.to_string();
    while !s.is_empty() && line_width(font, size, &format!("{s}…")) > max {
        s.pop();
    }
    format!("{}…", s.trim_end())
}

fn srgb(c: Rgb) -> [f32; 3] {
    [c.red as f32, c.green as f32, c.blue as f32]
}

/// Textblock für ein Bild der Größe `pw × ph`; None, wenn es nichts zu zeigen gibt.
pub fn text_block(s: &TextOverlaySettings, pw: u32, ph: u32) -> Option<Rgba> {
    let mut lines: Vec<Line> = Vec::new();
    // (the inspector offers 3 to 12 % of the picture; a project file may say anything – kept to
    // what a picture can show, or the block below is asked for at any size)
    let size = if s.size.is_finite() { (s.size as f32).clamp(0.005, 0.5) } else { 0.06 };
    let title_size = (pw.min(ph) as f32 * size).max(6.0);
    for t in s.title.lines() {
        if !t.trim().is_empty() {
            lines.push(Line { text: t.trim().to_string(), bold: true, size: title_size });
        }
    }
    let sub = s.subtitle.trim();
    if !sub.is_empty() {
        lines.push(Line { text: sub.to_string(), bold: false, size: title_size * 0.62 });
    }
    if lines.is_empty() {
        return None;
    }
    let fi = font_index(s.font);
    let fs = fonts();
    let pick = |bold: bool| -> Option<&FontVec> { if bold { fs.bold[fi].as_ref().or(fs.regular[fi].as_ref()) } else { fs.regular[fi].as_ref() } };
    let stripe = if s.style == TextStyle::Bar { (title_size * 0.14).round() } else { 0.0 };
    let (padh, padv) = if s.style == TextStyle::Shadow { (title_size * 0.4, title_size * 0.4) } else { (title_size * 0.55, title_size * 0.32) };
    let spacing = title_size * 0.12;
    let max_text = (pw as f32 - 2.0 * margin(pw, ph) - 2.0 * padh - stripe).max(title_size);
    for l in &mut lines {
        let font = pick(l.bold)?;
        l.text = truncate(font, l.size, &l.text, max_text);
    }
    let metrics: Vec<(f32, f32, f32)> = lines
        .iter()
        .map(|l| {
            let font = pick(l.bold).unwrap();
            let sf = font.as_scaled(PxScale::from(l.size));
            (line_width(font, l.size, &l.text), sf.ascent(), -sf.descent())
        })
        .collect();
    let text_w = metrics.iter().map(|m| m.0).fold(0.0, f32::max);
    let text_h = metrics.iter().map(|m| m.1 + m.2).sum::<f32>() + spacing * (lines.len() as f32 - 1.0);
    let width = (text_w + 2.0 * padh + stripe).ceil() as u32;
    let height = (text_h + 2.0 * padv).ceil() as u32;
    if width == 0 || height == 0 || width > 2 * pw.max(1) || height > 2 * ph.max(1) {
        return None;
    }
    // Ebenen: Hintergrund und Text getrennt (vormultipliert), am Ende zusammen
    let mut bg = vec![[0f32; 4]; (width * height) as usize];
    let mut fg = vec![[0f32; 4]; (width * height) as usize];
    match s.style {
        TextStyle::Box => {
            let c = srgb(s.background_color);
            let r = title_size * 0.24;
            for y in 0..height {
                for x in 0..width {
                    let a = 0.72 * rounded_coverage(x as f32 + 0.5, y as f32 + 0.5, width as f32, height as f32, r);
                    bg[(y * width + x) as usize] = [c[0] * a, c[1] * a, c[2] * a, a];
                }
            }
        }
        TextStyle::Bar => {
            let c = srgb(s.background_color);
            let acc = srgb(s.accent_color);
            for y in 0..height {
                for x in 0..width {
                    bg[(y * width + x) as usize] = if (x as f32) < stripe { [acc[0], acc[1], acc[2], 1.0] } else { [c[0] * 0.88, c[1] * 0.88, c[2] * 0.88, 0.88] };
                }
            }
        }
        TextStyle::Shadow => {}
    }
    let tc = srgb(s.text_color);
    let mut baseline = padv;
    for (l, m) in lines.iter().zip(&metrics) {
        let font = pick(l.bold).unwrap();
        let sf = font.as_scaled(PxScale::from(l.size));
        baseline += m.1;
        let free = text_w - m.0;
        let offset = match s.position.horizontal() {
            -1 => 0.0,
            1 => free,
            _ => free / 2.0,
        };
        let mut x = stripe + padh + offset;
        let mut prev = None;
        for ch in l.text.chars() {
            let id = sf.glyph_id(ch);
            if let Some(p) = prev {
                x += sf.kern(p, id);
            }
            let glyph = id.with_scale_and_position(PxScale::from(l.size), ab_glyph::point(x, baseline));
            if let Some(o) = font.outline_glyph(glyph) {
                let b = o.px_bounds();
                o.draw(|gx, gy, cov| {
                    let px = b.min.x as i32 + gx as i32;
                    let py = b.min.y as i32 + gy as i32;
                    if px >= 0 && py >= 0 && (px as u32) < width && (py as u32) < height {
                        let i = (py as u32 * width + px as u32) as usize;
                        let a = cov.min(1.0).max(fg[i][3]);
                        fg[i] = [tc[0] * a, tc[1] * a, tc[2] * a, a];
                    }
                });
            }
            x += sf.h_advance(id);
            prev = Some(id);
        }
        baseline += m.2 + spacing;
    }
    if s.style == TextStyle::Shadow {
        // weicher Schatten: Textalpha weichzeichnen, leicht nach unten versetzt, 75 % schwarz
        let alpha: Vec<f32> = fg.iter().map(|p| p[3]).collect();
        let blurred = box_blur(&alpha, width, height, (title_size * 0.11).max(1.0) as i32);
        let dy = (title_size * 0.04).round() as i32;
        for y in 0..height as i32 {
            for x in 0..width as i32 {
                let sy = y - dy;
                if sy >= 0 && sy < height as i32 {
                    let a = blurred[(sy as u32 * width + x as u32) as usize] * 0.75;
                    bg[(y as u32 * width + x as u32) as usize] = [0.0, 0.0, 0.0, a];
                }
            }
        }
    }
    let mut pixels = vec![0u8; (width * height * 4) as usize];
    for i in 0..(width * height) as usize {
        let (b, f) = (bg[i], fg[i]);
        let a = f[3] + b[3] * (1.0 - f[3]);
        let rgb = [f[0] + b[0] * (1.0 - f[3]), f[1] + b[1] * (1.0 - f[3]), f[2] + b[2] * (1.0 - f[3])];
        let un = |v: f32| if a > 0.0 { (v / a).clamp(0.0, 1.0) } else { 0.0 };
        pixels[i * 4..i * 4 + 4].copy_from_slice(&[(un(rgb[0]) * 255.0) as u8, (un(rgb[1]) * 255.0) as u8, (un(rgb[2]) * 255.0) as u8, (a.clamp(0.0, 1.0) * 255.0) as u8]);
    }
    Some(Rgba { width, height, pixels })
}

fn rounded_coverage(x: f32, y: f32, w: f32, h: f32, r: f32) -> f32 {
    let qx = (x - w / 2.0).abs() - (w / 2.0 - r);
    let qy = (y - h / 2.0).abs() - (h / 2.0 - r);
    let d = (qx.max(0.0).powi(2) + qy.max(0.0).powi(2)).sqrt() + qx.max(qy).min(0.0) - r;
    (0.5 - d).clamp(0.0, 1.0)
}

fn box_blur(a: &[f32], w: u32, h: u32, r: i32) -> Vec<f32> {
    let (w, h) = (w as i32, h as i32);
    let mut tmp = vec![0f32; a.len()];
    let mut out = vec![0f32; a.len()];
    for _ in 0..2 {
        let src: Vec<f32> = if out.iter().any(|v| *v > 0.0) { out.clone() } else { a.to_vec() };
        for y in 0..h {
            for x in 0..w {
                let mut s = 0.0;
                for k in -r..=r {
                    let xx = (x + k).clamp(0, w - 1);
                    s += src[(y * w + xx) as usize];
                }
                tmp[(y * w + x) as usize] = s / (2 * r + 1) as f32;
            }
        }
        for y in 0..h {
            for x in 0..w {
                let mut s = 0.0;
                for k in -r..=r {
                    let yy = (y + k).clamp(0, h - 1);
                    s += tmp[(yy * w + x) as usize];
                }
                out[(y * w + x) as usize] = s / (2 * r + 1) as f32;
            }
        }
    }
    out
}

/// Ordner der eigenen Logos (Mac: `ImportedPictures.logos`).
pub fn logos_folder() -> PathBuf {
    crate::platform::data_dir().join("logos")
}

/// Logo in Overlay-Größe: Breite = Anteil der Bildbreite, hohe Logos passen zwischen die Ränder.
pub fn logo(s: &LogoOverlaySettings, pw: u32, ph: u32) -> Option<Rgba> {
    // (a file name in the logos folder – whatever path a project file may put here)
    let file = std::path::Path::new(s.logo.as_ref()?).file_name()?;
    let img = image::open(logos_folder().join(file)).ok()?.to_rgba8();
    let m = margin(pw, ph);
    let aspect = img.height() as f32 / img.width().max(1) as f32;
    let mut w = (pw as f32 * s.size as f32).max(8.0);
    w = w.min((ph as f32 - 2.0 * m) / aspect).min(pw as f32 - 2.0 * m);
    let (tw, th) = ((w.round() as u32).max(1), ((w * aspect).round() as u32).max(1));
    let resized = image::imageops::resize(&img, tw, th, image::imageops::FilterType::Lanczos3);
    Some(Rgba { width: tw, height: th, pixels: resized.into_raw() })
}

/// Rechteck des Overlays im Bild (normiert), nach Position im 3×3-Raster.
pub fn place(position: mc_model::settings::OverlayPosition, ow: u32, oh: u32, pw: u32, ph: u32) -> [f32; 4] {
    let m = margin(pw, ph);
    let x = match position.horizontal() {
        -1 => m,
        1 => pw as f32 - m - ow as f32,
        _ => (pw as f32 - ow as f32) / 2.0,
    };
    let y = match position.vertical() {
        1 => m,
        -1 => ph as f32 - m - oh as f32,
        _ => (ph as f32 - oh as f32) / 2.0,
    };
    [x / pw as f32, y / ph as f32, ow as f32 / pw as f32, oh as f32 / ph as f32]
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn titles_with_line_breaks_draw_every_line() {
        let one = text_block(&mc_model::captions::caption_style("Eine Zeile"), 1920, 1080).unwrap();
        let two = text_block(&mc_model::captions::caption_style("Eine Zeile
und noch eine"), 1920, 1080).unwrap();
        assert!(two.height as f64 > one.height as f64 * 1.6, "{} vs {}", two.height, one.height);
        assert!(text_block(&mc_model::captions::caption_style("
 
"), 1920, 1080).is_none());
    }

    #[test]
    fn text_block_renders_only_with_text() {
        let mut s = TextOverlaySettings::default();
        assert!(text_block(&s, 1920, 1080).is_none(), "nothing to show");
        s.title = "Ada Lovelace".into();
        let one = text_block(&s, 1920, 1080).expect("title");
        s.subtitle = "Analytical Engine".into();
        let two = text_block(&s, 1920, 1080).expect("title + subtitle");
        assert!(two.height > one.height);
        assert!(one.pixels.chunks(4).any(|p| p[3] > 200), "visible pixels");
        s.title = "Very long title ".repeat(40);
        let long = text_block(&s, 1920, 1080).unwrap();
        assert!(long.width as f32 <= 1920.0 - 2.0 * margin(1920, 1080) + 1.0);
    }
}
