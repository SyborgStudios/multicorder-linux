//! Bausteine wie in der Mac-App: Symbolkachel, Pegelanzeige, Fader, kleine Knöpfe.

use crate::theme::{self, Palette};
use eframe::egui::{self, Color32, Pos2, Rect, Sense, Stroke, Vec2};
use mc_engine::meters::{to_db, Level};

/// Is a dialog over the window (as of the frame before)? Keys then belong to it and not to what
/// lies behind – also while none of its fields has the focus, which `wants_keyboard_input` alone
/// would not tell.
pub fn modal_is_open(ctx: &egui::Context) -> bool {
    ctx.memory(|m| m.top_modal_layer().is_some())
}

/// Symbolkachel, flach: einfarbig, weißes Symbol.
pub fn icon_tile(painter: &egui::Painter, rect: Rect, color: Color32, icon: &str, radius: f32, icon_size: f32) {
    painter.rect_filled(rect, radius, color);
    painter.text(rect.center(), egui::Align2::CENTER_CENTER, icon, theme::filled(icon_size), Color32::WHITE);
}

/// Die Kachel eines Nodes: flach, mit dem Symbol seiner Art.
pub fn node_tile(painter: &egui::Painter, rect: Rect, color: Color32, kind: mc_model::NodeKind, radius: f32, icon_size: f32) {
    painter.rect_filled(rect, radius, color);
    let (glyph, font) = theme::node_symbol(kind, icon_size * 1.05);
    painter.text(rect.center(), egui::Align2::CENTER_CENTER, glyph, font, Color32::WHITE);
}

fn meter_color(db: f32) -> Color32 {
    if db >= -6.0 {
        Color32::from_rgb(0xFF, 0xCC, 0x33).lerp_to_gamma(Color32::from_rgb(0xFF, 0x4D, 0x40), ((db + 6.0) / 6.0).clamp(0.0, 1.0))
    } else if db >= -18.0 {
        Color32::from_rgb(0x33, 0xCC, 0x73).lerp_to_gamma(Color32::from_rgb(0xFF, 0xCC, 0x33), ((db + 18.0) / 12.0).clamp(0.0, 1.0))
    } else {
        Color32::from_rgb(0x33, 0xCC, 0x73)
    }
}

fn db_fraction(linear: f32) -> f32 {
    ((to_db(linear) + 60.0) / 60.0).clamp(0.0, 1.0)
}

/// Pegelanzeige (−60…0 dB): Spitze durchscheinend, RMS voll, Spitzenmarke, rote Clip-Kappe.
pub fn meter(painter: &egui::Painter, rect: Rect, level: Level, horizontal: bool, p: &Palette) {
    let thickness = if horizontal { rect.height() } else { rect.width() };
    let radius = (thickness / 2.0).min(3.0);
    painter.rect_filled(rect, radius, p.primary(0.08));
    let bar = |frac: f32| -> Rect {
        if horizontal {
            Rect::from_min_size(rect.min, Vec2::new(rect.width() * frac, rect.height()))
        } else {
            Rect::from_min_max(Pos2::new(rect.left(), rect.bottom() - rect.height() * frac), rect.max)
        }
    };
    let peak = db_fraction(level.peak);
    let rms = db_fraction(level.rms);
    if peak > 0.0 {
        let c = meter_color(to_db(level.peak));
        painter.rect_filled(bar(peak), radius, c.gamma_multiply(0.45));
    }
    if rms > 0.0 {
        painter.rect_filled(bar(rms), radius, meter_color(to_db(level.rms)));
    }
    if peak > 0.02 {
        let m = Color32::from_white_alpha(217);
        if horizontal {
            let x = rect.left() + rect.width() * peak;
            painter.line_segment([Pos2::new(x, rect.top()), Pos2::new(x, rect.bottom())], Stroke::new(1.5_f32, m));
        } else {
            let y = rect.bottom() - rect.height() * peak;
            painter.line_segment([Pos2::new(rect.left(), y), Pos2::new(rect.right(), y)], Stroke::new(1.5_f32, m));
        }
    }
    if level.clipping {
        let cap = if horizontal {
            Rect::from_min_max(Pos2::new(rect.right() - 4.0, rect.top()), rect.max)
        } else {
            Rect::from_min_max(rect.min, Pos2::new(rect.right(), rect.top() + 4.0))
        };
        painter.rect_filled(cap, radius, Color32::from_rgb(0xFF, 0x4D, 0x40));
    }
}

/// Senkrechter Fader −60…+12 dB; ganz unten = −∞. Relatives Ziehen, Alt = fein, Doppelklick = 0 dB.
pub fn fader(ui: &mut egui::Ui, size: Vec2, value_db: &mut f64, p: &Palette) -> egui::Response {
    let (rect, mut resp) = ui.allocate_exact_size(size, Sense::click_and_drag());
    let painter = ui.painter_at(rect.expand(4.0));
    let track_top = rect.top() + 8.0;
    let track_bottom = rect.bottom() - 8.0;
    let to_y = |db: f64| -> f32 {
        let d = db.clamp(mc_model::mix::MIN_GAIN_DB, mc_model::mix::MAX_GAIN_DB);
        let f = ((d - mc_model::mix::MIN_GAIN_DB) / (mc_model::mix::MAX_GAIN_DB - mc_model::mix::MIN_GAIN_DB)) as f32;
        track_bottom - (track_bottom - track_top) * f
    };
    let cx = rect.center().x;
    painter.rect_filled(Rect::from_center_size(Pos2::new(cx, (track_top + track_bottom) / 2.0), Vec2::new(4.0, track_bottom - track_top)), 2.0, p.primary(0.15));
    let zero = to_y(0.0);
    painter.line_segment([Pos2::new(cx - 8.0, zero), Pos2::new(cx + 8.0, zero)], Stroke::new(1.0_f32, p.primary(0.45)));
    if resp.dragged() {
        let fine = if ui.input(|i| i.modifiers.alt) { 0.25 } else { 1.0 };
        let dy = resp.drag_delta().y * fine;
        let per_px = (mc_model::mix::MAX_GAIN_DB - mc_model::mix::MIN_GAIN_DB) / (track_bottom - track_top) as f64;
        let base = if *value_db <= -90.0 { mc_model::mix::MIN_GAIN_DB } else { *value_db };
        let raw = (base - dy as f64 * per_px).clamp(mc_model::mix::MIN_GAIN_DB, mc_model::mix::MAX_GAIN_DB);
        *value_db = if raw <= mc_model::mix::MIN_GAIN_DB + 0.5 { mc_model::mix::SILENT_DB } else { raw };
        resp.mark_changed();
    }
    if resp.double_clicked() {
        *value_db = 0.0;
        resp.mark_changed();
    }
    let ky = if *value_db <= -90.0 { track_bottom } else { to_y(*value_db) };
    let knob = Rect::from_center_size(Pos2::new(cx, ky), Vec2::new(28.0, 16.0));
    painter.rect_filled(knob.translate(Vec2::new(0.0, 1.0)), 4.0, Color32::from_black_alpha(50));
    painter.rect(knob, 4.0, if p.dark { Color32::from_rgb(0x9A, 0x9A, 0x9E) } else { Color32::WHITE }, Stroke::new(1.0_f32, p.primary(0.25)), egui::StrokeKind::Inside);
    painter.line_segment([Pos2::new(knob.left() + 5.0, ky), Pos2::new(knob.right() - 5.0, ky)], Stroke::new(1.5_f32, p.primary(0.7)));
    resp
}

/// Kleiner Umschalter (M/S, Fußknöpfe): aus = primary 7–10 %, an = Farbe.
pub fn toggle_chip(ui: &mut egui::Ui, size: Vec2, text: &str, on: bool, on_color: Color32, on_text: Color32, p: &Palette) -> egui::Response {
    let (rect, resp) = ui.allocate_exact_size(size, Sense::click());
    let bg = if on { on_color } else { p.primary(if resp.hovered() { 0.16 } else { 0.10 }) };
    ui.painter().rect_filled(rect, 4.0, bg);
    let fg = if on { on_text } else { p.secondary };
    ui.painter().text(rect.center(), egui::Align2::CENTER_CENTER, text, theme::bold(10.0), fg);
    resp
}

/// Segment-Umschalter wie der Mac-Picker.
pub fn segmented<T: PartialEq + Copy>(ui: &mut egui::Ui, value: &mut T, items: &[(T, String)], p: &Palette) -> bool {
    let mut changed = false;
    let font = theme::regular(12.0);
    let widths: Vec<f32> = items
        .iter()
        .map(|(_, l)| ui.fonts(|f| f.layout_no_wrap(l.clone(), font.clone(), Color32::WHITE).size().x) + 22.0)
        .collect();
    let total: f32 = widths.iter().sum::<f32>() + 4.0;
    let (rect, _) = ui.allocate_exact_size(Vec2::new(total, 24.0), Sense::hover());
    ui.painter().rect_filled(rect, 7.0, p.primary(0.07));
    let mut x = rect.left() + 2.0;
    for ((v, label), w) in items.iter().zip(widths) {
        let r = Rect::from_min_size(Pos2::new(x, rect.top() + 2.0), Vec2::new(w, 20.0));
        let resp = ui.interact(r, ui.id().with(label), Sense::click());
        let selected = *v == *value;
        if selected {
            ui.painter().rect_filled(r, 5.0, if p.dark { Color32::from_rgb(0x63, 0x63, 0x66) } else { Color32::WHITE });
        } else if resp.hovered() {
            ui.painter().rect_filled(r, 5.0, p.primary(0.05));
        }
        ui.painter().text(r.center(), egui::Align2::CENTER_CENTER, label, font.clone(), if selected { p.text } else { p.secondary });
        if resp.clicked() && !selected {
            *value = *v;
            changed = true;
        }
        x += w;
    }
    changed
}

/// Abschnittstitel im Live-Bereich: caption semibold, GROSS, sekundär.
pub fn section_title(ui: &mut egui::Ui, text: &str, p: &Palette) {
    ui.label(egui::RichText::new(text.to_uppercase()).font(theme::semibold(10.5)).color(p.secondary));
}

/// Einzeiliger Text, bei Platzmangel mit „…“ gekürzt.
pub fn one_line(ui: &egui::Ui, text: &str, font: egui::FontId, color: Color32, max_width: f32) -> std::sync::Arc<egui::Galley> {
    let mut job = egui::text::LayoutJob::simple_singleline(text.to_string(), font, color);
    job.wrap = egui::text::TextWrapping { max_width, max_rows: 1, break_anywhere: true, overflow_character: Some('…') };
    ui.fonts(|f| f.layout_job(job))
}
