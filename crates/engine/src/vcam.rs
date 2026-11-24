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

use crate::gpu::Gpu;
use anyhow::{anyhow, bail, Result};
use gstreamer as gst;
use gstreamer::prelude::*;
use gstreamer_app as gst_app;
use parking_lot::Mutex;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{sync_channel, RecvTimeoutError, SyncSender, TrySendError};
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

struct Shared {
    enabled: AtomicBool,
    backend: Mutex<Option<Backend>>,
    error: Mutex<Option<String>>,
}

/// Writes the program picture of an output into the virtual camera.
pub struct VirtualCameraSink {
    shared: Arc<Shared>,
    tx: SyncSender<Vec<u8>>,
}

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
        let shared = Arc::new(Shared { enabled: AtomicBool::new(true), backend: Mutex::new(None), error: Mutex::new(None) });
        let (tx, rx) = sync_channel::<Vec<u8>>(1);
        let s = shared.clone();
        std::thread::Builder::new()
            .name("vcam".into())
            .spawn(move || {
                let standby = standby_picture();
                let mut running: Option<(gst::Pipeline, gst_app::AppSrc, Backend)> = None;
                let mut next_try = Instant::now();
                loop {
                    // A program picture if one comes within a fifth of a second, else standby
                    let picture = match rx.recv_timeout(Duration::from_millis(200)) {
                        Ok(p) => Some(p),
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
                    let Some((pipeline, src, _)) = running.as_ref() else { continue };
                    if let Some(m) = pipeline.bus().and_then(|b| b.pop_filtered(&[gst::MessageType::Error])) {
                        if let gst::MessageView::Error(e) = m.view() {
                            *s.error.lock() = Some(e.error().to_string());
                        }
                        let _ = pipeline.set_state(gst::State::Null);
                        running = None;
                        *s.backend.lock() = None;
                        continue;
                    }
                    let pixels = match picture {
                        Some(p) if s.enabled.load(Ordering::Relaxed) => p,
                        _ => standby.clone(),
                    };
                    let _ = src.push_buffer(gst::Buffer::from_mut_slice(pixels));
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
    fn video(&self, gpu: &Gpu, texture: &Arc<wgpu::Texture>, _time: f64) {
        if !self.shared.enabled.load(Ordering::Relaxed) || self.shared.backend.lock().is_none() {
            return;
        }
        let size = texture.size();
        if (size.width, size.height) != (WIDTH, HEIGHT) {
            return;
        }
        let rgba = crate::compositor::readback(gpu, texture);
        if let Err(TrySendError::Full(_)) = self.tx.try_send(rgba) {
            // The writer is still busy with the last picture: skip this one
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
    fn the_module_is_asked_for_one_named_device() {
        let args = modprobe_arguments();
        assert_eq!(args[0], "v4l2loopback");
        assert!(args.contains(&"card_label=Multicorder Camera".to_string()));
        assert!(args.contains(&"exclusive_caps=1".to_string()));
    }
}
