//! Measure picture against sound in recordings of the test signals (flash and beep every
//! second): `cargo run -p mc-engine --example sync --release -- file.mp4 [more files]`
fn main() -> anyhow::Result<()> {
    gstreamer::init()?;
    for f in std::env::args().skip(1) {
        println!("{f}");
        match mc_engine::sync_check::run(std::path::Path::new(&f)) {
            Ok(text) => print!("{text}"),
            Err(e) => println!("  {e:#}"),
        }
    }
    Ok(())
}
