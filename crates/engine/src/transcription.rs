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
/// The model as it is at one commit of its repository – not whatever lies under that name on the
/// day of the download – and what that file is: its length and its SHA-256, as the repository
/// states them. A file that is anything else is not used.
const MODEL_URL: &str = "https://huggingface.co/ggerganov/whisper.cpp/resolve/5359861c739e955e79d9a303bcbc70fb988958b1/ggml-small-q5_1.bin";
const MODEL_BYTES: u64 = 190_085_487;
const MODEL_SHA256: &str = "ae85e4a935d7a567bd102fe55afc16bb595bdb618e11b2fc7591bc08120411bb";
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

/// Is a file of the model's length there? (For the interface, with every frame; whether it is
/// the model itself is looked at before it is used: `download`.)
pub fn model_ready() -> bool {
    std::fs::metadata(model_path()).is_ok_and(|m| m.len() == MODEL_BYTES)
}

fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}

/// The SHA-256 of a file, in hexadecimal.
fn sha256_of(path: &std::path::Path) -> Result<String> {
    let mut file = std::fs::File::open(path)?;
    let mut sum = ring::digest::Context::new(&ring::digest::SHA256);
    let mut buf = vec![0u8; 1 << 16];
    loop {
        let n = file.read(&mut buf)?;
        if n == 0 {
            break;
        }
        sum.update(&buf[..n]);
    }
    Ok(hex(sum.finish().as_ref()))
}

/// Das Modell laden (einmal), mit Fortschritt. What is used afterwards is the one file named
/// above: a file of the right length that is not it (damaged, or put there by something else)
/// is fetched anew, and a download that is not it is thrown away.
fn download(progress: &TranscriptionProgress) -> Result<()> {
    if model_ready() {
        if sha256_of(&model_path()).is_ok_and(|sum| sum == MODEL_SHA256) {
            return Ok(());
        }
        let _ = std::fs::remove_file(model_path());
    }
    std::fs::create_dir_all(models_folder())?;
    let failed = |e: &dyn std::fmt::Display| anyhow!("{}: {e}", tr("Sprachmodell nicht ladbar", "Could not download the speech model"));
    // (a connection that stalls ends by itself, instead of holding the captions for ever)
    let agent = ureq::AgentBuilder::new().timeout_connect(std::time::Duration::from_secs(20)).timeout_read(std::time::Duration::from_secs(45)).build();
    let resp = agent.get(MODEL_URL).call().map_err(|e| failed(&e))?;
    // (a file of its own for every try: two tries at once do not write into each other)
    let tmp = model_path().with_extension(format!("part-{}", uuid::Uuid::new_v4().simple()));
    let mut out = std::fs::File::create(&tmp)?;
    let mut reader = resp.into_reader();
    let mut sum = ring::digest::Context::new(&ring::digest::SHA256);
    let mut buf = vec![0u8; 1 << 16];
    let mut done = 0u64;
    let fetched = (|| -> Result<()> {
        loop {
            if progress.cancel.load(Ordering::Relaxed) {
                bail!("cancelled");
            }
            let n = reader.read(&mut buf).map_err(|e| failed(&e))?;
            if n == 0 {
                break;
            }
            done += n as u64;
            // (never more than the model is long, whatever the server sends)
            if done > MODEL_BYTES {
                break;
            }
            out.write_all(&buf[..n])?;
            sum.update(&buf[..n]);
            progress.set(Phase::Downloading, done as f64 / MODEL_BYTES as f64);
        }
        out.flush()?;
        Ok(())
    })();
    drop(out);
    let checked = fetched.and_then(|_| {
        if done == MODEL_BYTES && hex(sum.finish().as_ref()) == MODEL_SHA256 {
            Ok(())
        } else {
            Err(anyhow!(tr(
                "Das geladene Sprachmodell ist nicht die erwartete Datei (Länge oder Prüfsumme stimmen nicht) – es wird nicht verwendet.",
                "The downloaded speech model is not the expected file (its length or checksum differs) – it is not used."
            )))
        }
    });
    if let Err(e) = checked {
        let _ = std::fs::remove_file(&tmp);
        return Err(e);
    }
    std::fs::rename(&tmp, model_path())?;
    Ok(())
}

#[cfg(test)]
mod model_file_tests {
    use super::*;

    #[test]
    fn a_file_is_known_by_its_checksum() {
        let path = std::env::temp_dir().join(format!("mc-sha-{}", uuid::Uuid::new_v4().simple()));
        std::fs::write(&path, b"abc").unwrap();
        // (the SHA-256 of "abc", from the standard's own examples)
        assert_eq!(sha256_of(&path).unwrap(), "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad");
        let _ = std::fs::remove_file(&path);
        assert_eq!(MODEL_SHA256.len(), 64);
        assert!(MODEL_URL.contains("/resolve/") && !MODEL_URL.contains("/resolve/main/"), "a commit, not a branch");
    }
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
