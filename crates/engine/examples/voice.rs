//! Probelauf Klare Stimme: Testton direkt und durch „Klare Stimme“ auf getrennte Spuren.
//! Mit richtigem Latenzausgleich liegen die Pieps beider Spuren gleichauf.
//! `cargo run -p mc-engine --example voice --release -- [Sekunden] [off|light|strong] [Ordner]`

use mc_engine::engine::Engine;
use mc_model::settings::{AudioTracks, NoiseRemoval};
use mc_model::{Media, NodeKind, Project};
use std::time::Duration;

fn main() -> anyhow::Result<()> {
    let secs: u64 = std::env::args().nth(1).and_then(|s| s.parse().ok()).unwrap_or(6);
    let mode = match std::env::args().nth(2).as_deref() {
        Some("light") => NoiseRemoval::Light,
        Some("strong") => NoiseRemoval::Strong,
        _ => NoiseRemoval::Off,
    };
    // Without a folder given, into the trial folder: nobody is asked here
    if std::env::args().nth(3).is_none() {
        println!("Ordner für Probeläufe: {}", mc_engine::locations::use_test_folder().display());
    }
    let mut engine = Engine::new()?;
    let mut p = Project::new("Selbsttest Stimme");
    let pattern = p.add_node(NodeKind::TestPattern, None, [0.0, 0.0]);
    let tone = p.add_node(NodeKind::TestTone, Some("Direkt"), [0.0, 0.0]);
    let voice = p.add_node(NodeKind::VoiceCleanup, None, [0.0, 0.0]);
    let file = p.add_node(NodeKind::FileRecorder, None, [0.0, 0.0]);
    {
        let v = &mut p.node_mut(voice).unwrap().settings.voice_cleanup;
        v.noise_removal = mode;
        v.leveling = false;
        v.low_cut = false;
    }
    p.node_mut(file).unwrap().settings.file_recorder.audio_tracks = AudioTracks::Separate;
    // Optional third argument: the folder to record into (default: the trial folder)
    p.node_mut(file).unwrap().settings.file_recorder.folder = std::env::args().nth(3);
    p.connect(pattern, file, Media::Video).unwrap();
    p.connect(tone, file, Media::Audio).unwrap();
    p.connect(tone, voice, Media::Audio).unwrap();
    p.connect(voice, file, Media::Audio).unwrap();
    engine.apply(&p);
    std::thread::sleep(Duration::from_secs(2));
    engine.start_recording(&p)?;
    std::thread::sleep(Duration::from_secs(secs));
    let (results, _) = engine.stop_recording();
    for r in results {
        println!("{}", r.path.display());
        // Spurbelegung für die Auswertung: 1. Ton = direkt, 2. Ton = durch Klare Stimme
        let mut tracks = r.path.as_os_str().to_owned();
        tracks.push(".tracks");
        std::fs::write(tracks, "camera=0\naudio=mic,loopback\n")?;
    }
    Ok(())
}
