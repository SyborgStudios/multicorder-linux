//! Übergänge zwischen Anordnungen (Mac: `Engine/Video/LayerAnimation.swift`).
//! Neue Animation startet vom aktuell Gezeigten; direktes Ziehen ändert nur das Ziel.

use crate::compositor::DrawLayer;
use mc_model::composition::{ease_in_out_cubic, LayerPlacement, Rect};
use mc_model::CompositionModel;
use uuid::Uuid;

#[derive(Clone, Debug)]
struct Shown {
    id: Uuid,
    layer: DrawLayer,
}

#[derive(Default)]
pub struct Animator {
    from: Vec<Shown>,
    to: Vec<LayerPlacement>,
    start: f64,
    duration: f64,
    token: Option<u64>,
}

fn draw(l: &LayerPlacement) -> DrawLayer {
    DrawLayer {
        frame: l.frame,
        crop: l.crop,
        content_mode: l.effective_content_mode(),
        corner_radius: l.corner_radius,
        opacity: if l.is_visible { 1.0 } else { 0.0 },
    }
}

impl Animator {
    /// Ziel übernehmen; bei neuem `animation_token` startet ein Übergang.
    pub fn set_target(&mut self, c: &CompositionModel, now: f64) {
        match self.token {
            None => {
                self.from = c.layers.iter().map(|l| Shown { id: l.source_id, layer: draw(l) }).collect();
                self.start = f64::NEG_INFINITY;
            }
            Some(t) if t != c.animation_token => {
                self.from = self.current(now);
                self.start = now;
            }
            _ => {}
        }
        self.token = Some(c.animation_token);
        self.duration = c.transition_duration.max(0.0);
        self.to = c.layers.clone();
    }

    /// Ebenen zum Zeitpunkt `now`, in der Reihenfolge des Ziels.
    fn current(&self, now: f64) -> Vec<Shown> {
        let t = if self.duration <= 0.0 { 1.0 } else { ((now - self.start) / self.duration).clamp(0.0, 1.0) };
        let e = ease_in_out_cubic(t);
        self.to
            .iter()
            .map(|target| {
                let goal = draw(target);
                let layer = match self.from.iter().find(|s| s.id == target.source_id) {
                    Some(from) if e < 1.0 => {
                        let a = &from.layer;
                        // Erscheinende/verschwindende Ebenen blenden an Ort und Stelle.
                        let (fa, fb) = if a.opacity < 0.5 && goal.opacity > 0.5 {
                            (goal.frame, goal.frame)
                        } else if a.opacity > 0.5 && goal.opacity < 0.5 {
                            (a.frame, a.frame)
                        } else {
                            (a.frame, goal.frame)
                        };
                        DrawLayer {
                            frame: Rect::lerp(fa, fb, e),
                            crop: Rect::lerp(a.crop, goal.crop, e),
                            content_mode: goal.content_mode,
                            corner_radius: a.corner_radius + (goal.corner_radius - a.corner_radius) * e,
                            opacity: a.opacity + (goal.opacity - a.opacity) * e,
                        }
                    }
                    None if e < 1.0 && goal.opacity > 0.0 => DrawLayer { opacity: e, ..goal },
                    _ => goal,
                };
                Shown { id: target.source_id, layer }
            })
            .collect()
    }

    pub fn layers(&self, now: f64) -> Vec<(Uuid, DrawLayer)> {
        self.current(now).into_iter().map(|s| (s.id, s.layer)).collect()
    }
}

/// Ebenen auf dem Weg von `from` zu `to` (`e` = Fortschritt 0–1, wird geglättet), mit denselben Regeln wie
/// live – für Szenenwechsel im Schnitt. Reihenfolge wie `to`.
pub fn interpolate(from: &[LayerPlacement], to: &[LayerPlacement], e: f64) -> Vec<(Uuid, DrawLayer)> {
    let a = Animator {
        from: from.iter().map(|l| Shown { id: l.source_id, layer: draw(l) }).collect(),
        to: to.to_vec(),
        start: 0.0,
        duration: 1.0,
        token: Some(0),
    };
    a.layers(e.clamp(0.0, 1.0))
}

/// Ebenen ohne Übergang.
pub fn layers_of(to: &[LayerPlacement]) -> Vec<(Uuid, DrawLayer)> {
    to.iter().map(|l| (l.source_id, draw(l))).collect()
}
