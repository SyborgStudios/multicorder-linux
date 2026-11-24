//! Pegel mit der Ballistik des Mac (`Engine/Core/LevelMeters.swift`).
//! Peak-Hold fällt mit 26 dB/s, RMS glättet über 0,25 s, Clip wird 1,5 s gehalten.

use parking_lot::Mutex;
use std::collections::HashMap;
use std::sync::Arc;
use std::time::Instant;
use uuid::Uuid;

#[derive(Clone, Copy, Debug, Default)]
pub struct Level {
    /// linear 0…1
    pub peak: f32,
    pub rms: f32,
    pub clipping: bool,
}

#[derive(Clone, Copy)]
struct State {
    peak: f32,
    rms: f32,
    last: Instant,
    clip_until: Option<Instant>,
}

impl State {
    fn decayed(&self, now: Instant) -> Level {
        let dt = now.duration_since(self.last).as_secs_f32();
        let mut peak = self.peak;
        let mut rms = self.rms;
        if dt > 0.05 {
            peak *= 10f32.powf(-26.0 * dt / 20.0);
            rms *= (1.0 - (dt - 0.05) / 0.4).max(0.0);
        }
        Level { peak, rms, clipping: self.clip_until.is_some_and(|t| now < t) }
    }
}

/// Alle Pegel der Engine, je Node (Quelle) bzw. je Kanal einer Ausgabe.
#[derive(Clone, Default)]
pub struct Meters(Arc<Mutex<HashMap<MeterKey, State>>>);

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum MeterKey {
    Source(Uuid),
    /// Kanal `source` im Mischpult der Ausgabe `output`
    Channel { output: Uuid, source: Uuid },
    Master(Uuid),
}

impl Meters {
    /// Block messen (Stereo verschachtelt).
    pub fn measure(&self, key: MeterKey, samples: &[f32]) {
        if samples.is_empty() {
            return;
        }
        let mut peak = 0f32;
        let mut sum = 0f64;
        for s in samples {
            peak = peak.max(s.abs());
            sum += (*s as f64) * (*s as f64);
        }
        let rms = (sum / samples.len() as f64).sqrt() as f32;
        self.push(key, peak, rms);
    }

    pub fn push(&self, key: MeterKey, peak: f32, rms: f32) {
        let now = Instant::now();
        let mut map = self.0.lock();
        let st = map.entry(key).or_insert(State { peak: 0.0, rms: 0.0, last: now, clip_until: None });
        let dt = now.duration_since(st.last).as_secs_f32();
        let held = st.peak * 10f32.powf(-26.0 * dt / 20.0);
        st.peak = peak.max(held);
        st.rms += (rms - st.rms) * (dt / 0.25).min(1.0);
        if peak >= 0.999 {
            st.clip_until = Some(now + std::time::Duration::from_millis(1500));
        }
        st.last = now;
    }

    pub fn level(&self, key: MeterKey) -> Level {
        self.0.lock().get(&key).map(|s| s.decayed(Instant::now())).unwrap_or_default()
    }

    pub fn remove(&self, key: MeterKey) {
        self.0.lock().remove(&key);
    }
}

/// linear → dBFS (Untergrenze −60 für die Anzeige)
pub fn to_db(linear: f32) -> f32 {
    if linear <= 1e-6 {
        -120.0
    } else {
        20.0 * linear.log10()
    }
}
