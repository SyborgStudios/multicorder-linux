//! Abhören über Kopfhörer (Mac: `Engine/Audio/AudioMonitor.swift`): der Mix einer Ausgabe auf das
//! Standard-Ausgabegerät, gelesen 30 ms hinter der Mischpult-Latenz. The virtual microphone plays
//! the same way, into a node of its own (see `vmic`).

use crate::audio_timeline::{AudioTimeline, CHANNELS};
use crate::clock;
use crate::output::BLOCK;
use anyhow::{anyhow, Result};
use gstreamer as gst;
use gstreamer::prelude::*;
use gstreamer_app as gst_app;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::Arc;
use std::time::Duration;

pub struct Monitor {
    stop: Arc<AtomicBool>,
    thread: Option<std::thread::JoinHandle<()>>,
}

impl Drop for Monitor {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::SeqCst);
        if let Some(t) = self.thread.take() {
            let _ = t.join();
        }
    }
}

/// How far behind the mixer's own latency the mix is read.
pub const READ_MARGIN: f64 = 0.03;

impl Monitor {
    pub fn start(program: Arc<AudioTimeline>, latency: f64) -> Result<Monitor> {
        Monitor::start_into(program, Arc::new(AtomicU64::new(latency.to_bits())), crate::devices::playback_element(), |_| {}, Arc::new(AtomicBool::new(false)))
    }

    /// Like `start`, but into the sink element `sink` (named `out`; `prepare` sets what a
    /// description cannot say). `latency` (seconds, as the bits of an `f64`) may change while
    /// playing: the player then moves to the new place at once, leaving out or repeating that
    /// much sound. While `silent` is set, silence is played instead of the mix.
    pub fn start_into(program: Arc<AudioTimeline>, latency: Arc<AtomicU64>, sink: &str, prepare: impl FnOnce(&gst::Element), silent: Arc<AtomicBool>) -> Result<Monitor> {
        let pipeline = gst::parse::launch(&format!(
            "appsrc name=src format=time is-live=true do-timestamp=true block=false max-bytes=19200 \
               caps=audio/x-raw,format=F32LE,rate=48000,channels=2,layout=interleaved,channel-mask=(bitmask)0x3 \
             ! audioconvert ! audioresample ! {sink} sync=false"
        ))?
        .downcast::<gst::Pipeline>()
        .map_err(|_| anyhow!("keine Pipeline"))?;
        let src = pipeline.by_name("src").unwrap().downcast::<gst_app::AppSrc>().unwrap();
        if let Some(out) = pipeline.by_name("out") {
            prepare(&out);
        }
        if let Err(e) = pipeline.set_state(gst::State::Playing) {
            let _ = pipeline.set_state(gst::State::Null);
            return Err(e.into());
        }
        let stop = Arc::new(AtomicBool::new(false));
        let s = stop.clone();
        let thread = std::thread::Builder::new().name("monitor".into()).spawn(move || {
            let mut offset = f64::from_bits(latency.load(Ordering::Relaxed)) + READ_MARGIN;
            let mut index = clock::sample_index(clock::now() - offset);
            let mut buf = vec![0f32; BLOCK * CHANNELS];
            while !s.load(Ordering::SeqCst) {
                let wanted = f64::from_bits(latency.load(Ordering::Relaxed)) + READ_MARGIN;
                let moved = (wanted - offset).abs() > 1e-9;
                offset = wanted;
                let target = clock::sample_index(clock::now() - offset);
                // Neu ausrichten erst bei mehr als 2400 Samples Abweichung (wie am Mac) – or when
                // the latency itself was changed
                if moved || (target - index).abs() > 2_400 {
                    index = target;
                }
                while index + BLOCK as i64 <= target {
                    if silent.load(Ordering::Relaxed) {
                        buf.fill(0.0);
                    } else {
                        program.read(&mut buf, index);
                    }
                    for v in buf.iter_mut() {
                        *v = v.clamp(-1.0, 1.0);
                    }
                    let bytes: Vec<u8> = buf.iter().flat_map(|f| f.to_le_bytes()).collect();
                    let _ = src.push_buffer(gst::Buffer::from_mut_slice(bytes));
                    index += BLOCK as i64;
                }
                std::thread::sleep(Duration::from_millis(5));
            }
            let _ = pipeline.set_state(gst::State::Null);
        })?;
        Ok(Monitor { stop, thread: Some(thread) })
    }
}
