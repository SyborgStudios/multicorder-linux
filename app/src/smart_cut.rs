//! Smart Cut live (Mac: `App/SmartCut.swift`): was am Rechner passiert – das aufgenommene
//! Fenster, in dem gearbeitet wird, und wer spricht. Smart Cut ordnet Ausgaben danach an; während
//! der Aufnahme wird es für den Schnitt mitgeschrieben.
//!
//! Who speaks: a guest by their own sound, a camera by the microphone linked to it (several
//! people in one room: every microphone hears the others too, so the monitor tracks a leading
//! voice – smoothed levels, and another voice only takes over when it is clearly louder), the
//! other cameras by the rest of the output's sound.
//!
//! Linux: which window is in use is inferred from which captured window is changing while
//! somebody is at keyboard or mouse (see `ActivityMonitor::follow_windows`) – Wayland tells a
//! program neither which window has the focus nor which window a capture shows.

use crate::app::App;
use mc_engine::meters::{to_db, MeterKey};
use mc_model::composition::LayoutPreset;
use mc_model::smart_cut::{lead, SmartCutChoice, Span, TakeActivity, LEAD_MARGIN};
use mc_model::{Media, NodeKind, Project, Uuid};
use std::collections::{HashMap, HashSet};
use std::time::Instant;

/// Sprache beginnt über diesem Pegel und endet nach einer Weile unter dem unteren.
const SPEECH_ON: f64 = -40.0;
const SPEECH_OFF: f64 = -46.0;
/// The levels that tell who is louder are smoothed over about this long (in power): syllables
/// and short peaks don't decide.
const LEVEL_SMOOTHING: f64 = 0.5;
/// Eingabepausen kürzer als das werden nicht mitgeschrieben.
const IDLE_THRESHOLD: f64 = 4.0;

/// A window counts as "worked in" once it changed this much lately (pictures, fading over
/// `WINDOW_MEMORY` seconds).
const WINDOW_ACTIVITY: f64 = 3.0;
const WINDOW_MEMORY: f64 = 1.5;
/// Input older than this: nobody is working in any window right now.
const AT_WORK: f64 = 2.0;

#[derive(Default)]
pub struct ActivityMonitor {
    /// Die Fensteraufnahme, deren Fenster benutzt wird – oder zuletzt benutzt wurde (ein
    /// Wechsel in ein nicht aufgenommenes Programm, etwa Multicorder selbst, behält es).
    pub active_window_node: Option<Uuid>,
    /// Tonquellen, die gerade sprechen
    pub speaking: HashSet<Uuid>,
    /// Of the voices (people's own sounds: linked microphones, guests), the one clearly speaking
    pub leading_voice: Option<Uuid>,
    /// Smoothed levels (dB) of the sounds, to tell who is louder
    levels: HashMap<Uuid, f64>,
    listened_at: Option<f64>,
    loud_since: HashMap<Uuid, f64>,
    quiet_since: HashMap<Uuid, f64>,
    /// Pictures each captured window had delivered at the last look
    window_frames: HashMap<Uuid, u64>,
    /// How much each window changed lately
    window_activity: HashMap<Uuid, f64>,
    windows_seen_at: Option<f64>,
}

impl ActivityMonitor {
    /// Which captured window is being worked in. The desktop does not tell which window a capture
    /// shows, nor which window has the keyboard – but a window only delivers pictures while
    /// something in it changes. So: while somebody is typing or moving the mouse, the window that
    /// changes most is the one in use. It has to be clearly busier than the current one to take
    /// over (a blinking cursor elsewhere must not flip the picture).
    fn follow_windows(&mut self, captured: &HashMap<Uuid, u64>, at_work: bool, now: f64) {
        let dt = self.windows_seen_at.map(|t| (now - t).clamp(0.0, 5.0)).unwrap_or(0.0);
        self.windows_seen_at = Some(now);
        let fade = (-dt / WINDOW_MEMORY).exp();
        self.window_frames.retain(|id, _| captured.contains_key(id));
        self.window_activity.retain(|id, _| captured.contains_key(id));
        for (id, frames) in captured {
            // A window seen for the first time has no history: its pictures so far do not count
            let before = self.window_frames.insert(*id, *frames).unwrap_or(*frames);
            let activity = self.window_activity.entry(*id).or_insert(0.0);
            *activity = *activity * fade + frames.saturating_sub(before) as f64;
        }
        if self.active_window_node.is_some_and(|n| !captured.contains_key(&n)) {
            self.active_window_node = None;
        }
        if !at_work {
            return;
        }
        let busiest = self.window_activity.iter().max_by(|a, b| a.1.total_cmp(b.1)).map(|(id, a)| (*id, *a));
        if let Some((id, activity)) = busiest {
            let current = self.active_window_node.and_then(|c| self.window_activity.get(&c).copied());
            let takes_over = match current {
                None => true,
                Some(c) => activity > c * 2.0 + WINDOW_ACTIVITY,
            };
            if activity >= WINDOW_ACTIVITY && Some(id) != self.active_window_node && takes_over {
                self.active_window_node = Some(id);
            }
        }
    }

    /// `sounds`: what the outputs hear; `voices`: the sounds that are a person's own.
    fn update(&mut self, captured: &HashMap<Uuid, u64>, sounds: &HashSet<Uuid>, voices: &HashSet<Uuid>, level: impl Fn(Uuid) -> f64, now: f64) {
        self.follow_windows(captured, seconds_since_input() < AT_WORK, now);
        let all: HashSet<Uuid> = sounds.union(voices).copied().collect();
        self.listen(&all, voices, level, now);
    }

    /// Who speaks, from the sounds' levels (`level`: dB now).
    fn listen(&mut self, sounds: &HashSet<Uuid>, voices: &HashSet<Uuid>, level: impl Fn(Uuid) -> f64, now: f64) {
        let elapsed = self.listened_at.map(|t| (now - t).clamp(0.0, 1.0)).unwrap_or(1.0);
        self.listened_at = Some(now);
        let weight = (elapsed / LEVEL_SMOOTHING).min(1.0);
        for id in sounds {
            let power = 10f64.powf(level(*id).max(-120.0) / 10.0);
            let smoothed = self.levels.get(id).map(|l| 10f64.powf(l / 10.0)).unwrap_or(power);
            self.levels.insert(*id, 10.0 * (smoothed + (power - smoothed) * weight).max(1e-12).log10());
        }
        self.levels.retain(|id, _| sounds.contains(id));
        for id in sounds {
            let level = level(*id);
            if level > SPEECH_ON {
                self.quiet_since.remove(id);
                let since = *self.loud_since.entry(*id).or_insert(now);
                if now - since >= 0.15 {
                    self.speaking.insert(*id);
                }
            } else if level < SPEECH_OFF {
                self.loud_since.remove(id);
                let since = *self.quiet_since.entry(*id).or_insert(now);
                if now - since >= 0.7 {
                    self.speaking.remove(id);
                }
            }
        }
        self.speaking.retain(|s| sounds.contains(s));
        let talking: HashMap<Uuid, f64> = voices.iter().filter(|v| self.speaking.contains(v)).map(|v| (*v, self.levels.get(v).copied().unwrap_or(-120.0))).collect();
        self.leading_voice = lead(self.leading_voice, &talking, LEAD_MARGIN);
    }

    /// The smoothed level of a sound in dB (`None`: not listened to).
    pub fn level(&self, id: Uuid) -> Option<f64> {
        self.levels.get(&id).copied()
    }
}

/// Sekunden seit der letzten Tastatur- oder Mauseingabe irgendwo.
pub fn seconds_since_input() -> f64 {
    crate::idle::seconds_since_input()
}

/// Schreibt die Aktivität eines Takes mit, während er aufgenommen wird, und legt sie zum Projekt,
/// wenn er endet.
#[derive(Default)]
pub struct TakeLogger {
    activity: Option<TakeActivity>,
    open_window: Option<(Uuid, f64)>,
    open_speech: HashMap<Uuid, f64>,
    open_lead: Option<(Uuid, f64)>,
    open_idle: Option<f64>,
    last_time: f64,
}

impl TakeLogger {
    pub fn is_logging(&self) -> bool {
        self.activity.is_some()
    }

    /// `take`: die laufende Aufnahme mit ihrer Zeit (None in der Pause: die Uhr des Takes steht).
    fn tick(&mut self, project: &mut Project, take: Option<(Uuid, Option<f64>)>, monitor: &ActivityMonitor, discarded: bool) {
        let Some((take_id, time)) = take else {
            if self.activity.is_some() {
                self.finish(project, discarded);
            }
            return;
        };
        if self.activity.as_ref().map(|a| a.take_id) != Some(take_id) {
            if self.activity.is_some() {
                self.finish(project, false);
            }
            self.begin(take_id, project);
        }
        self.note_outputs(project);
        let Some(now) = time else { return };
        self.last_time = now;
        if monitor.active_window_node != self.open_window.map(|w| w.0) {
            self.close_window(now);
            if let Some(w) = monitor.active_window_node {
                self.open_window = Some((w, now));
            }
        }
        for id in &monitor.speaking {
            self.open_speech.entry(*id).or_insert(now);
        }
        let ended: Vec<(Uuid, f64)> = self.open_speech.iter().filter(|(id, _)| !monitor.speaking.contains(id)).map(|(id, s)| (*id, *s)).collect();
        for (id, start) in ended {
            if let Some(a) = &mut self.activity {
                a.speech.push(Span { source: id, start, end: now });
            }
            self.open_speech.remove(&id);
        }
        if monitor.leading_voice != self.open_lead.map(|l| l.0) {
            self.close_lead(now);
            if let Some(voice) = monitor.leading_voice {
                self.open_lead = Some((voice, now));
            }
        }
        let since_input = seconds_since_input();
        if since_input >= IDLE_THRESHOLD {
            if self.open_idle.is_none() {
                self.open_idle = Some((now - since_input).max(0.0));
            }
        } else if let Some(start) = self.open_idle.take() {
            if let Some(a) = &mut self.activity {
                a.idle.push(Span { source: take_id, start, end: now });
            }
        }
    }

    fn begin(&mut self, take_id: Uuid, project: &Project) {
        self.activity = Some(TakeActivity::new(take_id));
        self.note_outputs(project);
        self.open_window = None;
        self.open_lead = None;
        self.open_speech.clear();
        self.open_idle = None;
        self.last_time = 0.0;
    }

    /// What each file output records – also one that is added or wired up while the take is
    /// running (it joins the take with a file of its own). What an output once recorded stays in
    /// the log, also when it is unplugged or the output is deleted: its file stays with the take.
    fn note_outputs(&mut self, project: &Project) {
        let Some(a) = &mut self.activity else { return };
        for output in project.nodes.iter().filter(|n| n.kind == NodeKind::FileRecorder) {
            let pictures: Vec<Uuid> = project.inputs(output.id, Media::Video).into_iter().map(|i| project.picture_source(i)).collect();
            let sounds = project.inputs(output.id, Media::Audio);
            let known_pictures = a.pictures.get(&output.id).cloned();
            let known_sounds = a.sounds.get(&output.id).cloned().unwrap_or_default();
            let new_pictures: Vec<Uuid> = pictures.iter().copied().filter(|p| !known_pictures.as_ref().is_some_and(|k| k.contains(p))).collect();
            let new_sounds: Vec<Uuid> = sounds.iter().copied().filter(|s| !known_sounds.contains(s)).collect();
            if known_pictures.is_some() && new_pictures.is_empty() && new_sounds.is_empty() {
                continue;
            }
            for p in &new_pictures {
                if project.shows_content(*p) && !a.content.contains(p) {
                    a.content.push(*p);
                }
                if let Some(voice) = project.voice(*p) {
                    a.voices.insert(*p, voice);
                }
            }
            for id in new_pictures.iter().chain(&new_sounds) {
                if let Some(n) = project.node(*id) {
                    a.names.insert(*id, n.name.clone());
                }
            }
            a.pictures.entry(output.id).or_default().extend(new_pictures);
            a.sounds.entry(output.id).or_default().extend(new_sounds);
        }
    }

    fn close_window(&mut self, time: f64) {
        if let (Some((source, start)), Some(a)) = (self.open_window, &mut self.activity) {
            if time > start {
                a.windows.push(Span { source, start, end: time });
            }
        }
        self.open_window = None;
    }

    fn close_lead(&mut self, time: f64) {
        if let (Some((source, start)), Some(a)) = (self.open_lead, &mut self.activity) {
            if time > start {
                a.lead.push(Span { source, start, end: time });
            }
        }
        self.open_lead = None;
    }

    fn finish(&mut self, project: &mut Project, discarded: bool) {
        let end = self.last_time;
        self.close_window(end);
        self.close_lead(end);
        for (id, start) in std::mem::take(&mut self.open_speech) {
            if let Some(a) = &mut self.activity {
                if end > start {
                    a.speech.push(Span { source: id, start, end });
                }
            }
        }
        if let (Some(start), Some(a)) = (self.open_idle.take(), &mut self.activity) {
            if end > start {
                let take = a.take_id;
                a.idle.push(Span { source: take, start, end });
            }
        }
        if let Some(a) = self.activity.take() {
            // Verworfene Takes: nichts von ihnen bleibt
            if !discarded {
                project.take_activity.retain(|x| x.take_id != a.take_id);
                project.take_activity.push(a);
                // Die Projektdatei bleibt klein: die letzten 100 Takes
                let n = project.take_activity.len();
                if n > 100 {
                    project.take_activity.drain(..n - 100);
                }
            }
        }
    }
}

#[derive(Default)]
struct Followed {
    content: Option<Uuid>,
    speaker: Option<Uuid>,
    last_change: Option<f64>,
}

/// Smart Cut live: ordnet jede Ausgabe (und jedes Gastbild) mit eingeschaltetem Smart Cut an,
/// viermal pro Sekunde, nie schneller als die Mindestdauer.
pub struct SmartDirector {
    pub monitor: ActivityMonitor,
    pub logger: TakeLogger,
    followed: HashMap<Uuid, Followed>,
    last_tick: Instant,
    epoch: Instant,
}

impl Default for SmartDirector {
    fn default() -> Self {
        Self { monitor: ActivityMonitor::default(), logger: TakeLogger::default(), followed: HashMap::new(), last_tick: Instant::now(), epoch: Instant::now() }
    }
}

impl App {
    /// Viermal pro Sekunde: Aktivität messen, mitschreiben, Ausgaben mit Smart Cut anordnen.
    pub fn smart_cut_tick(&mut self) {
        if self.director.last_tick.elapsed().as_secs_f64() < 0.25 {
            return;
        }
        self.director.last_tick = Instant::now();
        let automated: Vec<Uuid> = self.project.nodes.iter().filter(|n| n.kind.arranges_video() && n.composition.automation.is_some()).map(|n| n.id).collect();
        let recording = self.engine.is_recording();
        if automated.is_empty() && !recording && !self.director.logger.is_logging() {
            return;
        }
        // Die Töne der Ausgaben – and people's own sounds: guests, the microphones linked to cameras
        let mut sounds = HashSet::new();
        let mut voices = HashSet::new();
        for n in self.project.nodes.iter().filter(|n| n.kind.arranges_video() && (n.composition.automation.is_some() || recording)) {
            sounds.extend(self.project.inputs(n.id, Media::Audio));
            voices.extend(self.project.inputs(n.id, Media::Video).into_iter().filter_map(|v| self.project.voice(v)));
        }
        let captured = self.engine.captured_windows();
        let meters = self.engine.meters.clone();
        let now = self.director.epoch.elapsed().as_secs_f64();
        self.director.monitor.update(&captured, &sounds, &voices, |id| to_db(meters.level(MeterKey::Source(id)).rms) as f64, now);
        let take = self.engine.take_id().map(|t| (t, (!self.engine.is_paused()).then(|| self.engine.recording_time()).flatten()));
        let discarded = self.discarding.is_some();
        let last = self.project.take_activity.last().map(|a| (a.take_id, a.windows.len(), a.speech.len(), a.lead.len()));
        self.director.logger.tick(&mut self.project, take, &self.director.monitor, discarded);
        if self.project.take_activity.last().map(|a| (a.take_id, a.windows.len(), a.speech.len(), a.lead.len())) != last {
            // Ein Take ist zu Ende: sein Protokoll mit dem Projekt sichern
            self.edited();
        }

        let since_input = seconds_since_input();
        let mut changed = false;
        for id in automated {
            let Some(node) = self.project.node(id) else { continue };
            let Some(automation) = node.composition.automation.clone() else { continue };
            // A switched-off camera or screen is left out instead of cut to as an empty picture.
            let inputs: Vec<Uuid> = self
                .project
                .inputs(id, Media::Video)
                .into_iter()
                .filter(|i| !self.project.node(self.project.picture_source(*i)).is_some_and(|n| n.is_switched_off_source()))
                .collect();
            let content: Vec<Uuid> = inputs.iter().copied().filter(|i| self.project.shows_content(*i)).collect();
            let people: Vec<Uuid> = inputs.iter().copied().filter(|i| !self.project.shows_content(*i)).collect();
            let monitor = &self.director.monitor;
            let state = self.director.followed.entry(id).or_default();
            if let Some(active) = monitor.active_window_node {
                if let Some(m) = content.iter().find(|c| self.project.picture_source(**c) == active) {
                    state.content = Some(*m);
                }
            }
            if state.content.is_some_and(|c| !content.contains(&c)) {
                state.content = None;
            }
            // Who speaks: a guest by their own sound, a camera by its linked microphone, the other
            // cameras by the rest of the output's sound (not the linked microphones).
            let voice_of: HashMap<Uuid, Uuid> = people.iter().filter_map(|p| self.project.voice(*p).map(|v| (*p, v))).collect();
            let linked: HashSet<Uuid> = voice_of.values().copied().collect();
            let others_speaking = self.project.inputs(id, Media::Audio).iter().any(|input| {
                if self.project.kind(*input) == Some(NodeKind::Guest) || !monitor.speaking.contains(input) {
                    return false;
                }
                let origins = self.project.sound_origins(*input);
                origins.is_empty() || !origins.is_subset(&linked)
            });
            let speaking_people: Vec<Uuid> = people
                .iter()
                .copied()
                .filter(|p| match voice_of.get(p) {
                    Some(voice) => monitor.speaking.contains(voice),
                    None => others_speaking,
                })
                .collect();
            let leader = monitor.leading_voice.and_then(|voice| people.iter().copied().find(|p| voice_of.get(p) == Some(&voice)));
            if state.speaker.is_some_and(|s| !people.contains(&s)) {
                state.speaker = None;
            }
            state.speaker = SmartCutChoice::speaker(state.speaker, &speaking_people, leader, |p| voice_of.contains_key(&p));
            let idle = automation.template.follows_window() && automation.speaker_when_idle && since_input >= automation.idle_seconds && !monitor.speaking.is_empty();
            let Some(choice) = SmartCutChoice::make(&automation, &content, &people, state.content, state.speaker, idle) else { continue };
            let c = &node.composition;
            let current = SmartCutChoice {
                preset: c.preset.unwrap_or(LayoutPreset::Single),
                primary: c.primary_source_id,
                visible: c.automated_visible.clone().unwrap_or_else(|| inputs.iter().copied().collect()),
            };
            let due = state.last_change.is_none_or(|t| now - t >= automation.minimum_hold);
            if choice != current && due {
                state.last_change = Some(now);
                if let Some(n) = self.project.node_mut(id) {
                    n.composition.apply_automated(choice.preset, choice.primary, choice.visible, true);
                    changed = true;
                }
            }
        }
        if changed {
            self.changed();
        }
    }
}

impl App {
    /// "Create Rough Cut": the scenes of the edit replaced by a cut along the logs of its takes,
    /// with the template and times chosen in the sheet. The number of scenes (0: nothing to cut
    /// by, nothing changed).
    pub(crate) fn create_rough_cut(&mut self) -> usize {
        let logs = self.project.take_activity.clone();
        let automation = self.editor.smart_cut.clone();
        let mut scenes = 0;
        self.perform(mc_model::i18n::tr("Smart-Schnitt", "Smart Cut"), None, |tl| scenes = tl.smart_cut(&automation, &logs));
        scenes
    }
}

/// Schnitt → „Smart-Schnitt …“: ein Vorschnitt als Szenen, aus dem, was während der Aufnahme geschah.
pub fn sheet(app: &mut App, ctx: &eframe::egui::Context, p: &crate::theme::Palette) {
    use crate::theme;
    use eframe::egui::{self, Color32, Sense, Vec2};
    use mc_model::composition::AutomationTemplate;
    use mc_model::i18n::tr;
    // Takes im Schnitt, die ein Protokoll haben
    let logged: HashSet<Uuid> = app.project.take_activity.iter().map(|a| a.take_id).collect();
    let takes: HashSet<Uuid> = app.project.edit.media.iter().filter_map(|m| m.take_id).collect();
    let logged = takes.intersection(&logged).count();
    let de = mc_model::i18n::lang() == mc_model::i18n::Lang::De;
    let mut create = false;
    let mut close = false;
    let frame = egui::Frame::popup(&ctx.style()).fill(p.window).inner_margin(20.0).corner_radius(12.0);
    let modal = egui::Modal::new(egui::Id::new("smart-cut-sheet")).frame(frame).show(ctx, |ui| {
        ui.set_width(440.0);
        ui.horizontal(|ui| {
            let (r, _) = ui.allocate_exact_size(Vec2::splat(30.0), Sense::hover());
            crate::widgets::icon_tile(ui.painter(), r, Color32::from_rgb(0xAF, 0x52, 0xDE), egui_phosphor::regular::MAGIC_WAND, 8.0, 16.0);
            ui.label(egui::RichText::new(tr("Smart-Schnitt", "Smart Cut")).font(theme::semibold(16.0)));
        });
        ui.add_space(8.0);
        ui.label(egui::RichText::new(tr(
            "Schneidet nach dem, was während der Aufnahme passiert ist: das benutzte Fenster groß, wer gesprochen hat, und kein Bild kürzer als das Minimum. Die Szenen werden ersetzt – Strg+Z holt sie zurück.",
            "Cuts the edit along what happened while recording: the window in use big, who spoke, and no picture shorter than the minimum. The scenes are replaced – Ctrl+Z brings them back.",
        )).color(p.secondary));
        ui.add_space(10.0);
        let a = &mut app.editor.smart_cut;
        egui::Grid::new("smart-cut-grid").num_columns(2).spacing([12.0, 10.0]).show(ui, |ui| {
            ui.label(egui::RichText::new(tr("Vorlage", "Template")).color(p.secondary));
            egui::ComboBox::from_id_salt("smart-cut-template").selected_text(a.template.label()).width(260.0).show_ui(ui, |ui| {
                for t in AutomationTemplate::window_templates() {
                    ui.selectable_value(&mut a.template, t, t.label());
                }
                ui.separator();
                for t in AutomationTemplate::speaker_templates() {
                    ui.selectable_value(&mut a.template, t, t.label());
                }
            });
            ui.end_row();
            ui.label(egui::RichText::new(tr("Jedes Bild", "Each Picture")).color(p.secondary));
            ui.add(egui::DragValue::new(&mut a.minimum_hold).range(1.0..=15.0).speed(0.1).fixed_decimals(0).custom_formatter(|v, _| if de { format!("mindestens {v:.0} s") } else { format!("at least {v:.0} s") }));
            ui.end_row();
            if a.template.follows_window() {
                ui.label("");
                let idle = if de { format!("Sprecher groß, wo {:.0} s lang niemand getippt hat", a.idle_seconds) } else { format!("Speaker big where nobody typed for {:.0} s", a.idle_seconds) };
                ui.checkbox(&mut a.speaker_when_idle, idle);
                ui.end_row();
            }
        });
        ui.add_space(8.0);
        ui.horizontal(|ui| {
            for (color, text) in [(p.orange, tr("Fenster benutzt", "Window in use")), (Color32::from_black_alpha(150), tr("Spricht", "Speaking"))] {
                let (r, _) = ui.allocate_exact_size(Vec2::new(18.0, 4.0), Sense::hover());
                ui.painter().rect_filled(r, 1.5, color);
                ui.label(egui::RichText::new(text).font(theme::regular(11.0)).color(p.secondary));
                ui.add_space(8.0);
            }
        });
        if logged == 0 {
            ui.add_space(6.0);
            ui.label(egui::RichText::new(format!("{}  {}", egui_phosphor::regular::INFO, tr("Diese Aufnahmen haben kein Aktivitätsprotokoll – Takes, die ab jetzt aufgenommen werden, haben eins.", "These recordings have no activity log – takes recorded from now on have one."))).color(p.orange));
        }
        ui.add_space(8.0);
        ui.separator();
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            let button = egui::Button::new(egui::RichText::new(tr("Vorschnitt erstellen", "Create Rough Cut")).color(Color32::WHITE)).fill(p.accent);
            if ui.add_enabled(logged > 0, button).clicked() {
                create = true;
            }
            if ui.button(tr("Abbrechen", "Cancel")).clicked() {
                close = true;
            }
        });
    });
    if modal.should_close() || close {
        app.editor.smart_cut_open = false;
    }
    if create {
        let scenes = app.create_rough_cut();
        if scenes == 0 {
            app.editor.show(tr("Smart-Schnitt hat in diesen Aufnahmen nichts gefunden, wonach er schneiden kann.", "Smart Cut found nothing to cut by in these recordings."));
        } else {
            app.editor.show(if de { format!("Smart-Schnitt: {scenes} Szenen.") } else { format!("Smart Cut: {scenes} scenes.") });
            app.editor.smart_cut_open = false;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn frames(list: &[(Uuid, u64)]) -> HashMap<Uuid, u64> {
        list.iter().copied().collect()
    }

    #[test]
    fn the_window_that_changes_while_somebody_works_is_the_one_in_use() {
        let (a, b) = (Uuid::new_v4(), Uuid::new_v4());
        let mut m = ActivityMonitor::default();
        // First look: no history yet, whatever the counters say
        m.follow_windows(&frames(&[(a, 500), (b, 20)]), true, 0.0);
        assert_eq!(m.active_window_node, None);
        // Typing in A: it delivers pictures, B stays still
        m.follow_windows(&frames(&[(a, 508), (b, 20)]), true, 0.25);
        assert_eq!(m.active_window_node, Some(a));
        // A cursor blinking in B does not take the picture away from A
        m.follow_windows(&frames(&[(a, 510), (b, 21)]), true, 0.5);
        m.follow_windows(&frames(&[(a, 512), (b, 22)]), true, 0.75);
        assert_eq!(m.active_window_node, Some(a));
        // Work moves to B for a while: A fades, B takes over
        let mut t = 1.0;
        let mut fb = 22;
        for _ in 0..12 {
            fb += 8;
            m.follow_windows(&frames(&[(a, 512), (b, fb)]), true, t);
            t += 0.25;
        }
        assert_eq!(m.active_window_node, Some(b));
    }

    /// Mac: `testTheMonitorFollowsTheMicrophoneOfWhoeverSpeaks`.
    #[test]
    fn the_monitor_follows_the_microphone_of_whoever_speaks() {
        let (a, b) = (Uuid::new_v4(), Uuid::new_v4());
        let both: HashSet<Uuid> = [a, b].into();
        let mut m = ActivityMonitor::default();
        let mut now = 100.0;
        let mut run = |m: &mut ActivityMonitor, seconds: f64, level_a: f64, level_b: f64| {
            for _ in 0..(seconds * 4.0) as usize {
                now += 0.25;
                m.listen(&both, &both, |id| if id == a { level_a } else { level_b }, now);
            }
        };
        run(&mut m, 1.0, -80.0, -80.0);
        assert_eq!(m.leading_voice, None);
        // A speaks; B's microphone, a metre away, hears them 10 dB more quietly
        run(&mut m, 2.0, -22.0, -32.0);
        assert_eq!(m.speaking, both, "both microphones hear speech");
        assert_eq!(m.leading_voice, Some(a));
        // B answers, A's microphone hears B
        run(&mut m, 2.0, -33.0, -21.0);
        assert_eq!(m.leading_voice, Some(b));
        // One syllable from A's side, 7 dB louder than B for a quarter of a second, does not take
        // the picture away: the levels compared are smoothed over half a second
        run(&mut m, 0.25, -14.0, -21.0);
        assert_eq!(m.leading_voice, Some(b), "smoothed: {:?} against {:?}", m.level(a), m.level(b));
        run(&mut m, 1.0, -33.0, -21.0);
        // Silence: nobody leads
        run(&mut m, 2.0, -70.0, -70.0);
        assert_eq!(m.leading_voice, None);
        // A sound that is nobody's own never leads, however loud
        let music = Uuid::new_v4();
        let all: HashSet<Uuid> = [a, b, music].into();
        for i in 0..8 {
            m.listen(&all, &both, |id| if id == music { -10.0 } else { -70.0 }, now + 1.0 + i as f64 * 0.25);
        }
        assert!(m.speaking.contains(&music));
        assert_eq!(m.leading_voice, None);
    }

    /// The take's log says who led when, and which picture belongs to which microphone – what
    /// "Smart Cut …" in the edit cuts by.
    #[test]
    fn the_log_of_a_take_names_the_leading_voice() {
        use mc_model::NodeKind as K;
        let mut p = Project::new("t");
        let [camera_a, camera_b] = [0, 1].map(|_| p.add_node(K::Camera, None, [0.0, 0.0]));
        let [mic_a, mic_b] = [0, 1].map(|_| p.add_node(K::Microphone, None, [0.0, 0.0]));
        let [file_a, file_b] = [0, 1].map(|_| p.add_node(K::FileRecorder, None, [0.0, 0.0]));
        let effect = p.add_node(K::FilterEffect, None, [0.0, 0.0]);
        p.connect(camera_a, effect, Media::Video).unwrap();
        p.connect(effect, file_a, Media::Video).unwrap();
        p.connect(camera_b, file_b, Media::Video).unwrap();
        for file in [file_a, file_b] {
            p.connect(mic_a, file, Media::Audio).unwrap();
            p.connect(mic_b, file, Media::Audio).unwrap();
        }
        p.node_mut(camera_a).unwrap().settings.camera.voice = Some(mic_a);
        p.node_mut(camera_b).unwrap().settings.camera.voice = Some(mic_b);

        let take = Uuid::new_v4();
        let mut logger = TakeLogger::default();
        let mut m = ActivityMonitor::default();
        let at = |logger: &mut TakeLogger, p: &mut Project, m: &ActivityMonitor, time: f64| logger.tick(p, Some((take, Some(time))), m, false);
        at(&mut logger, &mut p, &m, 0.0);
        m.leading_voice = Some(mic_a);
        at(&mut logger, &mut p, &m, 1.0);
        at(&mut logger, &mut p, &m, 4.0);
        m.leading_voice = Some(mic_b);
        at(&mut logger, &mut p, &m, 6.0);
        m.leading_voice = None;
        at(&mut logger, &mut p, &m, 9.0);
        m.leading_voice = Some(mic_a);
        at(&mut logger, &mut p, &m, 10.0);
        at(&mut logger, &mut p, &m, 12.5);
        // the recording ends
        logger.tick(&mut p, None, &m, false);
        let log = p.take_activity.last().expect("the take's log is with the project");
        assert_eq!(log.take_id, take);
        let lead: Vec<(Uuid, f64, f64)> = log.lead.iter().map(|s| (s.source, s.start, s.end)).collect();
        assert_eq!(lead, vec![(mic_a, 1.0, 6.0), (mic_b, 6.0, 9.0), (mic_a, 10.0, 12.5)]);
        // (the camera behind an effect is named by itself, as the pictures are)
        assert_eq!(log.voices, HashMap::from([(camera_a, mic_a), (camera_b, mic_b)]));
        assert_eq!(log.pictures[&file_a], vec![camera_a]);
        // A take thrown away leaves nothing
        let other = Uuid::new_v4();
        logger.tick(&mut p, Some((other, Some(0.0))), &m, false);
        logger.tick(&mut p, Some((other, Some(2.0))), &m, false);
        logger.tick(&mut p, None, &m, true);
        assert_eq!(p.take_activity.len(), 1);
    }

    #[test]
    fn nobody_at_the_keyboard_changes_nothing() {
        let (a, b) = (Uuid::new_v4(), Uuid::new_v4());
        let mut m = ActivityMonitor::default();
        m.follow_windows(&frames(&[(a, 0), (b, 0)]), true, 0.0);
        m.follow_windows(&frames(&[(a, 10), (b, 0)]), true, 0.25);
        assert_eq!(m.active_window_node, Some(a));
        // A video playing in B while nobody touches anything: A stays
        let mut fb = 0;
        for i in 0..20 {
            fb += 8;
            m.follow_windows(&frames(&[(a, 10), (b, fb)]), false, 0.5 + i as f64 * 0.25);
        }
        assert_eq!(m.active_window_node, Some(a));
    }

    /// Mac: `testTwoCapturesOfTheFocusedWindowDontTakeTurns`. Two captures can show the same
    /// window (picked twice, or put back onto the same window by the desktop when its own was
    /// closed): both then change together. The one followed stays, whatever order the map lists
    /// them in – the big and the small picture of a Smart Cut must not swap again and again.
    #[test]
    fn two_captures_of_the_same_window_dont_take_turns() {
        // What the second capture has delivered of the first one's pictures, per look (four a
        // second): the same, up to three pictures late, a whole look late, or at a lower rate.
        type Second = fn(u64, &[u64], usize) -> u64;
        let same: Second = |total, _, _| total;
        let a_few_late: Second = |total, _, i| total.saturating_sub([0, 2, 1, 3, 0, 1][i % 6]);
        let a_look_late: Second = |_, earlier, i| if i == 0 { 0 } else { earlier[i - 1] };
        let half_the_rate: Second = |total, _, _| total / 2;
        let a_quarter_of_the_rate: Second = |total, _, _| total / 4;
        // Pictures of the window per look: steady typing, bursts with pauses, a blinking cursor
        // and little else, a video.
        let steady = |_: usize| 8u64;
        let bursts = |i: usize| if i % 20 < 8 { 8 } else { 0 };
        let little = |i: usize| (i % 2) as u64 + 1;
        let video = |_: usize| 15u64;
        let paces: [(&str, &dyn Fn(usize) -> u64); 4] = [("steady", &steady), ("bursts", &bursts), ("little", &little), ("video", &video)];
        let seconds: [(&str, Second, usize); 5] = [
            ("the same", same, 0),
            ("a few pictures late", a_few_late, 0),
            ("a look late", a_look_late, 0),
            // A capture at a lower rate may lose the lead once – and never gets it back
            ("half the rate", half_the_rate, 1),
            ("a quarter of the rate", a_quarter_of_the_rate, 1),
        ];
        for (pace_name, pace) in paces {
            for (second_name, second, allowed) in seconds {
                // New IDs every round: the map lists the two in either order
                for round in 0..40 {
                    let (a, b) = (Uuid::new_v4(), Uuid::new_v4());
                    // Either of the two may be the one that lags
                    let (first, late) = if round % 2 == 0 { (a, b) } else { (b, a) };
                    let mut m = ActivityMonitor::default();
                    let mut totals: Vec<u64> = Vec::new();
                    let mut total = 0;
                    let mut followed = None;
                    let mut changes = 0;
                    for i in 0..400 {
                        total += pace(i);
                        totals.push(total);
                        m.follow_windows(&frames(&[(first, total), (late, second(total, &totals, i))]), true, i as f64 * 0.25);
                        if m.active_window_node != followed {
                            if followed.is_some() {
                                changes += 1;
                            }
                            followed = m.active_window_node;
                        }
                    }
                    assert!(followed.is_some(), "{pace_name}, {second_name}: no window was followed");
                    assert!(changes <= allowed, "{pace_name}, {second_name}: the followed capture changed {changes} times");
                }
            }
        }
    }

    #[test]
    fn a_window_that_is_no_longer_captured_is_forgotten() {
        let (a, b) = (Uuid::new_v4(), Uuid::new_v4());
        let mut m = ActivityMonitor::default();
        m.follow_windows(&frames(&[(a, 0), (b, 0)]), true, 0.0);
        m.follow_windows(&frames(&[(a, 9), (b, 0)]), true, 0.25);
        assert_eq!(m.active_window_node, Some(a));
        m.follow_windows(&frames(&[(b, 0)]), true, 0.5);
        assert_eq!(m.active_window_node, None);
    }
}
