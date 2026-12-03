//! Kompakter Modus (Mac: `UI/Compact/*`): Mini-Steuerung als schwebendes Fenster mit Transport,
//! Vorschau, Anordnungen und Szenen; globale Tastenkürzel; Fenster mit allen Kürzeln.

use crate::app::App;
use crate::hotkeys::HotKey;
use crate::theme::{self, Palette};
use eframe::egui::{self, Color32, Vec2};
use mc_model::composition::LayoutPreset;
use mc_model::i18n::tr;

/// The width of what the Mini Control shows, and the margin around it (as on the Mac). The
/// transport row – five buttons and the time – needs about 335 points; narrower, it was pushed
/// over the window's edge.
const CONTENT_WIDTH: f32 = 344.0;
const MARGIN: f32 = 16.0;

impl App {
    /// Ausgabe, die Mini-Steuerung und Kürzel steuern: die im Live-Bereich gewählte, sonst die erste.
    pub(crate) fn controlled_output(&self) -> Option<mc_model::Uuid> {
        self.live
            .output
            .filter(|o| self.project.node(*o).is_some())
            .or_else(|| self.project.nodes.iter().find(|n| n.kind.arranges_video()).map(|n| n.id))
    }

    fn apply_layout(&mut self, i: usize) {
        let Some(out) = self.controlled_output() else { return };
        let node = self.project.node_mut(out).unwrap();
        if i == 0 || node.composition.layers.len() >= 2 {
            node.composition.apply(LayoutPreset::ALL[i.min(4)], None, true);
            self.changed();
        }
    }

    pub fn handle_hotkeys(&mut self, ctx: &egui::Context) {
        while let Ok(k) = self.hotkeys.try_recv() {
            match k {
                HotKey::RecordStop => {
                    if self.engine.is_recording() {
                        self.stop();
                    } else {
                        self.record();
                    }
                }
                HotKey::Pause => {
                    if self.engine.is_recording() {
                        self.engine.toggle_pause();
                    }
                }
                HotKey::Layout(i) => self.apply_layout(i),
                HotKey::Snapshot => self.take_snapshot(None),
            }
        }
        // Strg+Z: „Neu anordnen“ rückgängig (wie am Mac der einzige Rückgängig-Schritt der Fläche)
        if self.mode == crate::app::Mode::Record && !ctx.wants_keyboard_input() && !crate::widgets::modal_is_open(ctx) && ctx.input(|i| i.modifiers.ctrl && i.key_pressed(egui::Key::Z)) {
            if let Some(positions) = self.undo_positions.take() {
                for (id, pos) in positions {
                    if let Some(n) = self.project.node_mut(id) {
                        n.position = pos;
                    }
                }
                self.canvas.fit_requested = true;
                self.changed();
            }
        }
        // Strg+Umschalt+M: Mini-Steuerung
        if ctx.input(|i| i.modifiers.ctrl && i.modifiers.shift && i.key_pressed(egui::Key::M)) {
            self.show_compact = !self.show_compact;
        }
    }

    pub fn compact(&mut self, ctx: &egui::Context, frame: &eframe::Frame) {
        let id = egui::ViewportId::from_hash_of("compact");
        let builder = egui::ViewportBuilder::default()
            .with_title(tr("Multicorder – Mini-Steuerung", "Multicorder – Mini Control"))
            .with_app_id(crate::APP_ID)
            .with_inner_size([CONTENT_WIDTH + 2.0 * MARGIN, 322.0])
            .with_always_on_top()
            .with_resizable(false);
        let rs = frame.wgpu_render_state().cloned();
        ctx.show_viewport_immediate(id, builder, |ctx, _class| {
            let p = Palette::get(ctx);
            if ctx.input(|i| i.viewport().close_requested()) {
                self.show_compact = false;
            }
            egui::CentralPanel::default().frame(egui::Frame::new().fill(p.window).inner_margin(MARGIN)).show(ctx, |ui| {
                ui.horizontal(|ui| {
                    self.transport(ui, &p);
                });
                ui.add_space(6.0);
                let out = self.controlled_output();
                // Vorschau des Programms: 16:9 across the width of the content
                let avail = Vec2::new(ui.available_width(), (ui.available_width() * 9.0 / 16.0).round());
                let (rect, _) = ui.allocate_exact_size(avail, egui::Sense::hover());
                ui.painter().rect_filled(rect, 6.0, Color32::BLACK);
                if let (Some(o), Some(rs)) = (out, rs.as_ref()) {
                    if let Some(f) = self.engine.hubs.latest(self.program_hub(o)) {
                        let tex = self.textures.id(rs, &f.texture);
                        let (w, h) = f.size();
                        let aspect = w as f32 / h as f32;
                        let fit = if rect.width() / rect.height() > aspect {
                            egui::Rect::from_center_size(rect.center(), Vec2::new(rect.height() * aspect, rect.height()))
                        } else {
                            egui::Rect::from_center_size(rect.center(), Vec2::new(rect.width(), rect.width() / aspect))
                        };
                        egui::Image::new(egui::load::SizedTexture::new(tex, fit.size())).paint_at(ui, fit);
                    }
                }
                ui.add_space(6.0);
                // Anordnungen
                if let Some(o) = out {
                    let current = self.project.node(o).and_then(|n| n.composition.preset);
                    let portrait = self.project.node(o).is_some_and(|n| n.composition.aspect < 1.0);
                    ui.horizontal(|ui| {
                        for (i, preset) in LayoutPreset::ALL.iter().enumerate() {
                            let active = current == Some(*preset);
                            let icon = crate::live::preset_icon(*preset, portrait);
                            let text = egui::RichText::new(icon).font(theme::filled(15.0)).color(if active { p.accent } else { p.text });
                            if ui.add(egui::Button::new(text).min_size(Vec2::new(40.0, 28.0))).on_hover_text(preset.label(if portrait { 0.5 } else { 1.7 })).clicked() {
                                self.apply_layout(i);
                            }
                        }
                    });
                    // Szenen
                    let scenes: Vec<(mc_model::Uuid, String)> = self.project.node(o).map(|n| n.composition.scenes.iter().map(|s| (s.id, s.name.clone())).collect()).unwrap_or_default();
                    if !scenes.is_empty() {
                        ui.horizontal_wrapped(|ui| {
                            for (sid, name) in scenes {
                                if ui.small_button(name).clicked() {
                                    self.project.node_mut(o).unwrap().composition.recall(sid);
                                    self.changed();
                                }
                            }
                        });
                    }
                }
            });
        });
    }

    pub fn shortcuts_window(&mut self, ctx: &egui::Context) {
        let mut open = self.show_shortcuts;
        egui::Window::new(tr("Tastenkürzel", "Keyboard Shortcuts")).open(&mut open).resizable(false).collapsible(false).show(ctx, |ui| {
            let groups: [(&str, &[(&str, &str)]); 4] = [
                (
                    tr("Aufnahme", "Recording"),
                    &[
                        ("Strg+Alt+R", tr("Take neu starten", "Restart the take")),
                        ("Strg+Alt+.", tr("Take verwerfen", "Discard the take")),
                        ("Strg+Alt+S", tr("Snapshot des Programmbilds", "Snapshot of the program picture")),
                        ("Strg+S", tr("Projekt sichern", "Save Project")),
                        ("Strg+E", tr("Schnitt rendern", "Render the edit")),
                    ],
                ),
                (
                    tr("Überall (auch wenn ein anderes Programm vorne ist)", "Everywhere (even when another app is in front)"),
                    &[
                        ("Strg+Alt+Umschalt+R", tr("Aufnehmen / Stopp", "Record / Stop")),
                        ("Strg+Alt+Umschalt+P", tr("Pause", "Pause")),
                        ("Strg+Alt+Umschalt+S", tr("Snapshot", "Snapshot")),
                        ("Strg+Alt+Umschalt+1–5", tr("Anordnung", "Layout")),
                    ],
                ),
                (
                    tr("Live-Bereich", "Live Panel"),
                    &[("Strg+1–5", tr("Anordnung", "Layout")), ("Strg+Alt+1–9", tr("Szene aufrufen", "Recall scene"))],
                ),
                (
                    tr("Arbeitsfläche", "Canvas"),
                    &[
                        ("Entf", tr("Auswahl löschen", "Delete selection")),
                        ("Strg+Mausrad", tr("Zoomen", "Zoom")),
                        ("Strg beim Ziehen", tr("Ohne Raster verschieben", "Move without snapping")),
                        ("Strg+Z", tr("„Neu anordnen“ rückgängig", "Undo Rearrange")),
                        ("Strg+Umschalt+M", tr("Mini-Steuerung", "Mini Control")),
                    ],
                ),
            ];
            for (title, items) in groups {
                ui.label(egui::RichText::new(title).font(theme::semibold(12.0)));
                egui::Grid::new(title).num_columns(2).spacing([24.0, 4.0]).show(ui, |ui| {
                    for (keys, what) in items {
                        ui.label(egui::RichText::new(mc_model::i18n::keys(keys)).font(theme::mono(11.5)));
                        ui.label(*what);
                        ui.end_row();
                    }
                });
                ui.add_space(8.0);
            }
        });
        self.show_shortcuts = open;
    }

    pub fn open_shortcuts(&mut self) {
        self.show_shortcuts = true;
    }
}
