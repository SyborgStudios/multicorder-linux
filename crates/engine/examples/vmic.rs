//! Trial run of the virtual microphone: test picture and test tone into a virtual camera output,
//! whose sound is offered as "Multicorder Microphone" next to "Multicorder Camera" for a while.
//! Record from it meanwhile in another program, or with
//! `pw-record --target multicorder-microphone take.wav` – the trial prints when somebody starts
//! and stops listening, and how long the camera holds its pictures back for the sound.
//! `cargo run -p mc-engine --example vmic --release -- [seconds] [off] [standby] [continuous]`
//! `off`: the output's microphone is switched off. `standby`: only while recording – and nothing
//! is recorded, so the camera shows its standby picture and the microphone is silent.
//! `continuous`: a steady tone instead of a beep every second (to look for dropouts).

use mc_engine::engine::Engine;
use mc_model::{Media, NodeKind, Project};
use std::time::Duration;

fn main() -> anyhow::Result<()> {
    let has = |word: &str| std::env::args().any(|a| a == word);
    let secs: u64 = std::env::args().nth(1).and_then(|s| s.parse().ok()).unwrap_or(20);
    let mut engine = Engine::new()?;
    let mut p = Project::new("Virtual microphone");
    let pattern = p.add_node(NodeKind::TestPattern, None, [0.0, 0.0]);
    let tone = p.add_node(NodeKind::TestTone, None, [0.0, 0.0]);
    if has("continuous") {
        p.node_mut(tone).unwrap().settings.test_tone.mode = mc_model::settings::TestToneMode::Continuous;
    }
    let camera = p.add_node(NodeKind::VirtualCamera, None, [0.0, 0.0]);
    {
        let s = &mut p.node_mut(camera).unwrap().settings.virtual_camera;
        s.microphone_off = has("off");
        s.only_while_recording = has("standby");
    }
    p.connect(pattern, camera, Media::Video).map_err(|e| anyhow::anyhow!("{e:?}"))?;
    p.connect(tone, camera, Media::Audio).map_err(|e| anyhow::anyhow!("{e:?}"))?;
    engine.apply(&p);
    println!("camera: {:?}, microphone possible: {}", mc_engine::vcam::backend(), mc_engine::vmic::available());
    let mut last = None;
    for _ in 0..secs * 10 {
        std::thread::sleep(Duration::from_millis(100));
        let status = (engine.virtual_microphone(), (engine.virtual_camera_delay() * 1000.0).round());
        if Some(&status) != last.as_ref() {
            println!("{:.1} s: microphone {:?}, pictures held back {} ms", mc_engine::clock::now(), status.0, status.1);
            last = Some(status);
        }
    }
    // Our own microphone must not show up among the microphones to record from
    let microphones = mc_engine::devices::scan().microphones;
    println!("microphones offered as sources meanwhile: {:?}", microphones.iter().map(|m| &m.name).collect::<Vec<_>>());
    Ok(())
}
