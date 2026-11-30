//! Writes a trial project (a test picture each into N file outputs, one test tone into all) as
//! the app's working copy – to measure the app itself with a fixed setup and no camera: start it
//! with `XDG_DATA_HOME=<folder>` (and `MULTICORDER_RECORDINGS`, so it asks for no folder).
//! `cargo run -p mc-engine --example seed_project --release -- <folder> [outputs] [camera]`
//! `camera`: a virtual camera output with the tone as its sound, next to the files.

use mc_model::{Media, NodeKind, Project};

fn main() -> anyhow::Result<()> {
    // (the names the nodes get by themselves are English ones, whatever the desktop speaks)
    mc_model::i18n::set_lang(mc_model::i18n::Lang::En);
    let dir = std::path::PathBuf::from(std::env::args().nth(1).ok_or_else(|| anyhow::anyhow!("usage: seed_project folder [outputs] [camera]"))?);
    let outputs: usize = std::env::args().nth(2).and_then(|s| s.parse().ok()).unwrap_or(1);
    let mut p = Project::new("Measuring");
    let connect = |p: &mut Project, from, to, media| p.connect(from, to, media).map(|_| ()).map_err(|e| anyhow::anyhow!("{e:?}"));
    let tone = p.add_node(NodeKind::TestTone, None, [80.0, 40.0]);
    for i in 0..outputs {
        let y = 160.0 + 260.0 * i as f64;
        let pattern = p.add_node(NodeKind::TestPattern, None, [80.0, y]);
        let file = p.add_node(NodeKind::FileRecorder, Some(&format!("File {}", i + 1)), [520.0, y]);
        connect(&mut p, pattern, file, Media::Video)?;
        connect(&mut p, tone, file, Media::Audio)?;
    }
    if std::env::args().any(|a| a == "camera") {
        let y = 160.0 + 260.0 * outputs as f64;
        let pattern = p.add_node(NodeKind::TestPattern, None, [80.0, y]);
        let camera = p.add_node(NodeKind::VirtualCamera, None, [520.0, y]);
        connect(&mut p, pattern, camera, Media::Video)?;
        connect(&mut p, tone, camera, Media::Audio)?;
    }
    let folder = dir.join("multicorder").join("Projects");
    std::fs::create_dir_all(&folder)?;
    let file = folder.join("Current.multicorder");
    std::fs::write(&file, p.to_json())?;
    println!("{}", file.display());
    Ok(())
}
