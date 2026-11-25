//! Trial run of the virtual camera: the test picture as "Multicorder Camera" for a while.
//! Open it meanwhile in another program, or read it with
//! `gst-launch-1.0 pipewiresrc target-object=multicorder-camera ! videoconvert ! autovideosink`.
//! `cargo run -p mc-engine --example vcam --release -- [seconds] [standby] [compositing]`
//! `standby`: only while recording – and nothing is recorded, so the standby picture goes out.
//! `compositing`: the camera takes the test picture from a compositing node.

use mc_engine::engine::Engine;
use mc_model::{Media, NodeKind, Project};
use std::time::Duration;

fn main() -> anyhow::Result<()> {
    let secs: u64 = std::env::args().nth(1).and_then(|s| s.parse().ok()).unwrap_or(20);
    let standby = std::env::args().any(|a| a == "standby");
    let mut engine = Engine::new()?;
    println!("way: {:?} (loopback devices: {:?}, module installed: {})", mc_engine::vcam::backend(), mc_engine::vcam::loopback_devices(), mc_engine::vcam::loopback_installed());
    let mut p = Project::new("Virtual camera");
    let pattern = p.add_node(NodeKind::TestPattern, None, [0.0, 0.0]);
    let camera = p.add_node(NodeKind::VirtualCamera, None, [0.0, 0.0]);
    p.node_mut(camera).unwrap().settings.virtual_camera.only_while_recording = standby;
    let mut shown = pattern;
    if std::env::args().any(|a| a == "compositing") {
        shown = p.add_node(NodeKind::Compositing, None, [0.0, 0.0]);
        p.connect(pattern, shown, Media::Video).map_err(|e| anyhow::anyhow!("{e:?}"))?;
    }
    p.connect(shown, camera, Media::Video).map_err(|e| anyhow::anyhow!("{e:?}"))?;
    engine.apply(&p);
    let mut last = None;
    for _ in 0..secs * 4 {
        std::thread::sleep(Duration::from_millis(250));
        let status = engine.virtual_camera_status();
        if status != last {
            println!("{:.1} s: {status:?}", mc_engine::clock::now());
            last = status;
        }
    }
    // Our own camera must not show up among the cameras to record from
    let cameras = mc_engine::devices::scan().cameras;
    println!("cameras offered as sources meanwhile: {:?}", cameras.iter().map(|c| &c.name).collect::<Vec<_>>());
    Ok(())
}
