//! Abhören über Kopfhörer (Mac: `Engine/Audio/AudioMonitor.swift`): der Mix einer Ausgabe auf das
//! Standard-Ausgabegerät, gelesen 30 ms hinter der Mischpult-Latenz.

use crate::audio_timeline::{AudioTimeline, CHANNELS};
use crate::clock;
use crate::output::BLOCK;
use anyhow::{anyhow, Result};
use gstreamer as gst;
use gstreamer::prelude::*;
use gstreamer_app as gst_app;
use std::sync::atomic::{AtomicBool, Ordering};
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

impl Monitor {
    pub fn start(program: Arc<AudioTimeline>, latency: f64) -> Result<Monitor> {
        let pipeline = gst::parse::launch(&format!(
            "appsrc name=src format=time is-live=true do-timestamp=true block=false max-bytes=19200 \
               caps=audio/x-raw,format=F32LE,rate=48000,channels=2,layout=interleaved,channel-mask=(bitmask)0x3 \
             ! audioconvert ! audioresample ! {} sync=false",
            crate::devices::playback_element()
        ))?
        .downcast::<gst::Pipeline>()
        .map_err(|_| anyhow!("keine Pipeline"))?;
        let src = pipeline.by_name("src").unwrap().downcast::<gst_app::AppSrc>().unwrap();
        pipeline.set_state(gst::State::Playing)?;
        let stop = Arc::new(AtomicBool::new(false));
        let s = stop.clone();
        let thread = std::thread::Builder::new().name("monitor".into()).spawn(move || {
            let offset = latency + 0.03;
            let mut index = clock::sample_index(clock::now() - offset);
            let mut buf = vec![0f32; BLOCK * CHANNELS];
            while !s.load(Ordering::SeqCst) {
                let target = clock::sample_index(clock::now() - offset);
                // Neu ausrichten erst bei mehr als 2400 Samples Abweichung (wie am Mac)
                if (target - index).abs() > 2_400 {
                    index = target;
                }
                while index + BLOCK as i64 <= target {
                    program.read(&mut buf, index);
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
