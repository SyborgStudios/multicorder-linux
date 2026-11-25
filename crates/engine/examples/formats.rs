//! Trial run of the file output in all its shapes: containers, codecs, track layouts, portrait,
//! sound only, several files at once, an output chained into another, one showing two others, a
//! compositing sent to two files.
//! Each case records test picture and test tone for a few seconds, then the file is probed and its
//! sync measured: every flash of the picture – in its left and in its right half – has to lie
//! within 12 ms of its beep, and none may be missing.
//! `cargo run -p mc-engine --example formats --release -- folder [seconds] [only]`
//! `only`: just the cases whose name contains this (`files` for the ones with several files).
//! Three files with pictures at once is real work for a small computer: on a busy one, flashes
//! come late in all of them.

use mc_engine::engine::Engine;
use mc_model::settings::{AudioCodec, AudioTracks, Container, FileRecorderSettings, Orientation, OutputResolution, VideoCodec};
use mc_model::{Media, NodeKind, Project, Uuid};
use std::time::Duration;

struct Case {
    name: &'static str,
    video: bool,
    /// Number of test tones wired to the file (separate tracks need more than one to mean anything)
    tones: usize,
    settings: FileRecorderSettings,
}

fn file(p: &mut Project, name: &str, folder: &str, settings: &FileRecorderSettings) -> Uuid {
    let id = p.add_node(NodeKind::FileRecorder, Some(name), [0.0, 0.0]);
    let s = &mut p.node_mut(id).unwrap().settings.file_recorder;
    *s = settings.clone();
    s.folder = Some(folder.to_string());
    id
}

/// Flashes of the picture against the beeps of the sound, in milliseconds
struct Sync {
    min: f64,
    max: f64,
    events: usize,
}

/// How far a flash may be from its beep: less than a picture at 60 per second
const SYNC_LIMIT_MS: f64 = 12.0;

/// The left and the right half of the picture, each against the sound (the test picture fills
/// both; side by side, they are two pictures).
fn measure(path: &std::path::Path) -> Option<[Sync; 2]> {
    let (_, offsets) = mc_engine::sync_check::measure(path).ok()?;
    let half = |name: &str| -> Option<Sync> {
        let o = offsets.iter().find(|o| o.a == name && o.b == "Mikrofon")?;
        Some(Sync { min: o.min, max: o.max, events: o.events })
    };
    let halves = [half("Bildschirm")?, half("Kamera")?];
    let show = |s: &Sync| format!("{:+.0} to {:+.0} ms, {} flashes", s.min, s.max, s.events);
    println!("      sync: left {} | right {}", show(&halves[0]), show(&halves[1]));
    Some(halves)
}

/// Prints what was written and says whether it is in order; the number of flashes found in each
/// file with a picture goes into `events`.
fn report(results: Vec<mc_engine::file_sink::RecordingResult>, errors: Vec<String>, expected_events: usize, events: &mut Vec<usize>) -> bool {
    let mut ok = errors.is_empty();
    for e in errors {
        println!("    ERROR {e}");
    }
    for r in results {
        let name = r.path.file_name().unwrap_or_default().to_string_lossy().to_string();
        println!("    {name}: {:.2} s, {:.2} MB, {} dropped, tracks {:?}{}", r.duration, r.bytes as f64 / 1e6, r.dropped_frames, r.audio_track_enabled, r.error.as_ref().map(|e| format!(", ERROR {e}")).unwrap_or_default());
        ok &= r.error.is_none() && r.bytes > 1000 && r.dropped_frames == 0;
        let mut has_picture = false;
        match mc_engine::media::probe(&r.path) {
            Ok(i) => {
                has_picture = i.width > 0;
                println!(
                    "      probed: {}×{} @ {:.0} fps, picture {:.2}+{:.2} s, sound {:.2}+{:.2} s, {} audio track(s)",
                    i.width,
                    i.height,
                    i.frame_rate,
                    mc_model::edit::seconds(i.video_start),
                    mc_model::edit::seconds(i.video_duration),
                    mc_model::edit::seconds(i.audio_start),
                    mc_model::edit::seconds(i.audio_duration),
                    i.audio_tracks.len()
                )
            }
            Err(e) => {
                ok = false;
                println!("      probe failed: {e:#}");
            }
        }
        // The sync check reads MP4 and MOV with a picture; sound-only files have nothing to compare
        if has_picture {
            match measure(&r.path) {
                Some(halves) => {
                    events.push(halves[0].events.min(halves[1].events));
                    for sync in halves {
                        if sync.min.abs() > SYNC_LIMIT_MS || sync.max.abs() > SYNC_LIMIT_MS {
                            println!("      OUT OF SYNC: a flash more than {SYNC_LIMIT_MS} ms from its beep");
                            ok = false;
                        }
                        if sync.events < expected_events {
                            println!("      FLASHES MISSING: {} found, at least {expected_events} expected", sync.events);
                            ok = false;
                        }
                    }
                }
                None => {
                    events.push(0);
                    println!("      SYNC NOT MEASURABLE: no flash of the picture near a beep");
                    ok = false;
                }
            }
        }
    }
    ok
}

fn main() -> anyhow::Result<()> {
    let folder = std::env::args().nth(1).ok_or_else(|| anyhow::anyhow!("usage: formats folder [seconds]"))?;
    let secs: f64 = std::env::args().nth(2).and_then(|s| s.parse().ok()).unwrap_or(4.0);
    let only = std::env::args().nth(3);
    let wanted = |name: &str| only.as_ref().is_none_or(|o| name.contains(o.as_str()));
    let mut ran = 0;
    let base = FileRecorderSettings::default();
    let cases = [
        Case { name: "MP4 H.264 AAC mix", video: true, tones: 1, settings: base.clone() },
        Case { name: "MP4 HEVC AAC separate tracks", video: true, tones: 2, settings: FileRecorderSettings { video_codec: VideoCodec::Hevc, audio_tracks: AudioTracks::Separate, ..base.clone() } },
        Case { name: "MOV H.264 PCM mix and separate", video: true, tones: 2, settings: FileRecorderSettings { audio_codec: AudioCodec::Pcm, audio_tracks: AudioTracks::MixAndSeparate, ..base.clone() } },
        Case { name: "MOV HEVC AAC", video: true, tones: 1, settings: FileRecorderSettings { container: Container::Mov, video_codec: VideoCodec::Hevc, ..base.clone() } },
        Case { name: "portrait 1080×1920", video: true, tones: 1, settings: FileRecorderSettings { orientation: Orientation::Portrait, ..base.clone() } },
        Case { name: "720p at 60 fps", video: true, tones: 1, settings: FileRecorderSettings { resolution: OutputResolution::Hd720, frame_rate: 60, ..base.clone() } },
        Case { name: "1440p", video: true, tones: 1, settings: FileRecorderSettings { resolution: OutputResolution::Qhd1440, ..base.clone() } },
        Case { name: "sound only, AAC (M4A)", video: false, tones: 1, settings: base.clone() },
        Case { name: "sound only, PCM (WAV)", video: false, tones: 1, settings: FileRecorderSettings { audio_codec: AudioCodec::Pcm, ..base.clone() } },
        Case { name: "sound only, AAC, two separate tracks", video: false, tones: 2, settings: FileRecorderSettings { audio_tracks: AudioTracks::Separate, ..base.clone() } },
    ];
    let mut engine = Engine::new()?;
    println!("graphics: {}", engine.gpu.description());
    println!("encoders: H.264 {:?}, HEVC {:?}, AAC {:?}", mc_engine::encode::video_encoder(VideoCodec::H264), mc_engine::encode::video_encoder(VideoCodec::Hevc), mc_engine::encode::aac_encoder());
    // One flash and beep every full second; the one at either end may be cut off
    let expected_events = (secs.floor() as usize).saturating_sub(1);
    let mut failed = Vec::new();
    for case in cases.iter().filter(|c| wanted(c.name)) {
        ran += 1;
        println!("== {}", case.name);
        let mut p = Project::new(case.name);
        let out = file(&mut p, "Take", &folder, &case.settings);
        if case.video {
            let pattern = p.add_node(NodeKind::TestPattern, None, [0.0, 0.0]);
            p.connect(pattern, out, Media::Video).map_err(|e| anyhow::anyhow!("{e:?}"))?;
        }
        for i in 0..case.tones {
            let tone = p.add_node(NodeKind::TestTone, Some(&format!("Tone {}", i + 1)), [0.0, 0.0]);
            p.connect(tone, out, Media::Audio).map_err(|e| anyhow::anyhow!("{e:?}"))?;
        }
        engine.apply(&p);
        std::thread::sleep(Duration::from_millis(1200));
        match engine.start_recording(&p) {
            Ok(_) => {
                std::thread::sleep(Duration::from_secs_f64(secs));
                let (results, errors) = engine.stop_recording();
                if results.is_empty() || !report(results, errors, expected_events, &mut Vec::new()) {
                    failed.push(case.name);
                }
            }
            Err(e) => {
                println!("    ERROR {e:#}");
                failed.push(case.name);
            }
        }
    }

    if wanted("three files at once, one of them chained") {
        ran += 1;
        // Two files at once from the same sources, and a third that records what the first one shows
        // (a chained output): one session, so all three start and stop on the same instant.
        println!("== three files at once, one of them chained");
        let mut p = Project::new("At once");
        let pattern = p.add_node(NodeKind::TestPattern, None, [0.0, 0.0]);
        let tone = p.add_node(NodeKind::TestTone, None, [0.0, 0.0]);
        let a = file(&mut p, "A", &folder, &base);
        let b = file(&mut p, "B", &folder, &FileRecorderSettings { resolution: OutputResolution::Hd720, ..base.clone() });
        let c = file(&mut p, "C chained", &folder, &base);
        for out in [a, b] {
            p.connect(pattern, out, Media::Video).map_err(|e| anyhow::anyhow!("{e:?}"))?;
            p.connect(tone, out, Media::Audio).map_err(|e| anyhow::anyhow!("{e:?}"))?;
        }
        p.connect(a, c, Media::Video).map_err(|e| anyhow::anyhow!("{e:?}"))?;
        p.connect(a, c, Media::Audio).map_err(|e| anyhow::anyhow!("{e:?}"))?;
        engine.apply(&p);
        std::thread::sleep(Duration::from_millis(1500));
        engine.start_recording(&p)?;
        std::thread::sleep(Duration::from_secs_f64(secs / 2.0));
        engine.toggle_pause();
        std::thread::sleep(Duration::from_secs(1));
        engine.toggle_pause();
        std::thread::sleep(Duration::from_secs_f64(secs / 2.0));
        let (results, errors) = engine.stop_recording();
        let durations: Vec<f64> = results.iter().map(|r| r.duration).collect();
        let same_length = durations.iter().all(|d| (d - durations[0]).abs() < 0.05);
        let mut events = Vec::new();
        let in_order = results.len() == 3 && report(results, errors, expected_events, &mut events);
        // The chained file shows what the first one shows: every flash of the first, none left out
        let same_events = events.iter().all(|n| *n == events[0]);
        if !in_order || !same_length || !same_events {
            failed.push("three files at once");
        }
        println!("    lengths {durations:.3?} – {}", if same_length { "equal" } else { "DIFFERENT" });
        println!("    flashes {events:?} – {}", if same_events { "equal" } else { "DIFFERENT" });
    }

    if wanted("a file showing two other files side by side") {
        ran += 1;
        // A file that shows two other files side by side: each half is one of them, and each has to
        // be as much in sync as the file it comes from.
        println!("== a file showing two other files side by side");
        let mut p = Project::new("Side by side");
        let pattern = p.add_node(NodeKind::TestPattern, None, [0.0, 0.0]);
        let tone = p.add_node(NodeKind::TestTone, None, [0.0, 0.0]);
        // (small pictures: this case is about keeping step, not about how much the computer can do)
        let small = FileRecorderSettings { resolution: OutputResolution::Hd720, ..base.clone() };
        let a = file(&mut p, "A", &folder, &small);
        let b = file(&mut p, "B", &folder, &small);
        let c = file(&mut p, "C both", &folder, &small);
        for out in [a, b] {
            p.connect(pattern, out, Media::Video).map_err(|e| anyhow::anyhow!("{e:?}"))?;
            p.connect(tone, out, Media::Audio).map_err(|e| anyhow::anyhow!("{e:?}"))?;
            p.connect(out, c, Media::Video).map_err(|e| anyhow::anyhow!("{e:?}"))?;
        }
        p.connect(a, c, Media::Audio).map_err(|e| anyhow::anyhow!("{e:?}"))?;
        p.node_mut(c).unwrap().composition.apply(mc_model::composition::LayoutPreset::SideBySide, Some(a), false);
        engine.apply(&p);
        std::thread::sleep(Duration::from_millis(1500));
        engine.start_recording(&p)?;
        std::thread::sleep(Duration::from_secs_f64(secs));
        let (results, errors) = engine.stop_recording();
        let mut events = Vec::new();
        let in_order = results.len() == 3 && report(results, errors, expected_events, &mut events);
        let same_events = events.iter().all(|n| *n == events[0]);
        if !in_order || !same_events {
            failed.push("a file showing two others");
        }
        println!("    flashes {events:?} – {}", if same_events { "equal" } else { "DIFFERENT" });
    }

    if wanted("a compositing sent to two files") {
        ran += 1;
        // Combined once, used twice: picture and tone go into a compositing, and two files take
        // its picture and its mix ("Send To"). Each has to be as much in sync as a file fed directly.
        println!("== a compositing sent to two files");
        let mut p = Project::new("Compositing");
        let pattern = p.add_node(NodeKind::TestPattern, None, [0.0, 0.0]);
        let tone = p.add_node(NodeKind::TestTone, None, [0.0, 0.0]);
        let compositing = p.add_node(NodeKind::Compositing, None, [0.0, 0.0]);
        p.connect(pattern, compositing, Media::Video).map_err(|e| anyhow::anyhow!("{e:?}"))?;
        p.connect(tone, compositing, Media::Audio).map_err(|e| anyhow::anyhow!("{e:?}"))?;
        let a = file(&mut p, "A of the compositing", &folder, &base);
        let b = file(&mut p, "B of the compositing", &folder, &FileRecorderSettings { resolution: OutputResolution::Hd720, ..base.clone() });
        for out in [a, b] {
            p.connect(compositing, out, Media::Video).map_err(|e| anyhow::anyhow!("{e:?}"))?;
            p.connect(compositing, out, Media::Audio).map_err(|e| anyhow::anyhow!("{e:?}"))?;
        }
        engine.apply(&p);
        std::thread::sleep(Duration::from_millis(1500));
        engine.start_recording(&p)?;
        std::thread::sleep(Duration::from_secs_f64(secs));
        let (results, errors) = engine.stop_recording();
        let durations: Vec<f64> = results.iter().map(|r| r.duration).collect();
        let same_length = durations.iter().all(|d| (d - durations[0]).abs() < 0.05);
        let mut events = Vec::new();
        let in_order = results.len() == 2 && report(results, errors, expected_events, &mut events);
        let same_events = events.iter().all(|n| *n == events[0]);
        if !in_order || !same_length || !same_events {
            failed.push("a compositing sent to two files");
        }
        println!("    lengths {durations:.3?} – {}", if same_length { "equal" } else { "DIFFERENT" });
        println!("    flashes {events:?} – {}", if same_events { "equal" } else { "DIFFERENT" });
        // Without anything behind it, a compositing records nothing: Record says what it needs
        for id in [a, b] {
            p.remove_node(id);
        }
        engine.apply(&p);
        match engine.start_recording(&p) {
            Ok(_) => {
                let _ = engine.stop_recording();
                println!("    RECORDED without a recording");
                failed.push("a compositing alone must not record");
            }
            Err(e) => println!("    alone: “{e:#}”"),
        }
    }

    println!();
    if failed.is_empty() {
        println!("{ran} of {ran} case(s) passed");
        Ok(())
    } else {
        anyhow::bail!("failed: {failed:?}")
    }
}
