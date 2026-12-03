//! Bibliothek, Betrachter und Inspektor des Schnitts (Mac: `EditorLibrary.swift`,
//! `EditorViewer.swift`, `EditorInspector.swift`).

use super::{short_time, timecode, ClipEffectKind, DragItem, LibraryTab, TitlePreset};
use crate::app::App;
use crate::inspector::{background_fields, combo, filter_fields, labeled, logo_fields, logo_request, section, text_fields};
use crate::theme::{self, Palette};
use crate::widgets;
use eframe::egui::{self, Color32, Pos2, Rect, Sense, Stroke, Vec2};
use egui_phosphor::regular as ph;
use mc_engine::player::EDITOR_FRAME;
use mc_model::composition::LayoutPreset;
use mc_model::edit::*;
use mc_model::i18n::tr;
use mc_model::settings::{Orientation, OutputResolution, Rgb};
use mc_model::{Media, NodeKind, Uuid};
use std::collections::HashSet;

// ---------- Bibliothek ----------

fn tab_button(ui: &mut egui::Ui, icon: &str, on: bool, tip: &str, p: &Palette) -> bool {
    let (rect, resp) = ui.allocate_exact_size(Vec2::new(30.0, 26.0), Sense::click());
    if on {
        ui.painter().rect_filled(rect, 6.0, p.accent);
    } else if resp.hovered() {
        ui.painter().rect_filled(rect, 6.0, p.primary(0.07));
    }
    ui.painter().text(rect.center(), egui::Align2::CENTER_CENTER, icon, theme::regular(16.0), if on { Color32::WHITE } else { p.secondary });
    resp.on_hover_text(tip).clicked()
}

pub fn library(app: &mut App, ui: &mut egui::Ui, p: &Palette) {
    ui.horizontal(|ui| {
        let w = 4.0 * 30.0 + 3.0 * 4.0;
        ui.add_space(((ui.available_width() - w) / 2.0).max(0.0));
        ui.spacing_mut().item_spacing.x = 4.0;
        for (tab, icon, tip) in [
            (LibraryTab::Media, ph::FILM_STRIP, tr("Medien", "Media")),
            (LibraryTab::Titles, ph::TEXT_AA, tr("Titel", "Titles")),
            (LibraryTab::Transitions, ph::SQUARES_FOUR, tr("Übergänge", "Transitions")),
            (LibraryTab::Effects, ph::MAGIC_WAND, tr("Effekte", "Effects")),
        ] {
            if tab_button(ui, icon, app.editor.library_tab == tab, tip, p) {
                app.editor.library_tab = tab;
            }
        }
    });
    ui.add_space(6.0);
    ui.separator();
    match app.editor.library_tab {
        LibraryTab::Media => media_list(app, ui, p),
        LibraryTab::Titles => tiles(app, ui, p, LibraryTab::Titles),
        LibraryTab::Transitions => tiles(app, ui, p, LibraryTab::Transitions),
        LibraryTab::Effects => tiles(app, ui, p, LibraryTab::Effects),
    }
}

fn media_list(app: &mut App, ui: &mut egui::Ui, p: &Palette) {
    ui.horizontal(|ui| {
        widgets::section_title(ui, tr("Medien", "Media"), p);
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            if ui.button(format!("{}  {}", ph::PLUS, tr("Importieren", "Import"))).clicked() {
                app.choose_files_to_import();
            }
        });
    });
    ui.add_space(4.0);
    let items: Vec<MediaItem> = app.project.edit.media.clone();
    let used: HashSet<Uuid> = app.project.edit.clips.iter().filter_map(|c| c.media_id()).collect();
    egui::ScrollArea::vertical().auto_shrink([false, false]).max_height(ui.available_height() - 44.0).show(ui, |ui| {
        if items.is_empty() {
            ui.add_space(20.0);
            ui.label(
                egui::RichText::new(tr(
                    "Deine Aufnahmen erscheinen hier nach „Jetzt schneiden“. Zieh weitere Videos, Töne oder Bilder hierher.",
                    "Your recordings appear here after “Cut Now”. Drop more videos, sounds or pictures here.",
                ))
                .color(p.secondary),
            );
        }
        for item in items {
            let id = egui::Id::new(("media", item.id));
            let resp = ui
                .dnd_drag_source(id, DragItem::Media(item.id), |ui| {
                    ui.horizontal(|ui| {
                        let (r, _) = ui.allocate_exact_size(Vec2::new(78.0, 44.0), Sense::hover());
                        ui.painter().rect_filled(r, 5.0, p.primary(0.08));
                        if let Some(tex) = app.editor.media.poster(item.id) {
                            let size = tex.size_vec2();
                            let scale = (r.width() / size.x).max(r.height() / size.y);
                            let uv = Vec2::new(r.width() / (size.x * scale), r.height() / (size.y * scale));
                            let uv_rect = Rect::from_center_size(Pos2::new(0.5, 0.5), uv);
                            ui.painter().image(tex.id(), r, uv_rect, Color32::WHITE);
                        } else {
                            let icon = if item.kind == MediaKind::Audio { ph::WAVEFORM } else if item.kind == MediaKind::Image { ph::IMAGE } else { ph::FILM_STRIP };
                            ui.painter().text(r.center(), egui::Align2::CENTER_CENTER, icon, theme::regular(18.0), p.secondary);
                        }
                        ui.vertical(|ui| {
                            ui.add_space(4.0);
                            ui.add(egui::Label::new(egui::RichText::new(&item.name).font(theme::regular(13.0))).truncate());
                            let detail = match item.kind {
                                MediaKind::Image => format!("{}×{}", item.width, item.height),
                                MediaKind::Audio => short_time(seconds(item.audio_duration)),
                                MediaKind::Movie => format!("{} · {}×{}", short_time(seconds(item.video_duration)), item.width, item.height),
                            };
                            ui.label(egui::RichText::new(detail).font(theme::regular(11.0)).color(p.secondary));
                        });
                    });
                })
                .response;
            let resp = ui.interact(resp.rect, id.with("click"), Sense::click());
            if resp.double_clicked() {
                app.append_media(item.id);
            }
            resp.context_menu(|ui| {
                if ui.button(tr("Am Ende anfügen", "Append to Timeline")).clicked() {
                    app.append_media(item.id);
                    ui.close_menu();
                }
                if ui.button(tr("Im Dateimanager zeigen", "Show in File Manager")).clicked() {
                    mc_engine::platform::reveal(std::path::Path::new(&item.path));
                    ui.close_menu();
                }
                if ui.add_enabled(!used.contains(&item.id), egui::Button::new(tr("Entfernen", "Remove"))).clicked() {
                    app.remove_media(item.id);
                    ui.close_menu();
                }
            });
        }
    });
    ui.label(egui::RichText::new(tr("Auf die Zeitleiste ziehen oder doppelklicken, um am Ende anzufügen.", "Drag onto the timeline or double-click to append.")).font(theme::regular(10.5)).color(p.secondary));
}

fn tile(ui: &mut egui::Ui, width: f32, item: DragItem, icon: &str, label: &str, color: Color32, p: &Palette) -> egui::Response {
    let id = egui::Id::new(("tile", format!("{item:?}")));
    let r = ui
        .dnd_drag_source(id, item, |ui| {
            let (r, _) = ui.allocate_exact_size(Vec2::new(width, 74.0), Sense::hover());
            ui.painter().rect_filled(r, 8.0, p.primary(0.05));
            let tile = Rect::from_center_size(Pos2::new(r.center().x, r.top() + 26.0), Vec2::new(34.0, 34.0));
            widgets::icon_tile(ui.painter(), tile, color, icon, 8.0, 16.0);
            ui.painter().text(Pos2::new(r.center().x, r.bottom() - 12.0), egui::Align2::CENTER_CENTER, label, theme::regular(11.0), p.text);
        })
        .response;
    ui.interact(r.rect, id.with("click"), Sense::click())
}

fn tiles(app: &mut App, ui: &mut egui::Ui, p: &Palette, tab: LibraryTab) {
    let hint = match tab {
        LibraryTab::Titles => tr("Auf eine Videospur ziehen oder doppelklicken: kommt an den Abspielkopf.", "Drag onto a video track, or double-click to add at the playhead."),
        LibraryTab::Transitions => tr("Auf einen Schnitt ziehen oder doppelklicken: geht an den gewählten Clip oder den Schnitt am Abspielkopf.", "Drag onto a cut, or double-click for the selected clip or the cut at the playhead."),
        _ => tr("Auf einen Clip ziehen oder doppelklicken für die gewählten Clips.", "Drag onto a clip, or double-click for the selected clips."),
    };
    ui.add_space(6.0);
    egui::ScrollArea::vertical().auto_shrink([false, false]).max_height(ui.available_height() - 44.0).show(ui, |ui| {
        // Zwei Spalten, so breit wie der Platz (nie breiter als die Seitenleiste)
        let width = ((ui.available_width() - 8.0) / 2.0).floor().max(60.0);
        let mut cells: Vec<(DragItem, &str, String, Color32)> = Vec::new();
        match tab {
            LibraryTab::Titles => {
                for t in TitlePreset::ALL {
                    let (icon, color) = if t == TitlePreset::Logo { (ph::IMAGE_SQUARE, theme::tint(NodeKind::LogoOverlay)) } else { (ph::TEXT_T, theme::tint(NodeKind::TextOverlay)) };
                    cells.push((DragItem::Title(t), icon, t.label().to_string(), color));
                }
            }
            LibraryTab::Transitions => {
                for k in TransitionKind::ALL {
                    cells.push((DragItem::Transition(k), ph::SQUARES_FOUR, k.label().to_string(), Color32::from_rgb(0x6B, 0x66, 0xF2)));
                }
            }
            _ => {
                for k in ClipEffectKind::ALL {
                    cells.push((DragItem::Effect(k), theme::icon(k.node_kind()), k.label().to_string(), theme::tint(k.node_kind())));
                }
            }
        }
        for row in cells.chunks(2) {
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing = Vec2::new(8.0, 8.0);
                for (item, icon, label, color) in row {
                    if tile(ui, width, *item, icon, label, *color, p).double_clicked() {
                        match *item {
                            DragItem::Title(t) => app.add_title(t, None, None),
                            DragItem::Transition(k) => app.add_transition(k, None),
                            DragItem::Effect(k) => app.apply_effect(k, None),
                            DragItem::Media(_) => {}
                        }
                    }
                }
            });
            ui.add_space(8.0);
        }
    });
    ui.label(egui::RichText::new(hint).font(theme::regular(10.5)).color(p.secondary));
}

// ---------- Betrachter ----------

fn round_button(ui: &mut egui::Ui, icon: &str, big: bool, tip: &str, p: &Palette) -> bool {
    let size = if big { Vec2::new(44.0, 30.0) } else { Vec2::new(30.0, 30.0) };
    let (rect, resp) = ui.allocate_exact_size(size, Sense::click());
    if big || resp.hovered() {
        ui.painter().rect_filled(rect, 7.0, p.primary(if big { 0.08 } else { 0.05 }));
    }
    ui.painter().text(rect.center(), egui::Align2::CENTER_CENTER, icon, if big { theme::filled(17.0) } else { theme::regular(15.0) }, p.text);
    resp.on_hover_text(tip).clicked()
}

pub fn viewer(app: &mut App, ui: &mut egui::Ui, p: &Palette, frame: &eframe::Frame) {
    let full = ui.max_rect().shrink(16.0);
    let controls_h = 40.0;
    let pic_area = Rect::from_min_max(full.min, Pos2::new(full.right(), full.bottom() - controls_h));
    let (w, h) = app.project.edit.settings.size();
    let aspect = w as f32 / h as f32;
    let fit = if pic_area.width() / pic_area.height() > aspect {
        Rect::from_center_size(pic_area.center(), Vec2::new(pic_area.height() * aspect, pic_area.height()))
    } else {
        Rect::from_center_size(pic_area.center(), Vec2::new(pic_area.width(), pic_area.width() / aspect))
    };
    ui.painter().rect_filled(fit, 6.0, Color32::BLACK);
    if app.project.edit.is_empty() {
        ui.painter().text(
            fit.center(),
            egui::Align2::CENTER_CENTER,
            tr("Nimm etwas auf und wähle „Jetzt schneiden“ – oder zieh Videos, Töne und Bilder auf die Zeitleiste.", "Record something and choose “Cut Now” – or drag videos, sounds and pictures onto the timeline."),
            theme::regular(13.0),
            Color32::from_white_alpha(160),
        );
    } else if let (Some(f), Some(rs)) = (app.engine.hubs.latest(EDITOR_FRAME), frame.wgpu_render_state()) {
        let tex = app.textures.id(rs, &f.texture);
        egui::Image::new(egui::load::SizedTexture::new(tex, fit.size())).corner_radius(6.0).paint_at(ui, fit);
    }
    // Gewählte Szene: ihre Ebenen im Bild anordnen (wie der Monitor im Live-Bereich)
    if let Some(scene_id) = app.editor.selected_scene {
        arrange_scene(app, ui, p, fit, scene_id);
    } else if !app.project.edit.is_empty() && app.project.edit.scene_index(app.editor.playhead()).is_some() {
        // Ein Klick wählt die hier gezeigte Szene und das Bild unter dem Zeiger
        let resp = ui.interact(fit, ui.id().with("viewer-pick"), Sense::click());
        if let Some(pt) = resp.clicked().then(|| resp.interact_pointer_pos()).flatten() {
            let tl = app.project.edit.clone();
            app.editor.pick_in_viewer(&tl, ((pt.x - fit.left()) / fit.width()) as f64, ((pt.y - fit.top()) / fit.height()) as f64);
        }
    }
    // Neue Aufnahme, die noch nicht auf der Zeitleiste ist
    if let Some(results) = app.results.as_ref().map(|r| r.results.clone()) {
        let saved = results.iter().any(|r| r.error.is_none());
        if saved && !app.engine.is_recording() && !app.is_imported(&results) {
            let banner = Rect::from_center_size(Pos2::new(fit.center().x, fit.top() + 26.0), Vec2::new(330.0, 34.0));
            ui.allocate_new_ui(egui::UiBuilder::new().max_rect(banner), |ui| {
                egui::Frame::new().fill(p.card).corner_radius(17.0).inner_margin(egui::Margin::symmetric(12, 4)).stroke(Stroke::new(1.0_f32, p.primary(0.1))).show(ui, |ui| {
                    ui.horizontal_centered(|ui| {
                        ui.label(egui::RichText::new(ph::CHECK_CIRCLE).color(p.green));
                        ui.label(egui::RichText::new(tr("Neue Aufnahme gespeichert", "New recording saved")).font(theme::semibold(12.0)));
                        if ui.button(tr("Zur Zeitleiste", "Add to Timeline")).clicked() {
                            app.import_take(&results);
                        }
                    });
                });
            });
        }
    }
    // Transport
    let fps = app.project.edit.settings.frame_rate;
    let bar = Rect::from_min_max(Pos2::new(full.left(), full.bottom() - controls_h + 6.0), full.max);
    let playing = app.editor.player.as_ref().is_some_and(|p| p.is_playing());
    ui.allocate_new_ui(egui::UiBuilder::new().max_rect(bar), |ui| {
        ui.horizontal_centered(|ui| {
            ui.label(egui::RichText::new(timecode(app.editor.playhead(), fps)).font(theme::mono(15.0)));
            let buttons_w = 4.0 * 30.0 + 44.0 + 4.0 * 8.0;
            ui.add_space(((ui.available_width() - buttons_w) / 2.0 - 110.0).max(8.0));
            ui.spacing_mut().item_spacing.x = 8.0;
            if round_button(ui, ph::SKIP_BACK, false, tr("Zum Anfang (Pos1)", "To Start (Home)"), p) {
                app.seek(0);
            }
            if round_button(ui, ph::CARET_LEFT, false, tr("Ein Bild zurück (←)", "Previous Frame (←)"), p) {
                app.step(-1);
            }
            if round_button(ui, if playing { ph::PAUSE } else { ph::PLAY }, true, tr("Abspielen/Anhalten (Leertaste)", "Play/Pause (Space)"), p) {
                if let Some(pl) = &app.editor.player {
                    pl.toggle();
                }
            }
            if round_button(ui, ph::CARET_RIGHT, false, tr("Ein Bild vor (→)", "Next Frame (→)"), p) {
                app.step(1);
            }
            if round_button(ui, ph::SKIP_FORWARD, false, tr("Zum Ende (Ende)", "To End (End)"), p) {
                app.seek(app.project.edit.duration());
            }
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                ui.label(egui::RichText::new(timecode(app.project.edit.duration(), fps)).font(theme::mono(13.0)).color(p.secondary));
            });
        });
    });
    // Beim Abspielen der Zeitleiste folgen
    if playing {
        let ph = app.editor.playhead();
        let x = app.editor.x_of(ph);
        if x > app.editor.lane_width - 20.0 {
            app.editor.scroll_x += app.editor.lane_width * 0.8;
        }
        ui.ctx().request_repaint();
    }
}

// ---------- Inspektor ----------

fn time_row(ui: &mut egui::Ui, label: &str, t: EditTime, fps: u32) {
    ui.horizontal(|ui| {
        ui.label(label);
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            ui.label(egui::RichText::new(timecode(t, fps)).font(theme::mono(12.0)));
        });
    });
}

fn seconds_slider(ui: &mut egui::Ui, label: &str, value: &mut EditTime, max: EditTime) -> bool {
    let mut s = seconds(*value);
    let changed = labeled(ui, label, |ui| ui.add(egui::Slider::new(&mut s, 0.0..=seconds(max).max(0.1)).suffix(" s").max_decimals(1)).changed());
    if changed {
        *value = ticks(s);
    }
    changed
}

pub fn inspector(app: &mut App, ui: &mut egui::Ui, p: &Palette) {
    egui::ScrollArea::vertical().auto_shrink([false, false]).show(ui, |ui| {
        let tl = app.project.edit.clone();
        if let Some(id) = app.editor.selected_transition {
            transition_inspector(app, ui, p, &tl, id);
        } else if let Some(id) = app.editor.selected_scene {
            scene_inspector(app, ui, p, &tl, id);
        } else if let Some((track, t)) = app.editor.selected_gap {
            section(ui, tr("Lücke", "Gap"), p, |ui| {
                if let Some((a, b)) = tl.gap(track, t) {
                    time_row(ui, tr("Länge", "Length"), b - a, tl.settings.frame_rate);
                }
                if ui.button(tr("Lücke schließen", "Close Gap")).clicked() {
                    app.delete_selection(false);
                }
            });
        } else if let Some(id) = primary_clip(app, &tl) {
            clip_inspector(app, ui, p, &tl, id);
        } else {
            edit_settings(app, ui, p, &tl);
        }
    });
}

/// Der Clip, den der Inspektor zeigt: bei Bild und Ton das Bild.
fn primary_clip(app: &App, tl: &EditTimeline) -> Option<Uuid> {
    let mut sel: Vec<&EditClip> = tl.clips.iter().filter(|c| app.editor.selected_clips.contains(&c.id)).collect();
    sel.sort_by_key(|c| (c.content.track_kind() != TrackKind::Video, c.start));
    sel.first().map(|c| c.id)
}

fn clip_inspector(app: &mut App, ui: &mut egui::Ui, p: &Palette, tl: &EditTimeline, id: Uuid) {
    let Some(clip) = tl.clip(id).cloned() else { return };
    let fps = tl.settings.frame_rate;
    let mut c = clip.clone();
    let title = match &c.content {
        ClipContent::Title(_) => tr("Text", "Text"),
        ClipContent::Logo(_) => "Logo",
        ClipContent::Audio { .. } => tr("Ton", "Audio"),
        ClipContent::Image { .. } => tr("Bild", "Picture"),
        ClipContent::Video { .. } => "Video",
    };
    let mut changed = false;
    let mut open_normalize = false;
    let mut key = String::new();
    // "Choose …" of a logo clip was pressed
    let mut choose_logo = false;
    section(ui, title, p, |ui| {
        if let Some(m) = c.media_id().and_then(|m| tl.media(m)) {
            ui.horizontal(|ui| {
                ui.label(tr("Datei", "File"));
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    ui.label(egui::RichText::new(&m.name).color(p.secondary));
                });
            });
        }
        time_row(ui, tr("Anfang", "Start"), c.start, fps);
        time_row(ui, tr("Länge", "Length"), c.duration, fps);
        if labeled(ui, tr("Clip an", "Clip On"), |ui| ui.checkbox(&mut c.is_enabled, "").changed()) {
            changed = true;
        }
    });
    if matches!(c.content, ClipContent::Audio { .. }) {
        section(ui, tr("Ton", "Sound"), p, |ui| {
            let mut db = c.gain_db;
            // Up to +24 dB: louder for quiet recordings, as after normalizing
            let slider = egui::Slider::new(&mut db, mc_model::mix::MIN_GAIN_DB..=MAX_CLIP_GAIN_DB)
                .max_decimals(1)
                .custom_formatter(|v, _| if v <= mc_model::mix::MIN_GAIN_DB { "−∞ dB".into() } else { mc_model::normalize::gain_text(v, 1) })
                .custom_parser(|text| text.replace('−', "-").replace("dB", "").replace(',', ".").trim().parse::<f64>().ok());
            if labeled(ui, tr("Lautstärke", "Volume"), |ui| ui.add(slider).changed()) {
                c.gain_db = db;
                changed = true;
                key = format!("gain:{id}");
            }
            if ui.button(tr("Normalisieren …", "Normalize …")).on_hover_text(tr("Diese Clips auf eine Lautheit oder einen Spitzenpegel bringen", "Bring these clips to one loudness or peak level")).clicked() {
                open_normalize = true;
            }
        });
    }
    section(ui, tr("Blenden", "Fades"), p, |ui| {
        let max = c.duration;
        if seconds_slider(ui, tr("Einblenden", "Fade In"), &mut c.fade_in, max) {
            changed = true;
            key = format!("fadein:{id}");
        }
        if seconds_slider(ui, tr("Ausblenden", "Fade Out"), &mut c.fade_out, max) {
            changed = true;
            key = format!("fadeout:{id}");
        }
    });
    match &mut c.content {
        ClipContent::Title(t) => {
            section(ui, tr("Text", "Text"), p, |ui| {
                if text_fields(ui, t, p) {
                    changed = true;
                    key = format!("text:{id}");
                }
            });
        }
        ClipContent::Logo(l) => {
            section(ui, "Logo", p, |ui| {
                if logo_fields(ui, l, p, &mut choose_logo) {
                    changed = true;
                    key = format!("logo:{id}");
                }
            });
        }
        ClipContent::Video { .. } | ClipContent::Image { .. } => {
            section(ui, tr("Effekte", "Effects"), p, |ui| {
                if labeled(ui, tr("Spiegeln", "Mirror"), |ui| ui.checkbox(&mut c.effects.mirror, "").changed()) {
                    changed = true;
                }
                let mut filter_on = c.effects.filter.is_some();
                if labeled(ui, "Filter", |ui| ui.checkbox(&mut filter_on, "").changed()) {
                    c.effects.filter = filter_on.then(Default::default);
                    changed = true;
                }
                if let Some(f) = c.effects.filter.as_mut() {
                    if filter_fields(ui, f) {
                        changed = true;
                        key = format!("filter:{id}");
                    }
                }
                let mut bg_on = c.effects.background.is_some();
                if labeled(ui, tr("Hintergrund", "Background"), |ui| ui.checkbox(&mut bg_on, "").changed()) {
                    c.effects.background = bg_on.then(Default::default);
                    changed = true;
                }
                if let Some(b) = c.effects.background.as_mut() {
                    if background_fields(ui, b, p) {
                        changed = true;
                    }
                }
            });
        }
        ClipContent::Audio { .. } => {}
    }
    if open_normalize {
        app.open_normalize();
    }
    if changed && c != clip {
        let linked: HashSet<Uuid> = [id].into_iter().collect();
        let enabled_changed = c.is_enabled != clip.is_enabled;
        let new = c.clone();
        let ids = if enabled_changed { tl.with_linked(&linked) } else { linked };
        app.perform(tr("Clip ändern", "Change Clip"), if key.is_empty() { None } else { Some(&key) }, |tl| {
            tl.update_clips(&ids, |x| {
                if x.id == new.id {
                    let (s, d, src, link, tr_) = (x.start, x.duration, x.source_start, x.link_id, x.transition);
                    *x = new.clone();
                    x.start = s;
                    x.duration = d;
                    x.source_start = src;
                    x.link_id = link;
                    x.transition = tr_;
                } else if enabled_changed {
                    x.is_enabled = new.is_enabled;
                }
            })
        });
    }
    if choose_logo {
        app.ask(crate::dialogs::Purpose::ClipLogo(id), logo_request());
    }
}

fn transition_inspector(app: &mut App, ui: &mut egui::Ui, p: &Palette, tl: &EditTimeline, id: Uuid) {
    let Some(clip) = tl.clip(id) else { return };
    let Some(t) = clip.transition else { return };
    let mut n = t;
    let mut changed = false;
    section(ui, tr("Übergang", "Transition"), p, |ui| {
        let kinds: Vec<(TransitionKind, &str)> = TransitionKind::ALL.iter().map(|k| (*k, k.label())).collect();
        changed |= labeled(ui, tr("Art", "Kind"), |ui| combo(ui, "tkind", &mut n.kind, &kinds));
        if n.kind.has_direction() {
            let dirs: Vec<(TransitionDirection, &str)> = TransitionDirection::ALL.iter().map(|d| (*d, d.label())).collect();
            changed |= labeled(ui, tr("Richtung", "Direction"), |ui| combo(ui, "tdir", &mut n.direction, &dirs));
        }
        let mut s = seconds(n.duration);
        if labeled(ui, tr("Dauer", "Duration"), |ui| ui.add(egui::Slider::new(&mut s, 0.1..=3.0).suffix(" s").max_decimals(2)).changed()) {
            n.duration = ticks(s);
            changed = true;
        }
        let (before, after) = tl.transition_handles(clip);
        if n.kind.needs_overlap() && (before < n.duration / 2 || after < n.duration / 2) {
            ui.label(egui::RichText::new(tr("Hinter dem Schnitt fehlt Material: das erste bzw. letzte Bild bleibt so lange stehen.", "There is no more material beyond the cut: the first or last picture holds for that part.")).font(theme::regular(10.5)).color(p.secondary));
        }
        if ui.button(tr("Übergang entfernen", "Remove Transition")).clicked() {
            app.delete_selection(false);
        }
    });
    if changed {
        let start = clip.start;
        let key = format!("transition:{id}");
        app.perform(tr("Übergang ändern", "Change Transition"), Some(&key), |tl| {
            let ids: HashSet<Uuid> = tl.with_linked(&[id].into_iter().collect()).into_iter().filter(|x| tl.clip(*x).is_some_and(|c| c.start == start && c.transition.is_some())).collect();
            tl.update_clips(&ids, |c| {
                let mut m = n;
                if c.content.track_kind() == TrackKind::Audio {
                    m.kind = TransitionKind::Dissolve;
                }
                c.transition = Some(m);
            });
        });
    }
}

fn scene_inspector(app: &mut App, ui: &mut egui::Ui, p: &Palette, tl: &EditTimeline, id: Uuid) {
    let Some(cue) = tl.scene(id).cloned() else { return };
    let mut layout = cue.layout.clone();
    let mut changed = false;
    let aspect = tl.settings.aspect();
    section(ui, tr("Szene", "Scene"), p, |ui| {
        time_row(ui, tr("Ab", "From"), cue.time, tl.settings.frame_rate);
        ui.horizontal_wrapped(|ui| {
            for preset in LayoutPreset::ALL {
                let on = layout.preset == Some(preset);
                let icon = crate::live::preset_icon(preset, aspect < 1.0);
                let text = egui::RichText::new(icon).font(theme::filled(15.0)).color(if on { p.accent } else { p.text });
                if ui.add(egui::Button::new(text).min_size(Vec2::new(40.0, 28.0))).on_hover_text(preset.label(aspect)).clicked() {
                    app.apply_to_scene(id, preset, None);
                }
            }
        });
        // Hauptquelle
        let tracks: Vec<(Uuid, String)> = tl.layout_track_ids().into_iter().filter_map(|t| tl.track(t).map(|x| (t, tl.display_name(x)))).collect();
        let mut primary = layout.primary_source_id.unwrap_or(Uuid::nil());
        let items: Vec<(Uuid, &str)> = tracks.iter().map(|(i, n)| (*i, n.as_str())).collect();
        if labeled(ui, tr("Hauptquelle", "Main Source"), |ui| combo(ui, "sprimary", &mut primary, &items)) {
            if let Some(preset) = layout.preset {
                app.apply_to_scene(id, preset, Some(primary));
            } else {
                app.apply_to_scene(id, LayoutPreset::Single, Some(primary));
            }
        }
    });
    section(ui, tr("Stil", "Style"), p, |ui| {
        let mut gap = layout.style.gap;
        if labeled(ui, tr("Abstand", "Spacing"), |ui| ui.add(egui::Slider::new(&mut gap, 0.0..=0.05).show_value(false)).changed()) {
            layout.style.gap = gap;
            layout.restyle(false);
            changed = true;
        }
        let mut corners = layout.style.corner_radius;
        if labeled(ui, tr("Ecken", "Corners"), |ui| ui.add(egui::Slider::new(&mut corners, 0.0..=0.08).show_value(false)).changed()) {
            layout.style.corner_radius = corners;
            layout.restyle(false);
            changed = true;
        }
        let mut rgb = [layout.background.red as f32, layout.background.green as f32, layout.background.blue as f32];
        if labeled(ui, tr("Hintergrund", "Background"), |ui| ui.color_edit_button_rgb(&mut rgb).changed()) {
            layout.background = Rgb::new(rgb[0] as f64, rgb[1] as f64, rgb[2] as f64);
            changed = true;
        }
        let mut d = layout.transition_duration;
        if labeled(ui, tr("Wechsel", "Change"), |ui| ui.add(egui::Slider::new(&mut d, 0.0..=2.0).suffix(" s").max_decimals(2)).changed()) {
            layout.transition_duration = d;
            changed = true;
        }
        if ui.button(tr("Szene löschen", "Delete Scene")).clicked() {
            app.delete_selection(false);
        }
    });
    // Das im Bild angeklickte Bild: Ausschnitt und Skalierung
    if let Some(layer) = app.editor.scene_layer.and_then(|l| cue.layout.layer(l).cloned()) {
        let name = tl.track(layer.source_id).map(|t| tl.display_name(t)).unwrap_or_default();
        let mut model = cue.layout.clone();
        let mut layer_changed = false;
        section(ui, &name, p, |ui| layer_changed = crate::live::layer_controls(ui, p, &mut model, &layer));
        if layer_changed {
            let key = format!("scene-layer:{id}:{}", layer.source_id);
            app.perform(tr("Szene anordnen", "Arrange Scene"), Some(&key), |tl| tl.update_scene(id, |s| s.layout = model));
            return;
        }
    } else if !tl.layout_track_ids().is_empty() {
        section(ui, tr("Ausschnitt", "Crop"), p, |ui| {
            ui.label(egui::RichText::new(tr("Klick ein Bild im Betrachter an, um es zuzuschneiden oder zwischen Füllen und Einpassen zu wechseln.", "Click a picture in the viewer to crop it or to switch between Fill and Fit.")).font(theme::regular(11.5)).color(p.secondary));
        });
    }
    if changed {
        let key = format!("scene:{id}");
        app.perform(tr("Szene anordnen", "Arrange Scene"), Some(&key), |tl| tl.update_scene(id, |s| s.layout = layout));
    }
}

fn edit_settings(app: &mut App, ui: &mut egui::Ui, p: &Palette, tl: &EditTimeline) {
    let mut s = tl.settings.clone();
    let mut changed = false;
    let mut colour_only = false;
    section(ui, tr("Schnitt", "Edit"), p, |ui| {
        time_row(ui, tr("Länge", "Length"), tl.duration(), s.frame_rate);
        ui.horizontal(|ui| {
            ui.label(tr("Clips", "Clips"));
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                ui.label(tl.clips.len().to_string());
            });
        });
    });
    section(ui, tr("Format", "Format"), p, |ui| {
        changed |= labeled(ui, tr("Ausrichtung", "Orientation"), |ui| combo(ui, "eorient", &mut s.orientation, &[(Orientation::Landscape, tr("Querformat", "Landscape")), (Orientation::Portrait, tr("Hochformat", "Portrait"))]));
        let res: Vec<(OutputResolution, &str)> = [OutputResolution::Hd720, OutputResolution::Hd1080, OutputResolution::Qhd1440, OutputResolution::Uhd4k].iter().map(|r| (*r, r.label())).collect();
        changed |= labeled(ui, tr("Auflösung", "Resolution"), |ui| combo(ui, "eres", &mut s.resolution, &res));
        let rates: Vec<(u32, String)> = FRAME_RATES.iter().map(|r| (*r, format!("{r} fps"))).collect();
        let rates_ref: Vec<(u32, &str)> = rates.iter().map(|(r, l)| (*r, l.as_str())).collect();
        changed |= labeled(ui, tr("Bildrate", "Frame Rate"), |ui| combo(ui, "erate", &mut s.frame_rate, &rates_ref));
        let mut rgb = [s.background.red as f32, s.background.green as f32, s.background.blue as f32];
        if labeled(ui, tr("Hintergrund", "Background"), |ui| ui.color_edit_button_rgb(&mut rgb).changed()) {
            s.background = Rgb::new(rgb[0] as f64, rgb[1] as f64, rgb[2] as f64);
            changed = true;
            colour_only = true;
        }
    });
    section(ui, tr("Untertitel", "Captions"), p, |ui| {
        let running = app.editor.captions.as_ref().map(|(pr, _)| pr.get());
        let langs: Vec<(&str, &str)> = mc_engine::transcription::LANGUAGES.iter().map(|(c, de, en)| (*c, tr(de, en))).collect();
        let mut lang = app.editor.caption_language.clone();
        let current = langs.iter().find(|(c, _)| *c == lang).map(|(_, n)| *n).unwrap_or("–");
        ui.horizontal(|ui| {
            ui.label(tr("Sprache", "Language"));
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                ui.add_enabled_ui(running.is_none(), |ui| {
                    egui::ComboBox::from_id_salt("caplang").selected_text(current).width(150.0).show_ui(ui, |ui| {
                        for (c, n) in &langs {
                            ui.selectable_value(&mut lang, c.to_string(), *n);
                        }
                    });
                });
            });
        });
        app.editor.caption_language = lang;
        match running {
            Some((phase, f)) => {
                let label = match phase {
                    mc_engine::transcription::Phase::Downloading => tr("Sprachmodell wird geladen …", "Downloading the speech model …"),
                    mc_engine::transcription::Phase::Preparing => tr("Ton wird vorbereitet …", "Preparing the sound …"),
                    mc_engine::transcription::Phase::Listening => tr("Hört zu …", "Listening …"),
                };
                ui.label(egui::RichText::new(label).font(theme::regular(11.5)));
                ui.add(egui::ProgressBar::new(f as f32).show_percentage());
                if ui.button(tr("Abbrechen", "Cancel")).clicked() {
                    app.cancel_captions();
                }
                ui.ctx().request_repaint();
            }
            None => {
                let label = if tl.captions_track().is_some() { tr("Untertitel neu erstellen", "Create Captions Again") } else { tr("Untertitel erstellen", "Create Captions") };
                if ui.add_enabled(!tl.is_empty(), egui::Button::new(format!("{}  {label}", ph::SUBTITLES))).clicked() {
                    app.create_captions();
                }
                let note = if mc_engine::transcription::model_ready() {
                    tr("Erkennt die Sprache auf diesem Rechner; der Ton verlässt ihn nicht.", "Recognizes speech on this computer; the sound never leaves it.").to_string()
                } else {
                    format!(
                        "{} {} MB",
                        tr("Erkennt die Sprache auf diesem Rechner. Beim ersten Mal wird das Sprachmodell geladen:", "Recognizes speech on this computer. The first time, the speech model is downloaded:"),
                        mc_engine::transcription::MODEL_MB
                    )
                };
                ui.label(egui::RichText::new(note).font(theme::regular(10.5)).color(p.secondary));
                if let Some(e) = &app.editor.caption_error {
                    ui.label(egui::RichText::new(e).font(theme::regular(11.0)).color(p.orange));
                }
            }
        }
    });
    section(ui, tr("Tipps", "Tips"), p, |ui| {
        for (icon, text) in [
            (ph::SCISSORS, tr("B: Klinge, A: Auswählen, Strg+B teilt am Abspielkopf.", "B: blade, A: select, Ctrl+B splits at the playhead.")),
            (ph::ARROWS_HORIZONTAL, tr("Kanten ziehen zum Trimmen, Punkte oben für Blenden.", "Drag edges to trim, the dots on top for fades.")),
            (ph::LAYOUT, tr("Szenen ordnen die Videospuren wie live an.", "Scenes arrange the video tracks like live layouts.")),
            (ph::KEYBOARD, tr("I/O markieren einen Bereich, Entf schneidet ihn heraus.", "I/O mark a range, Delete cuts it out.")),
        ] {
            ui.horizontal_wrapped(|ui| {
                ui.label(egui::RichText::new(icon).color(p.accent));
                ui.label(egui::RichText::new(text).font(theme::regular(11.5)).color(p.secondary));
            });
        }
    });
    if changed {
        let aspect_changed = s.orientation != tl.settings.orientation;
        // (dragging in the colour picker changes it with every frame: one undo step, not hundreds)
        let coalesce = (colour_only && s.orientation == tl.settings.orientation && s.resolution == tl.settings.resolution && s.frame_rate == tl.settings.frame_rate).then_some("edit-background");
        app.perform(tr("Format ändern", "Change Format"), coalesce, |tl| {
            tl.settings = s;
            if aspect_changed {
                tl.sync_scenes_to_tracks();
            }
        });
    }
    let _ = Media::Video;
}

/// Die Ebenen der gewählten Szene über dem Bild: anklicken, verschieben, an den Ecken ziehen
/// (Umschalt: Seitenverhältnis frei). Ein Ziehen ist ein Rückgängig-Schritt.
fn arrange_scene(app: &mut App, ui: &mut egui::Ui, p: &Palette, mon: Rect, scene_id: Uuid) {
    use mc_model::composition::Rect as NRect;
    let tl = app.project.edit.clone();
    let Some(cue) = tl.scene(scene_id).cloned() else { return };
    let to_screen = |r: &NRect| Rect::from_min_size(Pos2::new(mon.left() + r.x as f32 * mon.width(), mon.top() + r.y as f32 * mon.height()), Vec2::new(r.w as f32 * mon.width(), r.h as f32 * mon.height()));
    let resp = ui.interact(mon, ui.id().with("scene-arrange"), Sense::click_and_drag());
    let ptr = ui.input(|i| i.pointer.hover_pos());
    let layers = cue.layout.layers.clone();
    for l in layers.iter().filter(|l| l.is_visible) {
        let r = to_screen(&l.frame);
        let selected = app.editor.scene_layer == Some(l.source_id);
        if selected {
            ui.painter().rect_stroke(r, 0.0, Stroke::new(2.0_f32, p.accent), egui::StrokeKind::Inside);
            for c in [r.left_top(), r.right_top(), r.left_bottom(), r.right_bottom()] {
                ui.painter().circle(c, 5.5, Color32::WHITE, Stroke::new(2.0_f32, p.accent));
            }
        } else {
            for w in [[r.left_top(), r.right_top()], [r.right_top(), r.right_bottom()], [r.right_bottom(), r.left_bottom()], [r.left_bottom(), r.left_top()]] {
                ui.painter().add(egui::Shape::dashed_line(&w, Stroke::new(1.0_f32, Color32::from_white_alpha(110)), 4.0, 3.0));
            }
        }
        let name = tl.track(l.source_id).map(|t| tl.display_name(t)).unwrap_or_default();
        let g = ui.painter().layout_no_wrap(name, theme::semibold(10.0), Color32::WHITE);
        let tag = Rect::from_min_size(r.min + Vec2::splat(4.0), g.size() + Vec2::new(10.0, 4.0));
        ui.painter().rect_filled(tag, 3.0, if selected { p.accent } else { Color32::from_black_alpha(140) });
        ui.painter().galley(tag.min + Vec2::new(5.0, 2.0), g, Color32::WHITE);
    }
    if resp.drag_started() || resp.clicked() {
        if let Some(pt) = ptr {
            let mut hit = None;
            if let Some(sel) = app.editor.scene_layer.and_then(|id| layers.iter().find(|l| l.source_id == id && l.is_visible)) {
                let r = to_screen(&sel.frame);
                for (i, c) in [r.left_top(), r.right_top(), r.left_bottom(), r.right_bottom()].iter().enumerate() {
                    if c.distance(pt) < 10.0 {
                        hit = Some((sel.source_id, i as u8 + 1));
                    }
                }
            }
            if hit.is_none() {
                hit = layers.iter().rev().filter(|l| l.is_visible).find(|l| to_screen(&l.frame).contains(pt)).map(|l| (l.source_id, 0));
            }
            app.editor.scene_layer = hit.map(|h| h.0);
            if resp.drag_started() {
                app.editor.scene_drag = hit;
            }
        }
    }
    if resp.dragged() {
        if let Some((id, handle)) = app.editor.scene_drag {
            let d = resp.drag_delta();
            let (dx, dy) = ((d.x / mon.width()) as f64, (d.y / mon.height()) as f64);
            let free = ui.input(|i| i.modifiers.shift);
            let key = format!("scene-arrange:{scene_id}");
            app.perform(tr("Szene anordnen", "Arrange Scene"), Some(&key), |tl| {
                tl.update_scene(scene_id, |s| {
                    s.layout.update_layer(id, |l| {
                        let f = &mut l.frame;
                        if handle == 0 {
                            f.x += dx;
                            f.y += dy;
                            return;
                        }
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
                    });
                })
            });
        }
    }
    if resp.drag_stopped() {
        app.editor.scene_drag = None;
    }
    ui.painter().text(Pos2::new(mon.left() + 8.0, mon.bottom() - 8.0), egui::Align2::LEFT_BOTTOM, tr("Ziehen zum Verschieben, Ecken für die Größe – Ausschnitt im Inspektor", "Drag to move, corners to resize – crop in the inspector"), theme::regular(10.5), Color32::from_white_alpha(170));
}
