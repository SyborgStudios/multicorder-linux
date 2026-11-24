//! Abspielen des Schnitts (Mac: `Editor/Render/EditorPlayer.swift`). Ein Thread rendert die
//! Bilder in einen Video-Hub (die Oberfläche zeigt sie), ein zweiter mischt den Ton in eine
//! Wiedergabe-Pipeline. Beim Abspielen gibt die Uhr der Tonausgabe den Takt vor, so bleiben Bild
//! und Ton zusammen.

use crate::compositor::program_texture;
use crate::gpu::Gpu;
use crate::timeline_audio::{TimelineAudio, SAMPLES_PER_TICK};
use crate::timeline_render::TimelineRenderer;
use crate::video_hub::{Frame, VideoHubs};
use gstreamer as gst;
use gstreamer::prelude::*;
use gstreamer_app as gst_app;
use mc_model::edit::{EditTime, EditTimeline};
use parking_lot::Mutex;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::time::Duration;
use uuid::Uuid;

/// Video-Hub, unter dem das Bild des Schnitts erscheint.
pub const EDITOR_FRAME: Uuid = Uuid::from_u128(0x6d63_6564_6974_6f72_0000_0000_0000_0001);

struct State {
    timeline: Arc<EditTimeline>,
    version: u64,
    /// Position beim Start bzw. im Stillstand (Ticks)
    position: EditTime,
    playing: bool,
    /// Bei jedem Start/Sprung neu: der Ton-Thread fängt dann von vorn an.
    run: u64,
    /// Laufende Ton-Pipeline (ihre Uhr ist der Takt)
    audio: Option<gst::Pipeline>,
    rendered: Option<(u64, EditTime)>,
}

pub struct EditorPlayer {
    state: Arc<Mutex<State>>,
    stop: Arc<AtomicBool>,
    threads: Vec<std::thread::JoinHandle<()>>,
}

impl Drop for EditorPlayer {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::SeqCst);
        // Erst die Tonausgabe stoppen: das gibt einen blockierten appsrc frei.
        let old = self.state.lock().audio.take();
        if let Some(p) = old {
            let _ = p.set_state(gst::State::Null);
        }
        for t in self.threads.drain(..) {
            let _ = t.join();
        }
        if let Some(p) = self.state.lock().audio.take() {
            let _ = p.set_state(gst::State::Null);
        }
    }
}

/// Neu anfangen (Start, Pause, Sprung, Änderung): die alte Tonausgabe ist dann nicht mehr die Uhr.
fn restart(s: &mut State) -> Option<gst::Pipeline> {
    s.run += 1;
    s.audio.take()
}

fn stop_output(p: Option<gst::Pipeline>) {
    if let Some(p) = p {
        let _ = p.set_state(gst::State::Null);
    }
}

fn running_time(p: &gst::Pipeline) -> Option<f64> {
    let clock = p.clock()?;
    let base = p.base_time()?;
    let now = clock.time()?;
    Some(now.saturating_sub(base).nseconds() as f64 / 1e9)
}

impl EditorPlayer {
    pub fn new(gpu: Arc<Gpu>, hubs: VideoHubs) -> EditorPlayer {
        let state = Arc::new(Mutex::new(State { timeline: Arc::new(EditTimeline::default()), version: 0, position: 0, playing: false, run: 0, audio: None, rendered: None }));
        let stop = Arc::new(AtomicBool::new(false));
        let video = {
            let (state, stop) = (state.clone(), stop.clone());
            std::thread::Builder::new().name("editor-video".into()).spawn(move || video_thread(gpu, hubs, state, stop)).unwrap()
        };
        let audio = {
            let (state, stop) = (state.clone(), stop.clone());
            std::thread::Builder::new().name("editor-audio".into()).spawn(move || audio_thread(state, stop)).unwrap()
        };
        EditorPlayer { state, stop, threads: vec![video, audio] }
    }

    /// Den Schnitt übernehmen (nach jeder Änderung).
    pub fn set_timeline(&self, tl: &EditTimeline) {
        let mut s = self.state.lock();
        if *s.timeline != *tl {
            s.timeline = Arc::new(tl.clone());
            s.version += 1;
            if s.playing {
                // Weiterspielen mit dem neuen Stand
                let pos = Self::current(&s);
                s.position = pos;
                let old = restart(&mut s);
                drop(s);
                stop_output(old);
            }
        }
    }

    fn current(s: &State) -> EditTime {
        if !s.playing {
            return s.position;
        }
        let elapsed = s.audio.as_ref().and_then(running_time).unwrap_or(0.0);
        s.position + (elapsed * 600.0) as EditTime
    }

    /// Wo der Abspielkopf steht.
    pub fn position(&self) -> EditTime {
        let s = self.state.lock();
        Self::current(&s).min(s.timeline.duration().max(s.position))
    }

    pub fn is_playing(&self) -> bool {
        self.state.lock().playing
    }

    pub fn play(&self) {
        let mut s = self.state.lock();
        if s.playing {
            return;
        }
        if s.position >= s.timeline.duration() {
            s.position = 0;
        }
        s.playing = true;
        let old = restart(&mut s);
        drop(s);
        stop_output(old);
    }

    pub fn pause(&self) {
        let mut s = self.state.lock();
        if !s.playing {
            return;
        }
        s.position = Self::current(&s);
        s.playing = false;
        let old = restart(&mut s);
        drop(s);
        stop_output(old);
    }

    pub fn toggle(&self) {
        if self.is_playing() {
            self.pause()
        } else {
            self.play()
        }
    }

    pub fn seek(&self, t: EditTime) {
        let mut s = self.state.lock();
        s.position = t.max(0);
        s.rendered = None;
        let old = restart(&mut s);
        drop(s);
        stop_output(old);
    }

    /// Neu zeichnen (z. B. nachdem ein Medium wiedergefunden wurde).
    pub fn refresh(&self) {
        self.state.lock().rendered = None;
    }
}

fn video_thread(gpu: Arc<Gpu>, hubs: VideoHubs, state: Arc<Mutex<State>>, stop: Arc<AtomicBool>) {
    let mut renderer = TimelineRenderer::new(gpu.clone());
    let mut ring: Vec<Arc<wgpu::Texture>> = Vec::new();
    let mut next = 0;
    let mut seq = 0;
    let mut last_version = 0;
    while !stop.load(Ordering::SeqCst) {
        let (tl, version, t, playing) = {
            let mut s = state.lock();
            let t = EditorPlayer::current(&s);
            let duration = s.timeline.duration();
            if s.playing && t >= duration {
                // Ende erreicht
                s.playing = false;
                s.position = duration;
                let old = restart(&mut s);
                stop_output(old);
            }
            let frame = s.timeline.settings.frame_ticks();
            let t = s.timeline.frame_floor(EditorPlayer::current(&s).min(duration.max(0) - frame).max(0));
            if s.rendered == Some((s.version, t)) {
                drop(s);
                std::thread::sleep(Duration::from_millis(4));
                continue;
            }
            s.rendered = Some((s.version, t));
            (s.timeline.clone(), s.version, t, s.playing)
        };
        if version != last_version {
            renderer.forget_unused(&tl);
            last_version = version;
        }
        let (w, h) = tl.settings.size();
        if ring.first().is_none_or(|r| r.size().width != w || r.size().height != h) {
            ring = (0..3).map(|_| Arc::new(program_texture(&gpu, w, h))).collect();
        }
        let target = ring[next].clone();
        next = (next + 1) % ring.len();
        renderer.render(&tl, t, &target);
        seq += 1;
        hubs.publish(EDITOR_FRAME, Frame { texture: target, time: mc_model::edit::seconds(t), mirrored: false, sequence: seq }, crate::clock::now());
        if !playing {
            std::thread::sleep(Duration::from_millis(2));
        }
    }
    hubs.clear(EDITOR_FRAME);
}

fn audio_thread(state: Arc<Mutex<State>>, stop: Arc<AtomicBool>) {
    let mut mixer = TimelineAudio::default();
    let mut run = u64::MAX;
    let mut src: Option<gst_app::AppSrc> = None;
    let mut written: i64 = 0;
    let mut start: i64 = 0;
    while !stop.load(Ordering::SeqCst) {
        let (tl, playing, r, position) = {
            let s = state.lock();
            (s.timeline.clone(), s.playing, s.run, s.position)
        };
        if r != run {
            run = r;
            // Neu anfangen: alte Ausgabe weg, neue ab der Position
            let old = state.lock().audio.take();
            if let Some(p) = old {
                let _ = p.set_state(gst::State::Null);
            }
            src = None;
            if playing {
                match make_output() {
                    Ok((p, a)) => {
                        state.lock().audio = Some(p);
                        src = Some(a);
                        start = position * SAMPLES_PER_TICK;
                        written = 0;
                    }
                    Err(e) => eprintln!("Schnitt: Tonausgabe: {e:#}"),
                }
            }
        }
        let Some(a) = &src else {
            std::thread::sleep(Duration::from_millis(5));
            continue;
        };
        // 20-ms-Blöcke; appsrc blockiert, wenn genug vorbereitet ist.
        let n = 960;
        let end = tl.duration() * SAMPLES_PER_TICK;
        let data = if start + written < end { mixer.mix(&tl, start + written, n) } else { vec![0f32; 2 * n] };
        let bytes: Vec<u8> = data.iter().flat_map(|v| v.to_le_bytes()).collect();
        let mut buf = gst::Buffer::from_mut_slice(bytes);
        {
            let b = buf.get_mut().unwrap();
            b.set_pts(gst::ClockTime::from_nseconds((written as f64 / 48_000.0 * 1e9) as u64));
            b.set_duration(gst::ClockTime::from_nseconds((n as f64 / 48_000.0 * 1e9) as u64));
        }
        if a.push_buffer(buf).is_err() {
            src = None;
        }
        written += n as i64;
    }
    if let Some(p) = state.lock().audio.take() {
        let _ = p.set_state(gst::State::Null);
    }
}

fn make_output() -> anyhow::Result<(gst::Pipeline, gst_app::AppSrc)> {
    let p = gst::parse::launch(&format!(
        "appsrc name=src format=time is-live=false block=true max-bytes=38400 \
           caps=audio/x-raw,format=F32LE,rate=48000,channels=2,layout=interleaved,channel-mask=(bitmask)0x3 \
         ! audioconvert ! audioresample ! {}",
        crate::devices::playback_element()
    ))?
    .downcast::<gst::Pipeline>()
    .map_err(|_| anyhow::anyhow!("keine Pipeline"))?;
    let src = p.by_name("src").unwrap().downcast::<gst_app::AppSrc>().unwrap();
    p.set_state(gst::State::Playing)?;
    Ok((p, src))
}
