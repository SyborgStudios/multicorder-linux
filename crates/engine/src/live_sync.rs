//! "Check Sync …" (Mac: `Sync/SyncCheck.swift`): measures how far a camera's picture and a
//! microphone's sound are apart. Optional – recording never asks for it.
//!
//! The screens go dark and flash white a few times while the speakers click. The camera
//! sees the light on the face in front of the screen, the microphone hears the click; what each
//! of them stamps the moment with is compared.
//!
//! The Mac counts the flash from when its built-in camera saw it and the click from when its
//! built-in microphone heard it – a pair Apple keeps in sync. There is no such pair here, so the
//! flash counts from when the desktop put it on screen and the click from when it was due at the
//! output. Screens and speakers add delays of their own that nobody reports (a monitor 10–40 ms,
//! speakers with sound processing as much): the result can be off by that.

use crate::audio_timeline::{AudioTimeline, CHANNELS, SAMPLE_RATE};
use crate::clock;
use crate::compositor::{program_texture, readback, Compositor, DrawLayer};
use crate::gpu::Gpu;
use crate::sync_analysis::{self as analysis, LumaSample, SyncCheckOutcome};
use crate::video_hub::VideoHubs;
use anyhow::{anyhow, Result};
use gstreamer as gst;
use gstreamer::prelude::*;
use gstreamer_app as gst_app;
use mc_model::composition::{ContentMode, Rect};
use mc_model::settings::{DeviceRef, Rgb};
use parking_lot::Mutex;
use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::time::Duration;
use uuid::Uuid;

pub const FLASH_COUNT: usize = 6;
/// Seconds from one flash to the next.
pub const INTERVAL: f64 = 1.2;
pub const FLASH_LENGTH: f64 = 0.12;
/// Pitch of the click (the microphones listen for it).
pub const CLICK_FREQUENCY: f64 = 2000.0;
/// Seconds before the first flash: the camera gets used to the dark screen, the speakers wake up.
const LEAD: f64 = 2.2;

/// What makes the moments to measure.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Signals {
    /// The real check: a dark window flashing white and a click from the speakers.
    ScreenAndSpeaker,
    /// Self test: only the click (picture part left out).
    SpeakerOnly,
    /// Self test: the test pattern's flash and the test tone's beep on every whole second.
    TestSignals,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Phase {
    /// Flashes done so far.
    Running(usize),
    Finished(SyncCheckOutcome),
}

/// What a check found, flash by flash (for the self tests and for looking closer).
#[derive(Clone, Debug, Default)]
pub struct Details {
    /// Per flash: seconds from when it was on screen to when the camera saw it.
    pub picture_delays: Vec<Option<f64>>,
    /// Per click: seconds from when it was due to when the microphone heard it.
    pub sound_delays: Vec<Option<f64>>,
    /// The same clicks heard by further listeners.
    pub extra_sound_delays: Vec<Vec<Option<f64>>>,
    /// Per flash: seconds from when it was due to when the desktop said it was on screen.
    pub screen_delays: Vec<Option<f64>>,
    /// The camera's brightness during the check and the flash times.
    pub luma: Vec<LumaSample>,
    pub flash_times: Vec<f64>,
    /// Why there were no clicks, if the output could not be opened.
    pub problem: Option<String>,
}

struct Shared {
    phase: Mutex<Phase>,
    /// When each flash is due (host seconds); empty until the clicks are scheduled.
    events: Mutex<Vec<f64>>,
    /// When each flash was on screen, as the window reports it.
    shown: Mutex<Vec<Option<f64>>>,
    details: Mutex<Details>,
    stop: AtomicBool,
}

/// A check that is running or has finished. Dropping it stops it.
pub struct SyncCheck {
    shared: Arc<Shared>,
    pub signals: Signals,
    /// The output the clicks are played on.
    pub speaker: Option<DeviceRef>,
    threads: Vec<std::thread::JoinHandle<()>>,
}

impl Drop for SyncCheck {
    fn drop(&mut self) {
        self.shared.stop.store(true, Ordering::SeqCst);
        for t in self.threads.drain(..) {
            let _ = t.join();
        }
    }
}

/// What a check measures on.
pub struct Subjects {
    /// Where the camera's pictures arrive (None: sound only).
    pub picture: Option<Uuid>,
    /// The microphone's sound as it lands on the timeline.
    pub sound: Arc<AudioTimeline>,
    /// Further sound to look for the same clicks in.
    pub also_listening: Vec<Arc<AudioTimeline>>,
}

impl SyncCheck {
    pub fn start(gpu: Arc<Gpu>, hubs: VideoHubs, subjects: Subjects, signals: Signals) -> SyncCheck {
        let shared = Arc::new(Shared {
            phase: Mutex::new(Phase::Running(0)),
            events: Mutex::new(Vec::new()),
            shown: Mutex::new(vec![None; FLASH_COUNT]),
            details: Mutex::new(Details::default()),
            stop: AtomicBool::new(false),
        });
        let speaker = if signals == Signals::TestSignals { None } else { crate::devices::click_speaker() };
        let mut threads = Vec::new();
        let pictures: Arc<Mutex<Vec<LumaSample>>> = Default::default();
        if let Some(hub) = subjects.picture {
            let (shared, pictures) = (shared.clone(), pictures.clone());
            threads.extend(std::thread::Builder::new().name("sync-pictures".into()).spawn(move || collect_brightness(&gpu, &hubs, hub, &shared.stop, &pictures)).ok());
        }
        {
            let (shared, speaker) = (shared.clone(), speaker.clone());
            let has_picture = subjects.picture.is_some();
            threads.extend(
                std::thread::Builder::new()
                    .name("sync-check".into())
                    .spawn(move || run(&shared, signals, speaker.as_ref(), has_picture, &pictures, &subjects.sound, &subjects.also_listening))
                    .ok(),
            );
        }
        SyncCheck { shared, signals, speaker, threads }
    }

    pub fn phase(&self) -> Phase {
        *self.shared.phase.lock()
    }

    pub fn is_running(&self) -> bool {
        matches!(self.phase(), Phase::Running(_))
    }

    /// When each flash is due (host seconds); empty until the clicks are scheduled.
    pub fn events(&self) -> Vec<f64> {
        self.shared.events.lock().clone()
    }

    /// The window says when flash `index` was on screen (host seconds). The first report counts.
    pub fn flash_shown(&self, index: usize, time: f64) {
        if let Some(slot) = self.shared.shown.lock().get_mut(index) {
            slot.get_or_insert(time);
        }
    }

    pub fn details(&self) -> Details {
        self.shared.details.lock().clone()
    }
}

/// A camera's brightness, picture by picture: each new picture is drawn very small and read back.
fn collect_brightness(gpu: &Gpu, hubs: &VideoHubs, hub: Uuid, stop: &AtomicBool, samples: &Mutex<Vec<LumaSample>>) {
    // A compositor of its own: nothing here gets in the way of the outputs' drawing.
    let compositor = Compositor::new(gpu);
    const WIDTH: u32 = 32;
    let mut target: Option<wgpu::Texture> = None;
    let mut last = hubs.latest(hub).map_or(0, |f| f.sequence);
    while !stop.load(Ordering::SeqCst) {
        hubs.wait_for_all(&[(hub, last, 1)], clock::now() + 0.2);
        let Some(frame) = hubs.latest(hub).filter(|f| f.sequence != last) else { continue };
        last = frame.sequence;
        let (w, h) = frame.size();
        if w == 0 || h == 0 {
            continue;
        }
        let height = ((WIDTH as f64 * h as f64 / w as f64).round() as u32).clamp(8, 64);
        if target.as_ref().is_none_or(|t| t.size().height != height) {
            target = Some(program_texture(gpu, WIDTH, height));
        }
        let small = target.as_ref().unwrap();
        let layer = DrawLayer { frame: Rect::UNIT, crop: Rect::UNIT, content_mode: ContentMode::Fill, corner_radius: 0.0, opacity: 1.0 };
        let time = frame.time;
        compositor.render(gpu, small, Rgb::new(0.0, 0.0, 0.0), &[(layer, Some(frame))]);
        if let Some(tiles) = analysis::tiles(&readback(gpu, small), WIDTH as usize, height as usize) {
            samples.lock().push(LumaSample { time, tiles });
        }
    }
}

fn sleep_until(time: f64, stop: &AtomicBool) -> bool {
    loop {
        if stop.load(Ordering::SeqCst) {
            return false;
        }
        let left = time - clock::now();
        if left <= 0.0 {
            return true;
        }
        std::thread::sleep(Duration::from_secs_f64(left.min(0.05)));
    }
}

fn run(shared: &Shared, signals: Signals, speaker: Option<&DeviceRef>, has_picture: bool, pictures: &Mutex<Vec<LumaSample>>, sound: &AudioTimeline, also: &[Arc<AudioTimeline>]) {
    // The moments: clicks scheduled at the output, or the test signals' whole seconds.
    let mut player = None;
    let events: Vec<f64> = match signals {
        Signals::TestSignals => {
            let first = (clock::now() + 1.0).ceil();
            (0..FLASH_COUNT).map(|i| first + i as f64).collect()
        }
        _ => match ClickPlayer::start(FLASH_COUNT, if signals == Signals::ScreenAndSpeaker { LEAD } else { 1.5 }, INTERVAL, speaker.map(|d| d.id.as_str())) {
            Ok(p) => {
                let events = p.events.clone();
                player = Some(p);
                events
            }
            Err(e) => {
                // No sound output: the flashes still run, and the result says what was missing.
                shared.details.lock().problem = Some(format!("{e:#}"));
                let first = clock::now() + LEAD;
                (0..FLASH_COUNT).map(|i| first + i as f64 * INTERVAL).collect()
            }
        },
    };
    *shared.events.lock() = events.clone();

    // The test tone beeps at its own pitch; it starts exactly on the second.
    let tone = (signals != Signals::TestSignals).then_some(CLICK_FREQUENCY);
    let mut heard: Vec<Option<f64>> = Vec::new();
    let mut extra: Vec<Vec<Option<f64>>> = also.iter().map(|_| Vec::new()).collect();
    for (index, event) in events.iter().enumerate() {
        // Read each click once even a slow (Bluetooth) microphone has delivered it.
        if !sleep_until(event + analysis::CLICK_READ.1 + 0.35, &shared.stop) {
            return;
        }
        heard.push(onset(sound, *event, tone).map(|t| t - event));
        for (other, delays) in also.iter().zip(&mut extra) {
            delays.push(onset(other, *event, tone).map(|t| t - event));
        }
        *shared.phase.lock() = Phase::Running(index + 1);
    }
    drop(player);

    // When each flash was on screen: as the window reported it, or the test pattern's second.
    let due: Vec<Option<f64>> = match signals {
        Signals::ScreenAndSpeaker => shared.shown.lock().clone(),
        _ => events.iter().map(|e| Some(*e)).collect(),
    };
    let samples = pictures.lock().clone();
    let flashes: Vec<f64> = due.iter().flatten().copied().collect();
    // The camera by the part of its picture that answers the flashes best.
    let tile = analysis::responding_tile(&samples, &flashes);
    let seen: Vec<Option<f64>> = due
        .iter()
        .map(|d| {
            let d = (*d)?;
            if !has_picture {
                return None;
            }
            analysis::picture_onset(&samples, tile, d).map(|t| t - d)
        })
        .collect();
    let mut outcome = analysis::evaluate(&seen, &heard);
    if let SyncCheckOutcome::Measured(m) = &mut outcome {
        // Only the test signals are known to the sample; the rest counts from when flash and
        // click were due.
        m.is_referenced = signals == Signals::TestSignals;
    }
    {
        let mut details = shared.details.lock();
        details.picture_delays = seen;
        details.sound_delays = heard;
        details.extra_sound_delays = extra;
        details.screen_delays = due.iter().zip(&events).map(|(d, e)| d.map(|d| d - e)).collect();
        details.flash_times = due.iter().zip(&events).map(|(d, e)| d.unwrap_or(*e)).collect();
        details.luma = samples;
    }
    *shared.phase.lock() = Phase::Finished(outcome);
}

/// When a click due at `event` starts in `timeline` (host seconds).
fn onset(timeline: &AudioTimeline, event: f64, tone: Option<f64>) -> Option<f64> {
    let start = clock::sample_index(event + analysis::CLICK_READ.0);
    let frames = ((analysis::CLICK_READ.1 - analysis::CLICK_READ.0) * SAMPLE_RATE) as usize;
    let mut interleaved = vec![0f32; frames * CHANNELS];
    timeline.read(&mut interleaved, start);
    let mono = analysis::mono(&interleaved);
    analysis::sound_onset(&mono, clock::index_to_seconds(start), SAMPLE_RATE, event, tone)
}

/// Short clicks from an output device, each at a moment known beforehand: the whole stretch –
/// silence with the clicks in it – is handed to the device stamped with its times, and the sound
/// server plays every sample when it is due, the delay it knows of taken into account.
pub struct ClickPlayer {
    pipeline: gst::Pipeline,
    /// When each click is due at the output (host seconds).
    pub events: Vec<f64>,
}

impl Drop for ClickPlayer {
    fn drop(&mut self) {
        let _ = self.pipeline.set_state(gst::State::Null);
    }
}

impl ClickPlayer {
    /// `count` clicks, the first `lead` seconds from now, `interval` seconds apart.
    pub fn start(count: usize, lead: f64, interval: f64, device: Option<&str>) -> Result<ClickPlayer> {
        let pipeline = gst::parse::launch(&format!(
            "appsrc name=src format=time max-bytes=0 block=false \
               caps=audio/x-raw,format=F32LE,rate=48000,channels=1,layout=interleaved \
             ! audioconvert ! audioresample ! {} sync=true",
            crate::devices::timed_playback_element(device)
        ))?
        .downcast::<gst::Pipeline>()
        .map_err(|_| anyhow!("keine Pipeline"))?;
        clock::attach(&pipeline);
        let out = pipeline.by_name("out").unwrap();
        if out.find_property("client-name").is_some() {
            out.set_property("client-name", "Multicorder");
        }
        let src = pipeline.by_name("src").unwrap().downcast::<gst_app::AppSrc>().unwrap();
        // Everything at once: nothing has to arrive in time afterwards.
        let rate = SAMPLE_RATE as usize;
        let total = ((lead + count as f64 * interval + 0.5) * SAMPLE_RATE) as usize;
        let mut samples = vec![0f32; total];
        let click = click();
        let offsets: Vec<usize> = (0..count).map(|i| ((lead + i as f64 * interval) * SAMPLE_RATE).round() as usize).collect();
        for at in &offsets {
            samples[*at..*at + click.len()].copy_from_slice(&click);
        }
        const BLOCK: usize = 480;
        for (n, block) in samples.chunks(BLOCK).enumerate() {
            let bytes: Vec<u8> = block.iter().flat_map(|f| f.to_le_bytes()).collect();
            let mut buffer = gst::Buffer::from_mut_slice(bytes);
            {
                let b = buffer.get_mut().unwrap();
                b.set_pts(gst::ClockTime::from_nseconds((n * BLOCK) as u64 * 1_000_000_000 / rate as u64));
                b.set_duration(gst::ClockTime::from_nseconds(block.len() as u64 * 1_000_000_000 / rate as u64));
            }
            src.push_buffer(buffer).map_err(|e| anyhow!("{e:?}"))?;
        }
        let _ = src.end_of_stream();
        pipeline.set_state(gst::State::Playing).map_err(|_| error_on(&pipeline).unwrap_or_else(|| anyhow!("the sound output did not start")))?;
        // Playing for real (the output is open and has its first samples): from here on the
        // stream's time 0 is a moment on the shared clock.
        let (result, state, _) = pipeline.state(gst::ClockTime::from_seconds(5));
        if result.is_err() || state != gst::State::Playing {
            let error = error_on(&pipeline).unwrap_or_else(|| anyhow!("the sound output did not start"));
            let _ = pipeline.set_state(gst::State::Null);
            return Err(error);
        }
        let base = pipeline.base_time().ok_or_else(|| anyhow!("the sound output has no clock"))?;
        let start = clock::to_host(base);
        let events = offsets.iter().map(|at| start + *at as f64 / SAMPLE_RATE).collect();
        Ok(ClickPlayer { pipeline, events })
    }
}

fn error_on(pipeline: &gst::Pipeline) -> Option<anyhow::Error> {
    let message = pipeline.bus()?.pop_filtered(&[gst::MessageType::Error])?;
    match message.view() {
        gst::MessageView::Error(e) => Some(anyhow!("{}", e.error())),
        _ => None,
    }
}

/// 15 ms of 2 kHz starting at full level: a sharp start that survives Bluetooth codecs.
fn click() -> Vec<f32> {
    let frames = (SAMPLE_RATE * 0.015) as usize;
    let fade = (SAMPLE_RATE * 0.005) as usize;
    (0..frames)
        .map(|i| {
            let envelope = if i < frames - fade { 1.0 } else { (frames - i) as f64 / fade as f64 };
            ((2.0 * std::f64::consts::PI * CLICK_FREQUENCY * i as f64 / SAMPLE_RATE).sin() * 0.8 * envelope) as f32
        })
        .collect()
}

/// Measured audio delays per microphone (device id → ms), so the same microphone starts with its
/// measured delay in every project.
pub struct MeasuredOffsets {
    path: PathBuf,
}

impl MeasuredOffsets {
    /// The app's own: `sync-offsets.json` next to the projects.
    pub fn standard() -> MeasuredOffsets {
        MeasuredOffsets { path: crate::platform::data_dir().join("sync-offsets.json") }
    }

    pub fn at(path: impl Into<PathBuf>) -> MeasuredOffsets {
        MeasuredOffsets { path: path.into() }
    }

    fn all(&self) -> HashMap<String, f64> {
        std::fs::read_to_string(&self.path).ok().and_then(|text| serde_json::from_str(&text).ok()).unwrap_or_default()
    }

    pub fn value(&self, device: Option<&str>) -> Option<f64> {
        self.all().get(device?).copied()
    }

    pub fn remember(&self, milliseconds: f64, device: &str) {
        let mut all = self.all();
        all.insert(device.to_string(), milliseconds);
        if let Some(folder) = self.path.parent() {
            let _ = std::fs::create_dir_all(folder);
        }
        if let Ok(text) = serde_json::to_string_pretty(&all) {
            let _ = std::fs::write(&self.path, text);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_measured_microphone_brings_its_delay_along() {
        let path = std::env::temp_dir().join(format!("multicorder-sync-offsets-{}.json", Uuid::new_v4()));
        let offsets = MeasuredOffsets::at(&path);
        assert_eq!(offsets.value(Some("headset")), None);
        offsets.remember(-120.0, "headset");
        assert_eq!(offsets.value(Some("headset")), Some(-120.0));
        assert_eq!(offsets.value(Some("built-in")), None);
        assert_eq!(offsets.value(None), None);
        // kept in the file, not in the object
        assert_eq!(MeasuredOffsets::at(&path).value(Some("headset")), Some(-120.0));
        offsets.remember(35.0, "headset");
        offsets.remember(0.0, "other");
        assert_eq!(offsets.value(Some("headset")), Some(35.0));
        assert_eq!(offsets.value(Some("other")), Some(0.0));
        let _ = std::fs::remove_file(&path);
    }

    #[test]
    fn the_click_starts_sharp_and_ends_soft() {
        let c = click();
        assert_eq!(c.len(), 720);
        assert_eq!(c[0], 0.0);
        // a quarter period of 2 kHz in: full level
        assert!((c[6] - 0.8).abs() < 0.01);
        assert!(c[c.len() - 1].abs() < 0.01);
    }
}
