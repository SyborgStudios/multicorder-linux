//! Probelauf Livestream: Testbild + Testton an einen RTMP-Server (z. B. lokales mediamtx).
//! `cargo run -p mc-engine --example stream --release -- rtmp://127.0.0.1:1935/live test 10`
//! With a folder as fourth argument, a file is recorded there as well and the stream shows what
//! the file shows (a chained output) instead of the sources directly.
//! `--compositing` (anywhere): picture and tone go into a compositing node, and the stream – and
//! the file, if there is one – takes that.

use mc_engine::engine::Engine;
use mc_model::settings::StreamService;
use mc_model::{Media, NodeKind, Project};
use std::time::Duration;

fn main() -> anyhow::Result<()> {
    let compositing = std::env::args().any(|a| a == "--compositing");
    let args: Vec<String> = std::env::args().filter(|a| a != "--compositing").collect();
    let server = args.get(1).cloned().unwrap_or_else(|| "rtmp://127.0.0.1:1935/live".into());
    let key = args.get(2).cloned().unwrap_or_else(|| "test".into());
    let secs: u64 = args.get(3).and_then(|s| s.parse().ok()).unwrap_or(10);
    let folder = args.get(4).cloned();
    let mut engine = Engine::new()?;
    let mut p = Project::new("Stream-Test");
    let pattern = p.add_node(NodeKind::TestPattern, None, [0.0, 0.0]);
    let tone = p.add_node(NodeKind::TestTone, None, [0.0, 0.0]);
    let stream = p.add_node(NodeKind::Stream, None, [0.0, 0.0]);
    {
        let s = &mut p.node_mut(stream).unwrap().settings.stream;
        s.service = StreamService::Custom;
        s.custom_server = server;
    }
    let mut shown = (pattern, tone);
    if compositing {
        let node = p.add_node(NodeKind::Compositing, None, [0.0, 0.0]);
        p.connect(pattern, node, Media::Video).unwrap();
        p.connect(tone, node, Media::Audio).unwrap();
        shown = (node, node);
    }
    if let Some(folder) = folder {
        let file = p.add_node(NodeKind::FileRecorder, Some("File"), [0.0, 0.0]);
        p.node_mut(file).unwrap().settings.file_recorder.folder = Some(folder);
        p.connect(shown.0, file, Media::Video).unwrap();
        p.connect(shown.1, file, Media::Audio).unwrap();
        // behind a compositing both take the compositing; otherwise the stream takes the file
        if !compositing {
            shown = (file, file);
        }
    }
    p.connect(shown.0, stream, Media::Video).unwrap();
    p.connect(shown.1, stream, Media::Audio).unwrap();
    let destination = mc_engine::stream_sink::destination(&p.node(stream).unwrap().settings.stream);
    mc_engine::credentials::set_stream_key(stream, &key, &destination);
    engine.apply(&p);
    std::thread::sleep(Duration::from_secs(1));
    engine.start_recording(&p)?;
    let counts = |engine: &Engine| engine.output(stream).map(|o| o.cadence.counts()).unwrap_or_default();
    let before = counts(&engine);
    for _ in 0..secs {
        std::thread::sleep(Duration::from_secs(1));
        println!("{:?}", engine.stream_status(stream));
    }
    let after = counts(&engine);
    if after.0 > before.0 {
        println!("of the pictures the stream shows, while streaming: {} shown, {} shown twice, {} left out, {} too late", after.0 - before.0, after.1 - before.1, after.2 - before.2, after.3 - before.3);
    }
    let (results, errors) = engine.stop_recording();
    for r in results {
        println!("{} ({:.2} s, {} dropped)", r.path.display(), r.duration, r.dropped_frames);
    }
    println!("Fehler: {errors:?}");
    mc_engine::credentials::set_stream_key(stream, "", "");
    Ok(())
}
