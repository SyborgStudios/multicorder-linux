//! Probelauf der Quellen: alle Geräte als Nodes anlegen, 6 s laufen lassen, Bildraten und Pegel zeigen.
//! `cargo run -p mc-engine --example sources --release -- [--screen] [--window]`
//! `--screen` / `--window` also capture a screen or window: the desktop then shows its picker.

use mc_engine::engine::Engine;
use mc_engine::meters::{to_db, MeterKey};
use mc_model::{NodeKind, Project};
use std::time::Duration;

fn main() -> anyhow::Result<()> {
    let mut engine = Engine::new()?;
    let devices = mc_engine::devices::scan();
    println!("Kameras: {:?}", devices.cameras.iter().map(|d| &d.name).collect::<Vec<_>>());
    println!("Mikrofone: {:?} (Standard {:?})", devices.microphones.iter().map(|d| &d.name).collect::<Vec<_>>(), devices.default_microphone.as_ref().map(|d| &d.name));
    println!("Ausgabegeräte: {:?}", devices.speakers.iter().map(|d| &d.name).collect::<Vec<_>>());
    println!("Grafik: {}", engine.gpu.description());
    println!("Ton über: {:?}", mc_engine::devices::audio_api());
    let has = |flag: &str| std::env::args().any(|a| a == flag);

    let mut p = Project::default();
    for cam in &devices.cameras {
        let id = p.add_node(NodeKind::Camera, Some(&cam.name), [0.0, 0.0]);
        p.node_mut(id).unwrap().settings.camera.device = Some(cam.clone());
    }
    for mic in &devices.microphones {
        let id = p.add_node(NodeKind::Microphone, Some(&mic.name), [0.0, 0.0]);
        p.node_mut(id).unwrap().settings.microphone.device = Some(mic.clone());
    }
    if has("--screen") {
        p.add_node(NodeKind::Screen, None, [0.0, 0.0]);
    }
    if has("--window") {
        p.add_node(NodeKind::Window, None, [0.0, 0.0]);
    }
    p.add_node(NodeKind::SystemAudio, None, [0.0, 0.0]);
    p.add_node(NodeKind::TestPattern, None, [0.0, 0.0]);
    p.add_node(NodeKind::TestTone, None, [0.0, 0.0]);
    engine.apply(&p);

    // With a picker open, wait until it has been answered (at most a minute)
    let choosing = |e: &Engine| p.nodes.iter().any(|n| e.status(n.id) == Some(mc_engine::sources::SourceStatus::Choosing));
    let asked = std::time::Instant::now();
    std::thread::sleep(Duration::from_secs(2));
    // `MC_PICK_WAIT=5`: give up after that many seconds (the request is then withdrawn)
    let patience = std::env::var("MC_PICK_WAIT").ok().and_then(|s| s.parse().ok()).unwrap_or(60);
    while choosing(&engine) && asked.elapsed() < Duration::from_secs(patience) {
        std::thread::sleep(Duration::from_millis(200));
    }
    let start: Vec<u64> = p.nodes.iter().map(|n| engine.frame_count(n.id)).collect();
    std::thread::sleep(Duration::from_secs(4));
    for (i, n) in p.nodes.iter().enumerate() {
        let rate = (engine.frame_count(n.id) - start[i]) as f64 / 4.0;
        let level = engine.meters.level(MeterKey::Source(n.id));
        let size = engine.hubs.latest(n.id).map(|f| f.size());
        let lat = engine.hubs.latency(n.id).map(|l| format!("{:.0} ms", l * 1000.0)).unwrap_or_default();
        println!(
            "{:28} {:?}  {:6.1}/s  Bild {:?} {lat}  Pegel {:.0} dBFS",
            n.name,
            engine.status(n.id),
            rate,
            size,
            to_db(level.peak)
        );
    }
    Ok(())
}
