//! Untertitel aus erkannten Wörtern (Mac: `Editor/Model/Captions.swift`): lesbare Untertitel mit
//! höchstens zwei ausgewogenen Zeilen, die Untertitelspur im Schnitt und SubRip-Dateien.

use crate::edit::{seconds, ticks, ClipContent, EditClip, EditTimeline, TrackKind};
use crate::i18n::tr;
use crate::settings::{Orientation, OverlayPosition, TextOverlaySettings, TextStyle};
use uuid::Uuid;

/// Ein erkanntes Wort und wann es gesprochen wurde (Sekunden auf der Zeitleiste).
#[derive(Clone, Debug, PartialEq)]
pub struct TimedWord {
    pub text: String,
    pub start: f64,
    pub end: f64,
}

/// Ein Untertitel: bis zu zwei Zeilen (getrennt durch "\n") und wann er zu sehen ist.
#[derive(Clone, Debug, PartialEq)]
pub struct CaptionCue {
    pub text: String,
    pub start: f64,
    pub end: f64,
}

/// Der Untertitel-Look: unten mittig auf einem durchscheinenden Kasten.
pub fn caption_style(text: &str) -> TextOverlaySettings {
    TextOverlaySettings { title: text.to_string(), style: TextStyle::Box, position: OverlayPosition::Bottom, size: 0.045, ..Default::default() }
}

/// Zeichen je Zeile, die zum Untertitel-Look im Format des Schnitts passen.
pub fn max_characters_per_line(orientation: Orientation) -> usize {
    if orientation == Orientation::Portrait {
        32
    } else {
        42
    }
}

#[derive(Clone)]
struct Word {
    text: String,
    start: f64,
    end: f64,
}

impl Word {
    fn ends_sentence(&self) -> bool {
        self.text.chars().last().is_some_and(|c| ".!?…".contains(c))
    }
    fn ends_phrase(&self) -> bool {
        self.text.chars().last().is_some_and(|c| ".!?…,;:".contains(c))
    }
}

fn count(s: &str) -> usize {
    s.chars().count()
}

/// Wörter als Zeilen von höchstens `max` Zeichen; zwei Zeilen werden ausgewogen umbrochen.
pub fn lines(words: &[String], max: usize, max_lines: usize) -> Vec<String> {
    let single = words.join(" ");
    if count(&single) <= max || words.len() <= 1 {
        return vec![single];
    }
    if max_lines == 2 {
        let best = (1..words.len())
            .map(|split| (split, count(&words[..split].join(" ")).max(count(&words[split..].join(" ")))))
            .filter(|(_, longest)| *longest <= max)
            .min_by_key(|(_, longest)| *longest);
        if let Some((split, _)) = best {
            return vec![words[..split].join(" "), words[split..].join(" ")];
        }
    }
    // Der Reihe nach (mehr Zeilen, oder Wörter, die nicht in zwei Zeilen passen)
    let mut out: Vec<String> = Vec::new();
    for w in words {
        match out.last_mut() {
            Some(last) if count(last) + 1 + count(w) <= max => {
                last.push(' ');
                last.push_str(w);
            }
            _ => out.push(w.clone()),
        }
    }
    out
}

/// Erkannte Wörter zu Untertiteln: neu nach einer Pause, einem fertigen Satz oder sechs
/// Sekunden – und wenn einer voll ist, möglichst nach einem Komma oder Satzende.
pub fn cues(words: &[TimedWord], max_chars: usize) -> Vec<CaptionCue> {
    let (max_lines, max_duration, pause) = (2usize, 6.0, 0.7);
    let mut out: Vec<CaptionCue> = Vec::new();
    let mut current: Vec<Word> = Vec::new();
    let texts = |ws: &[Word]| -> Vec<String> { ws.iter().map(|w| w.text.clone()).collect() };
    let emit = |ws: &[Word], out: &mut Vec<CaptionCue>| {
        if let (Some(first), Some(last)) = (ws.first(), ws.last()) {
            out.push(CaptionCue { text: lines(&texts(ws), max_chars, max_lines).join("\n"), start: first.start, end: last.end });
        }
    };
    let fits = |ws: &[Word]| lines(&texts(ws), max_chars, usize::MAX).len() <= max_lines;
    for timed in words {
        let text = timed.text.trim().to_string();
        if text.is_empty() {
            continue;
        }
        // Ein Wort nach einer Pause wird ab dem Ende des vorigen gemeldet: so lange gesprochen,
        // wie seine Länge braucht.
        let n = count(&text) as f64;
        let word = Word { start: timed.start.max(timed.end - (0.25 + 0.08 * n)), end: timed.end, text };
        if let (Some(first), Some(last)) = (current.first(), current.last()) {
            let length = count(&texts(&current).join(" "));
            if word.start - last.end > pause || word.end - first.start > max_duration || (last.ends_sentence() && length >= max_chars / 2) {
                emit(&current, &mut out);
                current.clear();
            }
        }
        let mut with = current.clone();
        with.push(word.clone());
        if fits(&with) {
            current = with;
            continue;
        }
        // Voll: nach dem letzten Komma oder Satz in seiner zweiten Hälfte umbrechen, falls es eins gibt.
        let len = current.len();
        let split = (0..len).rev().find(|i| current[*i].ends_phrase() && *i >= len / 2 && *i < len - 1);
        let rest_fits = split.is_some_and(|i| {
            let mut r = current[i + 1..].to_vec();
            r.push(word.clone());
            fits(&r)
        });
        if let (Some(i), true) = (split, rest_fits) {
            emit(&current[..=i], &mut out);
            let mut r = current[i + 1..].to_vec();
            r.push(word);
            current = r;
        } else {
            emit(&current, &mut out);
            current = vec![word];
        }
    }
    emit(&current, &mut out);
    // Lesbar: mindestens eine Sekunde und einen Moment nach dem letzten Wort – nie in den nächsten.
    for i in 0..out.len() {
        let next = out.get(i + 1).map(|c| c.start).unwrap_or(f64::INFINITY);
        let wanted = (out[i].end + 0.3).max(out[i].start + 1.0);
        out[i].end = out[i].end.max(wanted.min(next));
    }
    out
}

/// Untertitel-Dateien (SubRip, .srt) – YouTube, Vimeo und Podcast-Hoster nehmen sie.
pub fn subrip(cues: &[CaptionCue]) -> String {
    let time = |s: f64| {
        let ms = (s.max(0.0) * 1000.0).round() as i64;
        format!("{:02}:{:02}:{:02},{:03}", ms / 3_600_000, ms / 60_000 % 60, ms / 1000 % 60, ms % 1000)
    };
    cues.iter().enumerate().map(|(i, c)| format!("{}\n{} --> {}\n{}\n", i + 1, time(c.start), time(c.end), c.text)).collect::<Vec<_>>().join("\n")
}

impl EditTimeline {
    /// Die Spur mit den Untertiteln aus Sprache.
    pub fn captions_track(&self) -> Option<&crate::edit::EditTrack> {
        self.tracks.iter().find(|t| t.is_captions)
    }

    /// Die Untertitel (eingeschaltete Text-Clips auf der Untertitelspur) für eine Datei.
    pub fn caption_cues(&self) -> Vec<CaptionCue> {
        let Some(track) = self.captions_track() else { return Vec::new() };
        self.clips_on(track.id)
            .into_iter()
            .filter_map(|c| {
                let ClipContent::Title(t) = &c.content else { return None };
                if !c.is_enabled {
                    return None;
                }
                let lines: Vec<String> = t.title.split('\n').map(str::to_string).chain(std::iter::once(t.subtitle.clone())).map(|l| l.trim().to_string()).filter(|l| !l.is_empty()).collect();
                if lines.is_empty() {
                    return None;
                }
                Some(CaptionCue { text: lines.join("\n"), start: seconds(c.start), end: seconds(c.end()) })
            })
            .collect()
    }

    /// Legt `cues` auf die Untertitelspur – eine neue ganz oben, oder die vorhandene, deren
    /// Untertitel ersetzt werden (mit ihrem Look, falls er geändert wurde).
    pub fn replace_captions(&mut self, cues: &[CaptionCue]) {
        let mut style = caption_style("");
        let track: Uuid = match self.captions_track().map(|t| t.id) {
            Some(id) => {
                if let Some(ClipContent::Title(t)) = self.clips_on(id).first().map(|c| c.content.clone()) {
                    style = t;
                }
                self.clips.retain(|c| c.track_id != id);
                id
            }
            None => {
                let id = self.add_track(TrackKind::Video);
                self.update_track(id, |t| {
                    t.is_captions = true;
                    t.name = tr("Untertitel", "Captions").to_string();
                });
                id
            }
        };
        let mut previous_end = 0;
        for cue in cues {
            let start = self.snap_to_frame(ticks(cue.start)).max(previous_end);
            let end = self.snap_to_frame(ticks(cue.end));
            if end <= start {
                continue;
            }
            let mut text = style.clone();
            text.title = cue.text.clone();
            text.subtitle = String::new();
            self.clips.push(EditClip::new(track, ClipContent::Title(text), start, end - start, 0));
            previous_end = end;
        }
        self.normalize();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::settings::TextFont;

    fn words(text: &str, from: f64, pace: f64) -> Vec<TimedWord> {
        text.split(' ').enumerate().map(|(i, w)| TimedWord { text: format!(" {w}"), start: from + i as f64 * pace, end: from + (i + 1) as f64 * pace }).collect()
    }

    #[test]
    fn short_sentences_become_one_caption_each() {
        let c = cues(&words("Hallo und willkommen. Heute geht es um Kameras.", 0.0, 0.3), 42);
        assert_eq!(c.iter().map(|c| c.text.as_str()).collect::<Vec<_>>(), vec!["Hallo und willkommen.", "Heute geht es um Kameras."]);
        assert_eq!(c[0].start, 0.0);
        assert!(c.iter().all(|c| !c.text.starts_with(' ')));
    }

    #[test]
    fn lines_stay_short_and_balanced() {
        let text = "Ein kahles Zimmer klingt hallig egal wie gut das Mikrofon ist und ein Teppich hilft mehr als jedes teure Gerät";
        let c = cues(&words(text, 0.0, 0.25), 32);
        assert!(c.len() > 1);
        for cue in &c {
            let l: Vec<&str> = cue.text.split('\n').collect();
            assert!(l.len() <= 2);
            assert!(l.iter().all(|x| x.chars().count() <= 32), "{}", cue.text);
            if l.len() == 2 {
                assert!((l[0].chars().count() as i64 - l[1].chars().count() as i64).abs() < 16, "{}", cue.text);
            }
        }
        assert_eq!(c.iter().map(|c| c.text.replace('\n', " ")).collect::<Vec<_>>().join(" "), text);
    }

    #[test]
    fn full_captions_break_after_a_comma() {
        let text = "Ganz ehrlich, der Raum. Ein kahles Zimmer klingt hallig, egal wie gut das Mikrofon ist.";
        let c = cues(&words(text, 0.0, 0.2), 24);
        assert!(c.iter().any(|c| c.text.ends_with("hallig,")), "{c:?}");
        assert!(c.iter().any(|c| c.text.starts_with("egal")), "{c:?}");
    }

    #[test]
    fn pauses_and_long_captions_start_a_new_one() {
        let mut w = words("Ada was ist der häufigste Fehler", 0.0, 0.3);
        w.extend(words("Der Raum", 4.0, 0.3));
        let c = cues(&w, 42);
        assert_eq!(c.len(), 2);
        assert_eq!(c[1].text, "Der Raum");
        assert!((c[0].end - 2.1).abs() < 0.01);
        let mut late = words("Hier", 0.0, 0.3);
        late[0].start = 0.0;
        late[0].end = 1.5;
        assert!((cues(&late, 42)[0].start - (1.5 - 0.57)).abs() < 0.01);
        let mono = cues(&words(&vec!["ja"; 40].join(" "), 0.0, 0.3), 42);
        assert!(mono.iter().all(|c| c.end - c.start <= 6.3 + 1e-9));
    }

    #[test]
    fn cues_never_overlap_and_show_at_least_a_second() {
        let mut w = words("Ja.", 0.0, 0.2);
        w.extend(words("Nein.", 1.0, 0.2));
        let c = cues(&w, 42);
        assert_eq!(c.len(), 2);
        assert!((c[0].end - c[1].start).abs() < 0.001);
        assert!((c[1].end - c[1].start - 1.0).abs() < 0.001);
    }

    #[test]
    fn subrip_format() {
        let c = vec![CaptionCue { text: "Hallo".into(), start: 0.0, end: 1.5 }, CaptionCue { text: "Zwei\nZeilen".into(), start: 3725.25, end: 3727.0 }];
        assert_eq!(subrip(&c), "1\n00:00:00,000 --> 00:00:01,500\nHallo\n\n2\n01:02:05,250 --> 01:02:07,000\nZwei\nZeilen\n");
    }

    #[test]
    fn captions_go_on_their_own_track_and_can_be_replaced() {
        let mut tl = EditTimeline::default();
        tl.ensure_track(TrackKind::Video, 1);
        tl.replace_captions(&[CaptionCue { text: "Eins".into(), start: 0.01, end: 1.0 }, CaptionCue { text: "Zwei".into(), start: 1.5, end: 3.0 }]);
        let track = tl.captions_track().unwrap().clone();
        assert_eq!(tl.video_tracks().last().unwrap().id, track.id);
        assert_eq!(tl.clips_on(track.id).len(), 2);
        assert_eq!(tl.clips_on(track.id)[0].start, 0);
        let ClipContent::Title(t) = &tl.clips_on(track.id)[0].content else { panic!() };
        assert_eq!(t.style, TextStyle::Box);
        assert_eq!(t.position, OverlayPosition::Bottom);
        let first = tl.clips_on(track.id)[0].id;
        let second = tl.clips_on(track.id)[1].id;
        tl.update_clips(&[first].into_iter().collect(), |c| {
            if let ClipContent::Title(t) = &mut c.content {
                t.font = TextFont::Serif;
            }
        });
        tl.update_clips(&[second].into_iter().collect(), |c| c.is_enabled = false);
        assert_eq!(tl.caption_cues().iter().map(|c| c.text.as_str()).collect::<Vec<_>>(), vec!["Eins"]);
        tl.replace_captions(&[CaptionCue { text: "Drei\nVier".into(), start: 0.0, end: 2.0 }]);
        assert_eq!(tl.tracks.iter().filter(|t| t.is_captions).count(), 1);
        assert_eq!(tl.caption_cues(), vec![CaptionCue { text: "Drei\nVier".into(), start: 0.0, end: 2.0 }]);
        let ClipContent::Title(t) = &tl.clips_on(track.id)[0].content else { panic!() };
        assert_eq!(t.font, TextFont::Serif);
        let back: EditTimeline = serde_json::from_str(&serde_json::to_string(&tl).unwrap()).unwrap();
        assert_eq!(back.captions_track().unwrap().id, track.id);
    }
}
