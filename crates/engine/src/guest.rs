//! Gäste per Link (Mac: `Guest/GuestSignaling.swift`, `GuestConnection.swift`, `GuestSource.swift`).
//! Treffpunkt wie am Mac (`multicorder.net/api/guest.php`): die App legt ein Angebot ab und
//! bekommt einen Raum für den Link, der Browser des Gastes legt seine Antwort ab, die App holt sie
//! und legt gleich das nächste Angebot ab – der Link gilt, bis die Einladung endet. Ein Angebot
//! enthält alle Netzwerk-Kandidaten (kein Trickle). Die Verbindung selbst ist `webrtcbin`:
//! Ton (Opus, stereo, 128 kbit/s) und Bild (VP8) in beide Richtungen, ein zweites Bild nur
//! empfangen (geteilter Bildschirm) und der Datenkanal `control`.

use crate::audio_timeline::AudioTimeline;
use crate::clock;
use crate::compositor::readback;
use crate::gpu::Gpu;
use crate::output::Timelines;
use crate::upload::FrameUploader;
use crate::video_hub::{Frame, VideoHubs};
use anyhow::{anyhow, bail, Result};
use gstreamer as gst;
use gstreamer::prelude::*;
use gstreamer_app as gst_app;
use gstreamer_sdp as gst_sdp;
use gstreamer_webrtc as gst_webrtc;
use mc_model::i18n::tr;
use parking_lot::Mutex;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::mpsc::{channel, Receiver, Sender};
use std::sync::Arc;
use std::time::{Duration, Instant};
use uuid::Uuid;

pub const STUN: &str = "stun://stun.l.google.com:19302";

/// Der Treffpunkt (zum Testen `MULTICORDER_GUEST_SERVER=http://127.0.0.1:8090`).
pub fn server() -> String {
    std::env::var("MULTICORDER_GUEST_SERVER").unwrap_or_else(|_| "https://multicorder.net".into()).trim_end_matches('/').to_string()
}

/// Video-Hub und Ton-Zeitleiste, unter denen die Ausgabe *zum* Gast liegt (sein Rückweg).
pub fn return_id(guest: Uuid) -> Uuid {
    Uuid::from_u128(guest.as_u128() ^ 0x5265_7475_726e_0000_0000_0000_0000_0001)
}

// ---------- Treffpunkt ----------

#[derive(Clone, Debug, PartialEq)]
pub struct Room {
    pub id: String,
    pub secret: String,
    pub link: String,
}

fn api(action: &str, query: &[(&str, &str)]) -> String {
    let mut url = format!("{}/api/guest.php?action={action}", server());
    for (k, v) in query {
        url += &format!("&{k}={}", urlencode(v));
    }
    url
}

fn urlencode(s: &str) -> String {
    s.bytes()
        .map(|b| match b {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'~' => (b as char).to_string(),
            _ => format!("%{b:02X}"),
        })
        .collect()
}

fn agent() -> ureq::Agent {
    ureq::AgentBuilder::new().timeout(Duration::from_secs(15)).build()
}

fn create_room(offer: &str, host: &str) -> Result<Room> {
    let r = agent().post(&api("create", &[])).send_json(serde_json::json!({ "offer": offer, "host": host }));
    match r {
        Ok(resp) => {
            let v: serde_json::Value = resp.into_json()?;
            let id = v["room"].as_str().ok_or_else(|| anyhow!("room"))?.to_string();
            let secret = v["secret"].as_str().ok_or_else(|| anyhow!("secret"))?.to_string();
            Ok(Room { link: format!("{}/join/#{id}", server()), id, secret })
        }
        Err(ureq::Error::Status(503, _)) => bail!("{}", tr("Der Einladungsdienst ist gerade ausgelastet. Bitte gleich noch einmal.", "The invitation service is busy. Please try again in a moment.")),
        Err(ureq::Error::Status(s, _)) => bail!("{} ({s})", tr("Der Einladungsdienst hat nicht richtig geantwortet", "The invitation service didn't answer properly")),
        Err(e) => bail!("{e}"),
    }
}

enum Polled {
    Nothing,
    Answer { sdp: String, name: String },
    Expired,
}

fn poll_answer(room: &Room) -> Result<Polled> {
    match agent().get(&api("answer", &[("room", &room.id), ("secret", &room.secret)])).call() {
        Ok(resp) if resp.status() == 204 => Ok(Polled::Nothing),
        Ok(resp) => {
            let v: serde_json::Value = resp.into_json()?;
            let sdp = v["answer"].as_str().ok_or_else(|| anyhow!("answer"))?.to_string();
            Ok(Polled::Answer { sdp, name: v["name"].as_str().unwrap_or("").to_string() })
        }
        Err(ureq::Error::Status(404, _)) => Ok(Polled::Expired),
        Err(e) => bail!("{e}"),
    }
}

fn renew(room: &Room, offer: &str) -> Result<bool> {
    match agent().post(&api("renew", &[("room", &room.id), ("secret", &room.secret)])).send_json(serde_json::json!({ "offer": offer })) {
        Ok(_) => Ok(true),
        Err(ureq::Error::Status(404, _)) => Ok(false),
        Err(e) => bail!("{e}"),
    }
}

fn close_room(room: &Room) {
    let _ = agent().post(&api("close", &[("room", &room.id), ("secret", &room.secret)])).send_json(serde_json::json!({}));
}

// ---------- SDP ----------

/// Unser Angebot, wie wir es wollen: Opus stereo mit Podcast-Bitrate, keine Bildlage-Erweiterung
/// (ein Handy dreht sein Bild dann selbst, statt es liegend mit einem Hinweis zu schicken).
pub fn prepared_sdp(sdp: &str) -> String {
    let lines: Vec<&str> = sdp.split("\r\n").filter(|l| !l.contains("urn:3gpp:video-orientation")).collect();
    let payload = lines
        .iter()
        .find(|l| l.starts_with("a=rtpmap:") && l.to_lowercase().contains("opus/48000"))
        .and_then(|l| l["a=rtpmap:".len()..].split(' ').next())
        .map(str::to_string);
    let Some(pt) = payload else { return lines.join("\r\n") };
    let prefix = format!("a=fmtp:{pt} ");
    let has_fmtp = lines.iter().any(|l| l.starts_with(&prefix));
    let mut out: Vec<String> = Vec::new();
    for l in &lines {
        if let Some(rest) = l.strip_prefix(&prefix) {
            let mut params: Vec<String> = rest.split(';').map(|s| s.trim().to_string()).filter(|p| !p.is_empty() && !p.starts_with("stereo=") && !p.starts_with("sprop-stereo=") && !p.starts_with("maxaveragebitrate=")).collect();
            params.extend(["stereo=1".to_string(), "sprop-stereo=1".to_string(), "maxaveragebitrate=128000".to_string()]);
            out.push(format!("{prefix}{}", params.join(";")));
        } else {
            out.push(l.to_string());
            if !has_fmtp && l.starts_with(&format!("a=rtpmap:{pt} ")) {
                out.push(format!("{prefix}stereo=1;sprop-stereo=1;maxaveragebitrate=128000"));
            }
        }
    }
    out.join("\r\n")
}

// ---------- Verbindung ----------

/// Two different numbers, new for every connection, by which the guest's browser tells the
/// host's sound from its picture (RTP: SSRC).
fn stream_ids() -> (u32, u32) {
    let random = Uuid::new_v4().as_u128();
    let audio = (random as u32).max(1);
    let video = ((random >> 32) as u32).max(1);
    (audio, if video == audio { audio ^ 0x5555_5555 } else { video })
}

/// The offer with the host's sound and picture named (`a=ssrc`) where it does not name them yet:
/// in its first audio and its first video section, the ones that send. (GStreamer writes these
/// lines itself when the caps behind the payloaders carry the numbers; this makes sure of them.)
pub fn with_streams(sdp: &str, audio: u32, video: u32) -> String {
    let mut lines: Vec<String> = sdp.split("\r\n").map(str::to_string).collect();
    for (media, id) in [("audio", audio), ("video", video)] {
        let Some(start) = lines.iter().position(|l| l.starts_with(&format!("m={media}"))) else { continue };
        let end = (start + 1..lines.len()).find(|i| lines[*i].starts_with("m=") || lines[*i].is_empty()).unwrap_or(lines.len());
        if lines[start..end].iter().any(|l| l.starts_with("a=ssrc:")) {
            continue;
        }
        lines.insert(end, format!("a=ssrc:{id} cname:multicorder"));
        lines.insert(end + 1, format!("a=ssrc:{id} msid:multicorder {media}"));
    }
    lines.join("\r\n")
}

/// The stream numbers an offer announces for a kind of media ("audio", "video"): its `a=ssrc`
/// lines.
pub fn announced_streams(sdp: &str, media: &str) -> Vec<u32> {
    let mut found = Vec::new();
    let mut inside = false;
    for line in sdp.lines().map(str::trim) {
        if let Some(kind) = line.strip_prefix("m=") {
            inside = kind.starts_with(media);
        } else if inside {
            if let Some(id) = line.strip_prefix("a=ssrc:").and_then(|rest| rest.split(' ').next()).and_then(|n| n.parse().ok()) {
                if !found.contains(&id) {
                    found.push(id);
                }
            }
        }
    }
    found
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum ConnState {
    New,
    Connecting,
    Connected,
    Interrupted,
    Failed,
    Closed,
}

/// Was eine Verbindung mit der übrigen Engine teilt.
#[derive(Clone)]
struct Sinks {
    gpu: Arc<Gpu>,
    hubs: VideoHubs,
    guest: Uuid,
    timeline: Arc<AudioTimeline>,
    /// Hub für den geteilten Bildschirm (der Gast-Bildschirm-Node; kann sich ändern)
    screen: Arc<Mutex<Uuid>>,
    sharing: Arc<AtomicBool>,
    frames: Arc<AtomicU64>,
}

struct Connection {
    pipeline: gst::Pipeline,
    webrtc: gst::Element,
    vsrc: gst_app::AppSrc,
    asrc: gst_app::AppSrc,
    /// The numbers the host's sound and picture are sent under (see `stream_ids`)
    streams: (u32, u32),
    control: Mutex<Option<gst_webrtc::WebRTCDataChannel>>,
    state: Arc<Mutex<ConnState>>,
    stop: Arc<AtomicBool>,
    /// The connection is being ended (it still runs for a moment, to deliver its last message):
    /// what arrives over it from now on is no longer shown or heard
    retired: Arc<AtomicBool>,
    threads: Mutex<Vec<std::thread::JoinHandle<()>>>,
}

impl Connection {
    /// Beenden: die Rückweg-Threads halten selbst eine Referenz auf die Verbindung, ein bloßes
    /// Freigeben stoppte sie also nie – die alte Verbindung schriebe weiter ins Bild des Gastes.
    fn shutdown(&self) {
        self.stop.store(true, Ordering::SeqCst);
        let me = std::thread::current().id();
        for t in self.threads.lock().drain(..) {
            if t.thread().id() != me {
                let _ = t.join();
            }
        }
        let _ = self.pipeline.set_state(gst::State::Null);
    }
}

impl Drop for Connection {
    fn drop(&mut self) {
        self.shutdown();
    }
}

fn debug(msg: &str) {
    if std::env::var_os("MC_GUEST_DEBUG").is_some() {
        eprintln!("[Gast {:.1}] {msg}", clock::now());
    }
}

fn promise_reply(p: &gst::Promise) -> Option<gst::Structure> {
    p.wait();
    p.get_reply().map(|s| s.to_owned())
}

impl Connection {
    fn new(sinks: Sinks) -> Result<Arc<Connection>> {
        crate::encode::check(crate::encode::Needs::Guests)?;
        // The offer has to say which packets are the host's sound and which its picture (a=ssrc):
        // a browser sorts what arrives by these numbers. Without them Chrome still finds the
        // picture, but drops every packet of the sound – the guest heard nothing. The numbers get
        // into the offer through the caps behind the payloaders, which then send with them.
        let (audio_ssrc, video_ssrc) = stream_ids();
        // VP8 carries no colour description and browsers decode it as BT.601: convert to that
        // (the converter's own choice for HD would be BT.709 – greens too bright at the guest's).
        let desc = format!(
            "webrtcbin name=w bundle-policy=max-bundle stun-server={STUN} latency=150 \
             appsrc name=asrc format=time is-live=true do-timestamp=true \
               caps=audio/x-raw,format=F32LE,rate=48000,channels=2,layout=interleaved,channel-mask=(bitmask)0x3 \
               ! queue max-size-time=200000000 leaky=downstream ! audioconvert ! audioresample ! opusenc bitrate=128000 frame-size=20 \
               ! rtpopuspay pt=111 ssrc={audio_ssrc} ! application/x-rtp,media=audio,encoding-name=OPUS,payload=111,clock-rate=48000,encoding-params=(string)2,ssrc=(uint){audio_ssrc} ! w. \
             appsrc name=vsrc format=time is-live=true do-timestamp=true \
               caps=video/x-raw,format=RGBA,width=1280,height=720,framerate=30/1,colorimetry=sRGB \
               ! queue max-size-buffers=2 leaky=downstream ! videoconvert ! videoscale ! video/x-raw,width=1280,height=720,format=I420,colorimetry=bt601 \
               ! vp8enc deadline=1 cpu-used=8 threads=4 target-bitrate=1500000 keyframe-max-dist=60 lag-in-frames=0 error-resilient=partitions \
               ! rtpvp8pay pt=96 picture-id-mode=15-bit ssrc={video_ssrc} ! application/x-rtp,media=video,encoding-name=VP8,payload=96,ssrc=(uint){video_ssrc} ! w."
        );
        let pipeline = gst::parse::launch(&desc)?.downcast::<gst::Pipeline>().map_err(|_| anyhow!("keine Pipeline"))?;
        clock::attach(&pipeline);
        let webrtc = pipeline.by_name("w").unwrap();
        let vsrc = pipeline.by_name("vsrc").unwrap().downcast::<gst_app::AppSrc>().unwrap();
        let asrc = pipeline.by_name("asrc").unwrap().downcast::<gst_app::AppSrc>().unwrap();
        // Zweites Bild nur empfangen: der Gast kann seinen Bildschirm jederzeit darauf schicken.
        let caps = gst::Caps::builder("application/x-rtp").field("media", "video").field("encoding-name", "VP8").field("payload", 97i32).field("clock-rate", 90000i32).build();
        let _: gst_webrtc::WebRTCRTPTransceiver = webrtc.emit_by_name("add-transceiver", &[&gst_webrtc::WebRTCRTPTransceiverDirection::Recvonly, &caps]);
        let state = Arc::new(Mutex::new(ConnState::New));
        {
            let state = state.clone();
            webrtc.connect_notify(Some("connection-state"), move |w, _| {
                let s = w.property::<gst_webrtc::WebRTCPeerConnectionState>("connection-state");
                debug(&format!("Verbindung: {s:?}"));
                *state.lock() = match s {
                    gst_webrtc::WebRTCPeerConnectionState::New => ConnState::New,
                    gst_webrtc::WebRTCPeerConnectionState::Connecting => ConnState::Connecting,
                    gst_webrtc::WebRTCPeerConnectionState::Connected => ConnState::Connected,
                    gst_webrtc::WebRTCPeerConnectionState::Disconnected => ConnState::Interrupted,
                    gst_webrtc::WebRTCPeerConnectionState::Failed => ConnState::Failed,
                    _ => ConnState::Closed,
                };
            });
        }
        // Ankommende Bilder und Töne
        let retired = Arc::new(AtomicBool::new(false));
        {
            let weak = pipeline.downgrade();
            let sinks = sinks.clone();
            let retired_for_pads = retired.clone();
            webrtc.connect_pad_added(move |_, pad| {
                if pad.direction() != gst::PadDirection::Src {
                    return;
                }
                let Some(pipeline) = weak.upgrade() else { return };
                let caps = pad.current_caps().unwrap_or_else(|| pad.query_caps(None));
                let media = caps.structure(0).and_then(|s| s.get::<String>("media").ok()).unwrap_or_default();
                let encoding = caps.structure(0).and_then(|s| s.get::<String>("encoding-name").ok()).unwrap_or_default();
                debug(&format!("Eingang {:?}", pad.current_caps()));
                let mline = pad.property::<Option<gst_webrtc::WebRTCRTPTransceiver>>("transceiver").map(|t| t.property::<u32>("mlineindex")).unwrap_or(0);
                if let Err(e) = attach_incoming(&pipeline, pad, &media, &encoding, mline, &sinks, &retired_for_pads) {
                    eprintln!("Gast: Eingang {media}: {e:#}");
                }
            });
        }
        let conn = Arc::new(Connection { pipeline, webrtc, vsrc, asrc, streams: (audio_ssrc, video_ssrc), control: Mutex::new(None), state, stop: Arc::new(AtomicBool::new(false)), retired, threads: Mutex::new(Vec::new()) });
        conn.pipeline.set_state(gst::State::Playing)?;
        // Datenkanal „control“: Nachrichten der Gastseite (Bildschirm teilen)
        let channel: Option<gst_webrtc::WebRTCDataChannel> = conn.webrtc.emit_by_name("create-data-channel", &[&"control", &None::<gst::Structure>]);
        if let Some(ch) = &channel {
            let sharing = sinks.sharing.clone();
            let hubs = sinks.hubs.clone();
            let screen = sinks.screen.clone();
            ch.connect_on_message_string(move |_, msg| {
                let Some(msg) = msg else { return };
                if let Ok(v) = serde_json::from_str::<serde_json::Value>(msg) {
                    if let Some(on) = v["screen"].as_bool() {
                        sharing.store(on, Ordering::Relaxed);
                        if !on {
                            hubs.clear(*screen.lock());
                        }
                    }
                }
            });
        }
        *conn.control.lock() = channel;
        Ok(conn)
    }

    /// Das Angebot für den Gast, mit allen Kandidaten (höchstens 3 s warten).
    fn make_offer(&self) -> Result<String> {
        let promise = gst::Promise::new();
        self.webrtc.emit_by_name::<()>("create-offer", &[&None::<gst::Structure>, &promise]);
        let reply = promise_reply(&promise).ok_or_else(|| anyhow!("kein Angebot"))?;
        let offer = reply.get::<gst_webrtc::WebRTCSessionDescription>("offer")?;
        let text = with_streams(&prepared_sdp(&offer.sdp().as_text()?), self.streams.0, self.streams.1);
        let sdp = gst_sdp::SDPMessage::parse_buffer(text.as_bytes())?;
        let desc = gst_webrtc::WebRTCSessionDescription::new(gst_webrtc::WebRTCSDPType::Offer, sdp);
        self.webrtc.emit_by_name::<()>("set-local-description", &[&desc, &None::<gst::Promise>]);
        let deadline = Instant::now() + Duration::from_secs(3);
        let mut srflx_since: Option<Instant> = None;
        loop {
            let gathering = self.webrtc.property::<gst_webrtc::WebRTCICEGatheringState>("ice-gathering-state");
            if gathering == gst_webrtc::WebRTCICEGatheringState::Complete || Instant::now() > deadline {
                break;
            }
            // Die Außenadresse ist bekannt und einen Moment kam nichts Neues: reicht.
            let local = self.local_sdp().unwrap_or_default();
            if local.contains(" typ srflx") {
                let since = *srflx_since.get_or_insert_with(Instant::now);
                if since.elapsed() > Duration::from_millis(400) {
                    break;
                }
            }
            std::thread::sleep(Duration::from_millis(50));
        }
        let sdp = self.local_sdp().ok_or_else(|| anyhow!("keine Beschreibung"))?;
        if let Some(path) = std::env::var_os("MC_GUEST_OFFER") {
            let _ = std::fs::write(path, &sdp);
        }
        // An offer that does not name the host's sound and picture would connect and then stay
        // silent at the guest's: better no invitation than that.
        if announced_streams(&sdp, "audio").is_empty() || announced_streams(&sdp, "video").is_empty() {
            return Err(anyhow!("the offer does not name the host's sound and picture (a=ssrc)"));
        }
        Ok(sdp)
    }

    fn local_sdp(&self) -> Option<String> {
        let d = self.webrtc.property::<Option<gst_webrtc::WebRTCSessionDescription>>("local-description")?;
        d.sdp().as_text().ok()
    }

    /// Die Antwort des Gastes übernehmen; die Verbindung baut sich dann auf.
    fn accept(&self, answer: &str) -> Result<()> {
        let sdp = gst_sdp::SDPMessage::parse_buffer(answer.as_bytes())?;
        let desc = gst_webrtc::WebRTCSessionDescription::new(gst_webrtc::WebRTCSDPType::Answer, sdp);
        let promise = gst::Promise::new();
        self.webrtc.emit_by_name::<()>("set-remote-description", &[&desc, &promise]);
        promise.wait();
        Ok(())
    }

    fn send_message(&self, msg: serde_json::Value) {
        if let Some(ch) = self.control.lock().as_ref() {
            ch.send_string(Some(&msg.to_string()));
        }
    }

    fn state(&self) -> ConnState {
        *self.state.lock()
    }

    /// Bild und Ton zum Gast senden: das Bild des Rückwegs 30-mal je Sekunde, der Mix ohne
    /// seine Stimme, `latency` hinter Echtzeit gelesen.
    fn start_return(self: &Arc<Self>, gpu: Arc<Gpu>, hubs: VideoHubs, timelines: Timelines, ret: Uuid, latency: Arc<Mutex<f64>>) {
        let me = self.clone();
        let stop = self.stop.clone();
        let video = std::thread::Builder::new()
            .name("guest-video-out".into())
            .spawn(move || {
                let mut last = 0u64;
                while !stop.load(Ordering::SeqCst) {
                    std::thread::sleep(Duration::from_millis(33));
                    if me.state() != ConnState::Connected {
                        continue;
                    }
                    let Some(f) = hubs.latest(ret) else { continue };
                    if f.sequence == last {
                        continue;
                    }
                    last = f.sequence;
                    let (w, h) = f.size();
                    let px = readback(&gpu, &f.texture);
                    let caps = gst::Caps::builder("video/x-raw").field("format", "RGBA").field("width", w as i32).field("height", h as i32).field("framerate", gst::Fraction::new(30, 1)).build();
                    if me.vsrc.caps().as_ref() != Some(&caps) {
                        me.vsrc.set_caps(Some(&caps));
                    }
                    let _ = me.vsrc.push_buffer(gst::Buffer::from_mut_slice(px));
                }
            })
            .unwrap();
        let me = self.clone();
        let stop = self.stop.clone();
        let audio = std::thread::Builder::new()
            .name("guest-audio-out".into())
            .spawn(move || {
                let mut next: Option<i64> = None;
                let mut buf = vec![0f32; 960];
                while !stop.load(Ordering::SeqCst) {
                    std::thread::sleep(Duration::from_millis(5));
                    if me.state() != ConnState::Connected {
                        next = None;
                        continue;
                    }
                    let lat = *latency.lock();
                    let target = clock::sample_index(clock::now() - lat - 0.01);
                    let mut at = next.unwrap_or(target - 480);
                    if (target - at).abs() > 4800 {
                        at = target - 480;
                    }
                    let Some(program) = timelines.0.lock().get(&ret).cloned() else { continue };
                    while at + 480 <= target {
                        program.read(&mut buf, at);
                        let bytes: Vec<u8> = buf.iter().flat_map(|v| v.to_le_bytes()).collect();
                        let _ = me.asrc.push_buffer(gst::Buffer::from_mut_slice(bytes));
                        at += 480;
                    }
                    next = Some(at);
                }
            })
            .unwrap();
        self.threads.lock().extend([video, audio]);
    }
}

/// Ankommendes RTP dekodieren: Bild → Video-Hub (Kamera bzw. Bildschirm), Ton → Zeitleiste.
/// Only what the invitation offers is decoded: VP8 and Opus, by their own decoders, pictures up
/// to 4096 points a side. What kind of data it is says the guest's answer – left to find a decoder
/// by itself (`decodebin`), the pipeline would take whatever an answer names, raw pictures of any
/// size included, and every decoder installed would be within reach of whoever has the link.
fn attach_incoming(pipeline: &gst::Pipeline, pad: &gst::Pad, media: &str, encoding: &str, mline: u32, sinks: &Sinks, retired: &Arc<AtomicBool>) -> Result<()> {
    let tail = match (media, encoding.to_ascii_uppercase().as_str()) {
        ("video", "VP8") => {
            "queue name=in ! rtpvp8depay ! vp8dec ! videoconvert n-threads=2 ! video/x-raw,format=RGBA,width=[1,4096],height=[1,4096] ! appsink name=sink sync=false max-buffers=1 drop=true async=false"
        }
        ("audio", "OPUS") => {
            "queue name=in ! rtpopusdepay ! opusdec ! audioconvert ! audioresample ! audio/x-raw,format=F32LE,rate=48000,channels=2,layout=interleaved ! appsink name=sink sync=false max-buffers=50 async=false"
        }
        // Anything else is taken off the connection and dropped
        _ => {
            eprintln!("Gast: {media} “{encoding}” was not offered and is not decoded");
            "queue name=in ! fakesink name=sink sync=false async=false"
        }
    };
    let bin = gst::parse::bin_from_description(tail, false)?;
    let first = bin.by_name("in").unwrap();
    bin.add_pad(&gst::GhostPad::with_target(&first.static_pad("sink").unwrap())?)?;
    let sink = bin.by_name("sink").unwrap().downcast::<gst_app::AppSink>().ok();
    pipeline.add(&bin)?;
    bin.sync_state_with_parent()?;
    pad.link(&bin.static_pad("sink").unwrap())?;
    let Some(sink) = sink else { return Ok(()) };
    let retired = retired.clone();
    let weak = pipeline.downgrade();
    if media == "video" {
        // m-Zeile 1: Kamera des Gastes; 2: sein geteilter Bildschirm
        let is_screen = mline >= 2;
        let copier = Mutex::new(FrameUploader::default());
        let s = sinks.clone();
        sink.set_callbacks(
            gst_app::AppSinkCallbacks::builder()
                .new_sample(move |a| {
                    let sample = a.pull_sample().map_err(|_| gst::FlowError::Eos)?;
                    if retired.load(Ordering::SeqCst) {
                        return Ok(gst::FlowSuccess::Ok);
                    }
                    let Some(buffer) = sample.buffer() else { return Ok(gst::FlowSuccess::Ok) };
                    let now = clock::now();
                    let time = match (weak.upgrade(), buffer.pts()) {
                        (Some(p), Some(pts)) => clock::buffer_time(&p, pts).unwrap_or(now),
                        _ => now,
                    };
                    let hub = if is_screen { *s.screen.lock() } else { s.guest };
                    if is_screen && !s.sharing.load(Ordering::Relaxed) {
                        return Ok(gst::FlowSuccess::Ok);
                    }
                    if let Ok(texture) = copier.lock().upload(&s.gpu, &sample) {
                        let seq = s.frames.fetch_add(1, Ordering::Relaxed) + 1;
                        s.hubs.publish(hub, Frame { texture, time, mirrored: false, sequence: seq }, now);
                    }
                    Ok(gst::FlowSuccess::Ok)
                })
                .build(),
        );
    } else {
        let timeline = sinks.timeline.clone();
        sink.set_callbacks(
            gst_app::AppSinkCallbacks::builder()
                .new_sample(move |a| {
                    let sample = a.pull_sample().map_err(|_| gst::FlowError::Eos)?;
                    let Some(buffer) = sample.buffer() else { return Ok(gst::FlowSuccess::Ok) };
                    let now = clock::now();
                    let time = match (weak.upgrade(), buffer.pts()) {
                        (Some(p), Some(pts)) => clock::buffer_time(&p, pts).unwrap_or(now),
                        _ => now,
                    };
                    if retired.load(Ordering::SeqCst) {
                        return Ok(gst::FlowSuccess::Ok);
                    }
                    let Ok(map) = buffer.map_readable() else { return Ok(gst::FlowSuccess::Ok) };
                    let data: &[f32] = unsafe { std::slice::from_raw_parts(map.as_ptr() as *const f32, map.len() / 4) };
                    timeline.write(data, clock::sample_index(time));
                    Ok(gst::FlowSuccess::Ok)
                })
                .build(),
        );
    }
    Ok(())
}

// ---------- Gast als Quelle ----------

#[derive(Clone, Debug, PartialEq)]
pub enum GuestPhase {
    /// Noch keine Einladung (oder die letzte ist beendet).
    Idle,
    /// Einladung wird vorbereitet (Kandidaten, Treffpunkt).
    Inviting,
    /// Der Link steht; niemand ist (mehr) verbunden.
    Waiting(String),
    Connecting,
    Connected,
    /// Kurz weg; WebRTC versucht es selbst wieder.
    Interrupted,
    Failed(String),
}

enum Cmd {
    Invite(String),
    HangUp,
}

pub struct GuestRuntime {
    pub phase: Arc<Mutex<GuestPhase>>,
    pub name: Arc<Mutex<String>>,
    pub sharing: Arc<AtomicBool>,
    pub timeline: Arc<AudioTimeline>,
    pub frames: Arc<AtomicU64>,
    /// Rückweg-Latenz (Mischpult des Rückwegs), von der Engine gesetzt
    pub latency: Arc<Mutex<f64>>,
    cmd: Sender<Cmd>,
    stop: Arc<AtomicBool>,
    thread: Option<std::thread::JoinHandle<()>>,
}

impl Drop for GuestRuntime {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::SeqCst);
        if let Some(t) = self.thread.take() {
            let _ = t.join();
        }
    }
}

pub struct GuestContext {
    pub gpu: Arc<Gpu>,
    pub hubs: VideoHubs,
    pub timelines: Timelines,
    /// Hub des Gast-Bildschirm-Nodes, der zu diesem Gast gehört (kann sich ändern)
    pub screen: Arc<Mutex<Uuid>>,
}

impl GuestRuntime {
    pub fn start(id: Uuid, ctx: GuestContext) -> GuestRuntime {
        let phase = Arc::new(Mutex::new(GuestPhase::Idle));
        let name = Arc::new(Mutex::new(String::new()));
        let sharing = Arc::new(AtomicBool::new(false));
        let timeline = Arc::new(AudioTimeline::new(8.0));
        let frames = Arc::new(AtomicU64::new(0));
        let latency = Arc::new(Mutex::new(0.15));
        let stop = Arc::new(AtomicBool::new(false));
        let (tx, rx) = channel();
        let sinks = Sinks { gpu: ctx.gpu.clone(), hubs: ctx.hubs.clone(), guest: id, timeline: timeline.clone(), screen: ctx.screen.clone(), sharing: sharing.clone(), frames: frames.clone() };
        let thread = {
            let (phase, name, stop, latency) = (phase.clone(), name.clone(), stop.clone(), latency.clone());
            std::thread::Builder::new().name("guest".into()).spawn(move || serve(id, ctx, sinks, rx, phase, name, latency, stop)).unwrap()
        };
        GuestRuntime { phase, name, sharing, timeline, frames, latency, cmd: tx, stop, thread: Some(thread) }
    }

    /// Einladung öffnen (oder die offene behalten); der Link erscheint in `phase`.
    pub fn invite(&self, host: &str) {
        let _ = self.cmd.send(Cmd::Invite(host.to_string()));
    }

    /// Gespräch und Einladung beenden: der Link gilt nicht mehr.
    pub fn hang_up(&self) {
        let _ = self.cmd.send(Cmd::HangUp);
    }
}

#[allow(clippy::too_many_arguments)]
fn serve(id: Uuid, ctx: GuestContext, sinks: Sinks, rx: Receiver<Cmd>, phase: Arc<Mutex<GuestPhase>>, name: Arc<Mutex<String>>, latency: Arc<Mutex<f64>>, stop: Arc<AtomicBool>) {
    let mut room: Option<Room> = None;
    let mut standby: Option<Arc<Connection>> = None;
    let mut current: Option<Arc<Connection>> = None;
    let mut last_poll = Instant::now() - Duration::from_secs(10);
    let set = |p: GuestPhase| *phase.lock() = p;
    let retire = |c: Arc<Connection>, msg: Option<serde_json::Value>| {
        // (before the pictures are cleared: a picture still on its way would stay in the hub –
        // the guest's last picture, standing in every output for good)
        c.retired.store(true, Ordering::SeqCst);
        if let Some(m) = msg {
            c.send_message(m);
        }
        // Die Nachricht noch zustellen, dann wirklich beenden
        std::thread::spawn(move || {
            std::thread::sleep(Duration::from_millis(500));
            c.shutdown();
        });
    };
    let end = |room: &mut Option<Room>, standby: &mut Option<Arc<Connection>>, current: &mut Option<Arc<Connection>>| {
        if let Some(r) = room.take() {
            std::thread::spawn(move || close_room(&r));
        }
        *standby = None;
        if let Some(c) = current.take() {
            retire(c, Some(serde_json::json!({ "ended": true })));
        }
        sinks.hubs.clear(id);
        sinks.hubs.clear(*sinks.screen.lock());
        sinks.sharing.store(false, Ordering::Relaxed);
    };
    while !stop.load(Ordering::SeqCst) {
        match rx.recv_timeout(Duration::from_millis(100)) {
            Ok(Cmd::Invite(host)) => {
                if room.is_none() {
                    set(GuestPhase::Inviting);
                    let made = Connection::new(sinks.clone()).and_then(|c| c.make_offer().map(|o| (c, o))).and_then(|(c, offer)| create_room(&offer, &host).map(|r| (c, r)));
                    match made {
                        Ok((c, r)) => {
                            set(GuestPhase::Waiting(r.link.clone()));
                            standby = Some(c);
                            room = Some(r);
                        }
                        Err(e) => set(GuestPhase::Failed(format!("{e:#}"))),
                    }
                }
            }
            Ok(Cmd::HangUp) => {
                end(&mut room, &mut standby, &mut current);
                set(GuestPhase::Idle);
            }
            Err(_) => {}
        }
        // Verbindungszustand des Gastes
        if let Some(state) = current.as_ref().map(|c| c.state()) {
            match state {
                ConnState::Connected => {
                    if *phase.lock() != GuestPhase::Connected {
                        set(GuestPhase::Connected);
                    }
                }
                ConnState::Interrupted => set(GuestPhase::Interrupted),
                ConnState::Failed | ConnState::Closed => {
                    // Die Einladung bleibt offen, damit der Gast wiederkommen kann.
                    if let Some(c) = current.take() {
                        std::thread::spawn(move || c.shutdown());
                    }
                    sinks.hubs.clear(id);
                    sinks.hubs.clear(*sinks.screen.lock());
                    sinks.sharing.store(false, Ordering::Relaxed);
                    if let Some(r) = &room {
                        set(GuestPhase::Waiting(r.link.clone()));
                    }
                }
                _ => {}
            }
        }
        // Treffpunkt: jede Sekunde nach einer Antwort fragen (verbunden: alle 2 s)
        let Some(r) = room.clone() else { continue };
        let every = if current.is_some() { 2 } else { 1 };
        if last_poll.elapsed() < Duration::from_secs(every) {
            continue;
        }
        last_poll = Instant::now();
        if standby.is_none() {
            match Connection::new(sinks.clone()).and_then(|c| c.make_offer().map(|o| (c, o))) {
                Ok((c, offer)) => match renew(&r, &offer) {
                    Ok(true) => standby = Some(c),
                    Ok(false) => {
                        end(&mut room, &mut standby, &mut current);
                        set(GuestPhase::Failed(tr("Die Einladung ist abgelaufen. Erstelle eine neue.", "The invitation has expired. Create a new one.").into()));
                        continue;
                    }
                    Err(_) => continue,
                },
                Err(e) => {
                    eprintln!("Gast: neues Angebot: {e:#}");
                    continue;
                }
            }
        }
        match poll_answer(&r) {
            Ok(Polled::Answer { sdp, name: n }) => {
                debug(&format!("Antwort von „{n}“ ({} Zeichen)", sdp.len()));
                let Some(next) = standby.take() else { continue };
                // Der Gast ist wieder da (neu geladen, Gerät gewechselt) – oder jemand anders.
                if let Some(prev) = current.take() {
                    retire(prev, Some(serde_json::json!({ "replaced": true })));
                }
                *name.lock() = n;
                set(GuestPhase::Connecting);
                if next.accept(&sdp).is_ok() {
                    next.start_return(ctx.gpu.clone(), ctx.hubs.clone(), ctx.timelines.clone(), return_id(id), latency.clone());
                    current = Some(next);
                } else if let Some(r) = &room {
                    set(GuestPhase::Waiting(r.link.clone()));
                }
            }
            Ok(Polled::Expired) => {
                end(&mut room, &mut standby, &mut current);
                set(GuestPhase::Failed(tr("Die Einladung ist abgelaufen. Erstelle eine neue.", "The invitation has expired. Create a new one.").into()));
            }
            Ok(Polled::Nothing) | Err(_) => {}
        }
    }
    end(&mut room, &mut standby, &mut current);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn opus_goes_stereo_and_orientation_goes() {
        let sdp = "v=0\r\nm=audio 9 UDP/TLS/RTP/SAVPF 111\r\na=rtpmap:111 OPUS/48000/2\r\na=fmtp:111 minptime=10;stereo=0\r\na=extmap:3 urn:3gpp:video-orientation\r\n";
        let out = prepared_sdp(sdp);
        assert!(out.contains("a=fmtp:111 minptime=10;stereo=1;sprop-stereo=1;maxaveragebitrate=128000"), "{out}");
        assert!(!out.contains("video-orientation"));
        let without = prepared_sdp("v=0\r\na=rtpmap:111 OPUS/48000/2\r\n");
        assert!(without.contains("a=fmtp:111 stereo=1;sprop-stereo=1;maxaveragebitrate=128000"), "{without}");
    }

    #[test]
    fn an_offer_names_its_streams() {
        let (audio, video) = stream_ids();
        assert!(audio != 0 && video != 0 && audio != video);
        let sdp = "v=0\r\nm=audio 9 UDP/TLS/RTP/SAVPF 111\r\na=rtpmap:111 OPUS/48000/2\r\na=ssrc:1213363196 msid:user@host webrtctransceiver0\r\na=ssrc:1213363196 cname:user@host\r\n\
                   m=video 0 UDP/TLS/RTP/SAVPF 96\r\na=ssrc:601927738 cname:user@host\r\nm=video 0 UDP/TLS/RTP/SAVPF 97\r\na=recvonly\r\nm=application 0 UDP/DTLS/SCTP webrtc-datachannel\r\n";
        assert_eq!(announced_streams(sdp, "audio"), vec![1213363196]);
        assert_eq!(announced_streams(sdp, "video"), vec![601927738]);
        assert_eq!(announced_streams(sdp, "application"), Vec::<u32>::new());
        // the offer as it used to be: nothing said about the sound
        let old = "v=0\r\nm=audio 9 UDP/TLS/RTP/SAVPF 111\r\na=mid:audio0\r\nm=video 0 UDP/TLS/RTP/SAVPF 96\r\na=ssrc:5 cname:x\r\nm=video 0 UDP/TLS/RTP/SAVPF 97\r\na=recvonly\r\n";
        assert!(announced_streams(old, "audio").is_empty());
        // named where it was missing, left alone where it was there; the section that only
        // receives gets nothing
        let named = with_streams(old, 7, 8);
        assert_eq!(announced_streams(&named, "audio"), vec![7]);
        assert_eq!(announced_streams(&named, "video"), vec![5]);
        assert_eq!(named, "v=0\r\nm=audio 9 UDP/TLS/RTP/SAVPF 111\r\na=mid:audio0\r\na=ssrc:7 cname:multicorder\r\na=ssrc:7 msid:multicorder audio\r\nm=video 0 UDP/TLS/RTP/SAVPF 96\r\na=ssrc:5 cname:x\r\nm=video 0 UDP/TLS/RTP/SAVPF 97\r\na=recvonly\r\n");
        assert_eq!(with_streams(&named, 1, 2), named);
        // a last section without a line break behind it
        assert!(with_streams("m=audio 9 X 111", 3, 4).ends_with("a=ssrc:3 msid:multicorder audio"));
    }

    #[test]
    fn return_ids_differ_and_round_trip() {
        let g = Uuid::new_v4();
        assert_ne!(return_id(g), g);
        assert_eq!(return_id(return_id(g)), g);
    }
}
