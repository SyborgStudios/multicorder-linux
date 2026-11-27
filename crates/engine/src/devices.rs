//! Devices for the library (Mac: `App/DeviceLibrary.swift`): cameras, microphones and speakers
//! as GStreamer's device providers report them (PipeWire; PulseAudio and V4L2 on systems without).
//!
//! A device is remembered by its node name (`alsa_input.usb-…`, `v4l2_input.pci-…`), which stays
//! the same across restarts and replugging. Screens and windows are not listed here: under Wayland
//! the desktop's own picker chooses them (see `platform::portal`).

use gstreamer as gst;
use gstreamer::prelude::*;
use mc_model::settings::DeviceRef;
use std::sync::OnceLock;

/// Name of our own virtual camera: never offered as a source (it would feed back).
pub const VIRTUAL_CAMERA_NAME: &str = "Multicorder Camera";
/// Name and node name of our own virtual microphone: not offered as a source either.
pub const VIRTUAL_MICROPHONE_NAME: &str = "Multicorder Microphone";
pub const VIRTUAL_MICROPHONE_NODE: &str = "multicorder-microphone";

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Devices {
    pub cameras: Vec<DeviceRef>,
    pub microphones: Vec<DeviceRef>,
    /// Output devices (system audio is captured from their monitor)
    pub speakers: Vec<DeviceRef>,
    pub default_microphone: Option<DeviceRef>,
    pub default_speaker: Option<DeviceRef>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DeviceClass {
    Camera,
    Microphone,
    Speaker,
}

/// One monitor for the lifetime of the process: the providers keep its list current as devices
/// come and go, so a scan is only a lookup.
fn monitor() -> Option<&'static gst::DeviceMonitor> {
    static MONITOR: OnceLock<Option<gst::DeviceMonitor>> = OnceLock::new();
    MONITOR
        .get_or_init(|| {
            let monitor = gst::DeviceMonitor::new();
            monitor.add_filter(Some("Video/Source"), None);
            monitor.add_filter(Some("Audio/Source"), None);
            monitor.add_filter(Some("Audio/Sink"), None);
            // Nobody reads the added/removed messages; do not let them pile up.
            monitor.bus().set_flushing(true);
            monitor.start().ok().map(|_| monitor)
        })
        .as_ref()
}

/// Not every video source PipeWire lists is a camera: while a screen is being shared, the
/// desktop's stream for it is one too (Hyprland's carries no description and would appear as a
/// camera called "unknown"). A camera says so, or belongs to a capture device.
fn is_camera(role: Option<&str>, has_device: bool) -> bool {
    has_device || role.is_some_and(|r| r.eq_ignore_ascii_case("camera"))
}

/// Our own virtual microphone, by its name or by the name of its node (a second one of the same
/// name gets a number appended by the sound server).
fn is_own_microphone(name: &str, node: Option<&str>) -> bool {
    name.starts_with(VIRTUAL_MICROPHONE_NAME) || node.is_some_and(|n| n.starts_with(VIRTUAL_MICROPHONE_NODE))
}

struct Entry {
    device: gst::Device,
    class: DeviceClass,
    id: String,
    name: String,
    default: bool,
    /// An output that is the machine's own speakers (not headphones, HDMI, USB or Bluetooth)
    own_speakers: bool,
}

fn entries() -> Vec<Entry> {
    let Some(monitor) = monitor() else { return Vec::new() };
    let mut out: Vec<Entry> = Vec::new();
    for device in monitor.devices() {
        let class = device.device_class().to_string();
        let class = if class.starts_with("Video/Source") || class.starts_with("Source/Video") {
            DeviceClass::Camera
        } else if class.starts_with("Audio/Source") {
            DeviceClass::Microphone
        } else if class.starts_with("Audio/Sink") {
            DeviceClass::Speaker
        } else {
            continue;
        };
        let props = device.properties();
        let get = |k: &str| props.as_ref().and_then(|p| p.get::<String>(k).ok()).filter(|s| !s.is_empty());
        let flag = |k: &str| props.as_ref().and_then(|p| p.get::<bool>(k).ok()).unwrap_or(false);
        // The monitor of an output is system audio, not a microphone.
        if class == DeviceClass::Microphone && get("device.class").as_deref() == Some("monitor") {
            continue;
        }
        let name = clean_name(&device.display_name());
        if name.starts_with(VIRTUAL_CAMERA_NAME) || is_own_microphone(&name, get("node.name").as_deref()) {
            continue;
        }
        if class == DeviceClass::Camera && !is_camera(get("media.role").as_deref(), get("device.api").or_else(|| get("api.v4l2.path")).or_else(|| get("device.path")).is_some()) {
            continue;
        }
        let internal = device.find_property("internal-name").and_then(|_| device.property::<Option<String>>("internal-name"));
        let Some(id) = get("node.name").or(internal).or_else(|| get("api.v4l2.path")).or_else(|| get("device.path")) else { continue };
        // The same camera can come from two providers (PipeWire and V4L2): keep the first.
        let v4l2_path = get("api.v4l2.path").or_else(|| get("device.path"));
        let duplicate = out.iter().any(|e| {
            e.class == class && (e.id == id || (v4l2_path.is_some() && e.device.properties().and_then(|p| p.get::<String>("api.v4l2.path").ok()) == v4l2_path))
        });
        if duplicate {
            continue;
        }
        // The sound card's "Speaker" output, as laptops have it: its profile says so.
        let says_speaker = |k: &str| get(k).is_some_and(|v| v.to_lowercase().contains("speaker"));
        let own_speakers = class == DeviceClass::Speaker
            && (says_speaker("device.profile.description") || says_speaker("node.nick"))
            && get("device.bus").is_none_or(|bus| bus == "pci" || bus == "platform");
        out.push(Entry { device, class, id, name, default: flag("is-default") || flag("device.default"), own_speakers });
    }
    out
}

/// Cameras and audio devices that are connected right now.
pub fn scan() -> Devices {
    let mut out = Devices::default();
    for e in entries() {
        let device = DeviceRef { id: e.id, name: e.name };
        match e.class {
            DeviceClass::Camera => out.cameras.push(device),
            DeviceClass::Microphone => {
                if e.default {
                    out.default_microphone = Some(device.clone());
                }
                out.microphones.push(device);
            }
            DeviceClass::Speaker => {
                if e.default {
                    out.default_speaker = Some(device.clone());
                }
                out.speakers.push(device);
            }
        }
    }
    out.cameras.sort_by(|a, b| a.name.cmp(&b.name));
    out.microphones.sort_by(|a, b| a.name.cmp(&b.name));
    out.speakers.sort_by(|a, b| a.name.cmp(&b.name));
    if out.default_microphone.is_none() {
        out.default_microphone = out.microphones.first().cloned();
    }
    out
}

/// The connected device with this id, if it is there.
pub fn find(class: DeviceClass, id: &str) -> Option<gst::Device> {
    entries().into_iter().find(|e| e.class == class && e.id == id).map(|e| e.device)
}

/// "C270 HD WEBCAM (V4L2)" → "C270 HD WEBCAM".
pub fn clean_name(name: &str) -> String {
    name.trim().trim_end_matches(" (V4L2)").trim_end_matches(" (libcamera)").to_string()
}

// ---------- audio ----------

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum AudioApi {
    /// PulseAudio protocol (PulseAudio itself or PipeWire's pulse server): sample-exact timestamps
    Pulse,
    PipeWire,
    /// Whatever GStreamer finds (ALSA); the default device only
    Auto,
}

/// How sound is captured and played. `MULTICORDER_AUDIO=pulse|pipewire|auto` overrides.
pub fn audio_api() -> AudioApi {
    static API: OnceLock<AudioApi> = OnceLock::new();
    *API.get_or_init(|| {
        let has = |n: &str| gst::ElementFactory::find(n).is_some();
        match std::env::var("MULTICORDER_AUDIO").ok().as_deref() {
            Some("pulse") if has("pulsesrc") => AudioApi::Pulse,
            Some("pipewire") if has("pipewiresrc") => AudioApi::PipeWire,
            Some("auto") => AudioApi::Auto,
            _ if has("pulsesrc") => AudioApi::Pulse,
            _ if has("pipewiresrc") => AudioApi::PipeWire,
            _ => AudioApi::Auto,
        }
    })
}

/// Quote a value for a pipeline description.
pub(crate) fn quoted(value: &str) -> String {
    format!("\"{}\"", value.replace('\\', "\\\\").replace('"', "\\\""))
}

/// Source element capturing a microphone (`None`: the default one).
pub fn microphone_element(device: Option<&str>) -> String {
    match (audio_api(), device) {
        (AudioApi::Pulse, Some(d)) => format!("pulsesrc name=src device={}", quoted(d)),
        (AudioApi::Pulse, None) => "pulsesrc name=src".into(),
        (AudioApi::PipeWire, Some(d)) => format!("pipewiresrc name=src target-object={}", quoted(d)),
        (AudioApi::PipeWire, None) => "pipewiresrc name=src".into(),
        (AudioApi::Auto, _) => "autoaudiosrc name=src".into(),
    }
}

/// Source element capturing what an output device plays (`None`: the default output).
pub fn system_audio_element(speaker: Option<&str>) -> Option<String> {
    Some(match (audio_api(), speaker) {
        (AudioApi::Pulse, Some(d)) => format!("pulsesrc name=src device={}", quoted(&format!("{d}.monitor"))),
        (AudioApi::Pulse, None) => "pulsesrc name=src device=@DEFAULT_MONITOR@".into(),
        (AudioApi::PipeWire, Some(d)) => format!("pipewiresrc name=src target-object={} stream-properties=\"props,stream.capture.sink=true\"", quoted(d)),
        (AudioApi::PipeWire, None) => "pipewiresrc name=src stream-properties=\"props,stream.capture.sink=true\"".into(),
        (AudioApi::Auto, _) => return None,
    })
}

/// Sink element playing on the default output with little delay (monitoring, editor playback).
pub fn playback_element() -> &'static str {
    match audio_api() {
        AudioApi::Pulse => "pulsesink name=out buffer-time=60000 latency-time=10000",
        AudioApi::PipeWire => "pipewiresink name=out",
        AudioApi::Auto => "autoaudiosink name=out",
    }
}

/// The output the sync check's clicks are played on: the machine's own speakers if it has some –
/// a microphone in front of the screen hears those even while headphones are the default output
/// – else the default output. `MULTICORDER_SYNC_SPEAKER=<device>` names another one.
pub fn click_speaker() -> Option<DeviceRef> {
    if let Some(id) = std::env::var("MULTICORDER_SYNC_SPEAKER").ok().filter(|v| !v.is_empty()) {
        return Some(DeviceRef { name: id.clone(), id });
    }
    let speakers: Vec<Entry> = entries().into_iter().filter(|e| e.class == DeviceClass::Speaker).collect();
    let chosen = speakers.iter().find(|e| e.own_speakers).or_else(|| speakers.iter().find(|e| e.default))?;
    Some(DeviceRef { id: chosen.id.clone(), name: chosen.name.clone() })
}

/// Sink element playing on an output device (`None`: the default one) at exactly the times its
/// buffers are stamped with – the sync check's clicks.
pub fn timed_playback_element(device: Option<&str>) -> String {
    match (audio_api(), device) {
        (AudioApi::Pulse, Some(d)) => format!("pulsesink name=out device={}", quoted(d)),
        (AudioApi::Pulse, None) => "pulsesink name=out".into(),
        (AudioApi::PipeWire, Some(d)) => format!("pipewiresink name=out target-object={}", quoted(d)),
        (AudioApi::PipeWire, None) => "pipewiresink name=out".into(),
        (AudioApi::Auto, _) => "autoaudiosink name=out".into(),
    }
}

// ---------- cameras ----------

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct CameraMode {
    /// Motion JPEG (decoded here) instead of raw pictures
    pub jpeg: bool,
    pub width: u32,
    pub height: u32,
    /// Frames per second as a fraction
    pub rate: (i32, i32),
}

impl CameraMode {
    pub fn fps(&self) -> f64 {
        self.rate.0 as f64 / self.rate.1.max(1) as f64
    }

    /// Caps selecting exactly this mode.
    pub fn caps(&self) -> String {
        let media = if self.jpeg { "image/jpeg" } else { "video/x-raw" };
        format!("{media},width={},height={},framerate={}/{}", self.width, self.height, self.rate.0, self.rate.1)
    }
}

/// Every mode a camera offers in system memory.
pub fn camera_modes(caps: &gst::Caps) -> Vec<CameraMode> {
    let mut out = Vec::new();
    for (structure, features) in caps.iter_with_features() {
        let jpeg = match structure.name().as_str() {
            "image/jpeg" => true,
            "video/x-raw" => false,
            _ => continue,
        };
        // Pictures in GPU memory (DMA-BUF) are not read here.
        if !features.is_any() && features.iter().any(|f| f != gst::CAPS_FEATURE_MEMORY_SYSTEM_MEMORY) {
            continue;
        }
        if structure.get::<&str>("format").ok() == Some("DMA_DRM") {
            continue;
        }
        let (Some(width), Some(height)) = (int_field(structure, "width"), int_field(structure, "height")) else { continue };
        for rate in rates(structure) {
            if rate.0 > 0 && rate.1 > 0 {
                out.push(CameraMode { jpeg, width, height, rate });
            }
        }
    }
    out
}

/// A fixed value, or the upper end of a range.
fn int_field(s: &gst::StructureRef, name: &str) -> Option<u32> {
    if let Ok(v) = s.get::<i32>(name) {
        return u32::try_from(v).ok().filter(|v| *v > 0);
    }
    s.get::<gst::IntRange<i32>>(name).ok().and_then(|r| u32::try_from(r.max()).ok()).filter(|v| *v > 0 && *v < 100_000)
}

fn rates(s: &gst::StructureRef) -> Vec<(i32, i32)> {
    if let Ok(f) = s.get::<gst::Fraction>("framerate") {
        return vec![(f.numer(), f.denom())];
    }
    if let Ok(list) = s.get::<gst::List>("framerate") {
        return list.iter().filter_map(|v| v.get::<gst::Fraction>().ok()).map(|f| (f.numer(), f.denom())).collect();
    }
    if let Ok(range) = s.get::<gst::FractionRange>("framerate") {
        let max = range.max();
        // An open range: offer the usual rates inside it
        let top = max.numer() as f64 / max.denom().max(1) as f64;
        return [60, 30, 25, 15].into_iter().filter(|r| *r as f64 <= top + 0.01).map(|r| (r, 1)).collect();
    }
    // No rate given (some virtual cameras): assume the usual one
    vec![(30, 1)]
}

/// The mode that comes closest to what is wanted. Smooth motion counts more than size: a camera
/// that only reaches 7.5 fps raw at 720p is used with Motion JPEG at 30 fps instead.
pub fn pick_camera_mode(modes: &[CameraMode], want: Option<(u32, u32)>, want_fps: u32) -> Option<CameraMode> {
    let want_fps = if want_fps == 0 { 30.0 } else { want_fps as f64 };
    let (want_w, want_h) = want.unwrap_or((1920, 1080));
    let want_aspect = want_w as f64 / want_h as f64;
    let want_area = want_w as u64 * want_h as u64;
    let score = |m: &CameraMode| {
        let fps = m.fps();
        let smooth = fps >= want_fps * 0.8;
        // Not faster than asked (it would only be dropped), but close to it
        let rate_distance = if fps <= want_fps + 0.5 { want_fps - fps } else { (fps - want_fps) * 2.0 };
        let aspect = (m.width as f64 / m.height as f64 / want_aspect - 1.0).abs() < 0.03;
        let area = m.width as u64 * m.height as u64;
        let fits = m.width <= want_w && m.height <= want_h;
        let size_distance = if fits { want_area - area } else { area };
        (smooth, aspect, fits, std::cmp::Reverse(size_distance), std::cmp::Reverse((rate_distance * 100.0) as i64), !m.jpeg)
    };
    modes.iter().copied().max_by_key(score)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn our_own_microphone_is_not_a_source() {
        assert!(is_own_microphone("Multicorder Microphone", Some("multicorder-microphone")));
        // as the PulseAudio protocol lists it, and a second instance's
        assert!(is_own_microphone("Multicorder Microphone", None));
        assert!(is_own_microphone("unknown", Some("multicorder-microphone-2")));
        assert!(!is_own_microphone("RØDE NT1 5th Gen Mono", Some("alsa_input.usb-R__DE")));
        assert!(!is_own_microphone("Webcam C270 Mono", None));
    }

    #[test]
    fn a_shared_screen_is_not_a_camera() {
        // a webcam through PipeWire, and through V4L2 directly
        assert!(is_camera(Some("Camera"), true));
        assert!(is_camera(None, true));
        // another program's virtual camera
        assert!(is_camera(Some("Camera"), false));
        // the desktop's stream of a shared screen (node "xdg-desktop-portal-hyprland")
        assert!(!is_camera(None, false));
        assert!(!is_camera(Some("Screen"), false));
    }

    fn mode(jpeg: bool, w: u32, h: u32, fps: i32) -> CameraMode {
        CameraMode { jpeg, width: w, height: h, rate: (fps, 1) }
    }

    /// The modes of a Logitech C270: raw is only fast up to 640×480.
    fn c270() -> Vec<CameraMode> {
        let mut m = Vec::new();
        for fps in [30, 25, 20, 15, 10, 5] {
            m.push(mode(false, 640, 480, fps));
            m.push(mode(false, 640, 360, fps));
            for (w, h) in [(640, 480), (640, 360), (960, 720), (1280, 720), (1280, 960)] {
                m.push(mode(true, w, h, fps));
            }
        }
        for fps in [10, 5] {
            m.push(mode(false, 960, 720, fps));
        }
        m.push(CameraMode { jpeg: false, width: 1280, height: 720, rate: (15, 2) });
        m.push(mode(false, 1280, 720, 5));
        m
    }

    #[test]
    fn smooth_motion_beats_raw_pictures() {
        let m = pick_camera_mode(&c270(), Some((1280, 720)), 30).unwrap();
        assert_eq!(m, mode(true, 1280, 720, 30));
    }

    #[test]
    fn a_larger_wish_takes_the_largest_in_the_same_shape() {
        // 1080p is not offered: 720p in 16:9 rather than 1280×960 in 4:3
        let m = pick_camera_mode(&c270(), Some((1920, 1080)), 30).unwrap();
        assert_eq!((m.width, m.height, m.jpeg), (1280, 720, true));
        // Automatic behaves like 1080p
        assert_eq!(pick_camera_mode(&c270(), None, 0).unwrap(), m);
    }

    #[test]
    fn raw_is_preferred_when_it_is_fast_enough() {
        let m = pick_camera_mode(&c270(), Some((640, 360)), 30).unwrap();
        assert_eq!(m, mode(false, 640, 360, 30));
    }

    #[test]
    fn the_rate_is_not_exceeded() {
        let modes = [mode(false, 1920, 1080, 60), mode(false, 1920, 1080, 30), mode(false, 1920, 1080, 15)];
        assert_eq!(pick_camera_mode(&modes, Some((1920, 1080)), 30).unwrap().rate, (30, 1));
        assert_eq!(pick_camera_mode(&modes, Some((1920, 1080)), 60).unwrap().rate, (60, 1));
        // 24 is not offered: 30 is closer than 15 and still smooth
        assert_eq!(pick_camera_mode(&modes, Some((1920, 1080)), 24).unwrap().rate, (30, 1));
    }

    #[test]
    fn caps_name_one_mode() {
        assert_eq!(mode(true, 1280, 720, 30).caps(), "image/jpeg,width=1280,height=720,framerate=30/1");
        assert_eq!(CameraMode { jpeg: false, width: 640, height: 480, rate: (15, 2) }.caps(), "video/x-raw,width=640,height=480,framerate=15/2");
    }

    #[test]
    fn names_lose_the_api_suffix() {
        assert_eq!(clean_name("C270 HD WEBCAM (V4L2)"), "C270 HD WEBCAM");
        assert_eq!(clean_name("RØDE NT1 5th Gen Mono"), "RØDE NT1 5th Gen Mono");
    }
}
