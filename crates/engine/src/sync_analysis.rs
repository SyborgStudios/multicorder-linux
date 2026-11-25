//! Finding flashes in a camera's brightness and clicks in a microphone's sound, and what a sync
//! check makes of them (Mac: `Sync/SyncAnalysis.swift`). No devices in here: only numbers.

use mc_model::settings::AUDIO_DELAY_RANGE;

/// The result of a sync check: how far a microphone's sound and a camera's picture of the same
/// moment are apart, as they land in a recording.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct SyncMeasurement {
    /// Seconds the sound comes after the picture (negative: before it).
    pub sound_behind_picture: f64,
    /// Largest distance of a single flash from that value, in seconds.
    pub spread: f64,
    /// Flashes both seen and heard.
    pub count: usize,
    /// How late the camera stamps what it sees, and the microphone what it hears (seconds).
    pub picture_delay: f64,
    pub sound_delay: f64,
    /// Measured against a camera and microphone known to be in sync (else against when the flash
    /// and click were due, which screens and speakers can shift by a few dozen milliseconds).
    pub is_referenced: bool,
}

impl SyncMeasurement {
    /// Picture and sound closer than this are in sync (well under one frame).
    pub const TOLERANCE: f64 = 0.015;
    /// More spread than this: the measurement is shaky.
    pub const STEADY_SPREAD: f64 = 0.025;

    pub fn is_in_sync(&self) -> bool {
        self.sound_behind_picture.abs() <= Self::TOLERANCE
    }

    pub fn is_steady(&self) -> bool {
        self.spread <= Self::STEADY_SPREAD
    }

    /// The microphone's audio delay that puts its sound under this picture, in milliseconds
    /// (rounded to 5 ms steps, within the delay's range).
    pub fn corrected_audio_delay(&self, current_ms: f64) -> f64 {
        let raw = current_ms - self.sound_behind_picture * 1000.0;
        // (+ 0.0: no "−0 ms")
        let stepped = (raw / 5.0).round() * 5.0 + 0.0;
        stepped.clamp(*AUDIO_DELAY_RANGE.start(), *AUDIO_DELAY_RANGE.end())
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SyncCheckFailure {
    /// The camera didn't see the flashes.
    NoPicture,
    /// The microphone didn't hear the clicks.
    NoSound,
    Neither,
    /// Seen and heard, but too rarely on the same flash.
    TooFew,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum SyncCheckOutcome {
    Measured(SyncMeasurement),
    Failed(SyncCheckFailure),
}

/// One picture of a camera, as far as the check needs it.
#[derive(Clone, Debug, PartialEq)]
pub struct LumaSample {
    /// Capture time of the frame (host seconds).
    pub time: f64,
    /// Mean brightness of each part of the picture (a 4 × 4 grid), 0…255.
    pub tiles: Vec<f64>,
}

impl LumaSample {
    pub fn whole(time: f64, luma: f64) -> LumaSample {
        LumaSample { time, tiles: vec![luma] }
    }

    pub fn luma(&self) -> f64 {
        if self.tiles.is_empty() {
            0.0
        } else {
            self.tiles.iter().sum::<f64>() / self.tiles.len() as f64
        }
    }
}

/// Needed flashes (of six) seen and heard for a result.
pub const MINIMUM_COUNT: usize = 3;

/// Where a click is looked for, around when it was played (seconds): a microphone may be set up to
/// 400 ms earlier or 500 ms later, and speakers add some 50 ms.
pub const CLICK_SEARCH: (f64, f64) = (-0.48, 0.62);
/// The room's noise before it.
pub const CLICK_NOISE: (f64, f64) = (-0.75, -0.5);
/// The stretch of sound read around each click.
pub const CLICK_READ: (f64, f64) = (-0.8, 0.7);

pub fn median(values: &[f64]) -> f64 {
    if values.is_empty() {
        return 0.0;
    }
    let mut sorted = values.to_vec();
    sorted.sort_by(|a, b| a.total_cmp(b));
    let middle = sorted.len() / 2;
    if sorted.len() % 2 == 0 {
        (sorted[middle - 1] + sorted[middle]) / 2.0
    } else {
        sorted[middle]
    }
}

/// Brightness before and after a flash: its level before, its noise, the highest value after.
struct Step {
    base: f64,
    noise: f64,
    peak: f64,
    before: Vec<(f64, f64)>,
    after: Vec<(f64, f64)>,
    frame: f64,
}

fn step(samples: &[LumaSample], tile: Option<usize>, event: f64) -> Option<Step> {
    let value = |s: &LumaSample| match tile {
        Some(t) if t < s.tiles.len() => s.tiles[t],
        _ => s.luma(),
    };
    let mut nearby: Vec<&LumaSample> = samples.iter().filter(|s| s.time > event - 0.6 && s.time < event + 0.6).collect();
    nearby.sort_by(|a, b| a.time.total_cmp(&b.time));
    let before: Vec<(f64, f64)> = nearby.iter().filter(|s| s.time < event - 0.2).map(|s| (s.time, value(s))).collect();
    if before.len() < 3 {
        return None;
    }
    let base = median(&before.iter().map(|b| b.1).collect::<Vec<_>>());
    let noise = median(&before.iter().map(|b| (b.1 - base).abs()).collect::<Vec<_>>());
    let after: Vec<(f64, f64)> = nearby.iter().filter(|s| s.time >= event - 0.2 && s.time <= event + 0.5).map(|s| (s.time, value(s))).collect();
    let peak = after.iter().map(|a| a.1).fold(f64::NEG_INFINITY, f64::max);
    if after.is_empty() {
        return None;
    }
    let gaps: Vec<f64> = nearby.windows(2).map(|w| w[1].time - w[0].time).filter(|g| *g > 0.001 && *g < 0.2).collect();
    let frame = if gaps.is_empty() { 1.0 / 30.0 } else { median(&gaps) };
    Some(Step { base, noise, peak, before, after, frame })
}

/// The part of the picture that answers the flashes most clearly – usually the face in front of
/// the screen, not a bright window behind it. None if no part sees enough of them.
pub fn responding_tile(samples: &[LumaSample], flashes: &[f64]) -> Option<usize> {
    let count = samples.first()?.tiles.len();
    let mut best: Option<(usize, f64)> = None;
    for tile in 0..count {
        let scores: Vec<f64> = flashes.iter().filter_map(|f| step(samples, Some(tile), *f).map(|s| (s.peak - s.base) / s.noise.max(0.5))).collect();
        if scores.len() < MINIMUM_COUNT {
            continue;
        }
        let score = median(&scores);
        if score > best.map_or(0.0, |b| b.1) {
            best = Some((tile, score));
        }
    }
    best.map(|b| b.0)
}

/// When the camera saw the flash around `event`: the moment its brightness (of `tile`, else of
/// the whole picture) was halfway up, moved by half a frame, because a frame shows what happened
/// during its exposure.
pub fn picture_onset(samples: &[LumaSample], tile: Option<usize>, event: f64) -> Option<f64> {
    let s = step(samples, tile, event)?;
    if s.peak - s.base < (s.noise * 8.0).max(3.0) {
        return None;
    }
    let half = s.base + (s.peak - s.base) / 2.0;
    let index = s.after.iter().position(|a| a.1 >= half)?;
    let current = s.after[index];
    let previous = if index > 0 { Some(s.after[index - 1]) } else { s.before.last().copied() };
    match previous {
        Some(previous) if current.1 > previous.1 => {
            let fraction = ((half - previous.1) / (current.1 - previous.1)).clamp(0.0, 1.0);
            Some(previous.0 + fraction * (current.0 - previous.0) + s.frame / 2.0)
        }
        _ => Some(current.0),
    }
}

/// When the microphone heard the click around `event`. Works on the sample-to-sample change (it
/// ignores hum and voices, keeps the click): the loudest 2 ms stretch is the click, its start the
/// first sample within 30 ms before it that rises to nearly the click's level – a single crackle
/// earlier on doesn't count. `samples` is mono, its first sample at host time `start`.
/// With `tone`, the signal is first narrowed to that pitch (band-pass): a quiet click far from
/// the speakers still stands out from the room noise.
pub fn sound_onset(samples: &[f32], start: f64, sample_rate: f64, event: f64, tone: Option<f64>) -> Option<f64> {
    if samples.len() <= 2 {
        return None;
    }
    let index = |time: f64| (((time - start) * sample_rate).round() as i64).clamp(1, samples.len() as i64) as usize;
    let window = ((sample_rate * 0.002) as usize).max(1);
    let noise_range = index(event + CLICK_NOISE.0)..index(event + CLICK_NOISE.1);
    let search = index(event + CLICK_SEARCH.0)..index(event + CLICK_SEARCH.1);
    if noise_range.len() <= 100 || search.len() <= window * 4 {
        return None;
    }
    let mut change = vec![0f32; samples.len()];
    match tone {
        Some(tone) => {
            // RBJ band-pass, constant peak gain, Q 3 (about ±330 Hz around 2 kHz).
            let omega = 2.0 * std::f64::consts::PI * tone / sample_rate;
            let alpha = omega.sin() / (2.0 * 3.0);
            let a0 = 1.0 + alpha;
            let (b0, b2) = ((alpha / a0) as f32, (-alpha / a0) as f32);
            let (a1, a2) = ((-2.0 * omega.cos() / a0) as f32, ((1.0 - alpha) / a0) as f32);
            let (mut x1, mut x2, mut y1, mut y2) = (0f32, 0f32, 0f32, 0f32);
            for (i, &x) in samples.iter().enumerate() {
                let y = b0 * x + b2 * x2 - a1 * y1 - a2 * y2;
                x2 = x1;
                x1 = x;
                y2 = y1;
                y1 = y;
                change[i] = y.abs();
            }
        }
        None => {
            for i in 1..samples.len() {
                change[i] = (samples[i] - samples[i - 1]).abs();
            }
        }
    }

    let noise = (noise_range.clone().map(|i| change[i] * change[i]).sum::<f32>() / noise_range.len() as f32).sqrt();

    // Loudest 2 ms (running sum of the squared change).
    let mut energy: f32 = (search.start..search.start + window).map(|i| change[i] * change[i]).sum();
    let mut loudest = energy;
    let mut loudest_index = search.start;
    for i in search.start + 1..search.end - window {
        energy += change[i + window - 1] * change[i + window - 1] - change[i - 1] * change[i - 1];
        if energy > loudest {
            loudest = energy;
            loudest_index = i;
        }
    }
    let level = (loudest.max(0.0) / window as f32).sqrt();
    if level <= 0.000_2 || level <= noise * 8.0 {
        return None;
    }
    // The start: well above the noise, and the click's energy really follows (1 ms).
    let threshold = (level * 0.45).max(noise * 5.0);
    let sustain = (window / 2).max(1);
    let from = search.start.max(loudest_index.saturating_sub((sample_rate * 0.03) as usize));
    for i in from..=loudest_index {
        if change[i] < threshold {
            continue;
        }
        let end = (i + sustain).min(change.len());
        let following: f32 = change[i..end].iter().map(|c| c * c).sum();
        if (following / sustain as f32).sqrt() >= level * 0.35 {
            return Some(start + i as f64 / sample_rate);
        }
    }
    Some(start + loudest_index as f64 / sample_rate)
}

/// Mono mix of interleaved stereo samples.
pub fn mono(interleaved: &[f32]) -> Vec<f32> {
    interleaved.chunks_exact(2).map(|c| (c[0] + c[1]) / 2.0).collect()
}

/// Combines the flashes: per flash how much later the sound is stamped than the picture.
/// `picture_delays[i]` / `sound_delays[i]`: seconds from flash `i` (or its click) to when the
/// camera saw it / the microphone heard it, None if missed.
pub fn evaluate(picture_delays: &[Option<f64>], sound_delays: &[Option<f64>]) -> SyncCheckOutcome {
    let seen: Vec<f64> = picture_delays.iter().flatten().copied().collect();
    let heard: Vec<f64> = sound_delays.iter().flatten().copied().collect();
    match (seen.len() >= MINIMUM_COUNT, heard.len() >= MINIMUM_COUNT) {
        (false, false) => return SyncCheckOutcome::Failed(SyncCheckFailure::Neither),
        (false, true) => return SyncCheckOutcome::Failed(SyncCheckFailure::NoPicture),
        (true, false) => return SyncCheckOutcome::Failed(SyncCheckFailure::NoSound),
        (true, true) => {}
    }
    let differences: Vec<f64> = picture_delays.iter().zip(sound_delays).filter_map(|(p, s)| Some((*s)? - (*p)?)).collect();
    if differences.len() < MINIMUM_COUNT {
        return SyncCheckOutcome::Failed(SyncCheckFailure::TooFew);
    }
    let offset = median(&differences);
    SyncCheckOutcome::Measured(SyncMeasurement {
        sound_behind_picture: offset,
        spread: differences.iter().map(|d| (d - offset).abs()).fold(0.0, f64::max),
        count: differences.len(),
        picture_delay: median(&seen),
        sound_delay: median(&heard),
        is_referenced: true,
    })
}

/// Mean brightness of each part of a picture (4 × 4), from RGBA pixels without row padding.
pub fn tiles(rgba: &[u8], width: usize, height: usize) -> Option<Vec<f64>> {
    const GRID: usize = 4;
    if width < GRID || height < GRID || rgba.len() < width * height * 4 {
        return None;
    }
    let mut tiles = vec![0f64; GRID * GRID];
    for tile_row in 0..GRID {
        let (y0, y1) = (tile_row * height / GRID, (tile_row + 1) * height / GRID);
        for tile_column in 0..GRID {
            let (x0, x1) = (tile_column * width / GRID, (tile_column + 1) * width / GRID);
            let mut sum = 0.0;
            for y in y0..y1 {
                for x in x0..x1 {
                    let p = &rgba[(y * width + x) * 4..];
                    sum += 0.299 * p[0] as f64 + 0.587 * p[1] as f64 + 0.114 * p[2] as f64;
                }
            }
            tiles[tile_row * GRID + tile_column] = sum / ((y1 - y0) * (x1 - x0)) as f64;
        }
    }
    Some(tiles)
}

#[cfg(test)]
mod tests {
    use super::*;

    // ---------- picture ----------

    /// 30 fps, each frame exposed for its whole interval: a flash at `flash` lights the frame it
    /// falls into partly, later frames fully.
    fn frames(flash: f64, rise: f64, base: f64, noise: f64) -> Vec<LumaSample> {
        let interval = 1.0 / 30.0;
        (0..36)
            .map(|index| {
                let time = flash - 0.6 + index as f64 * interval + 0.004;
                let lit = ((time + interval - flash) / interval).clamp(0.0, 1.0);
                let wobble = noise * (index as f64 * 2.1).sin();
                LumaSample::whole(time, base + rise * lit + wobble)
            })
            .collect()
    }

    #[test]
    fn a_flash_is_found_within_a_few_milliseconds() {
        for flash in [10.0, 10.011, 10.02, 10.031] {
            let onset = picture_onset(&frames(flash, 40.0, 100.0, 0.4), None, flash).unwrap();
            assert!((onset - flash).abs() < 0.004, "flash at {flash}: found at {onset}");
        }
    }

    #[test]
    fn a_camera_that_sees_nothing_finds_nothing() {
        assert_eq!(picture_onset(&frames(10.0, 1.5, 100.0, 0.4), None, 10.0), None);
        assert_eq!(picture_onset(&[], None, 10.0), None);
    }

    #[test]
    fn the_part_of_the_picture_that_answers_is_used() {
        // Tile 0: a bright window that wobbles; tile 1: the face that lights up.
        let flashes = [10.0, 11.2, 12.4];
        let mut samples = Vec::new();
        for flash in flashes {
            let window = frames(flash, 0.0, 230.0, 3.0);
            let face = frames(flash, 25.0, 60.0, 0.3);
            samples.extend(window.iter().zip(&face).map(|(w, f)| LumaSample { time: w.time, tiles: vec![w.luma(), f.luma()] }));
        }
        assert_eq!(responding_tile(&samples, &flashes), Some(1));
        let onset = picture_onset(&samples, Some(1), 11.2).unwrap();
        assert!((onset - 11.2).abs() < 0.004);
    }

    #[test]
    fn a_picture_is_measured_in_sixteen_parts() {
        // 8 × 8 pixels, the right half white, the bottom right quarter's last tile grey
        let (w, h) = (8, 8);
        let mut rgba = vec![0u8; w * h * 4];
        for y in 0..h {
            for x in 0..w {
                let v = if x >= 6 && y >= 6 { 100 } else if x >= 4 { 255 } else { 0 };
                rgba[(y * w + x) * 4..(y * w + x) * 4 + 4].copy_from_slice(&[v, v, v, 255]);
            }
        }
        let t = tiles(&rgba, w, h).unwrap();
        assert_eq!(t.len(), 16);
        assert!((t[0] - 0.0).abs() < 0.01 && (t[2] - 255.0).abs() < 0.01);
        assert!((t[15] - 100.0).abs() < 0.01);
        assert_eq!(tiles(&rgba, 2, 2), None);
    }

    // ---------- sound ----------

    /// A random number generator good enough for room noise (the same on every run).
    struct Noise(u32);
    impl Noise {
        fn next(&mut self) -> f32 {
            self.0 = self.0.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
            (self.0 >> 8) as f32 / (1u32 << 24) as f32 * 2.0 - 1.0
        }
    }

    /// Room noise and a 15 ms click of `tone` Hz starting at `click` (host seconds).
    fn recording(click: f64, start: f64, level: f32, noise: f32, tone: f64) -> Vec<f32> {
        let rate = 48_000.0;
        let mut random = Noise(7);
        (0..(rate * 1.5) as usize)
            .map(|index| {
                let time = start + index as f64 / rate;
                let mut sample = random.next() * noise;
                // Hum the click detection has to ignore.
                sample += 0.05 * (2.0 * std::f64::consts::PI * 50.0 * time).sin() as f32;
                if time >= click && time < click + 0.015 {
                    sample += level * (2.0 * std::f64::consts::PI * tone * (time - click)).sin() as f32;
                }
                sample
            })
            .collect()
    }

    #[test]
    fn a_click_is_found_to_the_millisecond() {
        let event = 20.0;
        for delay in [0.0, 0.046, 0.180, -0.35, 0.55] {
            let samples = recording(event + delay, event - 0.8, 0.3, 0.01, 2000.0);
            let onset = sound_onset(&samples, event - 0.8, 48_000.0, event, Some(2000.0)).unwrap();
            assert!((onset - event - delay).abs() < 0.001, "click {delay} s late: found {} s late", onset - event);
        }
    }

    #[test]
    fn a_quiet_click_stands_out_at_its_pitch() {
        let event = 20.0;
        // Click barely above the noise: lost in the whole band, found at its pitch.
        let samples = recording(event + 0.06, event - 0.8, 0.04, 0.02, 2000.0);
        assert_eq!(sound_onset(&samples, event - 0.8, 48_000.0, event, None), None);
        let onset = sound_onset(&samples, event - 0.8, 48_000.0, event, Some(2000.0)).unwrap();
        assert!((onset - event - 0.06).abs() < 0.002);
    }

    #[test]
    fn silence_has_no_click() {
        let samples = recording(99.0, 19.2, 0.3, 0.01, 2000.0);
        assert_eq!(sound_onset(&samples, 19.2, 48_000.0, 20.0, Some(2000.0)), None);
    }

    // ---------- result ----------

    #[test]
    fn the_result_is_the_median_of_the_flashes() {
        let outcome = evaluate(
            &[Some(0.030), Some(0.035), None, Some(0.032), Some(0.028), Some(0.031)],
            &[Some(0.150), Some(0.152), Some(0.149), None, Some(0.151), Some(0.600)],
        );
        let SyncCheckOutcome::Measured(m) = outcome else { panic!("{outcome:?}") };
        assert_eq!(m.count, 4);
        assert!((m.sound_behind_picture - 0.1215).abs() < 0.000_1);
        assert!(!m.is_in_sync());
        assert!(!m.is_steady(), "one flash far off");
    }

    #[test]
    fn missing_flashes_or_clicks_say_which_one() {
        let few = [Some(0.03), None, None, None, None, None];
        let all = [Some(0.03); 6];
        assert_eq!(evaluate(&few, &all), SyncCheckOutcome::Failed(SyncCheckFailure::NoPicture));
        assert_eq!(evaluate(&all, &few), SyncCheckOutcome::Failed(SyncCheckFailure::NoSound));
        assert_eq!(evaluate(&few, &few), SyncCheckOutcome::Failed(SyncCheckFailure::Neither));
        assert_eq!(
            evaluate(&[Some(0.03), Some(0.03), Some(0.03), None, None, None], &[None, None, None, Some(0.03), Some(0.03), Some(0.03)]),
            SyncCheckOutcome::Failed(SyncCheckFailure::TooFew)
        );
    }

    #[test]
    fn the_suggested_delay() {
        let mut m = SyncMeasurement { sound_behind_picture: 0.118, spread: 0.004, count: 6, picture_delay: 0.0, sound_delay: 0.0, is_referenced: true };
        assert_eq!(m.corrected_audio_delay(0.0), -120.0, "late Bluetooth sound moves earlier");
        assert_eq!(m.corrected_audio_delay(50.0), -70.0, "on top of what is set");
        m.sound_behind_picture = -0.083;
        assert_eq!(m.corrected_audio_delay(0.0), 85.0, "a slow camera delays the sound");
        m.sound_behind_picture = 0.9;
        assert_eq!(m.corrected_audio_delay(0.0), *AUDIO_DELAY_RANGE.start());
        m.sound_behind_picture = 0.1205;
        assert_eq!(format!("{}", m.corrected_audio_delay(120.0)), "0", "not −0");
        m.sound_behind_picture = 0.012;
        assert!(m.is_in_sync());
    }
}
