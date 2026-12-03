//! Arbeitsfläche (Mac: `UI/Canvas/*`): Punktraster, Nodes mit Vorschau und Pegel, Ports, Kabel,
//! Ziehen, Verbinden, Umstecken, Zoom, Kontextmenüs, Vorlagen auf der leeren Fläche.

use crate::app::{App, Mode, Selection};
use crate::library::LibraryItem;
use crate::theme::{self, media_color, Palette};
use crate::widgets;
use eframe::egui::{self, epaint::CubicBezierShape, Color32, Pos2, Rect, Sense, Shape, Stroke, Vec2};
use egui_phosphor::regular as ph;
use mc_engine::meters::MeterKey;
use mc_engine::sources::SourceStatus;
use mc_model::canvas::{has_footer, node_height, port_y, rows, NODE_WIDTH};
use mc_model::i18n::tr;
use mc_model::kind::{Media, NodeKind};
use mc_model::{ConnectError, Uuid};

#[derive(Clone, Copy, Debug, PartialEq)]
enum End {
    Source,
    Target,
}

#[derive(Clone, Debug)]
enum Drag {
    Pan,
    Node { id: Uuid, grab: Vec2, moved: bool },
    /// neues Kabel vom Port eines Nodes; `output` = vom Ausgang aus gezogen
    Wire { node: Uuid, media: Media, output: bool },
    /// Kabel umstecken: ein Ende hängt am Zeiger
    Replug { conn: Uuid, end: End, start: Pos2 },
}

pub struct CanvasState {
    pub offset: Vec2,
    pub zoom: f32,
    drag: Option<Drag>,
    press: Option<Pos2>,
    pub fit_requested: bool,
    pub rearrange_requested: bool,
    /// A node that was just made from elsewhere (Send To, Bring into the Picture): the view moves
    /// just far enough to show it whole
    pub reveal: Option<Uuid>,
    renaming: Option<(Uuid, String)>,
    /// The renaming has just begun: its field gets the keyboard, once
    rename_started: bool,
    context: Option<Selection>,
    /// The pointer is over something in a node that takes clicks itself (the power button)
    over_control: bool,
}

impl CanvasState {
    pub fn from_project(p: &mc_model::Project) -> CanvasState {
        CanvasState {
            offset: Vec2::new(p.canvas_offset[0] as f32, p.canvas_offset[1] as f32),
            zoom: p.canvas_zoom as f32,
            drag: None,
            press: None,
            fit_requested: false,
            rearrange_requested: false,
            reveal: None,
            renaming: None,
            rename_started: false,
            context: None,
            over_control: false,
        }
    }
}

struct View {
    origin: Pos2,
    zoom: f32,
}

impl View {
    fn to_screen(&self, w: [f64; 2]) -> Pos2 {
        Pos2::new(self.origin.x + w[0] as f32 * self.zoom, self.origin.y + w[1] as f32 * self.zoom)
    }
    fn to_world(&self, s: Pos2) -> [f64; 2] {
        [((s.x - self.origin.x) / self.zoom) as f64, ((s.y - self.origin.y) / self.zoom) as f64]
    }
}

fn node_rect(v: &View, n: &mc_model::Node) -> Rect {
    Rect::from_min_size(v.to_screen(n.position), Vec2::new(NODE_WIDTH as f32, node_height(n.kind) as f32) * v.zoom)
}

fn port_pos(v: &View, n: &mc_model::Node, media: Media, output: bool) -> Option<Pos2> {
    let y = port_y(n.kind, media)?;
    let x = if output { NODE_WIDTH } else { 0.0 };
    Some(v.to_screen([n.position[0] + x, n.position[1] + y]))
}

fn bezier(a: Pos2, b: Pos2, zoom: f32) -> [Pos2; 4] {
    let dx = (60.0 * zoom).max((b.x - a.x).abs() * 0.5);
    [a, Pos2::new(a.x + dx, a.y), Pos2::new(b.x - dx, b.y), b]
}

fn bezier_point(c: &[Pos2; 4], t: f32) -> Pos2 {
    let u = 1.0 - t;
    let p = c[0].to_vec2() * (u * u * u) + c[1].to_vec2() * (3.0 * u * u * t) + c[2].to_vec2() * (3.0 * u * t * t) + c[3].to_vec2() * (t * t * t);
    p.to_pos2()
}

fn bezier_distance(c: &[Pos2; 4], p: Pos2) -> (f32, f32) {
    let mut best = (f32::MAX, 0.0);
    for i in 0..=48 {
        let t = i as f32 / 48.0;
        let d = bezier_point(c, t).distance(p);
        if d < best.0 {
            best = (d, t);
        }
    }
    best
}

pub fn show(app: &mut App, ui: &mut egui::Ui, p: &Palette, frame: &eframe::Frame) {
    let rect = ui.max_rect();
    let bg = ui.interact(rect, ui.id().with("canvas"), Sense::click_and_drag());
    let painter = ui.painter_at(rect);

    if app.canvas.rearrange_requested {
        app.canvas.rearrange_requested = false;
        app.undo_positions = Some(app.project.nodes.iter().map(|n| (n.id, n.position)).collect());
        for (id, pos) in mc_model::canvas::rearranged(&app.project) {
            if let Some(n) = app.project.node_mut(id) {
                n.position = pos;
            }
        }
        app.canvas.fit_requested = true;
        app.changed();
    }
    if app.canvas.fit_requested {
        app.canvas.fit_requested = false;
        if let Some((off, zoom)) = mc_model::canvas::fit(&app.project, [rect.width() as f64, rect.height() as f64]) {
            app.canvas.offset = Vec2::new(off[0] as f32, off[1] as f32);
            app.canvas.zoom = zoom as f32;
        }
    }

    // Zoom (Strg + Mausrad, Pinch) und Verschieben (Mausrad)
    if bg.hovered() || app.canvas.drag.is_some() {
        let (scroll, zoom_delta, ctrl, pointer) = ui.input(|i| (i.raw_scroll_delta, i.zoom_delta(), i.modifiers.ctrl, i.pointer.hover_pos()));
        let anchor = pointer.unwrap_or(rect.center());
        let mut factor = zoom_delta;
        if ctrl && scroll.y != 0.0 {
            factor *= 1.0 + scroll.y.signum() * 0.05 * (scroll.y.abs() / 50.0).clamp(0.2, 3.0);
        } else if !ctrl && (scroll.x != 0.0 || scroll.y != 0.0) {
            app.canvas.offset += scroll;
        }
        if factor != 1.0 {
            let old = app.canvas.zoom;
            let new = (old * factor).clamp(0.3, 2.0);
            let local = anchor - rect.min - app.canvas.offset;
            app.canvas.offset -= local * (new / old - 1.0);
            app.canvas.zoom = new;
        }
    }
    if let Some(node) = app.canvas.reveal.take().and_then(|id| app.project.node(id)) {
        let shown = node_rect(&View { origin: rect.min + app.canvas.offset, zoom: app.canvas.zoom }, node).expand(24.0);
        let mut shift = Vec2::ZERO;
        // right and bottom first; left and top win where the node is larger than the view
        shift.x += (rect.right() - shown.right()).min(0.0);
        shift.x += (rect.left() - (shown.left() + shift.x)).max(0.0);
        shift.y += (rect.bottom() - shown.bottom()).min(0.0);
        shift.y += (rect.top() - (shown.top() + shift.y)).max(0.0);
        app.canvas.offset += shift;
    }
    let v = View { origin: rect.min + app.canvas.offset, zoom: app.canvas.zoom };

    // Punktraster
    let spacing = 24.0 * v.zoom;
    if spacing >= 6.0 {
        let dot = (1.4 * v.zoom).max(1.0) / 2.0;
        let color = p.primary(0.13);
        let start_x = rect.left() + (v.origin.x - rect.left()).rem_euclid(spacing);
        let start_y = rect.top() + (v.origin.y - rect.top()).rem_euclid(spacing);
        let mut y = start_y;
        while y < rect.bottom() {
            let mut x = start_x;
            while x < rect.right() {
                painter.circle_filled(Pos2::new(x, y), dot, color);
                x += spacing;
            }
            y += spacing;
        }
    }

    let pointer = ui.input(|i| i.pointer.hover_pos());
    let recording = app.engine.is_recording();

    // ---------- Kabel ----------
    let mut hovered_wire: Option<(Uuid, f32)> = None;
    for c in &app.project.connections {
        let (Some(from), Some(to)) = (app.project.node(c.from), app.project.node(c.to)) else { continue };
        let (Some(a), Some(b)) = (port_pos(&v, from, c.media, true), port_pos(&v, to, c.media, false)) else { continue };
        let replugging = matches!(app.canvas.drag, Some(Drag::Replug { conn, .. }) if conn == c.id);
        let curve = bezier(a, b, v.zoom);
        let color = media_color(c.media);
        if replugging {
            painter.add(CubicBezierShape::from_points_stroke(curve, false, Color32::TRANSPARENT, Stroke::new(2.5_f32, color.gamma_multiply(0.2))));
            continue;
        }
        let selected = app.selection == Selection::Wire(c.id);
        if selected {
            painter.add(CubicBezierShape::from_points_stroke(curve, false, Color32::TRANSPARENT, Stroke::new(9.0_f32, color.gamma_multiply(0.35))));
        }
        let flowing = recording && to.kind == NodeKind::FileRecorder && !app.engine.is_paused();
        if flowing {
            painter.add(CubicBezierShape::from_points_stroke(curve, false, Color32::TRANSPARENT, Stroke::new(3.0_f32, color.gamma_multiply(0.3))));
            let phase = (ui.input(|i| i.time) * 40.0) as f32 * v.zoom;
            dashed_bezier(&painter, &curve, Stroke::new(3.0_f32, color), 10.0 * v.zoom, phase);
        } else {
            painter.add(CubicBezierShape::from_points_stroke(curve, false, Color32::TRANSPARENT, Stroke::new(if selected { 3.5 } else { 2.5_f32 }, color)));
        }
        if let Some(ptr) = pointer {
            let (d, t) = bezier_distance(&curve, ptr);
            if d < 7.0 && hovered_wire.is_none_or(|(_, best)| d < best) {
                hovered_wire = Some((c.id, d));
                let _ = t;
            }
        }
    }

    // ---------- Nodes ----------
    let mut order: Vec<usize> = (0..app.project.nodes.len()).collect();
    if let Selection::Node(sel) = app.selection {
        order.sort_by_key(|i| app.project.nodes[*i].id == sel);
    }
    let mut hovered_node: Option<Uuid> = None;
    let mut hovered_port: Option<(Uuid, Media, bool)> = None;
    for &i in &order {
        let n = &app.project.nodes[i];
        let r = node_rect(&v, n);
        if pointer.is_some_and(|ptr| r.contains(ptr)) {
            hovered_node = Some(n.id);
        }
        for m in rows(n.kind) {
            for output in [false, true] {
                let has = if output { n.kind.produces(m) } else { n.kind.accepts(m) };
                if !has {
                    continue;
                }
                if let (Some(pp), Some(ptr)) = (port_pos(&v, n, m, output), pointer) {
                    if pp.distance(ptr) < 14.0 * v.zoom.max(0.7) {
                        hovered_port = Some((n.id, m, output));
                    }
                }
            }
        }
    }
    let rs = frame.wgpu_render_state();
    app.canvas.over_control = false;
    for &i in &order {
        let n = app.project.nodes[i].clone();
        draw_node(app, ui, &painter, &v, &n, p, rs, hovered_port, hovered_node == Some(n.id));
    }

    // ---------- Ziehen ----------
    let (pressed, released, primary_down) = ui.input(|i| (i.pointer.primary_pressed(), i.pointer.primary_released(), i.pointer.primary_down()));
    if pressed && bg.hovered() {
        app.canvas.press = pointer;
        if let Some((node, media, output)) = hovered_port {
            app.canvas.drag = Some(Drag::Wire { node, media, output });
        } else if let Some(id) = hovered_node {
            let n = app.project.node(id).unwrap();
            let grab = pointer.unwrap() - v.to_screen(n.position);
            app.canvas.drag = Some(Drag::Node { id, grab, moved: false });
            app.selection = Selection::Node(id);
        } else if let Some((id, _)) = hovered_wire {
            app.selection = Selection::Wire(id);
            let c = app.project.connection(id).unwrap().clone();
            let (from, to) = (app.project.node(c.from).unwrap(), app.project.node(c.to).unwrap());
            let a = port_pos(&v, from, c.media, true).unwrap();
            let b = port_pos(&v, to, c.media, false).unwrap();
            let ptr = pointer.unwrap();
            let end = if ptr.distance(a) < ptr.distance(b) { End::Source } else { End::Target };
            app.canvas.drag = Some(Drag::Replug { conn: id, end, start: ptr });
        } else {
            app.canvas.drag = Some(Drag::Pan);
            app.selection = Selection::None;
            // (a renaming ends by itself: its field loses the keyboard, and the name is taken)
        }
    }
    if primary_down {
        if let (Some(drag), Some(ptr)) = (app.canvas.drag.clone(), pointer) {
            let travelled = app.canvas.press.map(|s| s.distance(ptr)).unwrap_or(0.0);
            match drag {
                Drag::Pan => {
                    app.canvas.offset += ui.input(|i| i.pointer.delta());
                }
                Drag::Node { id, grab, moved } => {
                    if moved || travelled > 2.0 {
                        let snap = !ui.input(|i| i.modifiers.ctrl);
                        let w = v.to_world(ptr - grab);
                        let pos = if snap { [(w[0] / 8.0).round() * 8.0, (w[1] / 8.0).round() * 8.0] } else { w };
                        if let Some(n) = app.project.node_mut(id) {
                            n.position = pos;
                        }
                        app.canvas.drag = Some(Drag::Node { id, grab, moved: true });
                    }
                }
                Drag::Wire { node, media, output } => {
                    if let Some(n) = app.project.node(node) {
                        if let Some(a) = port_pos(&v, n, media, output) {
                            let (s, e) = if output { (a, ptr) } else { (ptr, a) };
                            let color = media_color(media).gamma_multiply(0.8);
                            dashed_bezier(&painter, &bezier(s, e, v.zoom), Stroke::new(2.5_f32, color), 6.0 * v.zoom, 0.0);
                        }
                    }
                }
                Drag::Replug { conn, end, start } => {
                    if ptr.distance(start) > 6.0 {
                        if let Some(c) = app.project.connection(conn).cloned() {
                            let (from, to) = (app.project.node(c.from).unwrap(), app.project.node(c.to).unwrap());
                            let a = port_pos(&v, from, c.media, true).unwrap();
                            let b = port_pos(&v, to, c.media, false).unwrap();
                            let (s, e) = match end {
                                End::Source => (ptr, b),
                                End::Target => (a, ptr),
                            };
                            dashed_bezier(&painter, &bezier(s, e, v.zoom), Stroke::new(2.5_f32, media_color(c.media).gamma_multiply(0.8)), 6.0 * v.zoom, 0.0);
                        }
                    }
                }
            }
        }
    }
    if released {
        if let Some(drag) = app.canvas.drag.take() {
            let ptr = pointer.unwrap_or_default();
            match drag {
                Drag::Node { moved: true, .. } => app.changed(),
                Drag::Wire { node, media, output } => {
                    if let Some(target) = drop_target(app, &v, ptr, media, !output, node) {
                        let (from, to) = if output { (node, target) } else { (target, node) };
                        match app.project.connect_from_ui(from, to, media) {
                            Ok(_) => app.changed(),
                            Err(e) => toast_error(app, e),
                        }
                    }
                }
                Drag::Replug { conn, end, start } => {
                    if ptr.distance(start) > 6.0 {
                        if let Some(c) = app.project.connection(conn).cloned() {
                            let looking_for_output = end == End::Source;
                            let fixed = if looking_for_output { c.to } else { c.from };
                            match drop_target(app, &v, ptr, c.media, looking_for_output, fixed) {
                                Some(t) => {
                                    let r = if looking_for_output { app.project.reconnect_source(conn, t) } else { app.project.reconnect_target(conn, t) };
                                    match r {
                                        Ok(()) => app.changed(),
                                        Err(e) => toast_error(app, e),
                                    }
                                }
                                None if ptr.distance(start) > 40.0 => {
                                    app.project.disconnect(conn);
                                    app.selection = Selection::None;
                                    app.changed();
                                }
                                None => {}
                            }
                        }
                    }
                }
                _ => {}
            }
        }
    }

    // Doppelklick: Ausgabe → Live-Bereich, sonst umbenennen
    // (the pointer has to be on the canvas itself: a node also lies – unseen – where a panel or a
    // dialog covers the canvas, and a double-click on a fader or a word there is not meant for it)
    let on_canvas = pointer.is_some_and(|ptr| rect.contains(ptr)) && ui.rect_contains_pointer(rect);
    if bg.double_clicked() || (on_canvas && ui.input(|i| i.pointer.button_double_clicked(egui::PointerButton::Primary))) {
        if let Some(id) = hovered_node.filter(|_| hovered_port.is_none() && !app.canvas.over_control) {
            let n = app.project.node(id).unwrap();
            if n.kind.arranges_video() {
                app.live.output = Some(id);
                app.show_live = true;
            } else {
                app.canvas.renaming = Some((id, n.name.clone()));
                app.canvas.rename_started = true;
            }
        }
    }

    // Umbenennen im Node-Kopf
    if let Some((id, mut text)) = app.canvas.renaming.clone() {
        if let Some(n) = app.project.node(id) {
            let r = node_rect(&v, n);
            let edit_rect = Rect::from_min_size(r.min + Vec2::new(42.0, 6.0) * v.zoom, Vec2::new(150.0, 18.0) * v.zoom);
            let escaped = ui.input(|i| i.key_pressed(egui::Key::Escape));
            let resp = ui.put(edit_rect, egui::TextEdit::singleline(&mut text).font(theme::semibold(12.5 * v.zoom)));
            // The keyboard once, when the renaming begins. Asked for with every frame, the field
            // never lost it: a click elsewhere did not end the renaming, Escape did nothing, and
            // no other field could be typed in until Enter.
            if std::mem::take(&mut app.canvas.rename_started) {
                resp.request_focus();
            }
            if escaped {
                app.canvas.renaming = None;
            } else if resp.lost_focus() || ui.input(|i| i.key_pressed(egui::Key::Enter)) {
                let name = text.trim().to_string();
                if !name.is_empty() {
                    app.project.node_mut(id).unwrap().name = name;
                    app.changed();
                }
                app.canvas.renaming = None;
            } else {
                app.canvas.renaming = Some((id, text));
            }
        } else {
            // its node is gone (deleted from its menu meanwhile)
            app.canvas.renaming = None;
        }
    }

    // Entf/Rücktaste löscht die Auswahl
    if app.canvas.renaming.is_none() && !ui.ctx().wants_keyboard_input() && !crate::widgets::modal_is_open(ui.ctx()) && ui.input(|i| i.key_pressed(egui::Key::Delete) || i.key_pressed(egui::Key::Backspace)) {
        delete_selection(app);
    }

    // Ablegen aus der Bibliothek
    if let Some(item) = bg.dnd_release_payload::<LibraryItem>() {
        if let Some(ptr) = pointer {
            let w = v.to_world(ptr);
            let id = item.add(&mut app.project, [w[0] - NODE_WIDTH / 2.0, w[1] - 20.0]);
            app.selection = Selection::Node(id);
            app.changed();
        }
    }

    // Kontextmenü
    if bg.secondary_clicked() {
        app.canvas.context = Some(match (hovered_node, hovered_wire) {
            (Some(id), _) => Selection::Node(id),
            (None, Some((id, _))) => Selection::Wire(id),
            _ => Selection::None,
        });
    }
    bg.context_menu(|ui| context_menu(app, ui));

    // ---------- Überlagerungen ----------
    if app.project.nodes.is_empty() {
        empty_state(app, ui, rect, p);
    }
    zoom_control(app, ui, rect, p);
    results_banner(app, ui, rect, p);
    let _ = Mode::Record;
}

fn toast_error(app: &mut App, e: ConnectError) {
    if let Some(m) = e.message() {
        app.toast(m);
    }
}

/// Nächster passender Port im Umkreis 40, sonst ein Node unter dem Zeiger (Rahmen + 16).
fn drop_target(app: &App, v: &View, ptr: Pos2, media: Media, want_output: bool, exclude: Uuid) -> Option<Uuid> {
    let mut best: Option<(Uuid, f32)> = None;
    for n in &app.project.nodes {
        if n.id == exclude {
            continue;
        }
        let has = if want_output { n.kind.produces(media) } else { n.kind.accepts(media) };
        if !has {
            continue;
        }
        if let Some(pp) = port_pos(v, n, media, want_output) {
            let d = pp.distance(ptr);
            if d < 40.0 && best.is_none_or(|(_, b)| d < b) {
                best = Some((n.id, d));
            }
        }
    }
    if let Some((id, _)) = best {
        return Some(id);
    }
    app.project.nodes.iter().rev().find(|n| {
        let has = if want_output { n.kind.produces(media) } else { n.kind.accepts(media) };
        n.id != exclude && has && node_rect(v, n).expand(16.0).contains(ptr)
    }).map(|n| n.id)
}

pub fn delete_selection(app: &mut App) {
    match app.selection {
        Selection::Node(id) => {
            app.project.remove_node(id);
            app.selection = Selection::None;
            app.changed();
        }
        Selection::Wire(id) => {
            app.project.disconnect(id);
            app.selection = Selection::None;
            app.changed();
        }
        Selection::None => {}
    }
}

fn dashed_bezier(painter: &egui::Painter, c: &[Pos2; 4], stroke: Stroke, dash: f32, phase: f32) {
    let pts: Vec<Pos2> = (0..=64).map(|i| bezier_point(c, i as f32 / 64.0)).collect();
    let mut acc = -phase.rem_euclid(dash * 2.0);
    for w in pts.windows(2) {
        let len = w[0].distance(w[1]);
        let on = (acc.rem_euclid(dash * 2.0)) < dash;
        if on {
            painter.line_segment([w[0], w[1]], stroke);
        }
        acc += len;
    }
}

#[allow(clippy::too_many_arguments)]
fn draw_node(
    app: &mut App,
    ui: &mut egui::Ui,
    painter: &egui::Painter,
    v: &View,
    n: &mc_model::Node,
    p: &Palette,
    rs: Option<&egui_wgpu::RenderState>,
    hovered_port: Option<(Uuid, Media, bool)>,
    // the node on top under the pointer: only that one takes clicks on what is in it
    under_pointer: bool,
) {
    let z = v.zoom;
    let r = node_rect(v, n);
    if !painter.clip_rect().intersects(r.expand(20.0)) {
        return;
    }
    let selected = app.selection == Selection::Node(n.id);
    let radius = 14.0 * z;
    let shadow = egui::epaint::Shadow {
        offset: [0, (3.0 * z) as i8],
        blur: ((if selected { 14.0 } else { 8.0 }) * z) as u8,
        spread: 0,
        color: Color32::from_black_alpha(if selected { 72 } else { 41 }),
    };
    painter.add(shadow.as_shape(r, radius));
    painter.rect(
        r,
        radius,
        p.card,
        if selected { Stroke::new(2.0_f32, p.accent) } else { Stroke::new(1.0_f32, p.primary(0.10)) },
        egui::StrokeKind::Inside,
    );
    // Switched off: an effect lets its input pass, a source captures nothing
    let off = n.is_off();

    // Kopf
    let tile = Rect::from_min_size(r.min + Vec2::new(10.0, 8.0) * z, Vec2::splat(24.0 * z));
    widgets::node_tile(painter, tile, if off { Color32::GRAY } else { theme::tint(n.kind) }, n.kind, 6.0 * z, 12.0 * z);
    let renaming = app.canvas.renaming.as_ref().is_some_and(|(id, _)| *id == n.id);
    if !renaming {
        // (room for the power button, where there is one)
        let max_w = if n.kind.has_power_switch() { 126.0 } else { 140.0 } * z;
        let name = painter.layout(n.name.clone(), theme::semibold(12.5 * z), p.text, max_w);
        let name_rect = Rect::from_min_size(Pos2::new(tile.right() + 8.0 * z, r.top() + 6.0 * z), Vec2::new(max_w, 16.0 * z));
        painter.with_clip_rect(name_rect).galley(name_rect.min, name, p.text);
    }
    let subtitle = subtitle(app, n);
    painter.text(
        Pos2::new(tile.right() + 8.0 * z, r.top() + 23.0 * z),
        egui::Align2::LEFT_TOP,
        subtitle,
        theme::regular(10.5 * z),
        p.secondary,
    );
    status_badge(app, painter, n, Pos2::new(r.right() - 12.0 * z, r.top() + 20.0 * z), z, p);
    // The power button: effects are bypassed, sources stop
    if n.kind.has_power_switch() {
        let center = Pos2::new(r.right() - 34.0 * z, r.top() + 20.0 * z);
        let hit = Rect::from_center_size(center, Vec2::splat(22.0 * z));
        let resp = under_pointer.then(|| ui.interact(hit, ui.id().with(("power", n.id)), Sense::click()));
        if resp.as_ref().is_some_and(|r| r.hovered()) {
            painter.circle_filled(center, 11.0 * z, p.primary(0.10));
            ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
            app.canvas.over_control = true;
        }
        painter.text(center, egui::Align2::CENTER_CENTER, ph::POWER, theme::semibold(13.0 * z), if off { p.tertiary } else { p.accent });
        let hint = if n.kind.can_bypass() {
            tr("Effekt an/aus (Bypass)", "Effect On/Off (Bypass)")
        } else {
            tr("Quelle an/aus – ausgeschaltet braucht sie keine Rechenleistung und gibt das Gerät frei", "Source On/Off – switched off, it uses no computing power and frees the device")
        };
        if resp.is_some_and(|r| r.on_hover_text(hint).clicked()) {
            if let Some(node) = app.project.node_mut(n.id) {
                node.set_off(!off);
            }
            app.changed();
        }
    }

    // Zeilen
    let mut y = r.top() + 40.0 * z;
    for m in rows(n.kind) {
        match m {
            Media::Video => {
                let row = Rect::from_min_size(Pos2::new(r.left(), y), Vec2::new(r.width(), 136.0 * z));
                let preview = row.shrink2(Vec2::new(8.0, 4.0) * z);
                let frame = app.engine.hubs.latest(n.id);
                let accepts_without_input = n.kind.accepts(Media::Video) && app.project.inputs(n.id, Media::Video).is_empty();
                if n.is_switched_off_source() {
                    // Its own placeholder, not a faded picture
                    painter.rect_filled(preview, 8.0 * z, p.primary(0.06));
                    painter.text(preview.center() - Vec2::new(0.0, 9.0 * z), egui::Align2::CENTER_CENTER, ph::POWER, theme::regular(20.0 * z), p.secondary);
                    painter.text(preview.center() + Vec2::new(0.0, 13.0 * z), egui::Align2::CENTER_CENTER, tr("Aus", "Off"), theme::regular(11.0 * z), p.secondary);
                } else if let (Some(f), Some(rs)) = (frame, rs) {
                    let id = app.textures.id(rs, &f.texture);
                    let (fw, fh) = f.size();
                    // Bild einpassen, schwarz hinterlegt
                    painter.rect_filled(preview, 8.0 * z, Color32::BLACK);
                    let aspect = fw as f32 / fh as f32;
                    let fit = if preview.width() / preview.height() > aspect {
                        Rect::from_center_size(preview.center(), Vec2::new(preview.height() * aspect, preview.height()))
                    } else {
                        Rect::from_center_size(preview.center(), Vec2::new(preview.width(), preview.width() / aspect))
                    };
                    let uv = if f.mirrored { Rect::from_min_max(Pos2::new(1.0, 0.0), Pos2::new(0.0, 1.0)) } else { Rect::from_min_max(Pos2::ZERO, Pos2::new(1.0, 1.0)) };
                    let img = egui::Image::new(egui::load::SizedTexture::new(id, fit.size())).uv(uv).corner_radius(8.0 * z).tint(if off { Color32::from_white_alpha(115) } else { Color32::WHITE });
                    img.paint_at(ui, fit);
                } else if accepts_without_input {
                    let c = media_color(Media::Video).gamma_multiply(0.5);
                    dashed_rect(painter, preview, Stroke::new(1.2_f32, c), 5.0 * z);
                    painter.text(preview.center(), egui::Align2::CENTER_CENTER, format!("{}  {}", ph::ARROW_LEFT, tr("Video anschließen", "Connect video")), theme::regular(11.0 * z), p.secondary);
                } else {
                    painter.rect_filled(preview, 8.0 * z, Color32::from_rgb(28, 28, 33));
                    let text = match app.engine.status(n.id) {
                        Some(SourceStatus::Waiting(m)) | Some(SourceStatus::Failed(m)) | Some(SourceStatus::Ended(m)) => format!("{}  {}", ph::WARNING, short(&m)),
                        Some(SourceStatus::Choosing) => format!("{}  {}", ph::CURSOR_CLICK, tr("Im Dialog wählen …", "Choose in the dialog …")),
                        _ => format!("{}", ph::CIRCLE_NOTCH),
                    };
                    painter.text(preview.center(), egui::Align2::CENTER_CENTER, text, theme::regular(11.0 * z), Color32::from_white_alpha(217));
                }
                y += 136.0 * z;
            }
            Media::Audio => {
                let row = Rect::from_min_size(Pos2::new(r.left(), y), Vec2::new(r.width(), 40.0 * z));
                let accepts_without_input = n.kind.accepts(Media::Audio) && app.project.inputs(n.id, Media::Audio).is_empty();
                if accepts_without_input {
                    painter.text(Pos2::new(row.left() + 10.0 * z, row.center().y), egui::Align2::LEFT_CENTER, format!("{}  {}", ph::ARROW_LEFT, tr("Audio anschließen", "Connect audio")), theme::regular(11.0 * z), p.secondary);
                } else {
                    painter.text(Pos2::new(row.left() + 17.0 * z, row.center().y), egui::Align2::CENTER_CENTER, ph::WAVEFORM, theme::regular(12.0 * z), if off { p.tertiary } else { media_color(Media::Audio) });
                    let key = if n.kind.has_program() { MeterKey::Master(n.id) } else { MeterKey::Source(n.id) };
                    let level = app.engine.meters.level(key);
                    let m = Rect::from_min_max(Pos2::new(row.left() + 32.0 * z, row.center().y - 4.0 * z), Pos2::new(row.right() - 12.0 * z, row.center().y + 4.0 * z));
                    widgets::meter(painter, m, level, true, p);
                }
                y += 40.0 * z;
            }
        }
    }
    if has_footer(n.kind) {
        let text = footer(app, n);
        painter.text(Pos2::new(r.left() + 10.0 * z, y + 15.0 * z), egui::Align2::LEFT_CENTER, text, theme::regular(10.5 * z), p.secondary);
        // A compositing that goes nowhere yet: one click connects a recording to it
        if n.kind == NodeKind::Compositing && !app.project.connections.iter().any(|c| c.from == n.id) {
            let galley = painter.layout_no_wrap(tr("Aufnahme hinzufügen", "Add Recording").to_string(), theme::semibold(10.5 * z), p.accent);
            let at = Pos2::new(r.right() - 12.0 * z - galley.size().x, y + 15.0 * z - galley.size().y / 2.0);
            let hit = Rect::from_min_size(at, galley.size()).expand2(Vec2::new(5.0, 3.0) * z);
            let resp = under_pointer.then(|| ui.interact(hit, ui.id().with(("add-recording", n.id)), Sense::click()));
            if resp.as_ref().is_some_and(|r| r.hovered()) {
                painter.rect_filled(hit, 4.0 * z, p.accent.gamma_multiply(0.15));
                ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
                app.canvas.over_control = true;
            }
            painter.galley(at, galley, p.accent);
            if resp.is_some_and(|r| r.on_hover_text(tr("Schließt eine neue Aufnahme an dieses Compositing an", "Connects a new recording to this compositing")).clicked()) {
                app.send_program(n.id, NodeKind::FileRecorder);
            }
        }
    }

    // Ports
    let dragging_wire = match &app.canvas.drag {
        Some(Drag::Wire { media, output, node }) => Some((*media, !*output, *node)),
        _ => None,
    };
    for m in rows(n.kind) {
        for output in [false, true] {
            let has = if output { n.kind.produces(m) } else { n.kind.accepts(m) };
            if !has {
                continue;
            }
            let Some(pp) = port_pos(v, n, m, output) else { continue };
            let connected = app.project.connections.iter().any(|c| c.media == m && if output { c.from == n.id } else { c.to == n.id });
            let color = media_color(m);
            let mut scale = 1.0;
            let mut alpha = 1.0;
            if let Some((dm, want_output, from)) = dragging_wire {
                if dm == m && want_output == output && from != n.id {
                    scale = 1.35;
                    painter.circle_filled(pp, 10.0 * z, color.gamma_multiply(0.35));
                } else if from != n.id {
                    alpha = 0.3;
                }
            } else if hovered_port == Some((n.id, m, output)) {
                scale = 1.35;
            }
            let rad = 7.0 * z * scale;
            painter.circle(pp, rad, if connected { color.gamma_multiply(alpha) } else { p.card }, Stroke::new(2.5 * z, color.gamma_multiply(alpha)));
        }
    }
}

fn short(s: &str) -> String {
    let s = s.lines().next().unwrap_or("");
    if s.chars().count() > 34 {
        format!("{}…", s.chars().take(33).collect::<String>())
    } else {
        s.to_string()
    }
}

fn dashed_rect(painter: &egui::Painter, r: Rect, stroke: Stroke, dash: f32) {
    let r = r.shrink(1.0);
    let pts = [r.left_top(), r.right_top(), r.right_bottom(), r.left_bottom(), r.left_top()];
    for w in pts.windows(2) {
        painter.add(Shape::dashed_line(&[w[0], w[1]], stroke, dash, dash * 0.8));
    }
}

fn subtitle(app: &App, n: &mc_model::Node) -> String {
    if n.is_off() {
        return tr("Aus", "Off").to_string();
    }
    match n.kind {
        NodeKind::Camera => match (&n.settings.camera.device, app.project.voice(n.id).and_then(|v| app.project.node(v))) {
            (None, _) => tr("Keine Kamera gewählt", "No camera selected").into(),
            // Its microphone for Smart Cut, if it has one
            (Some(_), Some(microphone)) => tr("Mikrofon: {}", "Microphone: {}").replace("{}", &microphone.name),
            (Some(_), None) => n.kind.label().to_string(),
        },
        NodeKind::VoiceCleanup => {
            let s = &n.settings.voice_cleanup;
            let level = match s.noise_removal {
                mc_model::settings::NoiseRemoval::Off => tr("Aus", "Off"),
                mc_model::settings::NoiseRemoval::Light => tr("Leicht", "Light"),
                mc_model::settings::NoiseRemoval::Medium => tr("Mittel", "Medium"),
                mc_model::settings::NoiseRemoval::Strong => tr("Stark", "Strong"),
            };
            format!("{} · {level}", tr("Entrauschen", "Noise removal"))
        }
        _ => {
            let _ = app;
            n.kind.label().to_string()
        }
    }
}

fn footer(app: &App, n: &mc_model::Node) -> String {
    match n.kind {
        NodeKind::FileRecorder => n.settings.file_recorder.summary(),
        NodeKind::Stream => {
            let s = &n.settings.stream;
            // (a key entered for another server counts as none: it is not sent to this one)
            let has_key = mc_engine::stream_sink::key_for(n.id, s).is_usable();
            if !has_key {
                return format!("{}  {}", ph::KEY, tr("Stream-Schlüssel eingeben …", "Enter a stream key…"));
            }
            let (_, h) = s.video_size();
            format!("{} · {}p{} · {:.1} Mbit/s", s.service.label(), h, s.frame_rate, s.video_bitrate_kbps as f64 / 1000.0)
        }
        // Where its program goes; while it goes nowhere, its format (next to "Add Recording")
        NodeKind::Compositing => {
            let mut targets: Vec<&str> = app.project.connections.iter().filter(|c| c.from == n.id).filter_map(|c| app.project.node(c.to)).map(|t| t.name.as_str()).collect();
            targets.sort();
            targets.dedup();
            if targets.is_empty() {
                n.settings.compositing.summary()
            } else {
                format!("{}  {}", ph::ARROW_RIGHT, short(&targets.join(", ")))
            }
        }
        NodeKind::VirtualCamera => {
            if app.vcam.available() {
                // with a microphone while a program is listening to the virtual microphone
                let listening = if app.engine.virtual_microphone_live() { format!("  {}", ph::MICROPHONE) } else { String::new() };
                format!("{}  {} „{}“{listening}", ph::BROADCAST, tr("Live als", "Live as"), mc_engine::vcam::DEVICE_NAME)
            } else {
                format!("{}  {}", ph::PAUSE_CIRCLE, tr("Keine virtuelle Kamera möglich", "No virtual camera possible"))
            }
        }
        _ => {
            let _ = app;
            String::new()
        }
    }
}

fn status_badge(app: &App, painter: &egui::Painter, n: &mc_model::Node, right_center: Pos2, z: f32, p: &Palette) {
    if n.kind == NodeKind::Stream {
        use mc_engine::stream_sink::StreamStatus;
        let Some(st) = app.engine.stream_status(n.id) else { return };
        let (text, color) = match st {
            StreamStatus::Live => ("LIVE", p.red),
            StreamStatus::Connecting => ("…", p.orange),
            StreamStatus::Reconnecting(_) => ("↻", p.orange),
            StreamStatus::Failed(_) => ("!", p.red),
        };
        let galley = painter.layout_no_wrap(text.into(), theme::bold(9.0 * z), Color32::WHITE);
        let size = galley.size() + Vec2::new(10.0, 4.0) * z;
        let rect = Rect::from_min_size(Pos2::new(right_center.x - size.x, right_center.y - size.y / 2.0), size);
        painter.rect_filled(rect, size.y / 2.0, color);
        painter.galley(rect.center() - galley.size() / 2.0, galley, Color32::WHITE);
        return;
    }
    // REC only where a file is being written – not on an output whose file could not be started
    if n.kind == NodeKind::FileRecorder && app.engine.is_writing(n.id) {
        let paused = app.engine.is_paused();
        let text = if paused { "PAUSE" } else { "REC" };
        let galley = painter.layout_no_wrap(text.into(), theme::bold(9.0 * z), Color32::WHITE);
        let size = galley.size() + Vec2::new(10.0, 4.0) * z;
        let rect = Rect::from_min_size(Pos2::new(right_center.x - size.x, right_center.y - size.y / 2.0), size);
        painter.rect_filled(rect, size.y / 2.0, if paused { p.orange } else { p.red });
        painter.galley(rect.center() - galley.size() / 2.0, galley, Color32::WHITE);
        return;
    }
    if n.kind == NodeKind::VirtualCamera {
        // Mac: green dot while an app is reading the camera. Here nobody tells who reads, so:
        // green while the camera is being offered.
        let live = app.vcam.available();
        let color = if live { p.green } else { Color32::GRAY.gamma_multiply(0.5) };
        painter.circle_filled(Pos2::new(right_center.x - 4.0 * z, right_center.y), 4.0 * z, color);
        return;
    }
    let color = match app.engine.status(n.id) {
        Some(SourceStatus::Running) => p.green,
        Some(SourceStatus::Starting) => p.yellow,
        Some(SourceStatus::Waiting(_)) => Color32::GRAY.gamma_multiply(0.6),
        Some(SourceStatus::Failed(_)) => p.red,
        Some(SourceStatus::Choosing) => p.yellow,
        Some(SourceStatus::Ended(_)) => p.orange,
        None => return,
    };
    painter.circle_filled(Pos2::new(right_center.x - 4.0 * z, right_center.y), 4.0 * z, color);
}

fn context_menu(app: &mut App, ui: &mut egui::Ui) {
    match app.canvas.context {
        Some(Selection::Node(id)) => {
            let Some(n) = app.project.node(id).cloned() else { return };
            if ui.button(tr("Umbenennen", "Rename")).clicked() {
                app.canvas.renaming = Some((id, n.name.clone()));
                app.canvas.rename_started = true;
                ui.close_menu();
            }
            if n.kind.has_power_switch() && ui.button(if n.is_off() { tr("Einschalten", "Turn On") } else { tr("Ausschalten", "Turn Off") }).clicked() {
                if let Some(node) = app.project.node_mut(id) {
                    node.set_off(!n.is_off());
                }
                app.changed();
                ui.close_menu();
            }
            if n.kind == NodeKind::Camera && ui.button(tr("Hintergrund weichzeichnen oder ersetzen", "Blur or Replace Background")).clicked() {
                app.project.insert_new_effect(NodeKind::BackgroundEffect, id, Media::Video);
                app.changed();
                ui.close_menu();
            }
            if n.kind == NodeKind::Microphone && ui.button(tr("Stimme verbessern", "Clean Up Voice")).clicked() {
                app.project.insert_new_effect(NodeKind::VoiceCleanup, id, Media::Audio);
                app.changed();
                ui.close_menu();
            }
            if n.kind.produces(Media::Video) && !n.kind.is_output() {
                ui.menu_button(tr("Effekt hinzufügen", "Add Effect"), |ui| {
                    for k in [NodeKind::MirrorEffect, NodeKind::FilterEffect, NodeKind::LogoOverlay, NodeKind::TextOverlay] {
                        if ui.button(format!("{}  {}", theme::icon(k), k.default_name())).clicked() {
                            app.project.insert_new_effect(k, id, Media::Video);
                            app.changed();
                            ui.close_menu();
                        }
                    }
                });
            }
            // Wie „Effekt hinzufügen“ für Bilder: zwischen die Quelle und alle ihre Ausgaben (Plug-ins
            // kommen mit dem Musik-Rack dazu)
            if n.kind.produces(Media::Audio) && !n.kind.is_output() {
                ui.menu_button(tr("Audioeffekt hinzufügen", "Add Audio Effect"), |ui| {
                    let k = NodeKind::VoiceCleanup;
                    if ui.button(format!("{}  {}", theme::icon(k), k.default_name())).clicked() {
                        app.project.insert_new_effect(k, id, Media::Audio);
                        app.changed();
                        ui.close_menu();
                    }
                });
            }
            if n.kind == NodeKind::Guest && ui.button(tr("{} ins Bild holen", "Bring {} into the Picture").replace("{}", &n.name)).clicked() {
                app.bring_into_picture(id);
                ui.close_menu();
            }
            if n.kind == NodeKind::Compositing {
                ui.menu_button(tr("Senden an", "Send To"), |ui| {
                    for k in [NodeKind::FileRecorder, NodeKind::Stream, NodeKind::VirtualCamera] {
                        if ui.button(format!("{}  {}", theme::icon(k), k.label())).clicked() {
                            app.send_program(id, k);
                            ui.close_menu();
                        }
                    }
                });
            }
            if n.kind.arranges_video() && ui.button(tr("Im Live-Bereich zeigen", "Show in Live Panel")).clicked() {
                app.live.output = Some(id);
                app.show_live = true;
                ui.close_menu();
            }
            if app.project.connections.iter().any(|c| c.from == id || c.to == id) && ui.button(tr("Alle trennen", "Disconnect All")).clicked() {
                app.project.disconnect_all(id);
                app.changed();
                ui.close_menu();
            }
            ui.separator();
            if ui.button(egui::RichText::new(tr("Löschen", "Delete")).color(Color32::from_rgb(0xFF, 0x3B, 0x30))).clicked() {
                app.selection = Selection::Node(id);
                delete_selection(app);
                ui.close_menu();
            }
        }
        Some(Selection::Wire(id)) => {
            if ui.button(egui::RichText::new(tr("Trennen", "Disconnect")).color(Color32::from_rgb(0xFF, 0x3B, 0x30))).clicked() {
                app.project.disconnect(id);
                app.selection = Selection::None;
                app.changed();
                ui.close_menu();
            }
        }
        _ => {
            let enabled = app.project.nodes.len() >= 2;
            if ui.add_enabled(enabled, egui::Button::new(tr("Nodes neu anordnen", "Rearrange Nodes"))).clicked() {
                app.canvas.rearrange_requested = true;
                ui.close_menu();
            }
        }
    }
}

fn empty_state(app: &mut App, ui: &mut egui::Ui, rect: Rect, p: &Palette) {
    let mut chosen = None;
    let area = Rect::from_center_size(rect.center(), Vec2::new(650.0f32.min(rect.width() - 40.0), 520.0f32.min(rect.height() - 20.0)));
    ui.allocate_new_ui(egui::UiBuilder::new().max_rect(area), |ui| {
        ui.vertical_centered(|ui| {
            ui.add_space(10.0);
            ui.label(egui::RichText::new(ph::GRAPH).font(theme::regular(40.0)).color(p.accent));
            ui.add_space(6.0);
            ui.label(egui::RichText::new(tr("Verbinde Quellen mit Ausgaben", "Connect sources to outputs")).font(theme::semibold(17.0)).color(p.text));
            ui.add_space(4.0);
            ui.label(
                egui::RichText::new(tr(
                    "Zieh Kameras, Mikrofone und Bildschirme aus der Bibliothek auf die Fläche und verbinde sie mit einer Aufnahme – oder fang mit einer Vorlage an.",
                    "Drag cameras, microphones and screens from the library onto the canvas and connect them to a recording – or start with a template.",
                ))
                .font(theme::regular(12.0))
                .color(p.secondary),
            );
            ui.add_space(18.0);
            let icons = [ph::VIDEO_CAMERA, ph::PICTURE_IN_PICTURE, ph::MICROPHONE_STAGE, ph::SQUARE_SPLIT_HORIZONTAL, ph::USERS_THREE];
            // Wenig Platz: kompakte Zeilen statt Karten (wie am Mac)
            if rect.height() < 520.0 {
                for (t, icon) in mc_model::templates::Template::ALL.iter().zip(icons) {
                    let (r, resp) = ui.allocate_exact_size(Vec2::new(380.0f32.min(rect.width() - 40.0), 40.0), Sense::click());
                    let hovered = resp.hovered();
                    ui.painter().rect(r, 10.0, p.card, if hovered { Stroke::new(2.0_f32, p.accent) } else { Stroke::new(1.0_f32, p.primary(0.10)) }, egui::StrokeKind::Inside);
                    ui.painter().text(Pos2::new(r.left() + 22.0, r.center().y), egui::Align2::CENTER_CENTER, icon, theme::regular(18.0), p.accent);
                    let title = widgets::one_line(ui, t.title(), theme::semibold(13.0), p.text, r.width() - 50.0);
                    ui.painter().galley(Pos2::new(r.left() + 42.0, r.center().y - title.size().y / 2.0), title, p.text);
                    if resp.on_hover_text(t.subtitle()).clicked() {
                        chosen = Some(*t);
                    }
                    ui.add_space(4.0);
                }
                return;
            }
            ui.horizontal_wrapped(|ui| {
                ui.spacing_mut().item_spacing = Vec2::splat(14.0);
                for (t, icon) in mc_model::templates::Template::ALL.iter().zip(icons) {
                    let (r, resp) = ui.allocate_exact_size(Vec2::new(190.0, 150.0), Sense::click());
                    let hovered = resp.hovered();
                    let card = if hovered { r.expand(2.0) } else { r };
                    let shadow = egui::epaint::Shadow { offset: [0, 2], blur: if hovered { 12 } else { 6 }, spread: 0, color: Color32::from_black_alpha(if hovered { 46 } else { 20 }) };
                    ui.painter().add(shadow.as_shape(card, 14.0));
                    ui.painter().rect(card, 14.0, p.card, if hovered { Stroke::new(2.0_f32, p.accent) } else { Stroke::new(1.0_f32, p.primary(0.10)) }, egui::StrokeKind::Inside);
                    let inner = card.shrink(16.0);
                    ui.painter().text(inner.left_top(), egui::Align2::LEFT_TOP, icon, theme::regular(22.0), p.accent);
                    let title = ui.painter().layout(t.title().into(), theme::semibold(13.0), p.text, inner.width());
                    let th = title.size().y;
                    ui.painter().galley(inner.left_top() + Vec2::new(0.0, 34.0), title, p.text);
                    let sub = ui.painter().layout(t.subtitle().into(), theme::regular(10.5), p.secondary, inner.width());
                    ui.painter().with_clip_rect(inner).galley(inner.left_top() + Vec2::new(0.0, 40.0 + th), sub, p.secondary);
                    if resp.clicked() {
                        chosen = Some(*t);
                    }
                }
            });
        });
    });
    if let Some(t) = chosen {
        app.build_template(t);
    }
}

fn zoom_control(app: &mut App, ui: &mut egui::Ui, rect: Rect, p: &Palette) {
    let size = Vec2::new(150.0, 28.0);
    let r = Rect::from_min_size(rect.right_bottom() - size - Vec2::splat(12.0), size);
    ui.painter().rect(r, 14.0, p.card, Stroke::new(1.0_f32, p.primary(0.08)), egui::StrokeKind::Inside);
    ui.allocate_new_ui(egui::UiBuilder::new().max_rect(r.shrink2(Vec2::new(8.0, 2.0))), |ui| {
        ui.horizontal_centered(|ui| {
            ui.spacing_mut().item_spacing.x = 2.0;
            let zoom_by = |app: &mut App, f: f32| {
                let old = app.canvas.zoom;
                let new = (old * f).clamp(0.3, 2.0);
                let c = rect.size() / 2.0 - app.canvas.offset;
                app.canvas.offset -= c * (new / old - 1.0);
                app.canvas.zoom = new;
            };
            if ui.add(egui::Button::new(ph::MINUS).frame(false)).clicked() {
                zoom_by(app, 1.0 / 1.2);
            }
            if ui.add(egui::Button::new(egui::RichText::new(format!("{:.0} %", app.canvas.zoom * 100.0)).font(theme::regular(12.0))).frame(false).min_size(Vec2::new(44.0, 0.0))).clicked() {
                let z = app.canvas.zoom;
                zoom_by(app, 1.0 / z);
            }
            if ui.add(egui::Button::new(ph::PLUS).frame(false)).clicked() {
                zoom_by(app, 1.2);
            }
            ui.separator();
            if ui.add(egui::Button::new(ph::CORNERS_OUT).frame(false)).on_hover_text(tr("Alles zeigen", "Fit")).clicked() {
                app.canvas.fit_requested = true;
            }
        });
    });
}

fn results_banner(app: &mut App, ui: &mut egui::Ui, rect: Rect, p: &Palette) {
    let Some(b) = &app.results else { return };
    let n = b.results.len();
    let dur = b.results.iter().map(|r| r.duration).fold(0.0, f64::max);
    let mins = (dur / 60.0).floor();
    let text = format!(
        "{}  {} · {}:{:02}:{:02}",
        ph::CHECK_CIRCLE,
        if n == 1 { tr("1 Aufnahme gespeichert", "Saved 1 recording").to_string() } else { format!("{n} {}", tr("Aufnahmen gespeichert", "recordings saved")) },
        (mins / 60.0) as u64,
        mins as u64 % 60,
        dur as u64 % 60
    );
    let errors: Vec<String> = b.results.iter().filter_map(|r| r.error.clone().map(|e| format!("{}: {e}", r.output_name))).collect();
    let folder = b.folder.clone();
    let size = Vec2::new(520.0f32.min(rect.width() - 24.0), 44.0 + 16.0 * errors.len() as f32);
    let r = Rect::from_min_size(Pos2::new(rect.center().x - size.x / 2.0, rect.top() + 12.0), size);
    let shadow = egui::epaint::Shadow { offset: [0, 2], blur: 10, spread: 0, color: Color32::from_black_alpha(30) };
    ui.painter().add(shadow.as_shape(r, 12.0));
    ui.painter().rect(r, 12.0, p.card, Stroke::new(1.0_f32, p.primary(0.10)), egui::StrokeKind::Inside);
    let mut close = false;
    ui.allocate_new_ui(egui::UiBuilder::new().max_rect(r.shrink2(Vec2::new(14.0, 10.0))), |ui| {
        ui.horizontal(|ui| {
            ui.label(egui::RichText::new(text).color(p.green).font(theme::regular(13.0)));
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                if ui.add(egui::Button::new(ph::X).frame(false)).clicked() {
                    close = true;
                }
                // „Jetzt schneiden“: die Aufnahme auf die Zeitleiste, dann in den Schnitt
                let results = app.results.as_ref().map(|r| r.results.clone()).unwrap_or_default();
                if results.iter().any(|r| r.error.is_none()) {
                    let b = egui::Button::new(egui::RichText::new(format!("{}  {}", ph::SCISSORS, tr("Jetzt schneiden", "Cut Now"))).color(Color32::WHITE)).fill(p.accent);
                    if ui.add(b).on_hover_text(tr("Diese Aufnahme auf die Zeitleiste legen und schneiden", "Put this take on the timeline and start editing")).clicked() {
                        app.import_take(&results);
                        app.mode = crate::app::Mode::Edit;
                    }
                }
                if let Some(f) = &folder {
                    if ui.button(tr("Im Dateimanager zeigen", "Show in File Manager")).clicked() {
                        mc_engine::platform::open(f);
                    }
                }
            });
        });
        for e in &errors {
            ui.label(egui::RichText::new(e).color(p.red).font(theme::regular(11.0)));
        }
    });
    if close {
        app.results = None;
    }
}
