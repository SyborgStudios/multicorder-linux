//! Probelauf Untertitel: Datei als Aufnahme einlegen, transkribieren, SRT ausgeben.
//! `cargo run -p mc-engine --example transcribe --release -- file.mp4 [de]`
use std::sync::Arc;
fn main() -> anyhow::Result<()> {
    gstreamer::init()?;
    let f = std::env::args().nth(1).unwrap();
    let lang = std::env::args().nth(2).unwrap_or_else(|| "de".into());
    let mut tl = mc_model::edit::EditTimeline::default();
    tl.append_take(&[mc_engine::media::probe(std::path::Path::new(&f))?], uuid::Uuid::new_v4());
    let progress = Arc::new(mc_engine::transcription::TranscriptionProgress::default());
    let p = progress.clone();
    std::thread::spawn(move || loop {
        let (ph, f) = p.get();
        eprint!("\r{ph:?} {:.0} %   ", f * 100.0);
        std::thread::sleep(std::time::Duration::from_millis(500));
    });
    let t0 = std::time::Instant::now();
    let words = mc_engine::transcription::words(&tl, &lang, progress)?;
    eprintln!();
    println!("{} Wörter in {:.1} s", words.len(), t0.elapsed().as_secs_f64());
    let cues = mc_model::captions::cues(&words, 42);
    print!("{}", mc_model::captions::subrip(&cues));
    Ok(())
}
