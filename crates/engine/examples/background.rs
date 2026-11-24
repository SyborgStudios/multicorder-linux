//! Probelauf Hintergrund-Effekt: Kamera → Hintergrund (weich oder Bild). Speichert ein Bild und
//! misst die Bildrate des Effekts.
//! `cargo run -p mc-engine --example background --release -- out.png [blur|picture]`

use mc_engine::engine::Engine;
use mc_model::settings::BackgroundMode;
use mc_model::{Media, NodeKind, Project};
use std::time::Duration;

fn main() -> anyhow::Result<()> {
    let out = std::env::args().nth(1).unwrap_or_else(|| "background.png".into());
    let picture = std::env::args().nth(2).as_deref() == Some("picture");
    let mut engine = Engine::new()?;
    let devices = mc_engine::devices::scan();
    let cam = devices.cameras.first().cloned().expect("Kamera");
    let mut p = Project::default();
    let c = p.add_node(NodeKind::Camera, Some(&cam.name), [0.0, 0.0]);
    p.node_mut(c).unwrap().settings.camera.device = Some(cam);
    let bg = p.add_node(NodeKind::BackgroundEffect, None, [0.0, 0.0]);
    if picture {
        p.node_mut(bg).unwrap().settings.background_effect.mode = BackgroundMode::Picture;
    }
    p.connect(c, bg, Media::Video).unwrap();
    engine.apply(&p);
    std::thread::sleep(Duration::from_secs(3));
    let s0 = engine.hubs.latest(bg).map(|f| f.sequence).unwrap_or(0);
    std::thread::sleep(Duration::from_secs(4));
    let frame = engine.hubs.latest(bg).expect("Bild");
    println!("Effekt: {:.1} Bilder/s", (frame.sequence - s0) as f64 / 4.0);
    let (w, h) = frame.size();
    let px = mc_engine::compositor::readback(&engine.gpu, &frame.texture);
    let f = std::fs::File::create(&out)?;
    let mut enc = png::Encoder::new(f, w, h);
    enc.set_color(png::ColorType::Rgba);
    enc.set_depth(png::BitDepth::Eight);
    enc.write_header()?.write_image_data(&px)?;
    println!("→ {out}");
    Ok(())
}
