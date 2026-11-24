//! Which encoders to use on this machine (Mac: VideoToolbox picks by itself).
//!
//! Video: the graphics card's encoder if it has one and it really opens – VA-API (Intel, AMD),
//! NVENC, Quick Sync – otherwise x264/x265 or OpenH264 on the CPU. Every encoder spells its
//! settings differently (bitrate in bit/s or kbit/s, how keyframes and rate control are named);
//! `configure_video` hides that.

use gstreamer as gst;
use gstreamer::prelude::*;
use mc_model::settings::VideoCodec;
use std::sync::OnceLock;

const H264: &[&str] = &["vah264enc", "vah264lpenc", "nvh264enc", "qsvh264enc", "x264enc", "openh264enc"];
const HEVC: &[&str] = &["vah265enc", "vah265lpenc", "nvh265enc", "qsvh265enc", "x265enc"];
/// Best first: fdk-aac sounds best, the others are there on any system with FFmpeg.
const AAC: &[&str] = &["fdkaacenc", "avenc_aac", "voaacenc", "faac"];

pub fn exists(name: &str) -> bool {
    gst::ElementFactory::find(name).is_some()
}

/// What an encoder is fed: these take the picture as two planes, the software ones as three.
fn wants_nv12(name: &str) -> bool {
    name.starts_with("va") || name.starts_with("nv") || name.starts_with("qsv")
}

/// Conversion from the engine's RGBA pictures in front of a video encoder.
pub fn to_encoder(name: &str) -> &'static str {
    if wants_nv12(name) {
        "videoconvert n-threads=4 ! video/x-raw,format=NV12"
    } else {
        "videoconvert n-threads=4 ! video/x-raw,format=I420"
    }
}

/// A short trial encode: does the encoder really open (driver and card present)?
fn opens(name: &str) -> bool {
    let description = format!("videotestsrc num-buffers=3 ! video/x-raw,width=320,height=240,framerate=30/1 ! {} ! {name} ! fakesink", to_encoder(name));
    let Ok(pipeline) = gst::parse::launch(&description) else { return false };
    let ok = pipeline.set_state(gst::State::Playing).is_ok()
        && matches!(
            pipeline
                .bus()
                .unwrap()
                .timed_pop_filtered(gst::ClockTime::from_seconds(5), &[gst::MessageType::Eos, gst::MessageType::Error])
                .map(|m| m.type_()),
            Some(gst::MessageType::Eos)
        );
    let _ = pipeline.set_state(gst::State::Null);
    ok
}

/// The best encoder for a codec, found once. `MULTICORDER_H264_ENCODER` / `MULTICORDER_HEVC_ENCODER`
/// name one to use instead (for example `x264enc` to compare with the graphics card).
pub fn video_encoder(codec: VideoCodec) -> Option<&'static str> {
    static H: OnceLock<Option<&'static str>> = OnceLock::new();
    static E: OnceLock<Option<&'static str>> = OnceLock::new();
    let (cell, list, var) = match codec {
        VideoCodec::H264 => (&H, H264, "MULTICORDER_H264_ENCODER"),
        VideoCodec::Hevc => (&E, HEVC, "MULTICORDER_HEVC_ENCODER"),
    };
    *cell.get_or_init(|| {
        if let Ok(forced) = std::env::var(var) {
            if let Some(name) = list.iter().copied().find(|n| *n == forced) {
                if exists(name) && opens(name) {
                    return Some(name);
                }
            }
        }
        list.iter().copied().find(|n| exists(n) && opens(n))
    })
}

pub fn is_hardware(name: &str) -> bool {
    gst::ElementFactory::find(name).is_some_and(|f| f.klass().contains("Hardware"))
}

pub fn parser(codec: VideoCodec) -> &'static str {
    match codec {
        VideoCodec::H264 => "h264parse",
        VideoCodec::Hevc => "h265parse",
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RateControl {
    /// Files: the bitrate is an average, quality may borrow from quiet passages
    Variable,
    /// Streams: ingest servers expect a steady rate
    Constant,
}

/// Set a numeric property whatever its integer type.
pub fn set_num(el: &gst::Element, name: &str, v: u64) {
    let Some(p) = el.find_property(name) else { return };
    let t = p.value_type();
    if t == u32::static_type() {
        el.set_property(name, v.min(u32::MAX as u64) as u32);
    } else if t == i32::static_type() {
        el.set_property(name, v.min(i32::MAX as u64) as i32);
    } else if t == u64::static_type() {
        el.set_property(name, v);
    } else if t == i64::static_type() {
        el.set_property(name, v.min(i64::MAX as u64) as i64);
    }
}

/// Set an enum property by nick, if the element has it and knows the value.
fn set_enum(el: &gst::Element, name: &str, value: &str) -> bool {
    let Some(p) = el.find_property(name) else { return false };
    let Some(class) = gst::glib::EnumClass::with_type(p.value_type()) else { return false };
    if class.value_by_nick(value).is_none() {
        return false;
    }
    el.set_property_from_str(name, value);
    true
}

/// Bitrate (bit/s), keyframe distance (pictures) and rate control of a video encoder.
pub fn configure_video(el: &gst::Element, bitrate: u64, keyframe_distance: u64, rate: RateControl) {
    let factory = el.factory().map(|f| f.name().to_string()).unwrap_or_default();
    // OpenH264 counts in bit/s, everybody else in kbit/s.
    let unit = if factory == "openh264enc" { 1 } else { 1000 };
    set_num(el, "bitrate", (bitrate / unit).max(1));
    for name in ["key-int-max", "gop-size"] {
        if el.find_property(name).is_some() {
            set_num(el, name, keyframe_distance.max(1));
            break;
        }
    }
    // No B-frames. They make decoding order differ from display order; the muxer then has to
    // start the whole picture track later to keep decode times from going negative, and a
    // fragmented file cannot say so – the picture ended up three frames behind the sound (x264).
    for name in ["b-frames", "bframes"] {
        if el.find_property(name).is_some() {
            set_num(el, name, 0);
        }
    }
    let mode = match rate {
        RateControl::Variable => "vbr",
        RateControl::Constant => "cbr",
    };
    match factory.as_str() {
        "x264enc" | "x265enc" => {
            // The default preset is far too slow to keep up live on four cores.
            set_enum(el, "speed-preset", "veryfast");
            if rate == RateControl::Constant {
                set_enum(el, "tune", "zerolatency");
            }
            // x265 takes its B-frame count only through its option string
            if factory == "x265enc" && el.find_property("option-string").is_some() {
                el.set_property("option-string", "bframes=0");
            }
        }
        "openh264enc" => {
            set_enum(el, "rate-control", "bitrate");
            set_num(el, "multi-thread", 4);
        }
        f if f.starts_with("nv") => {
            set_enum(el, "rc-mode", mode);
        }
        _ => {
            // VA-API, Quick Sync: without this they encode at constant quality and ignore the bitrate
            set_enum(el, "rate-control", mode);
        }
    }
}

/// The AAC encoder to use, if any is installed.
pub fn aac_encoder() -> Option<&'static str> {
    static A: OnceLock<Option<&'static str>> = OnceLock::new();
    *A.get_or_init(|| AAC.iter().copied().find(|n| exists(n)))
}

/// Samples in one AAC packet.
const AAC_FRAME: u64 = 1024;

/// Packets of lead-in ("priming") an AAC encoder puts before the sound – measured with a burst
/// at a known sample: fdk-aac 2048 samples, the others 1024.
pub fn aac_priming_packets(factory: &str) -> u64 {
    match factory {
        "fdkaacenc" => 2,
        _ => 1,
    }
}

/// Bitrate in bit/s (all AAC encoders count alike), and the lead-in taken off.
///
/// Every AAC encoder delays the sound by its lead-in, and neither the encoders nor the muxers of
/// GStreamer mark it in the file – players would run the sound that much behind the picture
/// (43 ms with fdk-aac). The lead-in is a whole number of packets, so those packets are dropped
/// right behind the encoder and the following ones moved up to take their place.
pub fn configure_aac(el: &gst::Element, bitrate: u64) {
    set_num(el, "bitrate", bitrate);
    let factory = el.factory().map(|f| f.name().to_string()).unwrap_or_default();
    let skip = aac_priming_packets(&factory);
    let Some(pad) = el.static_pad("src") else { return };
    let seen = std::sync::atomic::AtomicU64::new(0);
    // Timestamp of the first packet: where the first one kept has to go
    let first = parking_lot::Mutex::new(None::<gst::ClockTime>);
    let shift = parking_lot::Mutex::new(gst::ClockTime::ZERO);
    pad.add_probe(gst::PadProbeType::BUFFER, move |_, info| {
        let Some(gst::PadProbeData::Buffer(buffer)) = &mut info.data else { return gst::PadProbeReturn::Ok };
        let n = seen.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        if n == 0 {
            *first.lock() = buffer.pts();
        }
        if n < skip {
            return gst::PadProbeReturn::Drop;
        }
        if n == skip {
            let lead = match (*first.lock(), buffer.pts()) {
                (Some(first), Some(now)) if now >= first => now - first,
                _ => gst::ClockTime::from_nseconds(skip * AAC_FRAME * 1_000_000_000 / 48_000),
            };
            *shift.lock() = lead;
        }
        let lead = *shift.lock();
        let b = buffer.make_mut();
        if let Some(t) = b.pts() {
            b.set_pts(t.saturating_sub(lead));
        }
        if let Some(t) = b.dts() {
            b.set_dts(t.saturating_sub(lead));
        }
        if n == skip {
            b.set_flags(gst::BufferFlags::DISCONT);
        }
        gst::PadProbeReturn::Ok
    });
}

/// Muxer writing a recording that survives a crash: fragmented MP4/MOV, a fragment every five
/// seconds, so at most the last seconds are lost and what is on disk stays readable by any player.
///
/// GStreamer could also turn the file into an ordinary, unfragmented one when it is closed
/// (`fragment-mode=first-moov-then-finalise`), but what that mode leaves behind after a crash is
/// read by nothing but GStreamer, and not dependably even there – so fragments it is. The editor's
/// exports are ordinary files. `quicktime`: MOV instead of MP4/M4A.
pub fn recording_muxer(quicktime: bool) -> Option<String> {
    let classic = if quicktime { "qtmux" } else { "mp4mux" };
    if exists(classic) {
        return Some(format!("{classic} name=mux fragment-duration=5000"));
    }
    // Only the Rust muxer is there (MP4 only)
    (!quicktime && exists("isofmp4mux")).then(|| "isofmp4mux name=mux fragment-duration=5000000000".to_string())
}

/// What a feature needs from GStreamer.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Needs {
    /// Recording into files
    Recording,
    /// Capturing cameras, screens and sound
    Capture,
    Streaming,
    Guests,
}

/// The plugin sets missing on this system for a feature, by the names distributions package
/// them under (Arch names; elsewhere they carry a `gstreamer1.0-` or `gstreamer1-` prefix).
pub fn missing(needs: Needs) -> Vec<&'static str> {
    let mut missing = Vec::new();
    let mut need = |present: bool, package: &'static str| {
        if !present && !missing.contains(&package) {
            missing.push(package);
        }
    };
    match needs {
        Needs::Recording => {
            need(exists("mp4mux") || exists("isofmp4mux"), "gst-plugins-good");
            need(exists("wavenc"), "gst-plugins-good");
            need(AAC.iter().any(|n| exists(n)), "gst-plugins-bad or gst-libav (AAC)");
            need(H264.iter().any(|n| exists(n)), "gst-plugin-va, gst-plugins-bad or gst-plugins-ugly (H.264)");
            need(exists("h264parse") && exists("aacparse"), "gst-plugins-bad and gst-plugins-good (parsers)");
        }
        Needs::Capture => {
            need(exists("pipewiresrc"), "gst-plugin-pipewire");
            need(exists("pulsesrc") || exists("pipewiresrc"), "gst-plugins-good (PulseAudio)");
            need(exists("jpegdec"), "gst-plugins-good (JPEG, for webcams)");
        }
        Needs::Streaming => {
            need(exists("flvmux"), "gst-plugins-good");
            need(exists("rtmp2sink"), "gst-plugins-bad");
            need(AAC.iter().any(|n| exists(n)), "gst-plugins-bad or gst-libav (AAC)");
            need(H264.iter().any(|n| exists(n)), "gst-plugin-va, gst-plugins-bad or gst-plugins-ugly (H.264)");
        }
        Needs::Guests => {
            need(exists("webrtcbin") && exists("dtlsdec") && exists("srtpdec"), "gst-plugins-bad (WebRTC)");
            need(exists("nicesrc"), "libnice");
            need(exists("opusenc"), "gst-plugins-base (Opus)");
            need(exists("vp8enc") && exists("rtpvp8pay") && exists("rtpopuspay"), "gst-plugins-good (VP8, RTP)");
        }
    }
    missing
}

/// An error naming what has to be installed for a feature, or `Ok` if all is there.
pub fn check(needs: Needs) -> anyhow::Result<()> {
    let missing = missing(needs);
    if missing.is_empty() {
        return Ok(());
    }
    anyhow::bail!("{}: {}", mc_model::i18n::tr("GStreamer-Plugins fehlen", "GStreamer plugins are missing"), missing.join(", "))
}

/// Makes sure that what leaves a video encoder carries the timestamps of what went in.
///
/// Encoders are expected to pass timestamps through, and current ones do. GStreamer's VA-API
/// encoders before 1.24 number their output themselves instead, evenly at the frame rate: a
/// picture that is missing – and pictures do go missing, a compositor skips one under load –
/// then pulls everything after it forward, and the picture runs ahead of the sound for the rest
/// of the recording. (Seen on Debian 12: flashes every 0.83 s instead of every second.)
///
/// So the times of the pictures going in are noted, and each picture coming out is compared: one
/// that still has its time is left alone, one whose time is none of those that went in gets the
/// time of the picture it must be – the oldest not yet seen coming out, as encoders here are run
/// without reordering.
pub fn keep_timestamps(encoder: &gst::Element) {
    use parking_lot::Mutex;
    use std::collections::VecDeque;
    use std::sync::Arc;
    let (Some(sink), Some(src)) = (encoder.static_pad("sink"), encoder.static_pad("src")) else { return };
    // Times are compared as running times: an encoder may move its timestamps as a whole (many
    // put a thousand hours on them to keep decoding times positive) and says so in its segment.
    fn segment(pad: &gst::Pad) -> Option<gst::FormattedSegment<gst::ClockTime>> {
        let event = pad.sticky_event::<gst::event::Segment>(0)?;
        event.segment().downcast_ref::<gst::ClockTime>().cloned()
    }
    // Running times that went in and have not come out yet; and what the last one coming out was
    // (as it came, as it left)
    let waiting: Arc<Mutex<VecDeque<gst::ClockTime>>> = Arc::new(Mutex::new(VecDeque::new()));
    let last: Arc<Mutex<Option<(gst::ClockTime, gst::ClockTime)>>> = Arc::new(Mutex::new(None));
    {
        let waiting = waiting.clone();
        sink.add_probe(gst::PadProbeType::BUFFER, move |pad, info| {
            let time = info.buffer().and_then(|b| b.pts()).and_then(|pts| segment(pad)?.to_running_time(pts));
            if let Some(time) = time {
                let mut w = waiting.lock();
                w.push_back(time);
                // an encoder that swallows pictures for good must not make this grow for ever
                while w.len() > 900 {
                    w.pop_front();
                }
            }
            gst::PadProbeReturn::Ok
        });
    }
    src.add_probe(gst::PadProbeType::BUFFER, move |pad, info| {
        let Some(gst::PadProbeData::Buffer(buffer)) = &mut info.data else { return gst::PadProbeReturn::Ok };
        let Some(segment) = segment(pad) else { return gst::PadProbeReturn::Ok };
        let Some(came) = buffer.pts().and_then(|pts| segment.to_running_time(pts)) else { return gst::PadProbeReturn::Ok };
        let mut last = last.lock();
        let restored = match *last {
            // a second buffer for the same picture (headers sent ahead of it)
            Some((as_it_came, as_it_left)) if as_it_came == came => as_it_left,
            _ => restore(&mut waiting.lock(), came),
        };
        *last = Some((came, restored));
        if restored != came {
            if let Some(pts) = segment.position_from_running_time(restored) {
                let buffer = buffer.make_mut();
                if buffer.dts().is_some() {
                    buffer.set_dts(pts);
                }
                buffer.set_pts(pts);
            }
        }
        gst::PadProbeReturn::Ok
    });
}

/// The time a picture coming out of an encoder stands for, given the times still waiting to come
/// out (oldest first) and the time the encoder put on it.
fn restore(waiting: &mut std::collections::VecDeque<gst::ClockTime>, pts: gst::ClockTime) -> gst::ClockTime {
    match waiting.iter().position(|t| *t == pts) {
        // It kept its time. Anything older never came out: the encoder dropped it.
        Some(index) => {
            waiting.drain(..=index);
            pts
        }
        // A time of the encoder's own making: this is the oldest picture still waiting
        None => waiting.pop_front().unwrap_or(pts),
    }
}

#[cfg(test)]
mod timestamp_tests {
    use super::restore;
    use gstreamer as gst;
    use std::collections::VecDeque;

    fn ms(n: u64) -> gst::ClockTime {
        gst::ClockTime::from_mseconds(n)
    }

    #[test]
    fn times_that_were_kept_stay() {
        let mut waiting: VecDeque<_> = [ms(0), ms(33), ms(100)].into();
        assert_eq!(restore(&mut waiting, ms(0)), ms(0));
        assert_eq!(restore(&mut waiting, ms(33)), ms(33));
        assert_eq!(restore(&mut waiting, ms(100)), ms(100));
        assert!(waiting.is_empty());
    }

    #[test]
    fn evenly_renumbered_times_get_back_the_gaps() {
        // one picture in six missing going in; the encoder numbers what it gets 0, 33, 67, 100 …
        let went_in = [0, 33, 67, 133, 167, 200];
        let mut waiting: VecDeque<_> = went_in.iter().map(|t| ms(*t)).collect();
        let came_out = [0, 33, 67, 100, 133, 166];
        let restored: Vec<_> = came_out.iter().map(|t| restore(&mut waiting, ms(*t))).collect();
        assert_eq!(restored, went_in.map(ms));
        assert!(waiting.is_empty());
    }

    #[test]
    fn a_picture_the_encoder_dropped_is_passed_over() {
        let mut waiting: VecDeque<_> = [ms(0), ms(33), ms(67)].into();
        assert_eq!(restore(&mut waiting, ms(0)), ms(0));
        assert_eq!(restore(&mut waiting, ms(67)), ms(67));
        assert!(waiting.is_empty());
    }
}
