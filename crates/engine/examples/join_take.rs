//! Trial run: file outputs that join a running take (Mac: `--selftest-join`).
//! One output records from the start. After 2 s a second one comes along with sound only, after
//! 3.5 s it gets a picture too (it goes on in a new file), after 5.5 s a third one joins and is
//! deleted again after 7 s. Then: where do the files lie in the take and in the edit, do the two
//! files of one output meet, and do flashes and beeps of all files fall on the same moments?
//! `cargo run -p mc-engine --example join_take --release -- [keep]`
//! The files go into the trial folder (or `MULTICORDER_RECORDINGS`) and are removed afterwards,
//! unless `keep` is given.

use mc_engine::engine::Engine;
use mc_model::edit::{seconds, ticks, EditTimeline, MediaItem, TrackKind};
use mc_model::{Media, NodeKind, Project};
use std::time::Duration;

/// How far a flash may be from its beep (as in `formats`), and a file's from another file's.
const SYNC_LIMIT_MS: f64 = 12.0;

fn main() -> anyhow::Result<()> {
    let keep = std::env::args().any(|a| a == "keep");
    mc_model::i18n::set_lang(mc_model::i18n::Lang::En);
    mc_engine::locations::use_test_folder();
    let mut engine = Engine::new()?;
    let mut p = Project::new("Joining");
    let pattern = p.add_node(NodeKind::TestPattern, None, [0.0, 0.0]);
    let tone = p.add_node(NodeKind::TestTone, None, [0.0, 0.0]);
    let first = p.add_node(NodeKind::FileRecorder, Some("From the start"), [0.0, 0.0]);
    p.connect(pattern, first, Media::Video).unwrap();
    p.connect(tone, first, Media::Audio).unwrap();
    engine.apply(&p);
    std::thread::sleep(Duration::from_secs(1));
    engine.start_recording(&p)?;
    let wait_until = |engine: &Engine, t: f64| {
        while engine.recording_time().unwrap_or(0.0) < t {
            std::thread::sleep(Duration::from_millis(5));
        }
    };

    wait_until(&engine, 2.0);
    let late = p.add_node(NodeKind::FileRecorder, Some("Later"), [0.0, 0.0]);
    p.connect(tone, late, Media::Audio).unwrap();
    let began = std::time::Instant::now();
    engine.apply(&p);
    println!("after 2 s: {} files running (joining took {:.0} ms)", engine.recording_files().len(), began.elapsed().as_secs_f64() * 1e3);

    wait_until(&engine, 3.5);
    p.connect(pattern, late, Media::Video).unwrap();
    let began = std::time::Instant::now();
    engine.apply(&p);
    println!("after 3.5 s: {} files running (joining took {:.0} ms)", engine.recording_files().len(), began.elapsed().as_secs_f64() * 1e3);

    wait_until(&engine, 5.5);
    let third = p.add_node(NodeKind::FileRecorder, Some("Third"), [0.0, 0.0]);
    p.connect(pattern, third, Media::Video).unwrap();
    p.connect(tone, third, Media::Audio).unwrap();
    let began = std::time::Instant::now();
    engine.apply(&p);
    println!("after 5.5 s: {} files running (joining took {:.0} ms)", engine.recording_files().len(), began.elapsed().as_secs_f64() * 1e3);

    wait_until(&engine, 7.0);
    p.remove_node(third);
    engine.apply(&p);
    println!("after 7 s (Third deleted): {} files running", engine.recording_files().len());

    wait_until(&engine, 8.5);
    let (results, errors) = engine.stop_recording();
    for e in errors.iter().chain(engine.notices.iter()) {
        println!("ERROR: {e}");
    }
    let mut items = Vec::new();
    let take = results.iter().find_map(|r| r.take_id).unwrap();
    for r in &results {
        let mut item = mc_engine::media::probe(&r.path)?;
        item.name = r.output_name.clone();
        item.take_id = Some(take);
        item.output_id = Some(r.output);
        item.take_offset = ticks(r.take_offset);
        if item.audio_tracks.len() == r.audio_track_sources.len() {
            for (i, t) in item.audio_tracks.iter_mut().enumerate() {
                t.source_ids = r.audio_track_sources[i].clone();
            }
        }
        println!(
            "{:<15} {:<40} from {:5.2} s into the take | picture {:5.2}+{:5.2} s, sound {:5.2}+{:5.2} s | {} of {} pictures dropped {}",
            r.output_name,
            r.path.file_name().unwrap().to_string_lossy(),
            r.take_offset,
            seconds(item.video_start),
            seconds(item.video_duration),
            seconds(item.audio_start),
            seconds(item.audio_duration),
            r.dropped_frames,
            r.video_frames + r.dropped_frames,
            r.error.clone().unwrap_or_default()
        );
        items.push(item);
    }
    let mut timeline = EditTimeline::default();
    timeline.append_take(&items, take);
    let mut clips: Vec<_> = timeline.clips.iter().collect();
    clips.sort_by_key(|c| (timeline.tracks.iter().position(|t| t.id == c.track_id), c.start));
    println!("In the edit:");
    for c in clips {
        let media = c.media_id().and_then(|m| timeline.media(m)).unwrap();
        let kind = if c.content.track_kind() == TrackKind::Video { "picture" } else { "sound  " };
        let track = timeline.tracks.iter().position(|t| t.id == c.track_id).unwrap();
        println!("  track {track} {kind} {:<15} {:5.2} – {:5.2} s{}", media.name, seconds(c.start), seconds(c.end()), if c.is_enabled { "" } else { " (off)" });
    }

    // Flashes and beeps on the clock of the take: a file's own time plus where it joined
    let mut flashes: Vec<(String, Vec<f64>)> = Vec::new();
    let mut beeps: Vec<(String, Vec<f64>)> = Vec::new();
    let mut in_sync = true;
    for (r, item) in results.iter().zip(&items) {
        let label = format!("{} @{:.2}", r.output_name, r.take_offset);
        let series = mc_engine::sync_check::events(&r.path)?;
        // A beep lasts 0.1 s: one that was sounding already when the file began is found where the
        // file begins, not where the beep began – left out.
        let on_the_take = |name: &str| series.iter().find(|s| s.0 == name).map(|s| s.1.iter().filter(|t| **t > 0.15).map(|t| t + r.take_offset).collect::<Vec<f64>>()).unwrap_or_default();
        let (picture, sound) = (on_the_take("Bildschirm"), on_the_take("Mikrofon"));
        if item.has_video() && !picture.is_empty() && !sound.is_empty() {
            let apart: Vec<f64> = picture.iter().filter_map(|f| nearest(&sound, *f)).collect();
            let (min, max) = (apart.iter().copied().fold(f64::MAX, f64::min), apart.iter().copied().fold(f64::MIN, f64::max));
            println!("  {label}: picture − sound {min:+.0} to {max:+.0} ms, {} flashes", apart.len());
            in_sync &= apart.iter().all(|d| d.abs() <= SYNC_LIMIT_MS);
        }
        if item.has_video() {
            flashes.push((label.clone(), picture));
        }
        beeps.push((label, sound));
    }
    let across = |what: &str, all: &[(String, Vec<f64>)], limit: f64| -> bool {
        let Some((first_name, reference)) = all.first() else { return true };
        let mut ok = true;
        for (name, times) in &all[1..] {
            let apart: Vec<f64> = times.iter().filter_map(|t| nearest(reference, *t)).collect();
            if apart.is_empty() {
                println!("  {what} of {name}: none to compare with {first_name}");
                continue;
            }
            let (min, max) = (apart.iter().copied().fold(f64::MAX, f64::min), apart.iter().copied().fold(f64::MIN, f64::max));
            println!("  {what} of {name} against {first_name}: {min:+.0} to {max:+.0} ms, {} compared", apart.len());
            ok &= apart.iter().all(|d| d.abs() <= limit);
        }
        ok
    };
    println!("Across the files, on the clock of the take:");
    let beeps_agree = across("beeps", &beeps, 3.0);
    let flashes_agree = across("flashes", &flashes, SYNC_LIMIT_MS);

    if !keep {
        for r in &results {
            let _ = std::fs::remove_file(&r.path);
        }
    }

    // What has to hold
    let file = |name: &str, n: usize| items.iter().filter(|i| i.name == name).nth(n).unwrap_or_else(|| panic!("file {n} of {name} is missing"));
    let end = |i: &MediaItem| seconds(i.take_offset + i.audio_start + i.audio_duration);
    assert!(errors.is_empty() && engine.notices.is_empty(), "no errors");
    assert_eq!(results.len(), 4, "four files: From the start, Later (sound), Later (picture and sound), Third");
    assert!(results.iter().all(|r| r.error.is_none()));
    assert!(results.iter().all(|r| r.take_id == Some(take)), "all of one take");
    assert_eq!(file("From the start", 0).take_offset, 0);
    let (sound, picture) = (file("Later", 0), file("Later", 1));
    assert!(!sound.has_video() && picture.has_video(), "first sound only, then with a picture");
    assert!((2.0..2.8).contains(&seconds(sound.take_offset)), "joins after about 2 s");
    assert!((3.5..4.3).contains(&seconds(picture.take_offset)));
    let gap = seconds(picture.take_offset + picture.audio_start) - end(sound);
    println!("Later: the first file's sound ends {:.0} ms before the second one's begins", gap * 1e3);
    assert!(gap.abs() < 0.05, "the two files meet");
    let third = file("Third", 0);
    assert!((5.5..6.3).contains(&seconds(third.take_offset)));
    // Its sound is mixed 0.12 s behind real time and no longer arrives once it is deleted; the picture reaches that far
    let picture_end = seconds(third.take_offset + third.video_start + third.video_duration);
    assert!((6.85..7.3).contains(&picture_end) && (6.7..7.3).contains(&end(third)), "ends where the output was deleted: picture {picture_end:.2}, sound {:.2}", end(third));
    // Picture and sound of each file reach equally far (the deleted one excepted, see above)
    for i in items.iter().filter(|i| i.has_video() && i.name != "Third") {
        let (picture, sound) = (seconds(i.video_start + i.video_duration), seconds(i.audio_start + i.audio_duration));
        assert!((picture - sound).abs() < 0.1, "{}: picture to {picture:.2} s, sound to {sound:.2} s", i.name);
    }
    let total = end(file("From the start", 0));
    assert!((8.4..9.0).contains(&total), "the take is about 8.5 s long: {total:.2}");
    assert!((end(picture) - total).abs() < 0.06, "all running files end together: {:.2} / {:.2}", end(picture), total);
    // In the edit: the late files lie where they joined, the two of one output on the same tracks
    let start_of = |name: &str, kind: TrackKind, n: usize| {
        let mut v: Vec<_> = timeline.clips.iter().filter(|c| c.content.track_kind() == kind && c.media_id().and_then(|m| timeline.media(m)).is_some_and(|m| m.name == name)).collect();
        v.sort_by_key(|c| c.start);
        v.get(n).map(|c| (seconds(c.start), c.track_id))
    };
    let (first_sound, second_sound) = (start_of("Later", TrackKind::Audio, 0).unwrap(), start_of("Later", TrackKind::Audio, 1).unwrap());
    assert!((first_sound.0 - seconds(sound.take_offset)).abs() < 0.15, "in the edit where it joined: {:.2}", first_sound.0);
    assert_eq!(first_sound.1, second_sound.1, "the two files of one output share their track");
    assert!(results.iter().all(|r| r.dropped_frames <= 1), "no pictures lost while others joined");
    assert!(beeps_agree, "beeps of all files fall on the same moments of the take");
    assert!(flashes_agree, "flashes of all files fall on the same moments of the take");
    assert!(in_sync, "every flash within {SYNC_LIMIT_MS} ms of its beep");
    println!("All in order.");
    Ok(())
}

/// How far `t` is from the nearest of `others`, in milliseconds (None: none within 0.4 s).
fn nearest(others: &[f64], t: f64) -> Option<f64> {
    others.iter().map(|u| (t - u) * 1000.0).filter(|d| d.abs() < 400.0).min_by(|a, b| a.abs().total_cmp(&b.abs()))
}
