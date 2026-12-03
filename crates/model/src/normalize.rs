//! "Normalize Audio" in the edit (Mac: `Editor/Model/AudioNormalization.swift`): the clip volumes
//! that bring sound clips to one loudness or one peak – each clip on its own or all together.
//! The engine measures (`mc_engine::loudness::level`), the arithmetic is here.

use crate::edit::MAX_CLIP_GAIN_DB;
use crate::i18n::tr;
use crate::mix::MIN_GAIN_DB;
use std::collections::HashMap;
use uuid::Uuid;

/// Integrated loudness of 400 ms blocks (mean squares, K-weighted) in LUFS after ITU-R BS.1770 –
/// also of the blocks of several pieces together. −∞ for silence or without blocks.
pub fn integrated_loudness(blocks: &[f64]) -> f64 {
    let loudness = |ms: f64| -0.691 + 10.0 * ms.log10();
    let audible: Vec<f64> = blocks.iter().copied().filter(|b| *b > 0.0 && loudness(*b) > -70.0).collect();
    if audible.is_empty() {
        return f64::NEG_INFINITY;
    }
    let threshold = loudness(audible.iter().sum::<f64>() / audible.len() as f64) - 10.0;
    let gated: Vec<f64> = audible.into_iter().filter(|b| loudness(*b) > threshold).collect();
    loudness(gated.iter().sum::<f64>() / gated.len() as f64)
}

/// "+6 dB", "−3.5 dB", "0 dB" (with a real minus sign).
pub fn gain_text(decibels: f64, decimals: usize) -> String {
    let rounded = format!("{:.*}", decimals, decibels.abs());
    let is_zero = rounded.parse::<f64>().is_ok_and(|v| v == 0.0);
    let sign = if is_zero {
        ""
    } else if decibels > 0.0 {
        "+"
    } else {
        "−"
    };
    format!("{sign}{rounded} dB")
}

/// How loud a piece of sound is at a clip volume of 0 dB.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct SoundLevel {
    /// Mean square of each 400 ms block (K-weighted, both channels) – for the loudness
    pub blocks: Vec<f64>,
    /// The highest sample (linear, 1 = full scale)
    pub peak: f32,
}

impl SoundLevel {
    /// Integrated loudness in LUFS with `gain_db` applied (−∞: silent or shorter than 400 ms).
    pub fn loudness(&self, gain_db: f64) -> f64 {
        integrated_loudness(&self.scaled_blocks(gain_db))
    }

    /// The highest sample in dBFS with `gain_db` applied (−∞: silent).
    pub fn peak_decibels(&self, gain_db: f64) -> f64 {
        if self.peak > 0.0 {
            20.0 * (self.peak as f64).log10() + gain_db
        } else {
            f64::NEG_INFINITY
        }
    }

    pub fn scaled_blocks(&self, gain_db: f64) -> Vec<f64> {
        let factor = 10f64.powf(gain_db / 10.0);
        self.blocks.iter().map(|b| b * factor).collect()
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Measure {
    /// Integrated loudness (ITU-R BS.1770, EBU R128) – how loud it sounds
    #[default]
    Loudness,
    /// The highest sample
    Peak,
}

impl Measure {
    pub const ALL: [Measure; 2] = [Measure::Loudness, Measure::Peak];

    pub fn label(self) -> &'static str {
        match self {
            Measure::Loudness => tr("Lautheit (LUFS)", "Loudness (LUFS)"),
            Measure::Peak => tr("Spitzenpegel (dBFS)", "Peak (dBFS)"),
        }
    }

    pub fn unit(self) -> &'static str {
        match self {
            Measure::Loudness => "LUFS",
            Measure::Peak => "dBFS",
        }
    }

    pub fn default_target(self) -> f64 {
        match self {
            Measure::Loudness => -16.0,
            Measure::Peak => -1.0,
        }
    }

    pub fn target_range(self) -> std::ops::RangeInclusive<f64> {
        match self {
            Measure::Loudness => -40.0..=-5.0,
            Measure::Peak => -30.0..=0.0,
        }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Scope {
    /// Every clip reaches the target
    #[default]
    EachClip,
    /// One change for all: together they reach the target, quieter and louder clips stay so
    Together,
}

impl Scope {
    pub const ALL: [Scope; 2] = [Scope::EachClip, Scope::Together];

    pub fn label(self) -> &'static str {
        match self {
            Scope::EachClip => tr("Jeder Clip", "Each Clip"),
            Scope::Together => tr("Alle zusammen", "All Together"),
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct Piece {
    pub clip_id: Uuid,
    pub gain_db: f64,
    pub level: SoundLevel,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Outcome {
    /// The new clip volumes (only of clips that change)
    pub gains: HashMap<Uuid, f64>,
    /// Silent clips (or, by loudness, clips shorter than 400 ms) that stayed as they were
    pub skipped: usize,
    /// Clips whose volume is pulled all the way down: silent on purpose, they stay so
    pub silenced: usize,
    /// Measured clips that have the volume they need already
    pub at_target: usize,
    /// Clips that would have needed more than the highest volume
    pub limited: usize,
    /// Clips whose peaks now go over full scale (without a limiter they would distort)
    pub over_full_scale: usize,
}

/// Edit → "Normalize Audio …": sound clips brought to one level – by loudness or by peak, each on
/// its own or all together (their balance stays).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct AudioNormalization {
    pub measure: Measure,
    pub target: f64,
    pub scope: Scope,
}

impl Default for AudioNormalization {
    fn default() -> Self {
        Self { measure: Measure::Loudness, target: Measure::Loudness.default_target(), scope: Scope::EachClip }
    }
}

impl AudioNormalization {
    fn level(&self, sound: &SoundLevel, gain_db: f64) -> f64 {
        match self.measure {
            Measure::Loudness => sound.loudness(gain_db),
            Measure::Peak => sound.peak_decibels(gain_db),
        }
    }

    /// The clip volumes that bring `pieces` to the target.
    pub fn outcome(&self, pieces: &[Piece]) -> Outcome {
        let mut outcome = Outcome::default();
        // A clip at the lowest volume plays nothing (the mixer's "−∞ dB"): whoever pulled it down
        // there wants it silent, and a level for the others must not bring it back.
        let sounding: Vec<&Piece> = pieces.iter().filter(|p| p.gain_db > MIN_GAIN_DB).collect();
        outcome.silenced = pieces.len() - sounding.len();
        let measurable: Vec<&Piece> = sounding.iter().copied().filter(|p| self.level(&p.level, 0.0).is_finite()).collect();
        outcome.skipped = sounding.len() - measurable.len();
        if measurable.is_empty() {
            return outcome;
        }
        let mut wanted: HashMap<Uuid, f64> = HashMap::new();
        match self.scope {
            Scope::EachClip => {
                for p in &measurable {
                    wanted.insert(p.clip_id, self.target - self.level(&p.level, 0.0));
                }
            }
            Scope::Together => {
                let current = match self.measure {
                    Measure::Loudness => integrated_loudness(&measurable.iter().flat_map(|p| p.level.scaled_blocks(p.gain_db)).collect::<Vec<_>>()),
                    Measure::Peak => measurable.iter().map(|p| p.level.peak_decibels(p.gain_db)).fold(f64::NEG_INFINITY, f64::max),
                };
                if !current.is_finite() {
                    // Nothing of them is loud enough to be measured at the volumes they have
                    outcome.skipped += measurable.len();
                    return outcome;
                }
                for p in &measurable {
                    wanted.insert(p.clip_id, p.gain_db + self.target - current);
                }
            }
        }
        for p in &measurable {
            let Some(gain) = wanted.get(&p.clip_id).copied() else { continue };
            let clamped = gain.clamp(MIN_GAIN_DB, MAX_CLIP_GAIN_DB);
            // Only at the upper end: a clip that would go below the lowest volume is as good as
            // silent there.
            if gain - clamped > 0.05 {
                outcome.limited += 1;
            }
            if p.level.peak_decibels(clamped) > 0.05 {
                outcome.over_full_scale += 1;
            }
            if (clamped - p.gain_db).abs() >= 0.05 {
                outcome.gains.insert(p.clip_id, (clamped * 10.0).round() / 10.0);
            } else if (clamped - gain).abs() <= 0.05 {
                outcome.at_target += 1;
            }
        }
        outcome
    }
}
