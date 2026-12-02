//! Lautheit für Exporte (Mac: `Editor/Render/AudioMaster.swift`): Messung nach ITU-R BS.1770-4 /
//! EBU R128 (K-Bewertung, 400-ms-Blöcke mit 75 % Überlappung, Gates bei −70 LUFS und 10 LU
//! darunter), True Peak (4× überabgetastet) und ein Brickwall-Limiter mit 5 ms Vorschau.

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum LoudnessTarget {
    #[default]
    Original,
    Podcast,
    Streaming,
}

impl LoudnessTarget {
    pub const ALL: [LoudnessTarget; 3] = [LoudnessTarget::Original, LoudnessTarget::Podcast, LoudnessTarget::Streaming];
    /// Ziel-Lautheit (None: so lassen wie gemischt).
    pub fn lufs(self) -> Option<f64> {
        match self {
            LoudnessTarget::Original => None,
            LoudnessTarget::Podcast => Some(-16.0),
            LoudnessTarget::Streaming => Some(-14.0),
        }
    }
    pub fn label(self) -> &'static str {
        use mc_model::i18n::tr;
        match self {
            LoudnessTarget::Original => tr("Wie aufgenommen", "As Recorded"),
            LoudnessTarget::Podcast => tr("Podcast (−16 LUFS)", "Podcast (−16 LUFS)"),
            LoudnessTarget::Streaming => tr("YouTube & Streaming (−14 LUFS)", "YouTube & Streaming (−14 LUFS)"),
        }
    }
    pub fn detail(self) -> &'static str {
        use mc_model::i18n::tr;
        match self {
            LoudnessTarget::Original => tr("Der Ton bleibt genau wie gemischt.", "The sound stays exactly as mixed."),
            LoudnessTarget::Podcast => tr(
                "Was Apple Podcasts und die meisten Podcast-Hoster empfehlen. Spitzen bleiben unter −1 dB.",
                "What Apple Podcasts and most podcast hosts recommend. Peaks stay below −1 dB.",
            ),
            LoudnessTarget::Streaming => tr(
                "YouTube, Spotify und Instagram regeln lautere Videos auf etwa diesen Pegel herunter. Spitzen bleiben unter −1 dB.",
                "YouTube, Spotify and Instagram turn louder videos down to about this level. Peaks stay below −1 dB.",
            ),
        }
    }
}

/// Was die Lautheit eines Exports war und wurde.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct LoudnessResult {
    pub before: f64,
    pub after: f64,
    pub true_peak: f64,
}

/// Decke des Limiters: 1,5 dB unter Vollaussteuerung lässt dem Encoder Luft (True Peak < −1 dB).
pub fn ceiling() -> f32 {
    10f32.powf(-1.5 / 20.0)
}

#[derive(Clone, Copy)]
struct Biquad {
    b0: f64,
    b1: f64,
    b2: f64,
    a1: f64,
    a2: f64,
    x1: f64,
    x2: f64,
    y1: f64,
    y2: f64,
}

impl Biquad {
    const fn new(b0: f64, b1: f64, b2: f64, a1: f64, a2: f64) -> Biquad {
        Biquad { b0, b1, b2, a1, a2, x1: 0.0, x2: 0.0, y1: 0.0, y2: 0.0 }
    }
    fn process(&mut self, x: f64) -> f64 {
        let y = self.b0 * x + self.b1 * self.x1 + self.b2 * self.x2 - self.a1 * self.y1 - self.a2 * self.y2;
        self.x2 = self.x1;
        self.x1 = x;
        self.y2 = self.y1;
        self.y1 = y;
        y
    }
}

/// Die beiden Stufen der K-Bewertung (Kuhschwanz, dann Hochpass) für 48 kHz, BS.1770 Tab. 1 und 2.
#[derive(Clone, Copy)]
struct KWeighting {
    shelf: Biquad,
    high_pass: Biquad,
}

impl KWeighting {
    fn new() -> KWeighting {
        KWeighting {
            shelf: Biquad::new(1.53512485958697, -2.69169618940638, 1.19839281085285, -1.69065929318241, 0.73248077421585),
            high_pass: Biquad::new(1.0, -2.0, 1.0, -1.99004745483398, 0.99007225036621),
        }
    }
    fn process(&mut self, x: f64) -> f64 {
        self.high_pass.process(self.shelf.process(x))
    }
}

/// Spitzen zwischen den Samples: drei Punkte zwischen je zwei, aus einem 8-Tap-Sinc mit Fenster.
struct TruePeak {
    history: [f32; 8],
    index: usize,
    phases: [[f32; 8]; 3],
}

impl TruePeak {
    fn new() -> TruePeak {
        let mut phases = [[0f32; 8]; 3];
        for (p, fraction) in [0.25f64, 0.5, 0.75].iter().enumerate() {
            for j in 0..8 {
                let d = fraction - (j as f64 - 3.0);
                let sinc = if d == 0.0 { 1.0 } else { (std::f64::consts::PI * d).sin() / (std::f64::consts::PI * d) };
                let window = 0.5 * (1.0 + (std::f64::consts::PI * d / 4.0).cos());
                phases[p][j] = (sinc * window) as f32;
            }
        }
        TruePeak { history: [0.0; 8], index: 0, phases }
    }
    fn peak(&mut self, sample: f32) -> f32 {
        self.history[self.index] = sample;
        self.index = (self.index + 1) % 8;
        let mut peak = self.history[(self.index + 3) % 8].abs();
        for c in &self.phases {
            let mut v = 0f32;
            for (j, cj) in c.iter().enumerate() {
                v += self.history[(self.index + j) % 8] * cj;
            }
            peak = peak.max(v.abs());
        }
        peak
    }
}

pub struct LoudnessMeter {
    filters: [KWeighting; 2],
    sub_energy: f64,
    sub_frames: usize,
    recent: Vec<f64>,
    /// Mittleres Quadrat (links + rechts) jedes 400-ms-Blocks
    pub blocks: Vec<f64>,
    peaks: Option<[TruePeak; 2]>,
    pub true_peak: f32,
}

const SUB_BLOCK: usize = 4_800;

impl LoudnessMeter {
    pub fn new(true_peak: bool) -> LoudnessMeter {
        LoudnessMeter {
            filters: [KWeighting::new(), KWeighting::new()],
            sub_energy: 0.0,
            sub_frames: 0,
            recent: Vec::new(),
            blocks: Vec::new(),
            peaks: true_peak.then(|| [TruePeak::new(), TruePeak::new()]),
            true_peak: 0.0,
        }
    }

    /// Stereo verschränkt, 48 kHz.
    pub fn add(&mut self, samples: &[f32]) {
        for f in samples.chunks_exact(2) {
            let l = self.filters[0].process(f[0] as f64);
            let r = self.filters[1].process(f[1] as f64);
            self.sub_energy += l * l + r * r;
            self.sub_frames += 1;
            if self.sub_frames == SUB_BLOCK {
                self.recent.push(self.sub_energy);
                if self.recent.len() > 4 {
                    self.recent.remove(0);
                }
                if self.recent.len() == 4 {
                    self.blocks.push(self.recent.iter().sum::<f64>() / (4 * SUB_BLOCK) as f64);
                }
                self.sub_energy = 0.0;
                self.sub_frames = 0;
            }
            if let Some(p) = self.peaks.as_mut() {
                self.true_peak = self.true_peak.max(p[0].peak(f[0])).max(p[1].peak(f[1]));
            }
        }
    }

    /// Integrierte Lautheit in LUFS (−∞ bei Stille oder weniger als 400 ms).
    pub fn integrated(&self) -> f64 {
        mc_model::normalize::integrated_loudness(&self.blocks)
    }

    pub fn true_peak_db(&self) -> f64 {
        20.0 * (self.true_peak.max(1e-9) as f64).log10()
    }
}

/// How loud a piece of a sound track is, as it plays at 0 dB (Mac: `AudioMaster.level`):
/// `frames` stereo frames from sample index `start` of the track `track` in the file `path` – for
/// "Normalize Audio". `cancelled` stops it (then `None`), `progress` is given 0…1.
pub fn level(
    path: &std::path::Path,
    track: usize,
    start: i64,
    frames: i64,
    cancelled: &std::sync::atomic::AtomicBool,
    mut progress: impl FnMut(f64),
) -> anyhow::Result<Option<mc_model::normalize::SoundLevel>> {
    let mut reader = crate::media::AudioReader::open(path, track)?;
    let mut meter = LoudnessMeter::new(false);
    let mut peak = 0f32;
    let mut read = 0i64;
    while read < frames {
        if cancelled.load(std::sync::atomic::Ordering::Relaxed) {
            return Ok(None);
        }
        let n = (frames - read).min(48_000) as usize;
        let data = reader.read(start + read, n);
        meter.add(&data);
        peak = data.iter().fold(peak, |p, v| p.max(v.abs()));
        read += n as i64;
        progress(read as f64 / frames.max(1) as f64);
    }
    Ok(Some(mc_model::normalize::SoundLevel { blocks: meter.blocks, peak }))
}

/// Brickwall-Limiter mit Vorschau: der Pegel sinkt sanft, bevor eine Spitze über die Decke ginge,
/// und erholt sich in etwa 150 ms. Ausgabe `lookahead − 1` Frames später; `flush` liefert den Rest.
pub struct PeakLimiter {
    pub ceiling: f32,
    lookahead: usize,
    release: f64,
    queue_index: Vec<usize>,
    queue_value: Vec<f32>,
    queue_head: usize,
    queue_count: usize,
    minima: Vec<f32>,
    minima_sum: f64,
    delay: Vec<f32>,
    frame: usize,
    gain: f64,
    pub maximum_reduction: f32,
}

impl PeakLimiter {
    pub fn new(ceiling: f32) -> PeakLimiter {
        let lookahead = 240;
        PeakLimiter {
            ceiling,
            lookahead,
            release: 1.0 - (-1.0 / (0.15 * 48_000.0f64)).exp(),
            queue_index: vec![0; lookahead + 1],
            queue_value: vec![1.0; lookahead + 1],
            queue_head: 0,
            queue_count: 0,
            minima: vec![1.0; lookahead],
            minima_sum: lookahead as f64,
            delay: vec![0.0; lookahead * 2],
            frame: 0,
            gain: 1.0,
            maximum_reduction: 1.0,
        }
    }

    pub fn process(&mut self, samples: &[f32], out: &mut Vec<f32>) {
        for f in samples.chunks_exact(2) {
            self.push(f[0], f[1], out);
        }
    }

    pub fn flush(&mut self, out: &mut Vec<f32>) {
        for _ in 0..self.lookahead - 1 {
            self.push(0.0, 0.0, out);
        }
    }

    fn push(&mut self, left: f32, right: f32, out: &mut Vec<f32>) {
        let level = left.abs().max(right.abs());
        let needed = if level > self.ceiling { self.ceiling / level } else { 1.0 };
        let cap = self.lookahead + 1;
        while self.queue_count > 0 && self.queue_value[(self.queue_head + self.queue_count - 1) % cap] >= needed {
            self.queue_count -= 1;
        }
        self.queue_index[(self.queue_head + self.queue_count) % cap] = self.frame;
        self.queue_value[(self.queue_head + self.queue_count) % cap] = needed;
        self.queue_count += 1;
        let slot = self.frame % self.lookahead;
        self.delay[slot * 2] = left;
        self.delay[slot * 2 + 1] = right;
        let frame = self.frame;
        self.frame += 1;
        if frame + 1 < self.lookahead {
            return;
        }
        let ready = frame - (self.lookahead - 1);
        while self.queue_index[self.queue_head] < ready {
            self.queue_head = (self.queue_head + 1) % cap;
            self.queue_count -= 1;
        }
        let minimum = self.queue_value[self.queue_head];
        let ms = ready % self.lookahead;
        self.minima_sum += minimum as f64 - self.minima[ms] as f64;
        self.minima[ms] = minimum;
        let smoothed = (self.minima_sum / self.lookahead as f64).max(0.0);
        self.gain = smoothed.min(self.gain + (1.0 - self.gain) * self.release);
        self.maximum_reduction = self.maximum_reduction.min(self.gain as f32);
        let d = ready % self.lookahead;
        out.push(self.delay[d * 2] * self.gain as f32);
        out.push(self.delay[d * 2 + 1] * self.gain as f32);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sine(seconds: f64, peak_db: f64, freq: f64) -> Vec<f32> {
        let frames = (seconds * 48_000.0) as usize;
        let amp = 10f64.powf(peak_db / 20.0);
        let mut v = vec![0f32; frames * 2];
        for f in 0..frames {
            let x = ((2.0 * std::f64::consts::PI * freq * f as f64 / 48_000.0).sin() * amp) as f32;
            v[f * 2] = x;
            v[f * 2 + 1] = x;
        }
        v
    }

    fn measure(samples: &[f32], tp: bool) -> LoudnessMeter {
        let mut m = LoudnessMeter::new(tp);
        // In ungleichen Stücken, wie der Leser sie liefert
        let mut offset = 0;
        let mut chunk = 1000;
        while offset < samples.len() / 2 {
            let frames = chunk.min(samples.len() / 2 - offset);
            m.add(&samples[offset * 2..(offset + frames) * 2]);
            offset += frames;
            chunk = if chunk == 1000 { 4801 } else { 1000 };
        }
        m
    }

    #[test]
    fn stereo_sine_at_minus_23_measures_minus_23() {
        assert!((measure(&sine(20.0, -23.0, 1000.0), false).integrated() + 23.0).abs() < 0.1);
        assert!((measure(&sine(20.0, -33.0, 1000.0), false).integrated() + 33.0).abs() < 0.1);
    }

    #[test]
    fn quiet_parts_and_pauses_are_gated_out() {
        let very_quiet = sine(10.0, -72.0, 1000.0);
        let quiet = sine(10.0, -36.0, 1000.0);
        let program = [very_quiet.clone(), quiet.clone(), sine(60.0, -23.0, 1000.0), quiet, very_quiet].concat();
        assert!((measure(&program, false).integrated() + 23.0).abs() < 0.1);
        let loud = sine(10.0, -20.0, 1000.0);
        let silence = vec![0f32; 5 * 48_000 * 2];
        assert!((measure(&[loud.clone(), silence.clone(), loud].concat(), false).integrated() + 20.0).abs() < 0.1);
        assert_eq!(measure(&silence, false).integrated(), f64::NEG_INFINITY);
    }

    #[test]
    fn true_peak_sees_peaks_between_samples() {
        let mut s = Vec::new();
        for f in 0..4800 {
            let v = ((2.0 * std::f64::consts::PI * 12_000.0 * f as f64 / 48_000.0 + std::f64::consts::PI / 4.0).sin() * 0.5) as f32;
            s.push(v);
            s.push(v);
        }
        let m = measure(&s, true);
        assert!(m.true_peak_db() > -7.0 && m.true_peak_db() < -5.5, "{}", m.true_peak_db());
    }

    #[test]
    fn limiter_holds_the_ceiling_and_keeps_the_length() {
        let c = ceiling();
        let mut l = PeakLimiter::new(c);
        let mut input = sine(3.0, -12.0, 220.0);
        for click in [1000usize, 73000] {
            for f in click..click + 20 {
                input[f * 2] = if f % 2 == 0 { 1.8 } else { -1.8 };
                input[f * 2 + 1] = input[f * 2];
            }
        }
        let mut out = Vec::new();
        l.process(&input, &mut out);
        l.flush(&mut out);
        assert_eq!(out.len(), input.len());
        assert!(out.iter().fold(0f32, |m, v| m.max(v.abs())) <= c + 1e-6);
        assert!(l.maximum_reduction < 0.5);
        assert!((out[70_000 * 2] - input[70_000 * 2]).abs() < 1e-4);
    }

    #[test]
    fn limiter_leaves_quiet_sound_alone() {
        let mut l = PeakLimiter::new(0.84);
        let input = sine(1.0, -6.0, 1000.0);
        let mut out = Vec::new();
        l.process(&input, &mut out);
        l.flush(&mut out);
        assert_eq!(out.len(), input.len());
        for f in (0..input.len() / 2).step_by(997) {
            assert!((out[f * 2] - input[f * 2]).abs() < 1e-6);
        }
        assert_eq!(l.maximum_reduction, 1.0);
    }
}
