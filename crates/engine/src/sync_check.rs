//! Sync-Messung einer Aufnahme (aus dem Prototyp `prototypes/win-capture`, `--sync`).
//!
//! Bild: mittlere Helligkeit der linken Hälfte (Bildschirm) und der rechten Hälfte
//! (Kamera) pro Bild, Blitz = Anstieg über die Mitte zwischen dunkel und hell.
//! Ton: 1-kHz-Pegel (Goertzel, 4-ms-Fenster, alle 1 ms) pro Spur, Piep = Anstieg über
//! 30 % des Maximums, höchstens einer pro 0,5 s. Spuren: 1. Ton = Mikrofon, 2. = Systemton.
//! Ausgegeben wird der Versatz je Paar (positiv = erstes kommt später in der Datei).

use mc_model::i18n::tr;
use anyhow::{bail, Result};
use gstreamer as gst;
use gstreamer::prelude::*;
use gstreamer_app as gst_app;
use std::collections::BTreeMap;
use std::path::Path;
use std::sync::{Arc, Mutex};

const W: usize = 64;
const H: usize = 36;

#[derive(Default)]
struct Data {
    /// (Zeit s, Helligkeit links, Helligkeit rechts)
    video: Vec<(f64, f64, f64)>,
    /// Spurname → (Zeit des ersten Samples in s, Mono-Samples 48 kHz)
    audio: BTreeMap<String, (f64, Vec<f32>)>,
}

/// Pegel des 1-kHz-Anteils (Goertzel) in 4-ms-Fenstern, alle 1 ms.
/// Robust gegen Raumgeräusche – reagiert nur auf den Piepton.
fn tone_envelope(start: f64, x: &[f32]) -> Vec<(f64, f64)> {
    const N: usize = 192; // 4 ms
    const HOP: usize = 48; // 1 ms
    let k = 2.0 * (2.0 * std::f64::consts::PI * 1000.0 / 48_000.0).cos();
    let mut out = Vec::with_capacity(x.len() / HOP);
    let mut i = 0;
    while i + N <= x.len() {
        let (mut s1, mut s2) = (0.0f64, 0.0f64);
        for &v in &x[i..i + N] {
            let s0 = v as f64 + k * s1 - s2;
            s2 = s1;
            s1 = s0;
        }
        let power = s1 * s1 + s2 * s2 - k * s1 * s2;
        let amp = 2.0 * power.max(0.0).sqrt() / N as f64;
        // Zeitpunkt = Ende des Fensters (erstes Fenster, das den Piep voll enthält,
        // liegt sonst bis zu 4 ms zu früh); Mitte ist der beste Kompromiss.
        out.push((start + (i + N / 2) as f64 / 48_000.0, amp));
        i += HOP;
    }
    out
}

pub fn tracks_file(media: &Path) -> std::path::PathBuf {
    let mut s = media.as_os_str().to_owned();
    s.push(".tracks");
    s.into()
}

/// One pair of the comparison: where `a`'s flashes or beeps lie against `b`'s, in milliseconds.
/// `a` and `b` are `"Bildschirm"` (the picture's left half, or all of it), `"Kamera"` (its right
/// half), `"Mikrofon"` and `"Systemton"` (the sound tracks) – whatever the report's language.
#[derive(Clone, Debug)]
pub struct Offset {
    pub a: &'static str,
    pub b: &'static str,
    pub median: f64,
    pub min: f64,
    pub max: f64,
    pub events: usize,
}

/// The name of a series in the report's language.
fn shown(name: &str) -> &str {
    match name {
        "Bildschirm" => tr("Bildschirm", "Screen"),
        "Kamera" => tr("Kamera", "Camera"),
        "Mikrofon" => tr("Mikrofon", "Microphone"),
        "Systemton" => tr("Systemton", "System audio"),
        "Ton" => tr("Ton", "Sound"),
        other => other,
    }
}

/// The report as text.
pub fn run(file: &Path) -> Result<String> {
    measure(file).map(|(text, _)| text)
}

/// The report as text, and its comparisons as numbers.
pub fn measure(file: &Path) -> Result<(String, Vec<Offset>)> {
    analyse(file).map(|(text, offsets, _)| (text, offsets))
}

/// When each flash and each beep comes in the file, in seconds: one list per series, named as in
/// `Offset` (`"Bildschirm"` and `"Kamera"` for the picture's halves, `"Mikrofon"` and
/// `"Systemton"` for the sound tracks). To compare files that ran on one clock.
pub fn events(file: &Path) -> Result<Vec<(String, Vec<f64>)>> {
    analyse(file).map(|(_, _, series)| series)
}

#[allow(clippy::type_complexity)]
fn analyse(file: &Path) -> Result<(String, Vec<Offset>, Vec<(String, Vec<f64>)>)> {
    use std::fmt::Write as _;
    let mut out = String::new();
    let mut offsets = Vec::new();
    if !file.exists() {
        bail!("{} {}", file.display(), tr("gibt es nicht", "does not exist"));
    }
    // Spurbelegung vom Recorder; ohne Datei: Kamera rechts, Mikrofon, Systemton.
    let layout = std::fs::read_to_string(tracks_file(file)).unwrap_or_default();
    let camera = !layout.contains("camera=0");
    let names: Vec<&str> = layout
        .lines()
        .find_map(|l| l.strip_prefix("audio="))
        .map(|a| a.split(',').filter(|s| !s.is_empty()).map(|s| if s == "mic" { "Mikrofon" } else { "Systemton" }).collect())
        .unwrap_or_else(|| vec!["Mikrofon", "Systemton"]);

    let data = decode(file)?;
    let _ = writeln!(out, "{}", file.display());
    // Zum Nachsehen: Helligkeit je Bild als CSV
    if let Ok(csv) = std::env::var("WC_SYNC_CSV") {
        let rows: Vec<String> = data.video.iter().map(|v| format!("{:.3};{:.1};{:.1}", v.0, v.1, v.2)).collect();
        std::fs::write(csv, format!("t;links;rechts\n{}\n", rows.join("\n")))?;
    }

    let mut series: Vec<(String, Vec<f64>)> = Vec::new();
    if !data.video.is_empty() && !camera {
        // Bildschirm füllt das ganze Bild: beide Hälften zusammen auswerten
        let all = rise(&data.video.iter().map(|v| (v.0, (v.1 + v.2) / 2.0)).collect::<Vec<_>>());
        series.push(("Bildschirm".into(), onsets(&all, mid_threshold(&all, 4.0))));
    } else if !data.video.is_empty() {
        let left = rise(&data.video.iter().map(|v| (v.0, v.1)).collect::<Vec<_>>());
        let right = rise(&data.video.iter().map(|v| (v.0, v.2)).collect::<Vec<_>>());
        // Bild: halber typischer Anstieg, mindestens 4 Helligkeitsstufen
        series.push(("Bildschirm".into(), onsets(&left, mid_threshold(&left, 4.0))));
        series.push(("Kamera".into(), onsets(&right, mid_threshold(&right, 4.0))));
    }
    for (i, (_, (start, samples))) in data.audio.iter().enumerate() {
        let name = names.get(i).copied().unwrap_or("Ton").to_string();
        let s = tone_envelope(*start, samples);
        if let Ok(csv) = std::env::var("WC_SYNC_TONE_CSV") {
            let rows: Vec<String> = s.iter().map(|e| format!("{:.3};{:.1}", e.0, 20.0 * e.1.max(1e-9).log10())).collect();
            std::fs::write(format!("{csv}.{name}.csv"), format!("t;dbfs\n{}\n", rows.join("\n")))?;
        }
        let mut sorted: Vec<f64> = s.iter().map(|e| e.1).collect();
        sorted.sort_by(|a, b| a.partial_cmp(b).unwrap());
        let floor = sorted.get(sorted.len() / 2).copied().unwrap_or(0.0);
        // Piep-Pegel = Median der Maxima je Sekunde: einzelne laute Geräusche zählen nicht.
        let mut per_sec: Vec<f64> = s.chunks(1000).map(|c| c.iter().map(|e| e.1).fold(0.0, f64::max)).collect();
        per_sec.sort_by(|a, b| a.partial_cmp(b).unwrap());
        let max = per_sec.get(per_sec.len() / 2).copied().unwrap_or(0.0);
        // Schwelle: 30 % davon; der Piep muss deutlich (5× = 14 dB) über dem typischen
        // 1-kHz-Pegel liegen und über −100 dBFS (leise USB-Mikros wie das NT1 liefern
        // einen Piep vom Lautsprecher bei −80 dBFS), sonst gilt die Spur als stumm.
        let thr = (max > 1e-5 && max > floor * 5.0).then_some((max * 0.3).max(floor * 2.5));
        let _ = writeln!(
            out,
            "  {:11} {} {:.1} dBFS, {} {:.1} dBFS",
            shown(&name),
            tr("1-kHz-Pegel: Piep", "1 kHz level: beep"),
            20.0 * max.max(1e-9).log10(),
            tr("Grund", "floor"),
            20.0 * floor.max(1e-9).log10()
        );
        series.push((name, onsets(&s, thr)));
    }

    for (name, o) in &series {
        let preview: Vec<String> = o.iter().take(6).map(|t| format!("{t:.3}")).collect();
        let _ = writeln!(out, "  {:11} {:3} {}  {}{}", shown(name), o.len(), tr("Ereignisse", "events"), preview.join(" "), if o.len() > 6 { " …" } else { "" });
    }
    let _ = writeln!(out);

    let get = |n: &str| series.iter().find(|s| s.0 == n).map(|s| s.1.clone()).unwrap_or_default();
    let pairs = [
        ("Kamera", "Bildschirm", tr("Kamera-Weg gegenüber Bildschirmaufnahme", "the camera's path against screen capture")),
        ("Mikrofon", "Systemton", tr("Mikrofon-Weg gegenüber Systemton (inkl. Lautsprecher + Luft)", "the microphone's path against system audio (speaker and air included)")),
        ("Bildschirm", "Systemton", tr("Stimulus selbst: Bildschirmaufnahme vs. Systemton", "the stimulus itself: screen capture against system audio")),
        ("Bildschirm", "Mikrofon", tr("Bildschirm + Sprecher am Mikrofon (Tutorial-Fall)", "screen and a speaker at the microphone (a tutorial)")),
        ("Kamera", "Mikrofon", tr("Kamera + Mikrofon (Lippensync einer Person, mit Stimulus-Versatz)", "camera and microphone (a person's lip sync, with the stimulus' own offset)")),
    ];
    for (a, b, what) in pairs {
        let (sa, sb) = (get(a), get(b));
        if sa.is_empty() || sb.is_empty() {
            continue;
        }
        let mut d: Vec<f64> = sa
            .iter()
            .filter_map(|t| {
                sb.iter()
                    .map(|u| t - u)
                    .filter(|x| x.abs() < 0.4)
                    .min_by(|x, y| x.abs().partial_cmp(&y.abs()).unwrap())
            })
            .map(|x| x * 1000.0)
            .collect();
        if d.is_empty() {
            let _ = writeln!(out, "  {} − {}: {}", shown(a), shown(b), tr("keine Paare innerhalb ±400 ms", "no pairs within ±400 ms"));
            continue;
        }
        d.sort_by(|x, y| x.partial_cmp(y).unwrap());
        let med = d[d.len() / 2];
        let _ = writeln!(
            out,
            "  {:10} − {:10} Median {med:+5.0} ms  (min {:+.0}, max {:+.0}, n={})   {what}",
            shown(a),
            shown(b),
            d[0],
            d[d.len() - 1],
            d.len()
        );
        offsets.push(Offset { a, b, median: med, min: d[0], max: d[d.len() - 1], events: d.len() });
    }
    Ok((out, offsets, series))
}

/// Helligkeit → Anstieg gegenüber dem Minimum der letzten 400 ms. Macht die Erkennung
/// unabhängig von der Belichtungsautomatik der Kamera, die zwischen den Blitzen nachregelt.
fn rise(s: &[(f64, f64)]) -> Vec<(f64, f64)> {
    let mut out = Vec::with_capacity(s.len());
    let mut start = 0;
    for i in 0..s.len() {
        while s[i].0 - s[start].0 > 0.4 {
            start += 1;
        }
        let base = s[start..=i].iter().map(|x| x.1).fold(f64::MAX, f64::min);
        out.push((s[i].0, s[i].1 - base));
    }
    out
}

/// Schwelle für Blitze: halber typischer Anstieg (Median der Maxima je Sekunde), sofern
/// der Anstieg mindestens `min_swing` Helligkeitsstufen beträgt.
fn mid_threshold(s: &[(f64, f64)], min_swing: f64) -> Option<f64> {
    let mut per_sec: Vec<f64> = Vec::new();
    let mut i = 0;
    while i < s.len() {
        let t0 = s[i].0;
        let mut m = f64::MIN;
        while i < s.len() && s[i].0 - t0 < 1.0 {
            m = m.max(s[i].1);
            i += 1;
        }
        per_sec.push(m);
    }
    per_sec.sort_by(|a, b| a.partial_cmp(b).unwrap());
    let typical = per_sec.get(per_sec.len() / 2).copied().unwrap_or(0.0);
    (typical >= min_swing).then_some(typical * 0.5)
}

/// Zeitpunkte, an denen das Signal über die Schwelle steigt (höchstens einer pro 0,5 s).
fn onsets(s: &[(f64, f64)], thr: Option<f64>) -> Vec<f64> {
    let Some(thr) = thr else { return vec![] };
    if s.len() < 2 {
        return vec![];
    }
    let mut out = Vec::new();
    let mut above = s[0].1 >= thr;
    for w in s.windows(2) {
        let (t0, v0) = w[0];
        let (t1, v1) = w[1];
        if !above && v1 >= thr {
            if out.last().is_none_or(|&l: &f64| t1 - l > 0.5) {
                // Video: Bild t1 ist das erste helle Bild → dessen Zeit nehmen.
                // Ton (1-ms-Raster): interpolieren.
                let t = if t1 - t0 > 0.005 { t1 } else { t0 + (thr - v0) / (v1 - v0) * (t1 - t0) };
                out.push(t);
            }
            above = true;
        } else if above && v1 < thr {
            above = false;
        }
    }
    out
}

fn decode(file: &Path) -> Result<Data> {
    let pipeline = gst::Pipeline::new();
    let src = gst::ElementFactory::make("filesrc")
        .property("location", file.to_string_lossy().to_string())
        .build()?;
    let demux = gst::ElementFactory::make("qtdemux").build()?;
    pipeline.add_many([&src, &demux])?;
    src.link(&demux)?;
    let data: Arc<Mutex<Data>> = Default::default();

    let pl = pipeline.downgrade();
    let d2 = data.clone();
    demux.connect_pad_added(move |_, pad| {
        let Some(pl) = pl.upgrade() else { return };
        let name = pad.name().to_string();
        let tail = if name.starts_with("video") {
            format!("videoconvert ! videoscale ! video/x-raw,format=GRAY8,width={W},height={H},pixel-aspect-ratio=1/1")
        } else {
            "audioconvert ! audioresample ! audio/x-raw,format=F32LE,channels=1,rate=48000".to_string()
        };
        let bin = gst::parse::bin_from_description(
            &format!("queue name=q max-size-time=0 max-size-buffers=0 max-size-bytes=0 ! decodebin ! {tail} ! appsink name=sink sync=false async=false"),
            false,
        )
        .unwrap();
        // Ghost-Pad von Hand: automatisch würde der (noch) unverbundene Eingang hinter
        // decodebin gewählt statt der Queue.
        let qsink = bin.by_name("q").unwrap().static_pad("sink").unwrap();
        let sinkpad = gst::GhostPad::with_target(&qsink).unwrap();
        bin.add_pad(&sinkpad).unwrap();
        pl.add(&bin).unwrap();
        bin.sync_state_with_parent().unwrap();
        if let Err(e) = pad.link(&sinkpad) {
            eprintln!(
                "Spur {name} lässt sich nicht verbinden ({e:?}), Caps {:?} → {:?}",
                pad.current_caps(),
                sinkpad.query_caps(None)
            );
            return;
        }
        let sink = bin.by_name("sink").unwrap().downcast::<gst_app::AppSink>().unwrap();
        let d3 = d2.clone();
        let is_video = name.starts_with("video");
        sink.set_callbacks(
            gst_app::AppSinkCallbacks::builder()
                .new_sample(move |s| {
                    let sample = s.pull_sample().map_err(|_| gst::FlowError::Eos)?;
                    let buf = sample.buffer().ok_or(gst::FlowError::Error)?;
                    let t = buf.pts().map(|p| crate::media::play_time(sample.segment(), p)).unwrap_or(0.0);
                    let map = buf.map_readable().map_err(|_| gst::FlowError::Error)?;
                    let mut d = d3.lock().unwrap();
                    if is_video {
                        // GRAY8 64×36, Zeilen auf 4 Byte ausgerichtet (64 passt)
                        let px = map.as_slice();
                        let (mut l, mut r) = (0u64, 0u64);
                        for y in 0..H {
                            for x in 0..W {
                                let v = px[y * W + x] as u64;
                                if x < W / 2 { l += v } else { r += v }
                            }
                        }
                        let n = (W / 2 * H) as f64;
                        d.video.push((t, l as f64 / n, r as f64 / n));
                    } else {
                        let f: Vec<f32> = map
                            .as_chunks::<4>().0.iter()
                            .map(|b| f32::from_le_bytes([b[0], b[1], b[2], b[3]]))
                            .collect();
                        let track = d.audio.entry(name.clone()).or_insert_with(|| (t, Vec::new()));
                        track.1.extend_from_slice(&f);
                    }
                    Ok(gst::FlowSuccess::Ok)
                })
                .build(),
        );
    });

    pipeline.set_state(gst::State::Playing)?;
    let bus = pipeline.bus().unwrap();
    for msg in bus.iter_timed(gst::ClockTime::from_seconds(120)) {
        match msg.view() {
            gst::MessageView::Eos(_) => break,
            gst::MessageView::Error(e) => {
                eprintln!("Hinweis: {} – werte bis hierhin aus", e.error());
                break;
            }
            _ => {}
        }
    }
    pipeline.set_state(gst::State::Null)?;
    let d = std::mem::take(&mut *data.lock().unwrap());
    Ok(d)
}
