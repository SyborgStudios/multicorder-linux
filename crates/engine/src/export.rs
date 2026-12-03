//! Export des Schnitts (Mac: `Editor/Render/EditorExport.swift`): Video (H.264/HEVC in MP4) oder
//! nur Ton (AAC in M4A, WAV 24 Bit), auf Wunsch auf eine Ziel-Lautheit gebracht (zwei Durchgänge:
//! messen, dann mit Verstärkung und Limiter schreiben). Bilder werden so schnell gerendert, wie
//! der Encoder sie abnimmt.

use crate::compositor::{program_texture, readback};
use crate::encode::{self, RateControl};
use crate::gpu::Gpu;
use crate::loudness::{ceiling, LoudnessMeter, LoudnessResult, LoudnessTarget, PeakLimiter};
use crate::timeline_audio::{TimelineAudio, SAMPLES_PER_TICK};
use crate::timeline_render::TimelineRenderer;
use anyhow::{anyhow, bail, Result};
use gstreamer as gst;
use gstreamer::prelude::*;
use gstreamer_app as gst_app;
use mc_model::edit::{EditTime, EditTimeline};
use mc_model::i18n::tr;
use mc_model::settings::{OutputResolution, VideoCodec};
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::Arc;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum ExportFormat {
    #[default]
    H264,
    Hevc,
    Aac,
    Wav,
}

impl ExportFormat {
    pub const ALL: [ExportFormat; 4] = [ExportFormat::H264, ExportFormat::Hevc, ExportFormat::Aac, ExportFormat::Wav];
    pub fn is_audio_only(self) -> bool {
        matches!(self, ExportFormat::Aac | ExportFormat::Wav)
    }
    pub fn extension(self) -> &'static str {
        match self {
            ExportFormat::H264 | ExportFormat::Hevc => "mp4",
            ExportFormat::Aac => "m4a",
            ExportFormat::Wav => "wav",
        }
    }
    pub fn label(self) -> &'static str {
        match self {
            ExportFormat::H264 => "H.264 (MP4)",
            ExportFormat::Hevc => "HEVC (MP4)",
            ExportFormat::Aac => tr("Nur Ton – AAC (M4A)", "Audio Only – AAC (M4A)"),
            ExportFormat::Wav => tr("Nur Ton – WAV", "Audio Only – WAV"),
        }
    }
    pub fn detail(self) -> &'static str {
        match self {
            ExportFormat::H264 => tr("Läuft überall – für YouTube, soziale Medien und zum Teilen.", "Plays everywhere – for YouTube, social media and sharing."),
            ExportFormat::Hevc => tr("Kleinere Dateien bei gleicher Qualität; neuere Geräte.", "Smaller files at the same quality; newer devices."),
            ExportFormat::Aac => tr(
                "Nur der Ton, kleine Dateien – für Podcast-Hoster, Apple Podcasts und Sprachnachrichten.",
                "Just the sound, small files – for podcast hosts, Apple Podcasts and voice messages.",
            ),
            ExportFormat::Wav => tr(
                "Nur der Ton, unkomprimiert (24 Bit) – zum Weiterbearbeiten oder für Hoster, die WAV wollen.",
                "Just the sound, uncompressed (24 bit) – for further editing or hosts that ask for WAV.",
            ),
        }
    }
}

#[derive(Clone, Debug)]
pub struct ExportJob {
    pub format: ExportFormat,
    pub loudness: LoudnessTarget,
    pub resolution: OutputResolution,
    pub path: PathBuf,
    /// Nur ein Bereich (Ein-/Ausstiegspunkt); sonst alles.
    pub range: Option<(EditTime, EditTime)>,
}

/// Fortschritt (0–1) und Abbruch, zwischen Oberfläche und Export-Thread geteilt.
#[derive(Default)]
pub struct ExportProgress {
    fraction: AtomicU64,
    pub cancel: AtomicBool,
}

impl ExportProgress {
    pub fn fraction(&self) -> f64 {
        f64::from_bits(self.fraction.load(Ordering::Relaxed))
    }
    fn set(&self, f: f64) {
        self.fraction.store(f.clamp(0.0, 1.0).to_bits(), Ordering::Relaxed);
    }
}

#[derive(Clone, Debug)]
pub struct ExportOutcome {
    pub path: PathBuf,
    pub loudness: Option<LoudnessResult>,
}

const CHUNK: usize = 4800;

/// Gemischter Ton als Blöcke, mit Verstärkung (dB) und Limiter.
struct Master {
    mixer: TimelineAudio,
    gain: f32,
    limiter: Option<PeakLimiter>,
    meter: LoudnessMeter,
    /// Ausgegebene Frames (ohne die Vorschau des Limiters)
    emitted: usize,
    pending: Vec<f32>,
}

impl Master {
    fn new(gain_db: f64, limit: bool) -> Master {
        Master { mixer: TimelineAudio::default(), gain: 10f32.powf(gain_db as f32 / 20.0), limiter: limit.then(|| PeakLimiter::new(ceiling())), meter: LoudnessMeter::new(true), emitted: 0, pending: Vec::new() }
    }

    /// Ton bis Sample `upto` (relativ zum Start) liefern.
    fn take(&mut self, tl: &EditTimeline, start: i64, read: &mut i64, upto: i64, total: i64) -> Vec<f32> {
        while (self.emitted + self.pending.len() / 2) < upto as usize && *read < total {
            let n = CHUNK.min((total - *read) as usize);
            let mut data = self.mixer.mix_raw(tl, start + *read, n);
            *read += n as i64;
            if self.gain != 1.0 {
                for v in data.iter_mut() {
                    *v *= self.gain;
                }
            }
            match self.limiter.as_mut() {
                Some(l) => {
                    l.process(&data, &mut self.pending);
                    if *read >= total {
                        l.flush(&mut self.pending);
                    }
                }
                // Without a limiter: cut off at full scale, as in playback
                None => self.pending.extend(data.into_iter().map(|v| v.clamp(-1.0, 1.0))),
            }
        }
        let want = (upto as usize).saturating_sub(self.emitted).min(self.pending.len() / 2);
        let out: Vec<f32> = self.pending.drain(..want * 2).collect();
        self.emitted += want;
        for v in &out {
            debug_assert!(v.is_finite());
        }
        self.meter.add(&out);
        out
    }
}

fn audio_buffer(data: &[f32], first_frame: usize) -> gst::Buffer {
    let bytes: Vec<u8> = data.iter().flat_map(|v| v.to_le_bytes()).collect();
    let mut buf = gst::Buffer::from_mut_slice(bytes);
    {
        let b = buf.get_mut().unwrap();
        b.set_pts(gst::ClockTime::from_nseconds((first_frame as f64 / 48_000.0 * 1e9).round() as u64));
        b.set_duration(gst::ClockTime::from_nseconds((data.len() as f64 / 2.0 / 48_000.0 * 1e9).round() as u64));
    }
    buf
}

/// Den Schnitt exportieren (blockiert; im eigenen Thread aufrufen).
pub fn export(gpu: Arc<Gpu>, tl: &EditTimeline, job: &ExportJob, progress: &ExportProgress) -> Result<ExportOutcome> {
    let (from, to) = job.range.unwrap_or((0, tl.duration()));
    if to <= from {
        bail!("{}", tr("Der Schnitt ist leer.", "The edit is empty."));
    }
    let has_audio = tl.clips.iter().any(|c| c.content.track_kind() == mc_model::edit::TrackKind::Audio && c.is_enabled);
    if job.format.is_audio_only() && !has_audio {
        bail!("{}", tr("Dieser Schnitt hat keinen Ton zum Exportieren.", "This edit has no sound to export."));
    }
    let start = from * SAMPLES_PER_TICK;
    let total = (to - from) * SAMPLES_PER_TICK;
    // 1. Messen (nur mit Ziel-Lautheit)
    let target = job.loudness.lufs().filter(|_| has_audio);
    let measuring = if target.is_some() { 0.3 } else { 0.0 };
    let mut before = f64::NEG_INFINITY;
    let mut gain = 0.0;
    if let Some(target) = target {
        let mut mixer = TimelineAudio::default();
        let mut meter = LoudnessMeter::new(false);
        let mut read = 0i64;
        while read < total {
            if progress.cancel.load(Ordering::Relaxed) {
                bail!("cancelled");
            }
            let n = CHUNK.min((total - read) as usize);
            meter.add(&mixer.mix_raw(tl, start + read, n));
            read += n as i64;
            progress.set(measuring * read as f64 / total as f64);
        }
        before = meter.integrated();
        // Stille bleibt still; Flüstern wird um höchstens 30 dB angehoben.
        if before.is_finite() {
            gain = (target - before).min(30.0);
        }
    }
    // 2. Schreiben
    let video = !job.format.is_audio_only();
    let fps = tl.settings.frame_rate.max(1);
    let (w, h) = {
        let (lw, lh) = job.resolution.landscape_size();
        if tl.settings.aspect() < 1.0 {
            (lh, lw)
        } else {
            (lw, lh)
        }
    };
    let mut desc = String::new();
    let mux = match job.format {
        ExportFormat::Wav => "wavenc name=mux",
        _ => "mp4mux name=mux faststart=true",
    };
    if video {
        let codec = if job.format == ExportFormat::Hevc { VideoCodec::Hevc } else { VideoCodec::H264 };
        let enc = encode::video_encoder(codec).ok_or_else(|| anyhow!("Kein Video-Encoder für {codec:?}"))?;
        let to_enc = encode::to_encoder(enc);
        let parse = encode::parser(codec);
        desc += &format!(
            "appsrc name=v format=time is-live=false block=false max-bytes=67108864 \
               caps=video/x-raw,format=RGBA,width={w},height={h},framerate={fps}/1,colorimetry=sRGB \
             ! queue ! {to_enc} ! {enc} name=enc ! {parse} ! queue ! mux. "
        );
    }
    if has_audio {
        let enc = match job.format {
            ExportFormat::Wav => "audioconvert ! audio/x-raw,format=S24LE".to_string(),
            _ => {
                let aac = encode::aac_encoder().ok_or_else(|| anyhow!("Kein AAC-Encoder"))?;
                format!("audioconvert ! {aac} name=aenc ! aacparse")
            }
        };
        desc += &format!(
            "appsrc name=a format=time is-live=false block=false max-bytes=4000000 \
               caps=audio/x-raw,format=F32LE,rate=48000,channels=2,layout=interleaved,channel-mask=(bitmask)0x3 \
             ! queue ! {enc} ! queue ! mux. "
        );
    }
    desc += &format!("{mux} ! filesink name=file async=false");
    let pipeline = gst::parse::launch(&desc)?.downcast::<gst::Pipeline>().map_err(|_| anyhow!("keine Pipeline"))?;
    pipeline.by_name("file").unwrap().set_property("location", job.path.to_string_lossy().as_ref());
    // A film that starts at once ("faststart") is written twice: first into a file of its own,
    // then into place with its table in front. That first file belongs next to the film – left
    // to the muxer it is in /tmp, which is memory on many systems and too small for a long film.
    let scratch = (!matches!(job.format, ExportFormat::Wav)).then(|| {
        let name = job.path.file_name().map(|n| n.to_string_lossy().to_string()).unwrap_or_default();
        job.path.with_file_name(format!(".{name}.writing"))
    });
    if let (Some(scratch), Some(mux)) = (&scratch, pipeline.by_name("mux")) {
        mux.set_property("faststart-file", scratch.to_string_lossy().as_ref());
    }
    if let Some(enc) = pipeline.by_name("enc") {
        let bpp = if job.format == ExportFormat::Hevc { 0.17 * 0.65 } else { 0.17 };
        let bitrate = (w as f64 * h as f64 * fps as f64 * bpp) as u64;
        encode::configure_video(&enc, bitrate, 2 * fps as u64, RateControl::Variable);
    }
    if let Some(a) = pipeline.by_name("aenc") {
        encode::configure_aac(&a, 256_000);
    }
    let vsrc = pipeline.by_name("v").map(|e| e.downcast::<gst_app::AppSrc>().unwrap());
    let asrc = pipeline.by_name("a").map(|e| e.downcast::<gst_app::AppSrc>().unwrap());
    pipeline.set_state(gst::State::Playing)?;
    let bus = pipeline.bus().unwrap();
    let check_bus = || -> Result<()> {
        while let Some(m) = bus.pop() {
            if let gst::MessageView::Error(e) = m.view() {
                bail!("{} ({:?})", e.error(), e.debug());
            }
        }
        Ok(())
    };
    // Hands a buffer on once the pipeline has room for it – waiting with an eye on errors and on
    // Cancel. (A push that waits by itself never returns when an element behind it has failed.)
    let push = |src: &gst_app::AppSrc, buffer: gst::Buffer, what: &str| -> Result<()> {
        while src.current_level_bytes() >= src.max_bytes() {
            check_bus()?;
            if progress.cancel.load(Ordering::Relaxed) {
                bail!("cancelled");
            }
            std::thread::sleep(std::time::Duration::from_millis(3));
        }
        src.push_buffer(buffer).map(|_| ()).map_err(|e| anyhow!("{what}: {e:?}"))
    };
    let result = (|| -> Result<Option<LoudnessResult>> {
        let mut master = Master::new(gain, target.is_some());
        let mut read = 0i64;
        let frame_ticks = tl.settings.frame_ticks();
        let frames = ((to - from) + frame_ticks - 1) / frame_ticks;
        let mut renderer = video.then(|| TimelineRenderer::new(gpu.clone()));
        let target_tex = video.then(|| program_texture(&gpu, w, h));
        let audio_step = (48_000 / fps) as i64;
        let steps = if video { frames } else { (total + 4799) / 4800 };
        for i in 0..steps {
            if progress.cancel.load(Ordering::Relaxed) {
                bail!("cancelled");
            }
            if let (Some(r), Some(tex), Some(v)) = (renderer.as_mut(), target_tex.as_ref(), vsrc.as_ref()) {
                r.render(tl, from + i * frame_ticks, tex);
                let px = readback(&gpu, tex);
                let mut buf = gst::Buffer::from_mut_slice(px);
                {
                    let b = buf.get_mut().unwrap();
                    b.set_pts(gst::ClockTime::from_nseconds((i as f64 / fps as f64 * 1e9).round() as u64));
                    b.set_duration(gst::ClockTime::from_nseconds((1e9 / fps as f64).round() as u64));
                }
                push(v, buf, "Video")?;
            }
            if let Some(a) = asrc.as_ref() {
                let upto = if video { ((i + 1) * audio_step).min(total) } else { ((i + 1) * 4800).min(total) };
                let first = master.emitted;
                let data = master.take(tl, start, &mut read, upto, total);
                if !data.is_empty() {
                    push(a, audio_buffer(&data, first), "Ton")?;
                }
            }
            check_bus()?;
            progress.set(measuring + (1.0 - measuring) * (i + 1) as f64 / steps as f64);
        }
        // Rest des Tons (Video kann kürzer sein als der Ton)
        if let Some(a) = asrc.as_ref() {
            let first = master.emitted;
            let data = master.take(tl, start, &mut read, total, total);
            if !data.is_empty() {
                push(a, audio_buffer(&data, first), "Ton")?;
            }
            let _ = a.end_of_stream();
        }
        if let Some(v) = vsrc.as_ref() {
            let _ = v.end_of_stream();
        }
        // Finishing can take long (the film is written into place once more, and a slow disk
        // takes its time). The wait ends with the end of the stream, with an error or with
        // Cancel – never by itself: a film cut off on the way would count as saved.
        loop {
            if progress.cancel.load(Ordering::Relaxed) {
                bail!("cancelled");
            }
            let Some(m) = bus.timed_pop(gst::ClockTime::from_mseconds(200)) else { continue };
            match m.view() {
                gst::MessageView::Eos(_) => break,
                gst::MessageView::Error(e) => bail!("{} ({:?})", e.error(), e.debug()),
                _ => {}
            }
        }
        if !has_audio {
            return Ok(None);
        }
        let after = master.meter.integrated();
        Ok(Some(LoudnessResult { before: if target.is_none() { after } else { before }, after, true_peak: master.meter.true_peak_db() }))
    })();
    let _ = pipeline.set_state(gst::State::Null);
    // (the muxer removes its first file when it is done with it; not when it was stopped)
    if let Some(scratch) = &scratch {
        let _ = std::fs::remove_file(scratch);
    }
    match result {
        Ok(loudness) => {
            progress.set(1.0);
            Ok(ExportOutcome { path: job.path.clone(), loudness })
        }
        Err(e) => {
            let _ = std::fs::remove_file(&job.path);
            Err(e)
        }
    }
}

/// `Ordner\Name.ext`
pub fn file_path(folder: &std::path::Path, base: &str, ext: &str) -> PathBuf {
    folder.join(format!("{base}.{ext}"))
}

/// Ein freier Dateiname im Ordner: „Name.mp4“, sonst „Name (2).mp4“ … (wie am Mac)
pub fn unique_path(folder: &std::path::Path, base: &str, ext: &str) -> PathBuf {
    let mut p = file_path(folder, base, ext);
    let mut n = 2;
    while p.exists() {
        p = folder.join(format!("{base} ({n}).{ext}"));
        n += 1;
    }
    p
}
