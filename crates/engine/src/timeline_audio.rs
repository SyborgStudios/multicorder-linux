//! Der Ton des Schnitts (Mac: `TimelineCompositionBuilder.audioMix`): je Clip Pegel, Ein- und
//! Ausblenden, Überblenden an Übergängen (mit Material hinter dem Schnitt) und ein paar
//! Millisekunden Blende an jedem anderen Schnitt gegen Knacken. Ausgeschaltete Spuren und Clips
//! sind still. 48 kHz Stereo; ein Tick (1/600 s) = 80 Samples.

use crate::media::AudioReader;
use mc_model::edit::{ticks, ClipContent, EditClip, EditTime, EditTimeline};
use mc_model::mix::db_to_linear;
use std::collections::{HashMap, HashSet};
use std::path::Path;
use uuid::Uuid;

pub const RATE: i64 = 48_000;
pub const SAMPLES_PER_TICK: i64 = 80;

/// Lautstärkeverlauf eines Clips: (Material von, bis) und die Rampen, in Ticks.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Envelope {
    pub segment: (EditTime, EditTime),
    pub level: f64,
    pub rise: (EditTime, EditTime),
    pub fall: (EditTime, EditTime),
}

impl Envelope {
    pub fn of(tl: &EditTimeline, clip: &EditClip) -> Option<Envelope> {
        let off = tl.track(clip.track_id).is_none_or(|t| t.is_off);
        let level = if off || !clip.is_enabled || clip.gain_db <= mc_model::mix::MIN_GAIN_DB { 0.0 } else { db_to_linear(clip.gain_db) };
        if level <= 0.0 {
            return None;
        }
        let anti_click = ticks(0.005);
        let before = if clip.transition.is_some() { tl.transition_handles(clip).0 } else { 0 };
        let next = tl.successor(clip).filter(|n| n.transition.is_some()).cloned();
        let after = next.as_ref().map(|n| tl.transition_handles(n).1).unwrap_or(0);
        let segment = (clip.start - before, clip.end() + after);
        let (rise_start, mut rise_end) = match clip.transition {
            Some(t) => (segment.0, clip.start + t.duration / 2),
            None => (clip.start, clip.start + clip.fade_in.max(anti_click)),
        };
        let (mut fall_start, fall_end) = match next.and_then(|n| n.transition) {
            Some(t) => (clip.end() - t.duration / 2, segment.1),
            None => (clip.end() - clip.fade_out.max(anti_click), clip.end()),
        };
        rise_end = rise_end.min(fall_end);
        fall_start = fall_start.max(rise_end);
        Some(Envelope { segment, level, rise: (rise_start, rise_end), fall: (fall_start, fall_end) })
    }

    /// Pegel bei `t` (in Ticks, gebrochen).
    pub fn at(&self, t: f64) -> f64 {
        if t < self.segment.0 as f64 || t >= self.segment.1 as f64 {
            return 0.0;
        }
        let mut g = self.level;
        let (rs, re) = (self.rise.0 as f64, self.rise.1 as f64);
        if t < re {
            g *= if re > rs { ((t - rs) / (re - rs)).clamp(0.0, 1.0) } else { 1.0 };
        }
        let (fs, fe) = (self.fall.0 as f64, self.fall.1 as f64);
        if t > fs && fe > fs {
            g *= ((fe - t) / (fe - fs)).clamp(0.0, 1.0);
        }
        g
    }
}

#[derive(Default)]
pub struct TimelineAudio {
    readers: HashMap<(Uuid, i32), Vec<AudioReader>>,
    failed: HashSet<Uuid>,
}

impl TimelineAudio {
    pub fn invalidate(&mut self, media: Uuid) {
        self.readers.retain(|(m, _), _| *m != media);
        self.failed.remove(&media);
    }

    fn read(&mut self, path: &str, media: Uuid, track: i32, start: i64, n: usize, used: &mut HashSet<(Uuid, i32, usize)>) -> Option<Vec<f32>> {
        if self.failed.contains(&media) {
            return None;
        }
        let readers = self.readers.entry((media, track)).or_default();
        let free: Vec<usize> = (0..readers.len()).filter(|i| !used.contains(&(media, track, *i))).collect();
        let pick = free
            .iter()
            .copied()
            .filter(|i| {
                let p = readers[*i].position;
                start >= p - 4800 && start - p < RATE
            })
            .min_by_key(|i| (start - readers[*i].position).abs())
            .or_else(|| if readers.len() < 4 { None } else { free.first().copied() });
        let index = match pick {
            Some(i) => i,
            None => match AudioReader::open(Path::new(path), track.max(0) as usize) {
                Ok(r) => {
                    readers.push(r);
                    readers.len() - 1
                }
                Err(e) => {
                    eprintln!("Schnitt: Ton von {path} lässt sich nicht öffnen: {e:#}");
                    self.failed.insert(media);
                    return None;
                }
            },
        };
        used.insert((media, track, index));
        Some(readers[index].read(start, n))
    }

    /// `n` stereo frames of the edit from sample index `start` (timeline), clipped at full scale.
    pub fn mix(&mut self, tl: &EditTimeline, start: i64, n: usize) -> Vec<f32> {
        let mut out = self.mix_raw(tl, start, n);
        for v in out.iter_mut() {
            *v = v.clamp(-1.0, 1.0);
        }
        out
    }

    /// Like `mix`, but not clipped: a clip turned up (to +24 dB) can go over full scale – the
    /// export brings that down with its limiter instead of cutting it off.
    pub fn mix_raw(&mut self, tl: &EditTimeline, start: i64, n: usize) -> Vec<f32> {
        let mut out = vec![0f32; 2 * n];
        let end = start + n as i64;
        let mut used = HashSet::new();
        for clip in tl.clips.iter() {
            let ClipContent::Audio { media, track } = clip.content else { continue };
            let Some(env) = Envelope::of(tl, clip) else { continue };
            let (s0, s1) = (env.segment.0 * SAMPLES_PER_TICK, env.segment.1 * SAMPLES_PER_TICK);
            let (a, b) = (start.max(s0), end.min(s1));
            if a >= b {
                continue;
            }
            let Some(item) = tl.media(media) else { continue };
            // Stelle in der Datei: Clip-Beginn im Material + Abstand zum Clip-Beginn
            let src = clip.source_start * SAMPLES_PER_TICK + (a - clip.start * SAMPLES_PER_TICK);
            let len = (b - a) as usize;
            let Some(data) = self.read(&item.path.clone(), media, track, src, len, &mut used) else { continue };
            for i in 0..len {
                let t = (a + i as i64) as f64 / SAMPLES_PER_TICK as f64;
                let g = env.at(t) as f32;
                if g <= 0.0 {
                    continue;
                }
                let o = 2 * ((a - start) as usize + i);
                out[o] += data[2 * i] * g;
                out[o + 1] += data[2 * i + 1] * g;
            }
        }
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use mc_model::edit::*;

    fn movie(seconds: f64) -> MediaItem {
        let mut m = MediaItem::new("A", MediaKind::Movie, "x.mp4");
        m.video_duration = ticks(seconds);
        m.audio_duration = ticks(seconds);
        m.width = 1920;
        m.height = 1080;
        m.audio_tracks = vec![AudioTrackInfo::new(0, "Mix")];
        m
    }

    #[test]
    fn plain_clip_has_click_guards() {
        let mut tl = EditTimeline::default();
        let ids = tl.insert(&movie(10.0), 0, 0, 0);
        let audio = tl.clip(ids[1]).unwrap().clone();
        let e = Envelope::of(&tl, &audio).unwrap();
        assert_eq!(e.segment, (0, 6000));
        assert_eq!(e.at(0.0), 0.0);
        assert!((e.at(1.5) - 0.5).abs() < 1e-9, "5 ms = 3 ticks rise");
        assert_eq!(e.at(3000.0), 1.0);
        assert_eq!(e.at(6000.0), 0.0);
    }

    #[test]
    fn cross_fade_uses_material_beyond_the_cut() {
        let mut tl = EditTimeline::default();
        tl.insert(&movie(10.0), 0, 0, 0);
        let right = tl.split(ticks(5.0), &std::collections::HashSet::new());
        tl.add_transition(ClipTransition::new(TransitionKind::Dissolve, ticks(1.0)), &right.iter().copied().collect());
        let audio: Vec<EditClip> = tl.clips.iter().filter(|c| c.content.track_kind() == TrackKind::Audio).cloned().collect();
        let left = Envelope::of(&tl, &audio[0]).unwrap();
        let inc = Envelope::of(&tl, &audio[1]).unwrap();
        assert_eq!(left.segment.1, ticks(5.5));
        assert_eq!(inc.segment.0, ticks(4.5));
        // In der Mitte des Übergangs je halb laut
        let mid = ticks(5.0) as f64;
        assert!((left.at(mid) - 0.5).abs() < 1e-9);
        assert!((inc.at(mid) - 0.5).abs() < 1e-9);
    }

    #[test]
    fn a_clip_turned_up_plays_louder() {
        let mut tl = EditTimeline::default();
        let ids = tl.insert(&movie(10.0), 0, 0, 0);
        tl.update_clips(&[ids[1]].into_iter().collect(), |c| c.gain_db = 12.0);
        let e = Envelope::of(&tl, tl.clip(ids[1]).unwrap()).unwrap();
        assert!((e.at(3000.0) - 10f64.powf(12.0 / 20.0)).abs() < 1e-9, "above 1: the mix amplifies");
    }

    #[test]
    fn switched_off_clips_are_silent() {
        let mut tl = EditTimeline::default();
        let ids = tl.insert(&movie(10.0), 0, 0, 0);
        tl.set_enabled(&[ids[1]].into_iter().collect(), false);
        assert!(Envelope::of(&tl, tl.clip(ids[1]).unwrap()).is_none());
    }
}
