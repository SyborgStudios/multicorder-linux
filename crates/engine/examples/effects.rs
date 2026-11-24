//! Probelauf Videoeffekte: Testbild → Filter → Text, Kamera → Spiegeln → Filter (Noir).
//! `cargo run -p mc-engine --example effects --release -- out.png [file|text] [--no-camera]`

use mc_engine::engine::Engine;
use mc_model::settings::{FilterLook, TextStyle};
use mc_model::{LayoutPreset, Media, NodeKind, Project};
use std::time::Duration;

fn main() -> anyhow::Result<()> {
    let out = std::env::args().nth(1).unwrap_or_else(|| "effects.png".into());
    let mut engine = Engine::new()?;
    let devices = mc_engine::devices::scan();
    let mut p = Project::default();
    let pattern = p.add_node(NodeKind::TestPattern, None, [0.0, 0.0]);
    let filter = p.add_node(NodeKind::FilterEffect, None, [0.0, 0.0]);
    let text = p.add_node(NodeKind::TextOverlay, None, [0.0, 0.0]);
    let file = p.add_node(NodeKind::FileRecorder, None, [0.0, 0.0]);
    p.connect(pattern, filter, Media::Video).unwrap();
    p.connect(filter, text, Media::Video).unwrap();
    p.connect(text, file, Media::Video).unwrap();
    {
        let t = &mut p.node_mut(text).unwrap().settings.text_overlay;
        t.title = "Ada Lovelace".into();
        t.subtitle = "Analytical Engine".into();
        t.style = TextStyle::Bar;
    }
    // The second picture goes through mirror and the Noir look: the camera, or with
    // `--no-camera` (or without one) a second test picture.
    let second = match devices.cameras.first().filter(|_| !std::env::args().any(|a| a == "--no-camera")) {
        Some(cam) => {
            let c = p.add_node(NodeKind::Camera, Some(&cam.name), [0.0, 0.0]);
            p.node_mut(c).unwrap().settings.camera.device = Some(cam.clone());
            c
        }
        None => p.add_node(NodeKind::TestPattern, None, [0.0, 0.0]),
    };
    let mirror = p.add_node(NodeKind::MirrorEffect, None, [0.0, 0.0]);
    let noir = p.add_node(NodeKind::FilterEffect, None, [0.0, 0.0]);
    p.node_mut(noir).unwrap().settings.filter_effect.look = FilterLook::Noir;
    p.connect(second, mirror, Media::Video).unwrap();
    p.connect(mirror, noir, Media::Video).unwrap();
    p.connect(noir, file, Media::Video).unwrap();
    p.node_mut(file).unwrap().composition.apply(LayoutPreset::SideBySide, None, false);
    engine.apply(&p);
    std::thread::sleep(Duration::from_secs(3));
    let which = if std::env::args().nth(2).as_deref() == Some("text") { text } else { file };
    let frame = engine.hubs.latest(which).expect("Programmbild");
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
