//! Probelauf Compositor + Mischpult: Testbild und Kamera nebeneinander mit Ecken und Abstand,
//! Testton + Mikrofon im Mix. Speichert ein Programmbild als PNG und zeigt die Pegel.
//! `cargo run -p mc-engine --example compose --release -- out.png [--no-camera]`

use mc_engine::engine::Engine;
use mc_engine::meters::{to_db, MeterKey};
use mc_model::{LayoutPreset, Media, NodeKind, Project};
use std::time::Duration;

fn main() -> anyhow::Result<()> {
    let out = std::env::args().nth(1).unwrap_or_else(|| "program.png".into());
    let mut engine = Engine::new()?;
    let devices = mc_engine::devices::scan();
    let mut p = Project::default();
    let pattern = p.add_node(NodeKind::TestPattern, None, [0.0, 0.0]);
    let tone = p.add_node(NodeKind::TestTone, None, [0.0, 0.0]);
    let file = p.add_node(NodeKind::FileRecorder, None, [0.0, 0.0]);
    p.connect(pattern, file, Media::Video).unwrap();
    // Next to the test picture: the camera, or with `--no-camera` (or without one) a second
    // test picture in portrait shape.
    match devices.cameras.first().filter(|_| !std::env::args().any(|a| a == "--no-camera")) {
        Some(cam) => {
            let c = p.add_node(NodeKind::Camera, Some(&cam.name), [0.0, 0.0]);
            p.node_mut(c).unwrap().settings.camera.device = Some(cam.clone());
            p.node_mut(c).unwrap().settings.camera.mirrored = true;
            p.connect(c, file, Media::Video).unwrap();
        }
        None => {
            let second = p.add_node(NodeKind::TestPattern, None, [0.0, 0.0]);
            p.connect(second, file, Media::Video).unwrap();
        }
    }
    p.connect(tone, file, Media::Audio).unwrap();
    {
        let comp = &mut p.node_mut(file).unwrap().composition;
        comp.style.gap = 0.02;
        comp.style.corner_radius = 0.04;
        comp.background = mc_model::settings::Rgb::new(0.2, 0.25, 0.35);
        comp.apply(LayoutPreset::SideBySide, None, false);
    }
    engine.apply(&p);
    std::thread::sleep(Duration::from_secs(3));
    let frame = engine.hubs.latest(file).expect("Programmbild");
    let (w, h) = frame.size();
    let px = mc_engine::compositor::readback(&engine.gpu, &frame.texture);
    let f = std::fs::File::create(&out)?;
    let mut enc = png::Encoder::new(f, w, h);
    enc.set_color(png::ColorType::Rgba);
    enc.set_depth(png::BitDepth::Eight);
    enc.write_header()?.write_image_data(&px)?;
    println!("Programm {w}×{h} → {out}, Bildzeit {:.3} s, jetzt {:.3} s", frame.time, mc_engine::clock::now());
    let m = engine.meters.level(MeterKey::Master(file));
    println!("Master Peak {:.1} dBFS", to_db(m.peak));
    Ok(())
}
