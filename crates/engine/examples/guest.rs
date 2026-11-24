//! Probelauf Gäste: Einladung über den Treffpunkt, Headless-Chrome als Gast mit Fake-Kamera
//! (blitzt jede Sekunde) und Fake-Mikrofon (piept jede Sekunde), Aufnahme des Gastes zur
//! Sync-Messung. Zurück zum Gast gehen Testbild und Testton.
//! `MULTICORDER_SITE=…/website/src cargo run -p mc-engine --example guest --release -- work_dir`

#[path = "meeting_point.rs"]
mod meeting_point;

use mc_engine::engine::Engine;
use mc_engine::guest::GuestPhase;
use mc_model::{Media, NodeKind, Project};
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
    let r = call(1, "Runtime.evaluate", serde_json::json!({ "expression": expression, "returnByValue": true }))?;
    if let Some(path) = shot {
        let img = call(2, "Page.captureScreenshot", serde_json::json!({ "format": "png" }))?;
        use base64::Engine as _;
        if let Some(data) = img["data"].as_str() {
            std::fs::write(path, base64::engine::general_purpose::STANDARD.decode(data)?)?;
        }
    }
    Ok(r["result"]["value"].as_str().unwrap_or("").to_string())
}

fn main() -> anyhow::Result<()> {
    let work = PathBuf::from(std::env::args().nth(1).unwrap_or_else(|| "guest-test".into()));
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
    p.connect(pattern, guest, Media::Video).map_err(|e| anyhow::anyhow!("{e:?}"))?;
    p.connect(tone, guest, Media::Audio).map_err(|e| anyhow::anyhow!("{e:?}"))?;
    p.connect(guest, rec, Media::Video).map_err(|e| anyhow::anyhow!("{e:?}"))?;
    p.connect(guest, rec, Media::Audio).map_err(|e| anyhow::anyhow!("{e:?}"))?;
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
            "--enable-logging=stderr",
            "--v=0",
            &format!("--user-data-dir={}", profile.display()),
            &url,
        ])
        .stderr(std::fs::File::create(work.join("chrome.log"))?)
        .spawn()?;
    // Chrome startet Kindprozesse: am Ende den ganzen Baum beenden
    let pid = chrome.id();
    let kill_chrome = move || {
        let _ = std::process::Command::new("kill").args(["-9", "--", &format!("-{pid}")]).output();
    };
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
    let frames0 = g.frames.load(std::sync::atomic::Ordering::Relaxed);
    engine.start_recording(&p)?;
    std::thread::sleep(Duration::from_secs(8));
    let (results, errors) = engine.stop_recording();
    let frames1 = engine.guest(guest).unwrap().frames.load(std::sync::atomic::Ordering::Relaxed);
    println!("Bilder vom Gast: {:.1}/s", (frames1 - frames0) as f64 / 8.0);
    for r in results {
        println!("Aufnahme: {} ({:.1} s, {} kB) {:?}", r.path.display(), r.duration, r.bytes / 1000, r.error);
    }
    for e in errors {
        println!("Fehler: {e}");
    }
    engine.guest(guest).unwrap().hang_up();
    std::thread::sleep(Duration::from_secs(1));
    kill_chrome();
    let _ = chrome.kill();
    Ok(())
}
