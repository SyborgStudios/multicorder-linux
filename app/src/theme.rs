//! Farben, Schriften und Symbole wie in der Mac-App.

use eframe::egui::{self, Color32, FontData, FontDefinitions, FontFamily, FontId};
use egui_phosphor::regular as ph;
use mc_model::{Media, NodeKind};
use std::sync::Arc;

pub fn rgb(c: [u8; 3]) -> Color32 {
    Color32::from_rgb(c[0], c[1], c[2])
}

/// Semantische Farben, hell oder dunkel.
#[derive(Clone, Copy)]
pub struct Palette {
    pub dark: bool,
    pub accent: Color32,
    pub canvas: Color32,
    pub card: Color32,
    pub window: Color32,
    pub sidebar: Color32,
    pub text: Color32,
    pub secondary: Color32,
    pub tertiary: Color32,
    pub red: Color32,
    pub green: Color32,
    pub orange: Color32,
    pub yellow: Color32,
    #[allow(dead_code)]
    pub purple: Color32,
}

impl Palette {
    pub fn get(ctx: &egui::Context) -> Palette {
        if ctx.style().visuals.dark_mode {
            Palette {
                dark: true,
                accent: Color32::from_rgb(0x6B, 0x99, 0xFF),
                canvas: Color32::from_rgb(0x19, 0x1B, 0x1E),
                card: Color32::from_rgb(0x1E, 0x1E, 0x1E),
                window: Color32::from_rgb(0x32, 0x32, 0x32),
                sidebar: Color32::from_rgb(0x28, 0x28, 0x2A),
                text: Color32::from_rgb(0xEE, 0xEE, 0xEE),
                secondary: Color32::from_rgba_unmultiplied(235, 235, 245, 153),
                tertiary: Color32::from_rgba_unmultiplied(235, 235, 245, 77),
                red: Color32::from_rgb(0xFF, 0x45, 0x3A),
                green: Color32::from_rgb(0x32, 0xD7, 0x4B),
                orange: Color32::from_rgb(0xFF, 0x9F, 0x0A),
                yellow: Color32::from_rgb(0xFF, 0xD6, 0x0A),
                purple: Color32::from_rgb(0xBF, 0x5A, 0xF2),
            }
        } else {
            Palette {
                dark: false,
                accent: Color32::from_rgb(0x58, 0x88, 0xFF),
                canvas: Color32::from_rgb(0xF1, 0xF3, 0xF6),
                card: Color32::WHITE,
                window: Color32::from_rgb(0xEC, 0xEC, 0xEC),
                sidebar: Color32::from_rgb(0xF4, 0xF4, 0xF6),
                text: Color32::from_rgb(0x1D, 0x1D, 0x1F),
                secondary: Color32::from_rgba_unmultiplied(60, 60, 67, 153),
                tertiary: Color32::from_rgba_unmultiplied(60, 60, 67, 77),
                red: Color32::from_rgb(0xFF, 0x3B, 0x30),
                green: Color32::from_rgb(0x28, 0xCD, 0x41),
                orange: Color32::from_rgb(0xFF, 0x95, 0x00),
                yellow: Color32::from_rgb(0xFF, 0xCC, 0x00),
                purple: Color32::from_rgb(0xAF, 0x52, 0xDE),
            }
        }
    }

    /// `primary.opacity(a)` vom Mac: schwarz (hell) bzw. weiß (dunkel) mit Deckkraft.
    pub fn primary(&self, a: f32) -> Color32 {
        let v = if self.dark { 255 } else { 0 };
        Color32::from_rgba_unmultiplied(v, v, v, (a * 255.0) as u8)
    }
}

pub fn media_color(m: Media) -> Color32 {
    rgb(mc_model::kind::media_color(m))
}

pub fn tint(kind: NodeKind) -> Color32 {
    rgb(kind.tint())
}

pub fn icon(kind: NodeKind) -> &'static str {
    use NodeKind::*;
    match kind {
        Camera => ph::VIDEO_CAMERA,
        Microphone => ph::MICROPHONE,
        Screen => ph::MONITOR,
        Window => ph::APP_WINDOW,
        SystemAudio => ph::SPEAKER_HIGH,
        TestPattern => ph::GRID_NINE,
        TestTone => ph::WAVEFORM,
        Guest => ph::USER_SOUND,
        GuestScreen => ph::SCREENCAST,
        AudioEffect => ph::SLIDERS_HORIZONTAL,
        VoiceCleanup => ph::MICROPHONE_STAGE,
        BackgroundEffect => ph::USER_FOCUS,
        MirrorEffect => ph::FLIP_HORIZONTAL,
        FilterEffect => ph::MAGIC_WAND,
        LogoOverlay => ph::IMAGE_SQUARE,
        TextOverlay => ph::TEXT_T,
        Compositing => ph::STACK,
        FileRecorder => ph::RECORD,
        VirtualCamera => ph::WEBCAM,
        Stream => ph::BROADCAST,
    }
}

/// Regular, semibold and bold cut of the font the desktop uses for "sans-serif" (Mac: SF Pro).
/// A variable font has every weight in one file, which the text renderer cannot select from;
/// there a common family with separate files is taken instead, so headings still stand out.
fn interface_fonts() -> Option<[(Vec<u8>, u32); 3]> {
    use mc_engine::platform::fonts::{find, FontFile};
    let cuts = |pattern: &str| -> Option<[FontFile; 3]> { Some([find(pattern)?, find(&format!("{pattern}:demibold"))?, find(&format!("{pattern}:bold"))?]) };
    let separate = |c: &[FontFile; 3]| c[0].path != c[2].path;
    let mut chosen = cuts("sans-serif");
    if !chosen.as_ref().is_some_and(separate) {
        const FAMILIES: [&str; 10] = ["Inter", "Noto Sans", "Cantarell", "Open Sans", "Roboto", "Ubuntu", "Fira Sans", "Source Sans 3", "DejaVu Sans", "Liberation Sans"];
        let named = FAMILIES.iter().filter_map(|name| cuts(name).filter(|c| c[0].family.to_lowercase().contains(&name.to_lowercase()))).find(separate);
        chosen = named.or(chosen);
    }
    let [regular, semibold, bold] = chosen?;
    let read = |f: &FontFile| std::fs::read(&f.path).ok().map(|bytes| (bytes, f.index));
    Some([read(&regular)?, read(&semibold)?, read(&bold)?])
}

/// The desktop's own font, semibold and bold as families of their own, Phosphor symbols as
/// fallback. Without fontconfig the fonts that come with egui are used throughout.
pub fn install_fonts(ctx: &egui::Context) {
    let mut fonts = FontDefinitions::default();
    let built_in: Vec<String> = fonts.families.get(&FontFamily::Proportional).cloned().unwrap_or_default();
    let mut semibold = vec![];
    let mut bold = vec![];
    if let Some([regular, sb, b]) = interface_fonts() {
        let data = |(bytes, index): (Vec<u8>, u32)| {
            let mut d = FontData::from_owned(bytes);
            d.index = index;
            Arc::new(d)
        };
        fonts.font_data.insert("ui".into(), data(regular));
        fonts.families.get_mut(&FontFamily::Proportional).unwrap().insert(0, "ui".into());
        fonts.font_data.insert("ui-semibold".into(), data(sb));
        semibold.push("ui-semibold".to_string());
        fonts.font_data.insert("ui-bold".into(), data(b));
        bold.push("ui-bold".to_string());
    }
    egui_phosphor::add_to_fonts(&mut fonts, egui_phosphor::Variant::Regular);
    let mut fill = egui_phosphor::Variant::Fill.font_data();
    fill.tweak.y_offset_factor = 0.0;
    fonts.font_data.insert("phosphor-fill".into(), Arc::new(fill));
    // After the chosen cut: symbols, then the built-in fonts for anything it lacks
    for family in [&mut semibold, &mut bold] {
        family.push("phosphor".into());
        family.extend(built_in.iter().cloned());
    }
    fonts.families.insert(FontFamily::Name("semibold".into()), semibold);
    fonts.families.insert(FontFamily::Name("bold".into()), bold);
    fonts.families.insert(FontFamily::Name("fill".into()), vec!["phosphor-fill".into()]);
    ctx.set_fonts(fonts);
}

/// The symbol of a node with its font (Phosphor, filled).
pub fn node_symbol(kind: NodeKind, size: f32) -> (&'static str, FontId) {
    (icon(kind), filled(size))
}

pub fn regular(size: f32) -> FontId {
    FontId::new(size, FontFamily::Proportional)
}

pub fn semibold(size: f32) -> FontId {
    FontId::new(size, FontFamily::Name("semibold".into()))
}

pub fn bold(size: f32) -> FontId {
    FontId::new(size, FontFamily::Name("bold".into()))
}

pub fn filled(size: f32) -> FontId {
    FontId::new(size, FontFamily::Name("fill".into()))
}

pub fn mono(size: f32) -> FontId {
    FontId::new(size, FontFamily::Monospace)
}

/// Grundstil: macOS-Größen (body 13, caption 10), Akzentfarbe, runde Ecken.
pub fn apply_style(ctx: &egui::Context) {
    let p = Palette::get(ctx);
    ctx.style_mut(|s| {
        s.text_styles.insert(egui::TextStyle::Body, regular(13.0));
        s.text_styles.insert(egui::TextStyle::Button, regular(13.0));
        s.text_styles.insert(egui::TextStyle::Small, regular(11.0));
        s.text_styles.insert(egui::TextStyle::Heading, semibold(17.0));
        s.text_styles.insert(egui::TextStyle::Monospace, mono(12.0));
        s.spacing.item_spacing = egui::vec2(8.0, 6.0);
        s.spacing.button_padding = egui::vec2(8.0, 3.0);
        s.spacing.interact_size.y = 22.0;
        s.visuals.selection.bg_fill = p.accent;
        s.visuals.selection.stroke.color = Color32::WHITE;
        s.visuals.hyperlink_color = p.accent;
        s.visuals.widgets.noninteractive.corner_radius = 6.into();
        s.visuals.widgets.inactive.corner_radius = 6.into();
        s.visuals.widgets.hovered.corner_radius = 6.into();
        s.visuals.widgets.active.corner_radius = 6.into();
        s.visuals.window_corner_radius = 10.into();
        s.visuals.panel_fill = p.window;
        s.visuals.extreme_bg_color = if p.dark { Color32::from_rgb(0x24, 0x24, 0x26) } else { Color32::WHITE };
    });
}
