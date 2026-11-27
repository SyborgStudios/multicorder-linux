//! Trial run: several file outputs at once (a test picture each, one test tone into all) – does
//! every output keep its pace? With `MULTICORDER_TIMING=1` each output prints the spacing of its
//! pictures and how long drawing and handing them on took.
//! `cargo run -p mc-engine --example multi_record --release -- [outputs] [seconds] [lead-in seconds]`
//! The files go into the trial folder (or `MULTICORDER_RECORDINGS`) and are removed afterwards.

use mc_engine::engine::Engine;
use mc_model::{Media, NodeKind, Project};
use std::time::Duration;

fn main() -> anyhow::Result<()> {
    let outputs: usize = std::env::args().nth(1).and_then(|s| s.parse().ok()).unwrap_or(3);
    let secs: f64 = std::env::args().nth(2).and_then(|s| s.parse().ok()).unwrap_or(12.0);
    // Without recording first: shows what the outputs cost by themselves
    let lead_in: f64 = std::env::args().nth(3).and_then(|s| s.parse().ok()).unwrap_or(1.0);
    mc_engine::locations::use_test_folder();
    let mut engine = Engine::new()?;
    println!("graphics: {}", engine.gpu.description());
    let mut p = Project::new("Several outputs");
    let tone = p.add_node(NodeKind::TestTone, None, [0.0, 0.0]);
    for _ in 0..outputs {
        let pattern = p.add_node(NodeKind::TestPattern, None, [0.0, 0.0]);
        let file = p.add_node(NodeKind::FileRecorder, None, [0.0, 0.0]);
        p.connect(pattern, file, Media::Video).map_err(|e| anyhow::anyhow!("{e:?}"))?;
        p.connect(tone, file, Media::Audio).map_err(|e| anyhow::anyhow!("{e:?}"))?;
    }
    engine.apply(&p);
    std::thread::sleep(Duration::from_secs_f64(lead_in));
    let begin = std::time::Instant::now();
    let folder = engine.start_recording(&p)?;
    println!("folder: {folder}, recording after {:.2} s", begin.elapsed().as_secs_f64());
    std::thread::sleep(Duration::from_secs_f64(secs));
    let (results, errors) = engine.stop_recording();
    let mut complete = errors.is_empty();
    for r in results {
        let expected = (r.duration * 30.0).round() as u64;
        println!("{}: {:.2} s, {:.1} MB, {} of {expected} pictures, {} dropped {}", r.output_name, r.duration, r.bytes as f64 / 1e6, r.video_frames, r.dropped_frames, r.error.clone().unwrap_or_default());
        match mc_engine::sync_check::measure(&r.path) {
            Ok((_, offsets)) => {
                for o in offsets.iter().filter(|o| o.b == "Mikrofon") {
                    println!("    picture − sound: {:+.0} to {:+.0} ms, {} flashes", o.min, o.max, o.events);
                }
            }
            Err(e) => println!("    not measured: {e:#}"),
        }
        complete &= r.error.is_none() && r.dropped_frames == 0 && r.video_frames + 2 >= expected;
        let _ = std::fs::remove_file(&r.path);
    }
    for e in errors {
        println!("ERROR {e}");
    }
    println!("{}", if complete { "every picture in every file" } else { "PICTURES MISSING" });
    Ok(())
}
