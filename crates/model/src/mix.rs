//! Mischpult-Modell einer Ausgabe (Mac: `Model/Mix.swift`).

use serde::{Deserialize, Serialize};
use uuid::Uuid;

pub const MIN_GAIN_DB: f64 = -60.0;
pub const MAX_GAIN_DB: f64 = 12.0;
/// Ganz unten = Stille
pub const SILENT_DB: f64 = -100.0;

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct MixChannel {
    pub source_id: Uuid,
    pub gain_db: f64,
    pub pan: f64,
    pub is_muted: bool,
    pub is_soloed: bool,
}

impl Default for MixChannel {
    fn default() -> Self {
        Self::new(Uuid::nil())
    }
}

impl MixChannel {
    pub fn new(source_id: Uuid) -> Self {
        Self { source_id, gain_db: 0.0, pan: 0.0, is_muted: false, is_soloed: false }
    }
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct MixModel {
    pub channels: Vec<MixChannel>,
    pub master_gain_db: f64,
}

impl MixModel {
    pub fn channel(&self, id: Uuid) -> Option<&MixChannel> {
        self.channels.iter().find(|c| c.source_id == id)
    }

    pub fn update(&mut self, id: Uuid, change: impl FnOnce(&mut MixChannel)) {
        if let Some(c) = self.channels.iter_mut().find(|c| c.source_id == id) {
            change(c);
        }
    }

    /// Kanäle an die Audio-Eingänge anpassen (Reihenfolge der Kabel); vorhandene behalten ihre Werte.
    pub fn sync_sources(&mut self, sources: &[Uuid]) {
        let old = std::mem::take(&mut self.channels);
        self.channels = sources
            .iter()
            .map(|s| old.iter().find(|c| c.source_id == *s).cloned().unwrap_or_else(|| MixChannel::new(*s)))
            .collect();
    }

    pub fn replace_source(&mut self, old: Uuid, new: Uuid) {
        for c in self.channels.iter_mut().filter(|c| c.source_id == old) {
            c.source_id = new;
        }
    }

    pub fn any_solo(&self) -> bool {
        self.channels.iter().any(|c| c.is_soloed)
    }

    /// Hörbar: nicht stumm und (kein Solo aktiv oder selbst Solo).
    pub fn is_audible(&self, c: &MixChannel) -> bool {
        !c.is_muted && (!self.any_solo() || c.is_soloed)
    }
}

/// dB → linear; ≤ −90 dB ist Stille.
pub fn db_to_linear(db: f64) -> f64 {
    if db <= -90.0 {
        0.0
    } else {
        10f64.powf(db / 20.0)
    }
}

/// Balance (nicht konstante Leistung): L = g·min(1, 1−pan), R = g·min(1, 1+pan).
pub fn pan_gains(gain: f64, pan: f64) -> (f64, f64) {
    (gain * (1.0 - pan).min(1.0), gain * (1.0 + pan).min(1.0))
}

/// Fader-Wert einrasten: 0,5-dB-Schritte, ganz unten = Stille, Pan rastet bei ±0,05 auf 0.
pub fn snap_fader(db: f64) -> f64 {
    if db <= MIN_GAIN_DB + 0.5 {
        SILENT_DB
    } else {
        ((db * 2.0).round() / 2.0).min(MAX_GAIN_DB)
    }
}

pub fn snap_pan(pan: f64) -> f64 {
    if pan.abs() < 0.05 {
        0.0
    } else {
        pan.clamp(-1.0, 1.0)
    }
}

/// „+0,0 dB“ bzw. „−∞ dB“
pub fn format_db(db: f64) -> String {
    if db <= -90.0 {
        "−∞ dB".to_string()
    } else {
        let s = format!("{:+.1} dB", db);
        s.replace('-', "−")
    }
}
