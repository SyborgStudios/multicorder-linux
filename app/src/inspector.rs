//! Inspektor (Mac: `UI/Inspector/InspectorView.swift`): gruppierte Abschnitte je Node-Art.

use crate::app::{App, Selection};
use crate::theme::{self, media_color, Palette};
use crate::widgets;
use eframe::egui::{self, Color32, Pos2, Rect, Vec2};
use egui_phosphor::regular as ph;
use mc_model::i18n::tr;
use mc_model::settings::*;
use mc_model::{Media, NodeKind, Uuid};

/// Gruppierter Kasten mit Titel (wie macOS `Form` + `.grouped`).
pub fn section(ui: &mut egui::Ui, title: &str, p: &Palette, body: impl FnOnce(&mut egui::Ui)) {
    ui.add_space(10.0);
    if !title.is_empty() {
        ui.label(egui::RichText::new(title).font(theme::semibold(12.0)).color(p.secondary));
        ui.add_space(2.0);
    }
    egui::Frame::new()
        .fill(if p.dark { Color32::from_rgb(0x2C, 0x2C, 0x2E) } else { Color32::WHITE })
        .corner_radius(9.0)
        .stroke(egui::Stroke::new(1.0_f32, p.primary(0.06)))
        .inner_margin(egui::Margin::symmetric(10, 8))
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            body(ui);
        });
}

pub fn labeled(ui: &mut egui::Ui, label: &str, add: impl FnOnce(&mut egui::Ui) -> bool) -> bool {
    let mut changed = false;
    ui.horizontal(|ui| {
        ui.label(label);
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            changed = add(ui);
        });
    });
    changed
}

pub fn combo<T: PartialEq + Copy>(ui: &mut egui::Ui, id: &str, value: &mut T, items: &[(T, &str)]) -> bool {
    let mut changed = false;
    let current = items.iter().find(|(v, _)| v == value).map(|(_, l)| *l).unwrap_or("–");
    egui::ComboBox::from_id_salt(id).selected_text(current).width(150.0).show_ui(ui, |ui| {
        for (v, l) in items {
            if ui.selectable_label(*v == *value, *l).clicked() && *v != *value {
                *value = *v;
                changed = true;
            }
        }
    });
    changed
}

/// The microphone of the person in a camera's picture (`CameraSettings::voice`): none, or one
/// of the project's microphones. A microphone that is gone reads as none.
pub fn voice_picker(ui: &mut egui::Ui, id: &str, project: &mc_model::Project, camera: Uuid, voice: &mut Option<Uuid>, width: f32) -> bool {
    let mut changed = false;
    let none = tr("Kein Mikrofon", "No Microphone");
    let current = voice.filter(|v| project.kind(*v) == Some(NodeKind::Microphone));
    let shown = current.and_then(|v| project.node(v)).map_or(none.to_string(), |n| n.name.clone());
    egui::ComboBox::from_id_salt((id, camera)).selected_text(shown).width(width).truncate().show_ui(ui, |ui| {
        if ui.selectable_label(current.is_none(), none).clicked() && current.is_some() {
            *voice = None;
            changed = true;
        }
        let microphones = project.voice_candidates();
        if !microphones.is_empty() {
            ui.separator();
        }
        for microphone in microphones {
            let selected = current == Some(microphone.id);
            if ui.selectable_label(selected, &microphone.name).clicked() && !selected {
                *voice = Some(microphone.id);
                changed = true;
            }
        }
    });
    changed
}

fn device_combo(ui: &mut egui::Ui, id: &str, value: &mut Option<DeviceRef>, list: &[DeviceRef], none_label: &str) -> bool {
    let mut changed = false;
    let current = value.as_ref().map(|d| d.name.clone()).unwrap_or_else(|| none_label.to_string());
    egui::ComboBox::from_id_salt(id).selected_text(current).width(150.0).show_ui(ui, |ui| {
        if ui.selectable_label(value.is_none(), none_label).clicked() && value.is_some() {
            *value = None;
            changed = true;
        }
        for d in list {
            let sel = value.as_ref().is_some_and(|v| v.id == d.id);
            if ui.selectable_label(sel, &d.name).clicked() && !sel {
                *value = Some(d.clone());
                changed = true;
            }
        }
    });
    changed
}

pub fn show(app: &mut App, ui: &mut egui::Ui, p: &Palette, _frame: &eframe::Frame) {
    egui::ScrollArea::vertical().auto_shrink([false, false]).show(ui, |ui| match app.selection {
        Selection::Node(id) if app.project.node(id).is_some() => node(app, ui, id, p),
        Selection::Wire(id) if app.project.connection(id).is_some() => wire(app, ui, id, p),
        _ => project(app, ui, p),
    });
}

fn project(app: &mut App, ui: &mut egui::Ui, p: &Palette) {
    section(ui, tr("Projekt", "Project"), p, |ui| {
        let mut name = app.project.name.clone();
        let changed = labeled(ui, tr("Name", "Name"), |ui| ui.add(egui::TextEdit::singleline(&mut name).desired_width(150.0)).changed());
        if changed {
            app.project.name = name;
            app.changed();
        }
        ui.separator();
        let sources = app.project.nodes.iter().filter(|n| n.kind.is_source()).count();
        let outputs = app.project.nodes.iter().filter(|n| n.kind.is_output()).count();
        labeled(ui, tr("Quellen", "Sources"), |ui| {
            ui.label(sources.to_string());
            false
        });
        labeled(ui, tr("Ausgaben", "Outputs"), |ui| {
            ui.label(outputs.to_string());
            false
        });
        labeled(ui, tr("Verbindungen", "Connections"), |ui| {
            ui.label(app.project.connections.len().to_string());
            false
        });
    });
    section(ui, tr("Tipps", "Tips"), p, |ui| {
        let tips = [
            (ph::HAND_GRABBING, tr("Zieh Quellen aus der Bibliothek auf die Arbeitsfläche.", "Drag sources from the library onto the canvas.")),
            (ph::PLUGS_CONNECTED, tr("Verbinde einen Ausgang mit einem Eingang – Video blau, Audio grün.", "Connect an output to an input – video blue, audio green.")),
            (ph::SQUARES_FOUR, tr("Im Live-Bereich ordnest du die Bilder jeder Ausgabe an.", "Arrange each output's pictures in the live panel.")),
            (ph::SLIDERS_HORIZONTAL, tr("Das Mischpult regelt den Ton jeder Ausgabe.", "The mixer controls each output's sound.")),
            (ph::LINK, tr("Eine Ausgabe kann in eine andere weiterleiten.", "An output can feed another output.")),
        ];
        for (icon, text) in tips {
            ui.horizontal_wrapped(|ui| {
                ui.label(egui::RichText::new(icon).color(p.accent));
                ui.label(egui::RichText::new(text).font(theme::regular(12.0)).color(p.secondary));
            });
        }
    });
}

fn wire(app: &mut App, ui: &mut egui::Ui, id: Uuid, p: &Palette) {
    let c = app.project.connection(id).unwrap().clone();
    let from = app.project.node(c.from).map(|n| n.name.clone()).unwrap_or_default();
    let to = app.project.node(c.to).map(|n| n.name.clone()).unwrap_or_default();
    section(ui, tr("Verbindung", "Connection"), p, |ui| {
        labeled(ui, tr("Von", "From"), |ui| {
            ui.label(&from);
            false
        });
        labeled(ui, tr("Nach", "To"), |ui| {
            ui.label(&to);
            false
        });
        labeled(ui, tr("Signal", "Signal"), |ui| {
            ui.label(egui::RichText::new(c.media.label()).color(media_color(c.media)));
            false
        });
    });
    ui.add_space(10.0);
    if ui.button(egui::RichText::new(tr("Trennen", "Disconnect")).color(p.red)).clicked() {
        app.project.disconnect(id);
        app.selection = Selection::None;
        app.changed();
    }
}

fn node(app: &mut App, ui: &mut egui::Ui, id: Uuid, p: &Palette) {
    let n = app.project.node(id).unwrap().clone();
    // Kopf
    ui.horizontal(|ui| {
        let (rect, _) = ui.allocate_exact_size(Vec2::splat(28.0), egui::Sense::hover());
        widgets::node_tile(ui.painter(), rect, theme::tint(n.kind), n.kind, 7.0, 14.0);
        ui.vertical(|ui| {
            let mut name = n.name.clone();
            if ui.add(egui::TextEdit::singleline(&mut name).font(theme::semibold(13.0)).frame(false).desired_width(200.0)).changed() {
                app.project.node_mut(id).unwrap().name = name;
                app.changed();
            }
            ui.label(egui::RichText::new(n.kind.label()).font(theme::regular(10.5)).color(p.secondary));
        });
    });
    if let Some(status) = app.engine.status(id) {
        use mc_engine::sources::SourceStatus::*;
        // Screen or window whose capture ended or was never chosen: offer to ask the desktop again
        let ended = matches!(status, Ended(_));
        let (color, text) = match status {
            Running => (p.green, tr("Läuft", "Running").to_string()),
            Starting => (p.yellow, tr("Startet …", "Starting …").to_string()),
            Waiting(m) => (Color32::GRAY, format!("{} – {m}", tr("Wartet", "Waiting"))),
            Failed(m) => (p.red, m),
            Choosing => (p.yellow, tr("Wähle im Dialog des Desktops, was aufgenommen wird …", "Choose in the desktop's dialog what to capture …").to_string()),
            Ended(m) => (p.orange, m),
        };
        ui.horizontal_wrapped(|ui| {
            let (r, _) = ui.allocate_exact_size(Vec2::splat(10.0), egui::Sense::hover());
            ui.painter().circle_filled(r.center(), 4.0, color);
            ui.label(egui::RichText::new(text).font(theme::regular(11.0)).color(p.secondary));
        });
        if ended && ui.button(format!("{}  {}", ph::ARROW_CLOCKWISE, tr("Auswählen …", "Choose …"))).clicked() {
            app.engine.start_source_again(id);
        }
    }

    if n.is_switched_off_source() {
        // Not run at all: no capture, no computing, the device is free
        ui.horizontal_wrapped(|ui| {
            let (r, _) = ui.allocate_exact_size(Vec2::splat(10.0), egui::Sense::hover());
            ui.painter().circle_filled(r.center(), 4.0, Color32::GRAY);
            ui.label(egui::RichText::new(tr("Ausgeschaltet – braucht keine Rechenleistung, das Gerät ist frei", "Switched off – uses no computing power, the device is free")).font(theme::regular(11.0)).color(p.secondary));
        });
        if ui.button(format!("{}  {}", ph::POWER, tr("Einschalten", "Turn On"))).clicked() {
            app.project.node_mut(id).unwrap().set_off(false);
            app.changed();
            return;
        }
    }

    let snap = app.devices.lock().clone();
    let mut s = n.settings.clone();
    let mut changed = false;
    match n.kind {
        NodeKind::Camera => section(ui, tr("Kamera", "Camera"), p, |ui| {
            changed |= labeled(ui, tr("Gerät", "Device"), |ui| device_combo(ui, "cam", &mut s.camera.device, &snap.devices.cameras, tr("Keine", "None")));
            changed |= labeled(ui, tr("Auflösung", "Resolution"), |ui| {
                combo(ui, "camres", &mut s.camera.resolution, &[(CameraResolution::Automatic, tr("Automatisch", "Automatic")), (CameraResolution::Hd720, "720p"), (CameraResolution::Hd1080, "1080p"), (CameraResolution::Uhd4k, "4K")])
            });
            changed |= labeled(ui, tr("Bildrate", "Frame Rate"), |ui| combo(ui, "camfps", &mut s.camera.frame_rate, &[(0, tr("Automatisch", "Automatic")), (24, "24"), (25, "25"), (30, "30"), (60, "60")]));
            changed |= labeled(ui, tr("Spiegeln", "Mirror"), |ui| ui.checkbox(&mut s.camera.mirrored, "").changed());
            ui.separator();
            if ui.button(format!("{}  {}", ph::METRONOME, tr("Sync prüfen …", "Check Sync …"))).clicked() {
                app.check_sync(Some(id));
            }
            ui.label(egui::RichText::new(tr("Optional: misst, ob das Bild dieser Kamera und der Ton eines Mikrofons zusammenpassen.", "Optional: measures whether this camera's picture and a microphone's sound line up.")).font(theme::regular(10.5)).color(p.secondary));
            ui.separator();
            // The microphone of the person in this picture: Smart Cut shows whoever speaks
            ui.label(egui::RichText::new(tr("Smart-Schnitt", "Smart Cut")).font(theme::semibold(11.0)).color(p.secondary));
            changed |= labeled(ui, tr("Mikrofon", "Microphone"), |ui| voice_picker(ui, "camvoice", &app.project, id, &mut s.camera.voice, 150.0));
            ui.label(
                egui::RichText::new(tr(
                    "Optional: das Mikrofon der Person in diesem Bild. Der Smart-Schnitt zeigt diese Kamera dann immer, wenn sie spricht.",
                    "Optional: the microphone of the person in this picture. Smart Cut then shows this camera whenever they speak.",
                ))
                .font(theme::regular(10.5))
                .color(p.secondary),
            );
        }),
        NodeKind::Microphone => section(ui, tr("Mikrofon", "Microphone"), p, |ui| {
            if labeled(ui, tr("Gerät", "Device"), |ui| device_combo(ui, "mic", &mut s.microphone.device, &snap.devices.microphones, tr("Standard", "Default"))) {
                changed = true;
                // A microphone measured before brings its audio delay along.
                if let Some(measured) = mc_engine::live_sync::MeasuredOffsets::standard().value(s.microphone.device.as_ref().map(|d| d.id.as_str())) {
                    s.microphone.sync_offset_ms = measured;
                }
            }
            changed |= labeled(ui, tr("Kanäle", "Channels"), |ui| {
                combo(ui, "chmode", &mut s.microphone.channel_mode, &[(ChannelMode::Stereo, "Stereo"), (ChannelMode::Left, tr("Links (Mono)", "Left (Mono)")), (ChannelMode::Right, tr("Rechts (Mono)", "Right (Mono)"))])
            });
            changed |= labeled(ui, tr("Eingangspegel", "Input Gain"), |ui| ui.add(egui::Slider::new(&mut s.microphone.input_gain_db, -20.0..=30.0).suffix(" dB").step_by(0.5)).changed());
            changed |= labeled(ui, tr("Verzögerung", "Audio Delay"), |ui| ui.add(egui::Slider::new(&mut s.microphone.sync_offset_ms, AUDIO_DELAY_RANGE).suffix(" ms").step_by(1.0)).changed());
            if ui.button(format!("{}  {}", ph::METRONOME, tr("Sync prüfen …", "Check Sync …"))).clicked() {
                app.check_sync(Some(id));
            }
            ui.label(
                egui::RichText::new(tr(
                    "Verzögert dieses Mikrofon passend zu einer Kamera, die hinterherhinkt – oder legt es früher. „Sync prüfen …“ misst das (optional).",
                    "Delays this microphone to match a camera that lags behind – or moves it earlier. “Check Sync …” measures it (optional).",
                ))
                .font(theme::regular(10.5))
                .color(p.secondary),
            );
        }),
        NodeKind::Screen | NodeKind::Window => {
            let window = n.kind == NodeKind::Window;
            section(ui, if window { tr("Fenster", "Window") } else { tr("Bildschirm", "Screen") }, p, |ui| {
                // Which screen or window is the desktop's to say: its picker opens when the node is
                // added, and the choice is remembered for this node.
                ui.label(
                    egui::RichText::new(if window {
                        tr("Welches Fenster aufgenommen wird, wählst du im Dialog des Desktops. Die Wahl bleibt für diesen Node gemerkt.", "Which window is captured is chosen in the desktop's dialog. The choice is remembered for this node.")
                    } else {
                        tr("Welcher Bildschirm aufgenommen wird, wählst du im Dialog des Desktops. Die Wahl bleibt für diesen Node gemerkt.", "Which screen is captured is chosen in the desktop's dialog. The choice is remembered for this node.")
                    })
                    .font(theme::regular(10.5))
                    .color(p.secondary),
                );
                let label = if window { tr("Anderes Fenster wählen …", "Choose Another Window …") } else { tr("Anderen Bildschirm wählen …", "Choose Another Screen …") };
                if ui.button(format!("{}  {label}", ph::SWAP)).clicked() {
                    app.engine.choose_source_again(id);
                    app.changed();
                }
                changed |= labeled(ui, tr("Mauszeiger zeigen", "Show Cursor"), |ui| ui.checkbox(&mut s.screen.shows_cursor, "").changed());
                changed |= labeled(ui, tr("Bildrate", "Frame Rate"), |ui| combo(ui, "scrfps", &mut s.screen.frame_rate, &[(15, "15"), (30, "30"), (60, "60")]));
                if !window {
                    changed |= labeled(ui, tr("Größe", "Size"), |ui| combo(ui, "scale", &mut s.screen.scale, &[(CaptureScale::Full, tr("Voll", "Full")), (CaptureScale::Half, tr("Halb", "Half"))]));
                }
            })
        }
        NodeKind::SystemAudio => section(ui, NodeKind::SystemAudio.default_name(), p, |ui| {
            changed |= labeled(ui, tr("Ausgabegerät", "Output Device"), |ui| device_combo(ui, "spk", &mut s.system_audio.device, &snap.devices.speakers, tr("Standard", "Default")));
            changed |= labeled(ui, tr("Verzögerung", "Audio Delay"), |ui| ui.add(egui::Slider::new(&mut s.system_audio.sync_offset_ms, AUDIO_DELAY_RANGE).suffix(" ms").step_by(1.0)).changed());
        }),
        NodeKind::TestTone => section(ui, NodeKind::TestTone.default_name(), p, |ui| {
            changed |= labeled(ui, tr("Art", "Mode"), |ui| combo(ui, "tone", &mut s.test_tone.mode, &[(TestToneMode::SyncBeeps, tr("Piep jede Sekunde", "Beep every second")), (TestToneMode::Continuous, tr("Dauerton", "Continuous"))]));
            changed |= labeled(ui, tr("Pegel", "Level"), |ui| ui.add(egui::Slider::new(&mut s.test_tone.level_db, -40.0..=0.0).suffix(" dB")).changed());
        }),
        NodeKind::FileRecorder => {
            let f = &mut s.file_recorder;
            section(ui, tr("Video", "Video"), p, |ui| {
                changed |= labeled(ui, "Codec", |ui| combo(ui, "codec", &mut f.video_codec, &[(VideoCodec::H264, "H.264"), (VideoCodec::Hevc, "HEVC (H.265)")]));
                changed |= labeled(ui, tr("Format", "Format"), |ui| combo(ui, "orient", &mut f.orientation, &[(Orientation::Landscape, tr("Quer 16:9", "Landscape 16:9")), (Orientation::Portrait, tr("Hoch 9:16", "Portrait 9:16"))]));
                changed |= labeled(ui, tr("Auflösung", "Resolution"), |ui| {
                    combo(ui, "res", &mut f.resolution, &[(OutputResolution::Hd720, "720p"), (OutputResolution::Hd1080, "1080p"), (OutputResolution::Qhd1440, "1440p"), (OutputResolution::Uhd4k, "4K")])
                });
                changed |= labeled(ui, tr("Bildrate", "Frame Rate"), |ui| combo(ui, "fps", &mut f.frame_rate, &[(24, "24"), (25, "25"), (30, "30"), (50, "50"), (60, "60")]));
                changed |= labeled(ui, tr("Qualität", "Quality"), |ui| combo(ui, "q", &mut f.quality, &[(Quality::Standard, "Standard"), (Quality::High, tr("Hoch", "High")), (Quality::Maximum, "Maximum")]));
            });
            section(ui, tr("Audio", "Audio"), p, |ui| {
                changed |= labeled(ui, tr("Format", "Format"), |ui| combo(ui, "acodec", &mut f.audio_codec, &[(AudioCodec::Aac, "AAC"), (AudioCodec::Pcm, tr("PCM (unkomprimiert)", "PCM (uncompressed)"))]));
                changed |= labeled(ui, tr("Spuren", "Tracks"), |ui| {
                    combo(ui, "tracks", &mut f.audio_tracks, &[(AudioTracks::Mix, "Mix"), (AudioTracks::Separate, tr("Getrennt je Eingang", "Separate per input")), (AudioTracks::MixAndSeparate, tr("Mix und getrennt", "Mix and separate"))])
                });
            });
            section(ui, tr("Datei", "File"), p, |ui| {
                changed |= labeled(ui, tr("Dateiformat", "File Format"), |ui| combo(ui, "cont", &mut f.container, &[(Container::Mp4, "MP4"), (Container::Mov, "MOV")]));
                // Its own folder, else the recordings folder the user chose (none is pre-set)
                let folder = match &f.folder {
                    Some(own) => Some(std::path::PathBuf::from(own)),
                    None => mc_engine::locations::default_folder(),
                };
                let shown = folder.as_ref().map(|d| mc_engine::locations::display_path(d)).unwrap_or_else(|| tr("Noch nicht gewählt", "Not chosen yet").to_string());
                ui.label(egui::RichText::new(shown).font(theme::regular(10.5)).color(p.secondary));
                ui.horizontal(|ui| {
                    if ui.button(tr("Wählen …", "Choose …")).on_hover_text(tr("Ein eigener Ordner für diese Ausgabe", "A folder of its own for this output")).clicked() {
                        let request = crate::dialogs::Request::folder()
                            .title(tr("Ordner für diese Ausgabe wählen", "Choose the folder for this output"))
                            .start(folder.clone().unwrap_or_else(mc_engine::locations::suggested_start));
                        app.ask(crate::dialogs::Purpose::OutputFolder(id), request);
                    }
                    if ui.button(ph::FOLDER_OPEN).on_hover_text(tr("Im Dateimanager zeigen", "Show in File Manager")).clicked() {
                        // Nothing chosen yet (no folder of its own, no recordings folder): asked
                        // for, and shown once it is chosen.
                        if let Some(folder) = folder.clone().or_else(|| app.recordings_folder_or_ask(crate::dialogs::Then::Show)) {
                            let _ = std::fs::create_dir_all(&folder);
                            mc_engine::platform::open(&folder);
                        }
                    }
                    if f.folder.is_some() && ui.button(ph::ARROW_COUNTER_CLOCKWISE).on_hover_text(tr("Aufnahmeordner verwenden", "Use the recordings folder")).clicked() {
                        f.folder = None;
                        changed = true;
                    }
                });
                if f.audio_codec == AudioCodec::Pcm {
                    ui.label(egui::RichText::new(tr("PCM wird als MOV gespeichert.", "PCM is saved as MOV.")).font(theme::regular(10.5)).color(p.secondary));
                }
            });
        }
        NodeKind::Compositing => {
            let c = &mut s.compositing;
            section(ui, tr("Bild", "Picture"), p, |ui| {
                changed |= labeled(ui, tr("Format", "Format"), |ui| combo(ui, "corient", &mut c.orientation, &[(Orientation::Landscape, tr("Quer 16:9", "Landscape 16:9")), (Orientation::Portrait, tr("Hoch 9:16", "Portrait 9:16"))]));
                changed |= labeled(ui, tr("Auflösung", "Resolution"), |ui| {
                    combo(ui, "cres", &mut c.resolution, &[(OutputResolution::Hd720, "720p"), (OutputResolution::Hd1080, "1080p"), (OutputResolution::Qhd1440, "1440p"), (OutputResolution::Uhd4k, "4K")])
                });
                changed |= labeled(ui, tr("Bildrate", "Frame Rate"), |ui| combo(ui, "cfps", &mut c.frame_rate, &[(24, "24"), (25, "25"), (30, "30"), (50, "50"), (60, "60")]));
                ui.label(
                    egui::RichText::new(tr(
                        "Kombiniert seine Bilder und seinen Ton zu einem Programm – im Live-Bereich anordnen und den Smart-Schnitt dem folgen lassen, der spricht. Eine Aufnahme, ein Livestream oder die virtuelle Kamera übernimmt es von dort (Rechtsklick auf den Node: Senden an).",
                        "Combines its pictures and sound into one program – arrange it and let Smart Cut follow who speaks in the live panel. A recording, a live stream or the virtual camera takes it from there (right-click the node: Send To).",
                    ))
                    .font(theme::regular(10.5))
                    .color(p.secondary),
                );
            });
            ui.add_space(6.0);
            ui.menu_button(format!("{}  {}", ph::ARROW_RIGHT, tr("Senden an", "Send To")), |ui| {
                for k in [NodeKind::FileRecorder, NodeKind::Stream, NodeKind::VirtualCamera] {
                    if ui.button(format!("{}  {}", theme::icon(k), k.label())).clicked() {
                        app.send_program(id, k);
                        ui.close_menu();
                    }
                }
            });
        }
        NodeKind::Guest => {
            section(ui, tr("Einladung", "Invitation"), p, |ui| {
                let phase = app.engine.guest(id).map(|g| g.phase.lock().clone()).unwrap_or(mc_engine::guest::GuestPhase::Idle);
                let name = app.engine.guest(id).map(|g| g.name.lock().clone()).unwrap_or_default();
                use mc_engine::guest::GuestPhase::*;
                let (text, color) = match &phase {
                    Idle => (tr("Noch keine Einladung.", "No invitation yet.").to_string(), p.secondary),
                    Inviting => (tr("Einladung wird vorbereitet …", "Preparing the invitation …").to_string(), p.secondary),
                    Waiting(_) => (tr("Der Link ist bereit – schick ihn deinem Gast. Er öffnet ihn im Browser, ohne App.", "The link is ready – send it to your guest. They open it in the browser, no app needed.").to_string(), p.secondary),
                    Connecting => (format!("{} {name} …", tr("Verbinde mit", "Connecting to")), p.orange),
                    Connected => (format!("{} {name}", tr("Verbunden mit", "Connected to")), p.green),
                    Interrupted => (tr("Verbindung kurz unterbrochen …", "Connection interrupted …").to_string(), p.orange),
                    Failed(e) => (e.clone(), p.red),
                };
                ui.label(egui::RichText::new(text).font(theme::regular(11.5)).color(color));
                let link = if let Waiting(l) = &phase { Some(l.clone()) } else { None };
                let open = !matches!(phase, Idle | Failed(_));
                ui.horizontal(|ui| {
                    if !open {
                        if ui.button(format!("{}  {}", ph::LINK, tr("Einladen", "Invite"))).clicked() {
                            let host = if s.guest.host_name.trim().is_empty() { app.project.name.clone() } else { s.guest.host_name.clone() };
                            if let Some(g) = app.engine.guest(id) {
                                g.invite(&host);
                            }
                            app.invite_copy = Some(id);
                        }
                    } else {
                        if let Some(l) = &link {
                            if ui.button(format!("{}  {}", ph::COPY, tr("Link kopieren", "Copy Link"))).clicked() {
                                ui.ctx().copy_text(l.clone());
                                app.toast(tr("Link kopiert", "Link copied"));
                            }
                        }
                        if ui.button(format!("{}  {}", ph::PHONE_X, tr("Auflegen", "Hang Up"))).on_hover_text(tr("Beendet Gespräch und Einladung – der Link gilt dann nicht mehr.", "Ends the call and the invitation – the link stops working.")).clicked() {
                            if let Some(g) = app.engine.guest(id) {
                                g.hang_up();
                            }
                        }
                    }
                });
                if let Some(l) = &link {
                    ui.label(egui::RichText::new(l).font(theme::mono(10.5)).color(p.accent));
                    // Nach „Einladen“ den Link gleich in die Zwischenablage
                    if app.invite_copy == Some(id) {
                        ui.ctx().copy_text(l.clone());
                        app.toast(tr("Link kopiert – schick ihn deinem Gast.", "Link copied – send it to your guest."));
                        app.invite_copy = None;
                    }
                }
                if app.engine.guest(id).is_some_and(|g| g.sharing.load(std::sync::atomic::Ordering::Relaxed)) {
                    ui.label(egui::RichText::new(format!("{}  {}", ph::SCREENCAST, tr("Teilt seinen Bildschirm (Gast-Bildschirm-Node)", "Sharing their screen (Guest Screen node)"))).font(theme::regular(11.0)).color(p.accent));
                }
                changed |= labeled(ui, tr("Dein Name für den Gast", "Your name for the guest"), |ui| ui.add(egui::TextEdit::singleline(&mut s.guest.host_name).hint_text(&app.project.name).desired_width(140.0)).changed());
                ui.label(egui::RichText::new(tr("Der Gast hört alles außer sich selbst und sieht das Bild, das du ihm hier anordnest. Bild und Ton gehen direkt, nicht über einen Server.", "The guest hears everything except themselves and sees the picture you arrange for them here. Picture and sound go directly, not through a server.")).font(theme::regular(10.5)).color(p.secondary));
            });
            ui.ctx().request_repaint_after(std::time::Duration::from_millis(300));
        }
        NodeKind::GuestScreen => {
            section(ui, tr("Gast-Bildschirm", "Guest Screen"), p, |ui| {
                let guests: Vec<(Uuid, String)> = app.project.nodes.iter().filter(|n| n.kind == NodeKind::Guest).map(|n| (n.id, n.name.clone())).collect();
                let items: Vec<(Option<Uuid>, &str)> = std::iter::once((None, tr("Keiner", "None"))).chain(guests.iter().map(|(i, n)| (Some(*i), n.as_str()))).collect();
                changed |= labeled(ui, tr("Von", "From"), |ui| combo(ui, "gscreen", &mut s.guest_screen.guest, &items));
                ui.label(egui::RichText::new(tr("Zeigt den Bildschirm, den dieser Gast teilt (am Computer im Browser).", "Shows the screen this guest shares (from a browser on a computer).")).font(theme::regular(10.5)).color(p.secondary));
            });
        }
        NodeKind::Stream => {
            section(ui, tr("Ziel", "Destination"), p, |ui| {
                changed |= labeled(ui, tr("Dienst", "Service"), |ui| combo(ui, "svc", &mut s.stream.service, &[(StreamService::Twitch, "Twitch"), (StreamService::Youtube, "YouTube"), (StreamService::Custom, tr("Eigener Server", "Custom Server"))]));
                if s.stream.service == StreamService::Custom {
                    changed |= labeled(ui, "Server", |ui| ui.add(egui::TextEdit::singleline(&mut s.stream.custom_server).hint_text("rtmp(s)://…").desired_width(150.0)).changed());
                }
                // Schlüssel: nie in der Projektdatei, sondern im Schlüsselbund des Desktops
                let key_name = mc_engine::credentials::stream_key_name(id);
                let id_key = egui::Id::new(("stream-key", id));
                let mut key: String = ui.data_mut(|d| d.get_temp(id_key)).unwrap_or_else(|| mc_engine::credentials::get(&key_name).unwrap_or_default());
                let mut left = false;
                // Typed into since the field got the keyboard: only then is the key stored anew
                let id_typed = egui::Id::new(("stream-key-typed", id));
                let mut typed: bool = ui.data_mut(|d| d.get_temp(id_typed)).unwrap_or(false);
                labeled(ui, tr("Stream-Schlüssel", "Stream Key"), |ui| {
                    let r = ui.add(egui::TextEdit::singleline(&mut key).password(true).desired_width(150.0));
                    left = r.lost_focus();
                    typed |= r.changed();
                    r.changed()
                });
                ui.data_mut(|d| d.insert_temp(id_key, key.clone()));
                // Stored when the field is left: every store is a round trip to the keyring. With
                // the key goes the server it is for – the one shown above right now.
                let destination = mc_engine::stream_sink::destination(&s.stream);
                if left && typed {
                    mc_engine::credentials::set_stream_key(id, &key, &destination);
                    typed = false;
                } else if left && mc_engine::credentials::get(&key_name).unwrap_or_default() != key {
                    mc_engine::credentials::set_stream_key(id, &key, &destination);
                }
                ui.data_mut(|d| d.insert_temp(id_typed, typed));
                // A key that was entered for another server is not sent to this one: say so here
                if let mc_engine::credentials::StreamKey::ForAnotherServer(entered_for) = mc_engine::stream_sink::key_for(id, &s.stream) {
                    ui.label(egui::RichText::new(format!("{}  {}", egui_phosphor::regular::WARNING, mc_engine::credentials::other_server_notice(entered_for.as_deref()))).font(theme::regular(10.5)).color(p.orange));
                }
                if s.stream.service == StreamService::Twitch {
                    changed |= labeled(ui, tr("Testmodus (nicht live)", "Test mode (not live)"), |ui| ui.checkbox(&mut s.stream.bandwidth_test, "").changed());
                }
                let hint = if mc_engine::credentials::persistent() {
                    tr("Der Schlüssel liegt im Schlüsselbund des Desktops, nicht in der Projektdatei.", "The key is kept in the desktop keyring, not in the project file.")
                } else {
                    tr("Kein Schlüsselbund gefunden: der Schlüssel gilt nur, bis Multicorder beendet wird.", "No keyring found: the key only lasts until Multicorder quits.")
                };
                ui.label(egui::RichText::new(hint).font(theme::regular(10.5)).color(p.secondary));
            });
            section(ui, tr("Video", "Video"), p, |ui| {
                changed |= labeled(ui, tr("Format", "Format"), |ui| combo(ui, "sorient", &mut s.stream.orientation, &[(Orientation::Landscape, tr("Quer 16:9", "Landscape 16:9")), (Orientation::Portrait, tr("Hoch 9:16", "Portrait 9:16"))]));
                changed |= labeled(ui, tr("Auflösung", "Resolution"), |ui| combo(ui, "sres", &mut s.stream.resolution, &[(OutputResolution::Hd720, "720p"), (OutputResolution::Hd1080, "1080p")]));
                changed |= labeled(ui, tr("Bildrate", "Frame Rate"), |ui| combo(ui, "sfps", &mut s.stream.frame_rate, &[(30, "30"), (60, "60")]));
                changed |= labeled(ui, tr("Videobitrate", "Video Bitrate"), |ui| ui.add(egui::Slider::new(&mut s.stream.video_bitrate_kbps, 1000..=9000).suffix(" kbit/s").step_by(500.0)).changed());
                changed |= labeled(ui, tr("Audiobitrate", "Audio Bitrate"), |ui| combo(ui, "sab", &mut s.stream.audio_bitrate_kbps, &[(128, "128 kbit/s"), (160, "160 kbit/s"), (192, "192 kbit/s")]));
            });
            ui.label(egui::RichText::new(tr("Startet mit „Aufnehmen“, endet mit „Stopp“; Pause betrifft nur Dateien.", "Starts with Record, ends with Stop; Pause only affects files.")).font(theme::regular(10.5)).color(p.secondary));
        }
        NodeKind::VirtualCamera => {
            use crate::vcam::VcamState;
            let name = mc_engine::vcam::DEVICE_NAME;
            section(ui, tr("Virtuelle Kamera", "Virtual Camera"), p, |ui| {
                let small = |ui: &mut egui::Ui, text: &str| {
                    ui.label(egui::RichText::new(text).font(theme::regular(10.5)).color(p.secondary));
                };
                match app.vcam.state() {
                    VcamState::Everywhere => {
                        ui.label(egui::RichText::new(format!("{}  {}", ph::CHECK_CIRCLE, tr("Bereit – wähle „{}“ als Kamera in deiner Meeting-App.", "Ready – choose “{}” as camera in your meeting app.").replace("{}", name))).font(theme::regular(11.0)).color(p.green));
                    }
                    VcamState::PipeWireOnly { module } => {
                        ui.label(egui::RichText::new(format!("{}  {}", ph::CHECK_CIRCLE, tr("Bereit als „{}“ für Programme, die Kameras über PipeWire beziehen (Firefox, OBS, GNOME-Apps).", "Ready as “{}” for programs that take cameras from PipeWire (Firefox, OBS, GNOME apps).").replace("{}", name))).font(theme::regular(11.0)).color(p.green));
                        small(ui, tr("Zoom, Teams, Chrome und andere sehen die Kamera erst mit dem Kernelmodul v4l2loopback.", "Zoom, Teams, Chrome and others only see the camera with the kernel module v4l2loopback."));
                        if module {
                            if ui.button(format!("{}  {}", ph::SHIELD_CHECK, tr("Für alle Programme einrichten", "Set Up for All Programs"))).clicked() {
                                app.vcam.load_module();
                            }
                            small(ui, tr("Der Desktop fragt nach Administratorrechten. Gilt bis zum Neustart.", "The desktop asks for administrator rights. Lasts until the next restart."));
                        } else {
                            small(ui, tr("Dafür das Paket v4l2loopback installieren (z. B. v4l2loopback-dkms), dann hier einrichten.", "Install the v4l2loopback package for that (e.g. v4l2loopback-dkms), then set it up here."));
                        }
                    }
                    VcamState::Loading => {
                        ui.label(egui::RichText::new(format!("{}  {}", ph::HOURGLASS, tr("Wird eingerichtet …", "Setting up …"))).font(theme::regular(11.0)));
                        ui.ctx().request_repaint_after(std::time::Duration::from_millis(300));
                    }
                    VcamState::Unknown => {
                        ui.ctx().request_repaint_after(std::time::Duration::from_millis(300));
                    }
                    VcamState::Failed(msg) => {
                        ui.label(egui::RichText::new(format!("{}  {msg}", ph::WARNING)).font(theme::regular(11.0)).color(p.red));
                        if ui.button(tr("Erneut versuchen", "Try Again")).clicked() {
                            app.vcam.load_module();
                        }
                        small(ui, &crate::vcam::manual_command());
                    }
                    VcamState::Unavailable => {
                        ui.label(egui::RichText::new(format!("{}  {}", ph::WARNING, tr("Auf diesem System gibt es weder PipeWire noch v4l2loopback.", "This system has neither PipeWire nor v4l2loopback."))).font(theme::regular(11.0)).color(p.orange));
                    }
                }
            });
            // Mac: a driver installed separately. Here PipeWire lets the app offer the microphone
            // itself, so it comes with the camera unless switched off.
            section(ui, tr("Mikrofon", "Microphone"), p, |ui| {
                use mc_engine::vmic::Use;
                let microphone = mc_engine::vmic::DEVICE_NAME;
                let mut offered = !s.virtual_camera.microphone_off;
                if labeled(ui, tr("Ton als Mikrofon anbieten", "Offer Sound as Microphone"), |ui| ui.checkbox(&mut offered, "").changed()) {
                    s.virtual_camera.microphone_off = !offered;
                    changed = true;
                }
                if offered {
                    let line = |ui: &mut egui::Ui, icon: &str, text: &str, color: Color32| {
                        ui.label(egui::RichText::new(format!("{icon}  {}", text.replace("{}", microphone))).font(theme::regular(11.0)).color(color));
                    };
                    match app.engine.virtual_microphone() {
                        _ if !mc_engine::vmic::available() => line(ui, ph::WARNING, tr("Ein Mikrofon lässt sich nur mit PipeWire anbieten (GStreamer-Plugin pipewire).", "A microphone can only be offered with PipeWire (GStreamer plugin pipewire)."), p.orange),
                        Some(Ok(Use::Listening)) => line(ui, ph::MICROPHONE, tr("Ein Programm hört „{}“ zu – das Bild der Kamera wartet auf seinen Ton.", "A program is listening to “{}” – the camera's picture waits for its sound."), p.green),
                        Some(Ok(Use::Missing)) | Some(Err(_)) => line(ui, ph::WARNING, tr("„{}“ lässt sich gerade nicht anbieten.", "“{}” can't be offered right now."), p.orange),
                        _ => line(ui, ph::CHECK_CIRCLE, tr("Bereit – wähle „{}“ als Mikrofon in deiner Meeting-App, um den Ton dieser Ausgabe zu senden.", "Ready – choose “{}” as microphone in your meeting app to send this output's sound."), p.green),
                    }
                }
                ui.label(egui::RichText::new(tr(
                    "Halte den Ton des Meetings selbst aus dieser Ausgabe heraus, sonst hören sich die anderen selbst. Für Musik: Rauschunterdrückung in der Meeting-App ausschalten.",
                    "Keep the meeting's own sound out of this output, or the others hear themselves. For music, switch off noise cancellation in the meeting app.",
                )).font(theme::regular(10.5)).color(p.secondary));
            });
            section(ui, tr("Wiedergabe", "Playback"), p, |ui| {
                changed |= labeled(ui, tr("Nur während der Aufnahme", "Only While Recording"), |ui| ui.checkbox(&mut s.virtual_camera.only_while_recording, "").changed());
                ui.label(egui::RichText::new(tr(
                    "Wenn aktiviert, sehen Meeting-Teilnehmende ein Standby-Bild, bis du auf „Aufnehmen“ klickst. Audioeingänge werden an verbundene Ausgaben weitergegeben (z. B. um den Meeting-Mix aufzunehmen).",
                    "When on, meeting participants see a standby image until you press Record. Audio inputs are passed on to connected outputs (e.g. to record the meeting mix).",
                )).font(theme::regular(10.5)).color(p.secondary));
            });
        }
        k if k.can_bypass() => {
            section(ui, k.default_name(), p, |ui| {
                let mut on = !n.is_bypassed();
                if labeled(ui, tr("Aktiv", "On"), |ui| ui.checkbox(&mut on, "").changed()) {
                    let node = app.project.node_mut(id).unwrap();
                    node.set_bypassed(!on);
                    s = node.settings.clone();
                    app.changed();
                }
                match k {
                    NodeKind::FilterEffect => changed |= filter_fields(ui, &mut s.filter_effect),
                    NodeKind::LogoOverlay => {
                        let mut choose = false;
                        changed |= logo_fields(ui, &mut s.logo_overlay, p, &mut choose);
                        if choose {
                            app.ask(crate::dialogs::Purpose::NodeLogo(id), logo_request());
                        }
                    }
                    NodeKind::TextOverlay => changed |= text_fields(ui, &mut s.text_overlay, p),
                    NodeKind::BackgroundEffect => changed |= background_fields(ui, &mut s.background_effect, p),
                    NodeKind::VoiceCleanup => {
                        let v = &mut s.voice_cleanup;
                        changed |= labeled(ui, tr("Entrauschen", "Noise Removal"), |ui| {
                            combo(ui, "noise", &mut v.noise_removal, &[
                                (NoiseRemoval::Off, tr("Aus", "Off")),
                                (NoiseRemoval::Light, tr("Leicht", "Light")),
                                (NoiseRemoval::Medium, tr("Mittel", "Medium")),
                                (NoiseRemoval::Strong, tr("Stark", "Strong")),
                            ])
                        });
                        changed |= labeled(ui, tr("Rumpeln entfernen", "Remove Rumble"), |ui| ui.checkbox(&mut v.low_cut, "").changed());
                        changed |= labeled(ui, tr("Lautstärke angleichen", "Level Volume"), |ui| ui.checkbox(&mut v.leveling, "").changed());
                        ui.label(
                            egui::RichText::new(tr(
                                "Für Sprache gemacht: Musik im Hintergrund wird mit entfernt. Etwa 30 ms Verzögerung, die die Engine ausgleicht – Aufnahmen und Streams bleiben synchron.",
                                "Made for speech: background music is removed too. About 30 ms of delay that the engine compensates – recordings and streams stay in sync.",
                            ))
                            .font(theme::regular(10.5))
                            .color(p.secondary),
                        );
                    }
                    NodeKind::AudioEffect => {
                        ui.label(egui::RichText::new(tr("VST3-Plug-ins kommen in einer späteren Stufe.", "VST3 plug-ins come in a later stage.")).font(theme::regular(10.5)).color(p.secondary));
                    }
                    _ => {}
                }
            });
        }
        _ => {}
    }
    if changed {
        let node = app.project.node_mut(id).unwrap();
        let orientation_changed = node.settings.file_recorder.orientation != s.file_recorder.orientation
            || node.settings.stream.orientation != s.stream.orientation
            || node.settings.compositing.orientation != s.compositing.orientation;
        node.settings = s;
        if orientation_changed {
            app.project.sync_composition_aspect(id);
        }
        app.changed();
    }

    // Eingänge
    if !n.kind.accepted_media().is_empty() {
        let inputs: Vec<(Uuid, Uuid, Media)> = app.project.connections.iter().filter(|c| c.to == id).map(|c| (c.id, c.from, c.media)).collect();
        section(ui, tr("Eingänge", "Inputs"), p, |ui| {
            if inputs.is_empty() {
                ui.label(egui::RichText::new(tr("Noch nichts verbunden", "Nothing connected yet")).color(p.secondary));
            }
            for (cid, from, media) in inputs {
                ui.horizontal(|ui| {
                    let (r, _) = ui.allocate_exact_size(Vec2::splat(10.0), egui::Sense::hover());
                    ui.painter().circle_filled(r.center(), 4.0, media_color(media));
                    ui.label(app.project.node(from).map(|n| n.name.clone()).unwrap_or_default());
                    ui.label(egui::RichText::new(media.label()).font(theme::regular(10.5)).color(p.secondary));
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        if ui.add(egui::Button::new(ph::MINUS_CIRCLE).frame(false)).clicked() {
                            app.project.disconnect(cid);
                            app.changed();
                        }
                    });
                });
            }
        });
    }
    ui.add_space(12.0);
    if ui.button(egui::RichText::new(tr("Node löschen", "Delete Node")).color(p.red)).clicked() {
        crate::canvas::delete_selection(app);
    }
    let _ = (Pos2::ZERO, Rect::NOTHING);
}

/// Position im 3×3-Raster (Mac: neun kleine Felder).
pub fn position_grid(ui: &mut egui::Ui, value: &mut OverlayPosition, p: &Palette) -> bool {
    let mut changed = false;
    ui.horizontal(|ui| {
        ui.label(tr("Position", "Position"));
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            let (rect, _) = ui.allocate_exact_size(Vec2::new(66.0, 42.0), egui::Sense::hover());
            ui.painter().rect_stroke(rect, 4.0, egui::Stroke::new(1.0_f32, p.primary(0.3)), egui::StrokeKind::Inside);
            for (i, pos) in OverlayPosition::GRID.iter().enumerate() {
                let cell = Rect::from_min_size(rect.min + Vec2::new(3.0 + (i % 3) as f32 * 20.0, 3.0 + (i / 3) as f32 * 12.0), Vec2::new(20.0, 12.0));
                let resp = ui.interact(cell, ui.id().with(("pos", i)), egui::Sense::click());
                let active = *pos == *value;
                let dot = Rect::from_center_size(cell.center(), Vec2::new(12.0, 6.0));
                ui.painter().rect_filled(dot, 1.5, if active { p.accent } else if resp.hovered() { p.primary(0.35) } else { p.primary(0.15) });
                if resp.clicked() && !active {
                    *value = *pos;
                    changed = true;
                }
            }
        });
    });
    changed
}

// ---------- Gemeinsame Felder (Live-Effekte und Clips im Schnitt) ----------

pub fn filter_fields(ui: &mut egui::Ui, f: &mut FilterEffectSettings) -> bool {
    let mut changed = false;
        let looks: Vec<(FilterLook, &str)> = vec![
            (FilterLook::Vivid, tr("Lebendig", "Vivid")),
            (FilterLook::VividWarm, tr("Lebendig warm", "Vivid Warm")),
            (FilterLook::VividCool, tr("Lebendig kühl", "Vivid Cool")),
            (FilterLook::Dramatic, tr("Dramatisch", "Dramatic")),
            (FilterLook::DramaticWarm, tr("Dramatisch warm", "Dramatic Warm")),
            (FilterLook::DramaticCool, tr("Dramatisch kühl", "Dramatic Cool")),
            (FilterLook::Golden, tr("Goldene Stunde", "Golden")),
            (FilterLook::Crisp, tr("Klar", "Crisp")),
            (FilterLook::Soft, tr("Weich", "Soft")),
            (FilterLook::Faded, tr("Verblasst", "Faded")),
            (FilterLook::Vintage, "Vintage"),
            (FilterLook::Chrome, "Chrome"),
            (FilterLook::Mono, "Mono"),
            (FilterLook::Silvertone, tr("Silber", "Silvertone")),
            (FilterLook::Noir, "Noir"),
        ];
        changed |= labeled(ui, "Look", |ui| combo(ui, "look", &mut f.look, &looks));
        changed |= labeled(ui, tr("Stärke", "Intensity"), |ui| ui.add(egui::Slider::new(&mut f.intensity, 0.0..=1.0).show_value(false)).changed());
    changed
}

/// The dialog for a logo's picture.
pub fn logo_request() -> crate::dialogs::Request {
    crate::dialogs::Request::file().title(tr("Bild für das Logo wählen", "Choose the picture for the logo")).filter(tr("Bilder", "Images"), &["png", "jpg", "jpeg"])
}

/// `choose`: "Choose …" was pressed – the caller opens the dialog for the picture (`logo_request`),
/// whose answer reaches the node or clip later.
pub fn logo_fields(ui: &mut egui::Ui, l: &mut LogoOverlaySettings, p: &Palette, choose: &mut bool) -> bool {
    let mut changed = false;
        let file = l.logo.clone().unwrap_or_else(|| tr("Kein Logo", "No logo").into());
        ui.horizontal(|ui| {
            ui.label(egui::RichText::new(file).font(theme::regular(11.0)).color(p.secondary));
            if ui.button(tr("Wählen …", "Choose …")).clicked() {
                *choose = true;
            }
        });
        changed |= position_grid(ui, &mut l.position, p);
        changed |= labeled(ui, tr("Größe", "Size"), |ui| ui.add(egui::Slider::new(&mut l.size, 0.05..=0.4).show_value(false)).changed());
        changed |= labeled(ui, tr("Deckkraft", "Opacity"), |ui| ui.add(egui::Slider::new(&mut l.opacity, 0.1..=1.0).show_value(false)).changed());
    changed
}

pub fn text_fields(ui: &mut egui::Ui, t: &mut TextOverlaySettings, p: &Palette) -> bool {
    let mut changed = false;
        ui.label(tr("Titel", "Title"));
        changed |= ui.add(egui::TextEdit::singleline(&mut t.title).desired_width(f32::INFINITY)).changed();
        ui.label(tr("Untertitel", "Subtitle"));
        changed |= ui.add(egui::TextEdit::singleline(&mut t.subtitle).desired_width(f32::INFINITY)).changed();
        changed |= labeled(ui, tr("Stil", "Style"), |ui| combo(ui, "tstyle", &mut t.style, &[(TextStyle::Bar, tr("Balken", "Bar")), (TextStyle::Box, tr("Kasten", "Box")), (TextStyle::Shadow, tr("Schatten", "Shadow"))]));
        changed |= labeled(ui, tr("Schrift", "Font"), |ui| {
            combo(ui, "tfont", &mut t.font, &[(TextFont::Standard, "Standard"), (TextFont::Rounded, tr("Rund", "Rounded")), (TextFont::Serif, "Serif"), (TextFont::Monospaced, "Mono")])
        });
        changed |= position_grid(ui, &mut t.position, p);
        changed |= labeled(ui, tr("Größe", "Size"), |ui| ui.add(egui::Slider::new(&mut t.size, 0.03..=0.12).show_value(false)).changed());
        ui.horizontal(|ui| {
            for (label, c) in [(tr("Text", "Text"), &mut t.text_color), (tr("Hintergrund", "Background"), &mut t.background_color), (tr("Akzent", "Accent"), &mut t.accent_color)] {
                let mut rgb = [c.red as f32, c.green as f32, c.blue as f32];
                if ui.color_edit_button_rgb(&mut rgb).changed() {
                    *c = Rgb::new(rgb[0] as f64, rgb[1] as f64, rgb[2] as f64);
                    changed = true;
                }
                ui.label(egui::RichText::new(label).font(theme::regular(10.5)));
            }
        });
    changed
}

pub fn background_fields(ui: &mut egui::Ui, b: &mut BackgroundEffectSettings, p: &Palette) -> bool {
    let mut changed = false;
        changed |= labeled(ui, tr("Hintergrund", "Background"), |ui| combo(ui, "bgmode", &mut b.mode, &[(BackgroundMode::Blur, tr("Weichzeichnen", "Blur")), (BackgroundMode::Picture, tr("Bild", "Picture"))]));
        if b.mode == BackgroundMode::Blur {
            changed |= labeled(ui, tr("Stärke", "Amount"), |ui| combo(ui, "blur", &mut b.blur, &[(BlurAmount::Light, tr("Leicht", "Light")), (BlurAmount::Medium, tr("Mittel", "Medium")), (BlurAmount::Strong, tr("Stark", "Strong"))]));
        } else {
            let names = [
                ("studio", tr("Studio", "Studio")),
                ("daylight", tr("Tageslicht", "Daylight")),
                ("slate", tr("Schiefer", "Slate")),
                ("cityLights", tr("Stadtlichter", "City Lights")),
                ("ocean", tr("Meer", "Ocean")),
                ("sunset", tr("Sonnenuntergang", "Sunset")),
                ("aurora", tr("Polarlicht", "Aurora")),
                ("forest", tr("Wald", "Forest")),
            ];
            ui.horizontal_wrapped(|ui| {
                for (id, label) in names {
                    if ui.selectable_label(b.picture == id, label).clicked() && b.picture != id {
                        b.picture = id.to_string();
                        changed = true;
                    }
                }
            });
        }
        ui.label(egui::RichText::new(tr("Personen werden auf dem Rechner erkannt (MediaPipe-Modell, CPU).", "People are detected on this computer (MediaPipe model, CPU).")).font(theme::regular(10.5)).color(p.secondary));
    changed
}
