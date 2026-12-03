//! Der Schnitt eines Projekts (Mac: `Editor/Model/EditTimeline.swift`, `EditOperations.swift`,
//! `TakeImport.swift`): Medien, Spuren, Clips und Szenen auf einer Zeitleiste. Ein Wert – jede
//! Änderung lässt sich durch den vorherigen Wert rückgängig machen. Laden ist tolerant.

use crate::composition::{CompositionModel, ContentMode, LayerPlacement, LayoutPreset, LANDSCAPE, PORTRAIT};
use crate::mix::MIN_GAIN_DB;
use crate::settings::{tolerant, BackgroundEffectSettings, FilterEffectSettings, LogoOverlaySettings, Orientation, OutputResolution, Rgb, TextOverlaySettings};
use serde::de::DeserializeOwned;
use serde::{Deserialize, Deserializer, Serialize};
use std::collections::{HashMap, HashSet};
use uuid::Uuid;

/// Position oder Länge in Ticks zu 1/600 s. Jede angebotene Bildrate teilt 600.
pub type EditTime = i64;
pub const TICKS: EditTime = 600;
/// The highest volume of a clip (louder for quiet recordings, as after normalizing).
pub const MAX_CLIP_GAIN_DB: f64 = 24.0;
pub const FRAME_RATES: [u32; 5] = [24, 25, 30, 50, 60];

pub fn seconds(t: EditTime) -> f64 {
    t as f64 / TICKS as f64
}
pub fn ticks(s: f64) -> EditTime {
    (s * TICKS as f64).round() as EditTime
}
/// Abgerundet: ein Clip läuft nie über sein Material hinaus.
pub fn ticks_down(s: f64) -> EditTime {
    (s * TICKS as f64 + 1e-6).floor() as EditTime
}
/// Zeitleisten-Bildrate für Material mit `rate` (29,97 → 30, 15 → 30).
pub fn frame_rate_near(rate: f64) -> u32 {
    if rate <= 0.0 || rate < 20.0 {
        return 30;
    }
    *FRAME_RATES.iter().min_by(|a, b| (**a as f64 - rate).abs().total_cmp(&(**b as f64 - rate).abs())).unwrap()
}

/// Liste, in der unlesbare Einträge übersprungen werden.
fn lossy<'de, D: Deserializer<'de>, T: DeserializeOwned>(d: D) -> Result<Vec<T>, D::Error> {
    let v = Vec::<serde_json::Value>::deserialize(d).unwrap_or_default();
    Ok(v.into_iter().filter_map(|x| T::deserialize(x).ok()).collect())
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum MediaKind {
    #[default]
    Movie,
    Audio,
    Image,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct AudioTrackInfo {
    pub track_id: i32,
    pub name: String,
    /// Getrennte Spuren neben der Mischung einer Aufnahme sind aus.
    pub is_enabled: bool,
    /// Aufnahmen: die Eingänge dieser Spur (findet dasselbe Mikrofon in zwei Dateien).
    pub source_ids: Vec<Uuid>,
}

impl AudioTrackInfo {
    pub fn new(track_id: i32, name: &str) -> Self {
        Self { track_id, name: name.into(), is_enabled: true, source_ids: Vec::new() }
    }
}

/// Eine Datei im Schnitt.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct MediaItem {
    pub id: Uuid,
    pub name: String,
    #[serde(deserialize_with = "tolerant")]
    pub kind: MediaKind,
    pub path: String,
    /// Der Teil der Datei mit Bild (Aufnahmen beginnen ihr Bild etwas nach 0).
    pub video_start: EditTime,
    pub video_duration: EditTime,
    pub audio_start: EditTime,
    pub audio_duration: EditTime,
    pub width: u32,
    pub height: u32,
    pub frame_rate: f64,
    #[serde(deserialize_with = "lossy")]
    pub audio_tracks: Vec<AudioTrackInfo>,
    pub take_id: Option<Uuid>,
    pub output_id: Option<Uuid>,
    /// Recordings: where on the take's clock the file begins (later than 0 when its output joined
    /// the take while it was running).
    pub take_offset: EditTime,
}

impl Default for MediaItem {
    fn default() -> Self {
        Self::new("", MediaKind::Movie, "")
    }
}

impl MediaItem {
    pub fn new(name: &str, kind: MediaKind, path: &str) -> Self {
        Self {
            id: Uuid::new_v4(),
            name: name.into(),
            kind,
            path: path.into(),
            video_start: 0,
            video_duration: 0,
            audio_start: 0,
            audio_duration: 0,
            width: 0,
            height: 0,
            frame_rate: 30.0,
            audio_tracks: Vec::new(),
            take_id: None,
            output_id: None,
            take_offset: 0,
        }
    }
    pub fn has_video(&self) -> bool {
        self.kind == MediaKind::Movie && self.video_duration > 0
    }
    pub fn has_audio(&self) -> bool {
        !self.audio_tracks.is_empty() && self.audio_duration > 0
    }
    pub fn aspect(&self) -> f64 {
        if self.height > 0 {
            self.width as f64 / self.height as f64
        } else {
            LANDSCAPE
        }
    }
    /// The part of a movie or sound file its clips are made of, from … to: where its picture
    /// runs, cut to its sound if it has both.
    pub fn material(&self) -> (EditTime, EditTime) {
        let (mut from, mut to) = if self.has_video() { (self.video_start, self.video_start + self.video_duration) } else { (self.audio_start, self.audio_start + self.audio_duration) };
        if self.has_video() && self.has_audio() && self.audio_tracks.iter().any(|a| a.is_enabled) {
            from = from.max(self.audio_start);
            to = to.min(self.audio_start + self.audio_duration);
        }
        (from, to)
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum TrackKind {
    #[default]
    Video,
    Audio,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct EditTrack {
    pub id: Uuid,
    #[serde(deserialize_with = "tolerant")]
    pub kind: TrackKind,
    /// Leer: „V1“, „A2“ … nach Position.
    pub name: String,
    /// Video: ausgeblendet. Ton: stumm.
    pub is_off: bool,
    pub is_locked: bool,
    /// Die Spur für Untertitel aus Sprache.
    pub is_captions: bool,
}

impl Default for EditTrack {
    fn default() -> Self {
        Self::new(TrackKind::Video)
    }
}

impl EditTrack {
    pub fn new(kind: TrackKind) -> Self {
        Self { id: Uuid::new_v4(), kind, name: String::new(), is_off: false, is_locked: false, is_captions: false }
    }
}

/// Was ein Clip zeigt oder spielt.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum ClipContent {
    Video { media: Uuid },
    Audio { media: Uuid, track: i32 },
    Image { media: Uuid },
    Title(TextOverlaySettings),
    Logo(LogoOverlaySettings),
}

impl ClipContent {
    pub fn media_id(&self) -> Option<Uuid> {
        match self {
            ClipContent::Video { media } | ClipContent::Image { media } | ClipContent::Audio { media, .. } => Some(*media),
            _ => None,
        }
    }
    pub fn track_kind(&self) -> TrackKind {
        if matches!(self, ClipContent::Audio { .. }) {
            TrackKind::Audio
        } else {
            TrackKind::Video
        }
    }
    /// Text und Logos liegen über dem ganzen Bild; Szenen verschieben sie nicht.
    pub fn is_overlay(&self) -> bool {
        matches!(self, ClipContent::Title(_) | ClipContent::Logo(_))
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum TransitionKind {
    #[default]
    Dissolve,
    DipToBlack,
    DipToWhite,
    Wipe,
    Push,
    Slide,
    Zoom,
    Blur,
}

impl TransitionKind {
    pub const ALL: [TransitionKind; 8] = [
        TransitionKind::Dissolve,
        TransitionKind::DipToBlack,
        TransitionKind::DipToWhite,
        TransitionKind::Wipe,
        TransitionKind::Push,
        TransitionKind::Slide,
        TransitionKind::Zoom,
        TransitionKind::Blur,
    ];
    pub fn label(self) -> &'static str {
        use crate::i18n::tr;
        match self {
            TransitionKind::Dissolve => tr("Überblenden", "Dissolve"),
            TransitionKind::DipToBlack => tr("Über Schwarz", "Dip to Black"),
            TransitionKind::DipToWhite => tr("Über Weiß", "Dip to White"),
            TransitionKind::Wipe => tr("Wischen", "Wipe"),
            TransitionKind::Push => tr("Schieben", "Push"),
            TransitionKind::Slide => tr("Hereinschieben", "Slide"),
            TransitionKind::Zoom => tr("Zoom", "Zoom"),
            TransitionKind::Blur => tr("Unschärfe", "Blur"),
        }
    }
    pub fn has_direction(self) -> bool {
        matches!(self, TransitionKind::Wipe | TransitionKind::Push | TransitionKind::Slide)
    }
    /// Blenden über Schwarz/Weiß brauchen kein zusätzliches Material am Schnitt.
    pub fn needs_overlap(self) -> bool {
        !matches!(self, TransitionKind::DipToBlack | TransitionKind::DipToWhite)
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum TransitionDirection {
    #[default]
    Left,
    Right,
    Up,
    Down,
}

impl TransitionDirection {
    pub const ALL: [TransitionDirection; 4] = [TransitionDirection::Left, TransitionDirection::Right, TransitionDirection::Up, TransitionDirection::Down];
    pub fn label(self) -> &'static str {
        use crate::i18n::tr;
        match self {
            TransitionDirection::Left => tr("Links", "Left"),
            TransitionDirection::Right => tr("Rechts", "Right"),
            TransitionDirection::Up => tr("Oben", "Up"),
            TransitionDirection::Down => tr("Unten", "Down"),
        }
    }
}

/// Übergang in einen Clip vom Clip direkt davor auf derselben Spur, mittig auf dem Schnitt.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct ClipTransition {
    #[serde(deserialize_with = "tolerant")]
    pub kind: TransitionKind,
    #[serde(deserialize_with = "tolerant")]
    pub direction: TransitionDirection,
    pub duration: EditTime,
}

impl ClipTransition {
    pub const DEFAULT_DURATION: EditTime = 300;
    pub fn new(kind: TransitionKind, duration: EditTime) -> Self {
        Self { kind, direction: TransitionDirection::Left, duration }
    }
}

impl Default for ClipTransition {
    fn default() -> Self {
        Self::new(TransitionKind::Dissolve, Self::DEFAULT_DURATION)
    }
}

/// Bildeffekte eines Clips, wie die Live-Effekte.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct ClipEffects {
    pub mirror: bool,
    #[serde(deserialize_with = "tolerant")]
    pub filter: Option<FilterEffectSettings>,
    #[serde(deserialize_with = "tolerant")]
    pub background: Option<BackgroundEffectSettings>,
}

impl ClipEffects {
    pub fn is_empty(&self) -> bool {
        !self.mirror && self.filter.is_none() && self.background.is_none()
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct EditClip {
    pub id: Uuid,
    pub track_id: Uuid,
    pub content: ClipContent,
    #[serde(default)]
    pub start: EditTime,
    #[serde(default)]
    pub duration: EditTime,
    /// Wo im Material der Clip beginnt.
    #[serde(default)]
    pub source_start: EditTime,
    /// Verknüpfte Clips (Bild und Ton einer Aufnahme) bewegen, trimmen und teilen sich gemeinsam.
    #[serde(default)]
    pub link_id: Option<Uuid>,
    #[serde(default = "yes")]
    pub is_enabled: bool,
    /// Pegel (−60 … +24 dB).
    #[serde(default)]
    pub gain_db: f64,
    #[serde(default)]
    pub fade_in: EditTime,
    #[serde(default)]
    pub fade_out: EditTime,
    #[serde(default, deserialize_with = "tolerant")]
    pub transition: Option<ClipTransition>,
    #[serde(default, deserialize_with = "tolerant")]
    pub effects: ClipEffects,
}

fn yes() -> bool {
    true
}

impl EditClip {
    pub fn new(track_id: Uuid, content: ClipContent, start: EditTime, duration: EditTime, source_start: EditTime) -> Self {
        Self {
            id: Uuid::new_v4(),
            track_id,
            content,
            start,
            duration,
            source_start,
            link_id: None,
            is_enabled: true,
            gain_db: 0.0,
            fade_in: 0,
            fade_out: 0,
            transition: None,
            effects: ClipEffects::default(),
        }
    }
    pub fn end(&self) -> EditTime {
        self.start + self.duration
    }
    pub fn media_id(&self) -> Option<Uuid> {
        self.content.media_id()
    }
    pub fn contains(&self, t: EditTime) -> bool {
        t >= self.start && t < self.end()
    }
    pub fn overlaps(&self, from: EditTime, to: EditTime) -> bool {
        self.start < to && self.end() > from
    }
}

/// Ab `time` sind die Videospuren so angeordnet (eine Live-Anordnung, eine „Szene“).
/// Quellen der Anordnung sind Videospur-IDs.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct SceneCue {
    pub id: Uuid,
    pub time: EditTime,
    #[serde(deserialize_with = "tolerant")]
    pub layout: CompositionModel,
}

impl Default for SceneCue {
    fn default() -> Self {
        Self { id: Uuid::new_v4(), time: 0, layout: CompositionModel::default() }
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct EditSettings {
    #[serde(deserialize_with = "tolerant")]
    pub orientation: Orientation,
    #[serde(deserialize_with = "tolerant")]
    pub resolution: OutputResolution,
    pub frame_rate: u32,
    /// Hinter allem (Szenen haben ihren eigenen).
    pub background: Rgb,
}

impl Default for EditSettings {
    fn default() -> Self {
        Self { orientation: Orientation::Landscape, resolution: OutputResolution::Hd1080, frame_rate: 30, background: Rgb::new(0.0, 0.0, 0.0) }
    }
}

impl EditSettings {
    pub fn size(&self) -> (u32, u32) {
        let (w, h) = self.resolution.landscape_size();
        match self.orientation {
            Orientation::Landscape => (w, h),
            Orientation::Portrait => (h, w),
        }
    }
    pub fn aspect(&self) -> f64 {
        match self.orientation {
            Orientation::Landscape => LANDSCAPE,
            Orientation::Portrait => PORTRAIT,
        }
    }
    /// Länge eines Bildes.
    pub fn frame_ticks(&self) -> EditTime {
        let rate = if FRAME_RATES.contains(&self.frame_rate) { self.frame_rate } else { 30 };
        TICKS / rate as EditTime
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ClipEdge {
    Leading,
    Trailing,
}

/// Wie eine Lücke sich schließen ließe (`EditTimeline::gap_closing`).
#[derive(Clone, Debug)]
pub struct GapClosing {
    pub start: EditTime,
    pub end: EditTime,
    /// So weit rückt alles (0: gar nicht)
    pub amount: EditTime,
    /// Je bewegter Spur: Clips ab dieser Zeit rücken
    pub from: HashMap<Uuid, EditTime>,
}

#[derive(Clone, Debug, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct EditTimeline {
    pub version: u32,
    pub media: Vec<MediaItem>,
    /// V1 … Vn und A1 … An, jeweils in dieser Reihenfolge (V1 ist die unterste Ebene).
    pub tracks: Vec<EditTrack>,
    pub clips: Vec<EditClip>,
    /// Nach Zeit sortiert.
    pub scenes: Vec<SceneCue>,
    pub settings: EditSettings,
    /// Schon auf die Zeitleiste gelegte Aufnahmen.
    pub imported_takes: Vec<Uuid>,
}

impl Default for EditTimeline {
    fn default() -> Self {
        Self { version: 1, media: Vec::new(), tracks: Vec::new(), clips: Vec::new(), scenes: Vec::new(), settings: EditSettings::default(), imported_takes: Vec::new() }
    }
}

impl<'de> Deserialize<'de> for EditTimeline {
    fn deserialize<D: Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
        #[derive(Deserialize, Default)]
        #[serde(default, rename_all = "camelCase")]
        struct Raw {
            #[serde(deserialize_with = "lossy")]
            media: Vec<MediaItem>,
            #[serde(deserialize_with = "lossy")]
            tracks: Vec<EditTrack>,
            #[serde(deserialize_with = "lossy")]
            clips: Vec<EditClip>,
            #[serde(deserialize_with = "lossy")]
            scenes: Vec<SceneCue>,
            #[serde(deserialize_with = "tolerant")]
            settings: EditSettings,
            #[serde(deserialize_with = "tolerant")]
            imported_takes: Vec<Uuid>,
        }
        let v = serde_json::Value::deserialize(d)?;
        let raw: Raw = serde_json::from_value(v).unwrap_or_default();
        let mut t = EditTimeline { media: raw.media, tracks: raw.tracks, clips: raw.clips, scenes: raw.scenes, settings: raw.settings, imported_takes: raw.imported_takes, ..Default::default() };
        if !FRAME_RATES.contains(&t.settings.frame_rate) {
            t.settings.frame_rate = 30;
        }
        // Clips ohne Spur oder Material fallen weg.
        let tracks: HashSet<Uuid> = t.tracks.iter().map(|x| x.id).collect();
        let media: HashSet<Uuid> = t.media.iter().map(|x| x.id).collect();
        t.clips.retain(|c| tracks.contains(&c.track_id) && c.media_id().is_none_or(|m| media.contains(&m)));
        Ok(t)
    }
}

impl EditTimeline {
    pub fn is_empty(&self) -> bool {
        self.clips.is_empty()
    }
    /// Ende des letzten Clips.
    pub fn duration(&self) -> EditTime {
        self.clips.iter().map(|c| c.end()).max().unwrap_or(0)
    }
    pub fn video_tracks(&self) -> Vec<&EditTrack> {
        self.tracks.iter().filter(|t| t.kind == TrackKind::Video).collect()
    }
    pub fn audio_tracks(&self) -> Vec<&EditTrack> {
        self.tracks.iter().filter(|t| t.kind == TrackKind::Audio).collect()
    }
    fn track_ids(&self, kind: TrackKind) -> Vec<Uuid> {
        self.tracks.iter().filter(|t| t.kind == kind).map(|t| t.id).collect()
    }
    pub fn track(&self, id: Uuid) -> Option<&EditTrack> {
        self.tracks.iter().find(|t| t.id == id)
    }
    pub fn media(&self, id: Uuid) -> Option<&MediaItem> {
        self.media.iter().find(|m| m.id == id)
    }
    pub fn clip(&self, id: Uuid) -> Option<&EditClip> {
        self.clips.iter().find(|c| c.id == id)
    }
    pub fn scene(&self, id: Uuid) -> Option<&SceneCue> {
        self.scenes.iter().find(|s| s.id == id)
    }

    /// „V2“, „A1“ oder der eigene Name der Spur.
    pub fn display_name(&self, track: &EditTrack) -> String {
        if !track.name.is_empty() {
            return track.name.clone();
        }
        let n = self.track_ids(track.kind).iter().position(|id| *id == track.id).unwrap_or(0) + 1;
        format!("{}{n}", if track.kind == TrackKind::Video { "V" } else { "A" })
    }

    /// Clips einer Spur in zeitlicher Reihenfolge.
    pub fn clips_on(&self, track_id: Uuid) -> Vec<&EditClip> {
        let mut v: Vec<&EditClip> = self.clips.iter().filter(|c| c.track_id == track_id).collect();
        v.sort_by_key(|c| c.start);
        v
    }

    /// Die mit `id` verknüpften Clips (ohne ihn).
    pub fn partners(&self, id: Uuid) -> Vec<&EditClip> {
        let Some(link) = self.clip(id).and_then(|c| c.link_id) else { return Vec::new() };
        self.clips.iter().filter(|c| c.link_id == Some(link) && c.id != id).collect()
    }

    /// `ids` plus alle damit verknüpften Clips.
    pub fn with_linked(&self, ids: &HashSet<Uuid>) -> HashSet<Uuid> {
        let links: HashSet<Uuid> = self.clips.iter().filter(|c| ids.contains(&c.id)).filter_map(|c| c.link_id).collect();
        let mut out = ids.clone();
        out.extend(self.clips.iter().filter(|c| c.link_id.is_some_and(|l| links.contains(&l))).map(|c| c.id));
        out
    }

    /// Videospuren, die Szenen anordnen: die mit Bildern (nicht nur Text/Logos), hinten → vorn.
    pub fn layout_track_ids(&self) -> Vec<Uuid> {
        let pictured: HashSet<Uuid> = self.clips.iter().filter(|c| !c.content.is_overlay() && c.content.track_kind() == TrackKind::Video).map(|c| c.track_id).collect();
        self.track_ids(TrackKind::Video).into_iter().filter(|id| pictured.contains(id)).collect()
    }

    /// Die Szene, die bei `time` gilt (None vor der ersten).
    pub fn scene_index(&self, time: EditTime) -> Option<usize> {
        self.scenes.iter().rposition(|s| s.time <= time)
    }

    /// Der Teil des Materials, den ein Clip zeigen kann; None für Text, Logos, Bilder.
    pub fn source_limits(&self, clip: &EditClip) -> Option<(EditTime, EditTime)> {
        match &clip.content {
            ClipContent::Video { media } => self.media(*media).map(|m| (m.video_start, m.video_start + m.video_duration)),
            ClipContent::Audio { media, .. } => self.media(*media).map(|m| (m.audio_start, m.audio_start + m.audio_duration)),
            _ => None,
        }
    }

    pub fn snap_to_frame(&self, t: EditTime) -> EditTime {
        let f = self.settings.frame_ticks();
        ((t as f64 / f as f64).round() as EditTime) * f
    }
    pub fn frame_ceil(&self, t: EditTime) -> EditTime {
        let f = self.settings.frame_ticks();
        (t + f - 1).div_euclid(f) * f
    }
    pub fn frame_floor(&self, t: EditTime) -> EditTime {
        let f = self.settings.frame_ticks();
        t.div_euclid(f) * f
    }

    // ---------- Spuren ----------

    /// Die Spur `index` (0 = V1/A1) einer Art; legt Spuren an, bis es sie gibt.
    pub fn ensure_track(&mut self, kind: TrackKind, index: usize) -> Uuid {
        let mut list = self.track_ids(kind);
        while list.len() <= index {
            let t = EditTrack::new(kind);
            list.push(t.id);
            if kind == TrackKind::Video {
                let pos = self.tracks.iter().rposition(|t| t.kind == TrackKind::Video).map(|i| i + 1).unwrap_or(0);
                self.tracks.insert(pos, t);
            } else {
                self.tracks.push(t);
            }
        }
        list[index]
    }

    pub fn add_track(&mut self, kind: TrackKind) -> Uuid {
        let n = self.track_ids(kind).len();
        self.ensure_track(kind, n)
    }

    /// Entfernt eine Spur mit allem darauf.
    pub fn remove_track(&mut self, id: Uuid) {
        self.clips.retain(|c| c.track_id != id);
        self.tracks.retain(|t| t.id != id);
        self.normalize();
    }

    pub fn update_track(&mut self, id: Uuid, change: impl FnOnce(&mut EditTrack)) {
        if let Some(t) = self.tracks.iter_mut().find(|t| t.id == id) {
            change(t);
        }
    }

    /// Index einer Spur unter den Spuren ihrer Art.
    pub fn track_index(&self, id: Uuid) -> Option<usize> {
        let t = self.track(id)?;
        self.track_ids(t.kind).iter().position(|x| *x == id)
    }

    pub fn is_locked(&self, track_id: Uuid) -> bool {
        self.track(track_id).is_some_and(|t| t.is_locked)
    }

    /// Erste Spur einer Art (ab `preferred`), die in `[from, to)` frei ist; sonst eine neue.
    pub fn free_track_index(&self, kind: TrackKind, from: EditTime, to: EditTime, preferred: Option<usize>) -> usize {
        let list: Vec<&EditTrack> = self.tracks.iter().filter(|t| t.kind == kind).collect();
        let free = |i: usize| !list[i].is_locked && !self.clips.iter().any(|c| c.track_id == list[i].id && c.overlaps(from, to));
        if let Some(p) = preferred {
            if p < list.len() && free(p) {
                return p;
            }
        }
        (0..list.len()).find(|i| free(*i)).unwrap_or(list.len())
    }

    /// The first video track from `index` on that is shown – or the one after the last, which
    /// `ensure_track` then makes.
    fn shown_video_index(&self, index: usize) -> usize {
        let video: Vec<&EditTrack> = self.tracks.iter().filter(|t| t.kind == TrackKind::Video).collect();
        (index..video.len()).find(|i| !video[*i].is_off).unwrap_or(video.len().max(index))
    }

    // ---------- Clips platzieren ----------

    /// Räumt `[from, to)` auf einer Spur frei (Überschreiben): Clips werden gekürzt, geteilt oder entfernt.
    pub fn clear_range(&mut self, track_id: Uuid, from: EditTime, to: EditTime, kept: &HashSet<Uuid>) {
        if to <= from {
            return;
        }
        self.clips.retain(|c| !(c.track_id == track_id && !kept.contains(&c.id) && c.start >= from && c.end() <= to));
        let mut added = Vec::new();
        for c in self.clips.iter_mut().filter(|c| c.track_id == track_id && !kept.contains(&c.id)) {
            if !c.overlaps(from, to) {
                continue;
            }
            if c.start < from && c.end() > to {
                let mut right = c.clone();
                right.id = Uuid::new_v4();
                right.link_id = None;
                right.transition = None;
                right.fade_in = 0;
                right.source_start += to - c.start;
                right.start = to;
                right.duration = c.end() - to;
                added.push(right);
                c.duration = from - c.start;
                c.fade_out = 0;
            } else if c.start < from {
                c.duration = from - c.start;
            } else {
                let cut = to - c.start;
                c.start = to;
                c.source_start += cut;
                c.duration -= cut;
                c.transition = None;
            }
        }
        self.clips.extend(added);
    }

    /// Legt Clips über das, was dort liegt.
    pub fn overwrite(&mut self, new: Vec<EditClip>) {
        let ids: HashSet<Uuid> = new.iter().map(|c| c.id).collect();
        for c in &new {
            self.clear_range(c.track_id, c.start, c.end(), &ids);
        }
        self.clips.extend(new);
        self.normalize();
    }

    /// Clips für eine Datei bei `time`: Bild auf Videospur `video_index`, Ton ab Tonspur
    /// `audio_index`, alle verknüpft. Legt Spuren an.
    pub fn make_clips(&mut self, item: &MediaItem, time: EditTime, video_index: usize, audio_index: usize) -> Vec<EditClip> {
        let mut out = Vec::new();
        match item.kind {
            MediaKind::Image => {
                let t = self.ensure_track(TrackKind::Video, video_index);
                out.push(EditClip::new(t, ClipContent::Image { media: item.id }, time, TICKS * 5, 0));
            }
            MediaKind::Movie | MediaKind::Audio => {
                let (from, to) = item.material();
                let tracks: Vec<&AudioTrackInfo> = item.audio_tracks.iter().filter(|a| a.is_enabled).collect();
                let duration = self.frame_floor(to - from);
                if duration <= 0 {
                    return Vec::new();
                }
                if item.has_video() {
                    let t = self.ensure_track(TrackKind::Video, video_index);
                    out.push(EditClip::new(t, ClipContent::Video { media: item.id }, time, duration, from));
                }
                if item.has_audio() {
                    for (k, a) in tracks.iter().enumerate() {
                        let t = self.ensure_track(TrackKind::Audio, audio_index + k);
                        out.push(EditClip::new(t, ClipContent::Audio { media: item.id, track: a.track_id }, time, duration, from));
                    }
                }
            }
        }
        if out.len() > 1 {
            let link = Uuid::new_v4();
            for c in &mut out {
                c.link_id = Some(link);
            }
        }
        out
    }

    /// Fügt eine Datei bei `time` ein (überschreibend), gibt die IDs der neuen Clips zurück.
    pub fn insert(&mut self, item: &MediaItem, time: EditTime, video_index: usize, audio_index: usize) -> Vec<Uuid> {
        if self.media(item.id).is_none() {
            self.media.push(item.clone());
        }
        let new = self.make_clips(item, time.max(0), video_index, audio_index);
        let ids = new.iter().map(|c| c.id).collect();
        self.overwrite(new);
        ids
    }

    /// Text oder Logo über dem Bild bei `time`, auf einer eigenen Spur über allen Bildern dort.
    pub fn insert_overlay(&mut self, content: ClipContent, time: EditTime, duration: EditTime, track_index: Option<usize>) -> Uuid {
        let start = time.max(0);
        let index = track_index.unwrap_or_else(|| {
            let video = self.track_ids(TrackKind::Video);
            let top = video
                .iter()
                .rposition(|t| self.clips.iter().any(|c| c.track_id == *t && !c.content.is_overlay() && c.overlaps(start, start + duration)))
                .map(|i| i as i64)
                .unwrap_or(-1);
            ((top + 1) as usize..video.len())
                .find(|i| !self.clips.iter().any(|c| c.track_id == video[*i] && c.overlaps(start, start + duration)))
                .unwrap_or(video.len())
        });
        let track = self.ensure_track(TrackKind::Video, index);
        let mut clip = EditClip::new(track, content, start, duration, 0);
        clip.fade_in = ticks(0.3);
        clip.fade_out = ticks(0.3);
        let id = clip.id;
        self.overwrite(vec![clip]);
        id
    }

    // ---------- Verschieben ----------

    /// Verschiebt Clips (mit verknüpften) um `delta`. Clips der Art `kind` wandern zusätzlich
    /// `track_offset` Spuren; verknüpfte Partner bleiben auf ihren Spuren. Darunter wird überschrieben.
    pub fn move_clips(&mut self, ids: &HashSet<Uuid>, delta: EditTime, track_offset: i64, kind: TrackKind) {
        let moving: HashSet<Uuid> = self.with_linked(ids).into_iter().filter(|id| self.clip(*id).is_some_and(|c| !self.is_locked(c.track_id))).collect();
        if moving.is_empty() {
            return;
        }
        let earliest = self.clips.iter().filter(|c| moving.contains(&c.id)).map(|c| c.start).min().unwrap_or(0);
        let shift = delta.max(-earliest);
        let originals: Vec<EditClip> = self.clips.iter().filter(|c| moving.contains(&c.id)).cloned().collect();
        // Which of them change their row (the chosen ones of this kind; clips linked to them stay
        // on their tracks), and the row each is on
        let changes_row = |c: &EditClip| ids.contains(&c.id) && c.content.track_kind() == kind;
        let rows: Vec<Option<usize>> = originals.iter().map(|c| self.track_index(c.track_id)).collect();
        // One change of rows for all of them: held at the first track clip by clip, two that lay
        // above each other would end on one track.
        let lowest = originals.iter().zip(&rows).filter(|(c, _)| changes_row(c)).filter_map(|(_, row)| *row).min();
        let mut offset = lowest.map_or(0, |lowest| track_offset.max(-(lowest as i64)));
        // And none of them lands on another one of them (a sound dragged onto the track of the
        // sound it is linked with – they move together in time): then all keep their rows.
        let row_after = |i: usize| rows[i].map(|row| (originals[i].content.track_kind(), if changes_row(&originals[i]) { (row as i64 + offset) as usize } else { row }));
        let collide = (0..originals.len()).any(|a| (a + 1..originals.len()).any(|b| row_after(a).is_some() && row_after(a) == row_after(b) && originals[a].overlaps(originals[b].start, originals[b].end())));
        if collide {
            offset = 0;
        }
        let mut moved = Vec::new();
        for (c, row) in originals.iter().zip(&rows) {
            let mut u = c.clone();
            u.start += shift;
            if offset != 0 && changes_row(c) {
                if let Some(i) = row {
                    u.track_id = self.ensure_track(kind, (*i as i64 + offset).max(0) as usize);
                }
            }
            moved.push(u);
        }
        self.clips.retain(|c| !moving.contains(&c.id));
        self.overwrite(moved);
    }

    // ---------- Trimmen ----------

    /// Bewegt eine Kante eines Clips (und dieselbe Kante verknüpfter Clips, die dort enden) nach
    /// `time`, so weit Material und Nachbarn es erlauben. Gibt zurück, wo die Kante landet.
    pub fn trim(&mut self, id: Uuid, edge: ClipEdge, time: EditTime) -> Option<EditTime> {
        let clip = self.clip(id)?.clone();
        let edge_time = if edge == ClipEdge::Leading { clip.start } else { clip.end() };
        let group: Vec<EditClip> = self
            .clips
            .iter()
            .filter(|m| {
                (m.id == id || (m.link_id.is_some() && m.link_id == clip.link_id))
                    && (if edge == ClipEdge::Leading { m.start } else { m.end() }) == edge_time
                    && !self.is_locked(m.track_id)
            })
            .cloned()
            .collect();
        if group.is_empty() {
            return None;
        }
        let minimum = self.settings.frame_ticks();
        let mut lower: EditTime = 0;
        let mut upper = EditTime::MAX;
        for m in &group {
            let neighbors: Vec<&EditClip> = self.clips.iter().filter(|c| c.track_id == m.track_id && c.id != m.id).collect();
            let limits = self.source_limits(m);
            match edge {
                ClipEdge::Leading => {
                    lower = lower.max(neighbors.iter().filter(|c| c.end() <= m.start).map(|c| c.end()).max().unwrap_or(0));
                    if let Some((s, _)) = limits {
                        lower = lower.max(m.start - (m.source_start - s));
                    }
                    upper = upper.min(m.end() - minimum);
                }
                ClipEdge::Trailing => {
                    upper = upper.min(neighbors.iter().filter(|c| c.start >= m.end()).map(|c| c.start).min().unwrap_or(EditTime::MAX));
                    if let Some((_, e)) = limits {
                        upper = upper.min(m.end() + (e - m.source_start - m.duration));
                    }
                    lower = lower.max(m.start + minimum);
                }
            }
        }
        if lower > upper {
            return None;
        }
        let target = time.clamp(lower, upper);
        let ids: HashSet<Uuid> = group.iter().map(|c| c.id).collect();
        for c in self.clips.iter_mut().filter(|c| ids.contains(&c.id)) {
            match edge {
                ClipEdge::Leading => {
                    let change = target - c.start;
                    c.start = target;
                    c.source_start += change;
                    c.duration -= change;
                }
                ClipEdge::Trailing => c.duration = target - c.start,
            }
        }
        self.normalize();
        Some(target)
    }

    /// Wie weit ein Trimmen gehen kann (für die Vorschau beim Ziehen).
    pub fn trim_limits(&self, id: Uuid, edge: ClipEdge) -> Option<(EditTime, EditTime)> {
        let low = self.clone().trim(id, edge, EditTime::MIN / 4)?;
        let high = self.clone().trim(id, edge, EditTime::MAX / 4)?;
        Some((low, high))
    }

    /// Trimmt die Auswahl (oder die Clips unter dem Abspielkopf) auf `time`.
    pub fn trim_to_playhead(&mut self, ids: &HashSet<Uuid>, edge: ClipEdge, time: EditTime) {
        let targets: Vec<Uuid> = if ids.is_empty() {
            self.clips.iter().filter(|c| c.contains(time) && !self.is_locked(c.track_id)).map(|c| c.id).collect()
        } else {
            ids.iter().copied().collect()
        };
        for id in targets {
            if self.clip(id).is_some_and(|c| c.start < time && c.end() > time) {
                self.trim(id, edge, time);
            }
        }
    }

    // ---------- Teilen ----------

    /// Teilt Clips bei `time`: die Auswahl (mit verknüpften) oder alle Clips auf freien Spuren.
    /// Gibt die IDs der rechten Hälften zurück.
    pub fn split(&mut self, time: EditTime, ids: &HashSet<Uuid>) -> Vec<Uuid> {
        let candidates: HashSet<Uuid> = if ids.is_empty() { self.clips.iter().map(|c| c.id).collect() } else { self.with_linked(ids) };
        let targets: Vec<Uuid> = self.clips.iter().filter(|c| candidates.contains(&c.id) && c.start < time && c.end() > time && !self.is_locked(c.track_id)).map(|c| c.id).collect();
        if targets.is_empty() {
            return Vec::new();
        }
        let mut new_links: HashMap<Uuid, Uuid> = HashMap::new();
        let mut rights = Vec::new();
        for id in targets {
            let Some(c) = self.clips.iter_mut().find(|c| c.id == id) else { continue };
            let mut right = c.clone();
            right.id = Uuid::new_v4();
            right.start = time;
            right.duration = c.end() - time;
            right.source_start = c.source_start + (time - c.start);
            right.transition = None;
            right.fade_in = 0;
            if let Some(l) = c.link_id {
                right.link_id = Some(*new_links.entry(l).or_insert_with(Uuid::new_v4));
            }
            c.duration = time - c.start;
            c.fade_out = 0;
            rights.push(right);
        }
        let out = rights.iter().map(|c| c.id).collect();
        self.clips.extend(rights);
        self.normalize();
        out
    }

    // ---------- Löschen ----------

    /// Entfernt Clips (mit verknüpften). `ripple` schließt die Lücke auf jeder freien Spur.
    pub fn delete(&mut self, ids: &HashSet<Uuid>, ripple: bool) {
        let removing: HashSet<Uuid> = self.with_linked(ids).into_iter().filter(|id| self.clip(*id).is_some_and(|c| !self.is_locked(c.track_id))).collect();
        let ranges: Vec<(EditTime, EditTime)> = self.clips.iter().filter(|c| removing.contains(&c.id)).map(|c| (c.start, c.end())).collect();
        self.clips.retain(|c| !removing.contains(&c.id));
        if ripple {
            for (a, b) in Self::merged(ranges).into_iter().rev() {
                self.close_range(a, b);
            }
        }
        self.normalize();
    }

    /// Entfernt `[from, to)` auf allen freien Spuren und schließt die Lücke.
    pub fn delete_range(&mut self, from: EditTime, to: EditTime) {
        if to <= from {
            return;
        }
        let tracks: Vec<Uuid> = self.tracks.iter().filter(|t| !t.is_locked).map(|t| t.id).collect();
        // Clips the range cuts through: what is left of them on the right is a clip of its own
        // (`clear_range`). The right parts of a picture and its sound still belong together, as
        // after a split – they get a link of their own.
        let through: Vec<(Uuid, Uuid, EditTime)> = self.clips.iter().filter(|c| tracks.contains(&c.track_id) && c.start < from && c.end() > to).filter_map(|c| c.link_id.map(|link| (link, c.track_id, c.source_start + (to - c.start)))).collect();
        let before: HashSet<Uuid> = self.clips.iter().map(|c| c.id).collect();
        for t in tracks {
            self.clear_range(t, from, to, &HashSet::new());
        }
        let mut new_links: HashMap<Uuid, Uuid> = HashMap::new();
        for (link, track, source_start) in through {
            if let Some(right) = self.clips.iter_mut().find(|c| !before.contains(&c.id) && c.track_id == track && c.start == to && c.source_start == source_start) {
                right.link_id = Some(*new_links.entry(link).or_insert_with(Uuid::new_v4));
            }
        }
        // Die Szene, die am Ende des Bereichs gilt, geht am Schnitt weiter.
        if let Some(last) = self.scenes.iter().rposition(|s| s.time >= from && s.time < to) {
            if !self.scenes.iter().any(|s| s.time == to) {
                self.scenes[last].time = to;
            }
            self.scenes.retain(|s| !(s.time >= from && s.time < to));
        }
        self.close_range(from, to);
        self.normalize();
    }

    /// Die leere Strecke auf einer Spur um `time`, wenn sie zwischen Clips liegt.
    pub fn gap(&self, track_id: Uuid, time: EditTime) -> Option<(EditTime, EditTime)> {
        let on = self.clips_on(track_id);
        if on.iter().any(|c| c.contains(time)) {
            return None;
        }
        let next = on.iter().find(|c| c.start > time)?;
        let previous = on.iter().rev().find(|c| c.end() <= time).map(|c| c.end()).unwrap_or(0);
        (next.start > previous).then_some((previous, next.start))
    }

    /// Wie das Schließen der Lücke um `time` ginge: alles danach rückt auf den dort freien Spuren
    /// nach links, und Clips, die mit Verschobenem verknüpft sind, kommen auf ihren Spuren mit. Es
    /// schließt so weit, wie jede bewegte Spur Platz hat – `amount` kann kleiner als die Lücke sein
    /// (0: gar nicht).
    pub fn gap_closing(&self, track_id: Uuid, time: EditTime) -> Option<GapClosing> {
        let (start, end) = self.gap(track_id, time)?;
        // Je bewegter Spur: Clips ab dieser Zeit rücken
        let mut from: HashMap<Uuid, EditTime> = HashMap::new();
        for t in self.tracks.iter().filter(|t| !t.is_locked) {
            if !self.clips.iter().any(|c| c.track_id == t.id && c.overlaps(start, end)) {
                from.insert(t.id, end);
            }
        }
        let mut blocked = false;
        let mut changed = true;
        while changed && !blocked {
            changed = false;
            let moving: Vec<Uuid> = self.clips.iter().filter(|c| from.get(&c.track_id).is_some_and(|f| c.start >= *f)).filter_map(|c| c.link_id).collect();
            for link in moving {
                for partner in self.clips.iter().filter(|c| c.link_id == Some(link)) {
                    if partner.start < from.get(&partner.track_id).copied().unwrap_or(EditTime::MAX) {
                        if self.is_locked(partner.track_id) {
                            blocked = true;
                        }
                        from.insert(partner.track_id, partner.start);
                        changed = true;
                    }
                }
            }
        }
        let mut amount = if blocked { 0 } else { end - start };
        for (track, s) in &from {
            let before = self.clips.iter().filter(|c| c.track_id == *track && c.start < *s).map(|c| c.end()).max().unwrap_or(0);
            amount = amount.min(s - before);
        }
        Some(GapClosing { start, end, amount: amount.max(0), from })
    }

    /// Schließt eine Lücke so weit, wie verknüpfte Clips es erlauben (siehe `gap_closing`). Gibt zurück, wie weit.
    pub fn close_gap(&mut self, track_id: Uuid, time: EditTime) -> EditTime {
        let Some(closing) = self.gap_closing(track_id, time).filter(|c| c.amount > 0) else { return 0 };
        for c in self.clips.iter_mut() {
            if closing.from.get(&c.track_id).is_some_and(|f| c.start >= *f) {
                c.start -= closing.amount;
            }
        }
        for s in self.scenes.iter_mut().filter(|s| s.time >= closing.end) {
            s.time -= closing.amount;
        }
        self.normalize();
        closing.amount
    }

    /// Schiebt alles nach `to` um die Länge nach links – auf jeder freien Spur ohne Inhalt im Bereich.
    fn close_range(&mut self, from: EditTime, to: EditTime) {
        let length = to - from;
        if length <= 0 {
            return;
        }
        let tracks: Vec<Uuid> = self.tracks.iter().filter(|t| !t.is_locked).map(|t| t.id).collect();
        for t in tracks {
            if self.clips.iter().any(|c| c.track_id == t && c.overlaps(from, to)) {
                continue;
            }
            for c in self.clips.iter_mut().filter(|c| c.track_id == t && c.start >= to) {
                c.start -= length;
            }
        }
        for s in self.scenes.iter_mut().filter(|s| s.time >= to) {
            s.time -= length;
        }
    }

    pub fn merged(mut ranges: Vec<(EditTime, EditTime)>) -> Vec<(EditTime, EditTime)> {
        ranges.sort_by_key(|r| r.0);
        let mut out: Vec<(EditTime, EditTime)> = Vec::new();
        for r in ranges {
            match out.last_mut() {
                Some(last) if r.0 <= last.1 => last.1 = last.1.max(r.1),
                _ => out.push(r),
            }
        }
        out
    }

    // ---------- Verknüpfen, ausschalten ----------

    /// Ob `toggle_link` verknüpfen würde: die Clips (mit Gruppen) sind noch nicht eine Gruppe.
    pub fn linking_links(&self, ids: &HashSet<Uuid>) -> bool {
        let groups: HashSet<String> = self.clips.iter().filter(|c| ids.contains(&c.id)).map(|c| c.link_id.map(|l| l.to_string()).unwrap_or_else(|| format!("single:{}", c.id))).collect();
        groups.len() > 1
    }

    /// Verknüpft die Clips samt ihren Gruppen zu einer; sind sie schon eine, wird sie aufgelöst.
    pub fn toggle_link(&mut self, ids: &HashSet<Uuid>) {
        let Some(first) = self.clips.iter().find(|c| ids.contains(&c.id)).cloned() else { return };
        if self.linking_links(ids) {
            let members = self.with_linked(ids);
            let link = Uuid::new_v4();
            for c in self.clips.iter_mut().filter(|c| members.contains(&c.id)) {
                c.link_id = Some(link);
            }
        } else if let Some(link) = first.link_id {
            for c in self.clips.iter_mut().filter(|c| c.link_id == Some(link)) {
                c.link_id = None;
            }
        }
    }

    pub fn set_enabled(&mut self, ids: &HashSet<Uuid>, enabled: bool) {
        for c in self.clips.iter_mut().filter(|c| ids.contains(&c.id)) {
            c.is_enabled = enabled;
        }
    }

    pub fn update_clips(&mut self, ids: &HashSet<Uuid>, mut change: impl FnMut(&mut EditClip)) {
        for c in self.clips.iter_mut().filter(|c| ids.contains(&c.id)) {
            change(c);
        }
        self.normalize();
    }

    // ---------- Übergänge ----------

    /// Der Clip, der genau dort endet, wo `clip` auf seiner Spur beginnt.
    pub fn predecessor(&self, clip: &EditClip) -> Option<&EditClip> {
        self.clips.iter().find(|c| c.track_id == clip.track_id && c.id != clip.id && c.end() == clip.start)
    }
    pub fn successor(&self, clip: &EditClip) -> Option<&EditClip> {
        self.clips.iter().find(|c| c.track_id == clip.track_id && c.id != clip.id && c.start == clip.end())
    }

    /// Übergang an den Schnitten der Auswahl. Eine Kante ohne Nachbarn blendet stattdessen;
    /// verknüpfter Ton am selben Schnitt blendet über.
    pub fn add_transition(&mut self, transition: ClipTransition, ids: &HashSet<Uuid>) {
        let mut incoming: HashSet<Uuid> = HashSet::new();
        let mut fades = Vec::new();
        for c in self.clips.iter().filter(|c| ids.contains(&c.id)) {
            if self.predecessor(c).is_some() {
                incoming.insert(c.id);
            } else if let Some(n) = self.successor(c) {
                incoming.insert(n.id);
            } else {
                fades.push(c.id);
            }
        }
        for id in fades {
            if let Some(c) = self.clips.iter_mut().find(|c| c.id == id) {
                c.fade_in = transition.duration;
                c.fade_out = transition.duration;
            }
        }
        for id in incoming.clone() {
            let Some(c) = self.clip(id) else { continue };
            let start = c.start;
            let partners: Vec<Uuid> = self.partners(id).into_iter().filter(|p| p.start == start && self.predecessor(p).is_some()).map(|p| p.id).collect();
            incoming.extend(partners);
        }
        for c in self.clips.iter_mut().filter(|c| incoming.contains(&c.id)) {
            let mut t = transition;
            if c.content.track_kind() == TrackKind::Audio {
                t.kind = TransitionKind::Dissolve;
            }
            c.transition = Some(t);
        }
        self.normalize();
    }

    /// Der Schnitt, an den ein bei `time` abgelegter Übergang geht: der eingehende Clip.
    pub fn cut_near(&self, track_id: Uuid, time: EditTime, tolerance: EditTime) -> Option<Uuid> {
        self.clips_on(track_id)
            .into_iter()
            .filter(|c| self.predecessor(c).is_some() && (c.start - time).abs() <= tolerance)
            .min_by_key(|c| (c.start - time).abs())
            .map(|c| c.id)
    }

    /// Wie viel Material ein Übergang auf beiden Seiten hat (fehlt es, hält er das erste/letzte Bild).
    pub fn transition_handles(&self, clip: &EditClip) -> (EditTime, EditTime) {
        let (Some(t), Some(prev)) = (clip.transition, self.predecessor(clip)) else { return (0, 0) };
        let half = t.duration / 2;
        let after = self.source_limits(prev).map(|(_, e)| half.min(e - prev.source_start - prev.duration)).unwrap_or(half);
        let before = self.source_limits(clip).map(|(s, _)| half.min(clip.source_start - s)).unwrap_or(half);
        (before.max(0), after.max(0))
    }

    // ---------- Kopieren und Einsetzen ----------

    /// Kopien (mit verknüpften), so dass die erste bei `time` beginnt; neue IDs und Verknüpfungen.
    pub fn duplicates(&self, ids: &HashSet<Uuid>, time: EditTime) -> Vec<EditClip> {
        let all = self.with_linked(ids);
        let source: Vec<&EditClip> = self.clips.iter().filter(|c| all.contains(&c.id)).collect();
        let Some(first) = source.iter().map(|c| c.start).min() else { return Vec::new() };
        let mut links: HashMap<Uuid, Uuid> = HashMap::new();
        source
            .into_iter()
            .map(|c| {
                let mut copy = c.clone();
                copy.id = Uuid::new_v4();
                copy.start = c.start - first + time.max(0);
                copy.transition = None;
                if let Some(l) = c.link_id {
                    copy.link_id = Some(*links.entry(l).or_insert_with(Uuid::new_v4));
                }
                copy
            })
            .collect()
    }

    /// Setzt kopierte Clips ein (auf ihre Spuren, wenn es sie noch gibt).
    pub fn paste(&mut self, copied: &[EditClip], time: EditTime) -> Vec<Uuid> {
        let Some(first) = copied.iter().map(|c| c.start).min() else { return Vec::new() };
        let placed: Vec<EditClip> = copied
            .iter()
            .filter(|c| self.track(c.track_id).is_some())
            .map(|c| {
                let mut copy = c.clone();
                copy.id = Uuid::new_v4();
                copy.start = c.start - first + time.max(0);
                copy
            })
            .collect();
        let ids = placed.iter().map(|c| c.id).collect();
        self.overwrite(placed);
        ids
    }

    // ---------- Szenen ----------

    /// Eine Anordnung der Spuren im Format der Zeitleiste.
    pub fn make_layout(&self, preset: LayoutPreset, primary: Option<Uuid>, base: Option<&CompositionModel>) -> CompositionModel {
        let mut m = base.cloned().unwrap_or_default();
        m.aspect = self.settings.aspect();
        if base.is_none() {
            m.background = self.settings.background;
            m.layers = self
                .layout_track_ids()
                .into_iter()
                .map(|id| {
                    let mut l = LayerPlacement::new(id);
                    l.content_mode = self.preferred_content_mode(id);
                    l
                })
                .collect();
        }
        m.sync_sources(&self.layout_track_ids());
        m.apply(preset, primary, false);
        m.scenes.clear();
        m
    }

    /// Die Anordnung bei `time`: die einer Szene, sonst alle Spuren übereinander.
    pub fn layout_at(&self, time: EditTime) -> CompositionModel {
        match self.scene_index(time) {
            Some(i) => self.scenes[i].layout.clone(),
            None => self.stacked_layout(),
        }
    }

    /// Vor der ersten Szene: jede Spur über das ganze Bild, die oberste vorn.
    pub fn stacked_layout(&self) -> CompositionModel {
        CompositionModel {
            aspect: self.settings.aspect(),
            background: self.settings.background,
            preset: None,
            layers: self
                .layout_track_ids()
                .into_iter()
                .map(|id| {
                    let mut l = LayerPlacement::new(id);
                    l.content_mode = self.preferred_content_mode(id);
                    l
                })
                .collect(),
            ..Default::default()
        }
    }

    /// Füllen wie live – ein Hochformat in einer Querformat-Zeitleiste (oder umgekehrt) ganz zeigen.
    pub fn preferred_content_mode(&self, track_id: Uuid) -> ContentMode {
        let item = self.clips_on(track_id).into_iter().filter_map(|c| c.media_id().and_then(|m| self.media(m))).find(|m| m.width > 0);
        match item {
            Some(m) if (m.aspect() < 1.0) != (self.settings.aspect() < 1.0) => ContentMode::Fit,
            _ => ContentMode::Fill,
        }
    }

    /// Fügt bei `time` eine Szene hinzu (ersetzt eine dort). Ohne Preset: Kopie des Gezeigten.
    pub fn add_scene(&mut self, time: EditTime, preset: Option<LayoutPreset>, primary: Option<Uuid>) -> Uuid {
        let current = self.layout_at(time);
        let in_scene = self.scene_index(time).is_some();
        let layout = if let Some(p) = preset {
            self.make_layout(p, primary.or(current.primary_source_id), if in_scene { Some(&current) } else { None })
        } else if in_scene {
            current
        } else {
            let ids = self.layout_track_ids();
            let top = ids.iter().rev().find(|id| self.clips.iter().any(|c| c.track_id == **id && c.contains(time) && !c.content.is_overlay())).copied();
            self.make_layout(LayoutPreset::Single, primary.or(top).or(ids.last().copied()), None)
        };
        let cue = SceneCue { id: Uuid::new_v4(), time: time.max(0), layout };
        let id = cue.id;
        self.scenes.retain(|s| s.time != cue.time);
        self.scenes.push(cue);
        self.normalize();
        id
    }

    pub fn update_scene(&mut self, id: Uuid, change: impl FnOnce(&mut SceneCue)) {
        if let Some(s) = self.scenes.iter_mut().find(|s| s.id == id) {
            change(s);
        }
        self.normalize();
    }

    /// Gibt einer Szene die Anordnung einer anderen (Bilder, Anordnung, Stil, Hintergrund); ihre
    /// Zeit und wie lange ihr Wechsel dauert bleiben.
    pub fn set_arrangement(&mut self, id: Uuid, layout: &CompositionModel) {
        let Some(s) = self.scenes.iter_mut().find(|s| s.id == id) else { return };
        let mut arrangement = layout.clone();
        arrangement.transition_duration = s.layout.transition_duration;
        s.layout = arrangement;
        self.sync_scenes_to_tracks();
        self.normalize();
    }

    pub fn delete_scene(&mut self, id: Uuid) {
        self.scenes.retain(|s| s.id != id);
    }

    /// Hält jede Szene im Takt mit den Spuren, die Bilder haben.
    pub fn sync_scenes_to_tracks(&mut self) {
        let ids = self.layout_track_ids();
        let aspect = self.settings.aspect();
        for i in 0..self.scenes.len() {
            let layout = self.scenes[i].layout.clone();
            // Dieselben Spuren (in welcher Reihenfolge auch immer – Smart Cut legt ausgeblendete
            // nach hinten) und dasselbe Format: nichts zu tun
            let same = layout.layers.len() == ids.len() && layout.layers.iter().all(|l| ids.contains(&l.source_id));
            if same && (layout.aspect - aspect).abs() <= 0.001 {
                continue;
            }
            let mut m = layout.clone();
            m.set_aspect(aspect);
            m.sync_sources(&ids);
            for l in m.layers.iter_mut() {
                if !layout.layers.iter().any(|o| o.source_id == l.source_id) {
                    l.content_mode = self.preferred_content_mode(l.source_id);
                }
            }
            self.scenes[i].layout = m;
        }
    }

    // ---------- Einrasten ----------

    pub fn snap_targets(&self, excluding: &HashSet<Uuid>, extra: &[EditTime]) -> Vec<EditTime> {
        let mut t: Vec<EditTime> = vec![0];
        for c in self.clips.iter().filter(|c| !excluding.contains(&c.id)) {
            t.push(c.start);
            t.push(c.end());
        }
        t.extend(self.scenes.iter().map(|s| s.time));
        t.extend_from_slice(extra);
        t.sort();
        t.dedup();
        t
    }

    /// Das nächste Ziel innerhalb `tolerance` einer der Zeiten: (Verschiebung, Ziel).
    pub fn snap_shift(times: &[EditTime], targets: &[EditTime], tolerance: EditTime) -> Option<(EditTime, EditTime)> {
        let mut best: Option<(EditTime, EditTime)> = None;
        for &t in times {
            for &target in targets {
                let shift = target - t;
                if shift.abs() <= tolerance && best.is_none_or(|b| shift.abs() < b.0.abs()) {
                    best = Some((shift, target));
                }
            }
        }
        best
    }

    // ---------- Normalisieren ----------

    /// Hält die Zeitleiste nach jeder Änderung stimmig.
    pub fn normalize(&mut self) {
        let tracks: HashSet<Uuid> = self.tracks.iter().map(|t| t.id).collect();
        self.clips.retain(|c| tracks.contains(&c.track_id) && c.duration > 0);
        self.clips.sort_by(|a, b| a.start.cmp(&b.start).then_with(|| a.id.to_string().cmp(&b.id.to_string())));

        // Übergänge nur, wo direkt ein Clip folgt; höchstens so lang wie beide Clips.
        for i in 0..self.clips.len() {
            let Some(mut t) = self.clips[i].transition else { continue };
            match self.predecessor(&self.clips[i]).map(|p| p.duration) {
                None => self.clips[i].transition = None,
                Some(prev) => {
                    t.duration = t.duration.min(self.clips[i].duration).min(prev).max(2);
                    self.clips[i].transition = Some(t);
                }
            }
        }
        // Die Hälften an beiden Enden eines Clips müssen hineinpassen.
        for i in 0..self.clips.len() {
            let c = self.clips[i].clone();
            let in_half = c.transition.map(|t| t.duration).unwrap_or(0) / 2;
            let Some(next) = self.successor(&c).map(|n| n.id) else { continue };
            let Some(ni) = self.clips.iter().position(|x| x.id == next) else { continue };
            let Some(mut t) = self.clips[ni].transition else { continue };
            if in_half + t.duration / 2 > c.duration {
                t.duration = ((c.duration - in_half) * 2).max(2);
                self.clips[ni].transition = Some(t);
            }
        }
        for c in self.clips.iter_mut() {
            let len = c.duration;
            c.fade_in = c.fade_in.max(0).min(len);
            c.fade_out = c.fade_out.max(0).min(len - c.fade_in);
            c.gain_db = c.gain_db.clamp(MIN_GAIN_DB, MAX_CLIP_GAIN_DB);
        }

        self.scenes.retain(|s| s.time >= 0);
        self.scenes.sort_by_key(|s| s.time);
        // Bei gleicher Zeit gewinnt die zuletzt hinzugefügte.
        let mut seen = HashSet::new();
        let mut kept: Vec<SceneCue> = self.scenes.drain(..).rev().filter(|s| seen.insert(s.time)).collect();
        kept.reverse();
        self.scenes = kept;
        self.sync_scenes_to_tracks();
    }

    // ---------- Aufnahmen übernehmen ----------

    /// Puts all files of a take at the end. They ran on one common clock, so each file's time 0
    /// goes to its place on that clock (the start of the take, or later for an output that joined
    /// the take) – that keeps them in sync. Nothing if the take is there already.
    pub fn append_take(&mut self, items: &[MediaItem], take_id: Uuid) -> Vec<Uuid> {
        if self.imported_takes.contains(&take_id) || items.is_empty() {
            return Vec::new();
        }
        let mut ordered: Vec<&MediaItem> = items.iter().filter(|i| i.has_video()).collect();
        ordered.extend(items.iter().filter(|i| !i.has_video() && i.has_audio()));
        // In the order of the take (stable): an output's later file goes on from the end of its earlier one.
        ordered.sort_by_key(|i| i.take_offset);
        // The picture the take begins with decides the format – not one that joined later and
        // only comes first by its name.
        if self.clips.is_empty() {
            if let Some(first) = ordered.iter().find(|i| i.has_video()) {
                self.adopt_format(first);
            }
        }
        let position = self.frame_ceil(self.duration());
        // The take begins with its earliest material; each file keeps its place on the take's
        // clock (one whose output joined later begins further on).
        let first_material = ordered
            .iter()
            .map(|i| i.take_offset + if i.has_video() && i.has_audio() { i.video_start.max(i.audio_start) } else if i.has_video() { i.video_start } else { i.audio_start })
            .min()
            .unwrap_or(0);
        let mut created: Vec<EditClip> = Vec::new();
        let mut placed_sources: Vec<(Option<Uuid>, HashSet<Uuid>)> = Vec::new();
        let mut audio_index = 0;
        let mut video_index = 0;
        let mut first_track: Option<Uuid> = None;
        // An output that went on in a new file during the take keeps its tracks.
        let mut video_track_of_output: HashMap<Uuid, usize> = HashMap::new();
        let mut audio_tracks_of_output: HashMap<Uuid, (usize, usize)> = HashMap::new();
        for item in ordered {
            if self.media(item.id).is_none() {
                self.media.push(item.clone());
            }
            let matches = !item.has_video() || (item.aspect() < 1.0) == (self.settings.aspect() < 1.0);
            let enabled: Vec<&AudioTrackInfo> = item.audio_tracks.iter().filter(|a| a.is_enabled).collect();
            let own_video_track = item.output_id.and_then(|o| video_track_of_output.get(&o).copied());
            let own_audio_tracks = item.output_id.and_then(|o| audio_tracks_of_output.get(&o).copied()).filter(|(_, count)| *count >= enabled.len()).map(|(index, _)| index);
            // Datei im anderen Format: eigene, ausgeblendete Spur über dem Rest. A file in the
            // edit's format goes past hidden tracks: there it would not be seen, and it would cut
            // what lies there.
            let track_index = own_video_track.unwrap_or(if matches { self.shown_video_index(video_index) } else { video_index.max(self.track_ids(TrackKind::Video).len()) });
            let mut clips = self.make_clips(item, position, track_index, own_audio_tracks.unwrap_or(audio_index));
            let offset = clips.first().map(|c| c.source_start).unwrap_or(0);
            for c in clips.iter_mut() {
                c.start = position + item.take_offset + offset - first_material;
            }
            // The same microphone in two files: only the first sounds (the files one output wrote
            // one after the other all sound).
            let mut k = 0;
            for c in clips.iter_mut().filter(|c| c.content.track_kind() == TrackKind::Audio) {
                let sources: HashSet<Uuid> = enabled.get(k).map(|a| a.source_ids.iter().copied().collect()).unwrap_or_default();
                if !sources.is_empty() && placed_sources.iter().any(|(output, placed)| *placed == sources && (output.is_none() || *output != item.output_id)) {
                    c.is_enabled = false;
                } else if !sources.is_empty() {
                    placed_sources.push((item.output_id, sources));
                }
                k += 1;
            }
            if item.has_video() {
                if let Some(v) = clips.iter().find(|c| c.content.track_kind() == TrackKind::Video).map(|c| c.track_id) {
                    if matches {
                        first_track = first_track.or(Some(v));
                        if own_video_track.is_none() {
                            video_index = track_index + 1;
                        }
                    } else {
                        self.update_track(v, |t| t.is_off = true);
                    }
                }
                if let (Some(output), None) = (item.output_id, own_video_track) {
                    video_track_of_output.insert(output, track_index);
                }
            }
            // Where this output went on in a new file, its earlier clip was cut back to a whole
            // frame while this one begins at its exact place: the earlier one runs up to here, as
            // far as its file goes. (A pause between the files is longer than a frame and stays.)
            if item.output_id.is_some() {
                let frame = self.settings.frame_ticks();
                for c in &clips {
                    let before = self.clips.iter().filter(|p| p.track_id == c.track_id && p.end() < c.start && c.start - p.end() < frame && created.iter().any(|x| x.id == p.id)).max_by_key(|p| p.end());
                    let Some(p) = before else { continue };
                    let Some(file) = p.media_id().and_then(|m| self.media(m)) else { continue };
                    if file.output_id != item.output_id {
                        continue;
                    }
                    let more = (c.start - p.end()).min(file.material().1 - (p.source_start + p.duration));
                    if more <= 0 {
                        continue;
                    }
                    // with the clips linked to it, which end at the same place
                    let (id, link, end) = (p.id, p.link_id, p.end());
                    for q in self.clips.iter_mut().filter(|q| q.id == id || (link.is_some() && q.link_id == link && q.end() == end)) {
                        q.duration += more;
                    }
                }
            }
            let audio_count = clips.iter().filter(|c| c.content.track_kind() == TrackKind::Audio).count();
            if own_audio_tracks.is_none() {
                if let (true, Some(output)) = (audio_count > 0, item.output_id) {
                    audio_tracks_of_output.insert(output, (audio_index, audio_count));
                }
                audio_index += audio_count;
            }
            created.extend(clips.iter().cloned());
            self.overwrite(clips);
        }
        self.imported_takes.push(take_id);
        // Mehrere Kameras: mit der ersten im Vollbild beginnen.
        let visible: HashSet<Uuid> = created.iter().filter(|c| c.content.track_kind() == TrackKind::Video && !self.track(c.track_id).is_some_and(|t| t.is_off)).map(|c| c.track_id).collect();
        if visible.len() > 1 {
            if let Some(t) = first_track {
                self.add_scene(position, Some(LayoutPreset::Single), Some(t));
            }
        }
        self.normalize();
        created.iter().map(|c| c.id).collect()
    }

    /// Die erste Aufnahme bestimmt Format, Größe und Bildrate des Schnitts.
    pub fn adopt_format(&mut self, item: &MediaItem) {
        self.settings.orientation = if item.aspect() < 1.0 { Orientation::Portrait } else { Orientation::Landscape };
        let long = item.width.max(item.height) as i64;
        self.settings.resolution = *OutputResolution::ALL.iter().min_by_key(|r| (r.landscape_size().0 as i64 - long).abs()).unwrap_or(&OutputResolution::Hd1080);
        self.settings.frame_rate = frame_rate_near(item.frame_rate);
    }
}
