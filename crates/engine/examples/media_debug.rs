//! Diagnose: Vorschaubilder und Wellenform einer Datei.
fn main() -> anyhow::Result<()> {
    gstreamer::init()?;
    let f = std::env::args().nth(1).unwrap();
    let p = std::path::Path::new(&f);
    let t0 = std::time::Instant::now();
    match mc_engine::media::thumbnails(p, &[0.5, 1.5, 2.5], 72) {
        Ok(v) => println!("Vorschaubilder: {} ({:?}) in {} ms", v.len(), v.iter().map(|x| (x.0, x.1, x.2)).collect::<Vec<_>>(), t0.elapsed().as_millis()),
        Err(e) => println!("Vorschaubilder: Fehler {e:#}"),
    }
    let t0 = std::time::Instant::now();
    match mc_engine::media::waveform(p, 0) {
        Ok(w) => println!("Wellenform: {} Werte, Spitze {:.3} in {} ms", w.len(), w.iter().fold(0f32, |m, v| m.max(*v)), t0.elapsed().as_millis()),
        Err(e) => println!("Wellenform: Fehler {e:#}"),
    }
    Ok(())
}
