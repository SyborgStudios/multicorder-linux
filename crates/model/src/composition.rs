//! Anordnungen, Szenen und Übergänge (Mac: `Model/Composition.swift`, `LayerAnimation.swift`).
//! Koordinaten normiert 0–1, Ursprung oben links, Ebenen von hinten nach vorn.

use crate::i18n::tr;
use crate::settings::{tolerant, Rgb};
use serde::{Deserialize, Serialize};
use std::collections::{HashMap, HashSet};
use uuid::Uuid;

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct Rect {
    pub x: f64,
    pub y: f64,
    pub w: f64,
    pub h: f64,
}

impl Default for Rect {
    fn default() -> Self {
        Rect::UNIT
    }
}

impl Rect {
    pub const UNIT: Rect = Rect { x: 0.0, y: 0.0, w: 1.0, h: 1.0 };

    pub const fn new(x: f64, y: f64, w: f64, h: f64) -> Self {
        Rect { x, y, w, h }
    }
    pub fn max_x(&self) -> f64 {
        self.x + self.w
    }
    pub fn max_y(&self) -> f64 {
        self.y + self.h
    }
    pub fn lerp(a: Rect, b: Rect, t: f64) -> Rect {
        Rect::new(
            a.x + (b.x - a.x) * t,
            a.y + (b.y - a.y) * t,
            a.w + (b.w - a.w) * t,
            a.h + (b.h - a.h) * t,
        )
    }
    pub fn approx_eq(&self, o: &Rect) -> bool {
        (self.x - o.x).abs() < 1e-9 && (self.y - o.y).abs() < 1e-9 && (self.w - o.w).abs() < 1e-9 && (self.h - o.h).abs() < 1e-9
    }
    /// A layer's frame (0…1) as drawn on a picture that is shown mirrored or not (the live
    /// panel's preview of a virtual camera; the composition itself is never mirrored).
    pub fn on_screen(&self, mirrored: bool) -> Rect {
        if mirrored {
            Rect::new(1.0 - self.max_x(), self.y, self.w, self.h)
        } else {
            *self
        }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum ContentMode {
    #[default]
    Fill,
    Fit,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct LayerPlacement {
    pub source_id: Uuid,
    pub frame: Rect,
    pub crop: Rect,
    #[serde(deserialize_with = "tolerant")]
    pub content_mode: ContentMode,
    pub is_visible: bool,
    /// Anteil der Ausgabe-Höhe
    pub corner_radius: f64,
    /// Von der Anordnung gesetzt: eines von mehreren kleinen Bildern mit einer gemeinsamen Form,
    /// es füllt seinen Rahmen (schneidet etwas ab), auch wenn es sonst eingepasst wird.
    pub harmonized: bool,
}

impl Default for LayerPlacement {
    fn default() -> Self {
        Self::new(Uuid::nil())
    }
}

impl LayerPlacement {
    pub fn new(source_id: Uuid) -> Self {
        Self { source_id, frame: Rect::UNIT, crop: Rect::UNIT, content_mode: ContentMode::Fill, is_visible: true, corner_radius: 0.0, harmonized: false }
    }

    /// Wie das Bild gerade in seinen Rahmen gezeichnet wird.
    pub fn effective_content_mode(&self) -> ContentMode {
        if self.harmonized {
            ContentMode::Fill
        } else {
            self.content_mode
        }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum PipCorner {
    TopLeft,
    TopRight,
    BottomLeft,
    #[default]
    BottomRight,
}

impl PipCorner {
    pub const ALL: [PipCorner; 4] = [PipCorner::TopLeft, PipCorner::TopRight, PipCorner::BottomLeft, PipCorner::BottomRight];
    fn is_right(self) -> bool {
        matches!(self, PipCorner::TopRight | PipCorner::BottomRight)
    }
    fn is_bottom(self) -> bool {
        matches!(self, PipCorner::BottomLeft | PipCorner::BottomRight)
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct LayoutStyle {
    /// Anteil der Ausgabe-Breite (Regler 0–0,05)
    pub gap: f64,
    /// Anteil der Ausgabe-Höhe (Regler 0–0,08)
    pub corner_radius: f64,
    #[serde(deserialize_with = "tolerant")]
    pub pip_corner: PipCorner,
    /// Anteil der Breite (Regler 0,15–0,45)
    pub pip_size: f64,
}

impl Default for LayoutStyle {
    fn default() -> Self {
        Self { gap: 0.0, corner_radius: 0.0, pip_corner: PipCorner::BottomRight, pip_size: 0.28 }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum LayoutPreset {
    Single,
    SideBySide,
    PictureInPicture,
    Grid,
    Presenter,
}

impl LayoutPreset {
    pub const ALL: [LayoutPreset; 5] = [
        LayoutPreset::Single,
        LayoutPreset::SideBySide,
        LayoutPreset::PictureInPicture,
        LayoutPreset::Grid,
        LayoutPreset::Presenter,
    ];

    pub fn label(self, aspect: f64) -> &'static str {
        match self {
            LayoutPreset::Single => tr("Vollbild", "Full Screen"),
            LayoutPreset::SideBySide if aspect < 1.0 => tr("Übereinander", "Stacked"),
            LayoutPreset::SideBySide => tr("Nebeneinander", "Side by Side"),
            LayoutPreset::PictureInPicture => tr("Bild-in-Bild", "Picture in Picture"),
            LayoutPreset::Grid => tr("Raster", "Grid"),
            LayoutPreset::Presenter => tr("Präsentation", "Presentation"),
        }
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct SavedScene {
    pub id: Uuid,
    pub name: String,
    pub layers: Vec<LayerPlacement>,
}

impl Default for SavedScene {
    fn default() -> Self {
        Self { id: Uuid::new_v4(), name: String::new(), layers: Vec::new() }
    }
}

pub const LANDSCAPE: f64 = 16.0 / 9.0;
pub const PORTRAIT: f64 = 9.0 / 16.0;

/// Die Layout-Mathematik (Mac: `LayoutEngine.arrange`), ohne bekannte Bildformen.
pub fn arrange(
    preset: LayoutPreset,
    sources: &[Uuid],
    primary: Option<Uuid>,
    style: &LayoutStyle,
    aspect: f64,
    existing: &[LayerPlacement],
) -> Vec<LayerPlacement> {
    arrange_shaped(preset, sources, primary, style, aspect, &HashMap::new(), existing)
}

/// `frame` (normiert, in einer Ausgabe der Form `output`) verengt auf ein Bild der Form `content`:
/// mittig oder zur Ecke `corner` geschoben.
pub fn shaped(frame: Rect, content: f64, output: f64, corner: Option<PipCorner>) -> Rect {
    if frame.w <= 0.0 || frame.h <= 0.0 || content <= 0.0 || output <= 0.0 {
        return frame;
    }
    let mut r = frame;
    if frame.w * output / frame.h > content {
        r.w = frame.h * content / output;
        r.x = match corner {
            Some(c) if c.is_right() => frame.max_x() - r.w,
            Some(_) => frame.x,
            None => frame.x + (frame.w - r.w) / 2.0,
        };
    } else {
        r.h = frame.w * output / content;
        r.y = match corner {
            Some(c) if c.is_bottom() => frame.max_y() - r.h,
            Some(_) => frame.y,
            None => frame.y + (frame.h - r.h) / 2.0,
        };
    }
    r
}

/// Wie `arrange`, mit den Formen (Breite / Höhe) der Bilder: Ebenen auf „Einpassen“ (Fenster)
/// nehmen in ihrem Platz die Form ihres Bildes an.
pub fn arrange_shaped(
    preset: LayoutPreset,
    sources: &[Uuid],
    primary: Option<Uuid>,
    style: &LayoutStyle,
    aspect: f64,
    content_aspects: &HashMap<Uuid, f64>,
    existing: &[LayerPlacement],
) -> Vec<LayerPlacement> {
    if sources.is_empty() {
        return Vec::new();
    }
    let primary = primary.filter(|p| sources.contains(p)).unwrap_or(sources[0]);
    let mut ordered = vec![primary];
    ordered.extend(sources.iter().copied().filter(|s| *s != primary));
    let n = ordered.len();
    let g = style.gap;
    let gy = g * aspect;
    let portrait = aspect < 1.0;
    let preset = if n == 1 { LayoutPreset::Single } else { preset };
    let ratio = 16.0 / 9.0;
    // Die eigene Form einer Ebene auf „Einpassen“, wenn bekannt
    let fit_aspect = |id: Uuid| -> Option<f64> {
        let fits = existing.iter().find(|l| l.source_id == id).is_some_and(|l| l.content_mode == ContentMode::Fit);
        content_aspects.get(&id).copied().filter(|a| fits && *a > 0.0)
    };
    let mut harmonized: HashSet<Uuid> = HashSet::new();

    let mut frames: Vec<Option<Rect>> = vec![None; n];
    let full = Rect::new(g, gy, 1.0 - 2.0 * g, 1.0 - 2.0 * gy);
    match preset {
        LayoutPreset::Single => frames[0] = Some(full),
        LayoutPreset::SideBySide => {
            let nf = n as f64;
            if portrait {
                let h = (1.0 - gy * (nf + 1.0)) / nf;
                for (i, f) in frames.iter_mut().enumerate() {
                    *f = Some(Rect::new(g, gy + i as f64 * (h + gy), 1.0 - 2.0 * g, h));
                }
            } else {
                let w = (1.0 - g * (nf + 1.0)) / nf;
                for (i, f) in frames.iter_mut().enumerate() {
                    *f = Some(Rect::new(g + i as f64 * (w + g), gy, w, 1.0 - 2.0 * gy));
                }
            }
        }
        LayoutPreset::Grid => {
            let long = (n as f64).sqrt().ceil() as usize;
            let short = n.div_ceil(long);
            let (cols, rows) = if portrait { (short, long) } else { (long, short) };
            let cw = (1.0 - g * (cols as f64 + 1.0)) / cols as f64;
            let ch = (1.0 - gy * (rows as f64 + 1.0)) / rows as f64;
            for (i, f) in frames.iter_mut().enumerate() {
                let row = i / cols;
                let col = i % cols;
                let in_row = (n - row * cols).min(cols);
                let offset = (cols - in_row) as f64 * (cw + g) / 2.0;
                *f = Some(Rect::new(g + offset + col as f64 * (cw + g), gy + row as f64 * (ch + gy), cw, ch));
            }
        }
        LayoutPreset::PictureInPicture => {
            frames[0] = Some(full);
            let size = style.pip_size * if portrait { 1.9 } else { 1.0 };
            let w = size.clamp(0.1, if portrait { 0.8 } else { 0.6 });
            let h = w * aspect / ratio;
            let m = g.max(0.025);
            let my = m * aspect;
            let right = style.pip_corner.is_right();
            let bottom = style.pip_corner.is_bottom();
            for (k, f) in frames.iter_mut().enumerate().skip(1) {
                let i = (k - 1) as f64;
                let rect = if portrait {
                    let x = if right { 1.0 - m - w } else { m };
                    let y = if bottom { 1.0 - my - h - i * (h + my) } else { my + i * (h + my) };
                    Rect::new(x, y, w, h)
                } else {
                    let x = if right { 1.0 - m - w - i * (w + m) } else { m + i * (w + m) };
                    let y = if bottom { 1.0 - my - h } else { my };
                    Rect::new(x, y, w, h)
                };
                *f = Some(rect);
            }
        }
        LayoutPreset::Presenter => {
            let others = (n - 1) as f64;
            // Die kleinen Bilder halten Abstand zum großen und zu den Rändern.
            let m = g.max(0.02);
            let my = m * aspect;
            // Kleine Bilder ähnlicher Form bekommen alle eine Form und Größe (schneiden etwas ab);
            // sehr verschiedene behalten ihre eigene.
            let shapes: Vec<f64> = ordered[1..].iter().map(|id| fit_aspect(*id).unwrap_or(ratio)).collect();
            let mut tile = ratio;
            let (widest, narrowest) = shapes.iter().fold((0.0_f64, f64::MAX), |(w, n), s| (w.max(*s), n.min(*s)));
            if shapes.len() > 1 && widest / narrowest <= 1.6 {
                let mut sorted = shapes.clone();
                sorted.sort_by(|a, b| a.total_cmp(b));
                tile = sorted[sorted.len() / 2];
                harmonized.extend(ordered[1..].iter().copied());
            }
            if portrait {
                // Hauptquelle oben, die anderen in einer Reihe darunter
                let s = 0.28;
                frames[0] = Some(Rect::new(g, gy, 1.0 - 2.0 * g, 1.0 - s - 2.0 * gy));
                let mut bh = s - 2.0 * my;
                let mut bw = bh * tile / aspect;
                if others * bw + (others + 1.0) * m > 1.0 {
                    bw = (1.0 - m * (others + 1.0)) / others;
                    bh = bw * aspect / tile;
                }
                // Gleichmäßig über die Breite verteilt (gleicher Abstand davor, dazwischen, danach)
                let spacing = m.max((1.0 - others * bw) / (others + 1.0));
                let y = 1.0 - s + (s - bh) / 2.0;
                for (k, f) in frames.iter_mut().enumerate().skip(1) {
                    let i = (k - 1) as f64;
                    *f = Some(Rect::new(spacing + i * (bw + spacing), y, bw, bh));
                }
            } else {
                // Hauptquelle links, die anderen in einer Spalte rechts
                let s = 0.25;
                frames[0] = Some(Rect::new(g, gy, 1.0 - s - 2.0 * g, 1.0 - 2.0 * gy));
                let mut bw = s - 2.0 * m;
                let mut bh = bw * aspect / tile;
                if others * bh + (others + 1.0) * my > 1.0 {
                    bh = (1.0 - my * (others + 1.0)) / others;
                    bw = bh * tile / aspect;
                }
                // Gleichmäßig über die Höhe verteilt
                let spacing = my.max((1.0 - others * bh) / (others + 1.0));
                let x = 1.0 - s + (s - bw) / 2.0;
                for (k, f) in frames.iter_mut().enumerate().skip(1) {
                    let i = (k - 1) as f64;
                    *f = Some(Rect::new(x, spacing + i * (bh + spacing), bw, bh));
                }
            }
        }
    }

    // Bilder, die ihre Form behalten („Einpassen“, z. B. Fenster): der Rahmen nimmt in seinem Platz
    // die Form des Bildes an – mittig, kleine Bilder im Bild-in-Bild zu ihrer Ecke.
    let pip = n > 1 && preset == LayoutPreset::PictureInPicture;
    for (k, f) in frames.iter_mut().enumerate() {
        let id = ordered[k];
        let (Some(frame), Some(content)) = (*f, fit_aspect(id)) else { continue };
        if harmonized.contains(&id) {
            continue;
        }
        let corner = (pip && k > 0).then_some(style.pip_corner);
        *f = Some(shaped(frame, content, aspect, corner));
    }

    ordered
        .iter()
        .zip(frames)
        .map(|(id, frame)| {
            let mut layer = existing.iter().find(|l| l.source_id == *id).cloned().unwrap_or_else(|| LayerPlacement::new(*id));
            match frame {
                Some(f) => {
                    layer.frame = f;
                    layer.is_visible = true;
                }
                None => layer.is_visible = false,
            }
            layer.harmonized = harmonized.contains(id);
            layer.corner_radius = style.corner_radius;
            layer
        })
        .collect()
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct CompositionModel {
    pub layers: Vec<LayerPlacement>,
    #[serde(deserialize_with = "tolerant")]
    pub preset: Option<LayoutPreset>,
    pub primary_source_id: Option<Uuid>,
    pub style: LayoutStyle,
    pub background: Rgb,
    pub scenes: Vec<SavedScene>,
    pub transition_duration: f64,
    pub aspect: f64,
    /// Zählt bei jeder animierten Änderung hoch (die Engine startet dann einen Übergang).
    #[serde(skip)]
    pub animation_token: u64,
    /// Die eigenen Bildformen (Breite / Höhe) der Eingänge, wie sie ankommen – Fenster ändern ihre
    /// beim Ziehen. Nicht gesichert: die Engine meldet sie gleich nach dem Start.
    #[serde(skip)]
    pub content_aspects: HashMap<Uuid, f64>,
    /// Smart Cut: die Anordnung folgt dem benutzten Fenster und dem, der spricht (None: von Hand
    /// oder per Preset). Eine Anordnung wählen, ein Bild ziehen oder eine Szene aufrufen schaltet
    /// es aus.
    #[serde(deserialize_with = "tolerant")]
    pub automation: Option<LayoutAutomation>,
    /// Smart Cut zeigt nur diese Eingänge (die anderen sind ausgeblendet).
    #[serde(skip)]
    pub automated_visible: Option<HashSet<Uuid>>,
}

/// Wie Smart Cut eine Ausgabe anordnet, während es der Arbeit folgt.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum AutomationTemplate {
    /// Das aktive Fenster groß, der Sprecher klein in einer Ecke
    #[default]
    WindowWithSpeaker,
    /// Das aktive Fenster groß, alle anderen Bilder klein daneben
    WindowWithEveryone,
    /// Nur das aktive Fenster
    WindowOnly,
    /// Whoever speaks, alone – windows only when there is nobody to show
    SpeakerOnly,
    /// Whoever speaks big, every other picture small beside them
    SpeakerWithEveryone,
}

impl AutomationTemplate {
    pub const ALL: [AutomationTemplate; 5] = [
        AutomationTemplate::WindowWithSpeaker,
        AutomationTemplate::WindowWithEveryone,
        AutomationTemplate::WindowOnly,
        AutomationTemplate::SpeakerOnly,
        AutomationTemplate::SpeakerWithEveryone,
    ];

    pub fn label(self) -> &'static str {
        match self {
            AutomationTemplate::WindowWithSpeaker => tr("Aktives Fenster groß, Sprecher klein", "Active Window Big, Speaker Small"),
            AutomationTemplate::WindowWithEveryone => tr("Aktives Fenster groß, alles andere klein", "Active Window Big, Everything Else Small"),
            AutomationTemplate::WindowOnly => tr("Nur das aktive Fenster", "Only the Active Window"),
            AutomationTemplate::SpeakerOnly => tr("Nur wer gerade spricht", "Only Whoever Speaks"),
            AutomationTemplate::SpeakerWithEveryone => tr("Wer spricht groß, alle anderen klein", "Whoever Speaks Big, Everyone Else Small"),
        }
    }

    /// The window in use leads (else: whoever speaks).
    pub fn follows_window(self) -> bool {
        matches!(self, AutomationTemplate::WindowWithSpeaker | AutomationTemplate::WindowWithEveryone | AutomationTemplate::WindowOnly)
    }

    /// The templates that follow the window in use, in the order of the menu …
    pub fn window_templates() -> Vec<AutomationTemplate> {
        Self::ALL.into_iter().filter(|t| t.follows_window()).collect()
    }

    /// … and those that follow whoever speaks.
    pub fn speaker_templates() -> Vec<AutomationTemplate> {
        Self::ALL.into_iter().filter(|t| !t.follows_window()).collect()
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct LayoutAutomation {
    #[serde(deserialize_with = "tolerant")]
    pub template: AutomationTemplate,
    /// Ein Bild bleibt mindestens so lange, bevor das nächste kommt (kein Flackern)
    pub minimum_hold: f64,
    /// Nach so langer Zeit ohne Tastatur oder Maus wird der Sprecher groß gezeigt (templates that
    /// follow the window)
    pub speaker_when_idle: bool,
    pub idle_seconds: f64,
}

impl Default for LayoutAutomation {
    fn default() -> Self {
        Self { template: AutomationTemplate::WindowWithSpeaker, minimum_hold: 3.0, speaker_when_idle: true, idle_seconds: 10.0 }
    }
}

impl Default for CompositionModel {
    fn default() -> Self {
        Self {
            layers: Vec::new(),
            preset: Some(LayoutPreset::Single),
            primary_source_id: None,
            style: LayoutStyle::default(),
            background: Rgb::new(0.0, 0.0, 0.0),
            scenes: Vec::new(),
            transition_duration: 0.35,
            aspect: LANDSCAPE,
            animation_token: 0,
            content_aspects: HashMap::new(),
            automation: None,
            automated_visible: None,
        }
    }
}

impl CompositionModel {
    pub fn sources(&self) -> Vec<Uuid> {
        self.layers.iter().map(|l| l.source_id).collect()
    }

    pub fn layer(&self, id: Uuid) -> Option<&LayerPlacement> {
        self.layers.iter().find(|l| l.source_id == id)
    }

    pub fn visible_layers(&self) -> Vec<&LayerPlacement> {
        self.layers.iter().filter(|l| l.is_visible).collect()
    }

    /// Quellen in Kabelreihenfolge (für arrange: die Reihenfolge der Eingänge zählt).
    fn input_order(&self, order: &[Uuid]) -> Vec<Uuid> {
        if order.is_empty() {
            self.sources()
        } else {
            order.to_vec()
        }
    }

    /// Ein Preset anwenden – von Hand gewählt, also hört Smart Cut auf.
    pub fn apply(&mut self, preset: LayoutPreset, primary: Option<Uuid>, animated: bool) {
        self.set_automation(None);
        self.arrange(preset, primary, animated);
    }

    /// Smart Cut ein- oder ausschalten (aus: alle Eingänge wieder sichtbar).
    pub fn set_automation(&mut self, automation: Option<LayoutAutomation>) {
        if automation.is_none() {
            self.automated_visible = None;
        }
        self.automation = automation;
    }

    /// Die Wahl von Smart Cut: ein Preset für einige Eingänge, die anderen ausgeblendet.
    pub fn apply_automated(&mut self, preset: LayoutPreset, primary: Option<Uuid>, visible: HashSet<Uuid>, animated: bool) {
        if self.automation.is_none() {
            return;
        }
        self.automated_visible = Some(visible);
        self.arrange(preset, primary, animated);
    }

    /// Ordnet die Eingänge nach `preset` (von Smart Cut ausgeblendete bleiben ausgeblendet).
    fn arrange(&mut self, preset: LayoutPreset, primary: Option<Uuid>, animated: bool) {
        self.arrange_ordered(preset, primary, animated, &[]);
    }

    fn arrange_ordered(&mut self, preset: LayoutPreset, primary: Option<Uuid>, animated: bool, order: &[Uuid]) {
        if let Some(p) = primary {
            self.primary_source_id = Some(p);
        }
        let all = self.input_order(order);
        let shown: Vec<Uuid> = match &self.automated_visible {
            Some(v) => all.iter().copied().filter(|s| v.contains(s)).collect(),
            None => all.clone(),
        };
        let sources = if shown.is_empty() { &all } else { &shown };
        let mut arranged = arrange_shaped(preset, sources, self.primary_source_id, &self.style, self.aspect, &self.content_aspects, &self.layers);
        // Ausgeblendete behalten ihren Platz (Reihenfolge von hinten nach vorn), nur unsichtbar
        let mut hidden: Vec<LayerPlacement> = self
            .layers
            .iter()
            .filter(|l| !arranged.iter().any(|a| a.source_id == l.source_id) && all.contains(&l.source_id))
            .cloned()
            .map(|mut l| {
                l.is_visible = false;
                l
            })
            .collect();
        hidden.append(&mut arranged);
        self.layers = hidden;
        self.preset = Some(preset);
        if animated {
            self.animation_token += 1;
        }
    }

    /// Neue Bildformen: Ebenen, die ihre Form behalten, folgen – vom Preset neu angeordnet oder,
    /// von Hand angeordnet, an Ort und Stelle umgeformt. Gibt zurück, ob sich etwas geändert hat.
    pub fn update_content_aspects(&mut self, aspects: &HashMap<Uuid, f64>) -> bool {
        let mut changed = Vec::new();
        for (id, value) in aspects {
            if !(*value > 0.0 && value.is_finite()) || !self.layers.iter().any(|l| l.source_id == *id) {
                continue;
            }
            if self.content_aspects.get(id).is_some_and(|old| (old - value).abs() / value < 0.005) {
                continue;
            }
            self.content_aspects.insert(*id, *value);
            if self.layer(*id).is_some_and(|l| l.content_mode == ContentMode::Fit) {
                changed.push(*id);
            }
        }
        if changed.is_empty() {
            return false;
        }
        match self.preset {
            Some(p) => self.arrange(p, None, false),
            None => {
                for id in changed {
                    self.reshape(id);
                }
            }
        }
        true
    }

    /// Füllen oder Einpassen für eine Ebene; eine eingepasste nimmt die Form ihres Bildes an.
    pub fn set_content_mode(&mut self, id: Uuid, mode: ContentMode) {
        let Some(layer) = self.layers.iter_mut().find(|l| l.source_id == id) else { return };
        if layer.content_mode == mode {
            return;
        }
        layer.content_mode = mode;
        match self.preset {
            Some(p) => self.arrange(p, None, true),
            None => self.reshape(id),
        }
    }

    /// Eine von Hand angeordnete Ebene, die ihre Form behält: gleiche Mitte und Breite (kleiner,
    /// wenn sie sonst nicht mehr passt).
    pub fn reshape(&mut self, id: Uuid) {
        let Some(content) = self.content_aspects.get(&id).copied() else { return };
        let aspect = self.aspect;
        let Some(layer) = self.layers.iter_mut().find(|l| l.source_id == id && l.content_mode == ContentMode::Fit) else { return };
        let mut f = layer.frame;
        let (cx, cy) = (f.x + f.w / 2.0, f.y + f.h / 2.0);
        f.h = f.w * aspect / content;
        if f.h > 1.0 {
            f.w /= f.h;
            f.h = 1.0;
        }
        f.x = (cx - f.w / 2.0).clamp(0.0, (1.0 - f.w).max(0.0));
        f.y = (cy - f.h / 2.0).clamp(0.0, (1.0 - f.h).max(0.0));
        layer.frame = f;
    }

    /// Hauptquelle wählen und das aktuelle Preset neu anwenden (ohne Preset: Vollbild).
    pub fn focus(&mut self, source: Uuid) {
        let preset = self.preset.unwrap_or(LayoutPreset::Single);
        self.apply(preset, Some(source), true);
    }

    /// Stil geändert: Abstand und PiP-Größe ohne Animation, PiP-Ecke mit.
    pub fn restyle(&mut self, animated: bool) {
        match self.preset {
            Some(p) => self.arrange(p, None, animated),
            None => {
                for l in &mut self.layers {
                    l.corner_radius = self.style.corner_radius;
                }
            }
        }
    }

    /// Eingänge abgleichen (Mac: `syncSources`). `sources` in Kabelreihenfolge.
    pub fn sync_sources(&mut self, sources: &[Uuid]) {
        self.sync_sources_fitting(sources, &[]);
    }

    /// Wie `sync_sources`; neue Eingänge in `fitting` (Fenster, geteilte Bildschirme) kommen
    /// eingepasst, in ihrer eigenen Form.
    pub fn sync_sources_fitting(&mut self, sources: &[Uuid], fitting: &[Uuid]) {
        let before: Vec<Uuid> = self.sources();
        self.layers.retain(|l| sources.contains(&l.source_id));
        for scene in &mut self.scenes {
            scene.layers.retain(|l| sources.contains(&l.source_id));
        }
        // Erste Ebene: ganzes Bild; weitere kaskadiert (0,55 − 0,05k, …, 0,4 × 0,4).
        let mut cascade = 0;
        for s in sources {
            if !self.layers.iter().any(|l| l.source_id == *s) {
                let mut layer = LayerPlacement::new(*s);
                if !self.layers.is_empty() {
                    let k = cascade as f64;
                    layer.frame = Rect::new(0.55 - 0.05 * k, 0.55 - 0.05 * k, 0.4, 0.4);
                    cascade += 1;
                }
                if fitting.contains(s) {
                    layer.content_mode = ContentMode::Fit;
                }
                self.layers.push(layer);
            }
        }
        if let Some(p) = self.primary_source_id {
            if !sources.contains(&p) {
                self.primary_source_id = None;
            }
        }
        if before == sources {
            return;
        }
        match self.preset {
            Some(p) => self.arrange_ordered(p, None, true, sources),
            None => self.animation_token += 1,
        }
    }

    /// Ebene direkt ändern. Rahmen/Sichtbarkeit → eigene Anordnung (preset = None).
    pub fn update_layer(&mut self, id: Uuid, change: impl FnOnce(&mut LayerPlacement)) {
        let mut by_hand = false;
        if let Some(layer) = self.layers.iter_mut().find(|l| l.source_id == id) {
            let before = layer.clone();
            change(layer);
            by_hand = !layer.frame.approx_eq(&before.frame) || layer.is_visible != before.is_visible;
        }
        if by_hand {
            self.preset = None;
            self.set_automation(None);
        }
    }

    pub fn bring_to_front(&mut self, id: Uuid) {
        if let Some(i) = self.layers.iter().position(|l| l.source_id == id) {
            let l = self.layers.remove(i);
            self.layers.push(l);
            self.preset = None;
            self.animation_token += 1;
        }
    }

    pub fn send_to_back(&mut self, id: Uuid) {
        if let Some(i) = self.layers.iter().position(|l| l.source_id == id) {
            let l = self.layers.remove(i);
            self.layers.insert(0, l);
            self.preset = None;
            self.animation_token += 1;
        }
    }

    pub fn hide(&mut self, id: Uuid) {
        self.set_visible(id, false);
    }

    /// Hide a picture, or bring a hidden one back where it was.
    pub fn set_visible(&mut self, id: Uuid, visible: bool) {
        self.update_layer(id, |l| l.is_visible = visible);
        self.animation_token += 1;
    }

    /// Andere Quelle übernimmt Ebene, Szenen-Einträge und Hauptquellen-Rolle.
    pub fn replace_source(&mut self, old: Uuid, new: Uuid) {
        for l in self.layers.iter_mut().filter(|l| l.source_id == old) {
            l.source_id = new;
        }
        for scene in &mut self.scenes {
            for l in scene.layers.iter_mut().filter(|l| l.source_id == old) {
                l.source_id = new;
            }
        }
        if self.primary_source_id == Some(old) {
            self.primary_source_id = Some(new);
        }
    }

    pub fn save_scene(&mut self, name: Option<&str>) -> Uuid {
        let name = name.map(str::to_string).unwrap_or_else(|| {
            let mut n = self.scenes.len() + 1;
            loop {
                let candidate = format!("{} {n}", tr("Szene", "Scene"));
                if !self.scenes.iter().any(|s| s.name == candidate) {
                    break candidate;
                }
                n += 1;
            }
        });
        let scene = SavedScene { id: Uuid::new_v4(), name, layers: self.layers.clone() };
        let id = scene.id;
        self.scenes.push(scene);
        id
    }

    pub fn update_scene(&mut self, id: Uuid) {
        let layers = self.layers.clone();
        if let Some(s) = self.scenes.iter_mut().find(|s| s.id == id) {
            s.layers = layers;
        }
    }

    pub fn recall(&mut self, id: Uuid) {
        let Some(scene) = self.scenes.iter().find(|s| s.id == id).cloned() else { return };
        let mut result: Vec<LayerPlacement> = Vec::new();
        for stored in &scene.layers {
            if self.layers.iter().any(|l| l.source_id == stored.source_id) {
                result.push(stored.clone());
            }
        }
        for l in &self.layers {
            if !scene.layers.iter().any(|s| s.source_id == l.source_id) {
                let mut hidden = l.clone();
                hidden.is_visible = false;
                result.insert(0, hidden);
            }
        }
        self.layers = result;
        self.preset = None;
        self.set_automation(None);
        self.animation_token += 1;
        let fitting: Vec<Uuid> = self.layers.iter().filter(|l| l.content_mode == ContentMode::Fit).map(|l| l.source_id).collect();
        for id in fitting {
            self.reshape(id);
        }
    }

    /// Seitenverhältnis wechseln (z. B. Hochformat) und neu anordnen.
    pub fn set_aspect(&mut self, aspect: f64) {
        if (self.aspect - aspect).abs() > 1e-9 {
            self.aspect = aspect;
            if let Some(p) = self.preset {
                self.arrange(p, None, false);
            }
        }
    }
}

/// easeInOutCubic (Mac: `LayerAnimation`).
pub fn ease_in_out_cubic(t: f64) -> f64 {
    let t = t.clamp(0.0, 1.0);
    if t < 0.5 {
        4.0 * t * t * t
    } else {
        1.0 - (-2.0 * t + 2.0).powi(3) / 2.0
    }
}
