//! Eine Datei prüfen wie der Schnitt (Länge aus den Fragmenten bei unseren Aufnahmen).
fn main() -> anyhow::Result<()> {
    gstreamer::init()?;
    for f in std::env::args().skip(1) {
        let p = std::path::Path::new(&f);
        let i = mc_engine::media::probe(p)?;
        println!("{}: Bild {:.3}+{:.3} s, Ton {:.3}+{:.3} s, Fragmente {:?}", i.name, mc_model::edit::seconds(i.video_start), mc_model::edit::seconds(i.video_duration), mc_model::edit::seconds(i.audio_start), mc_model::edit::seconds(i.audio_duration), mc_engine::media::fragment_ends(p));
    }
    Ok(())
}
