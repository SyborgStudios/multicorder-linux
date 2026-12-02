//! Bibliothek (Mac: `UI/Library/LibrarySidebar.swift`): Geräte, Bildschirme, Fenster, Effekte,
//! Testsignale, Compositing, Ausgaben. Ziehen auf die Fläche oder Doppelklick fügt hinzu.
//! Linux: one entry each for "a screen" and "a window" – which one is asked by the desktop.

use crate::app::{App, Selection};
use crate::theme::{self, Palette};
use crate::widgets;
use eframe::egui::{self, Color32, Pos2, Rect, Sense, Vec2};
use egui_phosphor::regular as ph;
use mc_model::i18n::tr;
use mc_model::settings::DeviceRef;
use mc_model::{NodeKind, Project, Uuid};

#[derive(Clone, Debug)]
pub enum LibraryItem {
    Kind(NodeKind),
    Camera(DeviceRef),
    Microphone(DeviceRef),
}

impl LibraryItem {
    pub fn kind(&self) -> NodeKind {
        match self {
            LibraryItem::Kind(k) => *k,
            LibraryItem::Camera(_) => NodeKind::Camera,
            LibraryItem::Microphone(_) => NodeKind::Microphone,
        }
    }

    pub fn add(&self, p: &mut Project, pos: [f64; 2]) -> Uuid {
        match self {
            LibraryItem::Kind(k) => p.add_node(*k, None, pos),
            LibraryItem::Camera(d) => {
                let id = p.add_node(NodeKind::Camera, Some(&d.name), pos);
                p.node_mut(id).unwrap().settings.camera.device = Some(d.clone());
                id
            }
            LibraryItem::Microphone(d) => {
                let id = p.add_node(NodeKind::Microphone, Some(&clean_mic_name(&d.name)), pos);
                let settings = &mut p.node_mut(id).unwrap().settings.microphone;
                settings.device = Some(d.clone());
                // A microphone measured before starts with its audio delay.
                settings.sync_offset_ms = mc_engine::live_sync::MeasuredOffsets::standard().value(Some(&d.id)).unwrap_or(0.0);
                id
            }
        }
    }

    /// What tells this row of the library from every other. The name alone does not: a webcam
    /// can be listed under "Cameras" and under "Microphones" with the same name – if both rows
    /// shared one id, only the lower one would react to the pointer, to clicks and to dragging.
    pub fn key(&self) -> String {
        match self {
            LibraryItem::Kind(k) => format!("kind:{k:?}"),
            LibraryItem::Camera(d) => format!("camera:{}", d.id),
            LibraryItem::Microphone(d) => format!("microphone:{}", d.id),
        }
    }

    /// Schon auf der Fläche?
    fn on_canvas(&self, p: &Project) -> bool {
        p.nodes.iter().any(|n| match self {
            LibraryItem::Camera(d) => n.settings.camera.device.as_ref().is_some_and(|x| x.id == d.id) && n.kind == NodeKind::Camera,
            LibraryItem::Microphone(d) => n.settings.microphone.device.as_ref().is_some_and(|x| x.id == d.id) && n.kind == NodeKind::Microphone,
            LibraryItem::Kind(k) => *k == NodeKind::SystemAudio && n.kind == NodeKind::SystemAudio,
        })
    }
}

/// The name a microphone node gets (the device name as the desktop shows it).
fn clean_mic_name(name: &str) -> String {
    name.to_string()
}

fn header(ui: &mut egui::Ui, text: &str, p: &Palette) {
    ui.add_space(8.0);
    ui.label(egui::RichText::new(text).font(theme::semibold(11.0)).color(p.secondary));
}

fn row(app: &mut App, ui: &mut egui::Ui, item: LibraryItem, title: &str, detail: Option<&str>, p: &Palette) {
    let kind = item.kind();
    let on_canvas = item.on_canvas(&app.project);
    let id = ui.id().with(item.key());
    let (rect, _) = ui.allocate_exact_size(Vec2::new(ui.available_width(), if detail.is_some() { 36.0 } else { 28.0 }), Sense::hover());
    let resp = ui.interact(rect, id, Sense::click_and_drag());
    if resp.hovered() {
        ui.painter().rect_filled(rect, 6.0, p.primary(0.05));
    }
    let tile = Rect::from_min_size(Pos2::new(rect.left() + 4.0, rect.center().y - 11.0), Vec2::splat(22.0));
    widgets::node_tile(ui.painter(), tile, theme::tint(kind), kind, 5.0, 11.0);
    let text_left = tile.right() + 8.0;
    let max_w = rect.right() - text_left - 26.0;
    let galley = widgets::one_line(ui, title, theme::regular(13.0), p.text, max_w);
    let ty = if detail.is_some() { rect.top() + 3.0 } else { rect.center().y - galley.size().y / 2.0 };
    ui.painter().galley(Pos2::new(text_left, ty), galley, p.text);
    if let Some(d) = detail {
        let g = widgets::one_line(ui, d, theme::regular(10.5), p.secondary, max_w);
        ui.painter().galley(Pos2::new(text_left, rect.top() + 20.0), g, p.secondary);
    }
    let right = Pos2::new(rect.right() - 12.0, rect.center().y);
    if on_canvas {
        ui.painter().text(right, egui::Align2::CENTER_CENTER, ph::CHECK_CIRCLE, theme::filled(14.0), p.secondary);
    } else if resp.hovered() {
        ui.painter().text(right, egui::Align2::CENTER_CENTER, ph::PLUS_CIRCLE, theme::filled(15.0), p.accent);
    }
    if resp.drag_started() {
        resp.dnd_set_drag_payload(item.clone());
    }
    if resp.dragged() {
        // Vorschau am Zeiger
        if let Some(ptr) = ui.ctx().pointer_interact_pos() {
            egui::Area::new(egui::Id::new("drag-preview")).fixed_pos(ptr + Vec2::new(8.0, 8.0)).order(egui::Order::Tooltip).show(ui.ctx(), |ui| {
                egui::Frame::new().fill(p.card).corner_radius(8.0).inner_margin(8.0).show(ui, |ui| {
                    ui.label(format!("{}  {title}", theme::icon(kind)));
                });
            });
        }
    }
    let clicked_plus = resp.clicked() && ui.input(|i| i.pointer.interact_pos()).is_some_and(|ptr| ptr.x > rect.right() - 24.0);
    if resp.double_clicked() || (clicked_plus && !on_canvas) {
        // neben die vorhandenen Nodes setzen
        let max_y = app.project.nodes.iter().filter(|n| n.kind.is_source() == kind.is_source()).map(|n| n.position[1] + mc_model::canvas::node_height(n.kind)).fold(40.0f64, f64::max);
        let x = if kind.is_output() { 80.0 + 340.0 } else if kind.is_source() { 80.0 } else { 80.0 + 170.0 };
        let y = if app.project.nodes.is_empty() { 40.0 } else { max_y + 32.0 };
        let id = item.add(&mut app.project, [x, y]);
        app.selection = Selection::Node(id);
        app.changed();
    }
}

pub fn show(app: &mut App, ui: &mut egui::Ui, p: &Palette) {
    let snap = app.devices.lock().clone();
    egui::ScrollArea::vertical().auto_shrink([false, false]).show(ui, |ui| {
        ui.spacing_mut().item_spacing.y = 2.0;
        header(ui, tr("Kameras", "Cameras"), p);
        if snap.devices.cameras.is_empty() {
            ui.label(egui::RichText::new(tr("Keine Kamera angeschlossen", "No camera connected")).font(theme::regular(12.0)).color(p.tertiary));
        }
        for c in &snap.devices.cameras {
            row(app, ui, LibraryItem::Camera(c.clone()), &c.name, None, p);
        }
        header(ui, tr("Mikrofone", "Microphones"), p);
        for m in &snap.devices.microphones {
            row(app, ui, LibraryItem::Microphone(m.clone()), &clean_mic_name(&m.name), None, p);
        }
        header(ui, tr("Gäste", "Guests"), p);
        row(app, ui, LibraryItem::Kind(NodeKind::Guest), NodeKind::Guest.default_name(), Some(tr("per Link, im Browser", "by link, in the browser")), p);
        row(app, ui, LibraryItem::Kind(NodeKind::GuestScreen), NodeKind::GuestScreen.default_name(), None, p);
        // Screens and windows: the desktop's own dialog chooses which one when the node is added
        // (a program cannot list them under Wayland). Several of each are fine.
        header(ui, tr("Bildschirme und Fenster", "Screens and Windows"), p);
        let dialog = tr("Auswahl im Dialog des Desktops", "chosen in the desktop's dialog");
        row(app, ui, LibraryItem::Kind(NodeKind::Screen), tr("Bildschirm …", "Screen …"), Some(dialog), p);
        row(app, ui, LibraryItem::Kind(NodeKind::Window), tr("Fenster …", "Window …"), Some(dialog), p);
        row(app, ui, LibraryItem::Kind(NodeKind::SystemAudio), NodeKind::SystemAudio.default_name(), None, p);

        header(ui, tr("Videoeffekte", "Video Effects"), p);
        let effects = [NodeKind::BackgroundEffect, NodeKind::MirrorEffect, NodeKind::FilterEffect, NodeKind::LogoOverlay, NodeKind::TextOverlay];
        let n = if app.library_effects_expanded { effects.len() } else { 1 };
        for k in effects.iter().take(n) {
            row(app, ui, LibraryItem::Kind(*k), k.default_name(), None, p);
        }
        let label = if app.library_effects_expanded {
            format!("{}  {}", ph::CARET_UP, tr("Weniger zeigen", "Show Less"))
        } else {
            format!("{}  {} {}", ph::CARET_DOWN, effects.len() - 1, tr("weitere zeigen", "More"))
        };
        if ui.add(egui::Button::new(egui::RichText::new(label).font(theme::regular(12.0)).color(p.accent)).frame(false)).clicked() {
            app.library_effects_expanded = !app.library_effects_expanded;
        }

        header(ui, tr("Audioeffekte", "Audio Effects"), p);
        row(app, ui, LibraryItem::Kind(NodeKind::VoiceCleanup), NodeKind::VoiceCleanup.default_name(), None, p);

        header(ui, tr("Testsignale", "Test Signals"), p);
        row(app, ui, LibraryItem::Kind(NodeKind::TestPattern), NodeKind::TestPattern.default_name(), None, p);
        row(app, ui, LibraryItem::Kind(NodeKind::TestTone), NodeKind::TestTone.default_name(), None, p);

        header(ui, tr("Kombinieren", "Combine"), p);
        row(app, ui, LibraryItem::Kind(NodeKind::Compositing), NodeKind::Compositing.default_name(), Some(tr("Bilder und Ton in eins – dann aufnehmen oder streamen", "Pictures and sound into one – then record or stream it")), p);

        header(ui, tr("Ausgaben", "Outputs"), p);
        row(app, ui, LibraryItem::Kind(NodeKind::FileRecorder), tr("Dateiausgabe", "File Output"), None, p);
        row(app, ui, LibraryItem::Kind(NodeKind::VirtualCamera), NodeKind::VirtualCamera.default_name(), None, p);
        row(app, ui, LibraryItem::Kind(NodeKind::Stream), NodeKind::Stream.default_name(), None, p);

        ui.add_space(14.0);
        ui.separator();
        ui.vertical_centered(|ui| {
            ui.label(
                egui::RichText::new(tr("Auf die Arbeitsfläche ziehen oder doppelklicken zum Hinzufügen.", "Drag onto the canvas or double-click to add."))
                    .font(theme::regular(10.5))
                    .color(p.secondary),
            );
        });
    });
    let _ = Color32::WHITE;
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_webcam_and_its_microphone_are_two_rows() {
        let device = DeviceRef { id: "usb-046d_C270".into(), name: "C270 HD WEBCAM".into() };
        let camera = LibraryItem::Camera(device.clone());
        let microphone = LibraryItem::Microphone(device.clone());
        assert_ne!(camera.key(), microphone.key(), "same name, same hardware: still two rows");
        // two webcams of the same make differ in their device id
        let second = LibraryItem::Camera(DeviceRef { id: "usb-046d_C270-2".into(), name: device.name.clone() });
        assert_ne!(camera.key(), second.key());
        assert_ne!(LibraryItem::Kind(NodeKind::TestPattern).key(), LibraryItem::Kind(NodeKind::TestTone).key());
        // the two entries the desktop's own dialog answers are rows of their own as well
        assert_ne!(LibraryItem::Kind(NodeKind::Screen).key(), LibraryItem::Kind(NodeKind::Window).key());
    }
}
