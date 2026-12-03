//! Schneiden (Mac: `Editor/EditorModel.swift`, `Editor/UI/*`): Auswahl, Ansicht, Abspielen,
//! Rückgängig – jede Änderung geht über `perform`, damit sie sich rückgängig machen lässt.

mod media_cache;
pub mod normalize;
mod panels;
mod timeline;

pub use media_cache::MediaCache;

use crate::app::App;
use crate::theme::Palette;
use eframe::egui;
use mc_engine::player::EditorPlayer;
use mc_model::composition::LayoutPreset;
use mc_model::edit::*;
use mc_model::i18n::tr;
use mc_model::settings::{BackgroundEffectSettings, FilterEffectSettings, LogoOverlaySettings, OverlayPosition, TextOverlaySettings, TextStyle};
use mc_model::Uuid;
use std::collections::HashSet;
use std::path::PathBuf;
use std::sync::mpsc::Receiver;
use std::time::Instant;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Tool {
    Select,
    /// Ein Klick auf einen Clip schneidet ihn dort.
    Blade,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LibraryTab {
    Media,
    Titles,
    Transitions,
    Effects,
}

/// Fertige Text- und Logo-Clips.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TitlePreset {
    NameAndTitle,
    Caption,
    BigTitle,
    Logo,
}

impl TitlePreset {
    pub const ALL: [TitlePreset; 4] = [TitlePreset::NameAndTitle, TitlePreset::Caption, TitlePreset::BigTitle, TitlePreset::Logo];
    pub fn label(self) -> &'static str {
        match self {
            TitlePreset::NameAndTitle => tr("Name & Titel", "Name & Title"),
            TitlePreset::Caption => tr("Bildunterschrift", "Caption"),
            TitlePreset::BigTitle => tr("Großer Titel", "Big Title"),
            TitlePreset::Logo => "Logo",
        }
    }
    pub fn content(self) -> ClipContent {
        let mut t = TextOverlaySettings::default();
        match self {
            TitlePreset::NameAndTitle => {
                t.title = tr("Dein Name", "Your Name").into();
                t.subtitle = tr("Titel oder Thema", "Title or topic").into();
            }
            TitlePreset::Caption => {
                t.title = tr("Bildunterschrift", "Caption").into();
                t.style = TextStyle::Box;
                t.position = OverlayPosition::Bottom;
                t.size = 0.045;
            }
            TitlePreset::BigTitle => {
                t.title = tr("Titel", "Title").into();
                t.style = TextStyle::Shadow;
                t.position = OverlayPosition::Center;
                t.size = 0.1;
            }
            TitlePreset::Logo => {
                let logo = std::fs::read_dir(mc_engine::overlay_image::logos_folder())
                    .ok()
                    .and_then(|d| d.filter_map(|e| e.ok()).map(|e| e.file_name().to_string_lossy().to_string()).last());
                return ClipContent::Logo(LogoOverlaySettings { logo, ..Default::default() });
            }
        }
        ClipContent::Title(t)
    }
}

/// Bildeffekte, die ein Clip haben kann.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ClipEffectKind {
    Mirror,
    Filter,
    Background,
}

impl ClipEffectKind {
    pub const ALL: [ClipEffectKind; 3] = [ClipEffectKind::Mirror, ClipEffectKind::Filter, ClipEffectKind::Background];
    pub fn label(self) -> &'static str {
        match self {
            ClipEffectKind::Mirror => tr("Spiegeln", "Mirror"),
            ClipEffectKind::Filter => "Filter",
            ClipEffectKind::Background => tr("Hintergrund", "Background"),
        }
    }
    pub fn node_kind(self) -> mc_model::NodeKind {
        match self {
            ClipEffectKind::Mirror => mc_model::NodeKind::MirrorEffect,
            ClipEffectKind::Filter => mc_model::NodeKind::FilterEffect,
            ClipEffectKind::Background => mc_model::NodeKind::BackgroundEffect,
        }
    }
}

/// Was aus der Bibliothek gezogen wird.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DragItem {
    Media(Uuid),
    Title(TitlePreset),
    Transition(TransitionKind),
    Effect(ClipEffectKind),
}

/// Laufendes Ziehen auf der Zeitleiste (Vorschau bis zum Loslassen = ein Rückgängig-Schritt).
#[derive(Clone)]
pub enum Drag {
    None,
    Scrub,
    Move { ids: HashSet<Uuid>, base: EditTimeline, kind: TrackKind, start_row: usize },
    Trim { id: Uuid, edge: ClipEdge, base: EditTimeline, edge_time: EditTime },
    Fade { id: Uuid, fade_in: bool, base: EditTimeline },
    Scene { id: Uuid, base: EditTimeline, start: EditTime },
    Marquee { base: HashSet<Uuid> },
}

pub struct EditorState {
    pub player: Option<EditorPlayer>,
    undo: Vec<(EditTimeline, String)>,
    redo: Vec<(EditTimeline, String)>,
    coalesce: Option<(String, Instant)>,
    pub selected_clips: HashSet<Uuid>,
    pub selected_scene: Option<Uuid>,
    pub selected_transition: Option<Uuid>,
    pub selected_gap: Option<(Uuid, EditTime)>,
    pub in_point: Option<EditTime>,
    pub out_point: Option<EditTime>,
    pub pps: f32,
    pub scroll_x: f32,
    pub scroll_y: f32,
    pub lane_width: f32,
    pub tool: Tool,
    pub blade_time: Option<EditTime>,
    pub snapping: bool,
    pub library_tab: LibraryTab,
    pub show_library: bool,
    pub show_inspector: bool,
    pub timeline_height: f32,
    pub preview: Option<EditTimeline>,
    pub snap_line: Option<EditTime>,
    pub marquee: Option<egui::Rect>,
    pub drag: Drag,
    pub drag_start: egui::Pos2,
    pub drag_moved: bool,
    clipboard: Vec<EditClip>,
    /// Die Anordnung einer Szene, kopiert, um sie einer anderen zu geben
    pub copied_arrangement: Option<mc_model::CompositionModel>,
    /// The notice at the bottom of the edit: its text, since when, for how long (seconds)
    pub notice: Option<(String, Instant, f32)>,
    importing: Vec<Receiver<ImportResult>>,
    pub media: MediaCache,
    pub zoom_fit_pending: bool,
    pub export: crate::export_view::ExportState,
    /// Schnitt → „Smart-Schnitt …“: offen, und die Einstellungen für den Vorschnitt
    pub smart_cut_open: bool,
    pub smart_cut: mc_model::composition::LayoutAutomation,
    /// Edit → "Normalize Audio …"
    pub normalize: normalize::NormalizeState,
    /// Untertitel aus Sprache: laufende Erkennung, Sprache, letzter Fehler
    pub captions: Option<(std::sync::Arc<mc_engine::transcription::TranscriptionProgress>, Receiver<Result<Vec<mc_model::captions::TimedWord>, String>>)>,
    pub caption_language: String,
    pub caption_error: Option<String>,
    /// Spurfläche auf dem Bildschirm (für Dateien aus dem Dateimanager)
    pub lanes_rect: Option<egui::Rect>,
    pub drop_preview: Option<egui::Rect>,
    pub menu_at: Option<egui::Pos2>,
    /// Szene im Betrachter anordnen: gewählte Ebene (Spur) und laufendes Ziehen (Ebene, Griff)
    pub scene_layer: Option<Uuid>,
    pub scene_drag: Option<(Uuid, u8)>,
}

pub enum ImportResult {
    Files { items: Vec<MediaItem>, failed: usize, place: Option<(EditTime, Option<usize>, Option<usize>)> },
    Take { items: Vec<MediaItem>, take: Uuid },
}

impl Default for EditorState {
    fn default() -> Self {
        EditorState {
            player: None,
            undo: Vec::new(),
            redo: Vec::new(),
            coalesce: None,
            selected_clips: HashSet::new(),
            selected_scene: None,
            selected_transition: None,
            selected_gap: None,
            in_point: None,
            out_point: None,
            pps: 40.0,
            scroll_x: 0.0,
            scroll_y: 0.0,
            lane_width: 800.0,
            tool: Tool::Select,
            blade_time: None,
            snapping: true,
            library_tab: LibraryTab::Media,
            show_library: true,
            show_inspector: true,
            timeline_height: 320.0,
            preview: None,
            snap_line: None,
            marquee: None,
            drag: Drag::None,
            drag_start: egui::Pos2::ZERO,
            drag_moved: false,
            clipboard: Vec::new(),
            copied_arrangement: None,
            notice: None,
            importing: Vec::new(),
            media: MediaCache::default(),
            zoom_fit_pending: false,
            export: Default::default(),
            smart_cut_open: false,
            smart_cut: Default::default(),
            normalize: Default::default(),
            captions: None,
            caption_language: if mc_model::i18n::lang() == mc_model::i18n::Lang::De { "de".into() } else { "en".into() },
            caption_error: None,
            lanes_rect: None,
            drop_preview: None,
            menu_at: None,
            scene_layer: None,
            scene_drag: None,
        }
    }
}

pub const ZOOM_MAX: f32 = 600.0;

/// „00:00:12:15“ (Stunden, Minuten, Sekunden, Bilder).
pub fn timecode(t: EditTime, fps: u32) -> String {
    let fps = fps.max(1) as i64;
    let frames = t.max(0) * fps / TICKS;
    let s = frames / fps;
    format!("{:02}:{:02}:{:02}:{:02}", s / 3600, (s / 60) % 60, s % 60, frames % fps)
}

/// „0:25“ bzw. „1:02:03“.
pub fn short_time(seconds: f64) -> String {
    let t = seconds.round() as i64;
    if t >= 3600 {
        format!("{}:{:02}:{:02}", t / 3600, (t / 60) % 60, t % 60)
    } else {
        format!("{}:{:02}", t / 60, t % 60)
    }
}

impl EditorState {
    /// Ausgewählte Clips samt verknüpften (sie werden zusammen bearbeitet).
    pub fn displayed_selection(&self, tl: &EditTimeline) -> HashSet<Uuid> {
        tl.with_linked(&self.selected_clips)
    }

    pub fn x_of(&self, t: EditTime) -> f32 {
        seconds(t) as f32 * self.pps - self.scroll_x
    }

    pub fn time_at(&self, x: f32) -> EditTime {
        ticks(((x + self.scroll_x) / self.pps) as f64)
    }

    pub fn select_clips(&mut self, ids: HashSet<Uuid>) {
        self.selected_clips = ids;
        self.selected_scene = None;
        self.selected_transition = None;
        self.selected_gap = None;
    }

    pub fn select_scene(&mut self, id: Option<Uuid>) {
        if id != self.selected_scene {
            self.scene_layer = None;
        }
        self.select_clips(HashSet::new());
        self.selected_scene = id;
    }

    /// Ein Klick ins Bild: die Szene am Abspielkopf wird gewählt (zum Anordnen) und das Bild unter
    /// dem Zeiger – `x`, `y` normiert im Bild.
    pub fn pick_in_viewer(&mut self, tl: &EditTimeline, x: f64, y: f64) {
        let Some(i) = tl.scene_index(self.playhead()) else { return };
        let cue = &tl.scenes[i];
        self.select_scene(Some(cue.id));
        // Von vorn nach hinten: die letzte sichtbare Ebene, die den Punkt enthält
        self.scene_layer = cue.layout.layers.iter().rev().find(|l| l.is_visible && x >= l.frame.x && x < l.frame.max_x() && y >= l.frame.y && y < l.frame.max_y()).map(|l| l.source_id);
    }

    pub fn select_transition(&mut self, id: Uuid) {
        self.select_clips(HashSet::new());
        self.selected_transition = Some(id);
    }

    pub fn select_gap(&mut self, track: Uuid, t: EditTime) {
        self.select_clips(HashSet::new());
        self.selected_gap = Some((track, t));
    }

    pub fn clear_selection(&mut self) {
        self.select_clips(HashSet::new());
    }

    /// Klick: nur diesen Clip; Umschalt fügt hinzu, Strg schaltet um.
    pub fn click_clip(&mut self, tl: &EditTimeline, id: Uuid, extend: bool, toggle: bool) {
        if toggle {
            let mut clips = self.selected_clips.clone();
            if self.displayed_selection(tl).contains(&id) {
                for x in tl.with_linked(&[id].into_iter().collect()) {
                    clips.remove(&x);
                }
            } else {
                clips.insert(id);
            }
            self.select_clips(clips);
        } else if extend {
            let mut clips = self.selected_clips.clone();
            clips.insert(id);
            self.select_clips(clips);
        } else if !self.displayed_selection(tl).contains(&id) {
            self.select_clips([id].into_iter().collect());
        }
    }

    pub fn show(&mut self, text: impl Into<String>) {
        self.show_for(text, 4.0);
    }

    /// A notice that stays for `seconds` (longer sentences take longer to read).
    pub fn show_for(&mut self, text: impl Into<String>, seconds: f32) {
        self.notice = Some((text.into(), Instant::now(), seconds));
    }

    pub fn marked_range(&self) -> Option<(EditTime, EditTime)> {
        match (self.in_point, self.out_point) {
            (Some(a), Some(b)) if b > a => Some((a, b)),
            _ => None,
        }
    }

    /// Is a take or file still being read for the timeline?
    pub fn is_importing(&self) -> bool {
        !self.importing.is_empty()
    }

    pub fn can_undo(&self) -> bool {
        !self.undo.is_empty()
    }
    pub fn can_redo(&self) -> bool {
        !self.redo.is_empty()
    }
    pub fn undo_name(&self) -> Option<&str> {
        self.undo.last().map(|(_, n)| n.as_str())
    }
    pub fn redo_name(&self) -> Option<&str> {
        self.redo.last().map(|(_, n)| n.as_str())
    }

    pub fn playhead(&self) -> EditTime {
        self.player.as_ref().map(|p| p.position()).unwrap_or(0)
    }

    /// Ein neues oder geöffnetes Projekt: nichts zum Rückgängigmachen.
    pub fn reset(&mut self) {
        self.undo.clear();
        self.redo.clear();
        self.clear_selection();
        self.in_point = None;
        self.out_point = None;
        self.scroll_x = 0.0;
        self.scroll_y = 0.0;
        // Files still being read for the last project's edit do not come into this one
        self.importing.clear();
        self.preview = None;
        if let Some(p) = &self.player {
            // (a seek alone would go on playing, from the start)
            p.pause();
            p.seek(0);
        }
    }
}

impl App {
    /// Den Schnitt ändern (ein Rückgängig-Schritt; gleiche `coalesce`-Schlüssel innerhalb 1,5 s
    /// werden zusammengefasst, z. B. Schieberegler).
    pub fn perform(&mut self, name: &str, coalesce: Option<&str>, change: impl FnOnce(&mut EditTimeline)) {
        let mut updated = self.project.edit.clone();
        change(&mut updated);
        self.commit(updated, name, coalesce);
    }

    pub fn commit(&mut self, updated: EditTimeline, name: &str, coalesce: Option<&str>) {
        if updated == self.project.edit {
            return;
        }
        let now = Instant::now();
        let merge = match (&self.editor.coalesce, coalesce) {
            (Some((k, t)), Some(c)) => k == c && now.duration_since(*t).as_secs_f64() < 1.5,
            _ => false,
        };
        self.editor.coalesce = coalesce.map(|c| (c.to_string(), now));
        if !merge {
            let previous = std::mem::replace(&mut self.project.edit, updated);
            self.editor.undo.push((previous, name.to_string()));
            if self.editor.undo.len() > 200 {
                self.editor.undo.remove(0);
            }
            self.editor.redo.clear();
        } else {
            self.project.edit = updated;
        }
        self.after_edit();
    }

    fn after_edit(&mut self) {
        self.prune_selection();
        self.edited();
    }

    pub fn undo(&mut self) {
        if let Some((tl, name)) = self.editor.undo.pop() {
            let current = std::mem::replace(&mut self.project.edit, tl);
            self.editor.redo.push((current, name));
            self.editor.coalesce = None;
            self.after_edit();
        }
    }

    pub fn redo(&mut self) {
        if let Some((tl, name)) = self.editor.redo.pop() {
            let current = std::mem::replace(&mut self.project.edit, tl);
            self.editor.undo.push((current, name));
            self.editor.coalesce = None;
            self.after_edit();
        }
    }

    fn prune_selection(&mut self) {
        let tl = &self.project.edit;
        let e = &mut self.editor;
        e.selected_clips.retain(|id| tl.clip(*id).is_some());
        if e.selected_scene.is_some_and(|s| tl.scene(s).is_none()) {
            e.selected_scene = None;
        }
        if e.selected_transition.is_some_and(|c| tl.clip(c).is_none_or(|c| c.transition.is_none())) {
            e.selected_transition = None;
        }
        if e.selected_gap.is_some_and(|(t, x)| tl.gap(t, x).is_none()) {
            e.selected_gap = None;
        }
    }

    /// Der Schnitt, wie er gezeigt wird (beim Ziehen die Vorschau).
    pub fn shown_edit(&self) -> &EditTimeline {
        self.editor.preview.as_ref().unwrap_or(&self.project.edit)
    }

    pub fn seek(&mut self, t: EditTime) {
        let d = self.project.edit.duration();
        if let Some(p) = &self.editor.player {
            p.seek(t.clamp(0, d.max(0)));
        }
    }

    pub fn step(&mut self, frames: i64) {
        if let Some(p) = &self.editor.player {
            p.pause();
        }
        let tl = &self.project.edit;
        let t = tl.snap_to_frame(self.editor.playhead()) + frames * tl.settings.frame_ticks();
        self.seek(t);
        self.reveal(self.editor.playhead());
    }

    /// ↑/↓: der vorige oder nächste Schnitt auf irgendeiner Spur.
    pub fn jump_to_edit(&mut self, next: bool) {
        let tl = &self.project.edit;
        let mut edges: Vec<EditTime> = vec![0, tl.duration()];
        for c in &tl.clips {
            edges.push(c.start);
            edges.push(c.end());
        }
        edges.extend(tl.scenes.iter().map(|s| s.time));
        let now = self.editor.playhead();
        let target = if next { edges.into_iter().filter(|e| *e > now).min() } else { edges.into_iter().filter(|e| *e < now).max() };
        if let Some(t) = target {
            if let Some(p) = &self.editor.player {
                p.pause();
            }
            self.seek(t);
            self.reveal(t);
        }
    }

    pub fn zoom(&mut self, factor: f32, anchor_x: Option<f32>) {
        let limits = self.zoom_limits();
        let e = &mut self.editor;
        let anchor = anchor_x.unwrap_or_else(|| e.x_of(e.playhead()).clamp(0.0, e.lane_width));
        let anchor_time = (anchor + e.scroll_x) / e.pps;
        e.pps = (e.pps * factor).clamp(limits.0, limits.1);
        e.scroll_x = (anchor_time * e.pps - anchor).max(0.0);
    }

    /// Wie weit man zoomen kann: hinaus bis zum ganzen Schnitt mit etwas Platz nach seinem Ende
    /// (wie lang er auch ist), hinein bis `ZOOM_MAX`.
    pub fn zoom_limits(&self) -> (f32, f32) {
        let secs = seconds(self.project.edit.duration()).max(5.0) as f32 * 1.05;
        let whole = (self.editor.lane_width - 20.0) / secs;
        (whole.clamp(0.01, ZOOM_MAX / 2.0), ZOOM_MAX)
    }

    /// Der ganze Schnitt mit etwas Platz nach seinem Ende – das linke Ende des Zoom-Reglers.
    pub fn zoom_to_fit(&mut self) {
        let (min, _) = self.zoom_limits();
        let e = &mut self.editor;
        e.pps = min;
        e.scroll_x = 0.0;
    }

    /// Scrollt, bis `t` sichtbar ist.
    pub fn reveal(&mut self, t: EditTime) {
        let e = &mut self.editor;
        let x = e.x_of(t);
        if x < 0.0 || x > e.lane_width - 20.0 {
            e.scroll_x = (seconds(t) as f32 * e.pps - e.lane_width * 0.1).max(0.0);
        }
    }

    // ---------- Befehle ----------

    pub fn split_at_playhead(&mut self) {
        let ids = self.editor.selected_clips.clone();
        let t = self.editor.playhead();
        self.split_at(t, ids);
    }

    pub fn split_at(&mut self, t: EditTime, ids: HashSet<Uuid>) {
        let at = self.project.edit.snap_to_frame(t);
        self.perform(tr("Teilen", "Split"), None, |tl| {
            tl.split(at, &ids);
        });
    }

    /// Entf: gewählte Lücke, Übergang, Szene oder Clips – oder der markierte Bereich.
    pub fn delete_selection(&mut self, ripple: bool) {
        if let Some((track, t)) = self.editor.selected_gap {
            let Some(closing) = self.project.edit.gap_closing(track, t) else { return };
            if closing.amount == 0 {
                self.editor.show(tr(
                    "Diese Lücke lässt sich nicht schließen: Verknüpfte Clips dahinter haben keinen Platz zum Rücken.",
                    "This gap can't be closed: linked clips behind it have no room to move.",
                ));
                return;
            }
            self.perform(tr("Lücke schließen", "Close Gap"), None, |tl| {
                tl.close_gap(track, t);
            });
            if closing.amount < closing.end - closing.start {
                let s = closing.amount as f64 / mc_model::edit::TICKS as f64;
                self.editor.show(match mc_model::i18n::lang() {
                    mc_model::i18n::Lang::De => format!("Um {} s geschlossen – verknüpfte Clips behalten den Rest, damit Bild und Ton synchron bleiben.", format!("{s:.1}").replace('.', ",")),
                    _ => format!("Closed by {s:.1} s – linked clips keep the rest so picture and sound stay in sync."),
                });
            }
            self.editor.selected_gap = None;
        } else if let Some(id) = self.editor.selected_transition {
            self.perform(tr("Übergang entfernen", "Remove Transition"), None, |tl| {
                let start = tl.clip(id).map(|c| c.start);
                let ids: HashSet<Uuid> = tl.with_linked(&[id].into_iter().collect()).into_iter().filter(|x| tl.clip(*x).map(|c| c.start) == start).collect();
                tl.update_clips(&ids, |c| c.transition = None);
            });
            self.editor.selected_transition = None;
        } else if let Some(scene) = self.editor.selected_scene {
            self.perform(tr("Szene löschen", "Delete Scene"), None, |tl| tl.delete_scene(scene));
            self.editor.select_scene(None);
        } else if !self.editor.selected_clips.is_empty() {
            let ids = self.editor.selected_clips.clone();
            self.perform(if ripple { tr("Löschen und Lücke schließen", "Delete and Close Gap") } else { tr("Löschen", "Delete") }, None, |tl| tl.delete(&ids, ripple));
            self.editor.selected_clips.clear();
        } else if let Some((a, b)) = self.editor.marked_range() {
            self.perform(tr("Bereich herausschneiden", "Cut Out Range"), None, |tl| tl.delete_range(a, b));
            self.editor.in_point = None;
            self.editor.out_point = None;
            self.seek(a);
        }
    }

    pub fn link_would_link(&self) -> bool {
        self.project.edit.linking_links(&self.editor.selected_clips)
    }

    pub fn toggle_link(&mut self) {
        let ids = self.editor.selected_clips.clone();
        let link = self.link_would_link();
        self.perform(if link { tr("Verknüpfen", "Link") } else { tr("Verknüpfung lösen", "Unlink") }, None, |tl| tl.toggle_link(&ids));
        if link && ids.len() > 1 {
            self.editor.show(tr("Verknüpft: Sie bewegen, trimmen und teilen sich jetzt gemeinsam.", "Linked: they now move, trim and split together."));
        }
    }

    pub fn selection_is_enabled(&self) -> bool {
        !self.project.edit.clips.iter().any(|c| self.editor.selected_clips.contains(&c.id) && !c.is_enabled)
    }

    pub fn toggle_enabled(&mut self) {
        let ids = self.editor.displayed_selection(&self.project.edit);
        let enable = !self.selection_is_enabled();
        self.perform(if enable { tr("Einschalten", "Switch On") } else { tr("Ausschalten", "Switch Off") }, None, |tl| tl.set_enabled(&ids, enable));
    }

    pub fn add_transition(&mut self, kind: TransitionKind, to: Option<HashSet<Uuid>>) {
        let mut targets = to.unwrap_or_else(|| self.editor.selected_clips.clone());
        if targets.is_empty() {
            // Der Schnitt am Abspielkopf auf jeder Spur
            let tl = &self.project.edit;
            let tolerance = ticks((12.0 / self.editor.pps) as f64).max(tl.settings.frame_ticks() * 3);
            let ph = self.editor.playhead();
            for t in &tl.tracks {
                if let Some(cut) = tl.cut_near(t.id, ph, tolerance) {
                    targets.insert(cut);
                }
            }
        }
        if targets.is_empty() {
            self.editor.show(tr("Wähle einen Clip oder stell den Abspielkopf an einen Schnitt.", "Select a clip, or move the playhead to a cut."));
            return;
        }
        let t2 = targets.clone();
        self.perform(tr("Übergang hinzufügen", "Add Transition"), None, |tl| tl.add_transition(ClipTransition::new(kind, ClipTransition::DEFAULT_DURATION), &t2));
        if targets.len() == 1 {
            let id = *targets.iter().next().unwrap();
            if self.project.edit.clip(id).is_some_and(|c| c.transition.is_some()) {
                self.editor.select_transition(id);
            }
        }
    }

    pub fn trim_to_playhead(&mut self, edge: ClipEdge) {
        let ids = self.editor.selected_clips.clone();
        let t = self.editor.playhead();
        self.perform(if edge == ClipEdge::Leading { tr("Anfang trimmen", "Trim Start") } else { tr("Ende trimmen", "Trim End") }, None, |tl| tl.trim_to_playhead(&ids, edge, t));
    }

    pub fn copy_selection(&mut self) {
        // Eine gewählte Szene (und keine Clips): ihre Anordnung
        if self.editor.selected_clips.is_empty() {
            if let Some(scene) = self.editor.selected_scene {
                self.copy_arrangement(scene);
                return;
            }
        }
        self.editor.clipboard = self.project.edit.duplicates(&self.editor.selected_clips, 0);
    }

    pub fn copy_arrangement(&mut self, scene: Uuid) {
        let Some(layout) = self.project.edit.scene(scene).map(|s| s.layout.clone()) else { return };
        self.editor.copied_arrangement = Some(layout);
        self.editor.show(tr("Anordnung kopiert – rechtsklicke eine andere Szene, um sie einzusetzen.", "Arrangement copied – right-click another scene to paste it."));
    }

    pub fn paste_arrangement(&mut self, scene: Uuid) {
        let Some(layout) = self.editor.copied_arrangement.clone() else { return };
        if self.project.edit.scene(scene).is_none() {
            return;
        }
        self.perform(tr("Anordnung einsetzen", "Paste Arrangement"), None, |tl| tl.set_arrangement(scene, &layout));
    }

    pub fn cut_selection(&mut self) {
        self.copy_selection();
        self.delete_selection(false);
    }

    pub fn paste(&mut self) {
        // Eine gewählte Szene nimmt eine kopierte Anordnung
        if self.editor.selected_clips.is_empty() && self.editor.copied_arrangement.is_some() {
            if let Some(scene) = self.editor.selected_scene {
                self.paste_arrangement(scene);
                return;
            }
        }
        if self.editor.clipboard.is_empty() {
            return;
        }
        // Neue IDs und Verknüpfungen: zweimal einsetzen gibt zwei unabhängige Sätze.
        let mut links = std::collections::HashMap::new();
        let copies: Vec<EditClip> = self
            .editor
            .clipboard
            .iter()
            .map(|c| {
                let mut x = c.clone();
                x.id = Uuid::new_v4();
                x.link_id = c.link_id.map(|l| *links.entry(l).or_insert_with(Uuid::new_v4));
                x
            })
            .collect();
        let t = self.editor.playhead();
        let mut pasted = Vec::new();
        self.perform(tr("Einsetzen", "Paste"), None, |tl| pasted = tl.paste(&copies, t));
        self.editor.select_clips(pasted.into_iter().collect());
    }

    pub fn duplicate(&mut self) {
        let ids = self.editor.selected_clips.clone();
        let tl = &self.project.edit;
        let linked = tl.with_linked(&ids);
        let Some(end) = tl.clips.iter().filter(|c| linked.contains(&c.id)).map(|c| c.end()).max() else { return };
        let mut placed = Vec::new();
        self.perform(tr("Duplizieren", "Duplicate"), None, |tl| {
            let d = tl.duplicates(&ids, end);
            placed = tl.paste(&d, end);
        });
        self.editor.select_clips(placed.into_iter().collect());
    }

    pub fn add_scene(&mut self, preset: Option<LayoutPreset>, at: Option<EditTime>) {
        if self.project.edit.layout_track_ids().is_empty() {
            self.editor.show(tr("Szenen ordnen Videospuren an – leg zuerst Video an.", "Scenes arrange video tracks – add some video first."));
            return;
        }
        let at = self.project.edit.snap_to_frame(at.unwrap_or_else(|| self.editor.playhead()));
        let mut id = None;
        self.perform(tr("Szene hinzufügen", "Add Scene"), None, |tl| id = Some(tl.add_scene(at, preset, None)));
        if let Some(id) = id {
            self.focus_scene(id);
        }
    }

    /// Szene wählen und zeigen: der Abspielkopf springt hinein, wenn er woanders steht.
    pub fn focus_scene(&mut self, id: Uuid) {
        self.editor.select_scene(Some(id));
        let tl = &self.project.edit;
        let Some(i) = tl.scenes.iter().position(|s| s.id == id) else { return };
        let cue = &tl.scenes[i];
        let frame = tl.settings.frame_ticks();
        let end = tl.scenes.get(i + 1).map(|s| s.time).unwrap_or_else(|| tl.duration().max(cue.time + frame));
        let ph = self.editor.playhead();
        if ph >= cue.time && ph < end {
            return;
        }
        let settled = cue.time + ticks(cue.layout.transition_duration) + frame;
        let target = settled.min((end - frame).max(cue.time));
        if let Some(p) = &self.editor.player {
            p.pause();
        }
        self.seek(target);
    }

    pub fn apply_to_scene(&mut self, id: Uuid, preset: LayoutPreset, primary: Option<Uuid>) {
        self.perform(tr("Szene ändern", "Change Scene"), None, |tl| {
            let Some(cue) = tl.scene(id).cloned() else { return };
            let layout = tl.make_layout(preset, primary.or(cue.layout.primary_source_id), Some(&cue.layout));
            tl.update_scene(id, |s| s.layout = layout);
        });
    }

    pub fn mark_in(&mut self) {
        self.editor.clear_selection();
        let ph = self.editor.playhead();
        self.editor.in_point = Some(ph);
        if self.editor.out_point.is_some_and(|o| o <= ph) {
            self.editor.out_point = None;
        }
    }

    pub fn mark_out(&mut self) {
        self.editor.clear_selection();
        let ph = self.editor.playhead();
        self.editor.out_point = Some(ph);
        if self.editor.in_point.is_some_and(|i| i >= ph) {
            self.editor.in_point = None;
        }
    }

    pub fn add_media(&mut self, media: Uuid, at: EditTime, video_index: usize, audio_index: usize) {
        let Some(item) = self.project.edit.media(media).cloned() else { return };
        let at = self.project.edit.snap_to_frame(at);
        let mut ids = Vec::new();
        self.perform(tr("Clip hinzufügen", "Add Clip"), None, |tl| ids = tl.insert(&item, at, video_index, audio_index));
        self.editor.select_clips(ids.into_iter().collect());
    }

    pub fn append_media(&mut self, media: Uuid) {
        let at = self.project.edit.frame_ceil(self.project.edit.duration());
        self.add_media(media, at, 0, 0);
    }

    pub fn add_title(&mut self, preset: TitlePreset, at: Option<EditTime>, track_index: Option<usize>) {
        let at = self.project.edit.snap_to_frame(at.unwrap_or_else(|| self.editor.playhead()));
        let mut id = None;
        self.perform(tr("Titel hinzufügen", "Add Title"), None, |tl| id = Some(tl.insert_overlay(preset.content(), at, 4 * TICKS, track_index)));
        if let Some(id) = id {
            self.editor.select_clips([id].into_iter().collect());
        }
    }

    /// Einen Effekt für die Clips einschalten (mit seinen üblichen Einstellungen).
    pub fn apply_effect(&mut self, kind: ClipEffectKind, to: Option<HashSet<Uuid>>) {
        let tl = &self.project.edit;
        let targets: HashSet<Uuid> = to
            .unwrap_or_else(|| self.editor.selected_clips.clone())
            .into_iter()
            .filter(|id| tl.clip(*id).is_some_and(|c| matches!(c.content, ClipContent::Video { .. } | ClipContent::Image { .. })))
            .collect();
        if targets.is_empty() {
            self.editor.show(tr("Wähle zuerst einen Video-Clip oder ein Bild.", "Select a video clip or picture first."));
            return;
        }
        let t2 = targets.clone();
        self.perform(tr("Effekt hinzufügen", "Add Effect"), None, |tl| {
            tl.update_clips(&t2, |c| match kind {
                ClipEffectKind::Mirror => c.effects.mirror = true,
                ClipEffectKind::Filter => {
                    if c.effects.filter.is_none() {
                        c.effects.filter = Some(FilterEffectSettings::default());
                    }
                }
                ClipEffectKind::Background => {
                    if c.effects.background.is_none() {
                        c.effects.background = Some(BackgroundEffectSettings::default());
                    }
                }
            })
        });
        self.editor.select_clips(targets);
    }

    pub fn remove_media(&mut self, id: Uuid) {
        if self.project.edit.clips.iter().any(|c| c.media_id() == Some(id)) {
            self.editor.show(tr("Dieses Medium wird im Schnitt benutzt.", "This media is used in the edit."));
            return;
        }
        self.perform(tr("Medium entfernen", "Remove Media"), None, |tl| tl.media.retain(|m| m.id != id));
    }

    // ---------- Importieren ----------

    /// Dateien im Hintergrund prüfen und dem Schnitt hinzufügen (optional gleich platzieren).
    pub fn import_files(&mut self, paths: Vec<PathBuf>, place: Option<(EditTime, Option<usize>, Option<usize>)>) {
        let (tx, rx) = std::sync::mpsc::channel();
        std::thread::spawn(move || {
            let mut items = Vec::new();
            let mut failed = 0;
            for p in paths {
                match mc_engine::media::probe(&p) {
                    Ok(i) => items.push(i),
                    Err(_) => failed += 1,
                }
            }
            let _ = tx.send(ImportResult::Files { items, failed, place });
        });
        self.editor.importing.push(rx);
    }

    /// "Import …": the dialog for the files; they come onto the timeline when it is answered.
    pub fn choose_files_to_import(&mut self) {
        let request = crate::dialogs::Request::files()
            .title(tr("Videos, Töne oder Bilder für den Schnitt wählen", "Choose videos, sounds or pictures for the edit"))
            .filter(tr("Medien", "Media"), &["mp4", "mov", "m4v", "mkv", "webm", "avi", "m4a", "mp3", "wav", "aac", "flac", "ogg", "png", "jpg", "jpeg"]);
        self.ask(crate::dialogs::Purpose::ImportMedia, request);
    }

    /// Ob die Dateien einer Aufnahme schon auf der Zeitleiste liegen.
    pub fn is_imported(&self, results: &[mc_engine::file_sink::RecordingResult]) -> bool {
        match results.iter().find_map(|r| r.take_id) {
            Some(t) => self.project.edit.imported_takes.contains(&t),
            None => true,
        }
    }

    /// „Jetzt schneiden“: die Dateien einer Aufnahme ans Ende der Zeitleiste (einmal), dann Schnitt.
    pub fn import_take(&mut self, results: &[mc_engine::file_sink::RecordingResult]) {
        let saved: Vec<mc_engine::file_sink::RecordingResult> = results.iter().filter(|r| r.error.is_none() && r.path.exists()).cloned().collect();
        let Some(take) = saved.iter().find_map(|r| r.take_id) else { return };
        if self.project.edit.imported_takes.contains(&take) {
            return;
        }
        let (tx, rx) = std::sync::mpsc::channel();
        std::thread::spawn(move || {
            let mut items = Vec::new();
            for r in &saved {
                let Ok(mut item) = mc_engine::media::probe(&r.path) else { continue };
                item.name = r.output_name.clone();
                item.take_id = Some(take);
                item.take_offset = mc_model::edit::ticks(r.take_offset);
                item.output_id = Some(r.output);
                if item.audio_tracks.len() == r.audio_track_sources.len() {
                    for (i, t) in item.audio_tracks.iter_mut().enumerate() {
                        t.source_ids = r.audio_track_sources[i].clone();
                        t.is_enabled = r.audio_track_enabled.get(i).copied().unwrap_or(true);
                    }
                }
                items.push(item);
            }
            let _ = tx.send(ImportResult::Take { items, take });
        });
        self.editor.importing.push(rx);
    }

    /// Fertige Importe übernehmen (jedes Bild aufgerufen).
    pub fn poll_imports(&mut self) {
        let mut done = Vec::new();
        self.editor.importing.retain(|rx| match rx.try_recv() {
            Ok(r) => {
                done.push(r);
                false
            }
            Err(std::sync::mpsc::TryRecvError::Empty) => true,
            Err(_) => false,
        });
        for r in done {
            match r {
                ImportResult::Files { items, failed, place } => {
                    if failed > 0 {
                        self.editor.show(tr("Manche Dateien ließen sich nicht öffnen.", "Some files could not be opened."));
                    }
                    if items.is_empty() {
                        continue;
                    }
                    let added = items.clone();
                    self.perform(tr("Medien importieren", "Import Media"), None, |tl| tl.media.extend(added));
                    if let Some((mut at, video, audio)) = place {
                        for item in items {
                            let len = media_length(&item);
                            let tl = &self.project.edit;
                            let end = at + len.max(tl.settings.frame_ticks());
                            let v = video.unwrap_or_else(|| tl.free_track_index(TrackKind::Video, at, end, None));
                            let a = audio.unwrap_or_else(|| tl.free_track_index(TrackKind::Audio, at, end, None));
                            self.add_media(item.id, at, v, a);
                            at = self.project.edit.clips.iter().filter(|c| c.media_id() == Some(item.id)).map(|c| c.end()).max().unwrap_or(at);
                        }
                    }
                }
                ImportResult::Take { items, take } => {
                    if items.is_empty() {
                        self.editor.show(tr("Die Aufnahme ließ sich nicht öffnen.", "The recording could not be opened."));
                        continue;
                    }
                    let mut created = Vec::new();
                    self.perform(tr("Aufnahme hinzufügen", "Add Recording"), None, |tl| created = tl.append_take(&items, take));
                    let tl = &self.project.edit;
                    let start = tl.clips.iter().filter(|c| created.contains(&c.id)).map(|c| c.start).min().unwrap_or(0);
                    let videos: HashSet<Uuid> = created.iter().copied().filter(|id| tl.clip(*id).is_some_and(|c| c.content.track_kind() == TrackKind::Video)).collect();
                    self.editor.select_clips(videos);
                    self.seek(start);
                    if self.project.edit.imported_takes.len() == 1 {
                        self.editor.zoom_fit_pending = true;
                    } else {
                        self.reveal(start);
                    }
                }
            }
        }
    }
}

pub fn media_length(item: &MediaItem) -> EditTime {
    match item.kind {
        MediaKind::Image => 5 * TICKS,
        _ if item.has_video() => item.video_duration,
        _ => item.audio_duration,
    }
}

/// Der Schnitt-Bereich: Bibliothek, Betrachter, Inspektor und Zeitleiste.
pub fn show(app: &mut App, ctx: &egui::Context, frame: &eframe::Frame, p: &Palette) {
    if app.editor.player.is_none() {
        app.editor.player = Some(EditorPlayer::new(app.engine.gpu.clone(), app.engine.hubs.clone()));
    }
    app.poll_imports();
    app.poll_captions();
    app.poll_normalize();
    // Spieler mit dem gezeigten Stand füttern (beim Ziehen die Vorschau)
    let shown = app.shown_edit().clone();
    if let Some(pl) = &app.editor.player {
        pl.set_timeline(&shown);
    }
    app.editor.media.request(&shown, ctx);
    if app.editor.zoom_fit_pending && app.editor.lane_width > 100.0 {
        app.editor.zoom_fit_pending = false;
        app.zoom_to_fit();
    }
    // Dateien aus dem Dateimanager
    let dropped: Vec<PathBuf> = ctx.input(|i| i.raw.dropped_files.iter().filter_map(|f| f.path.clone()).collect());
    if !dropped.is_empty() {
        let pos = ctx.input(|i| i.pointer.hover_pos());
        let place = pos.and_then(|pos| timeline::drop_target_for_files(app, pos));
        app.import_files(dropped, place);
    }
    timeline::keys(app, ctx);
    if app.editor.show_library {
        egui::SidePanel::left("edit-library")
            .resizable(true)
            .default_width(250.0)
            .width_range(210.0..=360.0)
            .frame(egui::Frame::new().fill(p.sidebar).inner_margin(egui::Margin::symmetric(8, 8)))
            .show(ctx, |ui| panels::library(app, ui, p));
    }
    if app.editor.show_inspector {
        egui::SidePanel::right("edit-inspector")
            .resizable(true)
            .default_width(300.0)
            .width_range(260.0..=420.0)
            .frame(egui::Frame::new().fill(p.sidebar).inner_margin(egui::Margin::symmetric(10, 10)))
            .show(ctx, |ui| panels::inspector(app, ui, p));
    }
    egui::TopBottomPanel::bottom("edit-timeline")
        .resizable(true)
        .default_height(app.editor.timeline_height)
        .height_range(200.0..=700.0)
        .frame(egui::Frame::new().fill(p.window))
        .show(ctx, |ui| timeline::show(app, ui, p));
    egui::CentralPanel::default().frame(egui::Frame::new().fill(p.canvas)).show(ctx, |ui| panels::viewer(app, ui, p, frame));
    // Hinweis unten
    if let Some((text, at, seconds)) = app.editor.notice.clone() {
        if at.elapsed().as_secs_f32() > seconds {
            app.editor.notice = None;
        } else {
            let screen = ctx.screen_rect();
            egui::Area::new(egui::Id::new("edit-notice"))
                .fixed_pos(egui::Pos2::new(screen.center().x, screen.bottom() - app.editor.timeline_height - 30.0))
                .pivot(egui::Align2::CENTER_BOTTOM)
                .order(egui::Order::Foreground)
                .show(ctx, |ui| {
                    egui::Frame::new().fill(p.card).corner_radius(20.0).stroke(egui::Stroke::new(1.0_f32, p.primary(0.1))).inner_margin(egui::Margin::symmetric(14, 8)).show(ui, |ui| {
                        ui.set_max_width((screen.width() - 120.0).clamp(240.0, 760.0));
                        ui.label(text);
                    });
                });
        }
    }
}

impl App {
    /// Den ganzen Schnitt anhören und die Untertitel auf die Untertitelspur legen (ein Schritt).
    pub fn create_captions(&mut self) {
        if self.editor.captions.is_some() || self.project.edit.is_empty() {
            return;
        }
        let tl = self.project.edit.clone();
        let lang = self.editor.caption_language.clone();
        let progress = std::sync::Arc::new(mc_engine::transcription::TranscriptionProgress::default());
        let (tx, rx) = std::sync::mpsc::channel();
        let p = progress.clone();
        std::thread::Builder::new()
            .name("captions".into())
            .spawn(move || {
                let r = mc_engine::transcription::words(&tl, &lang, p).map_err(|e| format!("{e:#}"));
                let _ = tx.send(r);
            })
            .ok();
        self.editor.caption_error = None;
        self.editor.captions = Some((progress, rx));
    }

    pub fn cancel_captions(&mut self) {
        if let Some((p, _)) = &self.editor.captions {
            p.cancel.store(true, std::sync::atomic::Ordering::Relaxed);
        }
        self.editor.captions = None;
    }

    pub fn poll_captions(&mut self) {
        let Some((_, rx)) = &self.editor.captions else { return };
        let Ok(r) = rx.try_recv() else { return };
        self.editor.captions = None;
        match r {
            Ok(words) => {
                let max = mc_model::captions::max_characters_per_line(self.project.edit.settings.orientation);
                let cues = mc_model::captions::cues(&words, max);
                if cues.is_empty() {
                    self.editor.caption_error = Some(tr("Im Schnitt wurde keine Sprache gefunden.", "No speech was found in the edit.").into());
                    return;
                }
                let n = cues.len();
                self.perform(tr("Untertitel erstellen", "Create Captions"), None, |tl| tl.replace_captions(&cues));
                self.editor.show(format!(
                    "{n} {}",
                    tr("Untertitel auf der Spur „Untertitel“ – klick einen an, um seinen Text zu ändern.", "captions on the track “Captions” – click one to change its text.")
                ));
            }
            Err(e) if e == "cancelled" => {}
            Err(e) => self.editor.caption_error = Some(e),
        }
    }
}
