//! Trial run of monitoring and system audio together: the test tone is monitored (played on an
//! output device) and comes back through "system audio" captured from that same device. Both –
//! the tone directly and what came back – are recorded on separate tracks; the distance between
//! the beeps is the way out and back in.
//! `cargo run -p mc-engine --example loopback --release -- folder [output device] [--no-monitor]`
//! With `PULSE_SINK=name` the monitoring goes to that device instead of the default one.

use mc_engine::engine::Engine;
use mc_engine::meters::{to_db, MeterKey};
use mc_model::settings::{AudioTracks, DeviceRef};
use mc_model::{Media, NodeKind, Project};
use std::time::Duration;

fn main() -> anyhow::Result<()> {
    let folder = std::env::args().nth(1).ok_or_else(|| anyhow::anyhow!("usage: loopback folder [output device]"))?;
    let device = std::env::args().nth(2);
    let mut engine = Engine::new()?;
    let mut p = Project::new("Loopback");
    let tone = p.add_node(NodeKind::TestTone, Some("Direct"), [0.0, 0.0]);
    let system = p.add_node(NodeKind::SystemAudio, Some("Came back"), [0.0, 0.0]);
    if let Some(d) = &device {
        p.node_mut(system).unwrap().settings.system_audio.device = Some(DeviceRef { id: d.clone(), name: d.clone() });
    }
    // Heard on the output device: the tone only (not what comes back, or it would go round)
    let heard = p.add_node(NodeKind::FileRecorder, Some("Heard"), [0.0, 0.0]);
    p.connect(tone, heard, Media::Audio).map_err(|e| anyhow::anyhow!("{e:?}"))?;
    let file = p.add_node(NodeKind::FileRecorder, Some("Both"), [0.0, 0.0]);
    {
        let s = &mut p.node_mut(file).unwrap().settings.file_recorder;
        s.audio_tracks = AudioTracks::Separate;
        s.folder = Some(folder.clone());
    }
    p.node_mut(heard).unwrap().settings.file_recorder.folder = Some(folder);
    p.connect(tone, file, Media::Audio).map_err(|e| anyhow::anyhow!("{e:?}"))?;
    p.connect(system, file, Media::Audio).map_err(|e| anyhow::anyhow!("{e:?}"))?;
    engine.apply(&p);
    // `--no-monitor`: do not play anything; something else is playing on the device
    if !std::env::args().any(|a| a == "--no-monitor") {
        engine.set_monitor(Some(heard), &p);
    }
    println!("sound through: {:?}, monitoring: {}", mc_engine::devices::audio_api(), engine.monitored().is_some());
    std::thread::sleep(Duration::from_secs(2));
    engine.start_recording(&p)?;
    std::thread::sleep(Duration::from_secs(5));
    println!("system audio: {:?}, level {:.1} dBFS", engine.status(system), to_db(engine.meters.level(MeterKey::Source(system)).peak));
    let (results, errors) = engine.stop_recording();
    engine.set_monitor(None, &p);
    for r in results {
        println!("{} ({:.1} s) {:?}", r.path.display(), r.duration, r.error);
    }
    for e in errors {
        println!("ERROR {e}");
    }
    Ok(())
}
