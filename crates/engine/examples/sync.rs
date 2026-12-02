//! Measure picture against sound in recordings of the test signals (flash and beep every
//! second): `cargo run -p mc-engine --example sync --release -- file.mp4 [more files]`
//! With `events` as the first word, every flash and beep is listed instead, in seconds of the
//! file – one line per series: `events Bildschirm: 0.933 1.933 …` (the names as in
//! `sync_check::Offset`) – to compare files that ran on one clock.
fn main() -> anyhow::Result<()> {
    gstreamer::init()?;
    let listing = std::env::args().nth(1).as_deref() == Some("events");
    for f in std::env::args().skip(if listing { 2 } else { 1 }) {
        println!("{f}");
        if listing {
            match mc_engine::sync_check::events(std::path::Path::new(&f)) {
                Ok(series) => {
                    for (name, times) in series {
                        println!("events {name}: {}", times.iter().map(|t| format!("{t:.3}")).collect::<Vec<_>>().join(" "));
                    }
                }
                Err(e) => println!("  {e:#}"),
            }
            continue;
        }
        match mc_engine::sync_check::run(std::path::Path::new(&f)) {
            Ok(text) => print!("{text}"),
            Err(e) => println!("  {e:#}"),
        }
    }
    Ok(())
}
