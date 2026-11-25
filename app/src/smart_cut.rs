//! Smart Cut live (Mac: `App/SmartCut.swift`): was am Rechner passiert – das aufgenommene
//! Fenster, in dem gearbeitet wird, und wer spricht. Smart Cut ordnet Ausgaben danach an; während
//! der Aufnahme wird es für den Schnitt mitgeschrieben.
//!
//! Linux: which window is in use is inferred from which captured window is changing while
//! somebody is at keyboard or mouse (see `ActivityMonitor::follow_windows`) – Wayland tells a
//! program neither which window has the focus nor which window a capture shows.

use crate::app::App;
use mc_engine::meters::{to_db, MeterKey};
use mc_model::composition::LayoutPreset;
use mc_model::smart_cut::{SmartCutChoice, Span, TakeActivity};
use mc_model::{Media, NodeKind, Project, Uuid};
use std::collections::{HashMap, HashSet};
use std::time::Instant;

/// Sprache beginnt über diesem Pegel und endet nach einer Weile unter dem unteren.
const SPEECH_ON: f32 = -40.0;
const SPEECH_OFF: f32 = -46.0;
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

    fn update(&mut self, captured: &HashMap<Uuid, u64>, sounds: &HashSet<Uuid>, levels: impl Fn(Uuid) -> f32, now: f64) {
        self.follow_windows(captured, seconds_since_input() < AT_WORK, now);
        for id in sounds {
            let level = levels(*id);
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
        let mut a = TakeActivity::new(take_id);
        for output in project.nodes.iter().filter(|n| n.kind == NodeKind::FileRecorder) {
            let pictures: Vec<Uuid> = project.inputs(output.id, Media::Video).into_iter().map(|i| project.picture_source(i)).collect();
            let sounds = project.inputs(output.id, Media::Audio);
            for p in &pictures {
                if project.shows_content(*p) && !a.content.contains(p) {
                    a.content.push(*p);
                }
            }
            for id in pictures.iter().chain(&sounds) {
                if let Some(n) = project.node(*id) {
                    a.names.insert(*id, n.name.clone());
                }
            }
            a.pictures.insert(output.id, pictures);
            a.sounds.insert(output.id, sounds);
        }
        self.activity = Some(a);
        self.open_window = None;
        self.open_speech.clear();
        self.open_idle = None;
        self.last_time = 0.0;
    }

    fn close_window(&mut self, time: f64) {
        if let (Some((source, start)), Some(a)) = (self.open_window, &mut self.activity) {
            if time > start {
                a.windows.push(Span { source, start, end: time });
            }
        }
        self.open_window = None;
    }

    fn finish(&mut self, project: &mut Project, discarded: bool) {
        let end = self.last_time;
        self.close_window(end);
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
        // Die Töne der Ausgaben (und Gäste über ihren eigenen Ton)
        let mut sounds = HashSet::new();
        for n in self.project.nodes.iter().filter(|n| n.kind.arranges_video() && (n.composition.automation.is_some() || recording)) {
            sounds.extend(self.project.inputs(n.id, Media::Audio));
            for v in self.project.inputs(n.id, Media::Video) {
                let s = self.project.picture_source(v);
                if self.project.kind(s) == Some(NodeKind::Guest) {
                    sounds.insert(s);
                }
            }
        }
        let captured = self.engine.captured_windows();
        let meters = self.engine.meters.clone();
        let now = self.director.epoch.elapsed().as_secs_f64();
        self.director.monitor.update(&captured, &sounds, |id| to_db(meters.level(MeterKey::Source(id)).rms), now);
        let take = self.engine.take_id().map(|t| (t, (!self.engine.is_paused()).then(|| self.engine.recording_time()).flatten()));
        let discarded = self.discarding.is_some();
        let last = self.project.take_activity.last().map(|a| (a.take_id, a.windows.len(), a.speech.len()));
        self.director.logger.tick(&mut self.project, take, &self.director.monitor, discarded);
        if self.project.take_activity.last().map(|a| (a.take_id, a.windows.len(), a.speech.len())) != last {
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
            // Wer spricht: ein Gast über seinen eigenen Ton, die Leute hier über den anderen Ton der Ausgabe
            let local_speaking = self.project.inputs(id, Media::Audio).iter().any(|a| self.project.kind(*a) != Some(NodeKind::Guest) && monitor.speaking.contains(a));
            let speaking_people: Vec<Uuid> = people
                .iter()
                .copied()
                .filter(|p| {
                    let s = self.project.picture_source(*p);
                    if self.project.kind(s) == Some(NodeKind::Guest) {
                        monitor.speaking.contains(&s)
                    } else {
                        local_speaking
                    }
                })
                .collect();
            if state.speaker.is_some_and(|s| !people.contains(&s)) {
                state.speaker = None;
            }
            if !state.speaker.is_some_and(|s| speaking_people.contains(&s)) {
                if let Some(first) = speaking_people.first() {
                    state.speaker = Some(*first);
                }
            }
            let idle = automation.speaker_when_idle && since_input >= automation.idle_seconds && !monitor.speaking.is_empty();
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
            let items: Vec<(AutomationTemplate, &str)> = AutomationTemplate::ALL.iter().map(|t| (*t, t.label())).collect();
            egui::ComboBox::from_id_salt("smart-cut-template").selected_text(a.template.label()).width(260.0).show_ui(ui, |ui| {
                for (t, l) in &items {
                    ui.selectable_value(&mut a.template, *t, *l);
                }
            });
            ui.end_row();
            ui.label(egui::RichText::new(tr("Jedes Bild", "Each Picture")).color(p.secondary));
            ui.add(egui::DragValue::new(&mut a.minimum_hold).range(1.0..=15.0).speed(0.1).fixed_decimals(0).custom_formatter(|v, _| if de { format!("mindestens {v:.0} s") } else { format!("at least {v:.0} s") }));
            ui.end_row();
            ui.label("");
            let idle = if de { format!("Sprecher groß, wo {:.0} s lang niemand getippt hat", a.idle_seconds) } else { format!("Speaker big where nobody typed for {:.0} s", a.idle_seconds) };
            ui.checkbox(&mut a.speaker_when_idle, idle);
            ui.end_row();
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
        let logs = app.project.take_activity.clone();
        let automation = app.editor.smart_cut.clone();
        let mut scenes = 0;
        app.perform(tr("Smart-Schnitt", "Smart Cut"), None, |tl| scenes = tl.smart_cut(&automation, &logs));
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
