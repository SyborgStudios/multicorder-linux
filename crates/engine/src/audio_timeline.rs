//! Ringpuffer für Stereo-f32 nach absolutem Sampleindex (Mac: `Engine/Core/AudioTimeline.swift`).
//!
//! Jede Audioquelle schreibt ihre Samples an den Index ihres Zeitstempels; so liegen unabhängige
//! Geräte auf einer Zeitachse. Drift wird durch Einfügen/Weglassen einzelner Samples ausgeglichen
//! (unhörbar), größere Sprünge führen zu einem harten Neuanfang.

use parking_lot::Mutex;

pub const CHANNELS: usize = 2;
pub const SAMPLE_RATE: f64 = 48_000.0;
/// Größere Abweichung (50 ms) gilt als Unterbrechung.
pub const HARD_RESYNC_THRESHOLD: i64 = 2_400;
/// Abweichung, ab der Drift ausgeglichen wird (2 ms).
pub const SLEW_THRESHOLD: i64 = 96;

struct Inner {
    storage: Vec<f32>,
    write_head: Option<i64>,
    scratch: Vec<f32>,
    resyncs: usize,
}

pub struct AudioTimeline {
    capacity: usize,
    mask: i64,
    inner: Mutex<Inner>,
}

impl AudioTimeline {
    pub fn new(seconds: f64) -> Self {
        let mut size = 1usize;
        while (size as f64) < seconds * SAMPLE_RATE {
            size <<= 1;
        }
        Self {
            capacity: size,
            mask: size as i64 - 1,
            inner: Mutex::new(Inner { storage: vec![0.0; size * CHANNELS], write_head: None, scratch: Vec::new(), resyncs: 0 }),
        }
    }

    pub fn capacity(&self) -> usize {
        self.capacity
    }

    /// Index nach dem zuletzt geschriebenen Sample.
    pub fn write_head(&self) -> Option<i64> {
        self.inner.lock().write_head
    }

    pub fn resync_count(&self) -> usize {
        self.inner.lock().resyncs
    }

    pub fn reset(&self) {
        let mut g = self.inner.lock();
        g.write_head = None;
        g.storage.iter_mut().for_each(|s| *s = 0.0);
    }

    /// Erfasste Samples, deren erstes Frame laut Zeitstempel bei `ideal` liegen sollte.
    pub fn write(&self, samples: &[f32], ideal: i64) {
        let frames = samples.len() / CHANNELS;
        if frames == 0 {
            return;
        }
        let mut g = self.inner.lock();
        let g = &mut *g;
        match g.write_head {
            Some(head) if (ideal - head).abs() <= HARD_RESYNC_THRESHOLD => {
                let deviation = ideal - head;
                if deviation.abs() > SLEW_THRESHOLD {
                    // Strecken (> 0) oder stauchen (< 0) um höchstens ~0,2 %.
                    let max_adjust = (frames as i64 / 512).max(1);
                    let adjust = deviation.clamp(-max_adjust, max_adjust);
                    let out_frames = (frames as i64 + adjust) as usize;
                    g.scratch.resize(out_frames * CHANNELS, 0.0);
                    resample(samples, &mut g.scratch);
                    let scratch = std::mem::take(&mut g.scratch);
                    self.copy_in(&mut g.storage, &scratch, head);
                    g.scratch = scratch;
                    g.write_head = Some(head + out_frames as i64);
                } else {
                    self.copy_in(&mut g.storage, samples, head);
                    g.write_head = Some(head + frames as i64);
                }
            }
            previous => {
                if let Some(head) = previous {
                    g.resyncs += 1;
                    if ideal > head {
                        self.zero(&mut g.storage, head, ideal - head);
                    }
                }
                self.copy_in(&mut g.storage, samples, ideal);
                g.write_head = Some(ideal + frames as i64);
            }
        }
    }

    /// Genau bei `index` schreiben (Mischpulte); Lücken werden mit Stille gefüllt.
    pub fn write_exact(&self, samples: &[f32], index: i64) {
        let frames = samples.len() / CHANNELS;
        if frames == 0 {
            return;
        }
        let mut g = self.inner.lock();
        let g = &mut *g;
        if let Some(head) = g.write_head {
            if index > head {
                self.zero(&mut g.storage, head, index - head);
            }
        }
        self.copy_in(&mut g.storage, samples, index);
        g.write_head = Some(index + frames as i64);
    }

    /// `out.len() / 2` Frames ab `index` lesen; Fehlendes oder Überschriebenes ist Stille.
    pub fn read(&self, out: &mut [f32], index: i64) {
        let frames = (out.len() / CHANNELS) as i64;
        let g = self.inner.lock();
        out.iter_mut().for_each(|s| *s = 0.0);
        let Some(head) = g.write_head else { return };
        let end = index + frames;
        let valid_start = index.max(head - self.capacity as i64);
        let valid_end = end.min(head);
        if valid_start >= valid_end {
            return;
        }
        let lead = (valid_start - index) as usize;
        let mut remaining = (valid_end - valid_start) as usize;
        let mut pos = valid_start;
        let mut dst = lead * CHANNELS;
        while remaining > 0 {
            let slot = (pos & self.mask) as usize;
            let run = remaining.min(self.capacity - slot);
            out[dst..dst + run * CHANNELS].copy_from_slice(&g.storage[slot * CHANNELS..(slot + run) * CHANNELS]);
            remaining -= run;
            dst += run * CHANNELS;
            pos += run as i64;
        }
    }

    fn copy_in(&self, storage: &mut [f32], source: &[f32], index: i64) {
        let frames = source.len() / CHANNELS;
        let mut remaining = frames.min(self.capacity);
        let mut src = (frames - remaining) * CHANNELS;
        let mut pos = index + (frames - remaining) as i64;
        while remaining > 0 {
            let slot = (pos & self.mask) as usize;
            let run = remaining.min(self.capacity - slot);
            storage[slot * CHANNELS..(slot + run) * CHANNELS].copy_from_slice(&source[src..src + run * CHANNELS]);
            remaining -= run;
            src += run * CHANNELS;
            pos += run as i64;
        }
    }

    fn zero(&self, storage: &mut [f32], index: i64, count: i64) {
        let mut remaining = count.min(self.capacity as i64) as usize;
        let mut pos = index;
        while remaining > 0 {
            let slot = (pos & self.mask) as usize;
            let run = remaining.min(self.capacity - slot);
            storage[slot * CHANNELS..(slot + run) * CHANNELS].iter_mut().for_each(|s| *s = 0.0);
            remaining -= run;
            pos += run as i64;
        }
    }
}

/// Linear interpolierendes Resampling für kleine Längenänderungen (Stereo, verschachtelt).
pub fn resample(source: &[f32], destination: &mut [f32]) {
    let sf = source.len() / CHANNELS;
    let df = destination.len() / CHANNELS;
    if sf == 0 || df == 0 {
        return;
    }
    if sf == 1 || df == 1 {
        for i in 0..df {
            destination[i * 2] = source[0];
            destination[i * 2 + 1] = source[1];
        }
        return;
    }
    let ratio = (sf - 1) as f64 / (df - 1) as f64;
    for i in 0..df {
        let p = i as f64 * ratio;
        let i0 = (p as usize).min(sf - 1);
        let i1 = (i0 + 1).min(sf - 1);
        let f = (p - i0 as f64) as f32;
        destination[i * 2] = source[i0 * 2] + (source[i1 * 2] - source[i0 * 2]) * f;
        destination[i * 2 + 1] = source[i0 * 2 + 1] + (source[i1 * 2 + 1] - source[i0 * 2 + 1]) * f;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ramp(frames: usize, start: f32) -> Vec<f32> {
        (0..frames).flat_map(|i| [start + i as f32, -(start + i as f32)]).collect()
    }

    fn read(t: &AudioTimeline, index: i64, frames: usize) -> Vec<f32> {
        let mut out = vec![99.0; frames * 2];
        t.read(&mut out, index);
        out
    }

    #[test]
    fn exact_write_reads_back() {
        let t = AudioTimeline::new(1.0);
        let s = ramp(480, 0.0);
        t.write_exact(&s, 1000);
        assert_eq!(read(&t, 1000, 480), s);
        assert_eq!(t.write_head(), Some(1480));
    }

    #[test]
    fn unwritten_regions_read_as_silence() {
        let t = AudioTimeline::new(1.0);
        assert_eq!(read(&t, 0, 10), vec![0.0; 20]);
        t.write_exact(&ramp(10, 1.0), 100);
        let around = read(&t, 95, 20);
        assert_eq!(&around[0..10], &[0.0; 10]);
        assert_eq!(around[10], 1.0);
        assert_eq!(&around[30..40], &[0.0; 10]);
    }

    #[test]
    fn wrap_around_keeps_data() {
        let t = AudioTimeline::new(0.1);
        let s = ramp(300, 0.0);
        let start = t.capacity() as i64 - 100;
        t.write_exact(&s, start);
        assert_eq!(read(&t, start, 300), s);
    }

    #[test]
    fn overwritten_data_reads_as_silence() {
        let t = AudioTimeline::new(0.1);
        let cap = t.capacity();
        t.write_exact(&ramp(cap, 0.0), 0);
        t.write_exact(&ramp(100, 0.0), cap as i64);
        assert_eq!(read(&t, 0, 100), vec![0.0; 200]);
    }

    #[test]
    fn small_jitter_stays_continuous() {
        let t = AudioTimeline::new(1.0);
        t.write(&ramp(480, 0.0), 0);
        t.write(&ramp(480, 480.0), 500);
        assert_eq!(t.write_head(), Some(960));
        assert_eq!(read(&t, 0, 960), ramp(960, 0.0));
    }

    #[test]
    fn drift_is_corrected_gradually() {
        let t = AudioTimeline::new(2.0);
        let mut ideal = 0i64;
        for buffer in 0..200 {
            t.write(&ramp(512, 0.0), ideal + buffer);
            ideal += 512;
        }
        let drift = ideal + 200 - t.write_head().unwrap();
        assert!(drift.abs() <= SLEW_THRESHOLD + 2);
        assert_eq!(t.resync_count(), 0);
    }

    #[test]
    fn large_jump_resyncs_and_zeroes_gap() {
        let t = AudioTimeline::new(1.0);
        t.write(&ramp(480, 1.0), 0);
        t.write(&ramp(480, 1.0), 10_000);
        assert_eq!(t.resync_count(), 1);
        assert_eq!(t.write_head(), Some(10_480));
        assert_eq!(read(&t, 5000, 10), vec![0.0; 20]);
        assert_eq!(read(&t, 10_000, 1), vec![1.0, -1.0]);
    }

    #[test]
    fn resample_keeps_endpoints() {
        let s = ramp(100, 0.0);
        let mut d = vec![0.0; 101 * 2];
        resample(&s, &mut d);
        assert_eq!(d[0], 0.0);
        assert!((d[200] - 99.0).abs() < 0.001);
    }
}
