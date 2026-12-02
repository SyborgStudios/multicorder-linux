//! "Check Sync …" (Mac: `UI/Sync/SyncCheckSheet.swift` and the flashing overlay of
//! `Sync/SyncCheck.swift`): measures how far a camera's picture and a microphone's sound are apart
//! and offers to set the microphone's audio delay. Optional – recording never asks for it.
//!
//! While it measures, every screen is covered by a dark surface that flashes white, and the
//! desktop says when each flash was really on screen (`flash_overlay`). Where that is not to be
//! had (X11), the main window flashes where it is.

use crate::app::App;
use crate::flash_overlay::FlashOverlay;
use crate::theme::{self, Palette};
use eframe::egui::{self, Color32};
use egui_phosphor::regular as ph;
use mc_engine::live_sync::{MeasuredOffsets, Phase, Signals, SyncCheck, FLASH_COUNT, FLASH_LENGTH};
use mc_engine::sync_analysis::{SyncCheckFailure, SyncCheckOutcome, SyncMeasurement};
use mc_model::i18n::tr;
use mc_model::{Media, NodeKind, Uuid};

/// The open "Check Sync" dialog.
pub struct SyncCheckUi {
    pub camera: Option<Uuid>,
    pub microphone: Option<Uuid>,
    check: Option<SyncCheck>,
    /// What flashes while the check runs
    flashes: Option<Flashes>,
    /// The result was printed (a script is running)
    printed: bool,
    /// How the last check flashed, for a script to read
    flashed: String,
}

impl SyncCheckUi {
    pub fn is_running(&self) -> bool {
        self.check.as_ref().is_some_and(|c| c.is_running())
    }
}

enum Flashes {
    /// Dark surfaces of their own over every screen; `true` once they know when to flash
    Screens(FlashOverlay, bool),
    /// The main window where it is: nothing covers the screens here, and nobody says when a
    /// picture was shown
    Window,
}

/// Without the desktop's word: a picture is on screen about one and a half refreshes of a 60 Hz
/// screen after it is drawn.
const USUAL_LATENCY: f64 = 0.025;

impl App {
    /// Opens "Check Sync …", with the camera and microphone that belong together picked: the
    /// node it was opened from and a partner that goes into the same output.
    pub fn check_sync(&mut self, from: Option<Uuid>) {
        let p = &self.project;
        let of_kind = |kind: NodeKind| p.nodes.iter().filter(|n| n.kind == kind).map(|n| n.id).collect::<Vec<_>>();
        let (cameras, microphones) = (of_kind(NodeKind::Camera), of_kind(NodeKind::Microphone));
        let together = |a: Uuid, b: Uuid| {
            p.nodes.iter().filter(|n| n.kind.has_program()).any(|output| {
                let inputs: Vec<Uuid> = p.inputs(output.id, Media::Video).into_iter().chain(p.inputs(output.id, Media::Audio)).collect();
                inputs.contains(&a) && inputs.contains(&b)
            })
        };
        let mut camera = from.filter(|id| cameras.contains(id));
        let mut microphone = from.filter(|id| microphones.contains(id));
        match (camera, microphone) {
            (None, Some(m)) => camera = cameras.iter().copied().find(|c| together(*c, m)),
            (Some(c), None) => microphone = microphones.iter().copied().find(|m| together(c, *m)),
            (None, None) => {
                if let Some((c, m)) = cameras.iter().find_map(|c| microphones.iter().find(|m| together(*c, **m)).map(|m| (*c, *m))) {
                    (camera, microphone) = (Some(c), Some(m));
                }
            }
            _ => {}
        }
        self.sync = Some(SyncCheckUi {
            camera: camera.or(cameras.first().copied()),
            microphone: microphone.or(microphones.first().copied()),
            check: None,
            flashes: None,
            printed: false,
            flashed: String::new(),
        });
    }

    /// Why the check can't start right now.
    fn sync_problem(&self) -> Option<String> {
        let sync = self.sync.as_ref()?;
        let Some(camera) = sync.camera.and_then(|id| self.project.node(id)) else {
            return Some(tr("Zieh zuerst eine Kamera auf die Arbeitsfläche.", "Add a camera to the canvas first.").into());
        };
        let Some(microphone) = sync.microphone.and_then(|id| self.project.node(id)) else {
            return Some(tr("Zieh zuerst ein Mikrofon auf die Arbeitsfläche.", "Add a microphone to the canvas first.").into());
        };
        if self.engine.is_recording() {
            return Some(tr("Stoppe zuerst die Aufnahme – die Blitze wären sonst darin.", "Stop the recording first – the flashes would end up in it.").into());
        }
        for node in [camera, microphone] {
            if node.is_switched_off_source() {
                return Some(tr("{} ist ausgeschaltet.", "{} is switched off.").replace("{}", &node.name));
            }
            if self.engine.status(node.id) != Some(mc_engine::sources::SourceStatus::Running) {
                return Some(tr("{} läuft nicht.", "{} isn't running.").replace("{}", &node.name));
            }
        }
        None
    }

    /// "Start Check": the screens go dark and the engine starts measuring.
    pub fn start_sync_check(&mut self, frame: &eframe::Frame) {
        if self.sync_problem().is_some() {
            return;
        }
        let Some(sync) = self.sync.as_mut() else { return };
        let (Some(camera), Some(microphone)) = (sync.camera, sync.microphone) else { return };
        // (the last check's surfaces, if any, are gone before the new ones come)
        sync.flashes = None;
        let Some(check) = self.engine.start_sync_check(Some(camera), microphone, Signals::ScreenAndSpeaker, &[]) else { return };
        sync.flashes = Some(match FlashOverlay::open(frame) {
            Some(overlay) => Flashes::Screens(overlay, false),
            None => Flashes::Window,
        });
        sync.check = Some(check);
        sync.printed = false;
    }

    /// Stop measuring: back to the dialog as it was before "Start Check".
    fn cancel_sync_check(&mut self) {
        if let Some(sync) = self.sync.as_mut() {
            sync.flashes = None;
            sync.check = None;
        }
    }

    /// Once per frame while a check runs: tell the flashes when they are due and the check when
    /// they were on screen. True if the main window itself is the flash right now – nothing else
    /// of it is drawn then.
    pub(crate) fn sync_overlay(&mut self, ctx: &egui::Context) -> bool {
        let Some(sync) = self.sync.as_mut() else { return false };
        let Some(check) = sync.check.as_ref() else { return false };
        let done = match check.phase() {
            Phase::Running(done) => done,
            Phase::Finished(_) => {
                // The screens come back; what a script gets to know about how it went
                match sync.flashes.take() {
                    Some(Flashes::Screens(overlay, _)) => {
                        let (screens, handed, reported) = overlay.counts();
                        sync.flashed = format!("{screens} screen(s) covered, {handed} pictures handed to the desktop, {reported} of them reported on screen");
                    }
                    Some(Flashes::Window) => sync.flashed = "the window flashed where it is, screen times assumed".into(),
                    None => {}
                }
                return false;
            }
        };
        let escape = ctx.input(|i| i.key_pressed(egui::Key::Escape));
        match sync.flashes.as_mut() {
            Some(Flashes::Screens(overlay, told)) => {
                let events = check.events();
                if !*told && !events.is_empty() {
                    overlay.set_flashes(events);
                    *told = true;
                }
                for (index, time) in overlay.take_shown() {
                    check.flash_shown(index, time);
                }
                if escape || overlay.cancelled() {
                    self.cancel_sync_check();
                }
                // The dialog counts along underneath
                ctx.request_repaint_after(std::time::Duration::from_millis(100));
                false
            }
            Some(Flashes::Window) => {
                if escape {
                    self.cancel_sync_check();
                    return false;
                }
                let on_screen = mc_engine::clock::now() + USUAL_LATENCY;
                let lit = check.events().iter().position(|flash| on_screen >= flash - 0.008 && on_screen < flash + FLASH_LENGTH);
                if let Some(index) = lit {
                    check.flash_shown(index, on_screen);
                }
                let fill = if lit.is_some() { Color32::WHITE } else { Color32::BLACK };
                egui::CentralPanel::default().frame(egui::Frame::new().fill(fill)).show(ctx, |ui| {
                    if lit.is_none() {
                        let text = if done < FLASH_COUNT {
                            tr("Schau in die Kamera – {a} von {b}", "Look at the camera – {a} of {b}").replace("{a}", &(done + 1).to_string()).replace("{b}", &FLASH_COUNT.to_string())
                        } else {
                            tr("Fertig", "Done").to_string()
                        };
                        ui.painter().text(ui.max_rect().center(), egui::Align2::CENTER_CENTER, text, theme::semibold(26.0), Color32::from_gray(128));
                    }
                });
                ctx.set_cursor_icon(egui::CursorIcon::None);
                ctx.request_repaint();
                true
            }
            None => false,
        }
    }

    /// Sets the audio delay on every node of this microphone and remembers it for the device.
    fn apply_sync(&mut self, milliseconds: f64) {
        let Some(microphone) = self.sync.as_ref().and_then(|s| s.microphone).and_then(|id| self.project.node(id)) else { return };
        let (id, name, device) = (microphone.id, microphone.name.clone(), microphone.settings.microphone.device.as_ref().map(|d| d.id.clone()));
        for node in self.project.nodes.iter_mut().filter(|n| n.kind == NodeKind::Microphone) {
            if node.id == id || (device.is_some() && node.settings.microphone.device.as_ref().map(|d| &d.id) == device.as_ref()) {
                node.settings.microphone.sync_offset_ms = milliseconds;
            }
        }
        // (A node that is no microphone – a script may measure other sources – has no delay to set.)
        if let Some(node) = self.project.node_mut(id).filter(|n| n.kind == NodeKind::SystemAudio) {
            node.settings.system_audio.sync_offset_ms = milliseconds;
        }
        if let Some(device) = device.filter(|_| !self.is_demo()) {
            MeasuredOffsets::standard().remember(milliseconds, &device);
        }
        self.changed();
        self.toast(tr("Audio-Verzögerung von {name}: {n} ms.", "Audio delay of {name}: {n} ms.").replace("{name}", &name).replace("{n}", &format!("{milliseconds:.0}")));
        self.sync = None;
    }

    /// The audio delay the checked microphone has now.
    fn sync_current_delay(&self) -> f64 {
        match self.sync.as_ref().and_then(|s| s.microphone).and_then(|id| self.project.node(id)) {
            Some(n) if n.kind == NodeKind::SystemAudio => n.settings.system_audio.sync_offset_ms,
            Some(n) => n.settings.microphone.sync_offset_ms,
            None => 0.0,
        }
    }

    /// What a script gets to read of a finished check.
    fn print_sync_result(&mut self) {
        let Some(sync) = self.sync.as_mut().filter(|s| !s.printed) else { return };
        let Some(check) = sync.check.as_ref() else { return };
        let Phase::Finished(outcome) = check.phase() else { return };
        // `sync_overlay` takes the flashing surfaces down when it sees the check finished, and notes
        // how it flashed. A check that finished after that looked, in this very frame, has them
        // still: its result is printed with the next frame, when that is known. (Seen once in
        // some dozen runs: the line about the screens came out empty.)
        if sync.flashes.is_some() {
            return;
        }
        sync.printed = true;
        if self.script.is_none() {
            return;
        }
        let details = check.details();
        let list = |values: &[Option<f64>]| values.iter().map(|v| v.map_or("–".to_string(), |v| format!("{:+.1}", v * 1000.0))).collect::<Vec<_>>().join(" ");
        println!("sync: on screen after it was due, ms: {}", list(&details.screen_delays));
        println!("sync: picture ms: {}", list(&details.picture_delays));
        println!("sync: sound ms: {}", list(&details.sound_delays));
        println!("sync: clicks on {}, {} pictures looked at", check.speaker.as_ref().map_or("no output", |d| d.name.as_str()), details.luma.len());
        println!("sync: {}", sync.flashed);
        match outcome {
            SyncCheckOutcome::Measured(m) => println!("sync: sound behind picture {:+.1} ms, spread {:.1} ms, {} flashes", m.sound_behind_picture * 1000.0, m.spread * 1000.0, m.count),
            SyncCheckOutcome::Failed(f) => println!("sync: FAILED {f:?}{}", details.problem.map(|p| format!(" ({p})")).unwrap_or_default()),
        }
    }

    /// The dialog: what the check does and with what, then its result.
    pub(crate) fn sync_dialog(&mut self, ctx: &egui::Context, frame: &eframe::Frame, p: &Palette) {
        if self.sync.is_none() {
            return;
        }
        self.print_sync_result();
        let phase = self.sync.as_ref().and_then(|s| s.check.as_ref()).map(|c| c.phase());
        let mut action = None;
        let style = egui::Frame::popup(&ctx.style()).fill(p.window).inner_margin(20.0).corner_radius(12.0);
        let modal = egui::Modal::new(egui::Id::new("sync-check")).frame(style).show(ctx, |ui| {
            ui.set_width(440.0);
            ui.horizontal(|ui| {
                let (tile, _) = ui.allocate_exact_size(egui::Vec2::splat(30.0), egui::Sense::hover());
                ui.painter().rect_filled(tile, 8.0, p.accent);
                ui.painter().text(tile.center(), egui::Align2::CENTER_CENTER, ph::METRONOME, theme::regular(17.0), Color32::WHITE);
                ui.label(egui::RichText::new(tr("Sync prüfen", "Check Sync")).font(theme::semibold(16.0)));
            });
            ui.add_space(10.0);
            match phase {
                Some(Phase::Finished(SyncCheckOutcome::Measured(m))) => action = self.sync_measured(ui, &m, p),
                Some(Phase::Finished(SyncCheckOutcome::Failed(f))) => action = self.sync_failed(ui, f, p),
                // (seen where the dark surfaces leave a screen free, or do not come up)
                Some(Phase::Running(done)) => {
                    let text = tr("Schau auf den Bildschirm – Blitz {a} von {b}.", "Look at the screen – flash {a} of {b}.").replace("{a}", &(done + 1).min(FLASH_COUNT).to_string()).replace("{b}", &FLASH_COUNT.to_string());
                    note(ui, &text, p.text);
                    ui.add(egui::ProgressBar::new(done as f32 / FLASH_COUNT as f32));
                    ui.add_space(8.0);
                    ui.separator();
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        if ui.button(tr("Abbrechen", "Cancel")).clicked() {
                            action = Some(Action::Cancel);
                        }
                    });
                }
                None => action = self.sync_setup(ui, p),
            }
        });
        if modal.should_close() && action.is_none() {
            action = Some(Action::Close);
        }
        match action {
            Some(Action::Close) => self.sync = None,
            Some(Action::Cancel) => self.cancel_sync_check(),
            Some(Action::Start) => self.start_sync_check(frame),
            Some(Action::Apply(ms)) => self.apply_sync(ms),
            None => {}
        }
    }

    fn sync_setup(&mut self, ui: &mut egui::Ui, p: &Palette) -> Option<Action> {
        let mut action = None;
        note(ui, tr(
            "Misst, wie weit Bild einer Kamera und Ton eines Mikrofons auseinanderliegen. Deine Bildschirme werden etwa zehn Sekunden dunkel und blitzen sechsmal weiß, während die Lautsprecher klicken: Die Kamera sieht das Licht auf deinem Gesicht, das Mikrofon hört den Klick. Esc bricht ab.",
            "Measures how far apart a camera's picture and a microphone's sound are. Your screens turn dark for about ten seconds and flash white six times while your speakers click: the camera sees the light on your face, the microphone hears the click. Esc stops it.",
        ), p.secondary);
        ui.add_space(10.0);
        let nodes = |kind: NodeKind| self.project.nodes.iter().filter(|n| n.kind == kind).map(|n| (n.id, n.name.clone())).collect::<Vec<_>>();
        let (cameras, microphones) = (nodes(NodeKind::Camera), nodes(NodeKind::Microphone));
        let name = |id: Option<Uuid>| id.and_then(|id| self.project.node(id)).map_or("–".to_string(), |n| n.name.clone());
        let (camera_name, microphone_name) = (name(self.sync.as_ref()?.camera), name(self.sync.as_ref()?.microphone));
        let sync = self.sync.as_mut()?;
        egui::Grid::new("sync-subjects").num_columns(2).spacing([12.0, 8.0]).show(ui, |ui| {
            for (label, id, chosen, name, list) in [
                (tr("Kamera", "Camera"), "sync-camera", &mut sync.camera, camera_name, cameras),
                (tr("Mikrofon", "Microphone"), "sync-microphone", &mut sync.microphone, microphone_name, microphones),
            ] {
                ui.label(egui::RichText::new(label).color(p.secondary));
                egui::ComboBox::from_id_salt(id).selected_text(name).width(240.0).show_ui(ui, |ui| {
                    for (node, name) in list {
                        ui.selectable_value(chosen, Some(node), name);
                    }
                });
                ui.end_row();
            }
        });
        ui.add_space(10.0);
        let speaker = mc_engine::devices::click_speaker().map(|d| d.name);
        let volume = match &speaker {
            Some(name) => tr("Dreh die Lautstärke etwas auf – die Klicks kommen aus „{}“.", "Turn the volume up a little – the clicks come from “{}”.").replace("{}", name),
            None => tr("Dreh die Lautstärke etwas auf.", "Turn the volume up a little.").to_string(),
        };
        for (icon, text) in [
            (ph::USER_SQUARE, tr("Setz dich vor den Bildschirm, mit dem Gesicht zur Kamera.", "Sit in front of the screen, facing the camera.").to_string()),
            (ph::SPEAKER_HIGH, volume),
            (ph::CLOCK, tr("Dauert etwa zehn Sekunden.", "Takes about ten seconds.").to_string()),
        ] {
            ui.horizontal_wrapped(|ui| {
                ui.label(egui::RichText::new(icon).color(p.accent));
                ui.label(egui::RichText::new(text).font(theme::regular(12.5)));
            });
        }
        let problem = self.sync_problem();
        if let Some(problem) = &problem {
            ui.add_space(8.0);
            warning(ui, problem, p);
        }
        ui.add_space(8.0);
        ui.separator();
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            let start = egui::Button::new(egui::RichText::new(tr("Messung starten", "Start Check")).color(Color32::WHITE)).fill(p.accent);
            if ui.add_enabled(problem.is_none(), start).clicked() {
                action = Some(Action::Start);
            }
            if ui.button(tr("Abbrechen", "Cancel")).clicked() {
                action = Some(Action::Close);
            }
        });
        action
    }

    fn sync_measured(&mut self, ui: &mut egui::Ui, m: &SyncMeasurement, p: &Palette) -> Option<Action> {
        let mut action = None;
        let milliseconds = (m.sound_behind_picture.abs() * 1000.0).round() as i64;
        let current = self.sync_current_delay();
        let corrected = m.corrected_audio_delay(current);
        let microphone = self.sync.as_ref()?.microphone.and_then(|id| self.project.node(id)).map(|n| n.name.clone());
        if m.is_in_sync() {
            ui.label(egui::RichText::new(format!("{}  {}", ph::CHECK_CIRCLE, tr("Bild und Ton sind synchron.", "Picture and sound are in sync."))).font(theme::semibold(14.0)).color(p.green));
            note(ui, &tr("Sie liegen {} ms auseinander – weniger als ein Bild.", "They are {} ms apart – less than one frame.").replace("{}", &milliseconds.to_string()), p.secondary);
        } else {
            let text = if m.sound_behind_picture > 0.0 { tr("Der Ton kommt {} ms nach dem Bild.", "The sound comes {} ms after the picture.") } else { tr("Der Ton kommt {} ms vor dem Bild.", "The sound comes {} ms before the picture.") };
            ui.label(egui::RichText::new(text.replace("{}", &milliseconds.to_string())).font(theme::semibold(14.0)));
            if let Some(name) = &microphone {
                note(
                    ui,
                    &tr("Wenn du die Audio-Verzögerung von {name} von {a} ms auf {b} ms stellst, passen sie zusammen.", "Setting the audio delay of {name} from {a} ms to {b} ms puts them together.")
                        .replace("{name}", name)
                        .replace("{a}", &format!("{current:.0}"))
                        .replace("{b}", &format!("{corrected:.0}")),
                    p.secondary,
                );
            }
        }
        ui.add_space(6.0);
        // There is no camera and microphone here that are known to be in sync, to compare with
        // (the Mac has its built-in pair): say what that leaves open.
        let basis = tr(
            "Gemessen bei {a} von {b} Blitzen. Bildschirm und Lautsprecher haben eigene Verzögerungen, die niemand meldet – sie können das Ergebnis um einige Dutzend Millisekunden verschieben.",
            "Measured on {a} of {b} flashes. Screens and speakers add delays of their own that nobody reports – they can shift the result by a few dozen milliseconds.",
        );
        ui.label(egui::RichText::new(basis.replace("{a}", &m.count.to_string()).replace("{b}", &FLASH_COUNT.to_string())).font(theme::regular(11.0)).color(p.secondary));
        if !m.is_steady() {
            ui.add_space(6.0);
            warning(ui, &tr("Die Blitze schwankten um bis zu {} ms – miss nochmal für einen ruhigeren Wert.", "The flashes varied by up to {} ms – check again for a steadier value.").replace("{}", &format!("{:.0}", m.spread * 1000.0)), p);
        }
        ui.add_space(8.0);
        ui.separator();
        ui.horizontal(|ui| {
            if ui.button(tr("Nochmal messen", "Check Again")).clicked() {
                action = Some(Action::Start);
            }
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                if m.is_in_sync() || corrected == current || microphone.is_none() {
                    if ui.add(egui::Button::new(egui::RichText::new(tr("Fertig", "Done")).color(Color32::WHITE)).fill(p.accent)).clicked() {
                        action = Some(Action::Close);
                    }
                } else {
                    if ui.add(egui::Button::new(egui::RichText::new(tr("Übernehmen", "Apply")).color(Color32::WHITE)).fill(p.accent)).clicked() {
                        action = Some(Action::Apply(corrected));
                    }
                    if ui.button(tr("Schließen", "Close")).clicked() {
                        action = Some(Action::Close);
                    }
                }
            });
        });
        action
    }

    fn sync_failed(&mut self, ui: &mut egui::Ui, failure: SyncCheckFailure, p: &Palette) -> Option<Action> {
        let mut action = None;
        let check = self.sync.as_ref()?.check.as_ref()?;
        let speaker = check.speaker.as_ref().map(|d| d.name.clone());
        let mut message = match failure {
            SyncCheckFailure::NoPicture => tr(
                "Die Kamera hat die Blitze nicht gesehen. Schau zum Bildschirm, die Kamera auf dich gerichtet – in einem sehr hellen Raum hilft es, das Licht zu dimmen.",
                "The camera didn't see the flashes. Face the screen with the camera on you – in a very bright room it helps to dim the lights.",
            )
            .to_string(),
            SyncCheckFailure::NoSound => match &speaker {
                Some(name) => tr(
                    "Das Mikrofon hat die Klicks nicht gehört. Sie kamen aus „{}“ – dreh die Lautstärke auf und prüfe, ob dort Lautsprecher angeschlossen und nicht stummgeschaltet sind.",
                    "The microphone didn't hear the clicks. They came from “{}” – turn the volume up and check that speakers are connected there and not muted.",
                )
                .replace("{}", name),
                None => tr("Das Mikrofon hat die Klicks nicht gehört. Dreh die Lautstärke auf und prüfe, ob die Lautsprecher stummgeschaltet sind.", "The microphone didn't hear the clicks. Turn the volume up and check that the speakers aren't muted.").to_string(),
            },
            SyncCheckFailure::Neither => tr("Weder die Blitze noch die Klicks kamen an. Schau zum Bildschirm, dreh die Lautstärke auf und versuch es nochmal.", "Neither the flashes nor the clicks came through. Face the screen, turn the volume up and try again.").to_string(),
            SyncCheckFailure::TooFew => tr("Zu wenige Blitze kamen bei beiden an. Bitte versuch es nochmal.", "Too few flashes came through on both sides. Please try again.").to_string(),
        };
        if let Some(problem) = check.details().problem {
            message = format!("{message}\n{}: {problem}", tr("Die Tonausgabe ließ sich nicht öffnen", "The sound output could not be opened"));
        }
        warning(ui, &message, p);
        ui.add_space(8.0);
        ui.separator();
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            if ui.add(egui::Button::new(egui::RichText::new(tr("Nochmal messen", "Check Again")).color(Color32::WHITE)).fill(p.accent)).clicked() {
                action = Some(Action::Start);
            }
            if ui.button(tr("Schließen", "Close")).clicked() {
                action = Some(Action::Close);
            }
        });
        action
    }
}

enum Action {
    Close,
    /// Stop a running check
    Cancel,
    Start,
    Apply(f64),
}

fn note(ui: &mut egui::Ui, text: &str, color: Color32) {
    ui.label(egui::RichText::new(text).font(theme::regular(12.5)).color(color));
}

fn warning(ui: &mut egui::Ui, text: &str, p: &Palette) {
    ui.horizontal_wrapped(|ui| {
        ui.label(egui::RichText::new(ph::WARNING).color(p.orange));
        ui.label(egui::RichText::new(text).font(theme::regular(12.5)).color(p.orange));
    });
}
