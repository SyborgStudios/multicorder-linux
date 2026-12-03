//! File output (Mac: `Engine/Recording/FileRecorderSink.swift`).
//!
//! `appsrc` (RGBA program picture) → the machine's best H.264/HEVC encoder → muxer, plus one
//! `appsrc` (F32 48 kHz stereo) per audio track → AAC or PCM. MP4/M4A: `mp4mux`, MOV: `qtmux`, both
//! writing fragments every 5 s (a crash costs the last seconds at most); WAV: `wavenc`.

use crate::audio_timeline::CHANNELS;
use crate::compositor::{readback, readback_start, PendingReadback, ReadbackPool};
use crate::encode::{self, RateControl};
use crate::gpu::Gpu;
use crate::output::{Sink, BLOCK};
use crate::session::RecordingSession;
use anyhow::{anyhow, bail, Result};
use gstreamer as gst;
use gstreamer::prelude::*;
use gstreamer_app as gst_app;
use mc_model::settings::{AudioCodec, AudioTracks, FileRecorderSettings};
use parking_lot::Mutex;
use std::path::PathBuf;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::mpsc::{sync_channel, SyncSender};
use std::sync::{Arc, OnceLock};
use uuid::Uuid;

#[derive(Clone, Debug)]
pub struct RecordingResult {
    pub output: Uuid,
    pub output_name: String,
    pub path: PathBuf,
    pub duration: f64,
    pub bytes: u64,
    pub dropped_frames: u64,
    /// Pictures written into the file (0 for a file without a picture)
    pub video_frames: u64,
    pub error: Option<String>,
    /// Gemeinsam für alle Dateien einer Aufnahme
    pub take_id: Option<Uuid>,
    /// Je Tonspur der Datei: die Eingänge, die darin gemischt sind
    pub audio_track_sources: Vec<Vec<Uuid>>,
    /// Je Tonspur: spielt sie im Schnitt (getrennte Spuren neben der Mischung nicht)
    pub audio_track_enabled: Vec<bool>,
    /// Seconds into the take where the file begins: 0, or later for an output that joined the
    /// take while it was running (the edit puts the file there).
    pub take_offset: f64,
    /// Seconds of the take the file was open for. 0 when it began and ended at the same moment
    /// of the take – begun during a pause and replaced or stopped before the take went on.
    pub open_for: f64,
}

impl RecordingResult {
    /// Was the file open for no time of the take at all, and holds nothing? It is no recording
    /// then, only what an empty container leaves behind (a few hundred bytes no player opens).
    pub fn holds_nothing(&self) -> bool {
        self.error.is_none() && self.open_for < 0.05 && self.duration <= 0.0 && self.video_frames == 0
    }
}

/// The sound tracks of a file: None = the mix, Some(id) = an input's own track. No inputs: none.
pub fn track_ids(tracks: AudioTracks, stems: &[Uuid]) -> Vec<Option<Uuid>> {
    if stems.is_empty() {
        return Vec::new();
    }
    let separate = stems.iter().map(|id| Some(*id));
    match tracks {
        AudioTracks::Mix => vec![None],
        AudioTracks::Separate => separate.collect(),
        AudioTracks::MixAndSeparate => std::iter::once(None).chain(separate).collect(),
    }
}

pub struct FileSink {
    pub output: Uuid,
    pub output_name: String,
    pub path: PathBuf,
    /// The size of its picture (None: a file without one)
    size: Option<(u32, u32)>,
    pipeline: gst::Pipeline,
    video: Option<gst_app::AppSrc>,
    /// Tonspuren: None = Mix, Some(id) = getrennte Spur eines Eingangs
    audio: Vec<(Option<Uuid>, gst_app::AppSrc)>,
    /// Alle Eingänge des Mischpults (in der Mischung)
    stems: Vec<Uuid>,
    session: Arc<RecordingSession>,
    last_video: Mutex<Option<u64>>,
    dropped: Arc<AtomicU64>,
    frames: Arc<AtomicU64>,
    /// Pictures on their way from the graphics card to the encoder: the writer thread waits for
    /// them, so that the output's own pace does not hang on the graphics card. `None` after `finish`.
    pending: Mutex<Option<SyncSender<(PendingReadback, u64)>>>,
    writer: Mutex<Option<std::thread::JoinHandle<()>>>,
    pool: Arc<ReadbackPool>,
    error: Mutex<Option<String>>,
    max_time: Mutex<f64>,
    /// Take time at which the file begins (later than 0 when its output joined the take)
    start_time: Mutex<f64>,
    /// Take time after which nothing more is written (the output goes on in a new file)
    end_time: Mutex<Option<f64>>,
}

/// Pictures that may be on their way at once (8 MB each at 1080p); if the writer does not keep
/// up, one is left out.
const PENDING_PICTURES: usize = 4;

/// `MULTICORDER_SYNC_READBACK=1`: wait for the graphics card in the output's own thread, as
/// before – to compare.
fn sync_readback() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| std::env::var_os("MULTICORDER_SYNC_READBACK").is_some())
}

/// The writer of a file's pictures: waits for each one to come back from the graphics card and
/// gives it to the encoder, in the order they were drawn.
fn start_writer(src: gst_app::AppSrc, pool: Arc<ReadbackPool>, dropped: Arc<AtomicU64>, frames: Arc<AtomicU64>) -> (SyncSender<(PendingReadback, u64)>, Option<std::thread::JoinHandle<()>>) {
    let (tx, rx) = sync_channel::<(PendingReadback, u64)>(PENDING_PICTURES);
    let handle = std::thread::Builder::new()
        .name("file-writer".into())
        .spawn(move || {
            let timing = crate::timing::enabled();
            let (mut n, mut waited, mut pushed, mut failed) = (0u32, 0f64, 0f64, 0u32);
            while let Ok((pending, pts)) = rx.recv() {
                let begin = std::time::Instant::now();
                let pixels = pending.finish(&pool);
                let back = std::time::Instant::now();
                match pixels {
                    Some(pixels) => {
                        let mut buf = gst::Buffer::from_mut_slice(pixels);
                        buf.get_mut().unwrap().set_pts(gst::ClockTime::from_nseconds(pts));
                        if src.push_buffer(buf).is_err() {
                            dropped.fetch_add(1, Ordering::Relaxed);
                        } else {
                            frames.fetch_add(1, Ordering::Relaxed);
                        }
                    }
                    None => {
                        failed += 1;
                        dropped.fetch_add(1, Ordering::Relaxed);
                    }
                }
                if timing {
                    n += 1;
                    waited += (back - begin).as_secs_f64();
                    pushed += back.elapsed().as_secs_f64();
                    if n == 150 {
                        eprintln!("timing file writer: waited {:.1} ms for the graphics card, {:.1} ms to hand over, {failed} of 150 without a picture", waited / 150.0 * 1e3, pushed / 150.0 * 1e3);
                        (n, waited, pushed, failed) = (0, 0.0, 0.0, 0);
                    }
                }
            }
        })
        .ok();
    (tx, handle)
}

impl FileSink {
    /// `stems`: Eingänge in Mischpult-Reihenfolge mit Spurnamen.
    pub fn new(
        output: Uuid,
        output_name: &str,
        path: PathBuf,
        settings: &FileRecorderSettings,
        size: Option<(u32, u32)>,
        stems: &[(Uuid, String)],
        session: Arc<RecordingSession>,
    ) -> Result<FileSink> {
        let ext = path.extension().and_then(|e| e.to_str()).unwrap_or("").to_lowercase();
        let tracks: Vec<(Option<Uuid>, String)> = match settings.audio_tracks {
            AudioTracks::Mix => vec![(None, "Mix".into())],
            AudioTracks::Separate => stems.iter().map(|(id, n)| (Some(*id), n.clone())).collect(),
            AudioTracks::MixAndSeparate => {
                let mut v = vec![(None, "Mix".to_string())];
                v.extend(stems.iter().map(|(id, n)| (Some(*id), n.clone())));
                v
            }
        };
        let tracks = if stems.is_empty() { Vec::new() } else { tracks };
        let mut desc = String::new();
        let pcm = settings.audio_codec == AudioCodec::Pcm;
        let muxer = match ext.as_str() {
            "wav" => "wavenc name=mux".to_string(),
            other => encode::recording_muxer(other == "mov").ok_or_else(|| anyhow!("No MP4 muxer installed (gst-plugins-good)"))?,
        };
        let fps = settings.frame_rate.max(1);
        if let Some((w, h)) = size {
            let enc = encode::video_encoder(settings.video_codec).ok_or_else(|| anyhow!("Kein Video-Encoder für {:?} gefunden", settings.video_codec))?;
            let to_enc = encode::to_encoder(enc);
            let parse = encode::parser(settings.video_codec);
            desc += &format!(
                "appsrc name=v format=time is-live=false do-timestamp=false block=false max-bytes=200000000 \
                   caps=video/x-raw,format=RGBA,width={w},height={h},framerate={fps}/1,colorimetry=sRGB \
                 ! queue max-size-time=3000000000 max-size-buffers=0 max-size-bytes=0 ! {to_enc} ! {enc} name=enc ! {parse} ! queue ! mux. "
            );
        }
        for (i, _) in tracks.iter().enumerate() {
            let enc = if pcm {
                "audioconvert ! audio/x-raw,format=S24LE".to_string()
            } else {
                let aac = encode::aac_encoder().ok_or_else(|| anyhow!("Kein AAC-Encoder"))?;
                format!("audioconvert ! {aac} name=aenc{i} ! aacparse")
            };
            desc += &format!(
                "appsrc name=a{i} format=time is-live=false do-timestamp=false block=false max-bytes=50000000 \
                   caps=audio/x-raw,format=F32LE,rate=48000,channels=2,layout=interleaved,channel-mask=(bitmask)0x3 \
                 ! queue max-size-time=3000000000 max-size-buffers=0 max-size-bytes=0 ! {enc} ! queue ! mux. "
            );
        }
        if size.is_none() && tracks.is_empty() {
            bail!("Nichts aufzunehmen");
        }
        desc += &format!("{muxer} ! filesink name=file async=false");
        let pipeline = gst::parse::launch(&desc)?.downcast::<gst::Pipeline>().map_err(|_| anyhow!("keine Pipeline"))?;
        // Set here rather than in the description: file names may hold quotes and spaces.
        pipeline.by_name("file").unwrap().set_property("location", path.to_string_lossy().as_ref());
        if let Some(enc) = pipeline.by_name("enc") {
            encode::configure_video(&enc, settings.video_bitrate(), 2 * fps as u64, RateControl::Variable);
            encode::keep_timestamps(&enc);
        }
        for i in 0..tracks.len() {
            if let Some(a) = pipeline.by_name(&format!("aenc{i}")) {
                encode::configure_aac(&a, 256_000);
            }
        }
        let video = pipeline.by_name("v").map(|e| e.downcast::<gst_app::AppSrc>().unwrap());
        let audio = tracks
            .iter()
            .enumerate()
            .map(|(i, (id, name))| {
                let src = pipeline.by_name(&format!("a{i}")).unwrap().downcast::<gst_app::AppSrc>().unwrap();
                // Spurname als Titel-Tag (MOV übernimmt ihn)
                let mut tags = gst::TagList::new();
                tags.get_mut().unwrap().add::<gst::tags::Title>(&name.as_str(), gst::TagMergeMode::Replace);
                let pad = src.static_pad("src").unwrap();
                let _ = pad.store_sticky_event(&gst::event::Tag::new(tags));
                (*id, src)
            })
            .collect();
        pipeline.set_state(gst::State::Playing)?;
        let dropped = Arc::new(AtomicU64::new(0));
        let frames = Arc::new(AtomicU64::new(0));
        let pool = Arc::new(ReadbackPool::default());
        let (pending, writer) = match &video {
            Some(src) if !sync_readback() => {
                let (tx, handle) = start_writer(src.clone(), pool.clone(), dropped.clone(), frames.clone());
                // no thread to be had: read back in the output's thread after all
                (handle.is_some().then_some(tx), handle)
            }
            _ => (None, None),
        };
        Ok(FileSink {
            output,
            output_name: output_name.to_string(),
            path,
            size,
            pipeline,
            video,
            audio,
            stems: stems.iter().map(|(id, _)| *id).collect(),
            session,
            last_video: Mutex::new(None),
            dropped,
            frames,
            pending: Mutex::new(pending),
            writer: Mutex::new(writer),
            pool,
            error: Mutex::new(None),
            max_time: Mutex::new(0.0),
            start_time: Mutex::new(0.0),
            end_time: Mutex::new(None),
        })
    }

    /// The file begins `offset` seconds into the take: that is its time 0, nothing empty before
    /// it. Set before the file is attached to its output.
    pub fn begin_at(&self, offset: f64) {
        *self.start_time.lock() = offset.max(0.0);
    }

    /// Takes nothing after `time` (seconds into the take) – there its output goes on in a new
    /// file, so that the two meet exactly. Sound up to then still arrives a moment later.
    pub fn end_at(&self, time: f64) {
        *self.end_time.lock() = Some(time);
    }

    pub fn has_video(&self) -> bool {
        self.video.is_some()
    }

    /// Is the file made for just what its output delivers now – a picture of this size (or none)
    /// and these sound tracks? Its tracks are fixed when it is made. Fed a picture of another
    /// size it would hold scrambled or standing pictures; and a track that gets nothing any more
    /// holds up all the others (the muxer waits for it and writes nothing, while what arrives
    /// piles up in memory).
    pub fn fits(&self, size: Option<(u32, u32)>, tracks: &[Option<Uuid>]) -> bool {
        self.size == size && self.audio.iter().map(|(id, _)| *id).eq(tracks.iter().copied())
    }

    /// What went wrong while writing (a full disk, an encoder that gave up), as soon as it is
    /// known. The file takes nothing more from then on.
    pub fn error(&self) -> Option<String> {
        self.check_bus();
        self.error.lock().clone()
    }

    pub fn has_audio(&self) -> bool {
        !self.audio.is_empty()
    }

    /// Seconds into the take at which the file begins.
    pub fn take_offset(&self) -> f64 {
        *self.start_time.lock()
    }

    fn note_time(&self, t: f64) {
        let mut m = self.max_time.lock();
        if t > *m {
            *m = t;
        }
    }

    /// Alle Spuren beenden und warten, bis die Datei abgeschlossen ist.
    pub fn finish(&self) -> RecordingResult {
        // First the pictures that are still on their way, then the end of the track
        drop(self.pending.lock().take());
        if let Some(w) = self.writer.lock().take() {
            let _ = w.join();
        }
        if let Some(v) = &self.video {
            let _ = v.end_of_stream();
        }
        for (_, a) in &self.audio {
            let _ = a.end_of_stream();
        }
        let bus = self.pipeline.bus().unwrap();
        // (a file that broke off may never come to its end: the others are not kept waiting for it)
        let patience = if self.error.lock().is_some() { 2 } else { 15 };
        let msg = bus.timed_pop_filtered(gst::ClockTime::from_seconds(patience), &[gst::MessageType::Eos, gst::MessageType::Error]);
        if let Some(m) = msg {
            if let gst::MessageView::Error(e) = m.view() {
                // (the first error says what happened; later ones follow from it)
                self.error.lock().get_or_insert_with(|| e.error().to_string());
            }
        } else {
            // (an error met while recording says more than that the file then did not close)
            self.error.lock().get_or_insert_with(|| mc_model::i18n::tr("Die Datei wurde nicht rechtzeitig abgeschlossen.", "The file was not finished in time.").to_string());
        }
        let _ = self.pipeline.set_state(gst::State::Null);
        // Where the file ended on the take's clock: where its output went on in another file, or
        // where the take stopped
        let take_end = self.session.stop_time().map(|t| self.session.elapsed(t));
        let end = match (*self.end_time.lock(), take_end) {
            (Some(replaced), Some(stopped)) => replaced.min(stopped),
            (replaced, stopped) => replaced.or(stopped).unwrap_or(f64::INFINITY),
        };
        RecordingResult {
            output: self.output,
            output_name: self.output_name.clone(),
            path: self.path.clone(),
            duration: *self.max_time.lock(),
            bytes: std::fs::metadata(&self.path).map(|m| m.len()).unwrap_or(0),
            dropped_frames: self.dropped.load(Ordering::Relaxed),
            video_frames: self.frames.load(Ordering::Relaxed),
            error: self.error.lock().clone(),
            take_id: Some(self.session.take_id),
            audio_track_sources: self.audio.iter().map(|(id, _)| match id {
                Some(id) => vec![*id],
                None => self.stems.clone(),
            }).collect(),
            audio_track_enabled: {
                let has_mix = self.audio.iter().any(|(id, _)| id.is_none());
                self.audio.iter().map(|(id, _)| id.is_none() || !has_mix).collect()
            },
            take_offset: self.take_offset(),
            open_for: (end - self.take_offset()).max(0.0),
        }
    }

    fn check_bus(&self) {
        if let Some(m) = self.pipeline.bus().unwrap().pop_filtered(&[gst::MessageType::Error]) {
            if let gst::MessageView::Error(e) = m.view() {
                let mut err = self.error.lock();
                if err.is_none() {
                    *err = Some(e.error().to_string());
                }
            }
        }
    }
}

impl Sink for FileSink {
    fn video(&self, gpu: &Gpu, texture: &Arc<wgpu::Texture>, time: f64) {
        let Some(v) = &self.video else { return };
        // A file that broke off takes nothing more: handed on regardless, every picture would
        // stay in memory (the pipeline no longer takes them off, and its limit does not hold).
        if self.error.lock().is_some() {
            return;
        }
        let Some(rel) = self.session.relative_time(time) else { return };
        // A file that joined the take begins there; one whose output went on in a new file ends
        let begin = self.take_offset();
        if rel < begin || self.end_time.lock().is_some_and(|end| rel >= end) {
            return;
        }
        let rel = rel - begin;
        let mut pts = (rel * 1e9) as u64;
        {
            let mut last = self.last_video.lock();
            if last.is_some_and(|l| pts <= l) {
                self.dropped.fetch_add(1, Ordering::Relaxed);
                return;
            }
            // The first picture stands from the very start of the file. A fragmented file cannot
            // say "this track begins a little later"; its tracks all begin at zero, and a picture
            // stamped 20 ms in would pull every picture after it 20 ms ahead of the sound.
            if last.is_none() {
                pts = 0;
            }
            *last = Some(pts);
        }
        match self.pending.lock().as_ref() {
            // The copy is ordered here, in the order the pictures are drawn; waiting for it and
            // handing it to the encoder is the writer's part.
            Some(writer) => {
                if writer.try_send((readback_start(gpu, texture, &self.pool), pts)).is_err() {
                    self.dropped.fetch_add(1, Ordering::Relaxed);
                }
            }
            None => {
                let mut buf = gst::Buffer::from_mut_slice(readback(gpu, texture));
                buf.get_mut().unwrap().set_pts(gst::ClockTime::from_nseconds(pts));
                if v.push_buffer(buf).is_err() {
                    self.dropped.fetch_add(1, Ordering::Relaxed);
                } else {
                    self.frames.fetch_add(1, Ordering::Relaxed);
                }
            }
        }
        self.note_time(rel);
        self.check_bus();
    }

    fn audio(&self, index: i64, mix: &[f32], stems: &[(Uuid, Vec<f32>)]) {
        if self.audio.is_empty() {
            return;
        }
        // (a file without a picture learns of an error only here)
        self.check_bus();
        if self.error.lock().is_some() {
            return;
        }
        let t = crate::clock::index_to_seconds(index);
        let d = BLOCK as f64 / 48_000.0;
        let Some((off, len, rel)) = self.session.recordable_segment(t, d) else { return };
        // Sound is mixed a little behind real time: a file that joins the take would first get
        // sound from just before its beginning – that is left out rather than shifting the file.
        let begin = self.take_offset();
        let skipped = (begin - rel).max(0.0);
        let (off, mut len, rel) = (off + skipped, len - skipped, rel + skipped);
        if let Some(end) = *self.end_time.lock() {
            len = len.min(end - rel);
        }
        if len <= 0.0 {
            return;
        }
        let rel = rel - begin;
        let from = ((off * 48_000.0).round() as usize).min(BLOCK);
        let count = ((len * 48_000.0).round() as usize).min(BLOCK - from);
        if count == 0 {
            return;
        }
        // Dateiposition in Samples, auf das Raster gerundet (±2 Samples schnappen ein)
        let pts_samples = (rel * 48_000.0).round() as u64;
        for (id, src) in &self.audio {
            let data: &[f32] = match id {
                None => mix,
                Some(s) => match stems.iter().find(|(x, _)| x == s) {
                    Some((_, d)) => d,
                    None => continue,
                },
            };
            let slice = &data[from * CHANNELS..(from + count) * CHANNELS];
            let bytes: Vec<u8> = slice.iter().flat_map(|f| f.to_le_bytes()).collect();
            let mut buf = gst::Buffer::from_mut_slice(bytes);
            {
                let b = buf.get_mut().unwrap();
                b.set_pts(gst::ClockTime::from_nseconds(pts_samples * 1_000_000_000 / 48_000));
                b.set_duration(gst::ClockTime::from_nseconds(count as u64 * 1_000_000_000 / 48_000));
            }
            let _ = src.push_buffer(buf);
        }
        self.note_time(rel + count as f64 / 48_000.0);
    }
}
