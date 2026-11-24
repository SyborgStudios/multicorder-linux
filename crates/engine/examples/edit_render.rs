//! Probelauf Schnitt: Dateien prüfen, Zeitleiste bauen (geteilt, Übergang, Titel), einzelne Bilder
//! als PNG und den Ton als WAV schreiben, Lese-Tempo messen.
//! `cargo run -p mc-engine --example edit_render --release -- out_dir file1.mp4 [file2.mp4]`

use mc_engine::compositor::{program_texture, readback};
use mc_engine::gpu::Gpu;
use mc_engine::timeline_audio::TimelineAudio;
use mc_engine::timeline_render::TimelineRenderer;
use mc_model::edit::*;
use mc_model::settings::TextOverlaySettings;
use std::collections::HashSet;
use std::path::PathBuf;
use std::time::Instant;

fn main() -> anyhow::Result<()> {
    gstreamer::init()?;
    let args: Vec<String> = std::env::args().collect();
    let out = PathBuf::from(&args[1]);
    std::fs::create_dir_all(&out)?;
    let mut tl = EditTimeline::default();
    for f in &args[2..] {
        let t0 = Instant::now();
        let item = mc_engine::media::probe(std::path::Path::new(f))?;
        println!(
            "{}: {}×{} {:.2} fps, Bild ab {:.3} s für {:.3} s, Ton ab {:.3} s für {:.3} s, {} Tonspur(en) {:?} ({} ms)",
            item.name, item.width, item.height, item.frame_rate, seconds(item.video_start), seconds(item.video_duration),
            seconds(item.audio_start), seconds(item.audio_duration), item.audio_tracks.len(),
            item.audio_tracks.iter().map(|a| a.name.clone()).collect::<Vec<_>>(), t0.elapsed().as_millis()
        );
        tl.append_take(&[item], uuid::Uuid::new_v4());
    }
    // In der Mitte des ersten Clips teilen und mit „Schieben“ überblenden; Titel darüber.
    let first = tl.clips.iter().find(|c| c.content.track_kind() == TrackKind::Video).unwrap().clone();
    let cut = tl.snap_to_frame(first.start + first.duration / 2);
    let right = tl.split(cut, &HashSet::new());
    let mut tr = ClipTransition::new(TransitionKind::Push, ticks(1.0));
    tr.direction = TransitionDirection::Left;
    tl.add_transition(tr, &right.iter().copied().collect());
    let title = TextOverlaySettings { title: "Multicorder".into(), subtitle: "Schnitt unter Linux".into(), ..Default::default() };
    tl.insert_overlay(ClipContent::Title(title), ticks(0.2), ticks(2.0), None);
    println!("Zeitleiste: {:.2} s, {} Clips, Schnitt bei {:.2} s", seconds(tl.duration()), tl.clips.len(), seconds(cut));

    let gpu = Gpu::new()?;
    let mut r = TimelineRenderer::new(gpu.clone());
    let (w, h) = tl.settings.size();
    let target = program_texture(&gpu, w, h);
    for (name, t) in [("start", ticks(0.5)), ("transition", cut), ("after", cut + ticks(0.8))] {
        r.render(&tl, t, &target);
        let px = readback(&gpu, &target);
        let f = std::fs::File::create(out.join(format!("{name}.png")))?;
        let mut enc = png::Encoder::new(f, w, h);
        enc.set_color(png::ColorType::Rgba);
        enc.set_depth(png::BitDepth::Eight);
        enc.write_header()?.write_image_data(&px)?;
    }
    // Fortlaufend rendern (wie beim Abspielen)
    let frames = (seconds(tl.duration()) * 30.0) as i64;
    let t0 = Instant::now();
    for i in 0..frames {
        r.render(&tl, i * 20, &target);
    }
    gpu.device.poll(wgpu::Maintain::Wait);
    let el = t0.elapsed().as_secs_f64();
    println!("{} Bilder in {:.2} s = {:.0} Bilder/s", frames, el, frames as f64 / el);
    // Sprünge
    let t0 = Instant::now();
    for k in 0..10 {
        let t = (tl.duration() * (k * 7 % 10)) / 10;
        r.render(&tl, t, &target);
    }
    gpu.device.poll(wgpu::Maintain::Wait);
    println!("10 Sprünge: {:.0} ms je Sprung", t0.elapsed().as_secs_f64() * 100.0);
    // Ton
    let mut audio = TimelineAudio::default();
    let n = (tl.duration() * 80) as usize;
    let t0 = Instant::now();
    let mut pcm = Vec::with_capacity(2 * n);
    let mut i = 0;
    while i < n {
        let k = 4800.min(n - i);
        pcm.extend(audio.mix(&tl, i as i64, k));
        i += k;
    }
    println!("Ton: {:.2} s in {} ms, Spitze {:.3}", n as f64 / 48000.0, t0.elapsed().as_millis(), pcm.iter().fold(0f32, |m, v| m.max(v.abs())));
    let mut wav = Vec::new();
    let bytes = (pcm.len() * 2) as u32;
    wav.extend(b"RIFF");
    wav.extend((36 + bytes).to_le_bytes());
    wav.extend(b"WAVEfmt ");
    wav.extend(16u32.to_le_bytes());
    wav.extend(1u16.to_le_bytes());
    wav.extend(2u16.to_le_bytes());
    wav.extend(48000u32.to_le_bytes());
    wav.extend((48000u32 * 4).to_le_bytes());
    wav.extend(4u16.to_le_bytes());
    wav.extend(16u16.to_le_bytes());
    wav.extend(b"data");
    wav.extend(bytes.to_le_bytes());
    for v in pcm {
        wav.extend(((v.clamp(-1.0, 1.0) * 32767.0) as i16).to_le_bytes());
    }
    std::fs::write(out.join("audio.wav"), wav)?;
    println!("→ {}", out.display());
    drop(audio);
    eprintln!("Ton-Leser geschlossen");
    drop(r);
    eprintln!("Renderer geschlossen");
    drop(target);
    gpu.device.poll(wgpu::Maintain::Wait);
    eprintln!("GPU fertig");
    Ok(())
}
