//! Trial: a stream key is only sent to the server it was entered for.
//!
//! The key of a stream node is kept under the node's id, and a project file holds that id – and
//! says where the stream goes. A project file from someone else, with the same node and another
//! server, must not get the key. Two servers stand in here, both on this computer: one the key
//! is entered for, one the project is then pointed at. Nothing may arrive at the second.
//!
//! Run it where there is no keyring to write into – the throwaway desktop – so that no key of
//! this trial lands in yours (without a keyring a key lasts for the session only):
//!
//!   tools/capture-sandbox.sh target/release/examples/stream_key
//!
//! Ends with "All in order." and status 0, or says what was wrong.

use mc_engine::credentials::{self, StreamKey};
use mc_engine::engine::Engine;
use mc_engine::stream_sink::{destination, key_for};
use mc_model::settings::StreamService;
use mc_model::{Media, NodeKind, Project};
use std::io::Read;
use std::net::TcpListener;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Arc;
use std::time::Duration;

/// A server that only counts who connects and what they send.
fn listen() -> anyhow::Result<(u16, Arc<AtomicUsize>, Arc<parking_lot::Mutex<Vec<u8>>>)> {
    let listener = TcpListener::bind("127.0.0.1:0")?;
    let port = listener.local_addr()?.port();
    let (connections, received) = (Arc::new(AtomicUsize::new(0)), Arc::new(parking_lot::Mutex::new(Vec::new())));
    let (count, bytes) = (connections.clone(), received.clone());
    std::thread::spawn(move || {
        for stream in listener.incoming().flatten() {
            count.fetch_add(1, Ordering::SeqCst);
            let bytes = bytes.clone();
            std::thread::spawn(move || {
                let mut stream = stream;
                let _ = stream.set_read_timeout(Some(Duration::from_millis(500)));
                let mut buf = [0u8; 4096];
                while let Ok(n) = stream.read(&mut buf) {
                    if n == 0 {
                        break;
                    }
                    bytes.lock().extend_from_slice(&buf[..n]);
                }
            });
        }
    });
    Ok((port, connections, received))
}

fn main() -> anyhow::Result<()> {
    if std::env::var("SANDBOX").is_err() && std::env::args().nth(1).as_deref() != Some("--here") {
        anyhow::bail!("run me through tools/capture-sandbox.sh (or with --here, which writes trial keys into this session's keyring and removes them again)");
    }
    mc_model::i18n::set_lang(mc_model::i18n::Lang::En);
    let (own_port, own_connections, _) = listen()?;
    let (other_port, other_connections, other_received) = listen()?;
    let own = format!("rtmp://127.0.0.1:{own_port}/live");
    let other = format!("rtmp://127.0.0.1:{other_port}/live");
    const KEY: &str = "trial-key-4f1c9a";

    let mut engine = Engine::new()?;
    let mut p = Project::new("Stream key trial");
    let pattern = p.add_node(NodeKind::TestPattern, None, [0.0, 0.0]);
    let tone = p.add_node(NodeKind::TestTone, None, [0.0, 0.0]);
    let stream = p.add_node(NodeKind::Stream, None, [0.0, 0.0]);
    p.connect(pattern, stream, Media::Video).map_err(|e| anyhow::anyhow!("{e:?}"))?;
    p.connect(tone, stream, Media::Audio).map_err(|e| anyhow::anyhow!("{e:?}"))?;
    let point_at = |p: &mut Project, service: StreamService, server: &str| {
        let s = &mut p.node_mut(stream).unwrap().settings.stream;
        s.service = service;
        s.custom_server = server.to_string();
    };
    let settings = |p: &Project| p.node(stream).unwrap().settings.stream.clone();
    let mut failures = 0;
    let mut check = |what: &str, ok: bool, seen: String| {
        println!("{}    {what}{}", if ok { "ok  " } else { "FAIL" }, if ok { String::new() } else { format!(" – {seen}") });
        if !ok {
            failures += 1;
        }
    };

    // 1. The key is entered for the user's own server, and goes there
    point_at(&mut p, StreamService::Custom, &own);
    credentials::set_stream_key(stream, KEY, &destination(&settings(&p)));
    check("a key entered for a server is usable for it", key_for(stream, &settings(&p)) == StreamKey::Usable(KEY.into()), format!("{:?}", key_for(stream, &settings(&p))));
    engine.apply(&p);
    std::thread::sleep(Duration::from_secs(1));
    let started = engine.start_recording(&p);
    std::thread::sleep(Duration::from_secs(3));
    let _ = engine.stop_recording();
    check("the stream starts", started.is_ok(), format!("{started:?}"));
    check("… and connects to that server", own_connections.load(Ordering::SeqCst) > 0, "nobody connected".into());

    // 2. The same node, as a project file from someone else would have it: another server
    point_at(&mut p, StreamService::Custom, &other);
    let state = key_for(stream, &settings(&p));
    check("pointed at another server, the key is not handed out", state == StreamKey::ForAnotherServer(Some(own.clone())), format!("{state:?}"));
    engine.apply(&p);
    let started = engine.start_recording(&p);
    std::thread::sleep(Duration::from_secs(3));
    let _ = engine.stop_recording();
    let notices = std::mem::take(&mut engine.notices).join(" | ");
    let said = format!("{started:?} {notices}");
    check("Record says why the stream does not start", said.contains("entered for another server"), said.clone());
    check("nothing connects to the other server", other_connections.load(Ordering::SeqCst) == 0, format!("{} connection(s)", other_connections.load(Ordering::SeqCst)));
    let leaked = String::from_utf8_lossy(&other_received.lock()).contains(KEY);
    check("… and the key never arrives there", !leaked, "the key was sent".into());

    // 3. Back at its own server the key is good again; entered anew for the other one, it goes there
    point_at(&mut p, StreamService::Custom, &own);
    check("back at its own server the key is usable again", key_for(stream, &settings(&p)).is_usable(), format!("{:?}", key_for(stream, &settings(&p))));
    point_at(&mut p, StreamService::Custom, &other);
    credentials::set_stream_key(stream, KEY, &destination(&settings(&p)));
    check("entered again for the other server, it is usable there", key_for(stream, &settings(&p)).is_usable(), format!("{:?}", key_for(stream, &settings(&p))));
    point_at(&mut p, StreamService::Custom, &own);
    check("… and no longer for the first", key_for(stream, &settings(&p)) == StreamKey::ForAnotherServer(Some(other.clone())), format!("{:?}", key_for(stream, &settings(&p))));

    // 4. A key from before servers were kept with keys (stored without one)
    credentials::set_stream_key(stream, "", "");
    check("a removed key is missing", key_for(stream, &settings(&p)) == StreamKey::Missing, format!("{:?}", key_for(stream, &settings(&p))));
    credentials::set(&credentials::stream_key_name(stream), KEY);
    point_at(&mut p, StreamService::Custom, &other);
    check("an old key without a server is not sent to a typed-in server", key_for(stream, &settings(&p)) == StreamKey::ForAnotherServer(None), format!("{:?}", key_for(stream, &settings(&p))));
    point_at(&mut p, StreamService::Twitch, "");
    check("… but to a service's own server, which no project file can change", key_for(stream, &settings(&p)).is_usable(), format!("{:?}", key_for(stream, &settings(&p))));
    point_at(&mut p, StreamService::Custom, &other);
    check("… and is then bound to that service", matches!(key_for(stream, &settings(&p)), StreamKey::ForAnotherServer(Some(_))), format!("{:?}", key_for(stream, &settings(&p))));

    credentials::set_stream_key(stream, "", "");
    if failures == 0 {
        println!("All in order.");
        Ok(())
    } else {
        anyhow::bail!("{failures} check(s) failed")
    }
}
