//! "Normalize Audio" in the edit (Mac: `Tests/AudioNormalizationTests.swift`).

use mc_model::edit::*;
use mc_model::normalize::{gain_text, integrated_loudness, AudioNormalization, Measure, Piece, Scope, SoundLevel};
use mc_model::Uuid;

/// An even sound: 400 ms blocks at `lufs`, with a peak of `peak_db`.
fn level(lufs: f64, peak_db: f64) -> SoundLevel {
    let mean_square = 10f64.powf((lufs + 0.691) / 10.0);
    SoundLevel { blocks: vec![mean_square; 97], peak: 10f32.powf(peak_db as f32 / 20.0) }
}

fn piece(clip_id: Uuid, gain_db: f64, level: SoundLevel) -> Piece {
    Piece { clip_id, gain_db, level }
}

fn near(value: Option<&f64>, expected: f64) -> bool {
    value.is_some_and(|v| (v - expected).abs() <= 0.05)
}

#[test]
fn each_clip_reaches_the_target() {
    let (quiet, loud) = (Uuid::new_v4(), Uuid::new_v4());
    let settings = AudioNormalization { measure: Measure::Loudness, target: -16.0, scope: Scope::EachClip };
    let outcome = settings.outcome(&[piece(quiet, 0.0, level(-30.0, -20.0)), piece(loud, -3.0, level(-12.0, -2.0))]);
    assert!(near(outcome.gains.get(&quiet), 14.0));
    assert!(near(outcome.gains.get(&loud), -4.0), "measured as recorded, whatever the clip's volume was");
    assert_eq!(outcome.over_full_scale, 0);
}

#[test]
fn all_together_keeps_the_balance() {
    let (quiet, loud) = (Uuid::new_v4(), Uuid::new_v4());
    let settings = AudioNormalization { measure: Measure::Loudness, target: -16.0, scope: Scope::Together };
    // Two clips equally loud at −20 LUFS: together still −20 → both up 4 dB, the one set 6 dB
    // lower stays 6 dB below.
    let outcome = settings.outcome(&[piece(quiet, -6.0, level(-14.0, -6.0)), piece(loud, 0.0, level(-20.0, -10.0))]);
    assert!(near(outcome.gains.get(&quiet), -2.0));
    assert!(near(outcome.gains.get(&loud), 4.0));
}

#[test]
fn peak_together_brings_the_highest_peak_to_the_target() {
    let (quiet, loud) = (Uuid::new_v4(), Uuid::new_v4());
    let settings = AudioNormalization { measure: Measure::Peak, target: -1.0, scope: Scope::Together };
    let outcome = settings.outcome(&[piece(quiet, 0.0, level(-30.0, -18.0)), piece(loud, 2.0, level(-20.0, -9.0))]);
    assert!(near(outcome.gains.get(&loud), 8.0), "−9 + 2 = −7 dBFS: 6 dB more to −1");
    assert!(near(outcome.gains.get(&quiet), 6.0));
}

#[test]
fn silence_and_too_much_are_reported() {
    let (silent, short, quiet, loud) = (Uuid::new_v4(), Uuid::new_v4(), Uuid::new_v4(), Uuid::new_v4());
    let settings = AudioNormalization { measure: Measure::Loudness, target: -14.0, scope: Scope::EachClip };
    let outcome = settings.outcome(&[
        piece(silent, 0.0, SoundLevel { blocks: vec![], peak: 0.0 }),
        piece(short, 0.0, SoundLevel { blocks: vec![], peak: 0.5 }),
        piece(quiet, 0.0, level(-50.0, -40.0)),
        piece(loud, 0.0, level(-20.0, -3.0)),
    ]);
    assert_eq!(outcome.skipped, 2, "silent, and too short for a loudness");
    assert_eq!(outcome.gains.get(&silent), None);
    assert_eq!(outcome.gains.get(&quiet), Some(&MAX_CLIP_GAIN_DB));
    assert_eq!(outcome.limited, 1);
    assert_eq!(outcome.over_full_scale, 1, "−3 dBFS turned up 6 dB");
}

#[test]
fn clips_at_the_target_stay_as_they_are() {
    let settings = AudioNormalization { measure: Measure::Loudness, target: -16.0, scope: Scope::EachClip };
    let outcome = settings.outcome(&[piece(Uuid::new_v4(), 4.0, level(-20.0, -10.0))]);
    assert!(outcome.gains.is_empty());
}

#[test]
fn a_short_clip_can_still_be_set_by_its_peak() {
    // shorter than 400 ms: no loudness, but a peak
    let clip = Uuid::new_v4();
    let short = SoundLevel { blocks: vec![], peak: 0.25 };
    assert_eq!(short.loudness(0.0), f64::NEG_INFINITY);
    let settings = AudioNormalization { measure: Measure::Peak, target: -6.0, scope: Scope::EachClip };
    let outcome = settings.outcome(&[piece(clip, 0.0, short)]);
    assert_eq!(outcome.skipped, 0);
    assert!(near(outcome.gains.get(&clip), 6.0), "−12 dBFS → −6 dBFS");
}

#[test]
fn loudness_gates_out_the_pauses() {
    // Speech at −20 LUFS with long pauses reads −20, not the average with the silence in it
    let speech = 10f64.powf((-20.0 + 0.691) / 10.0);
    let mut blocks = vec![speech; 50];
    blocks.extend(vec![1e-9; 200]);
    assert!((integrated_loudness(&blocks) + 20.0).abs() < 0.1);
    assert_eq!(integrated_loudness(&[]), f64::NEG_INFINITY);
    assert_eq!(integrated_loudness(&[0.0; 20]), f64::NEG_INFINITY);
}

#[test]
fn clip_volume_goes_up_to_24_decibels() {
    let mut t = EditTimeline::default();
    let track = t.add_track(TrackKind::Audio);
    let clip = EditClip::new(track, ClipContent::Audio { media: Uuid::new_v4(), track: 1 }, 0, TICKS, 0);
    let id = clip.id;
    t.clips.push(clip);
    t.update_clips(&[id].into_iter().collect(), |c| c.gain_db = 30.0);
    assert_eq!(t.clip(id).unwrap().gain_db, 24.0);
    assert_eq!(gain_text(6.0, 0), "+6 dB");
    assert_eq!(gain_text(-3.5, 1), "−3.5 dB");
    assert_eq!(gain_text(0.01, 1), "0.0 dB");
}

/// A clip pulled all the way down ("−∞ dB") is silent on purpose: normalizing leaves it so.
#[test]
fn a_clip_silenced_by_its_volume_stays_silent() {
    let (silenced, other) = (Uuid::new_v4(), Uuid::new_v4());
    let pieces = [piece(silenced, mc_model::mix::MIN_GAIN_DB, level(-20.0, -10.0)), piece(other, 0.0, level(-20.0, -10.0))];
    for scope in [Scope::EachClip, Scope::Together] {
        for measure in [Measure::Loudness, Measure::Peak] {
            let settings = AudioNormalization { measure, target: measure.default_target(), scope };
            let outcome = settings.outcome(&pieces);
            assert_eq!(outcome.gains.get(&silenced), None, "{scope:?} {measure:?}");
            assert!(outcome.gains.contains_key(&other), "{scope:?} {measure:?}");
        }
    }
}

/// What the notice is made of says what happened – not "at the target already" when nothing
/// could be measured, and not "would need more" for a clip that would go below the lowest volume.
#[test]
fn the_outcome_tells_silenced_unmeasurable_and_unchanged_apart() {
    let (silenced, other) = (Uuid::new_v4(), Uuid::new_v4());
    let each = AudioNormalization { measure: Measure::Loudness, target: -16.0, scope: Scope::EachClip };
    let outcome = each.outcome(&[piece(silenced, mc_model::mix::MIN_GAIN_DB, level(-20.0, -10.0)), piece(other, 4.0, level(-20.0, -10.0))]);
    assert_eq!((outcome.gains.len(), outcome.silenced, outcome.at_target, outcome.skipped), (0, 1, 1, 0));

    // Only silenced clips: nothing is at a target, nothing changes
    let outcome = each.outcome(&[piece(silenced, mc_model::mix::MIN_GAIN_DB, level(-20.0, -10.0))]);
    assert_eq!((outcome.gains.len(), outcome.silenced, outcome.at_target, outcome.skipped), (0, 1, 0, 0));

    // All together, and nothing above the loudness gate at the volumes they have: not measurable
    let together = AudioNormalization { measure: Measure::Loudness, target: -16.0, scope: Scope::Together };
    let outcome = together.outcome(&[piece(other, -55.0, level(-20.0, -10.0))]);
    assert_eq!((outcome.gains.len(), outcome.skipped, outcome.at_target), (0, 1, 0));

    // A loud clip sets the change for all; one that is very low already ends at the bottom –
    // that is not "more than the volume goes"
    let (loud, low) = (Uuid::new_v4(), Uuid::new_v4());
    let down = AudioNormalization { measure: Measure::Peak, target: -30.0, scope: Scope::Together };
    let outcome = down.outcome(&[piece(loud, 0.0, level(-10.0, -1.0)), piece(low, -40.0, level(-10.0, -1.0))]);
    assert!(near(outcome.gains.get(&loud), -29.0));
    assert_eq!(outcome.gains.get(&low), Some(&mc_model::mix::MIN_GAIN_DB));
    assert_eq!(outcome.limited, 0);
}
