//! Sources (Mac: `Engine/Sources/*`). Each source runs its own small GStreamer pipeline on the
//! shared clock, watched by a thread: if the device goes away, it is started again after a short
//! pause. Test pattern and test tone are made in Rust, so flash and beep sit exactly on the second.
//!
//! Linux: cameras come through PipeWire (or V4L2 directly), sound through the PulseAudio protocol
//! or PipeWire, screens and windows through the desktop portal – the desktop shows its own picker
//! and remembers the choice per node (`platform::portal`).

use crate::audio_timeline::{AudioTimeline, CHANNELS};
use crate::clock;
use crate::devices::{self, DeviceClass};
use crate::gpu::{Gpu, FORMAT};
use crate::meters::{MeterKey, Meters};
use crate::platform::portal::{self, CaptureKind, ScreenCast};
use crate::upload::{FrameUploader, VIDEO_CAPS};
use crate::video_hub::{Frame, VideoHubs};
use anyhow::anyhow;
use gstreamer as gst;
use gstreamer::prelude::*;
use gstreamer_app as gst_app;
use mc_model::i18n::tr;
use mc_model::settings::{CaptureScale, ChannelMode, NodeSettings};
use mc_model::{Node, NodeKind};
use parking_lot::Mutex;
use std::os::fd::AsRawFd;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::Arc;
use std::time::Duration;
use uuid::Uuid;

#[derive(Clone, Debug, PartialEq)]
pub enum SourceStatus {
    Starting,
    Running,
    /// Gerät fehlt oder ist belegt; es wird weiter versucht
    Waiting(String),
    Failed(String),
    /// Screen or window: the desktop is asking which one (its picker is open, or about to be)
    Choosing,
    /// Screen or window: nothing was chosen, or the capture was ended from the desktop. It is not
    /// started again by itself – that would ask again, or share again what was just stopped.
    Ended(String),
}

/// Was alle Quellen brauchen.
#[derive(Clone)]
pub struct SourceContext {
    pub gpu: Arc<Gpu>,
    pub hubs: VideoHubs,
    pub meters: Meters,
}

pub struct SourceRuntime {
    pub kind: NodeKind,
    /// Einstellungen, mit denen die Quelle läuft (Änderung → Neustart)
    pub config: String,
    pub status: Arc<Mutex<SourceStatus>>,
    pub timeline: Option<Arc<AudioTimeline>>,
    pub frames: Arc<AtomicU64>,
    /// Screen or window whose capture ended: ask the desktop again
    retry: Arc<AtomicBool>,
    stop: Arc<AtomicBool>,
    thread: Option<std::thread::JoinHandle<()>>,
}

impl Drop for SourceRuntime {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::SeqCst);
        if let Some(t) = self.thread.take() {
            let _ = t.join();
        }
    }
}

/// Der Teil der Einstellungen, der die Quelle betrifft (für den Vergleich).
pub fn config_key(node: &Node) -> String {
    let s = &node.settings;
    let v = match node.kind {
        // (whose microphone belongs to the person in the picture is Smart Cut's business, not the
        // capture's: giving a camera its microphone must not open the camera anew)
        NodeKind::Camera => serde_json::to_string(&mc_model::settings::CameraSettings { voice: None, ..s.camera.clone() }),
        NodeKind::Microphone => serde_json::to_string(&s.microphone),
        NodeKind::Screen | NodeKind::Window => serde_json::to_string(&s.screen),
        NodeKind::SystemAudio => serde_json::to_string(&s.system_audio),
        NodeKind::TestPattern => serde_json::to_string(&s.test_pattern),
        NodeKind::TestTone => serde_json::to_string(&s.test_tone),
        _ => Ok(String::new()),
    };
    format!("{:?}:{}", node.kind, v.unwrap_or_default())
}

pub fn is_capture_source(kind: NodeKind) -> bool {
    matches!(
        kind,
        NodeKind::Camera | NodeKind::Microphone | NodeKind::Screen | NodeKind::Window | NodeKind::SystemAudio | NodeKind::TestPattern | NodeKind::TestTone
    )
}

pub fn produces_audio(kind: NodeKind) -> bool {
    matches!(kind, NodeKind::Microphone | NodeKind::SystemAudio | NodeKind::TestTone)
}

impl SourceRuntime {
    pub fn start(ctx: &SourceContext, node: &Node) -> SourceRuntime {
        let status = Arc::new(Mutex::new(SourceStatus::Starting));
        let stop = Arc::new(AtomicBool::new(false));
        let frames = Arc::new(AtomicU64::new(0));
        let retry = Arc::new(AtomicBool::new(false));
        let timeline = produces_audio(node.kind).then(|| Arc::new(AudioTimeline::new(8.0)));
        let job = Job {
            ctx: ctx.clone(),
            id: node.id,
            kind: node.kind,
            settings: node.settings.clone(),
            status: status.clone(),
            stop: stop.clone(),
            frames: frames.clone(),
            retry: retry.clone(),
            timeline: timeline.clone(),
        };
        let thread = std::thread::Builder::new()
            .name(format!("source-{:?}", node.kind))
            .spawn(move || job.run())
            .ok();
        SourceRuntime { kind: node.kind, config: config_key(node), status, timeline, frames, retry, stop, thread }
    }

    /// A screen or window whose capture ended: start it again (the desktop may ask which one).
    pub fn start_again(&self) {
        self.retry.store(true, Ordering::SeqCst);
    }
}

struct Job {
    ctx: SourceContext,
    id: Uuid,
    kind: NodeKind,
    settings: NodeSettings,
    status: Arc<Mutex<SourceStatus>>,
    stop: Arc<AtomicBool>,
    frames: Arc<AtomicU64>,
    retry: Arc<AtomicBool>,
    timeline: Option<Arc<AudioTimeline>>,
}

/// A pipeline together with what must stay alive while it runs.
struct Running {
    pipeline: gst::Pipeline,
    /// Screen and window: the portal session; dropping it ends the capture
    cast: Option<ScreenCast>,
}

/// Why a source did not start.
enum NotStarted {
    /// The node is going away
    Stopped,
    /// Try again shortly (device missing or busy)
    Retry(String),
    /// Only the user can help (nothing chosen in the picker, no portal)
    Ended(String),
}

impl From<anyhow::Error> for NotStarted {
    fn from(e: anyhow::Error) -> Self {
        NotStarted::Retry(format!("{e:#}"))
    }
}

impl From<gst::glib::Error> for NotStarted {
    fn from(e: gst::glib::Error) -> Self {
        NotStarted::Retry(e.to_string())
    }
}

impl Job {
    fn set(&self, s: SourceStatus) {
        *self.status.lock() = s;
    }

    fn sleep(&self, d: Duration) -> bool {
        let end = std::time::Instant::now() + d;
        while std::time::Instant::now() < end {
            if self.stop.load(Ordering::SeqCst) {
                return false;
            }
            std::thread::sleep(Duration::from_millis(50));
        }
        !self.stop.load(Ordering::SeqCst)
    }

    fn is_portal(&self) -> bool {
        matches!(self.kind, NodeKind::Screen | NodeKind::Window)
    }

    /// Wait until asked to start again. False: the node is going away.
    fn wait_for_retry(&self) -> bool {
        loop {
            if self.stop.load(Ordering::SeqCst) {
                return false;
            }
            if self.retry.swap(false, Ordering::SeqCst) {
                return true;
            }
            std::thread::sleep(Duration::from_millis(100));
        }
    }

    fn run(self) {
        match self.kind {
            NodeKind::TestPattern => return self.run_test_pattern(),
            NodeKind::TestTone => return self.run_test_tone(),
            _ => {}
        }
        loop {
            if self.stop.load(Ordering::SeqCst) {
                break;
            }
            self.retry.store(false, Ordering::SeqCst);
            match self.build() {
                Ok(running) => {
                    let outcome = self.supervise(&running);
                    let _ = running.pipeline.set_state(gst::State::Null);
                    drop(running);
                    self.ctx.hubs.clear(self.id);
                    match outcome {
                        None => break,
                        // The desktop ended the capture (window closed, sharing stopped there)
                        Some(_) if self.is_portal() => {
                            self.set(SourceStatus::Ended(tr("Die Aufnahme wurde beendet.", "The capture was ended.").to_string()));
                            if !self.wait_for_retry() {
                                break;
                            }
                            continue;
                        }
                        Some(msg) => self.set(SourceStatus::Waiting(msg)),
                    }
                }
                Err(NotStarted::Stopped) => break,
                Err(NotStarted::Ended(msg)) => {
                    self.set(SourceStatus::Ended(msg));
                    if !self.wait_for_retry() {
                        break;
                    }
                    continue;
                }
                Err(NotStarted::Retry(msg)) => self.set(SourceStatus::Waiting(msg)),
            }
            // Kamera/Mikrofon schnell, Bildschirm alle 3 s neu versuchen (wie am Mac)
            let pause = if self.is_portal() { 3 } else { 1 };
            if !self.sleep(Duration::from_secs(pause)) {
                break;
            }
        }
        self.ctx.hubs.clear(self.id);
    }

    /// Läuft, bis gestoppt (None) oder ein Fehler kommt (Some(Text)).
    fn supervise(&self, running: &Running) -> Option<String> {
        let pipeline = &running.pipeline;
        if let Err(e) = pipeline.set_state(gst::State::Playing) {
            // The reason is on the bus (device busy, no such device …)
            let detail = pipeline.bus().and_then(|b| b.pop_filtered(&[gst::MessageType::Error])).and_then(|m| match m.view() {
                gst::MessageView::Error(err) => Some(err.error().to_string()),
                _ => None,
            });
            return Some(detail.unwrap_or_else(|| format!("{e}")));
        }
        let bus = pipeline.bus().unwrap();
        let mut started = false;
        // A capture ended from the desktop must not pass unnoticed. The element could report it
        // as the end of the stream (`on-disconnect=eos`), but it then does the same whenever the
        // picture changes its size – a window being resized – because all buffers are replaced.
        // So it is watched for here: the desktop closes the session, or the element has stopped
        // asking for pictures because its node is gone.
        let capture = if self.is_portal() { pipeline.by_name("src").and_then(|s| s.static_pad("src")) } else { None };
        let mut stalled = 0;
        loop {
            if self.stop.load(Ordering::SeqCst) {
                return None;
            }
            if let Some(pad) = &capture {
                if running.cast.as_ref().is_some_and(|c| c.closed()) {
                    return Some("the desktop closed the session".into());
                }
                let (_, state, pending) = pipeline.state(gst::ClockTime::ZERO);
                if state == gst::State::Playing && pending == gst::State::VoidPending && pad.task_state() != gst::TaskState::Started {
                    stalled += 1;
                    if stalled >= 5 {
                        return Some("the capture's stream is gone".into());
                    }
                } else {
                    stalled = 0;
                }
            }
            if let Some(msg) = bus.timed_pop_filtered(gst::ClockTime::from_mseconds(200), &[gst::MessageType::Error, gst::MessageType::Eos]) {
                return Some(match msg.view() {
                    gst::MessageView::Error(e) => e.error().to_string(),
                    _ => tr("Ende des Datenstroms", "End of stream").into(),
                });
            }
            if !started && self.frames.load(Ordering::Relaxed) > 0 {
                started = true;
                self.set(SourceStatus::Running);
            }
        }
    }

    fn build(&self) -> std::result::Result<Running, NotStarted> {
        let s = &self.settings;
        let video_tail = format!("videoconvert n-threads=2 ! {VIDEO_CAPS} ! appsink name=sink sync=false max-buffers=1 drop=true");
        let audio_tail = "audioconvert ! audioresample ! audio/x-raw,format=F32LE,rate=48000,layout=interleaved ! appsink name=sink sync=false max-buffers=50";
        let mut cast = None;
        let desc = match self.kind {
            NodeKind::Camera => {
                let wanted = s.camera.device.as_ref().ok_or_else(|| anyhow!(tr("Keine Kamera gewählt", "No camera chosen")))?;
                let device = devices::find(DeviceClass::Camera, &wanted.id)
                    .ok_or_else(|| NotStarted::Retry(tr("Kamera nicht angeschlossen", "Camera not connected").to_string()))?;
                let modes = device.caps().map(|c| devices::camera_modes(&c)).unwrap_or_default();
                let source = if wanted.id.starts_with('/') {
                    format!("v4l2src name=src device={}", devices::quoted(&wanted.id))
                } else {
                    format!("pipewiresrc name=src target-object={}", devices::quoted(&wanted.id))
                };
                match devices::pick_camera_mode(&modes, s.camera.resolution.size(), s.camera.frame_rate) {
                    Some(mode) => {
                        let decode = match (mode.jpeg, gst::ElementFactory::find("jpegdec").is_some()) {
                            (false, _) => "",
                            (true, true) => "jpegdec ! ",
                            (true, false) => "decodebin ! ",
                        };
                        format!("{source} ! capsfilter caps=\"{}\" ! {decode}{video_tail}", mode.caps())
                    }
                    // The device does not say what it can do: take what comes
                    None => format!("{source} ! decodebin ! {video_tail}"),
                }
            }
            // For tests: a PipeWire video node stands in for what the desktop's picker would hand
            // out (`MULTICORDER_TEST_SCREEN=<node id or name>`), so the whole way from the stream
            // to the recording can be run without anybody choosing a screen.
            NodeKind::Screen | NodeKind::Window if std::env::var_os("MULTICORDER_TEST_SCREEN").is_some() => {
                let node = std::env::var("MULTICORDER_TEST_SCREEN").unwrap_or_default();
                let target = if node.chars().all(|c| c.is_ascii_digit()) { format!("path={node}") } else { format!("target-object={}", devices::quoted(&node)) };
                format!("pipewiresrc name=src {target} ! {video_tail}")
            }
            NodeKind::Screen | NodeKind::Window => {
                let kind = if self.kind == NodeKind::Window { CaptureKind::Window } else { CaptureKind::Screen };
                self.set(SourceStatus::Choosing);
                let pending = portal::start(kind, s.screen.shows_cursor, self.id);
                let answer = loop {
                    // Dropping the request withdraws it: the picker closes
                    if self.stop.load(Ordering::SeqCst) {
                        return Err(NotStarted::Stopped);
                    }
                    if let Some(answer) = pending.wait(Duration::from_millis(100)) {
                        break answer;
                    }
                };
                let c = answer.map_err(|e| NotStarted::Ended(e.to_string()))?;
                // The desktop sends a picture whenever something changed, up to the screen's own
                // rate; what is above the wanted rate is dropped on arrival (`install_video`).
                let desc = format!("pipewiresrc name=src fd={} path={} ! {video_tail}", c.fd.as_raw_fd(), c.node_id);
                cast = Some(c);
                desc
            }
            NodeKind::Microphone => format!("{} ! {audio_tail}", devices::microphone_element(s.microphone.device.as_ref().map(|d| d.id.as_str()))),
            NodeKind::SystemAudio => {
                let element = devices::system_audio_element(s.system_audio.device.as_ref().map(|d| d.id.as_str()))
                    .ok_or_else(|| NotStarted::Ended(tr("Systemaudio braucht PipeWire oder PulseAudio.", "System audio needs PipeWire or PulseAudio.").to_string()))?;
                format!("{element} ! {audio_tail}")
            }
            _ => return Err(anyhow!("keine Quelle").into()),
        };
        let pipeline = gst::parse::launch(&desc)?.downcast::<gst::Pipeline>().map_err(|_| anyhow!("keine Pipeline"))?;
        clock::attach(&pipeline);
        let src = pipeline.by_name("src").unwrap();
        if src.find_property("client-name").is_some() {
            src.set_property("client-name", "Multicorder");
        }
        let sink = pipeline.by_name("sink").unwrap().downcast::<gst_app::AppSink>().unwrap();
        if produces_audio_pipeline(self.kind) {
            self.install_audio(&pipeline, &sink);
        } else {
            self.install_video(&pipeline, &sink);
        }
        Ok(Running { pipeline, cast })
    }

    fn install_video(&self, pipeline: &gst::Pipeline, sink: &gst_app::AppSink) {
        let gpu = self.ctx.gpu.clone();
        let hubs = self.ctx.hubs.clone();
        let id = self.id;
        let mirrored = self.kind == NodeKind::Camera && self.settings.camera.mirrored;
        let frames = self.frames.clone();
        let weak = pipeline.downgrade();
        let halve = self.kind == NodeKind::Screen && self.settings.screen.scale == CaptureScale::Half;
        let uploader = Mutex::new(FrameUploader::halved(halve));
        // Screens and windows come at the display's rate (or faster, in bursts): keep the wanted
        // rate by the time of arrival. A tenth of slack, so a steady stream at exactly the wanted
        // rate is not thinned out by jitter.
        let min_gap = if self.is_portal() { 0.9 / self.settings.screen.frame_rate.max(1) as f64 } else { 0.0 };
        let last_taken = Mutex::new(f64::NEG_INFINITY);
        sink.set_callbacks(
            gst_app::AppSinkCallbacks::builder()
                .new_sample(move |s| {
                    let sample = s.pull_sample().map_err(|_| gst::FlowError::Eos)?;
                    let Some(buffer) = sample.buffer() else { return Ok(gst::FlowSuccess::Ok) };
                    let now = clock::now();
                    {
                        let mut last = last_taken.lock();
                        if now - *last < min_gap {
                            return Ok(gst::FlowSuccess::Ok);
                        }
                        *last = now;
                    }
                    // The stream's own capture time, if it is believable: not in the future and at
                    // most a quarter of a second old. (Streams may be stamped by another clock
                    // altogether; then the moment of arrival is the best there is.)
                    let time = match (weak.upgrade(), buffer.pts()) {
                        (Some(p), Some(pts)) => clock::buffer_time(&p, pts).filter(|t| (-0.005..MAX_CAPTURE_AGE).contains(&(now - t))).map_or(now, |t| t.min(now)),
                        _ => now,
                    };
                    match uploader.lock().upload(&gpu, &sample) {
                        Ok(texture) => {
                            let seq = frames.fetch_add(1, Ordering::Relaxed) + 1;
                            hubs.publish(id, Frame { texture, time, mirrored, sequence: seq }, now);
                        }
                        Err(e) => {
                            eprintln!("Quelle {id}: {e:#}");
                        }
                    }
                    Ok(gst::FlowSuccess::Ok)
                })
                .build(),
        );
    }

    fn install_audio(&self, pipeline: &gst::Pipeline, sink: &gst_app::AppSink) {
        let timeline = self.timeline.clone().unwrap();
        let meters = self.ctx.meters.clone();
        let id = self.id;
        let frames = self.frames.clone();
        let weak = pipeline.downgrade();
        let (offset_ms, gain_db, map) = match self.kind {
            NodeKind::Microphone => {
                let m = &self.settings.microphone;
                (m.sync_offset_ms, m.input_gain_db, Some((m.channel_mode, m.channel_map())))
            }
            NodeKind::SystemAudio => (self.settings.system_audio.sync_offset_ms, 0.0, None),
            _ => (0.0, 0.0, None),
        };
        let gain = mc_model::mix::db_to_linear(gain_db) as f32;
        let stereo: Mutex<Vec<f32>> = Mutex::new(Vec::new());
        sink.set_callbacks(
            gst_app::AppSinkCallbacks::builder()
                .new_sample(move |s| {
                    let sample = s.pull_sample().map_err(|_| gst::FlowError::Eos)?;
                    let (Some(buffer), Some(caps)) = (sample.buffer(), sample.caps()) else { return Ok(gst::FlowSuccess::Ok) };
                    let channels = caps.structure(0).and_then(|st| st.get::<i32>("channels").ok()).unwrap_or(2).max(1) as usize;
                    let Ok(map_r) = buffer.map_readable() else { return Ok(gst::FlowSuccess::Ok) };
                    let data: &[f32] = unsafe { std::slice::from_raw_parts(map_r.as_ptr() as *const f32, map_r.len() / 4) };
                    let n = data.len() / channels;
                    let mut out = stereo.lock();
                    out.resize(n * CHANNELS, 0.0);
                    let (l, r) = match map {
                        Some((ChannelMode::Stereo, (a, b))) | Some((ChannelMode::Left, (a, b))) | Some((ChannelMode::Right, (a, b))) => {
                            ((a as usize).min(channels - 1), (b as usize).min(channels - 1))
                        }
                        None => (0, 1.min(channels - 1)),
                    };
                    for i in 0..n {
                        out[i * 2] = data[i * channels + l] * gain;
                        out[i * 2 + 1] = data[i * channels + r] * gain;
                    }
                    let time = match (weak.upgrade(), buffer.pts()) {
                        (Some(p), Some(pts)) => clock::buffer_time(&p, pts).unwrap_or_else(clock::now),
                        _ => clock::now(),
                    };
                    timeline.write(&out, clock::sample_index(time + offset_ms / 1000.0));
                    meters.measure(MeterKey::Source(id), &out);
                    frames.fetch_add(1, Ordering::Relaxed);
                    Ok(gst::FlowSuccess::Ok)
                })
                .build(),
        );
    }

    /// Testbild: Farbbalken, auf dem ersten Bild jeder vollen Sekunde weiß (Sync-Blitz).
    fn run_test_pattern(self) {
        let (w, h) = self.settings.test_pattern.resolution.size().unwrap_or((1920, 1080));
        let fps = self.settings.test_pattern.frame_rate.max(1) as f64;
        let gpu = &self.ctx.gpu;
        let make = |pixels: &[u8]| {
            let tex = gpu.device.create_texture(&wgpu::TextureDescriptor {
                label: Some("testbild"),
                size: wgpu::Extent3d { width: w, height: h, depth_or_array_layers: 1 },
                mip_level_count: 1,
                sample_count: 1,
                dimension: wgpu::TextureDimension::D2,
                format: FORMAT,
                usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST,
                view_formats: &[],
            });
            gpu.queue.write_texture(
                wgpu::TexelCopyTextureInfo { texture: &tex, mip_level: 0, origin: wgpu::Origin3d::ZERO, aspect: wgpu::TextureAspect::All },
                pixels,
                wgpu::TexelCopyBufferLayout { offset: 0, bytes_per_row: Some(4 * w), rows_per_image: Some(h) },
                wgpu::Extent3d { width: w, height: h, depth_or_array_layers: 1 },
            );
            Arc::new(tex)
        };
        let bars = make(&test_bars(w, h));
        let white = make(&vec![255u8; (w * h * 4) as usize]);
        gpu.queue.submit([]);
        self.set(SourceStatus::Running);
        let mut k = (clock::now() * fps).ceil() as i64;
        while !self.stop.load(Ordering::SeqCst) {
            let t = k as f64 / fps;
            let wait = t - clock::now();
            if wait > 0.0 {
                std::thread::sleep(Duration::from_secs_f64(wait));
            }
            let flash = k.rem_euclid(fps.round() as i64) == 0;
            let seq = self.frames.fetch_add(1, Ordering::Relaxed) + 1;
            let texture = if flash { white.clone() } else { bars.clone() };
            self.ctx.hubs.publish(self.id, Frame { texture, time: t, mirrored: false, sequence: seq }, clock::now());
            k += 1;
            // zu weit zurück (Ruhezustand) → aufholen
            if clock::now() - k as f64 / fps > 1.0 {
                k = (clock::now() * fps).ceil() as i64;
            }
        }
        self.ctx.hubs.clear(self.id);
    }

    /// Testton: 1-kHz-Piep (100 ms) auf jeder vollen Sekunde bzw. Dauerton, in 10-ms-Blöcken.
    fn run_test_tone(self) {
        let t = &self.settings.test_tone;
        let timeline = self.timeline.clone().unwrap();
        let amp = mc_model::mix::db_to_linear(t.level_db) as f32;
        let freq = t.frequency;
        let beeps = t.mode == mc_model::settings::TestToneMode::SyncBeeps;
        self.set(SourceStatus::Running);
        let block = 480i64;
        let mut index = clock::sample_index(clock::now());
        let mut buf = vec![0f32; block as usize * CHANNELS];
        while !self.stop.load(Ordering::SeqCst) {
            let now_index = clock::sample_index(clock::now());
            if now_index - index > 48_000 {
                index = now_index;
            }
            while index + block <= now_index {
                for i in 0..block {
                    let n = index + i;
                    let on = !beeps || n.rem_euclid(48_000) < 4_800;
                    let v = if on { (2.0 * std::f64::consts::PI * freq * n as f64 / 48_000.0).sin() as f32 * amp } else { 0.0 };
                    buf[i as usize * 2] = v;
                    buf[i as usize * 2 + 1] = v;
                }
                timeline.write_exact(&buf, index);
                self.ctx.meters.measure(MeterKey::Source(self.id), &buf);
                index += block;
                self.frames.fetch_add(1, Ordering::Relaxed);
            }
            std::thread::sleep(Duration::from_millis(5));
        }
    }
}

/// A picture older than this on arrival was not stamped with its capture time on our clock.
const MAX_CAPTURE_AGE: f64 = 0.25;

fn produces_audio_pipeline(kind: NodeKind) -> bool {
    matches!(kind, NodeKind::Microphone | NodeKind::SystemAudio)
}

/// SMPTE-artige Farbbalken (75 %).
fn test_bars(w: u32, h: u32) -> Vec<u8> {
    const BARS: [[u8; 3]; 7] = [[191, 191, 191], [191, 191, 0], [0, 191, 191], [0, 191, 0], [191, 0, 191], [191, 0, 0], [0, 0, 191]];
    let mut px = vec![0u8; (w * h * 4) as usize];
    for y in 0..h {
        for x in 0..w {
            let c = if y < h * 3 / 4 {
                BARS[(x * 7 / w) as usize]
            } else {
                let g = (x * 255 / w) as u8;
                [g, g, g]
            };
            let i = ((y * w + x) * 4) as usize;
            px[i..i + 4].copy_from_slice(&[c[0], c[1], c[2], 255]);
        }
    }
    px
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A source is stopped and started again when the settings that concern its capture change –
    /// and only then.
    #[test]
    fn giving_a_camera_its_microphone_does_not_open_it_anew() {
        let mut p = mc_model::Project::new("t");
        let camera = p.add_node(NodeKind::Camera, None, [0.0, 0.0]);
        let microphone = p.add_node(NodeKind::Microphone, None, [0.0, 0.0]);
        let before = config_key(p.node(camera).unwrap());
        p.node_mut(camera).unwrap().settings.camera.voice = Some(microphone);
        assert_eq!(config_key(p.node(camera).unwrap()), before, "the microphone of the person in the picture is not the capture's business");
        // What the capture does depend on still counts
        p.node_mut(camera).unwrap().settings.camera.mirrored = true;
        let mirrored = config_key(p.node(camera).unwrap());
        assert_ne!(mirrored, before);
        p.node_mut(camera).unwrap().settings.camera.frame_rate = 60;
        assert_ne!(config_key(p.node(camera).unwrap()), mirrored);
        // … and a microphone's own settings count for the microphone
        let quiet = config_key(p.node(microphone).unwrap());
        p.node_mut(microphone).unwrap().settings.microphone.input_gain_db = 6.0;
        assert_ne!(config_key(p.node(microphone).unwrap()), quiet);
    }
}
