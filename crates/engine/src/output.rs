//! Laufzeit einer Ausgabe (Mac: `VideoOutputRuntime.swift`, `AudioMixer.swift`):
//! Video-Thread rendert mit fester Bildrate das Programmbild, Mischpult-Thread mischt in
//! 10-ms-Blöcken. Beides geht an die Sinks (Datei, Stream, …) und in Hub bzw. Timeline der Ausgabe,
//! damit verkettete Ausgaben und die Oberfläche es lesen können.

use crate::animation::Animator;
use crate::audio_timeline::{AudioTimeline, CHANNELS};
use crate::clock;
use crate::compositor::{program_texture, Compositor};
use crate::gpu::Gpu;
use crate::meters::{MeterKey, Meters};
use crate::video_hub::{Frame, VideoHubs, Waited};
use mc_model::mix::{db_to_linear, pan_gains};
use mc_model::{CompositionModel, MixModel};
use parking_lot::Mutex;
use std::collections::HashMap;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::Arc;
use std::time::Duration;
use uuid::Uuid;

pub const BLOCK: usize = 480;

/// Alle Ton-Zeitleisten der Engine: Quellen und Programme der Ausgaben.
#[derive(Clone, Default)]
pub struct Timelines(pub Arc<Mutex<HashMap<Uuid, Arc<AudioTimeline>>>>);

impl Timelines {
    pub fn get(&self, id: Uuid) -> Option<Arc<AudioTimeline>> {
        self.0.lock().get(&id).cloned()
    }
}

/// Was eine Ausgabe gerade tun soll (aus dem Projekt, wird live aktualisiert).
#[derive(Clone, Debug)]
pub struct OutputConfig {
    pub size: (u32, u32),
    pub fps: u32,
    pub composition: CompositionModel,
    pub mix: MixModel,
    pub chain_depth: usize,
    /// Verzögerung von Effekten davor (Klare Stimme …), Sekunden
    pub effect_delay: f64,
    /// Ausgabe mit Video-Eingängen rendert; ohne Eingang nur, wenn `always_render` (Stream)
    pub has_video: bool,
    pub always_render: bool,
    /// The outputs this one shows and keeps step with
    pub follows: Vec<Follow>,
}

/// An output that shows another output (a stream of what the file records, say) draws when that
/// one has a new picture, instead of by a clock of its own. Two clocks of the same rate keep
/// their distance, and where that distance happens to be next to nothing, every tick is a race
/// for whether the new picture is already there: pictures get shown twice and left out.
/// Showing several outputs, it draws when each of them has its new picture.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Follow {
    /// Where the followed pictures arrive (the output itself, or the last effect behind it)
    pub hub: Uuid,
    /// One picture here for every `step` pictures there (the followed output is that much faster)
    pub step: u64,
    /// `times` pictures here for every picture there (this output is that much faster)
    pub times: u32,
}

/// A followed output, as the output following it sees it.
struct Followed {
    follow: Follow,
    /// The number of its picture shown last
    shown: u64,
    /// How many more pictures were drawn from that one
    drawn: u32,
    /// A new picture of it is due for the picture being drawn
    due: bool,
    /// It did not deliver when one was due: not waited for until it delivers again
    quiet: bool,
    /// How long its pictures take to get here, smoothed (seconds from a picture's own time)
    delivery: Option<f64>,
}

impl Follow {
    /// For frame rates where one is a whole multiple of the other; anything else has no steady
    /// step to keep.
    pub fn new(hub: Uuid, own_fps: u32, their_fps: u32) -> Option<Follow> {
        let (own, theirs) = (own_fps.max(1), their_fps.max(1));
        if theirs % own == 0 {
            Some(Follow { hub, step: (theirs / own) as u64, times: 1 })
        } else if own % theirs == 0 {
            Some(Follow { hub, step: 1, times: own / theirs })
        } else {
            None
        }
    }
}

/// How an output kept step with the one it follows.
#[derive(Default)]
pub struct Cadence {
    /// Pictures drawn while following
    pub frames: AtomicU64,
    /// Times the followed picture was shown again where a new one was due
    pub repeated: AtomicU64,
    /// Followed pictures that were never shown although this output was waiting for them
    pub skipped: AtomicU64,
    /// Followed pictures that were never shown because this output was still busy with its last
    /// picture when they came (the computer does not keep up)
    pub late: AtomicU64,
}

impl Cadence {
    /// (drawn, repeated, skipped, late)
    pub fn counts(&self) -> (u64, u64, u64, u64) {
        let get = |n: &AtomicU64| n.load(Ordering::Relaxed);
        (get(&self.frames), get(&self.repeated), get(&self.skipped), get(&self.late))
    }
}

/// Empfänger eines Programms (Datei, Stream, virtuelle Kamera …).
pub trait Sink: Send + Sync {
    /// Programmbild mit Erfassungszeit (Host-Sekunden)
    fn video(&self, _gpu: &Gpu, _texture: &Arc<wgpu::Texture>, _time: f64) {}
    /// 10-ms-Block: Mix (Stereo) und je Eingang die Spur nach Fader/Pan, ab Sampleindex `index`
    fn audio(&self, _index: i64, _mix: &[f32], _stems: &[(Uuid, Vec<f32>)]) {}
}

pub struct OutputRuntime {
    pub id: Uuid,
    pub config: Arc<Mutex<OutputConfig>>,
    pub sinks: Arc<Mutex<Vec<Arc<dyn Sink>>>>,
    pub program: Arc<AudioTimeline>,
    pub cadence: Arc<Cadence>,
    stop: Arc<AtomicBool>,
    threads: Vec<std::thread::JoinHandle<()>>,
}

impl Drop for OutputRuntime {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::SeqCst);
        for t in self.threads.drain(..) {
            let _ = t.join();
        }
    }
}

/// Mischpult-Latenz (Mac: 0,12 s + 0,03 s × Kettentiefe).
pub fn mixer_latency(chain_depth: usize) -> f64 {
    0.12 + 0.03 * chain_depth as f64
}

impl OutputRuntime {
    pub fn start(
        id: Uuid,
        config: OutputConfig,
        gpu: Arc<Gpu>,
        compositor: Arc<Compositor>,
        hubs: VideoHubs,
        timelines: Timelines,
        meters: Meters,
    ) -> OutputRuntime {
        let config = Arc::new(Mutex::new(config));
        let sinks: Arc<Mutex<Vec<Arc<dyn Sink>>>> = Arc::new(Mutex::new(Vec::new()));
        let stop = Arc::new(AtomicBool::new(false));
        let program = Arc::new(AudioTimeline::new(8.0));
        let cadence = Arc::new(Cadence::default());
        let mut threads = Vec::new();
        {
            let (config, sinks, stop, cadence) = (config.clone(), sinks.clone(), stop.clone(), cadence.clone());
            threads.push(
                std::thread::Builder::new()
                    .name("output-video".into())
                    .spawn(move || video_loop(id, config, sinks, stop, gpu, compositor, hubs, cadence))
                    .unwrap(),
            );
        }
        {
            let (config, sinks, stop, program) = (config.clone(), sinks.clone(), stop.clone(), program.clone());
            threads.push(
                std::thread::Builder::new()
                    .name("output-mixer".into())
                    .spawn(move || mixer_loop(id, config, sinks, stop, timelines, program, meters))
                    .unwrap(),
            );
        }
        OutputRuntime { id, config, sinks, program, cadence, stop, threads }
    }

    pub fn update(&self, config: OutputConfig) {
        *self.config.lock() = config;
    }
}

#[allow(clippy::too_many_arguments)]
fn video_loop(
    id: Uuid,
    config: Arc<Mutex<OutputConfig>>,
    sinks: Arc<Mutex<Vec<Arc<dyn Sink>>>>,
    stop: Arc<AtomicBool>,
    gpu: Arc<Gpu>,
    compositor: Arc<Compositor>,
    hubs: VideoHubs,
    cadence: Arc<Cadence>,
) {
    let mut animator = Animator::default();
    let mut ring: Vec<Arc<wgpu::Texture>> = Vec::new();
    let mut ring_size = (0, 0);
    let mut next = 0usize;
    let mut lag: Option<f64> = None;
    let mut last_time = f64::NEG_INFINITY;
    let mut seq = 0u64;
    let mut tick = clock::now();
    let mut followed: Vec<Followed> = Vec::new();
    // Measuring (`MULTICORDER_TIMING=1`): spacing of the pictures, time to draw and to hand on
    let mut pace = crate::timing::enabled().then(Pace::default);
    while !stop.load(Ordering::SeqCst) {
        let cfg = config.lock().clone();
        let period = 1.0 / cfg.fps.max(1) as f64;
        let draws = cfg.has_video || cfg.always_render;
        let follows: &[Follow] = if draws { &cfg.follows } else { &[] };
        if !followed.iter().map(|f| &f.follow).eq(follows) {
            followed = follows
                .iter()
                .map(|f| Followed { follow: *f, shown: hubs.latest(f.hub).map_or(0, |p| p.sequence), drawn: 0, due: true, quiet: false, delivery: None })
                .collect();
        }
        // A new picture is due from each followed output, unless this output is the faster one
        // and still has pictures to draw from the last. Those that are delivering are waited for.
        for f in &mut followed {
            f.due = f.drawn + 1 >= f.follow.times;
        }
        let awaited: Vec<(Uuid, u64, u64)> = followed.iter().filter(|f| f.due && !f.quiet).map(|f| (f.follow.hub, f.shown, f.follow.step)).collect();
        // behind: the pictures waited for had come before this output was ready for them
        let mut behind = false;
        if awaited.is_empty() {
            tick += period;
            let wait = tick - clock::now();
            if wait > 0.0 {
                std::thread::sleep(Duration::from_secs_f64(wait));
            } else if wait < -0.5 {
                tick = clock::now();
            }
        } else {
            // They come about one period after the last. A late one is waited for, as long as its
            // output can still be taken to be delivering (the 2.5 picture intervals of `is_live`);
            // after that this output draws without it, by its own clock if none is left.
            let deadline = tick + 2.5 * period;
            let waited = hubs.wait_for_all(&awaited, deadline);
            behind = waited == Waited::WereThere;
            if waited == Waited::TimedOut {
                tick = deadline;
                // far behind (the computer slept): no catching up picture by picture
                if clock::now() - tick > 0.5 {
                    tick = clock::now();
                }
            } else {
                tick = clock::now();
            }
        }
        let now = clock::now();
        if !draws {
            hubs.clear(id);
            continue;
        }
        // The moment this picture stands for. By the own clock that is now. A picture drawn because
        // the followed output delivered one comes as much later as that output took to draw its
        // own – a little different every time. Its moment is the followed picture's time plus the
        // usual delivery, so that the pictures here are spaced like the pictures there.
        let mut moment = now;
        let mut steady = false;
        if !followed.is_empty() {
            cadence.frames.fetch_add(1, Ordering::Relaxed);
        }
        for f in &mut followed {
            let picture = hubs.latest(f.follow.hub);
            let latest = picture.as_ref().map_or(0, |p| p.sequence);
            if latest != f.shown {
                f.drawn = 0;
                f.quiet = false;
            } else {
                f.drawn = f.drawn.saturating_add(1);
            }
            if f.due && latest == f.shown {
                // nothing new where something was due: not waited for again until it delivers
                cadence.repeated.fetch_add(1, Ordering::Relaxed);
                f.quiet = true;
            } else if latest > f.shown + f.follow.step && f.shown > 0 {
                let left_out = if behind { &cadence.late } else { &cadence.skipped };
                left_out.fetch_add((latest - f.shown - 1) / f.follow.step, Ordering::Relaxed);
            }
            f.shown = latest;
            match picture.filter(|_| !f.quiet) {
                Some(p) => {
                    if f.drawn == 0 {
                        let took = now - p.time;
                        f.delivery = Some(match f.delivery {
                            Some(d) if (took - d).abs() < 0.1 => d + (took - d) * 0.08,
                            _ => took,
                        });
                    }
                    // the first that delivers sets the moment: always the same one, so that the
                    // moments stay evenly spaced
                    if let (false, Some(d)) = (steady, f.delivery) {
                        moment = p.time + d + f.drawn as f64 * period;
                        steady = true;
                    }
                }
                None => f.delivery = None,
            }
        }
        if ring_size != cfg.size {
            ring = (0..3).map(|_| Arc::new(program_texture(&gpu, cfg.size.0, cfg.size.1))).collect();
            ring_size = cfg.size;
        }
        animator.set_target(&cfg.composition, now);
        let layers: Vec<_> = animator
            .layers(now)
            .into_iter()
            .map(|(src, l)| (l, hubs.latest(src)))
            .collect();

        // Zeitstempel (Mac): kleinster Rückstand der laufend liefernden Eingänge, sonst größte
        // geglättete Lieferlatenz; 0–0,3 s, EMA 0,08; streng steigend.
        let sources = cfg.composition.sources();
        let live: Vec<f64> = sources
            .iter()
            .filter(|s| hubs.is_live(**s, now))
            .filter_map(|s| hubs.latest(*s).map(|f| moment - f.time))
            .collect();
        let raw = if let Some(m) = live.iter().copied().reduce(f64::min) {
            m
        } else {
            sources.iter().filter_map(|s| hubs.latency(*s)).fold(0.0, f64::max)
        }
        .clamp(0.0, 0.3);
        let l = match lag {
            Some(l) => l + (raw - l) * 0.08,
            None => raw,
        };
        lag = Some(l);
        let mut time = moment - l;
        if time <= last_time {
            time = last_time + 1e-6;
        }
        last_time = time;

        let target = ring[next].clone();
        next = (next + 1) % ring.len();
        let before_drawing = clock::now();
        compositor.render(&gpu, &target, cfg.composition.background, &layers);
        let drawn = clock::now();
        seq += 1;
        hubs.publish(id, Frame { texture: target.clone(), time, mirrored: false, sequence: seq }, now);
        for s in sinks.lock().iter() {
            s.video(&gpu, &target, time);
        }
        if let Some(pace) = pace.as_mut() {
            pace.note(id, now, period, drawn - before_drawing, clock::now() - drawn);
        }
    }
    hubs.clear(id);
}

/// How evenly an output draws (`MULTICORDER_TIMING=1`), reported every 150 pictures.
#[derive(Default)]
struct Pace {
    last: Option<f64>,
    pictures: u32,
    spacing: f64,
    longest: f64,
    late: u32,
    drawing: f64,
    handing_on: f64,
}

impl Pace {
    fn note(&mut self, id: Uuid, now: f64, period: f64, drawing: f64, handing_on: f64) {
        if let Some(last) = self.last {
            let spacing = now - last;
            self.spacing += spacing;
            self.longest = self.longest.max(spacing);
            self.late += (spacing > 1.5 * period) as u32;
            self.pictures += 1;
        }
        self.last = Some(now);
        self.drawing += drawing;
        self.handing_on += handing_on;
        if self.pictures == 150 {
            let each = |sum: f64| sum / 150.0 * 1e3;
            eprintln!(
                "timing output {}: pictures {:.1} ms apart (longest {:.1}, {} of 150 late), drawing {:.1} ms, sinks {:.1} ms",
                &id.to_string()[..4],
                each(self.spacing),
                self.longest * 1e3,
                self.late,
                each(self.drawing),
                each(self.handing_on)
            );
            *self = Pace { last: self.last, ..Pace::default() };
        }
    }
}

fn mixer_loop(
    id: Uuid,
    config: Arc<Mutex<OutputConfig>>,
    sinks: Arc<Mutex<Vec<Arc<dyn Sink>>>>,
    stop: Arc<AtomicBool>,
    timelines: Timelines,
    program: Arc<AudioTimeline>,
    meters: Meters,
) {
    let mut next: Option<i64> = None;
    let mut input = vec![0f32; BLOCK * CHANNELS];
    let mut mix = vec![0f32; BLOCK * CHANNELS];
    // Gains des letzten Blocks je Kanal (für Rampen)
    let mut last_gains: HashMap<Uuid, (f32, f32)> = HashMap::new();
    let mut last_master = 1f32;
    while !stop.load(Ordering::SeqCst) {
        let cfg = config.lock().clone();
        let latency = mixer_latency(cfg.chain_depth) + cfg.effect_delay;
        let target = clock::sample_index(clock::now() - latency);
        let mut index = next.unwrap_or(target - BLOCK as i64);
        if target - index > 48_000 {
            index = target - BLOCK as i64;
        }
        let wants_stems = true;
        while index + BLOCK as i64 <= target {
            mix.iter_mut().for_each(|s| *s = 0.0);
            let mut stems: Vec<(Uuid, Vec<f32>)> = Vec::new();
            let any_solo = cfg.mix.any_solo();
            for ch in &cfg.mix.channels {
                let audible = !ch.is_muted && (!any_solo || ch.is_soloed);
                let g = if audible { db_to_linear(ch.gain_db) } else { 0.0 };
                let (gl, gr) = pan_gains(g, ch.pan);
                let (gl, gr) = (gl as f32, gr as f32);
                let (pl, pr) = last_gains.get(&ch.source_id).copied().unwrap_or((gl, gr));
                last_gains.insert(ch.source_id, (gl, gr));
                match timelines.get(ch.source_id) {
                    Some(t) => t.read(&mut input, index),
                    None => input.iter_mut().for_each(|s| *s = 0.0),
                }
                for i in 0..BLOCK {
                    let f = (i as f32 + 1.0) / BLOCK as f32;
                    input[i * 2] *= pl + (gl - pl) * f;
                    input[i * 2 + 1] *= pr + (gr - pr) * f;
                    mix[i * 2] += input[i * 2];
                    mix[i * 2 + 1] += input[i * 2 + 1];
                }
                meters.measure(MeterKey::Channel { output: id, source: ch.source_id }, &input);
                if wants_stems {
                    stems.push((ch.source_id, input.clone()));
                }
            }
            let master = db_to_linear(cfg.mix.master_gain_db) as f32;
            for i in 0..BLOCK {
                let f = (i as f32 + 1.0) / BLOCK as f32;
                let g = last_master + (master - last_master) * f;
                mix[i * 2] = (mix[i * 2] * g).clamp(-1.0, 1.0);
                mix[i * 2 + 1] = (mix[i * 2 + 1] * g).clamp(-1.0, 1.0);
            }
            last_master = master;
            meters.measure(MeterKey::Master(id), &mix);
            program.write_exact(&mix, index);
            for s in sinks.lock().iter() {
                s.audio(index, &mix, &stems);
            }
            index += BLOCK as i64;
        }
        next = Some(index);
        std::thread::sleep(Duration::from_millis(5));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_output_follows_at_whole_ratios_only() {
        let hub = Uuid::new_v4();
        assert_eq!(Follow::new(hub, 30, 30), Some(Follow { hub, step: 1, times: 1 }));
        // the followed output is twice as fast: every second picture of it
        assert_eq!(Follow::new(hub, 30, 60), Some(Follow { hub, step: 2, times: 1 }));
        // this output is twice as fast: two pictures from each
        assert_eq!(Follow::new(hub, 60, 30), Some(Follow { hub, step: 1, times: 2 }));
        assert_eq!(Follow::new(hub, 30, 25), None);
        assert_eq!(Follow::new(hub, 24, 60), None);
    }
}
