//! Live-Bereich (Mac: `UI/Live/LivePanel.swift`, `MixerPanel.swift`): Programmmonitor mit
//! verschiebbaren Ebenen, Anordnung, Hauptquelle, Bild-in-Bild, Stil, Szenen, Mischpult.

use crate::app::App;
use crate::theme::{self, Palette};
use crate::widgets;
use eframe::egui::{self, Color32, Pos2, Rect, Sense, Stroke, Vec2};
use egui_phosphor::regular as ph;
use mc_engine::meters::MeterKey;
use mc_model::composition::{ContentMode, LayoutPreset, PipCorner, Rect as NRect};
use mc_model::i18n::tr;
use mc_model::mix::{format_db, snap_pan};
use mc_model::{NodeKind, Uuid};

#[derive(Default)]
pub struct LiveState {
    pub output: Option<Uuid>,
    pub layer: Option<Uuid>,
    /// Ebene ziehen: (Quelle, Griff: 0 = verschieben, 1–4 = Ecke)
    drag: Option<(Uuid, u8)>,
}

pub fn preset_icon(p: LayoutPreset, portrait: bool) -> &'static str {
    match p {
        LayoutPreset::Single => ph::RECTANGLE,
        LayoutPreset::SideBySide if portrait => ph::SQUARE_SPLIT_VERTICAL,
        LayoutPreset::SideBySide => ph::SQUARE_SPLIT_HORIZONTAL,
        LayoutPreset::PictureInPicture => ph::PICTURE_IN_PICTURE,
        LayoutPreset::Grid => ph::SQUARES_FOUR,
        LayoutPreset::Presenter => ph::PRESENTATION,
    }
}

pub fn show(app: &mut App, ui: &mut egui::Ui, p: &Palette, frame: &eframe::Frame) {
    app.live_height = ui.max_rect().height();
    // Die ganze Höhe belegen: egui merkt sich als Höhe des Bereichs die seines Inhalts – ohne das
    // spränge er nach dem Ziehen an der Trennlinie wieder zurück.
    ui.set_min_height(ui.max_rect().height());
    let outputs: Vec<(Uuid, String, NodeKind)> = app.project.nodes.iter().filter(|n| n.kind.arranges_video()).map(|n| (n.id, n.name.clone(), n.kind)).collect();
    if outputs.is_empty() {
        ui.centered_and_justified(|ui| {
            ui.label(
                egui::RichText::new(format!("{}\n\n{}", ph::SLIDERS, tr("Füge eine Ausgabe hinzu, um sie hier live zu steuern.", "Add an output to control it live here.")))
                    .font(theme::regular(13.0))
                    .color(p.tertiary),
            );
        });
        return;
    }
    if app.live.output.is_none_or(|o| !outputs.iter().any(|(id, ..)| *id == o)) {
        app.live.output = Some(outputs[0].0);
    }
    let out = app.live.output.unwrap();

    // Tastenkürzel: Strg+1–5 Anordnung, Strg+Alt+1–9 Szene
    if !ui.ctx().wants_keyboard_input() && !crate::widgets::modal_is_open(ui.ctx()) {
        let keys = [egui::Key::Num1, egui::Key::Num2, egui::Key::Num3, egui::Key::Num4, egui::Key::Num5, egui::Key::Num6, egui::Key::Num7, egui::Key::Num8, egui::Key::Num9];
        let (ctrl, alt) = ui.input(|i| (i.modifiers.ctrl, i.modifiers.alt));
        for (i, k) in keys.iter().enumerate() {
            if ctrl && ui.input(|inp| inp.key_pressed(*k)) {
                let node = app.project.node_mut(out).unwrap();
                if alt {
                    if let Some(scene) = node.composition.scenes.get(i).map(|s| s.id) {
                        node.composition.recall(scene);
                        app.changed();
                    }
                } else if i < 5 && node.composition.layers.len() >= 2 || i == 0 {
                    node.composition.apply(LayoutPreset::ALL[i.min(4)], None, true);
                    app.changed();
                }
            }
        }
    }

    let rect = ui.max_rect();
    let width = rect.width();
    let arrange_w = if width > 820.0 { 256.0 } else { 228.0 };
    let channels = app.project.node(out).map(|n| n.mix.channels.len()).unwrap_or(0) as f32;
    // Next to the arrangement: the mixer of an output or compositing; for a guest, what they hear
    let is_guest = app.project.kind(out) == Some(NodeKind::Guest);
    let has_mixer = is_guest || app.project.node(out).is_some_and(|n| n.kind.has_program());
    let mixer_w = if is_guest {
        (0.26 * width).clamp(170.0, 250.0)
    } else if has_mixer {
        (channels * 74.0 + 130.0).min((0.32 * width).max(150.0))
    } else {
        0.0
    };
    let monitor_w = (width - arrange_w - mixer_w).max(180.0);
    let monitor_rect = Rect::from_min_size(rect.min, Vec2::new(monitor_w, rect.height()));
    let arrange_rect = Rect::from_min_size(Pos2::new(monitor_rect.right(), rect.top()), Vec2::new(arrange_w, rect.height()));
    let mixer_rect = Rect::from_min_max(Pos2::new(arrange_rect.right(), rect.top()), rect.max);
    let line = Stroke::new(1.0_f32, p.primary(0.08));
    ui.painter().line_segment([arrange_rect.left_top(), arrange_rect.left_bottom()], line);
    if has_mixer {
        ui.painter().line_segment([mixer_rect.left_top(), mixer_rect.left_bottom()], line);
    }

    ui.allocate_new_ui(egui::UiBuilder::new().max_rect(monitor_rect.shrink(12.0)), |ui| monitor(app, ui, p, frame, &outputs, out));
    ui.allocate_new_ui(egui::UiBuilder::new().max_rect(arrange_rect.shrink(12.0)), |ui| {
        egui::ScrollArea::vertical().id_salt("arrange").auto_shrink([false, false]).show(ui, |ui| arrangement(app, ui, p, out));
    });
    if is_guest {
        ui.allocate_new_ui(egui::UiBuilder::new().max_rect(mixer_rect.shrink(12.0)), |ui| {
            egui::ScrollArea::vertical().id_salt("guest-return").auto_shrink([false, false]).show(ui, |ui| guest_return(app, ui, p, out));
        });
    } else if has_mixer {
        ui.allocate_new_ui(egui::UiBuilder::new().max_rect(mixer_rect.shrink(12.0)), |ui| mixer(app, ui, p, out));
    }
}

/// Next to a guest's arrangement: what they hear. Their mix follows the mixers of what goes back
/// to them and leaves out their own voice, so there is nothing to set here – and the way to
/// bring them into a picture of their own with what they see.
fn guest_return(app: &mut App, ui: &mut egui::Ui, p: &Palette, guest: Uuid) {
    let Some(name) = app.project.node(guest).map(|n| n.name.clone()) else { return };
    let small = |ui: &mut egui::Ui, text: String, color: Color32| {
        ui.label(egui::RichText::new(text).font(theme::regular(10.5)).color(color));
    };
    widgets::section_title(ui, &tr("{} hört", "{} Hears").replace("{}", &name), p);
    let inputs = app.project.inputs(guest, mc_model::Media::Audio);
    if inputs.is_empty() {
        let hint = tr("Schließ ein Mikrofon oder eine Ausgabe an {} an, sonst hört dein Gast dich nicht.", "Connect a microphone or an output to {} so they hear you.");
        ui.label(egui::RichText::new(hint.replace("{}", &name)).font(theme::regular(12.0)).color(p.secondary));
    } else {
        for id in inputs {
            let Some(n) = app.project.node(id) else { continue };
            let label = if n.kind.has_program() { tr("Mix von {}", "Mix of {}").replace("{}", &n.name) } else { n.name.clone() };
            ui.add(egui::Label::new(egui::RichText::new(format!("{}  {label}", theme::icon(n.kind))).font(theme::regular(12.0)).color(p.text)).truncate());
        }
        small(ui, tr("Ohne die eigene Stimme. Tragt bitte beide Kopfhörer.", "Without their own voice. Please both wear headphones.").to_string(), p.secondary);
    }
    ui.add_space(10.0);
    let icon = theme::icon(NodeKind::Compositing);
    match app.project.program_showing(guest).map(|n| (n.id, n.name.clone())) {
        Some((id, there)) => {
            let hint = tr("{} ist dort mit deinen Bildern im Bild", "{} is in the picture there, with your pictures").replace("{}", &name);
            if ui.button(format!("{icon}  {}", tr("{} zeigen", "Show {}").replace("{}", &there))).on_hover_text(hint).clicked() {
                app.live.output = Some(id);
                app.live.layer = None;
            }
        }
        None => {
            let hint = tr(
                "Ein Compositing-Node mit dem, was {} sieht, und {} selbst: anordnen, den Smart-Schnitt dem folgen lassen, der spricht, aufnehmen oder streamen",
                "A compositing node with what {} sees plus {}: arrange it, let Smart Cut follow who speaks, record or stream it",
            )
            .replace("{}", &name);
            if ui.button(format!("{icon}  {}", tr("{} ins Bild holen", "Bring {} into the Picture").replace("{}", &name))).on_hover_text(hint).clicked() {
                app.bring_into_picture(guest);
            }
        }
    }
    ui.add_space(6.0);
    let note = tr("Links siehst du, was {} sieht. Das eigene Kamerabild bleibt klein auf der Gastseite – ohne Verzögerung.", "The picture on the left is what {} sees. Their own camera stays small on their page, without delay.");
    small(ui, note.replace("{}", &name), p.tertiary);
}

/// Das Programmbild des Live-Bereichs über das ganze Hauptfenster – etwa um ein Meeting zu sehen,
/// während es aufgenommen wird; weiter anordbar. Esc macht es wieder klein.
pub fn enlarged(app: &mut App, ui: &mut egui::Ui, p: &Palette, frame: &eframe::Frame) {
    let outputs: Vec<(Uuid, String, NodeKind)> = app.project.nodes.iter().filter(|n| n.kind.arranges_video()).map(|n| (n.id, n.name.clone(), n.kind)).collect();
    let Some(out) = app.live.output.filter(|o| outputs.iter().any(|(id, ..)| id == o)) else {
        app.program.enlarged = false;
        return;
    };
    let rect = ui.max_rect().shrink(16.0);
    ui.allocate_new_ui(egui::UiBuilder::new().max_rect(rect), |ui| monitor(app, ui, p, frame, &outputs, out));
}

fn monitor(app: &mut App, ui: &mut egui::Ui, p: &Palette, frame: &eframe::Frame, outputs: &[(Uuid, String, NodeKind)], out: Uuid) {
    // The column as it was handed out: content wider than it would stretch it, and the monitor
    // below would then spill over the arrangement next to it (narrow windows, as tiled ones are).
    let column = ui.max_rect();
    ui.set_clip_rect(column.expand(1.0).intersect(ui.clip_rect()));
    // Ausgaben-Tabs und Format
    ui.horizontal(|ui| {
        let mut sel = out;
        let items: Vec<(Uuid, String)> = outputs.iter().map(|(id, name, k)| (*id, format!("{} {}", theme::icon(*k), name))).collect();
        // Tabs only while they fit next to the buttons on the right (snapshot, the three views,
        // and for a virtual camera the mirror); otherwise a menu
        let is_camera = outputs.iter().any(|(id, _, k)| *id == out && *k == NodeKind::VirtualCamera);
        let buttons = if is_camera { 140.0 } else { 112.0 };
        let font = theme::regular(12.0);
        let tabs_width: f32 = items.iter().map(|(_, label)| ui.fonts(|f| f.layout_no_wrap(label.clone(), font.clone(), Color32::WHITE).size().x) + 22.0).sum();
        if outputs.len() <= 4 && tabs_width + buttons <= column.width() {
            if widgets::segmented(ui, &mut sel, &items, p) {
                app.live.output = Some(sel);
                app.live.layer = None;
            }
        } else {
            let current = outputs.iter().find(|o| o.0 == out).map(|o| o.1.clone()).unwrap_or_default();
            // As wide as the room next to the buttons; a long name is cut short
            let room = Vec2::new((column.width() - buttons + 6.0).max(60.0), ui.spacing().interact_size.y);
            ui.allocate_ui_with_layout(room, egui::Layout::left_to_right(egui::Align::Center), |ui| {
                egui::ComboBox::from_id_salt("outputs").selected_text(current).width(60.0).truncate().show_ui(ui, |ui| {
                    for (id, name, _) in outputs {
                        if ui.selectable_label(*id == out, name).clicked() {
                            app.live.output = Some(*id);
                        }
                    }
                });
            });
        }
        let format = app.project.node(out).map(|n| {
            let (w, h) = n.output_size();
            format!("{w} × {h} · {} fps", n.output_frame_rate())
        });
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            // Größere Ansichten: ganzes Fenster, schwebendes Fenster, Vollbild
            crate::program::view_buttons(app, ui);
            crate::snapshot::button(app, ui, out, false);
            if is_camera {
                mirror_button(app, ui, out, p);
            }
            // das Format nur, wenn neben den Tabs Platz ist
            if let Some(text) = format.filter(|_| ui.available_width() > 120.0) {
                ui.add_space(6.0);
                ui.label(egui::RichText::new(text).font(theme::regular(10.5)).color(p.secondary));
            }
        });
    });
    ui.add_space(4.0);
    let avail = ui.available_rect_before_wrap().intersect(column);
    let Some(node) = app.project.node(out).cloned() else { return };
    let aspect = node.composition.aspect as f32;
    let size = if avail.width() / avail.height() > aspect { Vec2::new(avail.height() * aspect, avail.height()) } else { Vec2::new(avail.width(), avail.width() / aspect) };
    let mon = Rect::from_center_size(avail.center(), size);
    ui.painter().rect_filled(mon, 6.0, Color32::BLACK);
    let program = app.engine.hubs.latest(app.program_hub(out));
    // A virtual camera's picture is shown mirrored, like the self view in a meeting. Only here:
    // the frames, and the composition, stay as they are.
    let mirrored = node.is_preview_mirrored();
    if let (Some(f), Some(rs)) = (program, frame.wgpu_render_state()) {
        let id = app.textures.id(rs, &f.texture);
        let uv = if mirrored { Rect::from_min_max(Pos2::new(1.0, 0.0), Pos2::new(0.0, 1.0)) } else { Rect::from_min_max(Pos2::ZERO, Pos2::new(1.0, 1.0)) };
        egui::Image::new(egui::load::SizedTexture::new(id, mon.size())).uv(uv).corner_radius(6.0).paint_at(ui, mon);
    } else {
        ui.painter().text(
            mon.center(),
            egui::Align2::CENTER_CENTER,
            format!("{}\n{} {}.", ph::SELECTION, tr("Verbinde eine Videoquelle mit", "Connect a video source to"), node.name),
            theme::regular(12.0),
            Color32::from_white_alpha(140),
        );
    }
    // Abzeichen
    let badge = if node.kind == NodeKind::FileRecorder && app.engine.is_recording() {
        Some(if app.engine.is_paused() { ("PAUSE", p.orange) } else { ("REC", p.red) })
    } else {
        None
    };
    if let Some((text, color)) = badge {
        let g = ui.painter().layout_no_wrap(text.into(), theme::bold(10.0), Color32::WHITE);
        let r = Rect::from_min_size(Pos2::new(mon.right() - 8.0 - g.size().x - 12.0, mon.top() + 8.0), g.size() + Vec2::new(12.0, 6.0));
        ui.painter().rect_filled(r, 4.0, color);
        ui.painter().galley(r.min + Vec2::new(6.0, 3.0), g, Color32::WHITE);
    }

    // Ebenen: anzeigen, auswählen, verschieben, Ecken ziehen. On a mirrored picture the boxes,
    // handles and drags follow what is seen; the names stay readable.
    let to_screen = |r: &NRect| {
        let r = r.on_screen(mirrored);
        Rect::from_min_size(Pos2::new(mon.left() + r.x as f32 * mon.width(), mon.top() + r.y as f32 * mon.height()), Vec2::new(r.w as f32 * mon.width(), r.h as f32 * mon.height()))
    };
    // Where the four corners of a layer are drawn, in the composition's order: top left, top
    // right, bottom left, bottom right (mirrored: each on the other side)
    let corners = |r: Rect| if mirrored { [r.right_top(), r.left_top(), r.right_bottom(), r.left_bottom()] } else { [r.left_top(), r.right_top(), r.left_bottom(), r.right_bottom()] };
    let resp = ui.interact(mon, ui.id().with("monitor"), Sense::click_and_drag());
    let ptr = ui.input(|i| i.pointer.hover_pos());
    let layers = node.composition.layers.clone();
    for l in layers.iter().filter(|l| l.is_visible) {
        let r = to_screen(&l.frame);
        let selected = app.live.layer == Some(l.source_id);
        if selected {
            ui.painter().rect_stroke(r, 0.0, Stroke::new(2.0_f32, p.accent), egui::StrokeKind::Inside);
            for c in [r.left_top(), r.right_top(), r.left_bottom(), r.right_bottom()] {
                ui.painter().circle(c, 5.5, Color32::WHITE, Stroke::new(2.0_f32, p.accent));
            }
        } else if resp.hovered() {
            for w in [[r.left_top(), r.right_top()], [r.right_top(), r.right_bottom()], [r.right_bottom(), r.left_bottom()], [r.left_bottom(), r.left_top()]] {
                ui.painter().add(egui::Shape::dashed_line(&w, Stroke::new(1.0_f32, Color32::from_white_alpha(90)), 4.0, 3.0));
            }
        }
        // A switched-off source says so; its place stays empty
        let mut name = app.project.node(l.source_id).map(|n| n.name.clone()).unwrap_or_default();
        if app.project.node(app.project.picture_source(l.source_id)).is_some_and(|n| n.is_switched_off_source()) {
            name = format!("{name} · {}", tr("Aus", "Off"));
            ui.painter().with_clip_rect(r).text(r.center(), egui::Align2::CENTER_CENTER, format!("{}  {name}", ph::POWER), theme::regular(11.0), Color32::from_white_alpha(170));
        }
        if selected || resp.hovered() {
            let g = ui.painter().layout_no_wrap(name, theme::semibold(10.0), Color32::WHITE);
            let tag = Rect::from_min_size(r.min + Vec2::splat(4.0), g.size() + Vec2::new(10.0, 4.0));
            ui.painter().rect_filled(tag, 3.0, if selected { p.accent } else { Color32::from_black_alpha(140) });
            ui.painter().galley(tag.min + Vec2::new(5.0, 2.0), g, Color32::WHITE);
        }
    }
    if resp.drag_started() || resp.clicked() {
        // What was pressed is what is under the place of the press – a drag is only known as one
        // a few points later, and by then the pointer may have left the corner it took hold of.
        if let Some(pt) = ui.input(|i| i.pointer.press_origin()).or(ptr) {
            // Ecke der ausgewählten Ebene?
            let mut hit = None;
            if let Some(sel) = app.live.layer.and_then(|id| layers.iter().find(|l| l.source_id == id && l.is_visible)) {
                let r = to_screen(&sel.frame);
                for (i, c) in corners(r).iter().enumerate() {
                    if c.distance(pt) < 10.0 {
                        hit = Some((sel.source_id, i as u8 + 1));
                    }
                }
            }
            if hit.is_none() {
                hit = layers.iter().rev().filter(|l| l.is_visible).find(|l| to_screen(&l.frame).contains(pt)).map(|l| (l.source_id, 0));
            }
            app.live.layer = hit.map(|h| h.0);
            if resp.drag_started() {
                app.live.drag = hit;
            }
        }
    }
    if resp.dragged() {
        if let Some((id, handle)) = app.live.drag {
            let d = resp.drag_delta();
            // (a drag to the right on a mirrored picture moves the layer left in the composition)
            let (dx, dy) = ((if mirrored { -d.x } else { d.x } / mon.width()) as f64, (d.y / mon.height()) as f64);
            let free = ui.input(|i| i.modifiers.shift);
            if let Some(n) = app.project.node_mut(out) {
                n.composition.update_layer(id, |l| {
                    let f = &mut l.frame;
                    match handle {
                        0 => {
                            f.x += dx;
                            f.y += dy;
                        }
                        _ => {
                            let (mut x0, mut y0, mut x1, mut y1) = (f.x, f.y, f.max_x(), f.max_y());
                            match handle {
                                1 => {
                                    x0 += dx;
                                    y0 += dy;
                                }
                                2 => {
                                    x1 += dx;
                                    y0 += dy;
                                }
                                3 => {
                                    x0 += dx;
                                    y1 += dy;
                                }
                                _ => {
                                    x1 += dx;
                                    y1 += dy;
                                }
                            }
                            let w = (x1 - x0).max(0.05);
                            let mut h = (y1 - y0).max(0.05);
                            if !free {
                                h = w * f.h / f.w;
                                if handle == 1 || handle == 2 {
                                    y0 = y1 - h;
                                }
                            }
                            *f = NRect::new(x0, y0, w, h);
                        }
                    }
                });
                app.changed();
            }
        }
    }
    if resp.drag_stopped() {
        app.live.drag = None;
    }
    // A snapshot of this picture: a short flash, then where it went
    crate::snapshot::feedback(app, ui, mon, out, false, p);
}

/// Mirrors the live panel's picture of a virtual camera, like the self view in a meeting app
/// (saved per output).
fn mirror_button(app: &mut App, ui: &mut egui::Ui, out: Uuid, p: &Palette) {
    let on = app.project.node(out).is_some_and(|n| n.settings.virtual_camera.mirror_preview);
    let hint = if on {
        tr(
            "Gespiegelt wie dein eigenes Bild im Meeting – die anderen sehen es richtig herum. Klicke, um es ungespiegelt zu zeigen.",
            "Mirrored like your own picture in the meeting – the others see it the right way round. Click to show it unmirrored.",
        )
    } else {
        tr(
            "Bild gespiegelt zeigen, wie dein eigenes Bild im Meeting. Die anderen sehen es weiterhin richtig herum.",
            "Show the picture mirrored, like your own picture in the meeting. The others still see it the right way round.",
        )
    };
    let glyph = egui::RichText::new(ph::FLIP_HORIZONTAL).color(if on { p.accent } else { p.secondary });
    if ui.add(egui::Button::new(glyph).frame(false)).on_hover_text(hint).clicked() {
        if let Some(n) = app.project.node_mut(out) {
            n.settings.virtual_camera.mirror_preview = !on;
        }
        app.edited();
    }
}

fn arrangement(app: &mut App, ui: &mut egui::Ui, p: &Palette, out: Uuid) {
    let Some(node) = app.project.node(out).cloned() else { return };
    let c = node.composition.clone();
    let portrait = c.aspect < 1.0;
    let sources = c.sources();
    let mut changed = false;
    widgets::section_title(ui, tr("Anordnung", "Layout"), p);
    // The five buttons share the column's width: in a narrow window they were wider than it,
    // and everything laid out against the right edge after them ran past it.
    let preset_width = ((ui.available_width() - 16.0) / 5.0).clamp(28.0, 40.0).floor();
    ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing.x = 4.0;
        for (i, preset) in LayoutPreset::ALL.iter().enumerate() {
            let active = c.preset == Some(*preset);
            let enabled = sources.len() >= 2 || *preset == LayoutPreset::Single;
            let (r, resp) = ui.allocate_exact_size(Vec2::new(preset_width, 30.0), if enabled { Sense::click() } else { Sense::hover() });
            ui.painter().rect(
                r,
                7.0,
                if active { p.accent.gamma_multiply(0.25) } else { p.primary(0.06) },
                if active { Stroke::new(1.5_f32, p.accent) } else { Stroke::NONE },
                egui::StrokeKind::Inside,
            );
            let color = if active { p.accent } else if enabled { p.text } else { p.tertiary };
            ui.painter().text(r.center(), egui::Align2::CENTER_CENTER, preset_icon(*preset, portrait), theme::filled(15.0), color);
            let resp = resp.on_hover_text(format!("{} ({}+{})", preset.label(c.aspect), mc_model::i18n::keys("Strg"), i + 1));
            if resp.clicked() {
                app.project.node_mut(out).unwrap().composition.apply(*preset, None, true);
                changed = true;
            }
        }
    });

    // Smart Cut: aus, oder eine Vorlage, die dem benutzten Fenster und dem Sprecher folgt
    ui.add_space(14.0);
    widgets::section_title(ui, tr("Smart-Schnitt", "Smart Cut"), p);
    {
        use mc_model::composition::{AutomationTemplate, LayoutAutomation};
        let mut template = c.automation.as_ref().map(|a| a.template);
        let before = template;
        let shown = template.map_or(tr("Aus", "Off"), |t| t.label());
        egui::ComboBox::from_id_salt("smartcut").selected_text(shown).width(ui.available_width().min(232.0)).truncate().show_ui(ui, |ui| {
            ui.selectable_value(&mut template, None, tr("Aus", "Off"));
            ui.separator();
            for t in AutomationTemplate::window_templates() {
                ui.selectable_value(&mut template, Some(t), t.label());
            }
            ui.separator();
            for t in AutomationTemplate::speaker_templates() {
                ui.selectable_value(&mut template, Some(t), t.label());
            }
        });
        if template != before {
            let comp = &mut app.project.node_mut(out).unwrap().composition;
            match template {
                None => comp.set_automation(None),
                Some(t) => {
                    let mut a = comp.automation.clone().unwrap_or_default();
                    a.template = t;
                    comp.set_automation(Some(a));
                }
            }
            changed = true;
        }
        if let Some(a) = &c.automation {
            if a.template.follows_window() {
                let mut idle = a.speaker_when_idle;
                if ui.checkbox(&mut idle, tr("Sprecher groß, wenn niemand tippt", "Speaker big when nobody types")).changed() {
                    let comp = &mut app.project.node_mut(out).unwrap().composition;
                    comp.set_automation(Some(LayoutAutomation { speaker_when_idle: idle, ..a.clone() }));
                    changed = true;
                }
            }
            let text = if a.template.follows_window() {
                tr("Folgt dem Fenster, in dem du arbeitest, und dem, der spricht. Wählst du selbst eine Anordnung, schaltet es sich aus.", "Follows the window you work in and who speaks. Choosing a layout yourself turns it off.")
            } else {
                tr("Zeigt, wer gerade spricht. Wählst du selbst eine Anordnung, schaltet es sich aus.", "Shows whoever speaks. Choosing a layout yourself turns it off.")
            };
            ui.label(egui::RichText::new(text).font(theme::regular(10.5)).color(p.tertiary));
            changed |= voice_links(app, ui, p, out);
        }
    }

    if sources.len() >= 2 {
        ui.add_space(14.0);
        widgets::section_title(ui, tr("Hauptquelle", "Main Source"), p);
        ui.horizontal_wrapped(|ui| {
            let primary = c.primary_source_id.unwrap_or(sources[0]);
            for s in &sources {
                let name = app.project.node(*s).map(|n| n.name.clone()).unwrap_or_default();
                let sel = *s == primary;
                let g = ui.painter().layout_no_wrap(name.clone(), theme::regular(11.0), Color32::WHITE);
                let (r, resp) = ui.allocate_exact_size(g.size() + Vec2::new(18.0, 8.0), Sense::click());
                ui.painter().rect_filled(r, r.height() / 2.0, if sel { p.accent } else { p.primary(0.08) });
                ui.painter().text(r.center(), egui::Align2::CENTER_CENTER, name, theme::regular(11.0), if sel { Color32::WHITE } else { p.text });
                if resp.clicked() && !sel {
                    app.project.node_mut(out).unwrap().composition.focus(*s);
                    changed = true;
                }
            }
        });
    }

    if c.preset == Some(LayoutPreset::PictureInPicture) {
        ui.add_space(14.0);
        widgets::section_title(ui, tr("Bild-in-Bild", "Picture in Picture"), p);
        ui.horizontal(|ui| {
            for corner in [PipCorner::TopLeft, PipCorner::TopRight, PipCorner::BottomLeft, PipCorner::BottomRight] {
                let (r, resp) = ui.allocate_exact_size(Vec2::new(26.0, 17.0), Sense::click());
                ui.painter().rect_stroke(r, 3.0, Stroke::new(1.0_f32, p.primary(0.4)), egui::StrokeKind::Inside);
                let inner_size = Vec2::new(9.0, 6.0);
                let pos = match corner {
                    PipCorner::TopLeft => r.min + Vec2::splat(2.5),
                    PipCorner::TopRight => Pos2::new(r.right() - 2.5 - inner_size.x, r.top() + 2.5),
                    PipCorner::BottomLeft => Pos2::new(r.left() + 2.5, r.bottom() - 2.5 - inner_size.y),
                    PipCorner::BottomRight => r.max - Vec2::splat(2.5) - inner_size,
                };
                let active = c.style.pip_corner == corner;
                ui.painter().rect_filled(Rect::from_min_size(pos, inner_size), 1.5, if active { p.accent } else { p.primary(0.45) });
                if resp.clicked() && !active {
                    let comp = &mut app.project.node_mut(out).unwrap().composition;
                    comp.style.pip_corner = corner;
                    comp.restyle(true);
                    changed = true;
                }
            }
        });
        let mut size = c.style.pip_size;
        if ui.add(egui::Slider::new(&mut size, 0.15..=0.45).show_value(false).text(tr("Größe", "Size"))).changed() {
            let comp = &mut app.project.node_mut(out).unwrap().composition;
            comp.style.pip_size = size;
            comp.restyle(false);
            changed = true;
        }
    }

    ui.add_space(14.0);
    widgets::section_title(ui, tr("Stil", "Style"), p);
    let mut gap = c.style.gap;
    let mut corners = c.style.corner_radius;
    if ui.add(egui::Slider::new(&mut gap, 0.0..=0.05).show_value(false).text(tr("Abstand", "Spacing"))).changed() {
        let comp = &mut app.project.node_mut(out).unwrap().composition;
        comp.style.gap = gap;
        comp.restyle(false);
        changed = true;
    }
    if ui.add(egui::Slider::new(&mut corners, 0.0..=0.08).show_value(false).text(tr("Ecken", "Corners"))).changed() {
        let comp = &mut app.project.node_mut(out).unwrap().composition;
        comp.style.corner_radius = corners;
        comp.restyle(false);
        changed = true;
    }
    ui.horizontal(|ui| {
        let bg = c.background;
        let mut color = [bg.red as f32, bg.green as f32, bg.blue as f32];
        if ui.color_edit_button_rgb(&mut color).changed() {
            app.project.node_mut(out).unwrap().composition.background = mc_model::settings::Rgb::new(color[0] as f64, color[1] as f64, color[2] as f64);
            changed = true;
        }
        ui.label(tr("Hintergrund", "Background"));
    });

    ui.add_space(14.0);
    widgets::section_title(ui, tr("Szenen", "Scenes"), p);
    for (i, scene) in c.scenes.iter().enumerate() {
        let resp = ui.add_sized(
            Vec2::new(ui.available_width(), 22.0),
            egui::Button::new(egui::RichText::new(format!("{}{}", scene.name, if i < 9 { format!("      {}+{}", mc_model::i18n::keys("Strg+Alt"), i + 1) } else { String::new() })).font(theme::regular(12.0))),
        );
        if resp.clicked() {
            app.project.node_mut(out).unwrap().composition.recall(scene.id);
            changed = true;
        }
        let sid = scene.id;
        resp.context_menu(|ui| {
            if ui.button(tr("Mit aktueller Anordnung aktualisieren", "Update with Current Layout")).clicked() {
                app.project.node_mut(out).unwrap().composition.update_scene(sid);
                app.changed();
                ui.close_menu();
            }
            if ui.button(tr("Löschen", "Delete")).clicked() {
                app.project.node_mut(out).unwrap().composition.scenes.retain(|s| s.id != sid);
                app.changed();
                ui.close_menu();
            }
        });
    }
    if ui.add(egui::Button::new(egui::RichText::new(format!("{}  {}", ph::PLUS, tr("Aktuelle Anordnung sichern", "Save Current Layout"))).color(p.accent)).frame(false)).clicked() {
        app.project.node_mut(out).unwrap().composition.save_scene(None);
        changed = true;
    }

    // Ausgewählte Ebene
    if let Some(layer) = app.live.layer.and_then(|id| c.layer(id).cloned()) {
        ui.add_space(14.0);
        let name = app.project.node(layer.source_id).map(|n| n.name.clone()).unwrap_or_default();
        widgets::section_title(ui, &name, p);
        changed |= layer_controls(ui, p, &mut app.project.node_mut(out).unwrap().composition, &layer);
    }
    if changed {
        app.changed();
    }
}

/// Which microphone belongs to which camera of an output, so Smart Cut knows who speaks – shown
/// where it matters: several people in the picture. Under a linked microphone its level, which
/// shows that it hears the person.
fn voice_links(app: &mut App, ui: &mut egui::Ui, p: &Palette, out: Uuid) -> bool {
    let project = &app.project;
    let people: Vec<Uuid> = project.inputs(out, mc_model::Media::Video).into_iter().filter(|i| !project.shows_content(*i)).collect();
    let mut cameras: Vec<(Uuid, String, Option<Uuid>)> = Vec::new();
    for person in &people {
        let source = project.picture_source(*person);
        if let Some(n) = project.node(source).filter(|n| n.kind == NodeKind::Camera) {
            if !cameras.iter().any(|c| c.0 == source) {
                cameras.push((source, n.name.clone(), n.settings.camera.voice));
            }
        }
    }
    if people.len() < 2 || cameras.is_empty() || project.voice_candidates().is_empty() {
        return false;
    }
    let mut changed = false;
    ui.add_space(4.0);
    ui.label(egui::RichText::new(tr("Mikrofone", "Microphones")).font(theme::semibold(11.0)).color(p.secondary));
    let mut unlinked = false;
    for (camera, name, voice) in &cameras {
        let mut voice = *voice;
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = 5.0;
            ui.label(egui::RichText::new(theme::icon(NodeKind::Camera)).font(theme::regular(11.0)).color(p.secondary));
            let room = (ui.available_width() - 126.0).max(30.0);
            ui.allocate_ui_with_layout(Vec2::new(room, ui.spacing().interact_size.y), egui::Layout::left_to_right(egui::Align::Center), |ui| {
                ui.add(egui::Label::new(egui::RichText::new(name).font(theme::regular(11.5))).truncate());
            });
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                if crate::inspector::voice_picker(ui, "voice-link", &app.project, *camera, &mut voice, 112.0) {
                    if let Some(n) = app.project.node_mut(*camera) {
                        n.settings.camera.voice = voice;
                    }
                    changed = true;
                }
            });
        });
        match app.project.voice(*camera) {
            Some(microphone) => {
                let (bar, _) = ui.allocate_exact_size(Vec2::new(ui.available_width() - 18.0, 3.0), Sense::hover());
                widgets::meter(ui.painter(), bar.translate(Vec2::new(18.0, 0.0)), app.engine.meters.level(MeterKey::Source(microphone)), true, p);
            }
            None => unlinked = true,
        }
    }
    if cameras.len() > 1 && unlinked {
        ui.label(
            egui::RichText::new(tr(
                "Gib jeder Kamera das Mikrofon der Person darin – dann weiß der Smart-Schnitt, wen er zeigen soll.",
                "Give each camera the microphone of the person in it – then Smart Cut knows whom to show.",
            ))
            .font(theme::regular(10.5))
            .color(p.tertiary),
        );
    }
    changed
}

/// Ein Bild einer Anordnung: Füllen oder Einpassen, Ausschnitt je Seite, Reihenfolge, Ausblenden –
/// im Live-Bereich und im Inspektor des Schnitts für eine Szene. Gibt zurück, ob sich etwas geändert hat.
pub fn layer_controls(ui: &mut egui::Ui, p: &Palette, c: &mut mc_model::CompositionModel, layer: &mc_model::LayerPlacement) -> bool {
    let mut changed = false;
    let mut mode = layer.content_mode;
    if widgets::segmented(ui, &mut mode, &[(ContentMode::Fill, tr("Füllen", "Fill").to_string()), (ContentMode::Fit, tr("Einpassen", "Fit").to_string())], p) {
        c.set_content_mode(layer.source_id, mode);
        changed = true;
    }
    let crop = layer.crop;
    let mut edges = [crop.x, crop.y, 1.0 - crop.max_x(), 1.0 - crop.max_y()];
    let labels = [tr("Links", "Left"), tr("Oben", "Top"), tr("Rechts", "Right"), tr("Unten", "Bottom")];
    let mut crop_changed = false;
    for (e, l) in edges.iter_mut().zip(labels) {
        crop_changed |= ui.add(egui::Slider::new(e, 0.0..=0.45).text(l).custom_formatter(|v, _| format!("{} %", (v * 100.0).round() as i32))).changed();
    }
    if crop_changed {
        let w = (1.0 - edges[0] - edges[2]).max(0.05);
        let h = (1.0 - edges[1] - edges[3]).max(0.05);
        c.update_layer(layer.source_id, |l| l.crop = NRect::new(edges[0], edges[1], w, h));
        changed = true;
    }
    ui.horizontal(|ui| {
        if ui.button(tr("Ausschnitt zurücksetzen", "Reset Crop")).clicked() {
            c.update_layer(layer.source_id, |l| l.crop = NRect::UNIT);
            changed = true;
        }
        if ui.button(ph::STACK_SIMPLE).on_hover_text(tr("Nach vorn", "Bring to Front")).clicked() {
            c.bring_to_front(layer.source_id);
            changed = true;
        }
        // The same button brings a hidden picture back, where it was
        let visible = c.layer(layer.source_id).map_or(layer.is_visible, |l| l.is_visible);
        let (glyph, hint) = if visible { (ph::EYE_SLASH, tr("Ausblenden", "Hide")) } else { (ph::EYE, tr("Einblenden", "Show")) };
        if ui.button(glyph).on_hover_text(hint).clicked() {
            c.set_visible(layer.source_id, !visible);
            changed = true;
        }
    });
    changed
}

fn mixer(app: &mut App, ui: &mut egui::Ui, p: &Palette, out: Uuid) {
    let Some(node) = app.project.node(out).cloned() else { return };
    ui.horizontal(|ui| {
        widgets::section_title(ui, tr("Mischpult", "Mixer"), p);
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            // Abhören über Kopfhörer: höchstens eine Ausgabe
            let on = app.engine.monitored() == Some(out);
            let icon = if on { ph::HEADPHONES } else { ph::HEADPHONES };
            let resp = widgets::toggle_chip(ui, Vec2::new(26.0, 20.0), icon, on, p.accent, Color32::WHITE, p)
                .on_hover_text(tr("Über Kopfhörer abhören", "Listen on headphones"));
            if resp.clicked() {
                app.engine.set_monitor(if on { None } else { Some(out) }, &app.project);
            }
        });
    });
    ui.add_space(4.0);
    let mut changed = false;
    egui::ScrollArea::horizontal().id_salt("mixer").auto_shrink([false, false]).show(ui, |ui| {
        ui.horizontal_top(|ui| {
            ui.spacing_mut().item_spacing.x = 4.0;
            let height = ui.available_height().max(150.0);
            for ch in &node.mix.channels {
                let name = app.project.node(ch.source_id).map(|n| n.name.clone()).unwrap_or_default();
                let level = app.engine.meters.level(MeterKey::Channel { output: out, source: ch.source_id });
                let mut c = ch.clone();
                if strip(ui, p, &name, height, level, &mut c.gain_db, Some((&mut c.is_muted, &mut c.is_soloed, &mut c.pan)), false) {
                    app.project.node_mut(out).unwrap().mix.update(ch.source_id, |x| *x = c.clone());
                    changed = true;
                }
            }
            ui.separator();
            let level = app.engine.meters.level(MeterKey::Master(out));
            let mut master = node.mix.master_gain_db;
            if strip(ui, p, "Master", height, level, &mut master, None, true) {
                app.project.node_mut(out).unwrap().mix.master_gain_db = master;
                changed = true;
            }
        });
    });
    if changed {
        app.changed();
    }
}

#[allow(clippy::too_many_arguments)]
fn strip(
    ui: &mut egui::Ui,
    p: &Palette,
    name: &str,
    height: f32,
    level: mc_engine::meters::Level,
    gain: &mut f64,
    controls: Option<(&mut bool, &mut bool, &mut f64)>,
    master: bool,
) -> bool {
    let width = if master { 74.0 } else { 70.0 };
    let (rect, _) = ui.allocate_exact_size(Vec2::new(width, height), Sense::hover());
    ui.painter().rect_filled(rect, 8.0, if master { p.accent.gamma_multiply(0.08) } else { p.primary(0.04) });
    let mut changed = false;
    ui.allocate_new_ui(egui::UiBuilder::new().max_rect(rect.shrink2(Vec2::new(3.0, 4.0))), |ui| {
        ui.vertical_centered(|ui| {
            ui.spacing_mut().item_spacing.y = 6.0;
            name_label(ui, name, master, p);
            let bottom_space = if master { 38.0 + 16.0 } else { 18.0 + 16.0 + 18.0 + 18.0 };
            let fader_h = (ui.available_height() - bottom_space).max(60.0);
            ui.horizontal(|ui| {
                ui.add_space(if master { 10.0 } else { 9.0 });
                let (mr, _) = ui.allocate_exact_size(Vec2::new(if master { 9.0 } else { 7.0 }, fader_h), Sense::hover());
                widgets::meter(ui.painter(), mr.shrink2(Vec2::new(0.0, 8.0)), level, false, p);
                ui.add_space(5.0);
                changed |= widgets::fader(ui, Vec2::new(30.0, fader_h), gain, p).changed();
            });
            ui.label(egui::RichText::new(format_db(*gain)).font(theme::mono(10.0)).color(p.secondary));
            if let Some((mute, solo, pan)) = controls {
                ui.horizontal(|ui| {
                    ui.add_space(8.0);
                    ui.spacing_mut().item_spacing.x = 3.0;
                    if widgets::toggle_chip(ui, Vec2::new(24.0, 18.0), "M", *mute, p.red, Color32::BLACK, p).clicked() {
                        *mute = !*mute;
                        changed = true;
                    }
                    if widgets::toggle_chip(ui, Vec2::new(24.0, 18.0), "S", *solo, p.yellow, Color32::BLACK, p).clicked() {
                        *solo = !*solo;
                        changed = true;
                    }
                });
                let mut v = *pan;
                // Panorama: L … R, die Mitte rastet ein, Doppelklick stellt sie zurück
                let resp = ui
                    .horizontal(|ui| {
                        ui.spacing_mut().item_spacing.x = 2.0;
                        ui.spacing_mut().slider_width = 40.0;
                        ui.label(egui::RichText::new("L").font(theme::regular(9.0)).color(p.tertiary));
                        let r = ui.add_sized(Vec2::new(40.0, 16.0), egui::Slider::new(&mut v, -1.0..=1.0).show_value(false));
                        ui.label(egui::RichText::new("R").font(theme::regular(9.0)).color(p.tertiary));
                        r
                    })
                    .inner;
                let pos = if v.abs() < 0.005 { tr("Mitte", "Center").to_string() } else { format!("{} {:.0} %", if v < 0.0 { tr("links", "left") } else { tr("rechts", "right") }, v.abs() * 100.0) };
                let resp = resp.on_hover_text(format!("{}: {pos} – {}", tr("Panorama", "Pan"), tr("Doppelklick: Mitte", "double-click: center")));
                if resp.changed() {
                    *pan = snap_pan(v);
                    changed = true;
                }
                if resp.double_clicked() {
                    *pan = 0.0;
                    changed = true;
                }
            }
        });
    });
    changed
}

/// Kanalname: höchstens zwei Zeilen, mittig, mit „…“ gekürzt.
fn name_label(ui: &mut egui::Ui, name: &str, master: bool, p: &Palette) {
    let font = if master { theme::bold(10.0) } else { theme::semibold(10.0) };
    let mut job = egui::text::LayoutJob::simple(name.to_string(), font, p.text, 62.0);
    job.wrap.max_rows = 2;
    job.wrap.overflow_character = Some('…');
    job.halign = egui::Align::Center;
    let galley = ui.fonts(|f| f.layout_job(job));
    let (rect, _) = ui.allocate_exact_size(Vec2::new(64.0, 26.0), Sense::hover());
    let pos = Pos2::new(rect.center().x, rect.center().y - galley.size().y / 2.0);
    ui.painter().galley(pos, galley, p.text);
}
