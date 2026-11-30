//! Größere Ansichten des Programmbilds im Live-Bereich (Mac: `UI/Live/ProgramWindow.swift`):
//! über das ganze Hauptfenster, in einem schwebenden Fenster, im Vollbild auf einem Bildschirm.

use crate::app::App;
use crate::theme::{self, Palette};
use eframe::egui::{self, Color32, Pos2, Rect, Sense, Vec2};
use egui_phosphor::regular as ph;
use mc_model::i18n::tr;
use mc_model::{NodeKind, Uuid};
use std::time::{Duration, Instant};

pub struct ProgramState {
    /// Das Programmbild des Live-Bereichs über das ganze Hauptfenster
    pub enlarged: bool,
    /// Das schwebende Programmfenster
    pub window_open: bool,
    /// Was Programmfenster und Vollbild zeigen: eigene Wahl, sonst die Ausgabe des Live-Bereichs
    pub output: Option<Uuid>,
    /// Programmfenster vor anderen Programmen halten
    pub on_top: bool,
    /// Vollbild auf diesem Bildschirm (Desktop-Pixel: x, y, Breite, Höhe)
    pub fullscreen: Option<[i32; 4]>,
    /// Das Vollbild kam aus dem Programmfenster (danach wieder zurück)
    from_window: bool,
    /// Zuletzt bewegter Zeiger (die Steuerung blendet nach einer Ruhepause aus)
    moved_at: Instant,
}

impl Default for ProgramState {
    fn default() -> Self {
        Self { enlarged: false, window_open: false, output: None, on_top: true, fullscreen: None, from_window: false, moved_at: Instant::now() }
    }
}

impl App {
    /// Die Ausgabe des Programmfensters: seine eigene Wahl, sonst die des Live-Bereichs.
    pub fn program_output(&self) -> Option<Uuid> {
        self.program
            .output
            .filter(|id| self.project.node(*id).is_some_and(|n| n.kind.arranges_video()))
            .or(self.live.output.filter(|id| self.project.node(*id).is_some()))
            .or_else(|| self.project.nodes.iter().find(|n| n.kind.arranges_video()).map(|n| n.id))
    }

    /// Das Programmbild in einem eigenen Fenster, das vor anderen Programmen schwebt (z. B. neben einem Meeting).
    pub fn show_program_window(&mut self) {
        self.program.output = self.live.output;
        self.program.enlarged = false;
        self.program.window_open = true;
        self.program.moved_at = Instant::now();
    }

    /// Das Programmbild über einen ganzen Bildschirm (ohne Angabe: der des Hauptfensters).
    pub fn show_program_fullscreen(&mut self, screen: Option<[i32; 4]>, ctx: &egui::Context) {
        if self.program.fullscreen.is_none() {
            self.program.output = self.program.output.or(self.live.output);
        }
        self.program.enlarged = false;
        let _ = ctx;
        let rect = screen.unwrap_or([0, 0, 0, 0]);
        self.program.fullscreen = Some(rect);
        self.program.moved_at = Instant::now();
    }

    /// Programmfenster und Vollbild zeichnen (jedes in seinem eigenen Fenster).
    pub fn program_viewports(&mut self, ctx: &egui::Context, frame: &eframe::Frame) {
        // Strg+Alt+P: Programmbild im ganzen Fenster; Esc zurück
        if self.mode == crate::app::Mode::Record && !ctx.wants_keyboard_input() {
            let (toggle, esc) = ctx.input(|i| (i.modifiers.ctrl && i.modifiers.alt && i.key_pressed(egui::Key::P), i.key_pressed(egui::Key::Escape)));
            if toggle && self.live.output.is_some() {
                self.program.enlarged = !self.program.enlarged;
            } else if esc && self.program.enlarged {
                self.program.enlarged = false;
            }
        }
        if self.mode != crate::app::Mode::Record {
            self.program.enlarged = false;
        }
        let rs = frame.wgpu_render_state().cloned();
        if self.program.window_open {
            let id = egui::ViewportId::from_hash_of("program-window");
            let name = self.program_output().and_then(|o| self.project.node(o)).map(|n| n.name.clone()).unwrap_or_else(|| tr("Programmbild", "Program Picture").into());
            let mut builder = egui::ViewportBuilder::default().with_title(name).with_app_id(crate::APP_ID).with_inner_size([512.0, 288.0]).with_min_inner_size([240.0, 135.0]);
            builder = if self.program.on_top { builder.with_always_on_top() } else { builder.with_window_level(egui::WindowLevel::Normal) };
            ctx.show_viewport_immediate(id, builder, |ctx, _| {
                if ctx.input(|i| i.viewport().close_requested()) {
                    self.program.window_open = false;
                }
                // Das Fenster behält die Form der Ausgabe (die Breite bleibt)
                let aspect = self.program_output().and_then(|o| self.project.node(o)).map(|n| n.composition.aspect as f32).unwrap_or(16.0 / 9.0);
                if let Some(r) = ctx.input(|i| i.viewport().inner_rect) {
                    let want = r.width() / aspect;
                    if (r.height() - want).abs() > 2.0 && !ctx.input(|i| i.pointer.any_down()) {
                        ctx.send_viewport_cmd(egui::ViewportCommand::InnerSize(Vec2::new(r.width(), want)));
                    }
                }
                self.program_screen(ctx, rs.as_ref(), false);
            });
        }
        if self.program.fullscreen.is_some() {
            let id = egui::ViewportId::from_hash_of("program-fullscreen");
            // The desktop places it: on the screen the app is on
            let builder = egui::ViewportBuilder::default().with_title(tr("Programmbild", "Program Picture")).with_app_id(crate::APP_ID).with_decorations(false).with_fullscreen(true).with_taskbar(false);
            ctx.show_viewport_immediate(id, builder, |ctx, _| {
                let esc = ctx.input(|i| i.key_pressed(egui::Key::Escape) || i.viewport().close_requested());
                if esc {
                    self.leave_fullscreen();
                    return;
                }
                self.program_screen(ctx, rs.as_ref(), true);
            });
        }
    }

    fn leave_fullscreen(&mut self) {
        self.program.fullscreen = None;
        if self.program.from_window {
            self.program.from_window = false;
            self.program.window_open = true;
        }
    }

    /// Das Programmbild mit Abzeichen, für Programmfenster und Vollbild. Die Steuerung zeigt sich,
    /// während der Zeiger sich bewegt.
    fn program_screen(&mut self, ctx: &egui::Context, rs: Option<&egui_wgpu::RenderState>, fullscreen: bool) {
        let p = Palette::get(ctx);
        if ctx.input(|i| i.pointer.delta() != Vec2::ZERO || i.pointer.any_pressed()) {
            self.program.moved_at = Instant::now();
        }
        let out = self.program_output();
        let mut toggle_full = false;
        egui::CentralPanel::default().frame(egui::Frame::new().fill(Color32::BLACK)).show(ctx, |ui| {
            let area = ui.max_rect();
            // Ziehen bewegt das Fenster, ein Doppelklick wechselt ins Vollbild und zurück
            let resp = ui.interact(area, ui.id().with("program-surface"), Sense::click_and_drag());
            if resp.double_clicked() {
                toggle_full = true;
            } else if resp.drag_started() && !fullscreen {
                ctx.send_viewport_cmd(egui::ViewportCommand::StartDrag);
            }
            let node = out.and_then(|o| self.project.node(o)).cloned();
            let has_inputs = out.is_some_and(|o| !self.project.inputs(o, mc_model::Media::Video).is_empty());
            match (node.as_ref(), out.and_then(|o| self.engine.hubs.latest(self.program_hub(o))), rs) {
                (Some(n), Some(f), Some(rs)) if has_inputs => {
                    let aspect = n.composition.aspect as f32;
                    let size = if area.width() / area.height() > aspect { Vec2::new(area.height() * aspect, area.height()) } else { Vec2::new(area.width(), area.width() / aspect) };
                    let tex = self.textures.id(rs, &f.texture);
                    egui::Image::new(egui::load::SizedTexture::new(tex, size)).paint_at(ui, Rect::from_center_size(area.center(), size));
                }
                _ => {
                    let text = match &node {
                        Some(n) => format!("{}\n{} {}.", ph::SELECTION, tr("Verbinde eine Videoquelle mit", "Connect a video source to"), n.name),
                        None => ph::SELECTION.to_string(),
                    };
                    ui.painter().text(area.center(), egui::Align2::CENTER_CENTER, text, theme::regular(13.0), Color32::from_white_alpha(140));
                }
            }
            // A snapshot of this picture: a short flash, then – at the top, away from the controls –
            // where it went
            if let Some(o) = out {
                crate::snapshot::feedback(self, ui, area, o, true, &p);
            }
            // REC, PAUSE oder LIVE in der Ecke
            if let Some(n) = &node {
                let scale = if fullscreen { 1.6 } else { 1.2 };
                if let Some((text, color)) = badge(self, n.kind, &p) {
                    let g = ui.painter().layout_no_wrap(text.into(), theme::bold(10.0 * scale), Color32::WHITE);
                    let pad = if fullscreen { 24.0 } else { 10.0 };
                    let r = Rect::from_min_size(Pos2::new(area.right() - pad - g.size().x - 12.0 * scale, area.top() + pad), g.size() + Vec2::new(12.0, 6.0) * scale);
                    ui.painter().rect_filled(r, 4.0 * scale, color);
                    ui.painter().galley(r.min + Vec2::new(6.0, 3.0) * scale, g, Color32::WHITE);
                }
            }
        });
        // Steuerung unten: Ausgabe, Nadel (vorne halten), Vollbild
        let rest = self.program.moved_at.elapsed() > Duration::from_millis(2500);
        let over = ctx.input(|i| i.pointer.hover_pos()).is_some_and(|pos| ctx.screen_rect().bottom() - pos.y < 80.0);
        let visible = !rest || over;
        if visible {
            let screen = ctx.screen_rect();
            let margin = if fullscreen { 28.0 } else { 12.0 };
            egui::Area::new(egui::Id::new("program-controls"))
                .fixed_pos(Pos2::new(screen.center().x, screen.bottom() - margin))
                .pivot(egui::Align2::CENTER_BOTTOM)
                .order(egui::Order::Foreground)
                .show(ctx, |ui| {
                    egui::Frame::new().fill(Color32::from_black_alpha(155)).corner_radius(16.0).stroke(egui::Stroke::new(0.5_f32, Color32::from_white_alpha(38))).inner_margin(egui::Margin::symmetric(14, 6)).show(ui, |ui| {
                        *ui.visuals_mut() = egui::Visuals::dark();
                        ui.horizontal(|ui| {
                            let outputs: Vec<(Uuid, String)> = self.project.nodes.iter().filter(|n| n.kind.arranges_video()).map(|n| (n.id, n.name.clone())).collect();
                            if let Some(o) = out.filter(|_| outputs.len() > 1) {
                                let current = outputs.iter().find(|x| x.0 == o).map(|x| x.1.clone()).unwrap_or_default();
                                egui::ComboBox::from_id_salt("program-output").selected_text(current).show_ui(ui, |ui| {
                                    for (id, name) in &outputs {
                                        if ui.selectable_label(*id == o, name).clicked() {
                                            self.program.output = Some(*id);
                                        }
                                    }
                                });
                            }
                            if let Some(o) = out.filter(|o| self.can_take_snapshot(Some(*o))) {
                                crate::snapshot::button(self, ui, o, true);
                            }
                            if !fullscreen {
                                let pin = ph::PUSH_PIN;
                                if ui.selectable_label(self.program.on_top, pin).on_hover_text(tr("Fenster vor anderen Apps halten", "Keep this window in front of other apps")).clicked() {
                                    self.program.on_top = !self.program.on_top;
                                    let level = if self.program.on_top { egui::WindowLevel::AlwaysOnTop } else { egui::WindowLevel::Normal };
                                    ui.ctx().send_viewport_cmd(egui::ViewportCommand::WindowLevel(level));
                                }
                            }
                            let (icon, tip) = if fullscreen { (ph::ARROWS_IN, tr("Vollbild beenden (Esc)", "Leave Full Screen (Esc)")) } else { (ph::ARROWS_OUT, tr("Vollbild", "Full Screen")) };
                            if ui.button(icon).on_hover_text(tip).clicked() {
                                toggle_full = true;
                            }
                        });
                    });
                });
        } else if fullscreen {
            // Im Vollbild verschwindet der Zeiger nach einer Ruhepause
            ctx.set_cursor_icon(egui::CursorIcon::None);
        }
        if !visible || !rest {
            ctx.request_repaint_after(Duration::from_millis(250));
        }
        if toggle_full {
            if fullscreen {
                self.leave_fullscreen();
            } else {
                // Auf dem Bildschirm des Programmfensters (the desktop places it)
                self.program.window_open = false;
                self.program.from_window = true;
                self.program.fullscreen = Some([0, 0, 0, 0]);
                self.program.moved_at = Instant::now();
            }
        }
    }
}

/// REC oder PAUSE an einer Dateiausgabe während der Aufnahme, LIVE an einem laufenden Livestream.
pub fn badge(app: &App, kind: NodeKind, p: &Palette) -> Option<(&'static str, Color32)> {
    match kind {
        NodeKind::FileRecorder if app.engine.is_recording() => Some(if app.engine.is_paused() { ("PAUSE", p.orange) } else { ("REC", p.red) }),
        _ => None,
    }
}

/// Screens to choose from for full screen. Under Wayland a program neither knows where the
/// screens are nor may it place a window on one: full screen goes to the screen the main window
/// is on, so there is nothing to choose and the list is empty.
pub fn screens() -> Vec<(String, [i32; 4])> {
    Vec::new()
}

/// Neben den Ausgaben-Tabs: über das ganze Fenster (bzw. zurück), schwebendes Fenster, Vollbild
/// (bei mehreren Bildschirmen ein Menü) – in dieser Reihenfolge, auch in einer Zeile von rechts.
pub fn view_buttons(app: &mut App, ui: &mut egui::Ui) {
    let order: [u8; 3] = if ui.layout().prefer_right_to_left() { [2, 1, 0] } else { [0, 1, 2] };
    for which in order {
        match which {
            0 => {
                let enlarged = app.program.enlarged;
                let (icon, tip) = if enlarged {
                    (ph::ARROWS_IN_SIMPLE, tr("Zurück in den Live-Bereich (Esc)", "Back to the live panel (Esc)"))
                } else {
                    (ph::ARROWS_OUT_SIMPLE, tr("Programmbild im ganzen Fenster zeigen (Strg+Alt+P)", "Show the program picture across the whole window (Ctrl+Alt+P)"))
                };
                if ui.add(egui::Button::new(icon).frame(false)).on_hover_text(tip).clicked() {
                    app.program.enlarged = !enlarged;
                }
            }
            1 => {
                if ui.add(egui::Button::new(ph::PICTURE_IN_PICTURE).frame(false)).on_hover_text(tr("Das Programmbild in einem eigenen Fenster, das vorne bleibt – z. B. neben einem Meeting", "The program picture in its own window that stays in front – e.g. next to a meeting")).clicked() {
                    app.show_program_window();
                }
            }
            _ => {
                let list = screens();
                if list.len() > 1 {
                    ui.menu_button(ph::ARROWS_OUT, |ui| {
                        for (name, rect) in list {
                            if ui.button(name).clicked() {
                                ui.close_menu();
                                let ctx = ui.ctx().clone();
                                app.show_program_fullscreen(Some(rect), &ctx);
                            }
                        }
                    })
                    .response
                    .on_hover_text(tr("Das Programmbild im Vollbild auf einem Bildschirm – Esc beendet es", "The program picture full screen on a display – Esc leaves it"));
                } else if ui.add(egui::Button::new(ph::ARROWS_OUT).frame(false)).on_hover_text(tr("Das Programmbild im Vollbild – Esc beendet es", "The program picture full screen – Esc leaves it")).clicked() {
                    let ctx = ui.ctx().clone();
                    app.show_program_fullscreen(None, &ctx);
                }
            }
        }
    }
}
