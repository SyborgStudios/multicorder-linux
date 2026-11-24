//! Probelauf Export: Datei(en) als Aufnahme einlegen, teilen und überblenden, dann als MP4, M4A
//! (−16 LUFS) und WAV exportieren.
//! `cargo run -p mc-engine --example edit_export --release -- out_dir file.mp4 [...]`

use mc_engine::export::{export, ExportFormat, ExportJob, ExportProgress};
use mc_engine::gpu::Gpu;
use mc_engine::loudness::LoudnessTarget;
use mc_model::edit::*;
use mc_model::settings::OutputResolution;
use std::path::PathBuf;
use std::time::Instant;

fn main() -> anyhow::Result<()> {
    gstreamer::init()?;
    let args: Vec<String> = std::env::args().collect();
    let out = PathBuf::from(&args[1]);
    std::fs::create_dir_all(&out)?;
    let mut tl = EditTimeline::default();
    for f in &args[2..] {
        let item = mc_engine::media::probe(std::path::Path::new(f))?;
        tl.append_take(&[item], uuid::Uuid::new_v4());
    }
    if std::env::var_os("EDIT_CUT").is_some() {
        let cut = tl.snap_to_frame(tl.duration() / 2);
        let right = tl.split(cut, &Default::default());
        tl.add_transition(ClipTransition::new(TransitionKind::Dissolve, ticks(0.5)), &right.iter().copied().collect());
    }
    println!("Schnitt: {:.2} s", seconds(tl.duration()));
    let gpu = Gpu::new()?;
    for (format, loudness) in [(ExportFormat::H264, LoudnessTarget::Original), (ExportFormat::Hevc, LoudnessTarget::Streaming), (ExportFormat::Aac, LoudnessTarget::Podcast), (ExportFormat::Wav, LoudnessTarget::Streaming)] {
        let path = out.join(format!("export-{format:?}.{}", format.extension()).to_lowercase());
        let job = ExportJob { format, loudness, resolution: OutputResolution::Hd1080, path: path.clone(), range: None };
        let progress = ExportProgress::default();
        let t0 = Instant::now();
        let r = export(gpu.clone(), &tl, &job, &progress)?;
        let size = std::fs::metadata(&path).map(|m| m.len()).unwrap_or(0);
        println!(
            "{:?}: {:.1} s, {} kB, Lautheit {:?}",
            format,
            t0.elapsed().as_secs_f64(),
            size / 1024,
            r.loudness.map(|l| format!("{:.1} → {:.1} LUFS, True Peak {:.1} dB", l.before, l.after, l.true_peak))
        );
    }
    Ok(())
}
