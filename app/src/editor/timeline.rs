//! Die Zeitleiste (Mac: `Editor/UI/TimelineView.swift`, `TimelineInput.swift`,
//! `TimelineLayout.swift`): Werkzeugleiste, Lineal, Szenenspur, Spurköpfe, Clips mit Filmstreifen
//! und Wellenform, Übergänge, Abspielkopf; Ziehen, Trimmen, Blenden, Szenen verschieben,
//! Rahmen-Auswahl, Ablegen aus der Bibliothek, Kontextmenüs und Tasten.

use super::{ClipEffectKind, Drag, DragItem, Tool, TitlePreset};
use crate::app::App;
use crate::theme::{self, Palette};
use eframe::egui::{self, Color32, CornerRadius, Pos2, Rect, Sense, Stroke, Vec2};
use egui_phosphor::regular as ph;
use mc_model::composition::LayoutPreset;
use mc_model::edit::*;
use mc_model::i18n::tr;
use mc_model::{Media, NodeKind, Uuid};
use std::collections::HashSet;

pub const HEADER_W: f32 = 132.0;
pub const RULER_H: f32 = 24.0;
pub const SCENE_H: f32 = 28.0;
pub const VIDEO_H: f32 = 58.0;
pub const AUDIO_H: f32 = 44.0;
pub const DIVIDER: f32 = 8.0;
pub const TOOLBAR_H: f32 = 32.0;
const EDGE: f32 = 10.0;
const FADE_INSET: f32 = 16.0;
const SNAP_PX: f32 = 8.0;
const LANES_TOP: f32 = RULER_H + SCENE_H;

#[derive(Clone)]
pub struct Row {
    pub track: EditTrack,
    pub y: f32,
    pub h: f32,
}

/// Zeilen der Spuren: Video oben (oberste Spur zuerst), dann Ton. `y` relativ zum Bereich.
pub fn rows(tl: &EditTimeline, scroll_y: f32) -> (Vec<Row>, f32, f32) {
    let mut out = Vec::new();
    let mut y = LANES_TOP - scroll_y;
    for t in tl.video_tracks().into_iter().rev() {
        out.push(Row { track: t.clone(), y, h: VIDEO_H });
        y += VIDEO_H;
    }
    let divider = y;
    y += DIVIDER;
    for t in tl.audio_tracks() {
        out.push(Row { track: t.clone(), y, h: AUDIO_H });
        y += AUDIO_H;
    }
    (out, divider, y + scroll_y - LANES_TOP)
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Zone {
    Body,
    Leading,
    Trailing,
    FadeIn,
    FadeOut,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Hit {
    Ruler,
    Scene(Uuid),
    SceneEdge(Uuid),
    SceneLane,
    Clip(Uuid, Zone),
    Transition(Uuid),
    Gap(Uuid, EditTime),
    Empty(Option<Uuid>),
}

/// Geometrie und Trefferprüfung in Koordinaten relativ zur Spurfläche (x ab dem Spurkopf).
struct Geo<'a> {
    app: &'a App,
    tl: &'a EditTimeline,
    rows: Vec<Row>,
}

impl<'a> Geo<'a> {
    fn new(app: &'a App, tl: &'a EditTimeline) -> Self {
        Geo { app, tl, rows: rows(tl, app.editor.scroll_y).0 }
    }
    fn row_at(&self, y: f32) -> Option<&Row> {
        self.rows.iter().find(|r| y >= r.y && y < r.y + r.h)
    }
    fn row_of(&self, track: Uuid) -> Option<&Row> {
        self.rows.iter().find(|r| r.track.id == track)
    }
    fn clip_rect(&self, c: &EditClip) -> Option<Rect> {
        let r = self.row_of(c.track_id)?;
        let x = self.app.editor.x_of(c.start);
        let w = seconds(c.duration) as f32 * self.app.editor.pps;
        Some(Rect::from_min_size(Pos2::new(x, r.y + 2.0), Vec2::new(w, r.h - 4.0)))
    }
    fn transition_rect(&self, c: &EditClip) -> Option<Rect> {
        let t = c.transition?;
        let r = self.clip_rect(c)?;
        let w = (seconds(t.duration) as f32 * self.app.editor.pps).max(16.0);
        Some(Rect::from_min_size(Pos2::new(r.left() - w / 2.0, r.center().y - 9.0), Vec2::new(w, 18.0)))
    }
    fn scene_rect(&self, i: usize) -> Rect {
        let cue = &self.tl.scenes[i];
        let end = self.tl.scenes.get(i + 1).map(|s| s.time).unwrap_or_else(|| self.tl.duration().max(cue.time + 2 * TICKS));
        let x = self.app.editor.x_of(cue.time);
        let w = (seconds(end - cue.time) as f32 * self.app.editor.pps).max(24.0);
        Rect::from_min_size(Pos2::new(x, RULER_H + 3.0), Vec2::new(w, SCENE_H - 6.0))
    }
    fn fade_handle(&self, c: &EditClip, fade_in: bool) -> Option<Pos2> {
        let r = self.clip_rect(c)?;
        if r.width() <= 2.0 * FADE_INSET + 8.0 {
            return None;
        }
        let fade = seconds(if fade_in { c.fade_in } else { c.fade_out }) as f32 * self.app.editor.pps;
        let off = fade.max(FADE_INSET);
        let x = if fade_in { (r.left() + off).min(r.center().x) } else { (r.right() - off).max(r.center().x) };
        Some(Pos2::new(x, r.top()))
    }
    fn hit(&self, p: Pos2) -> Hit {
        if p.y < RULER_H {
            return Hit::Ruler;
        }
        if p.y < LANES_TOP {
            for i in (0..self.tl.scenes.len()).rev() {
                let r = self.scene_rect(i);
                if (p.x - r.left()).abs() <= 5.0 {
                    return Hit::SceneEdge(self.tl.scenes[i].id);
                }
                if r.contains(p) {
                    return Hit::Scene(self.tl.scenes[i].id);
                }
            }
            return Hit::SceneLane;
        }
        let Some(row) = self.row_at(p.y) else { return Hit::Empty(None) };
        let clips = self.tl.clips_on(row.track.id);
        for c in &clips {
            if self.transition_rect(c).is_some_and(|r| r.expand(2.0).contains(p)) {
                return Hit::Transition(c.id);
            }
        }
        let selected = self.app.editor.displayed_selection(self.tl);
        for c in &clips {
            let Some(r) = self.clip_rect(c) else { continue };
            if !r.expand2(Vec2::new(2.0, 0.0)).contains(p) {
                continue;
            }
            if selected.contains(&c.id) && p.y <= r.top() + 8.0 {
                for fade_in in [true, false] {
                    if self.fade_handle(c, fade_in).is_some_and(|h| (p.x - h.x).abs() <= 7.0) {
                        return Hit::Clip(c.id, if fade_in { Zone::FadeIn } else { Zone::FadeOut });
                    }
                }
            }
            let edge = EDGE.min(r.width() / 3.0);
            if p.x <= r.left() + edge {
                return Hit::Clip(c.id, Zone::Leading);
            }
            if p.x >= r.right() - edge {
                return Hit::Clip(c.id, Zone::Trailing);
            }
            return Hit::Clip(c.id, Zone::Body);
        }
        let t = self.app.editor.time_at(p.x);
        if self.tl.gap(row.track.id, t).is_some() {
            return Hit::Gap(row.track.id, t);
        }
        Hit::Empty(Some(row.track.id))
    }
    fn clips_in(&self, area: Rect) -> HashSet<Uuid> {
        self.tl.clips.iter().filter(|c| self.clip_rect(c).is_some_and(|r| r.intersects(area))).map(|c| c.id).collect()
    }
}

fn ruler_step(pps: f32) -> f64 {
    let steps = [0.1, 0.2, 0.5, 1.0, 2.0, 5.0, 10.0, 15.0, 30.0, 60.0, 120.0, 300.0, 600.0, 900.0, 1800.0, 3600.0];
    *steps.iter().find(|s| (**s as f32) * pps >= 70.0).unwrap_or(&3600.0)
}

fn clip_color(c: &EditClip) -> Color32 {
    match c.content {
        ClipContent::Audio { .. } => theme::media_color(Media::Audio),
        ClipContent::Title(_) => theme::tint(NodeKind::TextOverlay),
        ClipContent::Logo(_) => theme::tint(NodeKind::LogoOverlay),
        _ => theme::media_color(Media::Video),
    }
}

fn clip_name(tl: &EditTimeline, c: &EditClip) -> String {
    match &c.content {
        ClipContent::Title(t) => if t.title.is_empty() { tr("Text", "Text").to_string() } else { t.title.clone() },
        ClipContent::Logo(l) => l.logo.clone().unwrap_or_else(|| "Logo".into()),
        _ => c.media_id().and_then(|m| tl.media(m)).map(|m| m.name.clone()).unwrap_or_default(),
    }
}

fn icon_button(ui: &mut egui::Ui, icon: &str, on: bool, enabled: bool, tip: &str, p: &Palette) -> bool {
    let (rect, resp) = ui.allocate_exact_size(Vec2::new(26.0, 22.0), Sense::click());
    if on {
        ui.painter().rect_filled(rect, 5.0, p.accent);
    } else if resp.hovered() && enabled {
        ui.painter().rect_filled(rect, 5.0, p.primary(0.07));
    }
    let color = if on { Color32::WHITE } else if enabled { p.text } else { p.tertiary };
    ui.painter().text(rect.center(), egui::Align2::CENTER_CENTER, icon, theme::regular(15.0), color);
    resp.on_hover_text(tip).clicked() && enabled
}

fn toolbar(app: &mut App, ui: &mut egui::Ui, p: &Palette) {
    ui.horizontal_centered(|ui| {
        ui.add_space(8.0);
        ui.spacing_mut().item_spacing.x = 2.0;
        let e = &app.editor;
        let (select, blade, snap) = (e.tool == Tool::Select, e.tool == Tool::Blade, e.snapping);
        let has_sel = !e.selected_clips.is_empty();
        if icon_button(ui, ph::CURSOR, select, true, tr("Auswählen (A)", "Select (A)"), p) {
            app.editor.tool = Tool::Select;
        }
        if icon_button(ui, ph::SCISSORS, blade, true, tr("Klinge (B)", "Blade (B)"), p) {
            app.editor.tool = Tool::Blade;
        }
        ui.add_space(10.0);
        if icon_button(ui, ph::MAGNET, snap, true, tr("Einrasten (N)", "Snapping (N)"), p) {
            app.editor.snapping = !app.editor.snapping;
        }
        ui.add_space(10.0);
        if icon_button(ui, ph::SPLIT_HORIZONTAL, false, true, tr("Am Abspielkopf teilen (Strg+B)", "Split at Playhead (Ctrl+B)"), p) {
            app.split_at_playhead();
        }
        let link_tip = if app.link_would_link() { tr("Verknüpfen (Strg+L)", "Link (Ctrl+L)") } else { tr("Verknüpfung lösen (Strg+L)", "Unlink (Ctrl+L)") };
        if icon_button(ui, ph::LINK, false, has_sel, link_tip, p) {
            app.toggle_link();
        }
        if icon_button(ui, ph::SQUARES_FOUR, false, true, tr("Übergang am Schnitt (Strg+T)", "Transition at the Cut (Ctrl+T)"), p) {
            app.add_transition(TransitionKind::Dissolve, None);
        }
        if icon_button(ui, ph::LAYOUT, false, !app.project.edit.layout_track_ids().is_empty(), tr("Szene am Abspielkopf", "Scene at Playhead"), p) {
            app.add_scene(None, None);
        }
        let can_delete = has_sel || app.editor.selected_scene.is_some() || app.editor.selected_transition.is_some() || app.editor.selected_gap.is_some() || app.editor.marked_range().is_some();
        if icon_button(ui, ph::TRASH, false, can_delete, tr("Löschen (Entf)", "Delete (Del)"), p) {
            app.delete_selection(false);
        }
        ui.add_space(10.0);
        if icon_button(ui, ph::ARROW_LINE_RIGHT, false, true, tr("Eingang setzen (I)", "Mark In (I)"), p) {
            app.mark_in();
        }
        if icon_button(ui, ph::ARROW_LINE_LEFT, false, true, tr("Ausgang setzen (O)", "Mark Out (O)"), p) {
            app.mark_out();
        }
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            ui.add_space(8.0);
            if icon_button(ui, ph::ARROWS_OUT_LINE_HORIZONTAL, false, true, tr("Alles zeigen (Umschalt+Z)", "Zoom to Fit (Shift+Z)"), p) {
                app.zoom_to_fit();
            }
            if icon_button(ui, ph::MAGNIFYING_GLASS_PLUS, false, true, tr("Vergrößern", "Zoom In"), p) {
                app.zoom(1.5, None);
            }
            // Zoom-Regler (logarithmisch)
            let (lo, hi) = app.zoom_limits();
            let mut z = (app.editor.pps.clamp(lo, hi) / lo).ln() / (hi / lo).ln();
            ui.spacing_mut().slider_width = 110.0;
            if ui.add(egui::Slider::new(&mut z, 0.0..=1.0).show_value(false)).changed() {
                let target = lo * (hi / lo).powf(z);
                let factor = target / app.editor.pps;
                app.zoom(factor, None);
            }
            if icon_button(ui, ph::MAGNIFYING_GLASS_MINUS, false, true, tr("Verkleinern", "Zoom Out"), p) {
                app.zoom(1.0 / 1.5, None);
            }
        });
    });
}

/// Wo Dateien aus dem Dateimanager landen, wenn sie auf der Zeitleiste losgelassen werden.
pub fn drop_target_for_files(app: &App, pos: Pos2) -> Option<(EditTime, Option<usize>, Option<usize>)> {
    let area: Rect = app.editor.lanes_rect?;
    if !area.contains(pos) {
        return None;
    }
    let tl = &app.project.edit;
    let local = pos - area.min.to_vec2();
    let t = tl.snap_to_frame(app.editor.time_at(local.x)).max(0);
    let geo = Geo::new(app, tl);
    let row = geo.row_at(local.y);
    let idx = row.and_then(|r| tl.track_index(r.track.id));
    let video = row.filter(|r| r.track.kind == TrackKind::Video).and(idx);
    let audio = row.filter(|r| r.track.kind == TrackKind::Audio).and(idx);
    Some((t, video, audio))
}

pub fn show(app: &mut App, ui: &mut egui::Ui, p: &Palette) {
    app.editor.timeline_height = ui.available_height();
    let full = ui.max_rect();
    // Werkzeugleiste
    let bar = Rect::from_min_size(full.min, Vec2::new(full.width(), TOOLBAR_H));
    ui.allocate_new_ui(egui::UiBuilder::new().max_rect(bar), |ui| toolbar(app, ui, p));
    ui.painter().hline(full.x_range(), bar.bottom(), Stroke::new(1.0_f32, p.primary(0.08)));
    let area = Rect::from_min_max(Pos2::new(full.left(), bar.bottom()), full.max);
    let header = Rect::from_min_max(area.min, Pos2::new(area.left() + HEADER_W, area.bottom()));
    let lanes = Rect::from_min_max(Pos2::new(header.right(), area.top()), area.max);
    app.editor.lane_width = lanes.width();
    app.editor.lanes_rect = Some(lanes);
    let tl = app.shown_edit().clone();
    let (row_list, divider_y, content_h) = rows(&tl, app.editor.scroll_y);

    // ---------- Eingabe (vor dem Zeichnen, damit die Vorschau sofort stimmt) ----------
    let resp = ui.interact(lanes, ui.id().with("lanes"), Sense::click_and_drag());
    input(app, ui, &resp, lanes);
    drop_from_library(app, ui, lanes);
    // Scrollen und Zoomen
    if resp.hovered() || ui.rect_contains_pointer(header) {
        let (scroll, zoom, ctrl, shift) = ui.input(|i| (i.raw_scroll_delta, i.zoom_delta(), i.modifiers.ctrl, i.modifiers.shift));
        let pointer_x = ui.input(|i| i.pointer.hover_pos()).map(|p| p.x - lanes.left());
        if ctrl && scroll.y != 0.0 {
            app.zoom(if scroll.y > 0.0 { 1.15 } else { 1.0 / 1.15 }, pointer_x);
        } else if zoom != 1.0 {
            app.zoom(zoom, pointer_x);
        } else {
            let (dx, dy) = if shift { (scroll.y, 0.0) } else { (scroll.x, scroll.y) };
            app.editor.scroll_x = (app.editor.scroll_x - dx).max(0.0);
            let max_y = (content_h - (area.height() - LANES_TOP) + 20.0).max(0.0);
            app.editor.scroll_y = (app.editor.scroll_y - dy).clamp(0.0, max_y);
        }
    }
    let tl = app.shown_edit().clone();
    let (row_list2, _, _) = rows(&tl, app.editor.scroll_y);
    let _ = row_list;
    let row_list = row_list2;

    // ---------- Zeichnen ----------
    let painter = ui.painter_at(area);
    let geo = Geo::new(app, &tl);
    let to_screen = |r: Rect| r.translate(lanes.min.to_vec2());
    // Spurhintergründe abwechselnd
    for (i, r) in row_list.iter().enumerate() {
        let rr = Rect::from_min_size(Pos2::new(lanes.left(), area.top() + r.y), Vec2::new(lanes.width(), r.h));
        painter.rect_filled(rr, 0.0, p.primary(if i % 2 == 0 { 0.035 } else { 0.06 }));
    }
    let div = Rect::from_min_size(Pos2::new(area.left(), area.top() + divider_y), Vec2::new(area.width(), DIVIDER));
    painter.rect_filled(div, 0.0, p.primary(0.10));
    // Markierter Bereich
    if let (Some(a), Some(b)) = (app.editor.in_point, app.editor.out_point) {
        let (x0, x1) = (lanes.left() + app.editor.x_of(a), lanes.left() + app.editor.x_of(b));
        painter.rect_filled(Rect::from_x_y_ranges(x0..=x1, area.top()..=area.bottom()), 0.0, p.accent.gamma_multiply(0.10));
    }
    let painter_lanes = ui.painter_at(Rect::from_min_max(Pos2::new(lanes.left(), area.top() + LANES_TOP), lanes.max));
    // Lücken: unter dem Zeiger leicht getönt (ein Klick wählt sie), gewählt gestrichelt mit dem, was Entf tut
    let gap_rect = |track: Uuid, range: (EditTime, EditTime)| {
        let row = geo.row_of(track)?;
        let (x0, x1) = (lanes.left() + app.editor.x_of(range.0), lanes.left() + app.editor.x_of(range.1));
        Some(Rect::from_x_y_ranges(x0..=x1, area.top() + row.y + 2.0..=area.top() + row.y + row.h - 2.0))
    };
    let selected_gap = app.editor.selected_gap.and_then(|(track, t)| Some((track, tl.gap(track, t)?)));
    let hovered_gap = match (app.editor.tool, resp.hover_pos().map(|pos| geo.hit(pos - Vec2::new(lanes.left(), area.top())))) {
        (Tool::Select, Some(Hit::Gap(track, t))) => tl.gap(track, t).map(|g| (track, g)),
        _ => None,
    };
    if let Some(r) = hovered_gap.filter(|g| Some(*g) != selected_gap).and_then(|(track, g)| gap_rect(track, g)) {
        painter_lanes.rect_filled(r, 5.0, p.accent.gamma_multiply(0.08));
    }
    if let Some(r) = selected_gap.and_then(|(track, g)| gap_rect(track, g)) {
        painter_lanes.rect_filled(r, 5.0, p.accent.gamma_multiply(0.18));
        let corners = [r.left_top(), r.right_top(), r.right_bottom(), r.left_bottom(), r.left_top()];
        painter_lanes.extend(egui::Shape::dashed_line(&corners, Stroke::new(1.5_f32, p.accent), 4.0, 3.0));
        if r.width() > 130.0 {
            painter_lanes.text(r.center(), egui::Align2::CENTER_CENTER, format!("Entf  {}", tr("Lücke schließen", "Close Gap")), theme::semibold(11.0), p.accent);
        }
    }
    let selected = app.editor.displayed_selection(&tl);
    for c in &tl.clips {
        let Some(r) = geo.clip_rect(c) else { continue };
        let r = r.translate(Vec2::new(lanes.left(), area.top()));
        if r.right() < lanes.left() || r.left() > lanes.right() {
            continue;
        }
        draw_clip(app, &painter_lanes, &tl, c, r, selected.contains(&c.id), p);
    }
    // Übergänge
    for c in &tl.clips {
        let Some(r) = geo.transition_rect(c) else { continue };
        let r = r.translate(Vec2::new(lanes.left(), area.top()));
        let sel = app.editor.selected_transition == Some(c.id);
        painter_lanes.rect_filled(r, 5.0, if sel { p.yellow } else { Color32::from_rgba_unmultiplied(255, 255, 255, 220) });
        painter_lanes.rect_stroke(r, 5.0, Stroke::new(1.0_f32, Color32::from_black_alpha(90)), egui::StrokeKind::Inside);
        painter_lanes.text(r.center(), egui::Align2::CENTER_CENTER, ph::SQUARES_FOUR, theme::regular(11.0), Color32::from_gray(40));
    }
    // Ablege-Vorschau
    if let Some(preview) = app.editor.drop_preview {
        let r = to_screen(preview).translate(Vec2::new(0.0, area.top() - lanes.top()));
        painter_lanes.rect_stroke(r, 5.0, Stroke::new(2.0_f32, p.accent), egui::StrokeKind::Inside);
        painter_lanes.rect_filled(r, 5.0, p.accent.gamma_multiply(0.15));
    }
    // Lineal
    let ruler = Rect::from_min_size(Pos2::new(lanes.left(), area.top()), Vec2::new(lanes.width(), RULER_H));
    painter.rect_filled(ruler, 0.0, p.window);
    let step = ruler_step(app.editor.pps);
    let minor = step / 5.0;
    let first = ((app.editor.scroll_x / app.editor.pps) as f64 / minor).floor() as i64;
    let last = (((app.editor.scroll_x + lanes.width()) / app.editor.pps) as f64 / minor).ceil() as i64;
    for k in first.max(0)..=last {
        let s = k as f64 * minor;
        let x = lanes.left() + s as f32 * app.editor.pps - app.editor.scroll_x;
        let major = k % 5 == 0;
        let h = if major { 9.0 } else { 4.0 };
        painter.vline(x, (ruler.bottom() - h)..=ruler.bottom(), Stroke::new(1.0_f32, p.primary(if major { 0.35 } else { 0.2 })));
        if major {
            let label = if step < 1.0 { format!("{:.1}", s) } else { super::short_time(s) };
            painter.text(Pos2::new(x + 3.0, ruler.top() + 4.0), egui::Align2::LEFT_TOP, label, theme::semibold(9.0), p.secondary);
        }
    }
    // Szenenspur
    let scene_lane = Rect::from_min_size(Pos2::new(lanes.left(), ruler.bottom()), Vec2::new(lanes.width(), SCENE_H));
    painter.rect_filled(scene_lane, 0.0, p.primary(0.03));
    let scene_color = Color32::from_rgb(0x6B, 0x66, 0xF2);
    for i in 0..tl.scenes.len() {
        let r = geo.scene_rect(i).translate(Vec2::new(lanes.left(), area.top()));
        let cue = &tl.scenes[i];
        let sel = app.editor.selected_scene == Some(cue.id);
        painter.rect_filled(r, 5.0, scene_color.gamma_multiply(if sel { 0.55 } else { 0.30 }));
        if sel {
            painter.rect_stroke(r, 5.0, Stroke::new(1.5_f32, scene_color), egui::StrokeKind::Inside);
        }
        let label = scene_label(&tl, cue);
        let g = crate::widgets::one_line(ui, &label, theme::semibold(10.0), Color32::WHITE, (r.width() - 10.0).max(0.0));
        painter.galley(Pos2::new(r.left() + 6.0, r.center().y - g.size().y / 2.0), g, Color32::WHITE);
    }
    // Spurköpfe
    let head_painter = ui.painter_at(Rect::from_min_max(Pos2::new(header.left(), area.top() + LANES_TOP), header.max));
    painter.rect_filled(Rect::from_min_size(header.min, Vec2::new(HEADER_W, LANES_TOP)), 0.0, p.window);
    painter.rect_filled(Rect::from_min_max(Pos2::new(header.left(), area.top() + LANES_TOP), header.max), 0.0, p.window);
    for r in &row_list {
        let y = area.top() + r.y;
        let rr = Rect::from_min_size(Pos2::new(header.left(), y), Vec2::new(HEADER_W, r.h));
        let color = if r.track.kind == TrackKind::Video { theme::media_color(Media::Video) } else { theme::media_color(Media::Audio) };
        head_painter.rect_filled(Rect::from_min_size(Pos2::new(rr.left() + 6.0, rr.top() + 6.0), Vec2::new(3.0, rr.height() - 12.0)), 1.5, color);
        head_painter.text(Pos2::new(rr.left() + 16.0, rr.center().y), egui::Align2::LEFT_CENTER, tl.display_name(&r.track), theme::semibold(12.0), p.text);
        head_painter.hline(rr.x_range(), rr.bottom(), Stroke::new(1.0_f32, p.primary(0.06)));
        // Sichtbar/stumm und Sperre
        let off_icon = if r.track.kind == TrackKind::Video { if r.track.is_off { ph::EYE_SLASH } else { ph::EYE } } else if r.track.is_off { ph::SPEAKER_SLASH } else { ph::SPEAKER_HIGH };
        let lock_icon = if r.track.is_locked { ph::LOCK } else { ph::LOCK_OPEN };
        let off_rect = Rect::from_center_size(Pos2::new(rr.right() - 46.0, rr.center().y), Vec2::splat(22.0));
        let lock_rect = Rect::from_center_size(Pos2::new(rr.right() - 20.0, rr.center().y), Vec2::splat(22.0));
        if off_rect.top() >= area.top() + LANES_TOP {
            let id = r.track.id;
            let ro = ui.interact(off_rect, ui.id().with(("off", id)), Sense::click());
            let rl = ui.interact(lock_rect, ui.id().with(("lock", id)), Sense::click());
            head_painter.text(off_rect.center(), egui::Align2::CENTER_CENTER, off_icon, theme::regular(15.0), if r.track.is_off { p.tertiary } else { p.secondary });
            head_painter.text(lock_rect.center(), egui::Align2::CENTER_CENTER, lock_icon, theme::regular(14.0), if r.track.is_locked { p.orange } else { p.tertiary });
            let video = r.track.kind == TrackKind::Video;
            if ro.on_hover_text(if video { tr("Ein-/ausblenden", "Show/Hide") } else { tr("Stumm", "Mute") }).clicked() {
                app.perform(tr("Spur ändern", "Change Track"), None, |tl| tl.update_track(id, |t| t.is_off = !t.is_off));
            }
            if rl.on_hover_text(tr("Sperren", "Lock")).clicked() {
                app.perform(tr("Spur ändern", "Change Track"), None, |tl| tl.update_track(id, |t| t.is_locked = !t.is_locked));
            }
            let head_resp = ui.interact(Rect::from_min_max(rr.min, Pos2::new(off_rect.left() - 2.0, rr.bottom())), ui.id().with(("head", id)), Sense::click());
            // (a track without sound clips has nothing to normalize – an empty selection would mean all clips)
            let has_sound = app.project.edit.clips.iter().any(|c| c.track_id == id && matches!(c.content, ClipContent::Audio { .. }));
            let (audio, usable) = (r.track.kind == TrackKind::Audio, !r.track.is_locked && !r.track.is_off && has_sound);
            head_resp.context_menu(|ui| {
                if audio && ui.add_enabled(usable, egui::Button::new(tr("Audio normalisieren …", "Normalize Audio …"))).clicked() {
                    app.select_sound_on_track(id);
                    app.open_normalize();
                    ui.close_menu();
                }
                if ui.button(tr("Spur löschen", "Delete Track")).clicked() {
                    app.perform(tr("Spur löschen", "Delete Track"), None, |tl| tl.remove_track(id));
                    ui.close_menu();
                }
            });
        }
    }
    // „Szenen“ und Spur hinzufügen
    let srow = Rect::from_min_size(Pos2::new(header.left(), area.top() + RULER_H), Vec2::new(HEADER_W, SCENE_H));
    painter.text(Pos2::new(srow.left() + 12.0, srow.center().y), egui::Align2::LEFT_CENTER, format!("{}  {}", ph::LAYOUT, tr("Szenen", "Scenes")), theme::semibold(11.0), p.text);
    let add_scene = Rect::from_center_size(Pos2::new(srow.right() - 20.0, srow.center().y), Vec2::splat(20.0));
    let ras = ui.interact(add_scene, ui.id().with("add-scene"), Sense::click());
    painter.text(add_scene.center(), egui::Align2::CENTER_CENTER, ph::PLUS_CIRCLE, theme::regular(15.0), p.secondary);
    if ras.on_hover_text(tr("Szene am Abspielkopf", "Scene at Playhead")).clicked() {
        app.add_scene(None, None);
    }
    let add_track = Rect::from_center_size(Pos2::new(header.right() - 20.0, area.top() + RULER_H / 2.0), Vec2::splat(20.0));
    let rat = ui.interact(add_track, ui.id().with("add-track"), Sense::click());
    painter.text(add_track.center(), egui::Align2::CENTER_CENTER, ph::PLUS, theme::regular(15.0), p.secondary);
    let popup_id = ui.id().with("add-track-popup");
    let rat = rat.on_hover_text(tr("Spur hinzufügen", "Add Track"));
    if rat.clicked() {
        ui.memory_mut(|m| m.toggle_popup(popup_id));
    }
    egui::popup::popup_below_widget(ui, popup_id, &rat, egui::PopupCloseBehavior::CloseOnClick, |ui| {
        ui.set_min_width(140.0);
        if ui.button(tr("Videospur", "Video Track")).clicked() {
            app.perform(tr("Spur hinzufügen", "Add Track"), None, |tl| {
                tl.add_track(TrackKind::Video);
            });
        }
        if ui.button(tr("Tonspur", "Audio Track")).clicked() {
            app.perform(tr("Spur hinzufügen", "Add Track"), None, |tl| {
                tl.add_track(TrackKind::Audio);
            });
        }
    });
    painter.vline(header.right(), area.y_range(), Stroke::new(1.0_f32, p.primary(0.10)));
    // Einrast-Linie, Klinge, Abspielkopf
    let lane_x = |t: EditTime| lanes.left() + app.editor.x_of(t);
    if let Some(s) = app.editor.snap_line {
        painter.vline(lane_x(s), (area.top() + RULER_H)..=area.bottom(), Stroke::new(1.0_f32, p.yellow));
    }
    if let Some(b) = app.editor.blade_time.filter(|_| app.editor.tool == Tool::Blade) {
        painter.vline(lane_x(b), (area.top() + LANES_TOP)..=area.bottom(), Stroke::new(1.0_f32, p.red.gamma_multiply(0.8)));
    }
    let ph_x = lane_x(app.editor.playhead());
    if ph_x >= lanes.left() && ph_x <= lanes.right() {
        painter.vline(ph_x, (area.top() + 2.0)..=area.bottom(), Stroke::new(1.5_f32, p.red));
        let top = area.top() + RULER_H - 9.0;
        painter.add(egui::Shape::convex_polygon(vec![Pos2::new(ph_x - 5.5, top), Pos2::new(ph_x + 5.5, top), Pos2::new(ph_x, top + 9.0)], p.red, Stroke::NONE));
    }
    if let Some(m) = app.editor.marquee {
        let r = to_screen(m).translate(Vec2::new(0.0, area.top() - lanes.top()));
        painter.rect_filled(r, 2.0, p.accent.gamma_multiply(0.12));
        painter.rect_stroke(r, 2.0, Stroke::new(1.0_f32, p.accent), egui::StrokeKind::Inside);
    }
    // Zeiger
    if let Some(pos) = resp.hover_pos() {
        let local = pos - Vec2::new(lanes.left(), area.top());
        if app.editor.tool == Tool::Blade && local.y >= LANES_TOP {
            app.editor.blade_time = Some(blade_time(app, &tl, local.x, ui.input(|i| i.modifiers.shift)));
            ui.ctx().set_cursor_icon(egui::CursorIcon::Crosshair);
        } else {
            app.editor.blade_time = None;
            let geo = Geo::new(app, &tl);
            match geo.hit(local) {
                Hit::Clip(_, Zone::Leading) | Hit::Clip(_, Zone::Trailing) | Hit::SceneEdge(_) => ui.ctx().set_cursor_icon(egui::CursorIcon::ResizeHorizontal),
                Hit::Clip(_, Zone::FadeIn) | Hit::Clip(_, Zone::FadeOut) => ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand),
                _ => {}
            }
        }
    } else {
        app.editor.blade_time = None;
    }
    // Kontextmenü
    if resp.secondary_clicked() {
        app.editor.menu_at = resp.interact_pointer_pos().map(|p| p - Vec2::new(lanes.left(), area.top()));
    }
    resp.context_menu(|ui| {
        if let Some(at) = app.editor.menu_at {
            context_menu(app, ui, at);
        }
    });
}

fn scene_label(tl: &EditTimeline, cue: &SceneCue) -> String {
    let preset = cue.layout.preset.map(|p| p.label(tl.settings.aspect())).unwrap_or(tr("Eigene Anordnung", "Custom"));
    match (cue.layout.preset, cue.layout.primary_source_id.and_then(|id| tl.track(id))) {
        (Some(LayoutPreset::Single), Some(t)) | (Some(LayoutPreset::PictureInPicture), Some(t)) | (Some(LayoutPreset::Presenter), Some(t)) => format!("{preset} · {}", tl.display_name(t)),
        _ => preset.to_string(),
    }
}

fn draw_clip(app: &App, painter: &egui::Painter, tl: &EditTimeline, c: &EditClip, r: Rect, selected: bool, p: &Palette) {
    let base = clip_color(c);
    let off = !c.is_enabled || tl.track(c.track_id).is_some_and(|t| t.is_off);
    let base = if off { Color32::from_gray(140) } else { base };
    painter.rect_filled(r, 5.0, base.gamma_multiply(0.55));
    // Filmstreifen bzw. Wellenform
    let body = Rect::from_min_max(Pos2::new(r.left(), r.top() + 16.0), r.max);
    let clip_painter = painter.with_clip_rect(r.intersect(painter.clip_rect()));
    match c.content {
        ClipContent::Video { media } | ClipContent::Image { media } => {
            let h = body.height();
            let item = tl.media(media);
            let aspect = item.map(|m| m.aspect() as f32).unwrap_or(16.0 / 9.0);
            let w = (h * aspect).max(8.0);
            let mut x = r.left().max(painter.clip_rect().left() - w);
            // an Thumbnail-Raster ausrichten
            x = r.left() + ((x - r.left()) / w).floor() * w;
            while x < r.right().min(painter.clip_rect().right()) {
                let t_tl = app.editor.time_at(x - painter.clip_rect().left() + (w / 2.0));
                let _ = t_tl;
                let frac = ((x + w / 2.0 - r.left()) / r.width().max(1.0)).clamp(0.0, 1.0) as f64;
                let src = seconds(c.source_start) + seconds(c.duration) * frac;
                if let Some(tex) = app.editor.media.thumb(media, src) {
                    let cell = Rect::from_min_size(Pos2::new(x, body.top()), Vec2::new(w, h));
                    clip_painter.image(tex.id(), cell, Rect::from_min_max(Pos2::ZERO, Pos2::new(1.0, 1.0)), if off { Color32::from_white_alpha(90) } else { Color32::WHITE });
                }
                x += w;
            }
        }
        ClipContent::Audio { media, track } => {
            if let Some(wave) = app.editor.media.waves.get(&(media, track)) {
                let mid = body.center().y;
                let half = body.height() / 2.0 - 2.0;
                let gain = if c.gain_db <= mc_model::mix::MIN_GAIN_DB { 0.0 } else { mc_model::mix::db_to_linear(c.gain_db) as f32 };
                let left = r.left().max(painter.clip_rect().left());
                let right = r.right().min(painter.clip_rect().right());
                let item_start = tl.media(media).map(|m| m.audio_start).unwrap_or(0);
                let mut x = left;
                while x < right {
                    let t = c.source_start + ticks(((x - r.left()) / app.editor.pps) as f64) - item_start;
                    let i = (t.max(0) as f64 / 6.0) as usize; // 10-ms-Werte
                    // in dB (−60…0), damit leise Sprache sichtbar bleibt
                    let lin = wave.get(i).copied().unwrap_or(0.0) * gain;
                    let v = ((20.0 * lin.max(1e-6).log10() + 60.0) / 60.0).clamp(0.0, 1.0);
                    let a = (v * half).max(0.5);
                    clip_painter.vline(x, (mid - a)..=(mid + a), Stroke::new(1.0_f32, Color32::from_white_alpha(190)));
                    x += 2.0;
                }
            }
        }
        ClipContent::Title(_) | ClipContent::Logo(_) => {
            clip_painter.text(Pos2::new(r.left() + 8.0, body.center().y), egui::Align2::LEFT_CENTER, if matches!(c.content, ClipContent::Title(_)) { "Aa" } else { ph::IMAGE_SQUARE }, theme::regular(16.0), Color32::from_white_alpha(200));
        }
    }
    // Namensleiste
    let bar = Rect::from_min_size(r.min, Vec2::new(r.width(), 16.0));
    clip_painter.rect_filled(bar, CornerRadius { nw: 5, ne: 5, sw: 0, se: 0 }, base.gamma_multiply(0.9));
    let mut name = clip_name(tl, c);
    if c.link_id.is_some() {
        name = format!("{} {name}", ph::LINK);
    }
    if !c.effects.is_empty() {
        name = format!("{} {name}", ph::MAGIC_WAND);
    }
    if matches!(c.content, ClipContent::Audio { .. }) {
        // as the inspector's slider says it: silent at the bottom, and a change below half a
        // decibel is not "0 dB"
        if c.gain_db <= mc_model::mix::MIN_GAIN_DB {
            name = format!("{name} · −∞ dB");
        } else if c.gain_db.abs() >= 0.05 {
            name = format!("{name} · {}", mc_model::normalize::gain_text(c.gain_db, if c.gain_db.abs() < 0.5 { 1 } else { 0 }));
        }
    }
    clip_painter.text(Pos2::new(r.left() + 5.0, bar.center().y), egui::Align2::LEFT_CENTER, name, theme::semibold(10.0), Color32::WHITE);
    // Blenden als Dreiecke
    let pps = app.editor.pps;
    for (fade_in, len) in [(true, c.fade_in), (false, c.fade_out)] {
        if len <= 0 {
            continue;
        }
        let w = seconds(len) as f32 * pps;
        let pts = if fade_in { vec![r.left_top(), Pos2::new(r.left() + w, r.top()), r.left_bottom()] } else { vec![Pos2::new(r.right() - w, r.top()), r.right_top(), r.right_bottom()] };
        clip_painter.add(egui::Shape::convex_polygon(pts, Color32::from_black_alpha(60), Stroke::NONE));
    }
    // Aus dem Protokoll des Takes: ein Balken an der Unterkante – orange, wo sein Fenster benutzt
    // wurde, dunkel, wo sein Sprecher sprach
    if !app.project.take_activity.is_empty() {
        for range in tl.activity(c, &app.project.take_activity) {
            let (x0, x1) = (r.left() + app.editor.x_of(range.start) - app.editor.x_of(c.start), r.left() + app.editor.x_of(range.end) - app.editor.x_of(c.start));
            let bar = Rect::from_x_y_ranges(x0..=x1.max(x0 + 1.0), (r.bottom() - 4.0)..=r.bottom());
            let color = if range.kind == mc_model::smart_cut::ActivityKind::Window { p.orange } else { Color32::from_black_alpha(150) };
            clip_painter.rect_filled(bar, 0.0, color);
        }
    }
    painter.rect_stroke(r, 5.0, Stroke::new(1.0_f32, Color32::from_black_alpha(90)), egui::StrokeKind::Inside);
    if selected {
        painter.rect_stroke(r, 5.0, Stroke::new(2.5_f32, p.yellow), egui::StrokeKind::Inside);
        // Trimmklammern und Blendpunkte
        for x in [r.left() + 2.5, r.right() - 2.5] {
            painter.vline(x, (r.top() + 4.0)..=(r.bottom() - 4.0), Stroke::new(5.0_f32, p.yellow));
        }
        if r.width() > 2.0 * FADE_INSET + 8.0 {
            for (fade_in, len) in [(true, c.fade_in), (false, c.fade_out)] {
                let off = (seconds(len) as f32 * pps).max(FADE_INSET);
                let x = if fade_in { (r.left() + off).min(r.center().x) } else { (r.right() - off).max(r.center().x) };
                painter.circle_filled(Pos2::new(x, r.top()), 4.5, Color32::WHITE);
                painter.circle_stroke(Pos2::new(x, r.top()), 4.5, Stroke::new(1.5_f32, p.yellow));
            }
        }
    }
}

/// Wo ein Klingen-Klick schneidet: auf ein Bild, mit Einrasten an Schnitte und den Abspielkopf.
fn blade_time(app: &App, tl: &EditTimeline, x: f32, no_snap: bool) -> EditTime {
    let t = tl.snap_to_frame(app.editor.time_at(x)).max(0);
    if !app.editor.snapping || no_snap {
        return t;
    }
    let tol = ticks((SNAP_PX / app.editor.pps) as f64);
    let targets = tl.snap_targets(&HashSet::new(), &[app.editor.playhead()]);
    EditTimeline::snap_shift(&[t], &targets, tol).map(|(s, _)| t + s).unwrap_or(t)
}

fn snapping(app: &App, ui: &egui::Ui) -> bool {
    // Umschalt beim Ziehen kehrt das Einrasten um
    app.editor.snapping != ui.input(|i| i.modifiers.shift)
}

fn input(app: &mut App, ui: &egui::Ui, resp: &egui::Response, lanes: Rect) {
    let origin = lanes.min;
    let tol = ticks((SNAP_PX / app.editor.pps) as f64);
    let (pressed, released, double, ctrl, shift) = ui.input(|i| (i.pointer.primary_pressed(), i.pointer.primary_released(), i.pointer.button_double_clicked(egui::PointerButton::Primary), i.modifiers.ctrl, i.modifiers.shift));
    let pos = ui.input(|i| i.pointer.interact_pos());
    // ---------- Drücken ----------
    if pressed && resp.hovered() {
        let Some(pos) = pos else { return };
        let local = pos - origin.to_vec2();
        app.editor.drag_start = local;
        app.editor.drag_moved = false;
        app.editor.drag = Drag::None;
        let tl = app.project.edit.clone();
        let hit = Geo::new(app, &tl).hit(local);
        let t = tl.snap_to_frame(app.editor.time_at(local.x)).max(0);
        match hit {
            Hit::Ruler => {
                if let Some(pl) = &app.editor.player {
                    pl.pause();
                }
                app.seek(t);
                app.editor.drag = Drag::Scrub;
            }
            Hit::Scene(id) => {
                app.focus_scene(id);
                if double {
                    if let Some(c) = tl.scene(id) {
                        app.seek(c.time);
                    }
                }
                if let Some(c) = tl.scene(id) {
                    app.editor.drag = Drag::Scene { id, base: tl.clone(), start: c.time };
                }
            }
            Hit::SceneEdge(id) => {
                app.editor.select_scene(Some(id));
                if let Some(c) = tl.scene(id) {
                    app.editor.drag = Drag::Scene { id, base: tl.clone(), start: c.time };
                }
            }
            Hit::SceneLane => {
                if double {
                    app.add_scene(None, Some(t));
                } else {
                    app.editor.select_scene(None);
                }
            }
            Hit::Transition(id) => app.editor.select_transition(id),
            Hit::Gap(track, gt) => {
                app.editor.select_gap(track, gt);
                app.seek(t);
            }
            Hit::Empty(_) => {
                if !shift && !ctrl {
                    app.editor.clear_selection();
                    app.seek(t);
                }
                let base = if shift || ctrl { app.editor.selected_clips.clone() } else { HashSet::new() };
                app.editor.drag = Drag::Marquee { base };
            }
            Hit::Clip(id, zone) => {
                if app.editor.tool == Tool::Blade {
                    let at = blade_time(app, &tl, local.x, shift);
                    app.split_at(at, [id].into_iter().collect());
                    return;
                }
                app.editor.click_clip(&tl, id, shift, ctrl);
                if double {
                    app.seek(t);
                }
                let Some(c) = tl.clip(id) else { return };
                if tl.is_locked(c.track_id) || !app.editor.displayed_selection(&tl).contains(&id) {
                    return;
                }
                app.editor.drag = match zone {
                    Zone::Body => {
                        let kind = c.content.track_kind();
                        let (rws, _, _) = rows(&tl, app.editor.scroll_y);
                        let start_row = rws.iter().filter(|r| r.track.kind == kind).position(|r| r.track.id == c.track_id).unwrap_or(0);
                        Drag::Move { ids: app.editor.selected_clips.clone(), base: tl.clone(), kind, start_row }
                    }
                    Zone::Leading => Drag::Trim { id, edge: ClipEdge::Leading, base: tl.clone(), edge_time: c.start },
                    Zone::Trailing => Drag::Trim { id, edge: ClipEdge::Trailing, base: tl.clone(), edge_time: c.end() },
                    Zone::FadeIn => Drag::Fade { id, fade_in: true, base: tl.clone() },
                    Zone::FadeOut => Drag::Fade { id, fade_in: false, base: tl.clone() },
                };
            }
        }
        return;
    }
    // ---------- Ziehen ----------
    let down = ui.input(|i| i.pointer.primary_down());
    if down && !matches!(app.editor.drag, Drag::None) {
        let Some(pos) = pos else { return };
        let local = pos - origin.to_vec2();
        let start = app.editor.drag_start;
        if !app.editor.drag_moved && (local - start).length() < 3.0 {
            return;
        }
        app.editor.drag_moved = true;
        let delta = app.editor.time_at(local.x) - app.editor.time_at(start.x);
        let snap = snapping(app, ui);
        let extra = vec![app.editor.playhead()];
        match app.editor.drag.clone() {
            Drag::None => {}
            Drag::Scrub => {
                let t = app.project.edit.snap_to_frame(app.editor.time_at(local.x));
                app.seek(t);
            }
            Drag::Move { ids, base, kind, start_row } => {
                let mut shift_t = base.snap_to_frame(delta);
                let moving = base.with_linked(&ids);
                app.editor.snap_line = None;
                if snap {
                    let edges: Vec<EditTime> = base.clips.iter().filter(|c| moving.contains(&c.id)).flat_map(|c| [c.start + shift_t, c.end() + shift_t]).collect();
                    let targets = base.snap_targets(&moving, &extra);
                    if let Some((s, target)) = EditTimeline::snap_shift(&edges, &targets, tol) {
                        shift_t += s;
                        app.editor.snap_line = Some(target);
                    }
                }
                // Hoch und runter: auf andere Spuren derselben Art (über der obersten: neue Spur)
                let (rws, _, _) = rows(&base, app.editor.scroll_y);
                let kr: Vec<&Row> = rws.iter().filter(|r| r.track.kind == kind).collect();
                let mut offset: i64 = 0;
                if let Some(i) = kr.iter().position(|r| local.y >= r.y && local.y < r.y + r.h) {
                    offset = if kind == TrackKind::Video { start_row as i64 - i as i64 } else { i as i64 - start_row as i64 };
                } else if kind == TrackKind::Video && kr.first().is_some_and(|f| local.y < f.y) {
                    offset = start_row as i64 + 1;
                } else if kind == TrackKind::Audio && kr.last().is_some_and(|l| local.y >= l.y + l.h) {
                    offset = kr.len() as i64 - start_row as i64;
                }
                let mut preview = base.clone();
                preview.move_clips(&ids, shift_t, offset, kind);
                app.editor.preview = Some(preview);
            }
            Drag::Trim { id, edge, base, edge_time } => {
                let mut target = base.snap_to_frame(edge_time + delta);
                app.editor.snap_line = None;
                if snap {
                    let targets = base.snap_targets(&base.with_linked(&[id].into_iter().collect()), &extra);
                    if let Some((s, t)) = EditTimeline::snap_shift(&[target], &targets, tol) {
                        target += s;
                        app.editor.snap_line = Some(t);
                    }
                }
                let mut preview = base.clone();
                preview.trim(id, edge, target);
                app.editor.preview = Some(preview);
            }
            Drag::Fade { id, fade_in, base } => {
                let t = base.snap_to_frame(app.editor.time_at(local.x));
                let mut preview = base.clone();
                preview.update_clips(&[id].into_iter().collect(), |c| {
                    if fade_in {
                        c.fade_in = (t - c.start).clamp(0, c.duration);
                    } else {
                        c.fade_out = (c.end() - t).clamp(0, c.duration);
                    }
                });
                app.editor.preview = Some(preview);
            }
            Drag::Scene { id, base, start: st } => {
                let mut t = base.snap_to_frame(st + delta);
                app.editor.snap_line = None;
                if snap {
                    let targets: Vec<EditTime> = base.snap_targets(&HashSet::new(), &extra).into_iter().filter(|x| *x != st).collect();
                    if let Some((s, target)) = EditTimeline::snap_shift(&[t], &targets, tol) {
                        t += s;
                        app.editor.snap_line = Some(target);
                    }
                }
                let others: Vec<EditTime> = base.scenes.iter().filter(|s| s.id != id).map(|s| s.time).collect();
                let frame = base.settings.frame_ticks();
                let lower = others.iter().filter(|x| **x < st).max().map(|x| x + frame).unwrap_or(0).max(0);
                let upper = others.iter().filter(|x| **x > st).min().map(|x| x - frame).unwrap_or(EditTime::MAX);
                t = t.clamp(lower, upper.max(lower));
                let mut preview = base.clone();
                preview.update_scene(id, |s| s.time = t);
                app.editor.preview = Some(preview);
            }
            Drag::Marquee { base } => {
                let area = Rect::from_two_pos(start, local);
                app.editor.marquee = Some(area);
                let tl = app.project.edit.clone();
                let mut sel = base.clone();
                sel.extend(Geo::new(app, &tl).clips_in(area));
                app.editor.select_clips(sel);
            }
        }
    }
    // ---------- Loslassen ----------
    if released && !matches!(app.editor.drag, Drag::None) {
        let drag = std::mem::replace(&mut app.editor.drag, Drag::None);
        let preview = app.editor.preview.take();
        app.editor.snap_line = None;
        app.editor.marquee = None;
        if app.editor.drag_moved {
            if let Some(p) = preview {
                let name = match drag {
                    Drag::Move { .. } => tr("Clip bewegen", "Move Clip"),
                    Drag::Trim { .. } => tr("Clip trimmen", "Trim Clip"),
                    Drag::Fade { .. } => tr("Blende", "Fade"),
                    Drag::Scene { .. } => tr("Szene bewegen", "Move Scene"),
                    _ => "",
                };
                if !name.is_empty() {
                    app.commit(p, name, None);
                }
            }
        }
    }
}

/// Bibliothekselemente auf der Zeitleiste ablegen.
fn drop_from_library(app: &mut App, ui: &egui::Ui, lanes: Rect) {
    app.editor.drop_preview = None;
    let Some(item) = egui::DragAndDrop::payload::<DragItem>(ui.ctx()) else { return };
    let Some(pos) = ui.input(|i| i.pointer.hover_pos()) else { return };
    if !lanes.contains(pos) {
        return;
    }
    let local = pos - lanes.min.to_vec2();
    let tl = app.project.edit.clone();
    let t = tl.snap_to_frame(app.editor.time_at(local.x)).max(0);
    let (row, hit_now) = {
        let geo = Geo::new(app, &tl);
        (geo.row_at(local.y).cloned(), geo.hit(local))
    };
    // Vorschau
    let preview_len = match *item {
        DragItem::Media(id) => tl.media(id).map(super::media_length),
        DragItem::Title(_) => Some(4 * TICKS),
        _ => None,
    };
    if let Some(len) = preview_len {
        let kind = match *item {
            DragItem::Media(id) => if tl.media(id).is_some_and(|m| m.has_video() || m.kind == MediaKind::Image) { TrackKind::Video } else { TrackKind::Audio },
            _ => TrackKind::Video,
        };
        let r = row.as_ref().filter(|r| r.track.kind == kind);
        let (y, h) = r.map(|r| (r.y + 2.0, r.h - 4.0)).unwrap_or((LANES_TOP - 4.0, 4.0));
        app.editor.drop_preview = Some(Rect::from_min_size(Pos2::new(app.editor.x_of(t), y), Vec2::new(seconds(len) as f32 * app.editor.pps, h)));
    }
    if !ui.input(|i| i.pointer.any_released()) {
        return;
    }
    let item = *item;
    egui::DragAndDrop::clear_payload(ui.ctx());
    let idx = row.as_ref().and_then(|r| tl.track_index(r.track.id));
    match item {
        DragItem::Media(id) => {
            let Some(m) = tl.media(id) else { return };
            let len = super::media_length(m);
            let end = t + len.max(tl.settings.frame_ticks());
            let video = if row.as_ref().is_some_and(|r| r.track.kind == TrackKind::Video) { idx.unwrap_or(0) } else { tl.free_track_index(TrackKind::Video, t, end, None) };
            let below_all = row.is_none() && local.y > rows(&tl, app.editor.scroll_y).1;
            let audio = if row.as_ref().is_some_and(|r| r.track.kind == TrackKind::Audio) {
                idx.unwrap_or(0)
            } else if below_all {
                tl.audio_tracks().len()
            } else {
                tl.free_track_index(TrackKind::Audio, t, end, None)
            };
            app.add_media(id, t, video, audio);
        }
        DragItem::Title(preset) => {
            let ti = row.as_ref().filter(|r| r.track.kind == TrackKind::Video).and(idx);
            app.add_title(preset, Some(t), ti);
        }
        DragItem::Transition(kind) => match hit_now {
            Hit::Clip(id, _) => app.add_transition(kind, Some([id].into_iter().collect())),
            _ => {
                let cut = row.as_ref().and_then(|r| tl.cut_near(r.track.id, t, ticks((20.0 / app.editor.pps) as f64)));
                if let Some(cut) = cut {
                    app.add_transition(kind, Some([cut].into_iter().collect()));
                }
            }
        },
        DragItem::Effect(kind) => {
            if let Hit::Clip(id, _) = hit_now {
                app.apply_effect(kind, Some([id].into_iter().collect()));
            }
        }
    }
}

fn context_menu(app: &mut App, ui: &mut egui::Ui, at: Pos2) {
    let tl = app.project.edit.clone();
    let t = tl.snap_to_frame(app.editor.time_at(at.x)).max(0);
    let hit = Geo::new(app, &tl).hit(at);
    let item = |ui: &mut egui::Ui, label: &str, enabled: bool| -> bool {
        let r = ui.add_enabled(enabled, egui::Button::new(label)).clicked();
        if r {
            ui.close_menu();
        }
        r
    };
    match hit {
        Hit::Clip(id, _) => {
            if !app.editor.displayed_selection(&tl).contains(&id) {
                app.editor.select_clips([id].into_iter().collect());
            }
            if item(ui, tr("Am Abspielkopf teilen", "Split at Playhead"), true) {
                app.split_at_playhead();
            }
            if item(ui, tr("Hier teilen", "Split Here"), true) {
                app.split_at(t, [id].into_iter().collect());
            }
            ui.separator();
            let links = app.link_would_link();
            let linked = tl.clips.iter().any(|c| app.editor.selected_clips.contains(&c.id) && c.link_id.is_some());
            if item(ui, if links { tr("Verknüpfen", "Link") } else { tr("Verknüpfung lösen", "Unlink") }, links || linked) {
                app.toggle_link();
            }
            if item(ui, if app.selection_is_enabled() { tr("Ausschalten", "Switch Off") } else { tr("Einschalten", "Switch On") }, true) {
                app.toggle_enabled();
            }
            if item(ui, tr("Audio normalisieren …", "Normalize Audio …"), !app.clips_to_normalize().is_empty()) {
                app.open_normalize();
            }
            ui.menu_button(tr("Übergang hinzufügen", "Add Transition"), |ui| {
                for k in TransitionKind::ALL {
                    if ui.button(k.label()).clicked() {
                        app.add_transition(k, None);
                        ui.close_menu();
                    }
                }
            });
            ui.separator();
            if item(ui, tr("Kopieren", "Copy"), true) {
                app.copy_selection();
            }
            if item(ui, tr("Duplizieren", "Duplicate"), true) {
                app.duplicate();
            }
            ui.separator();
            if item(ui, tr("Löschen", "Delete"), true) {
                app.delete_selection(false);
            }
            if item(ui, tr("Löschen und Lücke schließen", "Delete and Close Gap"), true) {
                app.delete_selection(true);
            }
            if let Some(m) = tl.clip(id).and_then(|c| c.media_id()).and_then(|m| tl.media(m)) {
                ui.separator();
                if item(ui, tr("Im Dateimanager zeigen", "Show in File Manager"), true) {
                    mc_engine::platform::reveal(std::path::Path::new(&m.path));
                }
            }
        }
        Hit::Transition(id) => {
            app.editor.select_transition(id);
            if item(ui, tr("Übergang entfernen", "Remove Transition"), true) {
                app.delete_selection(false);
            }
        }
        Hit::Scene(id) | Hit::SceneEdge(id) => {
            app.editor.select_scene(Some(id));
            for preset in LayoutPreset::ALL {
                if item(ui, preset.label(tl.settings.aspect()), true) {
                    app.apply_to_scene(id, preset, None);
                }
            }
            ui.separator();
            if item(ui, tr("Anordnung kopieren", "Copy Arrangement"), true) {
                app.copy_arrangement(id);
            }
            if item(ui, tr("Anordnung einsetzen", "Paste Arrangement"), app.editor.copied_arrangement.is_some()) {
                app.paste_arrangement(id);
            }
            ui.separator();
            if item(ui, tr("Szene löschen", "Delete Scene"), true) {
                app.delete_selection(false);
            }
        }
        Hit::SceneLane => {
            if item(ui, tr("Szene hier hinzufügen", "Add Scene Here"), true) {
                app.add_scene(None, Some(t));
            }
        }
        Hit::Gap(track, gt) => {
            app.editor.select_gap(track, gt);
            if item(ui, tr("Lücke schließen", "Close Gap"), true) {
                app.delete_selection(false);
            }
        }
        Hit::Empty(_) | Hit::Ruler => {
            if item(ui, tr("Einsetzen", "Paste"), true) {
                app.seek(t);
                app.paste();
            }
            if item(ui, tr("Szene hier hinzufügen", "Add Scene Here"), true) {
                app.add_scene(None, Some(t));
            }
            ui.separator();
            if item(ui, tr("Videospur hinzufügen", "Add Video Track"), true) {
                app.perform(tr("Spur hinzufügen", "Add Track"), None, |tl| {
                    tl.add_track(TrackKind::Video);
                });
            }
            if item(ui, tr("Tonspur hinzufügen", "Add Audio Track"), true) {
                app.perform(tr("Spur hinzufügen", "Add Track"), None, |tl| {
                    tl.add_track(TrackKind::Audio);
                });
            }
            ui.separator();
            for p in TitlePreset::ALL {
                if item(ui, &format!("{}: {}", tr("Titel", "Title"), p.label()), true) {
                    app.add_title(p, Some(t), None);
                }
            }
            let _ = ClipEffectKind::ALL;
        }
    }
}

/// Tasten des Schnitts (nur wenn kein Textfeld den Fokus hat und kein Dialog offen ist: a sheet
/// such as "Normalize Audio" works on the selection, which Delete or Ctrl+B behind it would change).
pub fn keys(app: &mut App, ctx: &egui::Context) {
    if ctx.wants_keyboard_input() || crate::widgets::modal_is_open(ctx) {
        return;
    }
    let events = ctx.input(|i| i.events.clone());
    for e in events {
        let egui::Event::Key { key, pressed: true, modifiers: m, .. } = e else { continue };
        use egui::Key::*;
        match (key, m.ctrl, m.shift) {
            (Space, false, _) => {
                if let Some(p) = &app.editor.player {
                    p.toggle();
                }
            }
            (ArrowLeft, false, s) => app.step(if s { -(app.project.edit.settings.frame_rate as i64) } else { -1 }),
            (ArrowRight, false, s) => app.step(if s { app.project.edit.settings.frame_rate as i64 } else { 1 }),
            (ArrowUp, false, _) => app.jump_to_edit(false),
            (ArrowDown, false, _) => app.jump_to_edit(true),
            (Home, _, _) => app.seek(0),
            (End, _, _) => app.seek(app.project.edit.duration()),
            (Delete, _, s) | (Backspace, _, s) => app.delete_selection(s),
            (Escape, _, _) => {
                app.editor.clear_selection();
                app.editor.tool = Tool::Select;
            }
            (Z, true, false) => app.undo(),
            (Z, true, true) | (Y, true, _) => app.redo(),
            (B, true, _) => app.split_at_playhead(),
            (L, true, _) => app.toggle_link(),
            (T, true, _) => app.add_transition(TransitionKind::Dissolve, None),
            (C, true, _) => app.copy_selection(),
            (X, true, _) => app.cut_selection(),
            (V, true, _) => app.paste(),
            (D, true, _) => app.duplicate(),
            (A, true, _) => {
                let all = app.project.edit.clips.iter().map(|c| c.id).collect();
                app.editor.select_clips(all);
            }
            (I, false, _) => app.mark_in(),
            (O, false, _) => app.mark_out(),
            (X, false, _) => {
                app.editor.in_point = None;
                app.editor.out_point = None;
            }
            (A, false, _) => app.editor.tool = Tool::Select,
            (B, false, _) => app.editor.tool = Tool::Blade,
            (N, false, _) => app.editor.snapping = !app.editor.snapping,
            (Z, false, true) => app.zoom_to_fit(),
            (Plus, false, _) | (Equals, false, _) => app.zoom(1.5, None),
            (Minus, false, _) => app.zoom(1.0 / 1.5, None),
            (OpenBracket, false, _) => app.trim_to_playhead(ClipEdge::Leading),
            (CloseBracket, false, _) => app.trim_to_playhead(ClipEdge::Trailing),
            _ => {}
        }
    }
}
