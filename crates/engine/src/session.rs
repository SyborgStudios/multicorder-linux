//! Ein Start-, Pause- und Stoppzeitpunkt für alle Dateien einer Aufnahme
//! (Mac: `Engine/Recording/RecordingSession.swift`).

use parking_lot::Mutex;

#[derive(Debug, Default)]
struct State {
    start: f64,
    /// abgeschlossene Pausen (Beginn, Ende)
    pauses: Vec<(f64, f64)>,
    paused_at: Option<f64>,
    stop: Option<f64>,
}

#[derive(Debug, Default)]
pub struct RecordingSession {
    state: Mutex<State>,
    /// Gemeinsame Kennung aller Dateien dieser Aufnahme (der Schnitt legt sie zusammen an).
    pub take_id: uuid::Uuid,
}

impl RecordingSession {
    pub fn new(start: f64) -> Self {
        Self { state: Mutex::new(State { start, ..Default::default() }), take_id: uuid::Uuid::new_v4() }
    }

    pub fn start_time(&self) -> f64 {
        self.state.lock().start
    }

    /// Start neu setzen, sobald alle Dateien bereit sind (sonst beginnen sie mit einer Lücke).
    pub fn set_start(&self, at: f64) {
        self.state.lock().start = at;
    }

    pub fn pause(&self, at: f64) {
        let mut s = self.state.lock();
        if s.paused_at.is_none() && s.stop.is_none() {
            s.paused_at = Some(at);
        }
    }

    pub fn resume(&self, at: f64) {
        let mut s = self.state.lock();
        if let Some(p) = s.paused_at.take() {
            s.pauses.push((p, at.max(p)));
        }
    }

    pub fn is_paused(&self) -> bool {
        self.state.lock().paused_at.is_some()
    }

    /// Stopp während einer Pause endet am Pausenbeginn.
    pub fn stop(&self, at: f64) {
        let mut s = self.state.lock();
        if s.stop.is_none() {
            s.stop = Some(s.paused_at.unwrap_or(at));
        }
    }

    pub fn stop_time(&self) -> Option<f64> {
        self.state.lock().stop
    }

    /// Time recorded up to `now`, pauses not counted (during a pause: up to where it began).
    pub fn elapsed(&self, now: f64) -> f64 {
        let s = self.state.lock();
        let mut end = now;
        for limit in [s.stop, s.paused_at].into_iter().flatten() {
            end = end.min(limit);
        }
        let paused: f64 = s.pauses.iter().map(|(a, b)| (b.min(end) - a).max(0.0)).sum();
        (end - s.start - paused).max(0.0)
    }

    /// Zeit in der Datei für den Host-Zeitpunkt `t`; None vor dem Start, in einer Pause, nach dem Stopp.
    pub fn relative_time(&self, t: f64) -> Option<f64> {
        let s = self.state.lock();
        if t < s.start || s.stop.is_some_and(|stop| t >= stop) || s.paused_at.is_some_and(|p| t >= p) {
            return None;
        }
        let mut paused = 0.0;
        for (a, b) in &s.pauses {
            if t >= *b {
                paused += b - a;
            } else if t >= *a {
                return None;
            }
        }
        Some(t - s.start - paused)
    }

    /// Aufnehmbare Teilstrecke eines Audioblocks [t, t + d): (Versatz im Block, Länge, Dateizeit).
    pub fn recordable_segment(&self, t: f64, d: f64) -> Option<(f64, f64, f64)> {
        // Grenzen: Start, Pausen, Stopp – in kleinen Schritten den ersten aufnehmbaren Bereich suchen.
        let s = self.state.lock();
        let mut bounds: Vec<f64> = vec![s.start];
        for (a, b) in &s.pauses {
            bounds.push(*a);
            bounds.push(*b);
        }
        if let Some(p) = s.paused_at {
            bounds.push(p);
        }
        if let Some(stop) = s.stop {
            bounds.push(stop);
        }
        drop(s);
        let mut cuts: Vec<f64> = bounds.into_iter().filter(|b| *b > t && *b < t + d).collect();
        cuts.push(t + d);
        cuts.sort_by(|a, b| a.partial_cmp(b).unwrap());
        let mut from = t;
        for to in cuts {
            let mid = (from + to) / 2.0;
            if to > from && self.relative_time(mid).is_some() {
                let rel = self.relative_time(from).or_else(|| self.relative_time(mid).map(|r| r - (mid - from)))?;
                return Some((from - t, to - from, rel));
            }
            from = to;
        }
        None
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pause_removes_time() {
        let s = RecordingSession::new(10.0);
        assert_eq!(s.relative_time(9.0), None);
        assert_eq!(s.relative_time(12.0), Some(2.0));
        s.pause(13.0);
        assert_eq!(s.relative_time(14.0), None);
        s.resume(20.0);
        assert_eq!(s.relative_time(21.0), Some(4.0));
        s.stop(25.0);
        assert_eq!(s.relative_time(26.0), None);
        assert_eq!(s.relative_time(24.0), Some(7.0));
    }

    #[test]
    fn elapsed_time_leaves_out_pauses() {
        let s = RecordingSession::new(10.0);
        assert_eq!(s.elapsed(9.0), 0.0);
        assert_eq!(s.elapsed(12.0), 2.0);
        s.pause(13.0);
        assert_eq!(s.elapsed(18.0), 3.0, "paused: the clock stands still");
        s.resume(20.0);
        assert_eq!(s.elapsed(21.0), 4.0);
        s.stop(25.0);
        assert_eq!(s.elapsed(30.0), 8.0);
    }

    #[test]
    fn stop_while_paused_ends_at_pause() {
        let s = RecordingSession::new(0.0);
        s.pause(5.0);
        s.stop(9.0);
        assert_eq!(s.stop_time(), Some(5.0));
    }

    #[test]
    fn blocks_across_boundaries_are_trimmed() {
        let s = RecordingSession::new(1.0);
        // Block 0,995–1,005: nur die zweite Hälfte zählt
        let (off, len, rel) = s.recordable_segment(0.995, 0.01).unwrap();
        assert!((off - 0.005).abs() < 1e-9 && (len - 0.005).abs() < 1e-9 && rel.abs() < 1e-9);
        s.pause(2.0);
        let (off, len, _) = s.recordable_segment(1.995, 0.01).unwrap();
        assert!(off.abs() < 1e-9 && (len - 0.005).abs() < 1e-9);
        assert!(s.recordable_segment(2.5, 0.01).is_none());
    }
}
