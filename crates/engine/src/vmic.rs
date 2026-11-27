//! Virtual microphone (Mac: `VirtualMicrophone`, with a Core Audio driver that is installed
//! separately): the sound of the virtual camera output as a microphone other programs can choose,
//! so a meeting app that takes "Multicorder Camera" can take the matching sound.
//!
//! Linux needs no driver and no installer for it: PipeWire lets a program offer a node of class
//! `Audio/Source`, and that is a microphone to everything – programs that use PipeWire and
//! programs that use the PulseAudio protocol alike. The node is there while Multicorder offers
//! it and gone with it. It is given the lowest priority, so it does not take the default
//! microphone's place while there is another one.
//!
//! Meeting apps take picture and sound from two devices and play both as they arrive, and the
//! sound arrives the mixer's latency later than the picture. So, as on the Mac: while a program
//! listens to the microphone, the camera holds its pictures back until their sound is there;
//! while nobody does (the meeting app has a real microphone), pictures go out without delay.
//! Whether somebody listens is asked from the sound server twice a second.

use crate::audio_timeline::AudioTimeline;
use crate::monitor::{Monitor, READ_MARGIN};
use crate::vcam::VirtualCameraSink;
use anyhow::{anyhow, Result};
use gstreamer as gst;
use gstreamer::prelude::*;
use parking_lot::Mutex;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::Arc;
use std::time::Duration;

/// Name under which other programs list the microphone.
pub const DEVICE_NAME: &str = crate::devices::VIRTUAL_MICROPHONE_NAME;
/// Name of its node (`pactl list sources`, `pw-record --target …`).
pub const NODE_NAME: &str = crate::devices::VIRTUAL_MICROPHONE_NODE;

/// How long a sound takes from being played into the node until a program that records from it
/// has it: the sound server hands sound on in portions of about 20 ms.
pub const TRANSIT: f64 = 0.02;

/// Can a microphone be offered on this system?
pub fn available() -> bool {
    gst::ElementFactory::find("pipewiresink").is_some()
}

/// How long after its capture a sound reaches whoever listens to the microphone, when the mix is
/// read `mix_latency` seconds behind real time – the virtual camera shows its pictures at the
/// same moment.
pub fn delay(mix_latency: f64) -> f64 {
    mix_latency + READ_MARGIN + TRANSIT
}

/// What is known about who uses the microphone.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Use {
    /// A program is recording from it
    Listening,
    /// Nobody is
    Idle,
    /// The sound server cannot be asked (no PulseAudio protocol on this system)
    Unknown,
    /// The sound server does not list the microphone: it could not be offered
    Missing,
}

impl Use {
    /// Does the camera hold its pictures back? Also where nobody can say whether somebody
    /// listens: the microphone was asked for, so that is what the timing is made for.
    pub fn holds_pictures(self) -> bool {
        matches!(self, Use::Listening | Use::Unknown)
    }
}

struct Shared {
    stop: AtomicBool,
    /// Latency of the camera output's mix, seconds as the bits of an `f64`
    latency: Arc<AtomicU64>,
    in_use: Mutex<Use>,
    camera: Arc<VirtualCameraSink>,
}

impl Shared {
    fn latency(&self) -> f64 {
        f64::from_bits(self.latency.load(Ordering::Relaxed))
    }

    /// Give the camera the delay that goes with who is listening.
    fn pace_camera(&self) {
        let holds = self.in_use.lock().holds_pictures();
        self.camera.set_delay(if holds { delay(self.latency()) } else { 0.0 });
    }
}

/// Offers the sound of the virtual camera output as a microphone for as long as it lives.
pub struct VirtualMicrophone {
    shared: Arc<Shared>,
    silent: Arc<AtomicBool>,
    _player: Monitor,
}

impl VirtualMicrophone {
    /// `program`: the mix of the camera output, read `latency` seconds behind real time.
    /// `camera`: its pictures are held back while a program listens.
    pub fn start(program: Arc<AudioTimeline>, latency: f64, camera: Arc<VirtualCameraSink>) -> Result<VirtualMicrophone> {
        if !available() {
            return Err(anyhow!("pipewiresink missing"));
        }
        let latency = Arc::new(AtomicU64::new(latency.to_bits()));
        let silent = Arc::new(AtomicBool::new(false));
        // Not `mode=provide` as for the camera: a node that drives the others itself delivers no
        // sound to programs recording from it. As an ordinary stream of class Audio/Source it is
        // run by the sound server's own clock, like a real microphone.
        let player = Monitor::start_into(
            program,
            latency.clone(),
            "pipewiresink name=out mode=render",
            |out| {
                let props = gst::Structure::builder("props")
                    .field("media.class", "Audio/Source")
                    .field("node.name", NODE_NAME)
                    .field("node.description", DEVICE_NAME)
                    .field("node.nick", DEVICE_NAME)
                    .field("device.icon-name", "audio-input-microphone")
                    // behind every other microphone when the system picks its default one
                    .field("priority.session", "0")
                    .field("priority.driver", "0")
                    .build();
                out.set_property("stream-properties", props);
                if out.find_property("client-name").is_some() {
                    out.set_property("client-name", "Multicorder");
                }
            },
            silent.clone(),
        )?;
        let shared = Arc::new(Shared { stop: AtomicBool::new(false), latency, in_use: Mutex::new(Use::Idle), camera });
        let s = shared.clone();
        // Not joined when the microphone goes: it may be waiting for the sound server's answer.
        std::thread::Builder::new().name("vmic-watch".into()).spawn(move || watch(s))?;
        Ok(VirtualMicrophone { shared, silent, _player: player })
    }

    /// The mix's latency changed (an effect was added, the output moved along a chain).
    pub fn set_latency(&self, latency: f64) {
        if self.shared.latency.swap(latency.to_bits(), Ordering::Relaxed) != latency.to_bits() {
            self.shared.pace_camera();
        }
    }

    /// Silence instead of the mix (the camera shows its standby picture: "only while recording").
    pub fn set_silent(&self, silent: bool) {
        self.silent.store(silent, Ordering::Relaxed);
    }

    pub fn in_use(&self) -> Use {
        *self.shared.in_use.lock()
    }
}

impl Drop for VirtualMicrophone {
    fn drop(&mut self) {
        self.shared.stop.store(true, Ordering::SeqCst);
        self.shared.camera.set_delay(0.0);
    }
}

/// Ask the sound server twice a second whether somebody records from the microphone.
fn watch(shared: Arc<Shared>) {
    let mut client: Option<pulseaudio::Client> = None;
    let mut tries = 0u32;
    // The node takes a moment to appear: not called missing before it had two seconds
    let mut absent = 0u32;
    while !shared.stop.load(Ordering::SeqCst) {
        if client.is_none() && tries.is_multiple_of(10) {
            client = connect();
        }
        tries = tries.wrapping_add(1);
        let found = match &client {
            Some(c) => match source_state(c) {
                Ok(state) => state,
                Err(()) => {
                    // the connection is gone (the sound server was restarted): a new one next time
                    client = None;
                    tries = 0;
                    None
                }
            },
            None => None,
        };
        let in_use = match (&client, found) {
            (_, Some(true)) => Use::Listening,
            (_, Some(false)) => Use::Idle,
            (None, None) => Use::Unknown,
            (Some(_), None) => {
                absent += 1;
                if absent > 4 {
                    Use::Missing
                } else {
                    Use::Idle
                }
            }
        };
        if found.is_some() {
            absent = 0;
        }
        if shared.stop.load(Ordering::SeqCst) {
            break;
        }
        *shared.in_use.lock() = in_use;
        shared.pace_camera();
        std::thread::sleep(Duration::from_millis(500));
    }
}

/// The length a PulseAudio cookie has.
const COOKIE_LENGTH: usize = 256;

/// The cookie to greet the sound server with: the user's, where there is one to read. PipeWire's
/// server takes any, but insists on the length – and in a sandbox (Flatpak) there is the socket
/// and no cookie file where it is usually looked for. Without this the app could not ask who is
/// listening there, and held the camera's pictures back all the time.
fn cookie(found: Option<Vec<u8>>) -> Vec<u8> {
    found.filter(|c| c.len() == COOKIE_LENGTH).unwrap_or_else(|| vec![0; COOKIE_LENGTH])
}

/// A connection to the sound server over the PulseAudio protocol (`None`: there is none).
fn connect() -> Option<pulseaudio::Client> {
    let socket = std::os::unix::net::UnixStream::connect(pulseaudio::socket_path_from_env()?).ok()?;
    let in_config = std::env::var_os("XDG_CONFIG_HOME").map(|c| std::path::PathBuf::from(c).join("pulse/cookie"));
    let found = in_config.into_iter().chain(pulseaudio::cookie_path_from_env()).find_map(|path| std::fs::read(path).ok());
    pulseaudio::Client::new_unix(c"Multicorder", socket, Some(cookie(found))).ok()
}

/// Is a program recording from our microphone? `Ok(None)`: the server does not list it;
/// `Err`: the server did not answer.
fn source_state(client: &pulseaudio::Client) -> Result<Option<bool>, ()> {
    use pulseaudio::protocol::SourceState;
    let sources = pollster::block_on(client.list_sources()).map_err(|_| ())?;
    let own = std::process::id().to_string();
    // Ours: by the node's name, and – should two Multicorders run – the one this process made.
    let named: Vec<_> = sources.iter().filter(|s| s.name.to_string_lossy().starts_with(NODE_NAME)).collect();
    let ours = named
        .iter()
        .find(|s| s.props.get(pulseaudio::protocol::Prop::ApplicationProcessId).is_some_and(|pid| String::from_utf8_lossy(pid).trim_end_matches('\0') == own))
        .or(named.first());
    Ok(ours.map(|s| s.state == SourceState::Running))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_picture_arrives_with_the_sound() {
        // Sound captured now leaves the mixer its latency later, is read a margin after that, and
        // takes a moment through the sound server.
        assert!((delay(0.12) - 0.17).abs() < 1e-9);
        assert!(delay(0.12) < crate::vcam::MAXIMUM_DELAY);
    }

    #[test]
    fn the_sound_server_is_greeted_with_a_cookie_of_the_right_length() {
        // the user's own
        assert_eq!(cookie(Some(vec![7; COOKIE_LENGTH])), vec![7; COOKIE_LENGTH]);
        // none to read (a sandbox), or something that is no cookie: PipeWire's server wants the
        // length, whatever is in it
        assert_eq!(cookie(None), vec![0; COOKIE_LENGTH]);
        assert_eq!(cookie(Some(Vec::new())), vec![0; COOKIE_LENGTH]);
    }

    #[test]
    fn pictures_wait_only_while_somebody_listens() {
        assert!(Use::Listening.holds_pictures());
        assert!(!Use::Idle.holds_pictures());
        // could not be offered: nobody can be listening
        assert!(!Use::Missing.holds_pictures());
        // nobody to ask: timed for the microphone that was asked for
        assert!(Use::Unknown.holds_pictures());
    }
}
