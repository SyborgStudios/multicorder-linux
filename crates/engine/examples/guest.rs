//! Probelauf Gäste: Einladung über den Treffpunkt, Headless-Chrome als Gast mit Fake-Kamera
//! (blitzt jede Sekunde) und Fake-Mikrofon (piept jede Sekunde), Aufnahme des Gastes zur
//! Sync-Messung. Zurück zum Gast gehen Testbild und Testton.
//! `MULTICORDER_SITE=…/website/src cargo run -p mc-engine --example guest --release -- work_dir`
//!
//! What the guest hears is measured in their page: the host's tone plugged in directly, then the
//! mix of the recording they are part of – without their own voice.
//! `--compositing` also brings the guest into the picture with the host's test picture
//! ("Conversation with …") and records that compositing into a file of its own.
//! `--720p` records small pictures: the guest's browser runs on this computer too, and with two
//! recordings at 1080p a small one does not keep up.
//! For looking into a failure: `MC_GUEST_EVAL` (an expression to evaluate in the guest's page),
//! `MC_GUEST_CHROME_FLAGS` (more options for the browser), `MC_GUEST_OFFER` (a file to write the
//! offer to), `MC_GUEST_DEBUG` (what the connection does).

#[path = "meeting_point.rs"]
mod meeting_point;

use mc_engine::engine::Engine;
use mc_engine::guest::GuestPhase;
use mc_model::{Media, NodeKind, Project, Uuid};
use std::io::Write;
use std::path::PathBuf;
use std::time::{Duration, Instant};

fn make_media(dir: &PathBuf) -> anyhow::Result<(PathBuf, PathBuf)> {
    // Kamera: 640×360, 30 fps, 12 s; Bild k mit k % 30 == 0 weiß, sonst grau (Y4M, 4:2:0)
    let (w, h, fps, secs) = (640usize, 360usize, 30usize, 12usize);
    let y4m = dir.join("camera.y4m");
    let mut f = std::io::BufWriter::new(std::fs::File::create(&y4m)?);
    write!(f, "YUV4MPEG2 W{w} H{h} F{fps}:1 Ip A1:1 C420jpeg\n")?;
    for k in 0..fps * secs {
        f.write_all(b"FRAME\n")?;
        let y = if k % fps == 0 { 235u8 } else { 60u8 };
        f.write_all(&vec![y; w * h])?;
        f.write_all(&vec![128u8; w * h / 2])?;
    }
    drop(f);
    // Mikrofon: 48 kHz mono 16 Bit, 100 ms 1 kHz am Anfang jeder Sekunde
    let wav = dir.join("microphone.wav");
    let n = 48_000 * secs;
    let mut pcm = Vec::with_capacity(n * 2);
    for i in 0..n {
        let t = i as f64 / 48_000.0;
        let v = if t.fract() < 0.1 { (2.0 * std::f64::consts::PI * 1000.0 * t).sin() * 0.3 } else { 0.0 };
        pcm.extend(((v * 32767.0) as i16).to_le_bytes());
    }
    let mut out = Vec::new();
    out.extend(b"RIFF");
    out.extend((36 + pcm.len() as u32).to_le_bytes());
    out.extend(b"WAVEfmt ");
    out.extend(16u32.to_le_bytes());
    out.extend(1u16.to_le_bytes());
    out.extend(1u16.to_le_bytes());
    out.extend(48_000u32.to_le_bytes());
    out.extend((48_000u32 * 2).to_le_bytes());
    out.extend(2u16.to_le_bytes());
    out.extend(16u16.to_le_bytes());
    out.extend(b"data");
    out.extend((pcm.len() as u32).to_le_bytes());
    out.extend(pcm);
    std::fs::write(&wav, out)?;
    Ok((y4m, wav))
}

/// Einen Ausdruck in der Gastseite auswerten (DevTools-Protokoll), optional ein Bildschirmfoto.
fn cdp(port: u16, expression: &str, shot: Option<&std::path::Path>) -> anyhow::Result<String> {
    use std::io::Read;
    let mut s = std::net::TcpStream::connect(("127.0.0.1", port))?;
    write!(s, "GET /json HTTP/1.1\r\nHost: 127.0.0.1:{port}\r\nConnection: close\r\n\r\n")?;
    // Chrome schließt die Verbindung nicht immer: mit Zeitlimit lesen
    s.set_read_timeout(Some(Duration::from_secs(2)))?;
    let mut raw = Vec::new();
    let mut chunk = [0u8; 8192];
    while let Ok(n) = s.read(&mut chunk) {
        if n == 0 {
            break;
        }
        raw.extend_from_slice(&chunk[..n]);
    }
    let text = String::from_utf8_lossy(&raw).to_string();
    let body = text.split("\r\n\r\n").nth(1).unwrap_or("");
    let targets: serde_json::Value = serde_json::from_str(body)?;
    let page = targets.as_array().and_then(|a| a.iter().find(|t| t["type"] == "page" && t["url"].as_str().is_some_and(|u| u.contains("/join/")))).ok_or_else(|| anyhow::anyhow!("keine Gastseite"))?;
    let ws = page["webSocketDebuggerUrl"].as_str().unwrap();
    let (mut sock, _) = tungstenite::connect(ws)?;
    let mut call = |id: u64, method: &str, params: serde_json::Value| -> anyhow::Result<serde_json::Value> {
        sock.send(tungstenite::Message::text(serde_json::json!({ "id": id, "method": method, "params": params }).to_string()))?;
        loop {
            if let tungstenite::Message::Text(t) = sock.read()? {
                let v: serde_json::Value = serde_json::from_str(&t)?;
                if v["id"].as_u64() == Some(id) {
                    return Ok(v["result"].clone());
                }
            }
        }
    };
    let r = call(1, "Runtime.evaluate", serde_json::json!({ "expression": expression, "returnByValue": true, "awaitPromise": true }))?;
    if let Some(path) = shot {
        let img = call(2, "Page.captureScreenshot", serde_json::json!({ "format": "png" }))?;
        use base64::Engine as _;
        if let Some(data) = img["data"].as_str() {
            std::fs::write(path, base64::engine::general_purpose::STANDARD.decode(data)?)?;
        }
    }
    Ok(r["result"]["value"].as_str().unwrap_or("").to_string())
}

/// Opens the guest page in the browser's first tab, with a hook that keeps the page's connection
/// within reach of `heard` (the page itself keeps it to itself).
fn open_guest_page(port: u16, url: &str) -> anyhow::Result<()> {
    use std::io::Read;
    let deadline = Instant::now() + Duration::from_secs(15);
    let targets: serde_json::Value = loop {
        let attempt = (|| -> anyhow::Result<serde_json::Value> {
            let mut s = std::net::TcpStream::connect(("127.0.0.1", port))?;
            write!(s, "GET /json HTTP/1.1\r\nHost: 127.0.0.1:{port}\r\nConnection: close\r\n\r\n")?;
            s.set_read_timeout(Some(Duration::from_secs(2)))?;
            let mut raw = Vec::new();
            let mut chunk = [0u8; 8192];
            while let Ok(n) = s.read(&mut chunk) {
                if n == 0 {
                    break;
                }
                raw.extend_from_slice(&chunk[..n]);
            }
            let text = String::from_utf8_lossy(&raw).to_string();
            Ok(serde_json::from_str(text.split("\r\n\r\n").nth(1).unwrap_or(""))?)
        })();
        match attempt {
            Ok(v) if v.as_array().is_some_and(|a| a.iter().any(|t| t["type"] == "page")) => break v,
            _ if Instant::now() > deadline => anyhow::bail!("the browser does not answer on port {port}"),
            _ => std::thread::sleep(Duration::from_millis(200)),
        }
    };
    let page = targets.as_array().and_then(|a| a.iter().find(|t| t["type"] == "page")).unwrap();
    let (mut sock, _) = tungstenite::connect(page["webSocketDebuggerUrl"].as_str().unwrap())?;
    let hook = "(() => { const Native = window.RTCPeerConnection; window.__peers = []; \
        window.RTCPeerConnection = function (...args) { const peer = new Native(...args); window.__peers.push(peer); return peer; }; \
        window.RTCPeerConnection.prototype = Native.prototype; })();";
    for (id, method, params) in [
        (1, "Page.enable", serde_json::json!({})),
        (2, "Page.addScriptToEvaluateOnNewDocument", serde_json::json!({ "source": hook })),
        (3, "Page.navigate", serde_json::json!({ "url": url })),
    ] {
        sock.send(tungstenite::Message::text(serde_json::json!({ "id": id, "method": method, "params": params }).to_string()))?;
        loop {
            if let tungstenite::Message::Text(t) = sock.read()? {
                if serde_json::from_str::<serde_json::Value>(&t)?["id"].as_u64() == Some(id) {
                    break;
                }
            }
        }
    }
    // The hook belongs to this session: stay until the page has made its connection
    std::thread::sleep(Duration::from_secs(2));
    Ok(())
}

/// What the guest's browser received from the host as sound over 2.5 seconds: packets, and the
/// level of what it decoded from them in dBFS (root mean square, from the connection's own
/// statistics).
fn heard(port: u16) -> anyhow::Result<(u64, f64)> {
    let js = "(async () => { const peer = (window.__peers || []).at(-1); if (!peer) return 'no connection'; \
        const read = async () => { for (const s of (await peer.getStats()).values()) if (s.type === 'inbound-rtp' && s.kind === 'audio') return s; return null; }; \
        const a = await read(); await new Promise(r => setTimeout(r, 2500)); const b = await read(); \
        if (!a || !b) return 'no sound from the host in the connection'; \
        const seconds = b.totalSamplesDuration - a.totalSamplesDuration; \
        return JSON.stringify({ packets: b.packetsReceived - a.packetsReceived, rms: seconds > 0 ? Math.sqrt(Math.max(0, b.totalAudioEnergy - a.totalAudioEnergy) / seconds) : 0 }); })()";
    let value = cdp(port, js, None)?;
    let v: serde_json::Value = serde_json::from_str(&value).map_err(|_| anyhow::anyhow!("the guest's page: {value}"))?;
    Ok((v["packets"].as_u64().unwrap_or(0), 20.0 * v["rms"].as_f64().unwrap_or(0.0).max(1e-6).log10()))
}

/// Says whether what the guest received is what was expected: sound (above −45 dBFS; the test
/// tone's beeps come to about −31) or none (below −70 dBFS) – packets in both cases, or the
/// silence would only be a dead line.
fn judge(what: &str, level: anyhow::Result<(u64, f64)>, sound: bool, failures: &mut Vec<String>) {
    match level {
        Ok((packets, db)) => {
            let ok = packets > 50 && if sound { db > -45.0 } else { db < -70.0 };
            println!("{what}: {db:.0} dBFS in {packets} packets – {}", if ok { "as expected" } else { "NOT as expected" });
            if !ok {
                failures.push(format!("{what}: {db:.0} dBFS in {packets} packets, expected {}", if sound { "sound" } else { "silence" }));
            }
        }
        Err(e) => {
            println!("{what}: {e:#}");
            failures.push(format!("{what}: {e:#}"));
        }
    }
}

fn main() -> anyhow::Result<()> {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let with_compositing = args.iter().any(|a| a == "--compositing");
    let work = PathBuf::from(args.iter().find(|a| !a.starts_with("--")).cloned().unwrap_or_else(|| "guest-test".into()));
    std::fs::create_dir_all(&work)?;
    let (y4m, wav) = make_media(&work)?;
    // Lokaler Treffpunkt (autojoin geht nur auf localhost); MC_GUEST_LIVE nimmt den echten
    if std::env::var_os("MC_GUEST_LIVE").is_none() {
        // The guest page is part of the website, not of this repository: say where it is.
        let site = std::env::var_os("MULTICORDER_SITE").map(PathBuf::from).filter(|p| p.join("join").is_dir());
        let site = site.ok_or_else(|| anyhow::anyhow!("set MULTICORDER_SITE to the folder holding the guest page (…/website/src, with join/ in it), or MC_GUEST_LIVE=1 to use multicorder.net"))?;
        meeting_point::start(8090, site);
        std::env::set_var("MULTICORDER_GUEST_SERVER", "http://127.0.0.1:8090");
    }
    let mut engine = Engine::new()?;
    let mut p = Project::new("Gasttest");
    let pattern = p.add_node(NodeKind::TestPattern, None, [0.0, 0.0]);
    let tone = p.add_node(NodeKind::TestTone, None, [0.0, 0.0]);
    let guest = p.add_node(NodeKind::Guest, None, [0.0, 0.0]);
    let rec = p.add_node(NodeKind::FileRecorder, None, [0.0, 0.0]);
    p.node_mut(rec).unwrap().settings.file_recorder.folder = Some(work.join("rec").to_string_lossy().to_string());
    // `--720p`: small pictures. A guest (their browser runs on this computer too) next to two
    // recordings at 1080p is more than a small computer does; the trial is about what arrives
    // and how well in step, not about that.
    let small = args.iter().any(|a| a == "--720p");
    let resolution = if small { mc_model::settings::OutputResolution::Hd720 } else { mc_model::settings::OutputResolution::Hd1080 };
    p.node_mut(rec).unwrap().settings.file_recorder.resolution = resolution;
    p.connect(pattern, guest, Media::Video).map_err(|e| anyhow::anyhow!("{e:?}"))?;
    p.connect(tone, guest, Media::Audio).map_err(|e| anyhow::anyhow!("{e:?}"))?;
    p.connect(guest, rec, Media::Video).map_err(|e| anyhow::anyhow!("{e:?}"))?;
    p.connect(guest, rec, Media::Audio).map_err(|e| anyhow::anyhow!("{e:?}"))?;
    // `--compositing`: the guest brought into the picture with what they see and hear; the
    // compositing goes into a recording of its own. Its mixer leaves the host's tone out, so that
    // the file has the guest's beeps alone to compare with their flashes.
    let mut conversation = None;
    if with_compositing {
        let compositing = p.bring_into_picture(guest, [0.0, 0.0]).ok_or_else(|| anyhow::anyhow!("no compositing"))?;
        let file = p.add_node(NodeKind::FileRecorder, Some("Conversation"), [0.0, 0.0]);
        p.node_mut(file).unwrap().settings.file_recorder.folder = Some(work.join("rec").to_string_lossy().to_string());
        p.node_mut(file).unwrap().settings.file_recorder.resolution = resolution;
        p.node_mut(compositing).unwrap().settings.compositing.resolution = resolution;
        p.connect(compositing, file, Media::Video).map_err(|e| anyhow::anyhow!("{e:?}"))?;
        p.connect(compositing, file, Media::Audio).map_err(|e| anyhow::anyhow!("{e:?}"))?;
        p.node_mut(compositing).unwrap().mix.update(tone, |c| c.is_muted = true);
        let node = p.node(compositing).unwrap();
        let names: Vec<&str> = p.inputs(compositing, Media::Video).iter().filter_map(|i| p.node(*i)).map(|n| n.name.as_str()).collect();
        println!("Compositing “{}” of {} as {:?}", node.name, names.join(", "), node.composition.preset);
        conversation = Some(file);
    }
    let mut failures: Vec<String> = Vec::new();
    engine.apply(&p);
    let g = engine.guest(guest).expect("Gast");
    g.invite("Multicorder Linux-Test");
    let t0 = Instant::now();
    let link = loop {
        match g.phase.lock().clone() {
            GuestPhase::Waiting(l) => break l,
            GuestPhase::Failed(e) => anyhow::bail!("Einladung: {e}"),
            _ => {}
        }
        anyhow::ensure!(t0.elapsed() < Duration::from_secs(20), "keine Einladung");
        std::thread::sleep(Duration::from_millis(100));
    };
    println!("Link: {link} ({} ms)", t0.elapsed().as_millis());
    let url = link.replace("/join/#", "/join/?autojoin=Ada&raw=1#");
    let profile = work.join("chrome");
    // `CHROME` names the browser; otherwise the first Chromium found
    let browser = std::env::var("CHROME").ok().or_else(|| {
        ["chromium", "google-chrome-stable", "google-chrome", "chromium-browser"].into_iter().find(|b| std::process::Command::new("sh").args(["-c", &format!("command -v {b}")]).output().is_ok_and(|o| o.status.success())).map(str::to_string)
    });
    let browser = browser.ok_or_else(|| anyhow::anyhow!("no Chromium found (set CHROME)"))?;
    use std::os::unix::process::CommandExt;
    let mut chrome = std::process::Command::new(browser)
        // Its own process group, so the whole tree can be ended afterwards
        .process_group(0)
        .args([
            "--headless=new",
            "--no-first-run",
            "--remote-debugging-port=9333",
            "--remote-allow-origins=*",
            "--window-size=1280,900",
            "--use-fake-ui-for-media-stream",
            "--use-fake-device-for-media-stream",
            &format!("--use-file-for-fake-video-capture={}", y4m.display()),
            &format!("--use-file-for-fake-audio-capture={}", wav.display()),
            "--autoplay-policy=no-user-gesture-required",
            // what the guest hears stays in their page: nothing of it on this computer's speakers
            "--mute-audio",
            "--enable-logging=stderr",
            "--v=0",
            &format!("--user-data-dir={}", profile.display()),
        ])
        // `MC_GUEST_CHROME_FLAGS`: more options for the browser, e.g. its WebRTC log
        .args(std::env::var("MC_GUEST_CHROME_FLAGS").unwrap_or_default().split_whitespace())
        .arg("about:blank")
        .stderr(std::fs::File::create(work.join("chrome.log"))?)
        .spawn()?;
    // Chrome startet Kindprozesse: am Ende den ganzen Baum beenden
    let pid = chrome.id();
    let kill_chrome = move || {
        let _ = std::process::Command::new("kill").args(["-9", "--", &format!("-{pid}")]).output();
    };
    if let Err(e) = open_guest_page(9333, &url) {
        kill_chrome();
        let _ = chrome.kill();
        return Err(e);
    }
    let t1 = Instant::now();
    loop {
        let ph = g.phase.lock().clone();
        if ph == GuestPhase::Connected {
            break;
        }
        if t1.elapsed() > Duration::from_secs(40) {
            kill_chrome();
            let _ = chrome.kill();
            anyhow::bail!("Gast nicht verbunden: {ph:?}");
        }
        std::thread::sleep(Duration::from_millis(100));
    }
    println!("Verbunden als „{}“ nach {:.1} s", g.name.lock(), t1.elapsed().as_secs_f64());
    std::thread::sleep(Duration::from_secs(3));
    // Was beim Gast ankommt (DevTools-Protokoll): unser Bild und Ton im Element „remote“
    match cdp(9333, "(() => { const v = document.getElementById('remote'); const s = v && v.srcObject; return JSON.stringify({ width: v ? v.videoWidth : 0, height: v ? v.videoHeight : 0, time: v ? v.currentTime : 0, audio: s ? s.getAudioTracks().length : 0, video: s ? s.getVideoTracks().length : 0, status: (document.getElementById('status') || {}).textContent }); })()", Some(&work.join("guest-page.png"))) {
        Ok(v) => println!("Beim Gast: {v}"),
        Err(e) => println!("DevTools: {e:#}"),
    }
    // `MC_GUEST_EVAL`: an expression to evaluate in the guest's page, for looking into it
    if let Ok(js) = std::env::var("MC_GUEST_EVAL") {
        println!("In the page: {}", cdp(9333, &js, None).unwrap_or_else(|e| format!("{e:#}")));
    }
    // What the guest hears. The host's tone plugged in directly:
    let sent = || {
        // the loudest moment of the mix that is sent to the guest, over 1.5 s
        let key = mc_engine::meters::MeterKey::Master(mc_engine::guest::return_id(guest));
        let peak = (0..30).map(|_| { std::thread::sleep(Duration::from_millis(50)); engine.meters.level(key).peak }).fold(0f32, f32::max);
        mc_engine::meters::to_db(peak)
    };
    println!("Sent to the guest: {:.0} dBFS", sent());
    judge("The guest hears the host's tone", heard(9333), true, &mut failures);
    // Instead of the tone, the mix of the recording the guest is in – alone in it: nothing of
    // their own voice may come back.
    let direct = p.connections.iter().find(|c| c.from == tone && c.to == guest).map(|c| c.id).unwrap();
    p.disconnect(direct);
    p.connect(rec, guest, Media::Audio).map_err(|e| anyhow::anyhow!("{e:?}"))?;
    engine.apply(&p);
    std::thread::sleep(Duration::from_millis(800));
    judge("The guest hears the recording's mix, alone in it", heard(9333), false, &mut failures);
    // With the host's tone in that mix, they hear the tone.
    let through = p.connect(tone, rec, Media::Audio).map_err(|e| anyhow::anyhow!("{e:?}"))?;
    engine.apply(&p);
    std::thread::sleep(Duration::from_millis(800));
    judge("The guest hears the recording's mix with the host's tone in it", heard(9333), true, &mut failures);
    // Back to the tone alone for the recording: the file holds the guest's sound only.
    p.disconnect(through);
    engine.apply(&p);
    let frames0 = engine.guest(guest).unwrap().frames.load(std::sync::atomic::Ordering::Relaxed);
    engine.start_recording(&p)?;
    std::thread::sleep(Duration::from_secs(8));
    let (results, errors) = engine.stop_recording();
    let frames1 = engine.guest(guest).unwrap().frames.load(std::sync::atomic::Ordering::Relaxed);
    println!("Bilder vom Gast: {:.1}/s", (frames1 - frames0) as f64 / 8.0);
    // The guest's flashes against their beeps, per file: in the file of the guest alone the whole
    // picture, in the compositing's the half the guest is in. (How far apart the test browser's
    // camera and microphone are to begin with is its own affair; what counts is that the
    // compositing's file has them as far apart as the guest's own.)
    let mut lip_sync: Vec<(Uuid, f64)> = Vec::new();
    for r in &results {
        let expected = (r.duration * 30.0).round() as u64;
        println!("Aufnahme: {} ({:.1} s, {} kB, {} of {expected} pictures) {:?}", r.path.display(), r.duration, r.bytes / 1000, r.video_frames, r.error);
        let complete = r.video_frames + 8 >= expected;
        if !complete {
            failures.push(format!("{}: only {} of {expected} pictures – this computer does not keep up (try --720p)", r.output_name, r.video_frames));
        }
        match mc_engine::sync_check::measure(&r.path) {
            Ok((_, offsets)) => match offsets.iter().find(|o| o.a == "Kamera" && o.b == "Mikrofon") {
                Some(o) => {
                    println!("  the guest's picture − sound: median {:+.0} ms (min {:+.0}, max {:+.0}, {} events)", o.median, o.min, o.max, o.events);
                    if complete {
                        lip_sync.push((r.output, o.median));
                    }
                }
                None => failures.push(format!("{}: no flashes and beeps of the guest found", r.output_name)),
            },
            Err(e) => failures.push(format!("{}: {e:#}", r.output_name)),
        }
    }
    if let Some(file) = conversation {
        if !results.iter().any(|r| r.output == file && r.video_frames > 0) {
            failures.push("the compositing was not recorded".into());
        }
        // How the recording kept step with the compositing it shows
        let (drawn, repeated, skipped, late) = engine.output(file).map(|o| o.cadence.counts()).unwrap_or_default();
        println!("  the recording behind the compositing: {drawn} pictures drawn, {repeated} repeated, {skipped} skipped, {late} late");
        // Through the compositing, the guest's picture and sound stay as far apart as in the
        // file of the guest alone: within a picture and a half
        let of = |id: Uuid| lip_sync.iter().find(|(o, _)| *o == id).map(|(_, ms)| *ms);
        if let (Some(alone), Some(through)) = (of(rec), of(file)) {
            let apart = through - alone;
            println!("  through the compositing the guest's picture comes {apart:+.0} ms against their sound, compared with the guest alone");
            if apart.abs() > 50.0 {
                failures.push(format!("through the compositing the guest's picture and sound are {apart:+.0} ms further apart"));
            }
        }
    }
    for e in errors {
        println!("Fehler: {e}");
        failures.push(e);
    }
    engine.guest(guest).unwrap().hang_up();
    std::thread::sleep(Duration::from_secs(1));
    kill_chrome();
    let _ = chrome.kill();
    if failures.is_empty() {
        println!("PASSED");
        Ok(())
    } else {
        for f in &failures {
            println!("FAILED: {f}");
        }
        anyhow::bail!("{} check(s) failed", failures.len())
    }
}
