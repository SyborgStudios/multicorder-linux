//! Probelauf Aufnahme: Testbild + Testton (Blitz/Piep) in eine Datei, mit Pause; danach wird der
//! Versatz zwischen Bild und Ton gemessen.
//! `cargo run -p mc-engine --example record --release -- [Sekunden] [Ordner] [h264|hevc] [mp4|mov]`

use mc_engine::engine::Engine;
use mc_model::{Media, NodeKind, Project};
use std::time::Duration;

fn main() -> anyhow::Result<()> {
    let secs: f64 = std::env::args().nth(1).and_then(|s| s.parse().ok()).unwrap_or(6.0);
    // Without a folder given, into the trial folder: nobody is asked here
    if std::env::args().nth(2).is_none() {
        println!("Ordner für Probeläufe: {}", mc_engine::locations::use_test_folder().display());
    }
    let mut engine = Engine::new()?;
    let mut p = Project::new("Selbsttest");
    let pattern = p.add_node(NodeKind::TestPattern, None, [0.0, 0.0]);
    let tone = p.add_node(NodeKind::TestTone, None, [0.0, 0.0]);
    let file = p.add_node(NodeKind::FileRecorder, None, [0.0, 0.0]);
    {
        use mc_model::settings::{Container, VideoCodec};
        let s = &mut p.node_mut(file).unwrap().settings.file_recorder;
        s.folder = std::env::args().nth(2);
        if std::env::args().any(|a| a == "hevc") {
            s.video_codec = VideoCodec::Hevc;
        }
        if std::env::args().any(|a| a == "mov") {
            s.container = Container::Mov;
        }
    }
    println!("Grafik: {}", engine.gpu.description());
    println!("Encoder: {:?}", mc_engine::encode::video_encoder(p.node(file).unwrap().settings.file_recorder.video_codec));
    p.connect(pattern, file, Media::Video).unwrap();
    p.connect(tone, file, Media::Audio).unwrap();
    engine.apply(&p);
    std::thread::sleep(Duration::from_secs(1));
    let folder = engine.start_recording(&p)?;
    println!("Ordner: {folder}");
    std::thread::sleep(Duration::from_secs_f64(secs / 2.0));
    engine.toggle_pause();
    std::thread::sleep(Duration::from_secs(2));
    engine.toggle_pause();
    std::thread::sleep(Duration::from_secs_f64(secs / 2.0));
    println!("Aufnahmezeit: {:.2} s", engine.recording_time().unwrap_or(0.0));
    let (results, errors) = engine.stop_recording();
    for r in results {
        println!("{} → {} ({:.2} s, {:.1} MB, {} verworfen) {:?}", r.output_name, r.path.display(), r.duration, r.bytes as f64 / 1e6, r.dropped_frames, r.error);
        match mc_engine::sync_check::run(&r.path) {
            Ok(text) => print!("{text}"),
            Err(e) => println!("Messung: {e:#}"),
        }
    }
    for e in errors {
        println!("Fehler: {e}");
    }
    Ok(())
}
