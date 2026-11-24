//! Speech to text for captions (Mac: `Editor/Render/Transcription.swift`, SpeechAnalyzer there).
//! Here: whisper.cpp (model "small", quantised) on this machine. The model is downloaded once;
//! the sound never leaves the computer. Built only with the `captions` feature.

use crate::timeline_audio::{TimelineAudio, SAMPLES_PER_TICK};
use anyhow::{anyhow, bail, Result};
use mc_model::captions::TimedWord;
use mc_model::edit::EditTimeline;
use mc_model::i18n::tr;
use std::io::{Read, Write};
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::Arc;
#[cfg(feature = "captions")]
use whisper_rs::{FullParams, SamplingStrategy, WhisperContext, WhisperContextParameters};

pub const MODEL_FILE: &str = "ggml-small-q5_1.bin";
const MODEL_URL: &str = "https://huggingface.co/ggerganov/whisper.cpp/resolve/main/ggml-small-q5_1.bin";
/// Ungefähre Größe (für die Anzeige vor dem Laden)
pub const MODEL_MB: u32 = 190;

/// Sprachen, die das Modell gut kann (Code, Name).
pub const LANGUAGES: [(&str, &str, &str); 8] = [
    ("de", "Deutsch", "German"),
    ("en", "Englisch", "English"),
    ("fr", "Französisch", "French"),
    ("es", "Spanisch", "Spanish"),
    ("it", "Italienisch", "Italian"),
    ("pt", "Portugiesisch", "Portuguese"),
    ("nl", "Niederländisch", "Dutch"),
    ("pl", "Polnisch", "Polish"),
];

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Phase {
    Downloading,
    Preparing,
    Listening,
}

/// Fortschritt und Abbruch, zwischen Oberfläche und Thread geteilt.
#[derive(Default)]
pub struct TranscriptionProgress {
    phase: AtomicU64,
    fraction: AtomicU64,
    pub cancel: AtomicBool,
}

impl TranscriptionProgress {
    fn set(&self, phase: Phase, f: f64) {
        self.phase.store(phase as u64, Ordering::Relaxed);
        self.fraction.store(f.clamp(0.0, 1.0).to_bits(), Ordering::Relaxed);
    }
    pub fn get(&self) -> (Phase, f64) {
        let phase = match self.phase.load(Ordering::Relaxed) {
            0 => Phase::Downloading,
            1 => Phase::Preparing,
            _ => Phase::Listening,
        };
        (phase, f64::from_bits(self.fraction.load(Ordering::Relaxed)))
    }
}

pub fn models_folder() -> PathBuf {
    crate::platform::data_dir().join("models")
}

pub fn model_path() -> PathBuf {
    models_folder().join(MODEL_FILE)
}

pub fn model_ready() -> bool {
    std::fs::metadata(model_path()).is_ok_and(|m| m.len() > 50_000_000)
}

/// Das Modell laden (einmal), mit Fortschritt.
fn download(progress: &TranscriptionProgress) -> Result<()> {
    if model_ready() {
        return Ok(());
    }
    std::fs::create_dir_all(models_folder())?;
    let resp = ureq::get(MODEL_URL).call().map_err(|e| anyhow!("{}: {e}", tr("Sprachmodell nicht ladbar", "Could not download the speech model")))?;
    let total: u64 = resp.header("Content-Length").and_then(|v| v.parse().ok()).unwrap_or(MODEL_MB as u64 * 1_000_000);
    let tmp = model_path().with_extension("part");
    let mut out = std::fs::File::create(&tmp)?;
    let mut reader = resp.into_reader();
    let mut buf = vec![0u8; 1 << 16];
    let mut done = 0u64;
    loop {
        if progress.cancel.load(Ordering::Relaxed) {
            drop(out);
            let _ = std::fs::remove_file(&tmp);
            bail!("cancelled");
        }
        let n = reader.read(&mut buf)?;
        if n == 0 {
            break;
        }
        out.write_all(&buf[..n])?;
        done += n as u64;
        progress.set(Phase::Downloading, done as f64 / total as f64);
    }
    out.flush()?;
    drop(out);
    std::fs::rename(&tmp, model_path())?;
    Ok(())
}

/// Was this build made with speech recognition?
pub const AVAILABLE: bool = cfg!(feature = "captions");

/// Built without the `captions` feature: there is nothing to listen with.
#[cfg(not(feature = "captions"))]
pub fn words(_tl: &EditTimeline, _language: &str, _progress: Arc<TranscriptionProgress>) -> Result<Vec<TimedWord>> {
    let _ = (download, SAMPLES_PER_TICK, TimelineAudio::default);
    bail!("{}", tr("Diese Fassung wurde ohne Spracherkennung gebaut.", "This build was made without speech recognition."))
}

/// Die gesprochenen Wörter des gemischten Tons, mit ihren Zeiten auf der Zeitleiste.
#[cfg(feature = "captions")]
pub fn words(tl: &EditTimeline, language: &str, progress: Arc<TranscriptionProgress>) -> Result<Vec<TimedWord>> {
    download(&progress)?;
    // Der Mix als Sprachsignal: 16 kHz mono (aus 48 kHz Stereo, je 3 Samples gemittelt)
    let total = tl.duration() * SAMPLES_PER_TICK;
    let mut mixer = TimelineAudio::default();
    let mut pcm: Vec<f32> = Vec::with_capacity((total / 3) as usize);
    let mut pos = 0i64;
    while pos < total {
        if progress.cancel.load(Ordering::Relaxed) {
            bail!("cancelled");
        }
        let n = 48_000.min(total - pos) as usize;
        let block = mixer.mix(tl, pos, n);
        for f in block.chunks_exact(6) {
            pcm.push((f[0] + f[1] + f[2] + f[3] + f[4] + f[5]) / 6.0);
        }
        pos += n as i64;
        progress.set(Phase::Preparing, pos as f64 / total as f64);
    }
    if pcm.iter().all(|v| v.abs() < 1e-4) {
        bail!("{}", tr("Im Schnitt wurde keine Sprache gefunden.", "No speech was found in the edit."));
    }
    let ctx = WhisperContext::new_with_params(&model_path().to_string_lossy(), WhisperContextParameters::default()).map_err(|e| anyhow!("Whisper: {e}"))?;
    let mut state = ctx.create_state().map_err(|e| anyhow!("Whisper: {e}"))?;
    let mut params = FullParams::new(SamplingStrategy::Greedy { best_of: 1 });
    params.set_language(Some(language));
    params.set_n_threads(std::thread::available_parallelism().map(|n| n.get().min(8) as i32).unwrap_or(4));
    params.set_token_timestamps(true);
    params.set_split_on_word(true);
    params.set_max_len(1);
    params.set_print_progress(false);
    params.set_print_realtime(false);
    params.set_print_timestamps(false);
    params.set_print_special(false);
    let p2 = progress.clone();
    params.set_progress_callback_safe(move |pct: i32| p2.set(Phase::Listening, pct as f64 / 100.0));
    progress.set(Phase::Listening, 0.0);
    let t_full = std::time::Instant::now();
    state.full(params, &pcm).map_err(|e| anyhow!("Whisper: {e}"))?;
    if std::env::var_os("MC_WHISPER_TIMING").is_some() {
        eprintln!("Whisper: {:.1} s für {:.1} s Ton", t_full.elapsed().as_secs_f64(), pcm.len() as f64 / 16_000.0);
    }
    if progress.cancel.load(Ordering::Relaxed) {
        bail!("cancelled");
    }
    let n = state.full_n_segments().map_err(|e| anyhow!("Whisper: {e}"))?;
    let mut out = Vec::new();
    for i in 0..n {
        let text = state.full_get_segment_text_lossy(i).unwrap_or_default();
        let t = text.trim();
        // Geräusch-Markierungen wie „[Musik]“ oder „(lacht)“ weglassen
        if t.is_empty() || (t.starts_with('[') && t.ends_with(']')) || (t.starts_with('(') && t.ends_with(')')) {
            continue;
        }
        let t0 = state.full_get_segment_t0(i).unwrap_or(0) as f64 / 100.0;
        let t1 = state.full_get_segment_t1(i).unwrap_or(0) as f64 / 100.0;
        out.push(mc_model::captions::TimedWord { text: text.clone(), start: t0, end: t1.max(t0) });
    }
    Ok(out)
}
