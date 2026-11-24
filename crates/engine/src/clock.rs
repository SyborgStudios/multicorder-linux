//! Eine Uhr für alles (Mac: `Engine/Core/Clock.swift`).
//!
//! Alle GStreamer-Pipelines laufen auf derselben `gst::SystemClock` (monoton). Zeiten sind
//! Sekunden seit dem Start der Engine („Host-Zeit“); Sampleindex = round(t · 48000).

use crate::audio_timeline::SAMPLE_RATE;
use gstreamer as gst;
use gstreamer::prelude::*;
use std::sync::OnceLock;

struct Epoch {
    clock: gst::Clock,
    epoch: gst::ClockTime,
}

static EPOCH: OnceLock<Epoch> = OnceLock::new();

fn epoch() -> &'static Epoch {
    EPOCH.get_or_init(|| {
        let clock = gst::SystemClock::obtain();
        clock.set_property("clock-type", gst::ClockType::Monotonic);
        let epoch = clock.time().unwrap_or(gst::ClockTime::ZERO);
        Epoch { clock, epoch }
    })
}

/// Die gemeinsame Uhr (für `pipeline.use_clock`).
pub fn clock() -> gst::Clock {
    epoch().clock.clone()
}

/// Jetzt, in Sekunden seit Start.
pub fn now() -> f64 {
    let e = epoch();
    let t = e.clock.time().unwrap_or(e.epoch);
    to_host(t)
}

/// Absolute Uhrzeit von GStreamer → Host-Sekunden.
pub fn to_host(clock_time: gst::ClockTime) -> f64 {
    let e = epoch();
    (clock_time.nseconds() as f64 - e.epoch.nseconds() as f64) / 1e9
}

/// Pipeline so einstellen, dass ihre Zeitstempel mit allen anderen vergleichbar sind.
pub fn attach(pipeline: &gst::Pipeline) {
    pipeline.use_clock(Some(&clock()));
}

/// Erfassungszeit eines Buffers in Host-Sekunden (PTS + base_time der Pipeline).
pub fn buffer_time(pipeline: &gst::Pipeline, pts: gst::ClockTime) -> Option<f64> {
    let base = pipeline.base_time()?;
    Some(to_host(base + pts))
}

pub fn sample_index(host_seconds: f64) -> i64 {
    (host_seconds * SAMPLE_RATE).round() as i64
}

pub fn index_to_seconds(index: i64) -> f64 {
    index as f64 / SAMPLE_RATE
}
