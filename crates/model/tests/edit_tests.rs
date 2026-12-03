//! Portiert aus `Tests/EditTimelineTests.swift`.

use mc_model::composition::LayoutPreset;
use mc_model::edit::*;
use mc_model::settings::{Orientation, OutputResolution, TextOverlaySettings};
use mc_model::{Project, Uuid};
use std::collections::HashSet;

const S: EditTime = TICKS;

fn set(ids: &[Uuid]) -> HashSet<Uuid> {
    ids.iter().copied().collect()
}

fn movie_with(name: &str, seconds: f64, audio: Vec<Vec<Uuid>>, w: u32, h: u32) -> MediaItem {
    let mut m = MediaItem::new(name, MediaKind::Movie, &format!("C:/tmp/{name}.mp4"));
    m.video_duration = ticks(seconds);
    m.audio_duration = ticks(seconds);
    m.width = w;
    m.height = h;
    m.audio_tracks = audio
        .into_iter()
        .enumerate()
        .map(|(i, src)| {
            let mut a = AudioTrackInfo::new(i as i32 + 2, "Mix");
            a.source_ids = src;
            a
        })
        .collect();
    m
}

fn movie(name: &str, seconds: f64) -> MediaItem {
    movie_with(name, seconds, vec![vec![]], 1920, 1080)
}

fn timeline(items: &[MediaItem]) -> (EditTimeline, Vec<Vec<Uuid>>) {
    let mut t = EditTimeline::default();
    let mut ids = Vec::new();
    for i in items {
        let d = t.duration();
        ids.push(t.insert(i, d, 0, 0));
    }
    (t, ids)
}

#[test]
fn movie_with_sound_becomes_linked_pair() {
    let (t, ids) = timeline(&[movie("Clip", 10.0)]);
    assert_eq!(ids[0].len(), 2);
    assert_eq!(t.video_tracks().len(), 1);
    assert_eq!(t.audio_tracks().len(), 1);
    let a = t.clip(ids[0][0]).unwrap();
    let b = t.clip(ids[0][1]).unwrap();
    assert!(a.link_id.is_some());
    assert_eq!(a.link_id, b.link_id);
    assert_eq!(t.duration(), 10 * S);
}

#[test]
fn toggle_link_unlinks_and_links() {
    let (mut t, ids) = timeline(&[movie("Clip", 10.0)]);
    assert!(!t.linking_links(&set(&[ids[0][0]])));
    t.toggle_link(&set(&[ids[0][0]]));
    assert!(t.clips.iter().all(|c| c.link_id.is_none()));
    t.toggle_link(&set(&ids[0]));
    assert_eq!(t.clips.iter().filter_map(|c| c.link_id).collect::<HashSet<_>>().len(), 1);
}

#[test]
fn linking_merges_groups_and_one_cut_goes_through_all() {
    let mut t = EditTimeline::default();
    let first = t.insert(&movie("A", 10.0), 0, 0, 0);
    let other = t.insert(&movie("B", 10.0), 2 * S, 1, 1);
    assert!(t.linking_links(&set(&[first[0], other[0]])));
    t.toggle_link(&set(&[first[0], other[0]]));
    assert_eq!(t.clips.iter().filter_map(|c| c.link_id).collect::<HashSet<_>>().len(), 1);
    assert_eq!(t.with_linked(&set(&[first[0]])).len(), 4);
    let rights = t.split(5 * S, &set(&[first[0]]));
    assert_eq!(rights.len(), 4);
    assert_eq!(t.clips.len(), 8);
    t.move_clips(&set(&[rights[0]]), S, 0, TrackKind::Video);
    assert!(rights.iter().all(|r| t.clip(*r).unwrap().start == 6 * S));
}

#[test]
fn moving_video_moves_linked_audio_and_keeps_its_track() {
    let (mut t, ids) = timeline(&[movie("Clip", 10.0)]);
    let video = ids[0][0];
    t.move_clips(&set(&[video]), 2 * S, 1, TrackKind::Video);
    assert!(t.clips.iter().all(|c| c.start == 2 * S));
    assert_eq!(t.video_tracks().len(), 2);
    assert_eq!(t.clip(video).unwrap().track_id, t.video_tracks()[1].id);
    assert_eq!(t.clips.iter().find(|c| c.content.track_kind() == TrackKind::Audio).unwrap().track_id, t.audio_tracks()[0].id);
}

#[test]
fn moving_over_another_clip_overwrites_it() {
    let (mut t, ids) = timeline(&[movie("A", 10.0), movie("B", 10.0)]);
    t.toggle_link(&set(&ids[1]));
    t.move_clips(&set(&[ids[1][0]]), -5 * S, 0, TrackKind::Video);
    let v = t.clips_on(t.video_tracks()[0].id);
    assert_eq!(v.len(), 2);
    assert_eq!(v[0].end(), 5 * S);
    assert_eq!(v[1].start, 5 * S);
}

#[test]
fn move_cannot_go_before_zero() {
    let (mut t, ids) = timeline(&[movie("Clip", 10.0)]);
    t.move_clips(&set(&ids[0]), -5 * S, 0, TrackKind::Video);
    assert!(t.clips.iter().all(|c| c.start == 0));
}

#[test]
fn trim_is_limited_by_media() {
    let (mut t, ids) = timeline(&[movie("Clip", 10.0)]);
    let v = ids[0][0];
    assert_eq!(t.trim(v, ClipEdge::Trailing, 20 * S), Some(10 * S));
    assert_eq!(t.trim(v, ClipEdge::Leading, 3 * S), Some(3 * S));
    let c = t.clip(v).unwrap();
    assert_eq!(c.source_start, 3 * S);
    assert_eq!(c.duration, 7 * S);
    assert_eq!(t.partners(v)[0].start, 3 * S);
    assert_eq!(t.trim(v, ClipEdge::Leading, -10 * S), Some(0));
}

#[test]
fn trim_stops_at_neighbor() {
    let (mut t, ids) = timeline(&[movie("A", 4.0), movie("B", 10.0)]);
    t.trim(ids[1][0], ClipEdge::Leading, 6 * S);
    assert_eq!(t.trim(ids[1][0], ClipEdge::Leading, S), Some(4 * S));
}

#[test]
fn pictures_can_be_any_length() {
    let mut t = EditTimeline::default();
    let mut p = MediaItem::new("Logo", MediaKind::Image, "C:/tmp/logo.png");
    p.width = 800;
    p.height = 600;
    let ids = t.insert(&p, 0, 0, 0);
    assert_eq!(t.trim(ids[0], ClipEdge::Trailing, 60 * S), Some(60 * S));
}

#[test]
fn split_cuts_linked_clips_and_pairs_the_halves() {
    let (mut t, ids) = timeline(&[movie("Clip", 10.0)]);
    let rights = t.split(4 * S, &set(&[ids[0][0]]));
    assert_eq!(rights.len(), 2);
    let h: Vec<&EditClip> = rights.iter().map(|r| t.clip(*r).unwrap()).collect();
    assert!(h.iter().all(|c| c.start == 4 * S && c.source_start == 4 * S));
    assert!(h[0].link_id.is_some());
    assert_eq!(h[0].link_id, h[1].link_id);
    assert_ne!(h[0].link_id, t.clip(ids[0][0]).unwrap().link_id);
}

#[test]
fn split_without_selection_cuts_all_unlocked_tracks() {
    let (mut t, _) = timeline(&[movie("Clip", 10.0)]);
    let a = t.audio_tracks()[0].id;
    t.update_track(a, |x| x.is_locked = true);
    t.split(5 * S, &HashSet::new());
    assert_eq!(t.clips_on(t.video_tracks()[0].id).len(), 2);
    assert_eq!(t.clips_on(a).len(), 1);
}

#[test]
fn ripple_delete_closes_gap_on_free_tracks() {
    let (mut t, ids) = timeline(&[movie("A", 4.0), movie("B", 6.0)]);
    t.delete(&set(&[ids[0][0]]), true);
    assert_eq!(t.clips.len(), 2);
    assert!(t.clips.iter().all(|c| c.start == 0));
}

#[test]
fn ripple_keeps_tracks_with_content_in_range() {
    let (mut t, ids) = timeline(&[movie("A", 4.0), movie("B", 6.0)]);
    let mut music = MediaItem::new("Music", MediaKind::Audio, "C:/tmp/music.m4a");
    music.audio_duration = 30 * S;
    music.audio_tracks = vec![AudioTrackInfo::new(1, "Music")];
    t.insert(&music, 0, 0, 1);
    t.delete(&set(&[ids[0][0]]), true);
    let bed = t.clips_on(t.audio_tracks()[1].id);
    assert_eq!(bed[0].start, 0);
    assert_eq!(bed[0].duration, 30 * S);
    assert_eq!(t.clip(ids[1][0]).unwrap().start, 0);
}

#[test]
fn delete_range_cuts_all_tracks_and_closes() {
    let (mut t, _) = timeline(&[movie("Clip", 10.0)]);
    t.delete_range(2 * S, 5 * S);
    let v = t.clips_on(t.video_tracks()[0].id);
    assert_eq!(v.iter().map(|c| c.start).collect::<Vec<_>>(), vec![0, 2 * S]);
    assert_eq!(v.iter().map(|c| c.duration).collect::<Vec<_>>(), vec![2 * S, 5 * S]);
    assert_eq!(v[1].source_start, 5 * S);
    assert_eq!(t.duration(), 7 * S);
    let a = t.clips_on(t.audio_tracks()[0].id);
    assert_eq!(a.iter().map(|c| c.start).collect::<Vec<_>>(), vec![0, 2 * S]);
}

#[test]
fn close_gap() {
    let (mut t, ids) = timeline(&[movie("A", 4.0)]);
    t.insert(&movie("B", 10.0), 8 * S, 0, 0);
    let v = t.video_tracks()[0].id;
    assert!(t.gap(v, 6 * S).is_some());
    t.close_gap(v, 6 * S);
    assert_eq!(t.clips_on(v).iter().map(|c| c.start).collect::<Vec<_>>(), vec![0, 4 * S]);
    assert!(t.clip(ids[0][0]).is_some());
}

#[test]
fn closing_a_gap_keeps_linked_sound_in_sync() {
    // A (0–4 s) und B (8–18 s), Bild und Ton verknüpft. Nur A's Bild fehlt bei 2–4 s (sein Ton
    // läuft dort weiter), die Bildspur hat also eine Lücke von 2 bis 8 s.
    let (mut t, ids) = timeline(&[movie("A", 4.0)]);
    let b = t.insert(&movie("B", 10.0), 8 * S, 0, 0);
    let video = t.video_tracks()[0].id;
    t.toggle_link(&set(&[ids[0][0]]));
    t.split(2 * S, &set(&[ids[0][0]]));
    let tail = t.clips_on(video).iter().find(|c| c.start == 2 * S).unwrap().id;
    t.delete(&set(&[tail]), false);
    assert!(t.gap(video, 5 * S).is_some());

    t.close_gap(video, 5 * S);
    let (picture, sound) = (t.clip(b[0]).unwrap().start, t.clip(b[1]).unwrap().start);
    assert_eq!(picture, sound, "B's picture and sound stay together");
    assert_eq!(sound, 4 * S, "as far as A's sound lets them: right after it");
}

#[test]
fn transition_needs_adjacent_clip_and_fits_both_clips() {
    let (mut t, ids) = timeline(&[movie("A", 4.0), movie("B", 6.0)]);
    t.add_transition(ClipTransition::new(TransitionKind::Wipe, 20 * S), &set(&[ids[1][0]]));
    let inc = t.clip(ids[1][0]).unwrap();
    assert_eq!(inc.transition.unwrap().kind, TransitionKind::Wipe);
    assert_eq!(inc.transition.unwrap().duration, 4 * S);
    assert_eq!(t.clip(ids[1][1]).unwrap().transition.unwrap().kind, TransitionKind::Dissolve);
    t.move_clips(&set(&[ids[1][0]]), 2 * S, 0, TrackKind::Video);
    assert!(t.clip(ids[1][0]).unwrap().transition.is_none());
}

#[test]
fn transition_without_neighbor_fades_instead() {
    let (mut t, ids) = timeline(&[movie("Clip", 10.0)]);
    t.add_transition(ClipTransition::new(TransitionKind::Dissolve, S), &set(&[ids[0][0]]));
    let c = t.clip(ids[0][0]).unwrap();
    assert!(c.transition.is_none());
    assert_eq!(c.fade_in, S);
    assert_eq!(c.fade_out, S);
}

#[test]
fn transition_handles_report_missing_material() {
    let (mut t, ids) = timeline(&[movie("A", 4.0), movie("B", 6.0)]);
    t.add_transition(ClipTransition::new(TransitionKind::Dissolve, S), &set(&[ids[1][0]]));
    assert_eq!(t.transition_handles(t.clip(ids[1][0]).unwrap()), (0, 0));
    let (mut single, _) = timeline(&[movie("Clip", 10.0)]);
    let right = single.split(5 * S, &HashSet::new());
    single.add_transition(ClipTransition::new(TransitionKind::Dissolve, S), &set(&[right[0]]));
    assert_eq!(single.transition_handles(single.clip(right[0]).unwrap()), (S / 2, S / 2));
}

#[test]
fn scenes_follow_tracks() {
    let (mut t, _) = timeline(&[movie("A", 10.0)]);
    t.insert(&movie("B", 10.0), 0, 1, 1);
    let scene = t.add_scene(0, Some(LayoutPreset::SideBySide), None);
    assert_eq!(t.scene(scene).unwrap().layout.layers.len(), 2);
    t.insert(&movie("C", 10.0), 0, 2, 2);
    assert_eq!(t.scene(scene).unwrap().layout.sources(), t.layout_track_ids());
    assert_eq!(t.scene(scene).unwrap().layout.preset, Some(LayoutPreset::SideBySide));
}

#[test]
fn titles_are_not_arranged() {
    let (mut t, _) = timeline(&[movie("Clip", 10.0)]);
    let title = TextOverlaySettings { title: "Hello".into(), ..Default::default() };
    t.insert_overlay(ClipContent::Title(title), S, 4 * S, None);
    assert_eq!(t.video_tracks().len(), 2);
    assert_eq!(t.layout_track_ids().len(), 1);
}

#[test]
fn take_import_syncs_files_and_silences_the_same_microphone() {
    let mic = Uuid::new_v4();
    let mut first = movie_with("Camera 1", 10.0, vec![vec![mic]], 1920, 1080);
    first.video_start = 20;
    let mut second = movie_with("Camera 2", 10.0, vec![vec![mic]], 1920, 1080);
    second.video_start = 40;
    let mut t = EditTimeline::default();
    let take = Uuid::new_v4();
    let created = t.append_take(&[first.clone(), second], take);
    assert_eq!(created.len(), 4);
    assert_eq!(t.video_tracks().len(), 2);
    assert_eq!(t.clips.iter().filter(|c| c.content.track_kind() == TrackKind::Audio && c.is_enabled).count(), 1);
    assert_eq!(t.clips.iter().map(|c| c.start - c.source_start).collect::<HashSet<_>>(), HashSet::from([-20]));
    assert_eq!(t.clips.iter().map(|c| c.start).min(), Some(0));
    assert_eq!(t.scenes.len(), 1);
    assert_eq!(t.scenes[0].layout.preset, Some(LayoutPreset::Single));
    assert!(t.append_take(&[first], take).is_empty());
}

#[test]
fn second_take_is_appended() {
    let mut t = EditTimeline::default();
    t.append_take(&[movie("A", 5.0)], Uuid::new_v4());
    t.append_take(&[movie("B", 3.0)], Uuid::new_v4());
    assert_eq!(t.duration(), 8 * S);
    assert_eq!(t.video_tracks().len(), 1);
}

#[test]
fn portrait_file_in_landscape_edit_goes_on_hidden_track() {
    let mut t = EditTimeline::default();
    t.append_take(&[movie("Wide", 10.0), movie_with("Tall", 10.0, vec![vec![]], 1080, 1920)], Uuid::new_v4());
    assert_eq!(t.settings.orientation, Orientation::Landscape);
    assert_eq!(t.video_tracks().len(), 2);
    assert!(t.video_tracks()[1].is_off);
}

#[test]
fn format_comes_from_first_recording() {
    let mut t = EditTimeline::default();
    let mut tall = movie_with("Tall", 10.0, vec![vec![]], 1080, 1920);
    tall.frame_rate = 29.97;
    t.append_take(&[tall], Uuid::new_v4());
    assert_eq!(t.settings.orientation, Orientation::Portrait);
    assert_eq!(t.settings.resolution, OutputResolution::Hd1080);
    assert_eq!(t.settings.frame_rate, 30);
}

#[test]
fn timeline_survives_saving() {
    let (mut t, ids) = timeline(&[movie("A", 4.0), movie("B", 10.0)]);
    let mut tr = ClipTransition::new(TransitionKind::Push, ClipTransition::DEFAULT_DURATION);
    tr.direction = TransitionDirection::Up;
    t.add_transition(tr, &set(&[ids[1][0]]));
    t.add_scene(S, Some(LayoutPreset::Single), None);
    let title = TextOverlaySettings { title: "Hello".into(), ..Default::default() };
    t.insert_overlay(ClipContent::Title(title), 0, 4 * S, None);
    let mut p = Project::default();
    p.edit = t.clone();
    let back = Project::from_json(&p.to_json()).unwrap();
    assert_eq!(back.edit, t);
}

#[test]
fn old_project_files_have_empty_edit() {
    let json = r#"{"name":"Old","nodes":[],"connections":[],"canvasOffset":[0,0],"canvasZoom":1}"#;
    let p = Project::from_json(json).unwrap();
    assert!(p.edit.is_empty());
    assert!(p.recording_folder_name.is_none());
}

#[test]
fn damaged_clips_are_dropped() {
    let (t, _) = timeline(&[movie("A", 4.0)]);
    let mut v = serde_json::to_value(&t).unwrap();
    v["clips"].as_array_mut().unwrap().push(serde_json::json!({"id": Uuid::new_v4(), "trackID": "kaputt"}));
    v["media"] = serde_json::json!([]);
    let back: EditTimeline = serde_json::from_value(v).unwrap();
    assert!(back.clips.is_empty(), "clips without media are gone");
}

#[test]
fn snap_shift_finds_nearest_target() {
    assert_eq!(EditTimeline::snap_shift(&[98, 300], &[0, 100, 310], 5), Some((2, 100)));
    assert_eq!(EditTimeline::snap_shift(&[50], &[0, 100], 5), None);
}

#[test]
fn a_scenes_arrangement_can_be_copied_to_another() {
    let mut t = EditTimeline::default();
    t.insert(&movie("A", 10.0), 0, 0, 0);
    t.insert(&movie("B", 10.0), 0, 1, 1);
    let tracks: Vec<Uuid> = t.video_tracks().iter().map(|x| x.id).collect();
    let source = t.add_scene(0, Some(LayoutPreset::PictureInPicture), Some(tracks[1]));
    let target = t.add_scene(5 * S, Some(LayoutPreset::Single), Some(tracks[0]));
    t.update_scene(source, |s| s.layout.style.corner_radius = 0.04);
    t.update_scene(target, |s| s.layout.transition_duration = 1.2);

    let copied = t.scene(source).unwrap().layout.clone();
    t.set_arrangement(target, &copied);
    let pasted = t.scene(target).unwrap();
    assert_eq!(pasted.layout.preset, Some(LayoutPreset::PictureInPicture));
    assert_eq!(pasted.layout.primary_source_id, Some(tracks[1]));
    assert_eq!(pasted.layout.style.corner_radius, 0.04);
    let frames = |id| t.scene(id).unwrap().layout.layers.iter().map(|l| l.frame).collect::<Vec<_>>();
    assert_eq!(frames(target), frames(source));
    assert_eq!(pasted.time, 5 * S, "the scene stays where it is");
    assert_eq!(pasted.layout.transition_duration, 1.2, "and keeps how long its change takes");
}

// ---------- Found by the review before the repository went public ----------

fn on_track(t: &EditTimeline, track: Uuid) -> Vec<(EditTime, EditTime)> {
    let mut v: Vec<(EditTime, EditTime)> = t.clips.iter().filter(|c| c.track_id == track).map(|c| (c.start, c.end())).collect();
    v.sort();
    v
}

fn no_clips_on_each_other(t: &EditTimeline) -> bool {
    t.tracks.iter().all(|track| {
        let clips = on_track(t, track.id);
        clips.windows(2).all(|pair| pair[0].1 <= pair[1].0)
    })
}

/// Clips dragged together change rows together: clamped at the first track clip by clip, two
/// that lay above each other ended on one track, on top of each other.
#[test]
fn clips_dragged_together_keep_their_rows_apart() {
    let mut t = EditTimeline::default();
    let ids = t.insert(&movie_with("One", 10.0, vec![], 1920, 1080), 0, 0, 0);
    let more = t.insert(&movie_with("Two", 10.0, vec![], 1920, 1080), 0, 1, 0);
    let (v1, v2) = (t.video_tracks()[0].id, t.video_tracks()[1].id);
    let both = set(&[ids[0], more[0]]);
    t.move_clips(&both, 0, -1, TrackKind::Video);
    assert!(no_clips_on_each_other(&t), "V1 {:?}, V2 {:?}", on_track(&t, v1), on_track(&t, v2));
    assert_eq!((on_track(&t, v1).len(), on_track(&t, v2).len()), (1, 1), "the lower one cannot go further down, so neither moves a row");
    // Up they both go, by the same number of rows
    t.move_clips(&both, 0, 1, TrackKind::Video);
    assert!(no_clips_on_each_other(&t));
    assert_eq!(t.video_tracks().len(), 3);
    assert_eq!((on_track(&t, t.video_tracks()[1].id).len(), on_track(&t, t.video_tracks()[2].id).len()), (1, 1));
}

/// A recording with two sound tracks, linked: the lower sound dragged up alone must not land on
/// the sound it is linked with (they move together in time, so they would lie on each other).
#[test]
fn a_clip_is_not_dragged_onto_one_it_is_linked_with() {
    let mut t = EditTimeline::default();
    let ids = t.insert(&movie_with("Take", 30.0, vec![vec![Uuid::new_v4()], vec![Uuid::new_v4()]], 1920, 1080), 0, 0, 0);
    let sounds: Vec<Uuid> = ids.iter().copied().filter(|id| t.clip(*id).unwrap().content.track_kind() == TrackKind::Audio).collect();
    assert_eq!(sounds.len(), 2);
    let lower = sounds.iter().copied().max_by_key(|id| t.track_index(t.clip(*id).unwrap().track_id)).unwrap();
    t.move_clips(&set(&[lower]), 2 * S, -1, TrackKind::Audio);
    assert!(no_clips_on_each_other(&t));
    assert_eq!(t.clips.len(), 3, "nothing was cut away");
    assert!(t.clips.iter().all(|c| c.start == 2 * S && c.duration == 30 * S), "moved in time, all three");
}

/// "Cut Out Range" through a picture and its sound: what is left on the right still belongs
/// together, as after a split.
#[test]
fn cutting_out_a_range_keeps_picture_and_sound_together_on_both_sides() {
    let mut t = EditTimeline::default();
    t.insert(&movie_with("Take", 10.0, vec![vec![Uuid::new_v4()]], 1920, 1080), 0, 0, 0);
    t.delete_range(2 * S, 5 * S);
    let left: Vec<&EditClip> = t.clips.iter().filter(|c| c.start == 0).collect();
    let right: Vec<&EditClip> = t.clips.iter().filter(|c| c.start == 2 * S).collect();
    assert_eq!((left.len(), right.len()), (2, 2));
    assert!(left[0].link_id.is_some() && left[0].link_id == left[1].link_id);
    assert!(right[0].link_id.is_some() && right[0].link_id == right[1].link_id, "the right halves are linked with each other");
    assert_ne!(left[0].link_id, right[0].link_id, "… and not with the left ones");
    // moved, the right picture takes its sound along
    let picture = right.iter().find(|c| c.content.track_kind() == TrackKind::Video).unwrap().id;
    t.move_clips(&set(&[picture]), 3 * S, 0, TrackKind::Video);
    assert_eq!(t.clips.iter().filter(|c| c.start == 5 * S).count(), 2);
}
