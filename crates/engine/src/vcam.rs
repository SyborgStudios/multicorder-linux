//! Virtual camera (Mac: `VirtualCameraSink`, `VirtualCameraManager`): the program picture of an
//! output as a camera other programs can choose.
//!
//! Linux offers two ways, and Multicorder uses whichever is there:
//! - **v4l2loopback**, a kernel module that provides a `/dev/video*` device. Every program sees
//!   it (Zoom, Teams, browsers, OBS). The module has to be loaded once with administrator rights.
//! - **a PipeWire camera node**. No setup and no rights needed, but only programs that take their
//!   cameras from PipeWire see it (Firefox, GNOME apps, OBS; Chromium with a flag).
//!
//! If a loopback device exists it is fed (PipeWire lists it as a camera too, so a second node
//! would only show the camera twice); otherwise the PipeWire node is created.
//! While there is no picture, or the output is set to "only while recording", a standby picture
//! goes out instead, so the other program does not hang waiting.
//!
//! While a program listens to the virtual microphone (see `vmic`), every picture waits until its
//! sound is there, too.

use crate::compositor::{readback_start, PendingReadback, ReadbackPool};
use crate::gpu::Gpu;
use anyhow::{anyhow, bail, Result};
use gstreamer as gst;
use gstreamer::prelude::*;
use gstreamer_app as gst_app;
use parking_lot::Mutex;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU64, AtomicUsize, Ordering};
use std::sync::mpsc::{sync_channel, RecvTimeoutError, SyncSender};
use std::sync::Arc;
use std::time::{Duration, Instant};

/// Name under which other programs list the camera.
pub const DEVICE_NAME: &str = crate::devices::VIRTUAL_CAMERA_NAME;
pub const WIDTH: u32 = 1920;
pub const HEIGHT: u32 = 1080;
pub const FPS: u32 = 30;
/// Device number asked for when loading the module (well away from real cameras).
pub const LOOPBACK_NUMBER: u32 = 42;

#[derive(Clone, Debug, PartialEq)]
pub enum Backend {
    /// A v4l2loopback device: seen by every program
    Loopback(PathBuf),
    /// A PipeWire camera node: seen by programs using PipeWire cameras
    PipeWire,
}

// ---------- v4l2loopback ----------

/// Loopback devices on this machine with their names (`card_label`).
pub fn loopback_devices() -> Vec<(PathBuf, String)> {
    let mut out = Vec::new();
    let Ok(dir) = std::fs::read_dir("/sys/devices/virtual/video4linux") else { return out };
    for entry in dir.flatten() {
        let sys = entry.path();
        // Only v4l2loopback has this attribute; other virtual devices (vivid …) do not.
        if !sys.join("max_openers").exists() {
            continue;
        }
        let Some(name) = entry.file_name().to_str().map(str::to_string) else { continue };
        let label = std::fs::read_to_string(sys.join("name")).map(|s| s.trim().to_string()).unwrap_or_default();
        out.push((PathBuf::from("/dev").join(name), label));
    }
    out.sort();
    out
}

/// The loopback device to feed: the one named for Multicorder, else the first one.
pub fn loopback_device() -> Option<PathBuf> {
    let devices = loopback_devices();
    devices.iter().find(|(_, label)| label.starts_with(DEVICE_NAME)).or(devices.first()).map(|(path, _)| path.clone())
}

/// Is the kernel module installed (loaded or not)?
pub fn loopback_installed() -> bool {
    if Path::new("/sys/module/v4l2loopback").exists() {
        return true;
    }
    std::process::Command::new("modinfo")
        .arg("v4l2loopback")
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null())
        .status()
        .is_ok_and(|s| s.success())
}

/// Arguments creating one device named for Multicorder. `exclusive_caps` makes browsers accept it
/// as a camera.
pub fn modprobe_arguments() -> Vec<String> {
    vec![
        "v4l2loopback".into(),
        "devices=1".into(),
        format!("video_nr={LOOPBACK_NUMBER}"),
        format!("card_label={DEVICE_NAME}"),
        "exclusive_caps=1".into(),
    ]
}

/// Load the module with administrator rights (the desktop asks for the password).
/// `Ok(false)`: the question was declined.
pub fn load_loopback() -> Result<bool> {
    let status = std::process::Command::new("pkexec")
        .arg("modprobe")
        .args(modprobe_arguments())
        .stdin(std::process::Stdio::null())
        .status()
        .map_err(|e| anyhow!("pkexec: {e}"))?;
    match status.code() {
        Some(0) => Ok(true),
        // 126: not authorised or dismissed; 127: no agent to ask
        Some(126) => Ok(false),
        Some(127) => bail!("{}", mc_model::i18n::tr("Kein Dialog für Administratorrechte (polkit) verfügbar.", "No dialog for administrator rights (polkit) available.")),
        _ => bail!("modprobe v4l2loopback: {status}"),
    }
}

/// Which way the camera would go right now.
pub fn backend() -> Option<Backend> {
    if let Some(device) = loopback_device().filter(|_| gst::ElementFactory::find("v4l2sink").is_some()) {
        return Some(Backend::Loopback(device));
    }
    gst::ElementFactory::find("pipewiresink").map(|_| Backend::PipeWire)
}

// ---------- sink ----------

/// Dark picture with the record symbol, shown while there is no program picture.
fn standby_picture() -> Vec<u8> {
    let (w, h) = (WIDTH as usize, HEIGHT as usize);
    let mut px = vec![0u8; w * h * 4];
    let (cx, cy) = (w as f32 / 2.0, h as f32 / 2.0);
    let radius = h as f32 * 0.09;
    for y in 0..h {
        for x in 0..w {
            let d = ((x as f32 - cx).powi(2) + (y as f32 - cy).powi(2)).sqrt();
            // Ring outside, dot inside (like the record button), softened by one pixel
            let ring = 1.0 - ((d - radius).abs() - radius * 0.07).clamp(0.0, 1.0);
            let dot = 1.0 - (d - radius * 0.58).clamp(0.0, 1.0);
            let a = ring.max(dot);
            let mix = |bg: f32, fg: f32| (bg + (fg - bg) * a) as u8;
            let i = (y * w + x) * 4;
            px[i..i + 4].copy_from_slice(&[mix(25.0, 107.0), mix(27.0, 153.0), mix(30.0, 255.0), 255]);
        }
    }
    px
}

/// No picture is held back longer than this for its sound.
pub const MAXIMUM_DELAY: f64 = 0.5;
/// Never more than half a second of pictures in memory (8 MB each).
const MAXIMUM_WAITING: usize = FPS as usize / 2 + 1;

/// Pictures waiting for their sound (Mac: `VirtualCameraSink.consumeVideo`): each goes out
/// `delay` seconds after its capture, in the order they came.
pub struct DelayLine<T> {
    waiting: std::collections::VecDeque<(f64, T)>,
    last_due: f64,
}

impl<T> Default for DelayLine<T> {
    fn default() -> Self {
        DelayLine { waiting: Default::default(), last_due: 0.0 }
    }
}

impl<T> DelayLine<T> {
    /// Does a picture go out at once? Only without a delay and when none is waiting – waiting ones
    /// keep their order, also right after the delay was switched off.
    pub fn is_direct(&self, delay: f64) -> bool {
        delay <= 0.0 && self.waiting.is_empty()
    }

    /// Take a picture (`false`: too many are waiting already, this one is left out).
    pub fn push(&mut self, picture: T, time: f64, delay: f64) -> bool {
        if self.waiting.len() >= MAXIMUM_WAITING {
            return false;
        }
        // Later pictures never overtake earlier ones (the delay may just have become shorter).
        self.last_due = (time + delay.clamp(0.0, MAXIMUM_DELAY)).max(self.last_due + 0.001);
        self.waiting.push_back((self.last_due, picture));
        true
    }

    /// The next picture that is due at `now`.
    pub fn pop_due(&mut self, now: f64) -> Option<T> {
        if self.waiting.front().is_some_and(|(due, _)| *due <= now) {
            return self.waiting.pop_front().map(|(_, picture)| picture);
        }
        None
    }

    /// Seconds until the next picture is due (`None`: none is waiting).
    pub fn next_due_in(&self, now: f64) -> Option<f64> {
        self.waiting.front().map(|(due, _)| (due - now).max(0.0))
    }

    pub fn len(&self) -> usize {
        self.waiting.len()
    }

    pub fn is_empty(&self) -> bool {
        self.waiting.is_empty()
    }

    pub fn clear(&mut self) {
        self.waiting.clear();
    }
}

struct Shared {
    enabled: AtomicBool,
    backend: Mutex<Option<Backend>>,
    error: Mutex<Option<String>>,
    /// Seconds every picture waits after its capture (the bits of an `f64`)
    delay: AtomicU64,
    /// Pictures handed to the writer that it has not taken up yet
    handed_over: AtomicUsize,
    pool: ReadbackPool,
}

/// Writes the program picture of an output into the virtual camera.
pub struct VirtualCameraSink {
    shared: Arc<Shared>,
    /// A picture on its way back from the graphics card, with its capture time
    tx: SyncSender<(PendingReadback, f64)>,
}

/// The writer is given a picture while it is still busy with at most this many.
const HANDED_OVER_AT_MOST: usize = 2;

fn build(backend: &Backend) -> Result<(gst::Pipeline, gst_app::AppSrc)> {
    // The pictures carry no timestamps: the camera shows each one as it comes. With timestamps
    // the PipeWire sink paces them itself and lets through less than one picture a second.
    let head = format!(
        "appsrc name=src format=time is-live=true do-timestamp=false block=false max-buffers=2 leaky-type=downstream \
           caps=video/x-raw,format=RGBA,width={WIDTH},height={HEIGHT},framerate={FPS}/1,colorimetry=sRGB \
         ! videoconvert n-threads=2 ! video/x-raw,format=YUY2"
    );
    let pipeline = match backend {
        Backend::Loopback(_) => gst::parse::launch(&format!("{head} ! v4l2sink name=out sync=false"))?,
        Backend::PipeWire => gst::parse::launch(&format!("{head} ! pipewiresink name=out mode=provide sync=false"))?,
    }
    .downcast::<gst::Pipeline>()
    .map_err(|_| anyhow!("keine Pipeline"))?;
    let out = pipeline.by_name("out").unwrap();
    match backend {
        Backend::Loopback(device) => out.set_property("device", device.to_string_lossy().as_ref()),
        Backend::PipeWire => {
            let props = gst::Structure::builder("props")
                .field("media.class", "Video/Source")
                .field("media.role", "Camera")
                .field("node.name", "multicorder-camera")
                .field("node.description", DEVICE_NAME)
                .field("node.nick", DEVICE_NAME)
                .build();
            out.set_property("stream-properties", props);
            if out.find_property("client-name").is_some() {
                out.set_property("client-name", DEVICE_NAME);
            }
        }
    }
    let src = pipeline.by_name("src").unwrap().downcast::<gst_app::AppSrc>().unwrap();
    crate::clock::attach(&pipeline);
    pipeline.set_state(gst::State::Playing)?;
    Ok((pipeline, src))
}

impl VirtualCameraSink {
    pub fn new() -> Arc<VirtualCameraSink> {
        let shared = Arc::new(Shared {
            enabled: AtomicBool::new(true),
            backend: Mutex::new(None),
            error: Mutex::new(None),
            delay: AtomicU64::new(0f64.to_bits()),
            handed_over: AtomicUsize::new(0),
            pool: ReadbackPool::default(),
        });
        let (tx, rx) = sync_channel::<(PendingReadback, f64)>(HANDED_OVER_AT_MOST);
        let s = shared.clone();
        std::thread::Builder::new()
            .name("vcam".into())
            .spawn(move || {
                let standby = standby_picture();
                let mut running: Option<(gst::Pipeline, gst_app::AppSrc, Backend)> = None;
                let mut next_try = Instant::now();
                // Pictures waiting for their sound, and when the camera last got a picture at all
                let mut line: DelayLine<Vec<u8>> = DelayLine::default();
                let mut last_out = Instant::now();
                loop {
                    // A program picture if one comes within a fifth of a second – or until the
                    // next waiting one is due
                    let wait = line.next_due_in(crate::clock::now()).map_or(0.2, |due| due.min(0.2));
                    let picture = match rx.recv_timeout(Duration::from_secs_f64(wait)) {
                        Ok((pending, time)) => {
                            s.handed_over.fetch_sub(1, Ordering::Relaxed);
                            // Waited for here, not in the output's thread: its pace must not hang on
                            // the graphics card
                            pending.finish(&s.pool).map(|pixels| (pixels, time))
                        }
                        Err(RecvTimeoutError::Timeout) => None,
                        Err(RecvTimeoutError::Disconnected) => break,
                    };
                    // (Re)build: at the start, after an error, when a loopback device appears
                    let wanted = backend();
                    if running.as_ref().map(|r| &r.2) != wanted.as_ref() && Instant::now() >= next_try {
                        if let Some((p, _, _)) = running.take() {
                            let _ = p.set_state(gst::State::Null);
                        }
                        next_try = Instant::now() + Duration::from_secs(2);
                        match &wanted {
                            Some(b) => match build(b) {
                                Ok((p, src)) => {
                                    *s.error.lock() = None;
                                    running = Some((p, src, b.clone()));
                                }
                                Err(e) => *s.error.lock() = Some(format!("{e:#}")),
                            },
                            None => *s.error.lock() = Some("pipewiresink / v4l2sink missing".into()),
                        }
                        *s.backend.lock() = running.as_ref().map(|r| r.2.clone());
                    }
                    let Some((pipeline, src, _)) = running.as_ref() else {
                        line.clear();
                        continue;
                    };
                    if let Some(m) = pipeline.bus().and_then(|b| b.pop_filtered(&[gst::MessageType::Error])) {
                        if let gst::MessageView::Error(e) = m.view() {
                            *s.error.lock() = Some(e.error().to_string());
                        }
                        let _ = pipeline.set_state(gst::State::Null);
                        running = None;
                        *s.backend.lock() = None;
                        line.clear();
                        continue;
                    }
                    // What goes out now, in order
                    let mut out: Vec<Vec<u8>> = Vec::new();
                    if !s.enabled.load(Ordering::Relaxed) {
                        // "only while recording", and nothing is being recorded
                        line.clear();
                    } else if let Some((pixels, time)) = picture {
                        let delay = f64::from_bits(s.delay.load(Ordering::Relaxed));
                        if line.is_direct(delay) {
                            out.push(pixels);
                        } else {
                            line.push(pixels, time, delay);
                        }
                    }
                    while let Some(pixels) = line.pop_due(crate::clock::now()) {
                        out.push(pixels);
                    }
                    // Nothing to show for a fifth of a second: the standby picture
                    if out.is_empty() && line.is_empty() && last_out.elapsed() >= Duration::from_millis(200) {
                        out.push(standby.clone());
                    }
                    for pixels in out {
                        let _ = src.push_buffer(gst::Buffer::from_mut_slice(pixels));
                        last_out = Instant::now();
                    }
                }
                if let Some((p, _, _)) = running.take() {
                    let _ = p.set_state(gst::State::Null);
                }
            })
            .expect("vcam thread");
        Arc::new(VirtualCameraSink { shared, tx })
    }

    /// Off: the camera shows the standby picture ("only while recording").
    pub fn set_enabled(&self, on: bool) {
        self.shared.enabled.store(on, Ordering::Relaxed);
    }

    /// Show every picture this long after it was captured. Meeting apps take picture and sound
    /// from two devices and play both as they arrive, and the sound of the virtual microphone
    /// arrives the mixer's latency later. 0: pictures go out as soon as they are drawn.
    pub fn set_delay(&self, seconds: f64) {
        self.shared.delay.store(seconds.clamp(0.0, MAXIMUM_DELAY).to_bits(), Ordering::Relaxed);
    }

    /// How long pictures are being held back right now, in seconds.
    pub fn delay(&self) -> f64 {
        f64::from_bits(self.shared.delay.load(Ordering::Relaxed))
    }

    /// The way the camera is being offered right now (None: not at all, see `error`).
    pub fn backend(&self) -> Option<Backend> {
        self.shared.backend.lock().clone()
    }

    pub fn error(&self) -> Option<String> {
        self.shared.error.lock().clone()
    }

    /// Whether another program is reading the camera. Neither backend tells, so: unknown.
    pub fn in_use(&self) -> bool {
        false
    }
}

impl crate::output::Sink for VirtualCameraSink {
    fn video(&self, gpu: &Gpu, texture: &Arc<wgpu::Texture>, time: f64) {
        if !self.shared.enabled.load(Ordering::Relaxed) || self.shared.backend.lock().is_none() {
            return;
        }
        let size = texture.size();
        if (size.width, size.height) != (WIDTH, HEIGHT) {
            return;
        }
        // The writer is still busy with the pictures before: skip this one
        if self.shared.handed_over.load(Ordering::Relaxed) >= HANDED_OVER_AT_MOST {
            return;
        }
        // The copy is ordered here, while the picture is the output's current one; the writer
        // waits for it.
        self.shared.handed_over.fetch_add(1, Ordering::Relaxed);
        if self.tx.try_send((readback_start(gpu, texture, &self.shared.pool), time)).is_err() {
            self.shared.handed_over.fetch_sub(1, Ordering::Relaxed);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn standby_picture_is_dark_with_a_symbol_in_the_middle() {
        let px = standby_picture();
        assert_eq!(px.len(), (WIDTH * HEIGHT * 4) as usize);
        let at = |x: u32, y: u32| {
            let i = ((y * WIDTH + x) * 4) as usize;
            [px[i], px[i + 1], px[i + 2], px[i + 3]]
        };
        assert_eq!(at(10, 10), [25, 27, 30, 255]);
        assert_eq!(at(WIDTH / 2, HEIGHT / 2), [107, 153, 255, 255]);
    }

    #[test]
    fn pictures_go_out_at_once_without_delay() {
        let line: DelayLine<u32> = DelayLine::default();
        assert!(line.is_direct(0.0));
        assert!(!line.is_direct(0.15));
    }

    #[test]
    fn pictures_wait_for_their_sound() {
        let mut line = DelayLine::default();
        // captured 40 ms ago (a camera's own latency), 33 ms apart
        for i in 0..4 {
            assert!(line.push(i, 10.0 - 0.04 + i as f64 * 0.033, 0.15));
        }
        assert_eq!(line.pop_due(10.0), None, "nothing goes out before its time");
        assert!((line.next_due_in(10.0).unwrap() - 0.11).abs() < 1e-9);
        assert_eq!(line.pop_due(10.115), Some(0));
        assert_eq!(line.pop_due(10.115), None);
        assert_eq!(line.pop_due(10.3), Some(1));
        assert_eq!(line.pop_due(10.3), Some(2));
        assert_eq!(line.pop_due(10.3), Some(3));
        assert!(line.is_empty());
    }

    #[test]
    fn pictures_keep_their_order_when_the_delay_ends() {
        let mut line = DelayLine::default();
        line.push(0, 5.0, 0.2);
        line.push(1, 5.01, 0.2);
        // The meeting app let go of the microphone: no delay any more, but two pictures still
        // wait – the third queues up behind them.
        assert!(!line.is_direct(0.0));
        line.push(2, 5.02, 0.0);
        assert_eq!(line.pop_due(5.1), None);
        assert_eq!(line.pop_due(5.25), Some(0));
        assert_eq!(line.pop_due(5.25), Some(1));
        assert_eq!(line.pop_due(5.25), Some(2));
        // Once nothing waits, pictures go out directly again.
        assert!(line.is_direct(0.0));
    }

    #[test]
    fn a_stalled_delay_never_holds_more_than_half_a_second_of_pictures() {
        let mut line = DelayLine::default();
        let taken = (0..100).filter(|i| line.push(*i, 1.0 + *i as f64 * 0.001, 10.0)).count();
        assert_eq!(taken, MAXIMUM_WAITING, "the rest is left out");
        assert_eq!(line.len(), MAXIMUM_WAITING);
        // The delay is limited: the first picture is due after half a second.
        assert_eq!(line.pop_due(1.0 + MAXIMUM_DELAY - 0.01), None);
        assert_eq!(line.pop_due(1.0 + MAXIMUM_DELAY), Some(0));
        line.clear();
        assert!(line.is_empty());
    }

    #[test]
    fn the_module_is_asked_for_one_named_device() {
        let args = modprobe_arguments();
        assert_eq!(args[0], "v4l2loopback");
        assert!(args.contains(&"card_label=Multicorder Camera".to_string()));
        assert!(args.contains(&"exclusive_caps=1".to_string()));
    }
}
