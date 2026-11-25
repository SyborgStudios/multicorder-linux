//! Outputs that show other outputs (the stream of what the file records, a second file of the
//! first one's picture, a file showing two others) or a compositing (the recording and the stream
//! it is sent to): does every picture of what is shown arrive exactly once?
//! Nothing is recorded; each case runs several times, because whether pictures get shown twice or
//! left out depends on how the outputs happen to start. Pictures an output left out because it was
//! still busy with its last one are counted apart ("too late"): that is the computer not keeping
//! up – run this on a quiet machine – and not the outputs being out of step.
//! `cargo run -p mc-engine --example chain --release -- [runs] [seconds] [only]`
//! `only`: just the cases whose name contains this.

use mc_engine::engine::Engine;
use mc_model::{Media, NodeKind, Project, Uuid};
use std::time::Duration;

#[derive(Clone, Copy, PartialEq)]
enum Expect {
    /// Every picture of the outputs before arrives exactly once
    EveryPictureOnce,
    /// The rates have no common step: the output draws by its own clock, as outputs always did
    OwnClock,
    /// The output before has nothing to show: the one behind keeps drawing at its rate
    FullRateAlone,
}

/// A graph of outputs by their frame rates: each entry is an output and the entries it shows
/// (by position; none: the test picture). `effect`: a mirror effect before the second output.
struct Case {
    name: &'static str,
    outputs: &'static [(u32, &'static [usize])],
    effect: bool,
    picture: bool,
    /// The first entry is a compositing node instead of an output
    compositing: bool,
    expect: Expect,
}

const fn case(name: &'static str, outputs: &'static [(u32, &'static [usize])], expect: Expect) -> Case {
    Case { name, outputs, effect: false, picture: true, compositing: false, expect }
}

fn main() -> anyhow::Result<()> {
    let runs: usize = std::env::args().nth(1).and_then(|s| s.parse().ok()).unwrap_or(8);
    let secs: f64 = std::env::args().nth(2).and_then(|s| s.parse().ok()).unwrap_or(3.0);
    let only = std::env::args().nth(3);
    let mut engine = Engine::new()?;
    println!("graphics: {}", engine.gpu.description());
    use Expect::*;
    let cases = [
        case("30 → 30", &[(30, &[]), (30, &[0])], EveryPictureOnce),
        case("60 → 60", &[(60, &[]), (60, &[0])], EveryPictureOnce),
        case("60 → 30", &[(60, &[]), (30, &[0])], EveryPictureOnce),
        case("30 → 60", &[(30, &[]), (60, &[0])], EveryPictureOnce),
        case("30 → 30 → 30", &[(30, &[]), (30, &[0]), (30, &[1])], EveryPictureOnce),
        Case { effect: true, ..case("30 → effect → 30", &[(30, &[]), (30, &[0])], EveryPictureOnce) },
        case("two of 30 → 30", &[(30, &[]), (30, &[]), (30, &[0, 1])], EveryPictureOnce),
        case("three of 30 → 30", &[(30, &[]), (30, &[]), (30, &[]), (30, &[0, 1, 2])], EveryPictureOnce),
        case("30 and 60 → 30", &[(30, &[]), (60, &[]), (30, &[0, 1])], EveryPictureOnce),
        case("30 and 60 → 60", &[(30, &[]), (60, &[]), (60, &[0, 1])], EveryPictureOnce),
        case("30 → 30, both → 30", &[(30, &[]), (30, &[0]), (30, &[0, 1])], EveryPictureOnce),
        case("25 → 30 (no common step)", &[(25, &[]), (30, &[0])], OwnClock),
        Case { picture: false, ..case("30 without a picture → 30", &[(30, &[]), (30, &[0])], FullRateAlone) },
        Case { compositing: true, ..case("compositing 30 → 30", &[(30, &[]), (30, &[0])], EveryPictureOnce) },
        Case { compositing: true, ..case("compositing 30 → 30 and 30", &[(30, &[]), (30, &[0]), (30, &[0])], EveryPictureOnce) },
        Case { compositing: true, ..case("compositing 60 → 30 and 60", &[(60, &[]), (30, &[0]), (60, &[0])], EveryPictureOnce) },
        Case { compositing: true, ..case("compositing 30 → 30 → 30", &[(30, &[]), (30, &[0]), (30, &[1])], EveryPictureOnce) },
    ];
    let mut failed = Vec::new();
    for c in cases.iter().filter(|c| only.as_ref().is_none_or(|o| c.name.contains(o.as_str()))) {
        let (mut frames, mut repeated, mut skipped, mut late, mut bad_runs) = (0, 0, 0, 0, 0);
        let mut full_rate = 0.0;
        for _ in 0..runs {
            let mut p = Project::new("Chain");
            let pattern = p.add_node(NodeKind::TestPattern, None, [0.0, 0.0]);
            let mut outputs: Vec<Uuid> = Vec::new();
            let mut following = Vec::new();
            for (i, (fps, shows)) in c.outputs.iter().enumerate() {
                let kind = if c.compositing && i == 0 { NodeKind::Compositing } else { NodeKind::FileRecorder };
                let out = p.add_node(kind, Some(&format!("Output {}", i + 1)), [0.0, 0.0]);
                let settings = &mut p.node_mut(out).unwrap().settings;
                settings.file_recorder.frame_rate = *fps;
                settings.compositing.frame_rate = *fps;
                let mut inputs: Vec<Uuid> = shows.iter().map(|s| outputs[*s]).collect();
                if c.effect && i == 1 {
                    let mirror = p.add_node(NodeKind::MirrorEffect, None, [0.0, 0.0]);
                    p.connect(inputs[0], mirror, Media::Video).map_err(|e| anyhow::anyhow!("{e:?}"))?;
                    inputs[0] = mirror;
                }
                if inputs.is_empty() && c.picture {
                    inputs.push(pattern);
                }
                for input in inputs {
                    p.connect(input, out, Media::Video).map_err(|e| anyhow::anyhow!("{e:?}"))?;
                }
                if !shows.is_empty() {
                    following.push((out, *fps));
                }
                outputs.push(out);
            }
            engine.apply(&p);
            // The first second is the start: outputs come up one after the other
            std::thread::sleep(Duration::from_secs(1));
            let counts = |engine: &Engine| following.iter().map(|(id, _)| engine.output(*id).map(|o| o.cadence.counts()).unwrap_or_default()).collect::<Vec<_>>();
            let before = counts(&engine);
            std::thread::sleep(Duration::from_secs_f64(secs));
            let after = counts(&engine);
            let mut bad = false;
            for (b, a) in before.iter().zip(&after) {
                frames += a.0 - b.0;
                repeated += a.1 - b.1;
                skipped += a.2 - b.2;
                late += a.3 - b.3;
                bad |= a.1 > b.1 || a.2 > b.2;
            }
            bad_runs += usize::from(bad);
            full_rate += following.iter().map(|(_, fps)| secs * *fps as f64).sum::<f64>();
            // Everything down again, so that the next run starts afresh
            engine.apply(&Project::new("Empty"));
            std::thread::sleep(Duration::from_millis(150));
        }
        let too_late = if late > 0 { format!(" ({late} too late)") } else { String::new() };
        println!("{:28} {runs} runs: {frames} pictures, {repeated} shown twice, {skipped} left out, {bad_runs} runs affected{too_late}", c.name);
        let in_order = match c.expect {
            EveryPictureOnce => frames > 0 && repeated + skipped == 0,
            OwnClock => frames == 0,
            FullRateAlone => (frames as f64 - full_rate).abs() < 0.03 * full_rate && skipped == 0,
        };
        if !in_order {
            failed.push(c.name);
        }
    }
    if failed.is_empty() {
        println!("all in order");
        Ok(())
    } else {
        anyhow::bail!("failed: {failed:?}")
    }
}
