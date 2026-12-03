//! Livestream per RTMP(S) (Mac: `Engine/Streaming/*`): H.264 (graphics card if possible) + AAC in FLV.
//! Keyframe alle 2 s. Ist der Upload zu langsam, werden Videobilder verworfen statt
//! hinterherzuhinken; der Ton läuft weiter. Bei Netzaussetzern neu verbinden (mit Pause).

use crate::audio_timeline::CHANNELS;
use crate::compositor::readback;
use crate::encode::{self, RateControl};
use crate::gpu::Gpu;
use crate::output::{Sink, BLOCK};
use anyhow::{anyhow, Result};
use gstreamer as gst;
use gstreamer::prelude::*;
use gstreamer_app as gst_app;
use mc_model::settings::{StreamService, StreamSettings, VideoCodec};
use parking_lot::Mutex;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::Arc;
use std::time::Duration;

#[derive(Clone, Debug, PartialEq)]
pub enum StreamStatus {
    Connecting,
    Live,
    /// Verbindung verloren, nächster Versuch läuft
    Reconnecting(String),
    Failed(String),
}

struct Parts {
    pipeline: gst::Pipeline,
    video: gst_app::AppSrc,
    audio: gst_app::AppSrc,
}

pub struct StreamSink {
    parts: Mutex<Option<Parts>>,
    start: f64,
    last_video: Mutex<Option<u64>>,
    pub status: Arc<Mutex<StreamStatus>>,
    pub dropped: AtomicU64,
    stop: Arc<AtomicBool>,
}

/// The server a stream with these settings sends to: its service's own, or the one typed in.
pub fn destination(s: &StreamSettings) -> String {
    match s.service.server() {
        Some(u) => u.to_string(),
        None => s.custom_server.trim().trim_end_matches('/').to_string(),
    }
}

/// The key of a stream node, as far as it may be sent to where its settings point now
/// (`credentials::stream_key`).
pub fn key_for(node: uuid::Uuid, s: &StreamSettings) -> crate::credentials::StreamKey {
    crate::credentials::stream_key(node, &destination(s), s.service.server().is_none())
}

/// Ziel-URL aus Dienst, Server und Schlüssel.
pub fn location(s: &StreamSettings, key: &str) -> Result<String> {
    let server = destination(s);
    if server.is_empty() {
        return Err(anyhow!(mc_model::i18n::tr("Gib einen Server an.", "Enter a server.")));
    }
    let mut key = key.trim().to_string();
    if key.is_empty() {
        return Err(anyhow!(mc_model::i18n::tr("Gib einen Stream-Schlüssel ein.", "Enter a stream key.")));
    }
    // Twitch-Testmodus: senden, ohne live zu gehen
    if s.service == StreamService::Twitch && s.bandwidth_test {
        key.push_str("?bandwidthtest=true");
    }
    Ok(format!("{server}/{key}"))
}

/// How long the muxer waits for the sound belonging to a picture, in nanoseconds. The mixer runs
/// a good tenth of a second behind real time (more behind effects and chained outputs), and the
/// AAC encoder holds back two packets. A muxer that does not wait writes the picture first and
/// then has to move the late sound forward to keep timestamps rising – sound 70 ms behind the
/// picture in the stream. Costs that much delay, which nobody notices in a live stream.
const MUX_PATIENCE: u64 = 700_000_000;

fn build(s: &StreamSettings, location: &str) -> Result<Parts> {
    encode::check(encode::Needs::Streaming)?;
    let (w, h) = s.video_size();
    let fps = s.frame_rate.max(1);
    let enc = encode::video_encoder(VideoCodec::H264).ok_or_else(|| anyhow!("Kein H.264-Encoder"))?;
    let to_enc = encode::to_encoder(enc);
    let aac = encode::aac_encoder().ok_or_else(|| anyhow!("Kein AAC-Encoder"))?;
    let desc = format!(
        "appsrc name=v format=time is-live=true do-timestamp=false block=false \
           caps=video/x-raw,format=RGBA,width={w},height={h},framerate={fps}/1,colorimetry=sRGB \
         ! queue leaky=downstream max-size-buffers=3 max-size-bytes=0 max-size-time=0 \
         ! {to_enc} ! {enc} name=enc ! h264parse config-interval=-1 ! video/x-h264,stream-format=avc \
         ! queue max-size-time=4000000000 max-size-bytes=0 max-size-buffers=0 ! mux. \
         appsrc name=a format=time is-live=true do-timestamp=false block=false \
           caps=audio/x-raw,format=F32LE,rate=48000,channels=2,layout=interleaved,channel-mask=(bitmask)0x3 \
         ! audioconvert ! {aac} name=aenc ! aacparse ! queue max-size-time=4000000000 max-size-bytes=0 max-size-buffers=0 ! mux. \
         flvmux name=mux streamable=true latency={MUX_PATIENCE} ! rtmp2sink name=sink async-connect=true sync=false async=false"
    );
    let pipeline = gst::parse::launch(&desc)?.downcast::<gst::Pipeline>().map_err(|_| anyhow!("keine Pipeline"))?;
    pipeline.by_name("sink").unwrap().set_property("location", location);
    let e = pipeline.by_name("enc").unwrap();
    encode::configure_video(&e, s.video_bitrate_kbps as u64 * 1000, 2 * fps as u64, RateControl::Constant);
    encode::keep_timestamps(&e);
    let a = pipeline.by_name("aenc").unwrap();
    encode::configure_aac(&a, s.audio_bitrate_kbps as u64 * 1000);
    let video = pipeline.by_name("v").unwrap().downcast::<gst_app::AppSrc>().unwrap();
    let audio = pipeline.by_name("a").unwrap().downcast::<gst_app::AppSrc>().unwrap();
    crate::clock::attach(&pipeline);
    pipeline.set_state(gst::State::Playing)?;
    Ok(Parts { pipeline, video, audio })
}

impl StreamSink {
    pub fn start(settings: StreamSettings, location: String, start: f64) -> Arc<StreamSink> {
        let sink = Arc::new(StreamSink {
            parts: Mutex::new(None),
            start,
            last_video: Mutex::new(None),
            status: Arc::new(Mutex::new(StreamStatus::Connecting)),
            dropped: AtomicU64::new(0),
            stop: Arc::new(AtomicBool::new(false)),
        });
        let s = sink.clone();
        std::thread::Builder::new()
            .name("stream".into())
            .spawn(move || {
                let mut backoff = 1u64;
                while !s.stop.load(Ordering::SeqCst) {
                    match build(&settings, &location) {
                        Ok(parts) => {
                            let bus = parts.pipeline.bus().unwrap();
                            *s.parts.lock() = Some(parts);
                            *s.status.lock() = StreamStatus::Connecting;
                            let mut live = false;
                            let error = loop {
                                if s.stop.load(Ordering::SeqCst) {
                                    break None;
                                }
                                if let Some(m) = bus.timed_pop_filtered(gst::ClockTime::from_mseconds(250), &[gst::MessageType::Error]) {
                                    if let gst::MessageView::Error(e) = m.view() {
                                        break Some(e.error().to_string());
                                    }
                                }
                                // Verbunden, sobald Daten fließen
                                if !live && s.last_video.lock().is_some() {
                                    live = true;
                                    backoff = 1;
                                    *s.status.lock() = StreamStatus::Live;
                                }
                            };
                            let parts = s.parts.lock().take();
                            match error {
                                None => {
                                    if let Some(p) = parts {
                                        let _ = p.video.end_of_stream();
                                        let _ = p.audio.end_of_stream();
                                        let _ = p.pipeline.bus().unwrap().timed_pop_filtered(gst::ClockTime::from_seconds(3), &[gst::MessageType::Eos]);
                                        let _ = p.pipeline.set_state(gst::State::Null);
                                    }
                                    break;
                                }
                                Some(msg) => {
                                    if let Some(p) = parts {
                                        let _ = p.pipeline.set_state(gst::State::Null);
                                    }
                                    *s.status.lock() = StreamStatus::Reconnecting(msg);
                                }
                            }
                        }
                        Err(e) => *s.status.lock() = StreamStatus::Failed(format!("{e:#}")),
                    }
                    // Wiederverbinden mit wachsender Pause (1, 2, 4 … 15 s)
                    let end = std::time::Instant::now() + Duration::from_secs(backoff);
                    while std::time::Instant::now() < end && !s.stop.load(Ordering::SeqCst) {
                        std::thread::sleep(Duration::from_millis(100));
                    }
                    backoff = (backoff * 2).min(15);
                    *s.last_video.lock() = None;
                }
            })
            .ok();
        sink
    }

    pub fn stop(&self) {
        self.stop.store(true, Ordering::SeqCst);
    }
}

impl Sink for StreamSink {
    fn video(&self, gpu: &Gpu, texture: &Arc<wgpu::Texture>, time: f64) {
        let rel = time - self.start;
        if rel < 0.0 {
            return;
        }
        let guard = self.parts.lock();
        let Some(parts) = guard.as_ref() else { return };
        let pts = (rel * 1e9) as u64;
        {
            let mut last = self.last_video.lock();
            if last.is_some_and(|l| pts <= l) {
                return;
            }
            *last = Some(pts);
        }
        let mut buf = gst::Buffer::from_mut_slice(readback(gpu, texture));
        buf.get_mut().unwrap().set_pts(gst::ClockTime::from_nseconds(pts));
        if parts.video.push_buffer(buf).is_err() {
            self.dropped.fetch_add(1, Ordering::Relaxed);
        }
    }

    fn audio(&self, index: i64, mix: &[f32], _stems: &[(uuid::Uuid, Vec<f32>)]) {
        let rel = crate::clock::index_to_seconds(index) - self.start;
        if rel < 0.0 {
            return;
        }
        let guard = self.parts.lock();
        let Some(parts) = guard.as_ref() else { return };
        let bytes: Vec<u8> = mix.iter().flat_map(|f| f.to_le_bytes()).collect();
        let mut buf = gst::Buffer::from_mut_slice(bytes);
        {
            let b = buf.get_mut().unwrap();
            b.set_pts(gst::ClockTime::from_nseconds((rel * 1e9) as u64));
            b.set_duration(gst::ClockTime::from_nseconds((BLOCK as u64) * 1_000_000_000 / 48_000));
        }
        let _ = parts.audio.push_buffer(buf);
        let _ = CHANNELS;
    }
}
