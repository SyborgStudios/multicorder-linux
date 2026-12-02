//! Smart Cut (Mac: `App/SmartCut.swift`, `Model/TakeActivity.swift`): welche Anordnung dem
//! benutzten Fenster und dem Sprecher folgt, das Protokoll einer Aufnahme und der Rohschnitt
//! daraus.

use crate::composition::{AutomationTemplate, LayoutAutomation, LayoutPreset};
use crate::edit::{ticks, ClipContent, EditClip, EditTime, EditTimeline, SceneCue};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeSet, HashMap, HashSet};
use uuid::Uuid;

/// Die Wahl von Smart Cut für eine Ausgabe.
#[derive(Clone, Debug, PartialEq)]
pub struct SmartCutChoice {
    pub preset: LayoutPreset,
    pub primary: Option<Uuid>,
    pub visible: HashSet<Uuid>,
}

impl SmartCutChoice {
    /// `content`: Bildschirme und Fenster, `people`: Kameras und Gäste (in der Reihenfolge der Ausgabe).
    pub fn make(automation: &LayoutAutomation, content: &[Uuid], people: &[Uuid], active_content: Option<Uuid>, speaker: Option<Uuid>, idle: bool) -> Option<SmartCutChoice> {
        let all: HashSet<Uuid> = content.iter().chain(people).copied().collect();
        if all.is_empty() {
            return None;
        }
        let speaker = speaker.or(people.first().copied());
        let window = active_content.or(content.first().copied());
        let everyone = matches!(automation.template, AutomationTemplate::WindowWithEveryone | AutomationTemplate::SpeakerWithEveryone);
        // `shown` big: alone, or with every other picture small
        let big = |shown: Uuid| {
            if everyone && all.len() > 1 {
                SmartCutChoice { preset: LayoutPreset::Presenter, primary: Some(shown), visible: all.clone() }
            } else {
                SmartCutChoice { preset: LayoutPreset::Single, primary: Some(shown), visible: HashSet::from([shown]) }
            }
        };
        if !automation.template.follows_window() {
            // Whoever speaks; the window in use only when there is nobody to show
            return speaker.or(window).map(big);
        }
        // Niemand arbeitet an etwas (oder es gibt gar kein Fenster): der Sprecher groß
        if idle || window.is_none() {
            if let Some(s) = speaker {
                return Some(big(s));
            }
        }
        let window = window?;
        match (automation.template, speaker) {
            (AutomationTemplate::WindowWithSpeaker, Some(s)) => Some(SmartCutChoice { preset: LayoutPreset::PictureInPicture, primary: Some(window), visible: HashSet::from([window, s]) }),
            (AutomationTemplate::WindowWithSpeaker, None) => Some(SmartCutChoice { preset: LayoutPreset::Single, primary: Some(window), visible: HashSet::from([window]) }),
            _ => Some(big(window)),
        }
    }

    /// Who is shown as the speaker next. `speaking`: the people speaking now (in the output's
    /// order); `leader`: the one whose own voice leads (see `lead`); `has_voice`: whether a person
    /// has a voice of their own. Someone speaking keeps the picture while they go on – a person
    /// with a voice of their own only until another one leads. Nobody speaking: the last one stays.
    pub fn speaker(current: Option<Uuid>, speaking: &[Uuid], leader: Option<Uuid>, has_voice: impl Fn(Uuid) -> bool) -> Option<Uuid> {
        if let Some(c) = current {
            if speaking.contains(&c) && (!has_voice(c) || leader.is_none() || leader == Some(c)) {
                return current;
            }
        }
        leader.or(speaking.first().copied()).or(current)
    }
}

/// Another voice takes the lead from one still speaking when it is this much louder (dB): a
/// microphone hears the person next to it too, but more quietly.
pub const LEAD_MARGIN: f64 = 6.0;

/// The voice leading now: the one already leading while it speaks – unless another is clearly
/// louder – else the loudest of those speaking (`None`: nobody speaks). `talking`: the voices
/// speaking, with their smoothed levels in dB.
pub fn lead(current: Option<Uuid>, talking: &HashMap<Uuid, f64>, margin: f64) -> Option<Uuid> {
    // (ties go to the same voice every time: by its id)
    let loudest = talking.iter().max_by(|a, b| a.1.total_cmp(b.1).then_with(|| a.0.cmp(b.0))).map(|(id, level)| (*id, *level));
    let Some((current, level)) = current.and_then(|c| talking.get(&c).map(|l| (c, *l))) else { return loudest.map(|l| l.0) };
    match loudest {
        Some((id, loud)) if id != current && loud >= level + margin => Some(id),
        _ => Some(current),
    }
}

/// Eine Strecke auf der Uhr eines Takes (Sekunden in die Aufnahme, Pausen nicht mitgezählt).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Span {
    pub source: Uuid,
    pub start: f64,
    pub end: f64,
}

/// Was während eines Takes geschah: welches aufgenommene Fenster benutzt wurde und wer sprach.
/// Der Schnitt zeigt es auf den Clips, Smart Cut schneidet danach.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct TakeActivity {
    pub take_id: Uuid,
    /// Die benutzte Fensteraufnahme (eine zur Zeit)
    pub windows: Vec<Span>,
    /// Tonquellen, die sprechen (Mikrofone, Effekte darauf, Gäste)
    pub speech: Vec<Span>,
    /// Of the voices (see `voices`), the one clearly speaking – one at a time: a microphone also
    /// hears the person next to it, more quietly.
    pub lead: Vec<Span>,
    /// Strecken ohne Tastatur- oder Mauseingabe (source: der Take)
    pub idle: Vec<Span>,
    /// Bildquellen, die Inhalt zeigen (Bildschirme, Fenster) statt Personen
    pub content: Vec<Uuid>,
    /// Je Dateiausgabe: die Nodes, von denen ihre Bilder kamen …
    pub pictures: HashMap<Uuid, Vec<Uuid>>,
    /// … und ihre Töne
    pub sounds: HashMap<Uuid, Vec<Uuid>>,
    /// Namen der Nodes zu der Zeit
    pub names: HashMap<Uuid, String>,
    /// Pictures of people with a sound of their own: a camera's linked microphone, a guest.
    pub voices: HashMap<Uuid, Uuid>,
}

impl TakeActivity {
    pub fn new(take_id: Uuid) -> Self {
        Self { take_id, ..Default::default() }
    }

    /// Strecken, in denen `sources` sprechen oder benutzt werden, wo sie sich berühren zusammengefasst.
    pub fn spans(list: &[Span], sources: &HashSet<Uuid>) -> Vec<(f64, f64)> {
        let mut sorted: Vec<&Span> = list.iter().filter(|s| sources.contains(&s.source)).collect();
        sorted.sort_by(|a, b| a.start.total_cmp(&b.start));
        let mut out: Vec<(f64, f64)> = Vec::new();
        for s in sorted {
            match out.last_mut() {
                Some(last) if s.start <= last.1 + 0.05 => last.1 = last.1.max(s.end),
                _ => out.push((s.start, s.end)),
            }
        }
        out
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ActivityKind {
    /// Das Fenster, das dieses Bild zeigt, war in Benutzung
    Window,
    /// Jemand in diesem Ton sprach
    Speech,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ActivityRange {
    pub start: EditTime,
    pub end: EditTime,
    pub kind: ActivityKind,
}

/// Bereiche auf der Zeitleiste, in denen `spans` (Take-Zeit) in `clip` fallen. Die Datei läuft auf
/// der Uhr des Takes: Medienzeit = Take-Zeit, abzüglich der Stelle, an der die Datei dem Take
/// beitrat (`take_offset`).
fn ranges(clip: &EditClip, take_offset: EditTime, spans: &[(f64, f64)]) -> Vec<(EditTime, EditTime)> {
    let origin = clip.start - clip.source_start - take_offset;
    spans
        .iter()
        .filter_map(|(a, b)| {
            let start = clip.start.max(origin + ticks(*a));
            let end = clip.end().min(origin + ticks(*b));
            (end > start).then_some((start, end))
        })
        .collect()
}

impl EditTimeline {
    /// Wo auf der Zeitleiste der Take eines Clips beschäftigt war, nach den Protokollen: ein Bild,
    /// wo sein Fenster benutzt wurde, ein Ton, wo seine Sprecher sprachen.
    pub fn activity(&self, clip: &EditClip, logs: &[TakeActivity]) -> Vec<ActivityRange> {
        let Some(media) = clip.media_id().and_then(|m| self.media(m)) else { return Vec::new() };
        let (Some(take), Some(output)) = (media.take_id, media.output_id) else { return Vec::new() };
        let Some(log) = logs.iter().find(|l| l.take_id == take) else { return Vec::new() };
        let (spans, kind) = match &clip.content {
            ClipContent::Video { .. } => (TakeActivity::spans(&log.windows, &log.pictures.get(&output).cloned().unwrap_or_default().into_iter().collect()), ActivityKind::Window),
            ClipContent::Audio { track, .. } => {
                let mixed = media.audio_tracks.iter().find(|t| t.track_id == *track).map(|t| t.source_ids.clone()).unwrap_or_default();
                let sources = if mixed.is_empty() { log.sounds.get(&output).cloned().unwrap_or_default() } else { mixed };
                (TakeActivity::spans(&log.speech, &sources.into_iter().collect()), ActivityKind::Speech)
            }
            _ => return Vec::new(),
        };
        ranges(clip, media.take_offset, &spans).into_iter().map(|(start, end)| ActivityRange { start, end, kind }).collect()
    }

    /// Was eine Bildspur laut den Protokollen zeigt und wann sie beschäftigt war: Inhaltsspuren,
    /// wenn ihr Fenster benutzt wurde, Personenspuren, wenn sie sprachen. None: kein Protokoll.
    #[allow(clippy::type_complexity)]
    fn track_activity(&self, track: Uuid, logs: &[TakeActivity]) -> Option<(bool, Vec<(EditTime, EditTime)>, Vec<(EditTime, EditTime)>)> {
        let mut found = false;
        let mut is_content = false;
        let mut busy = Vec::new();
        let mut idle = Vec::new();
        for clip in self.clips_on(track) {
            let ClipContent::Video { media } = &clip.content else { continue };
            let Some(media) = self.media(*media) else { continue };
            let (Some(take), Some(output)) = (media.take_id, media.output_id) else { continue };
            let Some(log) = logs.iter().find(|l| l.take_id == take) else { continue };
            let pictures = log.pictures.get(&output).cloned().unwrap_or_default();
            found = true;
            // Eine Datei mit einem Fenster oder Bildschirm darin zählt als Inhalt
            let content = pictures.iter().any(|p| log.content.contains(p));
            is_content |= content;
            // People with a voice of their own speak when it leads; the others whenever their
            // file's sound has speech in it.
            let voices: HashSet<Uuid> = pictures.iter().filter_map(|p| log.voices.get(p).copied()).collect();
            let spans = if content {
                TakeActivity::spans(&log.windows, &pictures.iter().copied().collect())
            } else if !voices.is_empty() {
                TakeActivity::spans(&log.lead, &voices)
            } else {
                TakeActivity::spans(&log.speech, &log.sounds.get(&output).cloned().unwrap_or_default().into_iter().collect())
            };
            busy.extend(ranges(clip, media.take_offset, &spans));
            let idle_spans: Vec<(f64, f64)> = log.idle.iter().map(|s| (s.start, s.end)).collect();
            idle.extend(ranges(clip, media.take_offset, &idle_spans));
        }
        found.then_some((is_content, busy, idle))
    }

    /// Smart Cut: ersetzt die Szenen durch einen Schnitt nach den Protokollen der Takes – das
    /// benutzte Fenster groß, der Sprecher wie die Vorlage sagt, der Sprecher allein, wo eine
    /// Weile niemand tippte; kein Bild kürzer als die Mindestdauer. Gibt die Zahl der Szenen
    /// zurück (0: der Schnitt hat keine protokollierten Takes, nichts ändert sich).
    pub fn smart_cut(&mut self, automation: &LayoutAutomation, logs: &[TakeActivity]) -> usize {
        let mut content = Vec::new();
        let mut people = Vec::new();
        let mut busy: HashMap<Uuid, Vec<(EditTime, EditTime)>> = HashMap::new();
        let mut idle = Vec::new();
        for track in self.layout_track_ids() {
            let Some((is_content, b, i)) = self.track_activity(track, logs) else { continue };
            if is_content {
                content.push(track);
            } else {
                people.push(track);
            }
            busy.insert(track, b);
            idle.extend(i);
        }
        let duration = self.duration();
        if (content.is_empty() && people.is_empty()) || duration <= 0 {
            return 0;
        }
        let minimum_idle = ticks(automation.idle_seconds);
        idle.retain(|(a, b)| b - a >= minimum_idle);

        // Jede Stelle, an der sich etwas ändert
        let mut cuts: BTreeSet<EditTime> = [0, duration].into_iter().collect();
        for (a, b) in busy.values().flatten().chain(idle.iter()) {
            cuts.insert(*a);
            cuts.insert(*b);
        }
        let times: Vec<EditTime> = cuts.into_iter().filter(|t| *t >= 0 && *t <= duration).collect();

        let mut segments: Vec<(EditTime, EditTime, SmartCutChoice)> = Vec::new();
        let (mut window, mut speaker): (Option<Uuid>, Option<Uuid>) = (None, None);
        for pair in times.windows(2) {
            let (start, end) = (pair[0], pair[1]);
            if end <= start {
                continue;
            }
            let middle = (start + end) / 2;
            let covers = |t: &Uuid| busy.get(t).is_some_and(|r| r.iter().any(|(a, b)| *a <= middle && middle < *b));
            if let Some(active) = content.iter().find(|t| covers(t)) {
                window = Some(*active);
            }
            let speaking: Vec<Uuid> = people.iter().copied().filter(|t| covers(t)).collect();
            if !speaker.is_some_and(|s| speaking.contains(&s)) {
                if let Some(first) = speaking.first() {
                    speaker = Some(*first);
                }
            }
            let is_idle = automation.speaker_when_idle && !speaking.is_empty() && idle.iter().any(|(a, b)| *a <= middle && middle < *b);
            let Some(choice) = SmartCutChoice::make(automation, &content, &people, window, speaker, is_idle) else { continue };
            match segments.last_mut() {
                Some(last) if last.2 == choice => last.1 = end,
                _ => segments.push((start, end, choice)),
            }
        }

        // Kein Bild kürzer als die Mindestdauer: ein kurzes geht an den Nachbarn davor
        let hold = ticks(automation.minimum_hold);
        while segments.len() > 1 {
            let Some(i) = segments.iter().position(|s| s.1 - s.0 < hold) else { break };
            if i == 0 {
                segments[1].0 = segments[0].0;
                segments.remove(0);
            } else {
                segments[i - 1].1 = segments[i].1;
                segments.remove(i);
            }
            // Nachbarn, die jetzt gleich sind, werden eins
            let mut merged: Vec<(EditTime, EditTime, SmartCutChoice)> = Vec::new();
            for s in segments {
                match merged.last_mut() {
                    Some(last) if last.2 == s.2 => last.1 = s.1,
                    _ => merged.push(s),
                }
            }
            segments = merged;
        }

        self.scenes = segments
            .into_iter()
            .map(|(start, _, choice)| {
                let mut model = self.make_layout(choice.preset, choice.primary, None);
                model.set_automation(Some(LayoutAutomation::default()));
                model.apply_automated(choice.preset, choice.primary, choice.visible, false);
                // Die Ebenen behalten, was angeordnet wurde; Smart Cut läuft im Schnitt nicht weiter
                model.automation = None;
                model.automated_visible = None;
                SceneCue { id: Uuid::new_v4(), time: start, layout: model }
            })
            .collect();
        self.normalize();
        self.scenes.len()
    }
}
