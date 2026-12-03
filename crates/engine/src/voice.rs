//! Klare Stimme (Mac: `Engine/Audio/VoiceCleanup.swift`): Tiefenfilter 80 Hz → Entrauschen
//! (DeepFilterNet3) → Leveler (sanfter Kompressor) → Limiter. Läuft als eigene Laufzeit, liest die
//! Summe seiner Eingänge und schreibt latenzkompensiert in seine eigene Zeitleiste: Ausgabe-Sample i
//! gehört zu Eingangs-Sample i. Ausgeschaltet bleibt die Verzögerung gleich (kein Sprung im Take).

use crate::audio_timeline::{AudioTimeline, CHANNELS, SAMPLE_RATE};
use crate::clock;
use crate::meters::{MeterKey, Meters};
use crate::output::{Timelines, BLOCK};
use deep_filter_rt::tract::DfTract;
use mc_model::settings::{NoiseRemoval, VoiceCleanupSettings};
use parking_lot::Mutex;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::time::Duration;
use uuid::Uuid;

/// Verzögerung der Kette (DeepFilterNet: 30 ms), in Samples.
pub const DELAY_SAMPLES: i64 = 1440;
pub const DELAY: f64 = DELAY_SAMPLES as f64 / SAMPLE_RATE;

#[derive(Clone, Debug)]
pub struct VoiceConfig {
    pub settings: VoiceCleanupSettings,
    pub inputs: Vec<Uuid>,
    /// Lesezeitpunkt relativ zu jetzt (Sekunden zurück)
    pub read_offset: f64,
}

/// Biquad (Direktform I), hier als Hochpass.
#[derive(Clone, Copy, Default)]
struct Biquad {
    b: [f32; 3],
    a: [f32; 2],
    x: [f32; 2],
    y: [f32; 2],
}

impl Biquad {
    fn highpass(freq: f32) -> Biquad {
        let w = 2.0 * std::f32::consts::PI * freq / SAMPLE_RATE as f32;
        let (s, c) = w.sin_cos();
        let q = std::f32::consts::FRAC_1_SQRT_2;
        let alpha = s / (2.0 * q);
        let a0 = 1.0 + alpha;
        Biquad {
            b: [(1.0 + c) / 2.0 / a0, -(1.0 + c) / a0, (1.0 + c) / 2.0 / a0],
            a: [-2.0 * c / a0, (1.0 - alpha) / a0],
            ..Default::default()
        }
    }
    fn process(&mut self, x: f32) -> f32 {
        let y = self.b[0] * x + self.b[1] * self.x[0] + self.b[2] * self.x[1] - self.a[0] * self.y[0] - self.a[1] * self.y[1];
        self.x = [x, self.x[0]];
        self.y = [y, self.y[0]];
        y
    }
}

/// Sanfter Kompressor (Leveler) und Spitzenbegrenzer.
struct Dynamics {
    env: f32,
    gain: f32,
    limit_gain: f32,
}

impl Dynamics {
    fn new() -> Dynamics {
        Dynamics { env: 0.0, gain: 1.0, limit_gain: 1.0 }
    }

    fn level(&mut self, buf: &mut [f32]) {
        // RMS-Hüllkurve ~50 ms; Schwelle −26 dBFS, 3:1, +8 dB Aufholverstärkung
        let a_env = (-1.0 / (0.05 * SAMPLE_RATE as f32)).exp();
        let a_att = (-1.0 / (0.010 * SAMPLE_RATE as f32)).exp();
        let a_rel = (-1.0 / (0.250 * SAMPLE_RATE as f32)).exp();
        let threshold = 10f32.powf(-26.0 / 20.0);
        let makeup = 10f32.powf(8.0 / 20.0);
        for s in buf.iter_mut() {
            self.env = a_env * self.env + (1.0 - a_env) * *s * *s;
            let rms = self.env.sqrt();
            let target = if rms > threshold { (threshold / rms).powf(1.0 - 1.0 / 3.0) } else { 1.0 };
            let a = if target < self.gain { a_att } else { a_rel };
            self.gain = a * self.gain + (1.0 - a) * target;
            *s *= self.gain * makeup;
        }
    }

    fn limit(&mut self, buf: &mut [f32]) {
        // Spitzen unter −1 dBFS halten: schneller Angriff, 100 ms Rückkehr
        let ceiling = 10f32.powf(-1.0 / 20.0);
        let a_rel = (-1.0 / (0.1 * SAMPLE_RATE as f32)).exp();
        for s in buf.iter_mut() {
            let need = if s.abs() * self.limit_gain > ceiling { ceiling / s.abs() } else { 1.0 };
            self.limit_gain = if need < self.limit_gain { need } else { a_rel * self.limit_gain + (1.0 - a_rel) * 1.0 };
            *s = (*s * self.limit_gain).clamp(-ceiling, ceiling);
        }
    }
}

fn atten_limit(n: NoiseRemoval) -> Option<f32> {
    match n {
        NoiseRemoval::Off => None,
        NoiseRemoval::Light => Some(12.0),
        NoiseRemoval::Medium => Some(20.0),
        NoiseRemoval::Strong => Some(100.0),
    }
}

pub struct VoiceRuntime {
    pub config: Arc<Mutex<VoiceConfig>>,
    pub output: Arc<AudioTimeline>,
    stop: Arc<AtomicBool>,
    thread: Option<std::thread::JoinHandle<()>>,
}

impl Drop for VoiceRuntime {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::SeqCst);
        if let Some(t) = self.thread.take() {
            let _ = t.join();
        }
    }
}

impl VoiceRuntime {
    pub fn start(id: Uuid, bypassed: Arc<AtomicBool>, config: VoiceConfig, timelines: Timelines, meters: Meters) -> VoiceRuntime {
        let config = Arc::new(Mutex::new(config));
        let output = Arc::new(AudioTimeline::new(8.0));
        let stop = Arc::new(AtomicBool::new(false));
        let (c, o, s) = (config.clone(), output.clone(), stop.clone());
        let thread = std::thread::Builder::new()
            .name("voice-cleanup".into())
            .spawn(move || run(id, c, o, s, bypassed, timelines, meters))
            .ok();
        VoiceRuntime { config, output, stop, thread }
    }
}

fn run(id: Uuid, config: Arc<Mutex<VoiceConfig>>, output: Arc<AudioTimeline>, stop: Arc<AtomicBool>, bypassed: Arc<AtomicBool>, timelines: Timelines, meters: Meters) {
    let mut df = DfTract::default();
    let mut current_limit: Option<f32> = None;
    let mut hp = [Biquad::highpass(80.0), Biquad::highpass(80.0)];
    let mut dynamics = Dynamics::new();
    let mut next: Option<i64> = None;
    let mut input = vec![0f32; BLOCK * CHANNELS];
    let mut sum = vec![0f32; BLOCK * CHANNELS];
    let mut mono = ndarray::Array2::<f32>::zeros((1, BLOCK));
    let mut enhanced = ndarray::Array2::<f32>::zeros((1, BLOCK));
    // Verzögerungsleitung für den ausgeschalteten Zustand (gleiche Latenz)
    let mut delay_line: std::collections::VecDeque<f32> = std::iter::repeat_n(0.0, DELAY_SAMPLES as usize * CHANNELS).collect();
    // The voice after "Remove Rumble", held back as long: what goes on when noise removal is off
    let mut filtered_line: std::collections::VecDeque<f32> = std::iter::repeat_n(0.0, DELAY_SAMPLES as usize).collect();
    let mut out = vec![0f32; BLOCK * CHANNELS];
    while !stop.load(Ordering::SeqCst) {
        let cfg = config.lock().clone();
        let target = clock::sample_index(clock::now() - cfg.read_offset);
        let mut index = next.unwrap_or(target - BLOCK as i64);
        if target - index > 48_000 {
            index = target - BLOCK as i64;
        }
        if let Some(l) = atten_limit(cfg.settings.noise_removal) {
            if current_limit != Some(l) {
                df.set_atten_lim(l);
                current_limit = Some(l);
            }
        }
        while index + BLOCK as i64 <= target {
            sum.iter_mut().for_each(|s| *s = 0.0);
            for i in &cfg.inputs {
                if let Some(t) = timelines.get(*i) {
                    t.read(&mut input, index);
                    for (s, v) in sum.iter_mut().zip(&input) {
                        *s += *v;
                    }
                }
            }
            let bypass = bypassed.load(Ordering::Relaxed);
            // Eingang immer durch die Verzögerungsleitung (für den ausgeschalteten Zustand)
            for v in &sum {
                delay_line.push_back(*v);
            }
            let delayed: Vec<f32> = delay_line.drain(..BLOCK * CHANNELS).collect();
            // Tiefenfilter auf Mono (Stimme) – in every block, so that its held-back copy has no gaps
            for i in 0..BLOCK {
                let mut l = sum[i * 2];
                let mut r = sum[i * 2 + 1];
                if cfg.settings.low_cut {
                    l = hp[0].process(l);
                    r = hp[1].process(r);
                }
                mono[[0, i]] = (l + r) * 0.5;
                filtered_line.push_back(mono[[0, i]]);
            }
            let filtered: Vec<f32> = filtered_line.drain(..BLOCK).collect();
            if bypass {
                out.copy_from_slice(&delayed);
            } else {
                // dann Entrauschen
                let processed: Vec<f32> = if atten_limit(cfg.settings.noise_removal).is_some() {
                    if df.process(mono.view(), enhanced.view_mut()).is_err() {
                        enhanced.assign(&mono);
                    }
                    enhanced.iter().copied().collect()
                } else {
                    // ohne Entrauschen dieselbe Verzögerung einhalten – with the rumble removed,
                    // if that is on (taken from the unfiltered input, the switch did nothing here)
                    filtered
                };
                let mut voice = processed;
                if cfg.settings.leveling {
                    dynamics.level(&mut voice);
                }
                dynamics.limit(&mut voice);
                for i in 0..BLOCK {
                    out[i * 2] = voice[i];
                    out[i * 2 + 1] = voice[i];
                }
            }
            // latenzkompensiert: gehört zum Eingang vor DELAY_SAMPLES
            output.write_exact(&out, index - DELAY_SAMPLES);
            meters.measure(MeterKey::Source(id), &out);
            index += BLOCK as i64;
        }
        next = Some(index);
        std::thread::sleep(Duration::from_millis(5));
    }
}
