//! Dateien für den Schnitt (Mac: `Editor/Render/MediaPool.swift`, `MediaProbe`): Datei prüfen
//! (Bild, Tonspuren, Beginn und Länge) und Leser, die an jede Stelle springen und sonst
//! fortlaufend dekodieren. Bilder kommen wie bei den Live-Quellen auf die GPU (`upload`).

use crate::gpu::{Gpu, FORMAT};
use crate::upload::{FrameUploader, VIDEO_CAPS};
use anyhow::{anyhow, bail, Result};
use gstreamer as gst;
use gstreamer::prelude::*;
use gstreamer_app as gst_app;
use mc_model::edit::{ticks_down, AudioTrackInfo, MediaItem, MediaKind};
use parking_lot::Mutex;
use std::path::Path;
use std::sync::Arc;
use std::time::Duration;

/// (what the `image` crate is built to read here: PNG and JPEG)
pub const IMAGE_EXTENSIONS: [&str; 3] = ["png", "jpg", "jpeg"];

/// A path as it has to stand inside a quoted value of a pipeline description.
fn location(path: &Path) -> String {
    path.to_string_lossy().replace('\\', "\\\\").replace('"', "\\\"")
}

fn is_image(path: &Path) -> bool {
    path.extension().and_then(|e| e.to_str()).is_some_and(|e| IMAGE_EXTENSIONS.contains(&e.to_lowercase().as_str()))
}

#[derive(Default, Clone)]
struct StreamInfo {
    video: bool,
    /// The segment the stream's buffers are in (maps their timestamps to play time)
    segment: Option<gst::Segment>,
    first_pts: Option<f64>,
    width: u32,
    height: u32,
    fps: f64,
    title: Option<String>,
}

/// Eine Datei untersuchen: Art, Größe, Bildrate, Tonspuren, wo Bild und Ton beginnen.
pub fn probe(path: &Path) -> Result<MediaItem> {
    let name = path.file_stem().and_then(|s| s.to_str()).unwrap_or("").to_string();
    let path_str = path.to_string_lossy().to_string();
    if is_image(path) {
        let (w, h) = image::image_dimensions(path)?;
        let mut item = MediaItem::new(&name, MediaKind::Image, &path_str);
        item.width = w;
        item.height = h;
        return Ok(item);
    }
    let pipeline = gst::parse::launch(&format!("filesrc location=\"{}\" ! parsebin name=p", location(path)))?.downcast::<gst::Pipeline>().map_err(|_| anyhow!("keine Pipeline"))?;
    let streams: Arc<Mutex<Vec<Arc<Mutex<StreamInfo>>>>> = Arc::default();
    let parse = pipeline.by_name("p").unwrap();
    let weak = pipeline.downgrade();
    let s2 = streams.clone();
    parse.connect_pad_added(move |_, pad| {
        let Some(pipeline) = weak.upgrade() else { return };
        let caps = pad.current_caps().or_else(|| Some(pad.query_caps(None)));
        let st = caps.as_ref().and_then(|c| c.structure(0).map(|s| s.to_owned()));
        let cname = st.as_ref().map(|s| s.name().to_string()).unwrap_or_default();
        let info = Arc::new(Mutex::new(StreamInfo { video: cname.starts_with("video/"), ..Default::default() }));
        if let Some(s) = &st {
            let mut i = info.lock();
            i.width = s.get::<i32>("width").unwrap_or(0).max(0) as u32;
            i.height = s.get::<i32>("height").unwrap_or(0).max(0) as u32;
            if let Ok(f) = s.get::<gst::Fraction>("framerate") {
                i.fps = f.numer() as f64 / f.denom().max(1) as f64;
            }
        }
        if cname.starts_with("video/") || cname.starts_with("audio/") {
            s2.lock().push(info.clone());
        }
        let i2 = info.clone();
        pad.add_probe(gst::PadProbeType::BUFFER | gst::PadProbeType::EVENT_DOWNSTREAM, move |pad, probe| {
            match &probe.data {
                Some(gst::PadProbeData::Buffer(b)) => {
                    let mut i = i2.lock();
                    if i.first_pts.is_none() {
                        i.first_pts = b.pts().map(|p| play_time(i.segment.as_ref(), p));
                        // Jetzt stehen Größe und Bildrate sicher in den Caps.
                        if let Some(s) = pad.current_caps().and_then(|c| c.structure(0).map(|s| s.to_owned())) {
                            i.width = s.get::<i32>("width").unwrap_or(i.width as i32).max(0) as u32;
                            i.height = s.get::<i32>("height").unwrap_or(i.height as i32).max(0) as u32;
                            if let Ok(f) = s.get::<gst::Fraction>("framerate") {
                                if f.numer() > 0 {
                                    i.fps = f.numer() as f64 / f.denom().max(1) as f64;
                                }
                            }
                        }
                    }
                }
                Some(gst::PadProbeData::Event(e)) => {
                    if let gst::EventView::Segment(s) = e.view() {
                        i2.lock().segment = Some(s.segment().clone());
                    }
                    if let gst::EventView::Tag(t) = e.view() {
                        if let Some(title) = t.tag().get::<gst::tags::Title>() {
                            i2.lock().title = Some(title.get().to_string());
                        }
                    }
                }
                _ => {}
            }
            gst::PadProbeReturn::Ok
        });
        // Queue je Zweig: sonst blockiert der erste vorgerollte Fakesink den Demuxer.
        let queue = gst::ElementFactory::make("queue").build().unwrap();
        let sink = gst::ElementFactory::make("fakesink").property("sync", false).build().unwrap();
        let _ = pipeline.add_many([&queue, &sink]);
        let _ = queue.link(&sink);
        let _ = sink.sync_state_with_parent();
        let _ = queue.sync_state_with_parent();
        let _ = pad.link(&queue.static_pad("sink").unwrap());
    });
    pipeline.set_state(gst::State::Paused)?;
    let bus = pipeline.bus().unwrap();
    let mut error = None;
    for msg in bus.iter_timed(gst::ClockTime::from_seconds(10)) {
        match msg.view() {
            gst::MessageView::AsyncDone(_) => break,
            gst::MessageView::Error(e) => {
                error = Some(e.error().to_string());
                break;
            }
            _ => {}
        }
    }
    let duration = pipeline.query_duration::<gst::ClockTime>().map(|d| d.nseconds() as f64 / 1e9).unwrap_or(0.0);
    let _ = pipeline.set_state(gst::State::Null);
    if let Some(e) = error {
        bail!("{e}");
    }
    let streams: Vec<StreamInfo> = streams.lock().iter().map(|s| s.lock().clone()).collect();
    let video = streams.iter().find(|s| s.video);
    let audio: Vec<&StreamInfo> = streams.iter().filter(|s| !s.video).collect();
    if video.is_none() && audio.is_empty() {
        bail!("Weder Bild noch Ton");
    }
    // Fragmentierte Dateien (unsere Aufnahmen): Ende je Spur aus den Fragmenten
    let ends = fragment_ends(path);
    let end_of = |video: bool| -> f64 {
        ends.as_ref()
            .and_then(|e| e.iter().filter(|(v, _)| *v == video).map(|(_, t)| *t).reduce(f64::max))
            .unwrap_or(duration)
    };
    let mut item = MediaItem::new(&name, if video.is_some() { MediaKind::Movie } else { MediaKind::Audio }, &path_str);
    if let Some(v) = video {
        let start = v.first_pts.unwrap_or(0.0).max(0.0);
        item.width = v.width;
        item.height = v.height;
        item.frame_rate = if v.fps > 0.0 { v.fps } else { 30.0 };
        item.video_start = mc_model::edit::ticks(start);
        item.video_duration = ticks_down((end_of(true) - start).max(0.0));
    }
    if !audio.is_empty() {
        let start = audio.iter().filter_map(|a| a.first_pts).fold(f64::INFINITY, f64::min);
        let start = if start.is_finite() { start.max(0.0) } else { 0.0 };
        item.audio_start = mc_model::edit::ticks(start);
        item.audio_duration = ticks_down((end_of(false) - start).max(0.0));
        item.audio_tracks = audio
            .iter()
            .enumerate()
            .map(|(i, a)| AudioTrackInfo::new(i as i32, a.title.as_deref().unwrap_or(&format!("{} {}", mc_model::i18n::tr("Ton", "Audio"), i + 1))))
            .collect();
    }
    Ok(item)
}

/// Pipeline: Datei → parsebin → (Stream `want` der Art) → `tail` (mit appsink „sink“); der Rest ins Leere.
fn open(path: &Path, video: bool, want: usize, tail: &str) -> Result<(gst::Pipeline, gst_app::AppSink)> {
    prepare_decoders();
    let pipeline = gst::parse::launch(&format!("filesrc location=\"{}\" ! parsebin name=p", location(path)))?.downcast::<gst::Pipeline>().map_err(|_| anyhow!("keine Pipeline"))?;
    // Eingang selbst an die erste Queue legen: automatisch würde der noch unverbundene Eingang
    // hinter decodebin nach außen gelegt.
    let bin = gst::parse::bin_from_description(tail, false)?;
    let first = bin.by_name("in").ok_or_else(|| anyhow!("Queue „in“ fehlt"))?;
    bin.add_pad(&gst::GhostPad::with_target(&first.static_pad("sink").unwrap())?)?;
    let sink = bin.by_name("sink").unwrap().downcast::<gst_app::AppSink>().unwrap();
    if std::env::var_os("MC_MEDIA_DEBUG").is_some() {
        for p in bin.pads() {
            eprintln!("bin pad {} {:?} caps={}", p.name(), p.direction(), p.query_caps(None));
        }
    }
    pipeline.add(&bin)?;
    let parse = pipeline.by_name("p").unwrap();
    let weak = pipeline.downgrade();
    let count = Arc::new(Mutex::new(0usize));
    let bin_weak = bin.downgrade();
    parse.connect_pad_added(move |_, pad| {
        let Some(pipeline) = weak.upgrade() else { return };
        let caps = pad.current_caps().unwrap_or_else(|| pad.query_caps(None));
        let name = caps.structure(0).map(|s| s.name().to_string()).unwrap_or_default();
        let matches = if video { name.starts_with("video/") } else { name.starts_with("audio/") };
        if std::env::var_os("MC_MEDIA_DEBUG").is_some() {
            eprintln!("pad-added {} caps={name} matches={matches}", pad.name());
        }
        let mut n = count.lock();
        if matches && *n == want {
            *n += 1;
            if let Some(bin) = bin_weak.upgrade() {
                let r = pad.link(&bin.static_pad("sink").unwrap());
                if std::env::var_os("MC_MEDIA_DEBUG").is_some() {
                    eprintln!("link → {r:?}");
                }
                return;
            }
        }
        if matches {
            *n += 1;
        }
        let sink = gst::ElementFactory::make("fakesink").property("sync", false).property("async", false).build().unwrap();
        let _ = pipeline.add(&sink);
        let _ = sink.sync_state_with_parent();
        let _ = pad.link(&sink.static_pad("sink").unwrap());
    });
    pipeline.set_state(gst::State::Playing)?;
    // Erst springen, wenn die Pipeline läuft (das erste Bild/der erste Ton liegt im Appsink).
    let _ = pipeline.state(gst::ClockTime::from_seconds(5));
    Ok((pipeline, sink))
}

/// When a timestamp plays, in seconds: carried through the segment it belongs to. A track of a
/// file may begin later than its first timestamp says (an edit list with a gap in front – our
/// own recordings have one whenever picture and sound did not start in the same instant).
pub(crate) fn play_time(segment: Option<&gst::Segment>, pts: gst::ClockTime) -> f64 {
    let mapped = segment.and_then(|s| s.downcast_ref::<gst::ClockTime>()).and_then(|s| s.to_stream_time(pts));
    mapped.unwrap_or(pts).nseconds() as f64 / 1e9
}

fn pts(sample: &gst::Sample) -> f64 {
    sample.buffer().and_then(|b| b.pts()).map(|p| play_time(sample.segment(), p)).unwrap_or(0.0)
}

/// Liest Bilder einer Datei; springt bei Bedarf, sonst geht es fortlaufend weiter.
pub struct VideoReader {
    pipeline: gst::Pipeline,
    sink: gst_app::AppSink,
    copier: FrameUploader,
    /// Gezeigtes Bild: Zeit in der Datei (s) und Textur
    current: Option<(f64, Arc<wgpu::Texture>)>,
    pending: Option<gst::Sample>,
    eos: bool,
    /// Zeit der letzten Anfrage (zum Wiederverwenden durch den nächstpassenden Clip)
    pub position: f64,
}

impl Drop for VideoReader {
    fn drop(&mut self) {
        // Erst Bilder und Texturen freigeben, dann die Pipeline stoppen.
        self.pending = None;
        self.current = None;
        self.copier = FrameUploader::default();
        let _ = self.pipeline.set_state(gst::State::Null);
    }
}

impl VideoReader {
    pub fn open(path: &Path) -> Result<VideoReader> {
        let tail = format!("queue name=in max-size-buffers=4 ! decodebin ! videoconvert n-threads=2 ! {VIDEO_CAPS} ! appsink name=sink sync=false max-buffers=2 drop=false");
        let (pipeline, sink) = open(path, true, 0, &tail)?;
        Ok(VideoReader { pipeline, sink, copier: FrameUploader::default(), current: None, pending: None, eos: false, position: 0.0 })
    }

    fn seek(&mut self, t: f64) {
        let _ = self.pipeline.seek_simple(gst::SeekFlags::FLUSH | gst::SeekFlags::ACCURATE, gst::ClockTime::from_nseconds((t.max(0.0) * 1e9) as u64));
        self.current = None;
        self.pending = None;
        self.eos = false;
    }

    fn pull(&mut self) -> Option<gst::Sample> {
        if let Some(s) = self.pending.take() {
            return Some(s);
        }
        if self.eos {
            return None;
        }
        let s = self.sink.try_pull_sample(gst::ClockTime::from_seconds(3));
        if s.is_none() {
            self.eos = true;
        }
        s
    }

    /// Das Bild, das bei `t` (Sekunden in der Datei) zu sehen ist.
    pub fn frame_at(&mut self, gpu: &Gpu, t: f64) -> Option<Arc<wgpu::Texture>> {
        self.position = t;
        let jump = match &self.current {
            Some((p, _)) => t < *p - 0.002 || t > *p + 1.5,
            None => self.pending.is_none() && !self.eos && t > 0.5,
        };
        if jump {
            self.seek(t);
        }
        let mut chosen: Option<gst::Sample> = None;
        while let Some(s) = self.pull() {
            if pts(&s) <= t + 0.002 || (chosen.is_none() && self.current.is_none()) {
                chosen = Some(s);
                // Nach dem Springen liegt das erste Bild evtl. hinter t: dann zeigt es sich trotzdem.
                if self.current.is_none() && pts(chosen.as_ref().unwrap()) > t + 0.002 {
                    break;
                }
            } else {
                self.pending = Some(s);
                break;
            }
        }
        if let Some(s) = chosen {
            if let Ok(tex) = self.copier.upload(gpu, &s) {
                self.current = Some((pts(&s), tex));
            }
        }
        self.current.as_ref().map(|(_, t)| t.clone())
    }
}

/// Liest eine Tonspur (48 kHz Stereo float) an beliebiger Stelle.
pub struct AudioReader {
    pipeline: gst::Pipeline,
    sink: gst_app::AppSink,
    buf: Vec<f32>,
    /// Sampleindex (in der Datei) des ersten Werts in `buf`; None nach einem Sprung
    buf_start: Option<i64>,
    eos: bool,
    pub position: i64,
}

impl Drop for AudioReader {
    fn drop(&mut self) {
        let _ = self.pipeline.set_state(gst::State::Null);
    }
}

impl AudioReader {
    pub fn open(path: &Path, track: usize) -> Result<AudioReader> {
        let tail = "queue name=in max-size-buffers=8 ! decodebin ! audioconvert ! audioresample ! audio/x-raw,format=F32LE,rate=48000,channels=2,layout=interleaved ! appsink name=sink sync=false max-buffers=8 drop=false";
        let (pipeline, sink) = open(path, false, track, tail)?;
        Ok(AudioReader { pipeline, sink, buf: Vec::new(), buf_start: Some(0), eos: false, position: 0 })
    }

    fn buf_end(&self) -> Option<i64> {
        self.buf_start.map(|s| s + (self.buf.len() / 2) as i64)
    }

    /// `n` Stereo-Frames ab Sampleindex `start` (in der Datei); Fehlendes ist still.
    pub fn read(&mut self, start: i64, n: usize) -> Vec<f32> {
        self.position = start + n as i64;
        let end = start + n as i64;
        let need_seek = match (self.buf_start, self.buf_end()) {
            (Some(s), Some(e)) => start < s || start > e + 48_000,
            _ => false,
        };
        if need_seek {
            let _ = self.pipeline.seek_simple(gst::SeekFlags::FLUSH | gst::SeekFlags::ACCURATE, gst::ClockTime::from_nseconds((start.max(0) as f64 / 48_000.0 * 1e9) as u64));
            self.buf.clear();
            self.buf_start = None;
            self.eos = false;
        }
        while !self.eos && self.buf_end().is_none_or(|e| e < end) {
            let Some(s) = self.sink.try_pull_sample(gst::ClockTime::from_seconds(3)) else {
                self.eos = true;
                break;
            };
            let Some(b) = s.buffer() else { continue };
            let Ok(map) = b.map_readable() else { continue };
            let data: &[f32] = unsafe { std::slice::from_raw_parts(map.as_ptr() as *const f32, map.size() / 4) };
            let pos = (pts(&s) * 48_000.0).round() as i64;
            match self.buf_end() {
                None => {
                    self.buf_start = Some(pos);
                    self.buf.extend_from_slice(data);
                }
                Some(e) => {
                    // Kleine Abweichungen der Zeitstempel überspringen; Lücken mit Stille füllen
                    if pos > e + 480 {
                        self.buf.resize(self.buf.len() + 2 * (pos - e) as usize, 0.0);
                    }
                    self.buf.extend_from_slice(data);
                }
            }
            // Speicher klein halten: alles vor `start` weg (etwas Rest für kleine Rücksprünge)
            if let Some(s0) = self.buf_start {
                // (no more than is there: moved further than that, the start would name a place
                // ahead of what is decoded next, and the reader would hand out earlier sound for
                // every later place until its next seek)
                let drop = ((start - 4800 - s0).max(0) as usize).min(self.buf.len() / 2);
                if drop > 48_000 {
                    self.buf.drain(..2 * drop);
                    self.buf_start = Some(s0 + drop as i64);
                }
            }
        }
        let mut out = vec![0f32; 2 * n];
        if let Some(s0) = self.buf_start {
            for i in 0..n as i64 {
                let k = start + i - s0;
                if k >= 0 && (k as usize) < self.buf.len() / 2 {
                    out[2 * i as usize] = self.buf[2 * k as usize];
                    out[2 * i as usize + 1] = self.buf[2 * k as usize + 1];
                }
            }
        }
        out
    }
}

/// Standbild als Textur.
pub fn load_image(gpu: &Gpu, path: &Path) -> Result<Arc<wgpu::Texture>> {
    let mut img = image::open(path)?.to_rgba8();
    // No texture is larger than the graphics card allows. Asked for one (a very long screenshot),
    // wgpu ends the thread that asked – the one that draws the edit.
    let limit = gpu.device.limits().max_texture_dimension_2d.max(1);
    if img.width() > limit || img.height() > limit {
        let scale = limit as f64 / img.width().max(img.height()) as f64;
        let fit = |side: u32| ((side as f64 * scale) as u32).clamp(1, limit);
        img = image::imageops::resize(&img, fit(img.width()), fit(img.height()), image::imageops::FilterType::Triangle);
    }
    anyhow::ensure!(img.width() > 0 && img.height() > 0, "the picture is empty");
    Ok(Arc::new(upload_rgba(gpu, img.width(), img.height(), img.as_raw())))
}

pub fn upload_rgba(gpu: &Gpu, w: u32, h: u32, pixels: &[u8]) -> wgpu::Texture {
    let t = gpu.device.create_texture(&wgpu::TextureDescriptor {
        label: Some("still"),
        size: wgpu::Extent3d { width: w, height: h, depth_or_array_layers: 1 },
        mip_level_count: 1,
        sample_count: 1,
        dimension: wgpu::TextureDimension::D2,
        format: FORMAT,
        usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST,
        view_formats: &[],
    });
    gpu.queue.write_texture(
        wgpu::TexelCopyTextureInfo { texture: &t, mip_level: 0, origin: wgpu::Origin3d::ZERO, aspect: wgpu::TextureAspect::All },
        pixels,
        wgpu::TexelCopyBufferLayout { offset: 0, bytes_per_row: Some(4 * w), rows_per_image: Some(h) },
        wgpu::Extent3d { width: w, height: h, depth_or_array_layers: 1 },
    );
    t
}

/// Wartezeit für Lesefehler-Wiederholung (Datei gerade gesperrt usw.)
pub const RETRY: Duration = Duration::from_secs(2);

impl AudioReader {
    /// Busmeldungen ausgeben (Diagnose).
    pub fn debug_bus(&self) {
        let bus = self.pipeline.bus().unwrap();
        while let Some(m) = bus.pop() {
            match m.view() {
                gst::MessageView::Error(e) => eprintln!("Fehler: {} ({:?})", e.error(), e.debug()),
                gst::MessageView::Warning(e) => eprintln!("Warnung: {} ({:?})", e.error(), e.debug()),
                gst::MessageView::StateChanged(s) if s.src().is_some_and(|x| x == &self.pipeline) => eprintln!("Zustand: {:?} → {:?}", s.old(), s.current()),
                _ => {}
            }
        }
    }
}

/// Decoders are chosen by GStreamer: the graphics card's (VA-API, NVDEC) where there is one.
/// `MULTICORDER_SOFTWARE_DECODE=1` takes them out of the running, should a driver misbehave.
pub fn prepare_decoders() {
    static ONCE: std::sync::Once = std::sync::Once::new();
    ONCE.call_once(|| {
        if std::env::var_os("MULTICORDER_SOFTWARE_DECODE").is_none() {
            return;
        }
        let registry = gst::Registry::get();
        for feature in registry.features(gst::ElementFactory::static_type()) {
            let Ok(factory) = feature.clone().downcast::<gst::ElementFactory>() else { continue };
            let klass = factory.klass();
            if klass.contains("Decoder") && klass.contains("Video") && klass.contains("Hardware") {
                feature.set_rank(gst::Rank::NONE);
            }
        }
    });
}

/// Kleine Vorschaubilder (RGBA, Höhe `height`) zu den Zeiten `times` (Sekunden in der Datei).
/// Springt jeweils zum nächsten Schlüsselbild – schnell und für Filmstreifen genau genug.
pub fn thumbnails(path: &Path, times: &[f64], height: u32) -> Result<Vec<(f64, u32, u32, Vec<u8>)>> {
    prepare_decoders();
    let tail = format!("queue name=in ! decodebin ! videoconvert ! videoscale ! video/x-raw,format=RGBA,height={height},pixel-aspect-ratio=1/1 ! appsink name=sink sync=false max-buffers=1 drop=false");
    let pipeline = gst::parse::launch(&format!("filesrc location=\"{}\" ! parsebin name=p", location(path)))?.downcast::<gst::Pipeline>().map_err(|_| anyhow!("keine Pipeline"))?;
    let bin = gst::parse::bin_from_description(&tail, false)?;
    let first = bin.by_name("in").unwrap();
    bin.add_pad(&gst::GhostPad::with_target(&first.static_pad("sink").unwrap())?)?;
    let sink = bin.by_name("sink").unwrap().downcast::<gst_app::AppSink>().unwrap();
    pipeline.add(&bin)?;
    let weak = pipeline.downgrade();
    let linked = Arc::new(Mutex::new(false));
    let bin_weak = bin.downgrade();
    pipeline.by_name("p").unwrap().connect_pad_added(move |_, pad| {
        let Some(pipeline) = weak.upgrade() else { return };
        let caps = pad.current_caps().unwrap_or_else(|| pad.query_caps(None));
        let video = caps.structure(0).is_some_and(|s| s.name().starts_with("video/"));
        let mut l = linked.lock();
        if video && !*l {
            *l = true;
            if let Some(bin) = bin_weak.upgrade() {
                let _ = pad.link(&bin.static_pad("sink").unwrap());
                return;
            }
        }
        let sink = gst::ElementFactory::make("fakesink").property("sync", false).property("async", false).build().unwrap();
        let _ = pipeline.add(&sink);
        let _ = sink.sync_state_with_parent();
        let _ = pad.link(&sink.static_pad("sink").unwrap());
    });
    // Wie der Bildleser: laufen lassen (der Appsink bremst), springen, ein Bild ziehen.
    pipeline.set_state(gst::State::Playing)?;
    let _ = pipeline.state(gst::ClockTime::from_seconds(5));
    let mut out = Vec::new();
    for &t in times {
        let _ = pipeline.seek_simple(gst::SeekFlags::FLUSH | gst::SeekFlags::KEY_UNIT | gst::SeekFlags::SNAP_BEFORE, gst::ClockTime::from_nseconds((t.max(0.0) * 1e9) as u64));
        let Some(s) = sink.try_pull_sample(gst::ClockTime::from_seconds(3)) else { continue };
        let (Some(b), Some(caps)) = (s.buffer(), s.caps()) else { continue };
        let st = caps.structure(0).unwrap();
        let (w, h) = (st.get::<i32>("width").unwrap_or(0) as u32, st.get::<i32>("height").unwrap_or(0) as u32);
        let Ok(map) = b.map_readable() else { continue };
        // Zeilen können aufgefüllt sein
        let stride = (map.size() as u32 / h.max(1)).max(4 * w);
        let mut px = Vec::with_capacity((4 * w * h) as usize);
        for y in 0..h {
            let row = (y * stride) as usize;
            px.extend_from_slice(&map[row..row + (4 * w) as usize]);
        }
        out.push((t, w, h, px));
    }
    let _ = pipeline.set_state(gst::State::Null);
    Ok(out)
}

/// Spitzenpegel einer Tonspur je 10 ms (0–1), für die Wellenform.
pub fn waveform(path: &Path, track: usize) -> Result<Vec<f32>> {
    prepare_decoders();
    let tail = "queue name=in max-size-buffers=0 max-size-time=0 max-size-bytes=0 ! decodebin ! audioconvert ! audioresample ! audio/x-raw,format=F32LE,rate=8000,channels=1 ! appsink name=sink sync=false max-buffers=64 drop=false";
    let (pipeline, sink) = open(path, false, track, tail)?;
    let mut peaks = Vec::new();
    let mut acc = 0f32;
    let mut n = 0;
    while let Some(s) = sink.try_pull_sample(gst::ClockTime::from_seconds(5)) {
        let Some(b) = s.buffer() else { continue };
        let Ok(map) = b.map_readable() else { continue };
        let data: &[f32] = unsafe { std::slice::from_raw_parts(map.as_ptr() as *const f32, map.size() / 4) };
        for v in data {
            acc = acc.max(v.abs());
            n += 1;
            if n == 80 {
                peaks.push(acc.min(1.0));
                acc = 0.0;
                n = 0;
            }
        }
    }
    let _ = pipeline.set_state(gst::State::Null);
    Ok(peaks)
}

/// Ende jeder Spur einer fragmentierten MP4/MOV-Datei aus den Fragment-Köpfen (`moof`): GStreamer
/// meldet bei solchen Dateien nur die Länge des ersten Fragments. Liefert je Spur
/// (ist Video, Ende in Sekunden); None, wenn die Datei nicht fragmentiert ist.
pub fn fragment_ends(path: &Path) -> Option<Vec<(bool, f64)>> {
    use std::collections::HashMap;
    use std::io::{Read, Seek, SeekFrom};
    fn be32(b: &[u8], o: usize) -> u64 {
        u32::from_be_bytes([b[o], b[o + 1], b[o + 2], b[o + 3]]) as u64
    }
    fn be64(b: &[u8], o: usize) -> u64 {
        u64::from_be_bytes(b[o..o + 8].try_into().unwrap())
    }
    // Kindboxen einer Box: (Typ, Inhalt)
    fn children(b: &[u8]) -> Vec<([u8; 4], &[u8])> {
        let mut out = Vec::new();
        let mut o = 0usize;
        while o + 8 <= b.len() {
            let mut size = be32(b, o) as usize;
            let kind = [b[o + 4], b[o + 5], b[o + 6], b[o + 7]];
            let mut head = 8;
            if size == 1 && o + 16 <= b.len() {
                size = be64(b, o + 8) as usize;
                head = 16;
            } else if size == 0 {
                size = b.len() - o;
            }
            // (`size` is whatever the file says, up to 2^64: compared without adding to it)
            if size < head || size > b.len() - o {
                break;
            }
            out.push((kind, &b[o + head..o + size]));
            o += size;
        }
        out
    }
    let mut f = std::fs::File::open(path).ok()?;
    let len = f.metadata().ok()?.len();
    // track_id → (Video?, Zeitskala, Standard-Dauer, Ende in Ticks)
    let mut tracks: HashMap<u32, (bool, u64, u64, u64)> = HashMap::new();
    let mut fragmented = false;
    let mut pos = 0u64;
    while pos + 8 <= len {
        f.seek(SeekFrom::Start(pos)).ok()?;
        let mut h = [0u8; 16];
        f.read_exact(&mut h[..8]).ok()?;
        let mut size = be32(&h, 0);
        let kind = [h[4], h[5], h[6], h[7]];
        let mut head = 8u64;
        if size == 1 {
            f.read_exact(&mut h[8..16]).ok()?;
            size = be64(&h, 8);
            head = 16;
        } else if size == 0 {
            size = len - pos;
        }
        // A box is no larger than what is left of the file (a file being cut off ends here; a
        // made-up size would otherwise wrap `pos` around, or ask for all the memory there is)
        if size < head || size > len - pos {
            break;
        }
        if &kind == b"moov" || &kind == b"moof" {
            // (the tables of a real film stay far below this)
            if size - head > 512 * 1024 * 1024 {
                break;
            }
            let mut body = vec![0u8; (size - head) as usize];
            f.read_exact(&mut body).ok()?;
            if &kind == b"moov" {
                for (k, b) in children(&body) {
                    if &k == b"trak" {
                        let (mut id, mut video, mut scale) = (0u32, false, 0u64);
                        for (k2, b2) in children(b) {
                            if &k2 == b"tkhd" && b2.len() >= 24 {
                                id = if b2[0] == 1 { be32(b2, 20) as u32 } else { be32(b2, 12) as u32 };
                            }
                            if &k2 == b"mdia" {
                                for (k3, b3) in children(b2) {
                                    if &k3 == b"mdhd" && b3.len() >= 24 {
                                        scale = if b3[0] == 1 { be32(b3, 20) } else { be32(b3, 12) };
                                    }
                                    if &k3 == b"hdlr" && b3.len() >= 12 {
                                        video = &b3[8..12] == b"vide";
                                    }
                                }
                            }
                        }
                        let e = tracks.entry(id).or_insert((video, scale, 0, 0));
                        e.0 = video;
                        e.1 = scale;
                    }
                    if &k == b"mvex" {
                        for (k2, b2) in children(b) {
                            if &k2 == b"trex" && b2.len() >= 16 {
                                let id = be32(b2, 4) as u32;
                                let e = tracks.entry(id).or_insert((false, 0, 0, 0));
                                e.2 = be32(b2, 12);
                            }
                        }
                    }
                }
            } else {
                fragmented = true;
                for (k, traf) in children(&body) {
                    if &k != b"traf" {
                        continue;
                    }
                    let (mut id, mut default_dur, mut base, mut total) = (0u32, None, 0u64, 0u64);
                    for (k2, b2) in children(traf) {
                        if &k2 == b"tfhd" && b2.len() >= 8 {
                            let flags = be32(b2, 0) & 0xFF_FFFF;
                            id = be32(b2, 4) as u32;
                            let mut o = 8;
                            if flags & 0x01 != 0 {
                                o += 8;
                            }
                            if flags & 0x02 != 0 {
                                o += 4;
                            }
                            if flags & 0x08 != 0 && b2.len() >= o + 4 {
                                default_dur = Some(be32(b2, o));
                            }
                        }
                        if &k2 == b"tfdt" && b2.len() >= 8 {
                            base = if b2[0] == 1 && b2.len() >= 12 { be64(b2, 4) } else { be32(b2, 4) };
                        }
                    }
                    let fallback = default_dur.unwrap_or_else(|| tracks.get(&id).map(|t| t.2).unwrap_or(0));
                    for (k2, b2) in children(traf) {
                        if &k2 != b"trun" || b2.len() < 8 {
                            continue;
                        }
                        let flags = be32(b2, 0) & 0xFF_FFFF;
                        let count = be32(b2, 4) as usize;
                        let mut o = 8;
                        if flags & 0x01 != 0 {
                            o += 4;
                        }
                        if flags & 0x04 != 0 {
                            o += 4;
                        }
                        let per = [0x100u64, 0x200, 0x400, 0x800].iter().filter(|b| flags & **b != 0).count() * 4;
                        if flags & 0x100 == 0 {
                            // every sample as long as the default: no need to walk a count the file made up
                            total = total.saturating_add(fallback.saturating_mul(count as u64));
                            continue;
                        }
                        for _ in 0..count {
                            if b2.len() < o + 4 {
                                break;
                            }
                            total = total.saturating_add(be32(b2, o));
                            o += per;
                        }
                    }
                    let e = tracks.entry(id).or_insert((false, 0, 0, 0));
                    e.3 = e.3.max(base.saturating_add(total));
                }
            }
        }
        pos += size;
    }
    if !fragmented {
        return None;
    }
    Some(tracks.values().filter(|t| t.1 > 0 && t.3 > 0).map(|t| (t.0, t.3 as f64 / t.1 as f64)).collect())
}
