//! Outputs that join a running take, and new projects (Mac: `Tests/EditTimelineTests.swift`,
//! `Tests/SmartCutTests.swift`).

use mc_model::edit::*;
use mc_model::smart_cut::{Span, TakeActivity};
use mc_model::{Project, Uuid};
use std::collections::HashSet;

const S: EditTime = TICKS;

fn movie(name: &str, seconds: f64, sources: &[Uuid]) -> MediaItem {
    let mut m = MediaItem::new(name, MediaKind::Movie, &format!("/tmp/{name}.mp4"));
    m.video_duration = ticks(seconds);
    m.audio_duration = ticks(seconds);
    m.width = 1920;
    m.height = 1080;
    let mut a = AudioTrackInfo::new(2, "Mix");
    a.source_ids = sources.to_vec();
    m.audio_tracks = vec![a];
    m
}

fn sound(name: &str, seconds: f64, sources: &[Uuid]) -> MediaItem {
    let mut m = MediaItem::new(name, MediaKind::Audio, &format!("/tmp/{name}.m4a"));
    m.audio_duration = ticks(seconds);
    let mut a = AudioTrackInfo::new(1, "Mix");
    a.source_ids = sources.to_vec();
    m.audio_tracks = vec![a];
    m
}

fn clips_of<'a>(t: &'a EditTimeline, name: &str, kind: TrackKind) -> Vec<&'a EditClip> {
    let mut v: Vec<&EditClip> = t.clips.iter().filter(|c| c.media_id().and_then(|m| t.media(m)).is_some_and(|m| m.name == name) && c.content.track_kind() == kind).collect();
    v.sort_by_key(|c| c.start);
    v
}

#[test]
fn an_output_that_joined_the_take_starts_where_it_joined() {
    let mic = Uuid::new_v4();
    let take = Uuid::new_v4();
    // Recorded from the start
    let mut first = movie("Take", 8.0, &[mic]);
    first.output_id = Some(Uuid::new_v4());
    first.video_start = ticks(0.1);
    // Joined 2 s later with the microphone only, the camera wired up 1.5 s after that: it went on
    // in a second file.
    let late = Uuid::new_v4();
    let mut sound_file = sound("Late", 1.5, &[mic]);
    sound_file.output_id = Some(late);
    sound_file.take_offset = ticks(2.0);
    let mut picture = movie("Late", 4.5, &[mic]);
    picture.output_id = Some(late);
    picture.take_offset = ticks(3.5);

    let mut t = EditTimeline::default();
    t.append_take(&[first, sound_file, picture], take);
    // The take begins with its first picture; the late files lie where they joined
    assert_eq!(clips_of(&t, "Take", TrackKind::Video)[0].start, 0);
    assert_eq!(clips_of(&t, "Late", TrackKind::Audio).iter().map(|c| c.start).collect::<Vec<_>>(), vec![ticks(1.9), ticks(3.4)]);
    assert_eq!(clips_of(&t, "Late", TrackKind::Video)[0].start, ticks(3.4));
    // One track per output: its two files follow each other on the same tracks
    assert_eq!(clips_of(&t, "Late", TrackKind::Audio).iter().map(|c| c.track_id).collect::<HashSet<_>>().len(), 1);
    assert_eq!(t.video_tracks().len(), 2);
    // The take's file has the microphone already; the copy in the late files stays silent, but
    // not because of each other.
    assert_eq!(clips_of(&t, "Take", TrackKind::Audio).iter().map(|c| c.is_enabled).collect::<Vec<_>>(), vec![true]);
    assert_eq!(clips_of(&t, "Late", TrackKind::Audio).iter().map(|c| c.is_enabled).collect::<Vec<_>>(), vec![false, false]);
}

#[test]
fn files_of_one_output_dont_silence_each_other() {
    let mic = Uuid::new_v4();
    let output = Uuid::new_v4();
    let mut first = sound("Voice", 2.0, &[mic]);
    first.output_id = Some(output);
    let mut second = movie("Voice", 3.0, &[mic]);
    second.output_id = Some(output);
    second.take_offset = ticks(2.0);
    let mut t = EditTimeline::default();
    t.append_take(&[first, second], Uuid::new_v4());
    let mut sounds: Vec<&EditClip> = t.clips.iter().filter(|c| c.content.track_kind() == TrackKind::Audio).collect();
    sounds.sort_by_key(|c| c.start);
    assert_eq!(sounds.iter().map(|c| c.is_enabled).collect::<Vec<_>>(), vec![true, true]);
    assert_eq!(sounds.iter().map(|c| c.start).collect::<Vec<_>>(), vec![0, ticks(2.0)]);
    assert_eq!(sounds.iter().map(|c| c.track_id).collect::<HashSet<_>>().len(), 1);
}

#[test]
fn files_given_in_any_order_land_in_the_order_of_the_take() {
    // The engine reports a take's files sorted by output name: a late file may come first.
    let (early, late) = (Uuid::new_v4(), Uuid::new_v4());
    let mut a = movie("A late", 4.0, &[]);
    a.output_id = Some(late);
    a.take_offset = ticks(6.0);
    let mut b = movie("B early", 10.0, &[]);
    b.output_id = Some(early);
    let mut t = EditTimeline::default();
    t.append_take(&[a, b], Uuid::new_v4());
    assert_eq!(clips_of(&t, "B early", TrackKind::Video)[0].start, 0);
    assert_eq!(clips_of(&t, "A late", TrackKind::Video)[0].start, ticks(6.0));
    assert_eq!(t.duration(), ticks(10.0));
}

#[test]
fn a_file_that_joined_the_take_later_shows_its_own_activity() {
    // The output of window A came 10 s after the start: its file begins there and lies there in
    // the edit; the times in the log are take times.
    let (take, window_a, output_a) = (Uuid::new_v4(), Uuid::new_v4(), Uuid::new_v4());
    let mut late = movie("Window A", 20.0, &[]);
    late.take_id = Some(take);
    late.output_id = Some(output_a);
    late.take_offset = 10 * S;
    let mut t = EditTimeline::default();
    let ids = t.append_take(&[late], take);
    let picture = t.clips.iter().find(|c| ids.contains(&c.id) && c.content.track_kind() == TrackKind::Video).unwrap().clone();
    assert_eq!(picture.start, 0, "the take's only file starts the take");
    let mut log = TakeActivity::new(take);
    log.pictures = [(output_a, vec![window_a])].into();
    log.windows = vec![Span { source: window_a, start: 12.0, end: 15.0 }];
    // 2 s into the file, 3 s long – not 12 s into it
    let ranges: Vec<(EditTime, EditTime)> = t.activity(&picture, &[log]).iter().map(|r| (r.start, r.end)).collect();
    assert_eq!(ranges, vec![(2 * S, 5 * S)]);
    // The offset is saved with the edit
    let saved: EditTimeline = serde_json::from_str(&serde_json::to_string(&t).unwrap()).unwrap();
    assert_eq!(saved.media[0].take_offset, 10 * S);
}

#[test]
fn an_edit_saved_before_files_could_join_still_opens() {
    let mut t = EditTimeline::default();
    t.append_take(&[movie("Old", 3.0, &[])], Uuid::new_v4());
    let mut json: serde_json::Value = serde_json::to_value(&t).unwrap();
    let media = json["media"][0].as_object_mut().unwrap();
    let key = media.keys().find(|k| k.to_lowercase().replace('_', "") == "takeoffset").cloned().expect("the offset is written");
    media.remove(&key);
    let read: EditTimeline = serde_json::from_value(json).unwrap();
    assert_eq!(read.media[0].take_offset, 0);
    assert_eq!(read.clips.len(), t.clips.len());
}

/// A new project never shares a folder with another one's recordings.
#[test]
fn a_new_project_gets_a_folder_without_recordings() {
    let base = std::env::temp_dir().join(format!("new-project-{}", Uuid::new_v4()));
    let interview = base.join("Interview");
    std::fs::create_dir_all(&interview).unwrap();
    assert_eq!(mc_model::naming::fresh_name("Interview", Some(&base)), "Interview", "an empty folder is free");
    std::fs::write(interview.join("Camera 2026-12-01 09-00-00.mp4"), b"").unwrap();
    assert_eq!(mc_model::naming::fresh_name("Interview", Some(&base)), "Interview 2");
    assert_eq!(mc_model::naming::fresh_name("Podcast", Some(&base)), "Podcast");
    assert_eq!(mc_model::naming::fresh_name("Interview", None), "Interview", "no recordings folder chosen yet");
    // hidden files (a file manager's own) are no recordings
    let podcast = base.join("Podcast");
    std::fs::create_dir_all(&podcast).unwrap();
    std::fs::write(podcast.join(".directory"), b"").unwrap();
    assert_eq!(mc_model::naming::fresh_name("Podcast", Some(&base)), "Podcast");
    let _ = std::fs::remove_dir_all(&base);

    let existing: HashSet<String> = [mc_model::project::untitled_name() + " 1", mc_model::project::untitled_name() + " 2"].into();
    assert_eq!(mc_model::naming::next_untitled(&existing), mc_model::project::untitled_name() + " 3");

    let p = Project::new("Interview 2");
    assert_eq!(p.name, "Interview 2");
    assert!(p.edit.clips.is_empty() && p.edit.imported_takes.is_empty(), "the edit starts empty");
    assert_eq!(p.recording_folder_name, None);
}

/// The number has to survive the cut to 120 characters, or every candidate names the same folder
/// and the search never ends.
#[test]
fn a_very_long_name_still_gets_a_folder_of_its_own() {
    let base = std::env::temp_dir().join(format!("new-project-long-{}", Uuid::new_v4()));
    let long = "x".repeat(130);
    for taken in [long.clone(), format!("{} 2", "x".repeat(118))] {
        let folder = base.join(mc_model::naming::sanitize(&taken));
        std::fs::create_dir_all(&folder).unwrap();
        std::fs::write(folder.join("Camera 2026-12-01 09-00-00.mp4"), b"").unwrap();
    }
    // On a thread of its own: an endless search fails the test instead of hanging it
    let (tx, rx) = std::sync::mpsc::channel();
    let (name, at) = (long.clone(), base.clone());
    std::thread::spawn(move || {
        let _ = tx.send(mc_model::naming::fresh_name(&name, Some(&at)));
    });
    let fresh = rx.recv_timeout(std::time::Duration::from_secs(5)).expect("the search for a free name ends");
    assert_eq!(fresh, format!("{} 3", "x".repeat(118)), "shortened so that the number stays");
    assert!(!base.join(mc_model::naming::sanitize(&fresh)).exists());
    let _ = std::fs::remove_dir_all(&base);
}

/// A name that leaves no folder name (only dots) has no folder to compare: the recordings folder
/// itself is not it.
#[test]
fn a_name_without_a_folder_name_is_not_taken_for_the_recordings_folder() {
    let base = std::env::temp_dir().join(format!("new-project-dots-{}", Uuid::new_v4()));
    std::fs::create_dir_all(base.join("Interview")).unwrap();
    assert_eq!(mc_model::naming::sanitize("..."), "");
    assert_eq!(mc_model::naming::fresh_name("...", Some(&base)), "...");
    let _ = std::fs::remove_dir_all(&base);
}

fn upright(name: &str, seconds: f64) -> MediaItem {
    let mut m = movie(name, seconds, &[]);
    m.width = 1080;
    m.height = 1920;
    m
}

/// A file in the other format lies on a hidden track of its own: a file placed after it must not
/// land there and cut it.
#[test]
fn a_file_in_the_other_format_keeps_its_hidden_track_to_itself() {
    let mut main = movie("Main", 10.0, &[]);
    main.output_id = Some(Uuid::new_v4());
    let mut vertical = upright("Vertical", 10.0);
    vertical.output_id = Some(Uuid::new_v4());
    // A third output in the edit's format joined 5 s into the take
    let mut wide = movie("Wide", 5.0, &[]);
    wide.output_id = Some(Uuid::new_v4());
    wide.take_offset = ticks(5.0);
    let mut t = EditTimeline::default();
    t.append_take(&[main, vertical, wide], Uuid::new_v4());
    let hidden = clips_of(&t, "Vertical", TrackKind::Video);
    assert_eq!(hidden.iter().map(|c| (c.start, c.duration)).collect::<Vec<_>>(), vec![(0, ticks(10.0))], "whole, not cut where the third file begins");
    assert!(t.track(hidden[0].track_id).unwrap().is_off);
    let joined = clips_of(&t, "Wide", TrackKind::Video);
    assert_eq!(joined.len(), 1);
    assert_ne!(joined[0].track_id, hidden[0].track_id);
    assert!(!t.track(joined[0].track_id).unwrap().is_off, "the joined camera is to be seen");
    assert!(!t.track(clips_of(&t, "Main", TrackKind::Video)[0].track_id).unwrap().is_off);
}

/// The file the take begins with decides the edit's format – not the one whose name sorts first.
#[test]
fn the_first_file_of_the_take_decides_the_format() {
    let mut alpha = upright("Alpha", 5.0);
    alpha.output_id = Some(Uuid::new_v4());
    alpha.take_offset = ticks(5.0);
    let mut main = movie("Main", 10.0, &[]);
    main.output_id = Some(Uuid::new_v4());
    let mut t = EditTimeline::default();
    t.append_take(&[alpha, main], Uuid::new_v4());
    assert_eq!(t.settings.orientation, mc_model::settings::Orientation::Landscape);
    assert!(!t.track(clips_of(&t, "Main", TrackKind::Video)[0].track_id).unwrap().is_off, "the take's picture is to be seen");
    assert!(t.track(clips_of(&t, "Alpha", TrackKind::Video)[0].track_id).unwrap().is_off);
}

/// Where an output went on in a new file, the two files meet: the first clip is not cut back to a
/// whole frame while the second begins at its exact place.
#[test]
fn an_output_that_went_on_in_a_new_file_leaves_no_hole() {
    let output = Uuid::new_v4();
    let mut first = movie("Cam", 10.013, &[]);
    first.output_id = Some(output);
    let mut second = movie("Cam", 8.0, &[]);
    second.output_id = Some(output);
    second.take_offset = ticks(10.013);
    let mut t = EditTimeline::default();
    t.append_take(&[first, second], Uuid::new_v4());
    for kind in [TrackKind::Video, TrackKind::Audio] {
        let clips = clips_of(&t, "Cam", kind);
        assert_eq!(clips.len(), 2);
        assert_eq!(clips[0].track_id, clips[1].track_id);
        assert_eq!(clips[0].end(), clips[1].start, "{kind:?}: no hole between the two files");
        assert!(clips[0].source_start + clips[0].duration <= ticks(10.013), "not beyond the first file's material");
    }

    // A sound file that went on as a movie (the picture cable came later), as in the docs' run
    let late = Uuid::new_v4();
    let mut voice = sound("Late", 1.79, &[]);
    voice.output_id = Some(late);
    voice.take_offset = ticks(2.27);
    let mut picture = movie("Late", 6.0, &[]);
    picture.output_id = Some(late);
    picture.take_offset = ticks(4.05);
    let mut t = EditTimeline::default();
    t.append_take(&[voice, picture], Uuid::new_v4());
    let sounds = clips_of(&t, "Late", TrackKind::Audio);
    assert_eq!(sounds.len(), 2);
    assert_eq!(sounds[0].end(), sounds[1].start);

    // A real pause between the files stays one: nothing is stretched over it
    let paused = Uuid::new_v4();
    let mut before = movie("Paused", 4.0, &[]);
    before.output_id = Some(paused);
    let mut after = movie("Paused", 4.0, &[]);
    after.output_id = Some(paused);
    after.take_offset = ticks(6.0);
    let mut t = EditTimeline::default();
    t.append_take(&[before, after], Uuid::new_v4());
    let clips = clips_of(&t, "Paused", TrackKind::Video);
    assert_eq!((clips[0].end(), clips[1].start), (ticks(4.0), ticks(6.0)));
}
