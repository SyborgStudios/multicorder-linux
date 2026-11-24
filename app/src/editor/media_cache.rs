//! Vorschaubilder und Wellenformen der Medien (Mac: `Editor/Render/MediaPreviews.swift`),
//! im Hintergrund erzeugt und als egui-Texturen gehalten.

use eframe::egui;
use mc_model::edit::{seconds, EditTimeline, MediaItem, MediaKind};
use mc_model::Uuid;
use parking_lot::Mutex;
use std::collections::{HashMap, HashSet};
use std::path::PathBuf;
use std::sync::Arc;

/// Höhe der Filmstreifen-Bilder (Pixel).
const THUMB_HEIGHT: u32 = 72;

#[derive(Default)]
struct Results {
    /// Medium → (Zeit in der Datei, Bild)
    thumbs: HashMap<Uuid, Vec<(f64, egui::ColorImage)>>,
    waves: HashMap<(Uuid, i32), Vec<f32>>,
}

#[derive(Default)]
pub struct MediaCache {
    requested: HashSet<Uuid>,
    results: Arc<Mutex<Results>>,
    textures: HashMap<Uuid, Vec<(f64, egui::TextureHandle)>>,
    pub waves: HashMap<(Uuid, i32), Arc<Vec<f32>>>,
}

impl MediaCache {
    /// Für neue Medien Vorschaubilder und Wellenformen anstoßen; fertige übernehmen.
    pub fn request(&mut self, tl: &EditTimeline, ctx: &egui::Context) {
        for item in &tl.media {
            if self.requested.insert(item.id) {
                let item = item.clone();
                let results = self.results.clone();
                let ctx = ctx.clone();
                std::thread::Builder::new()
                    .name("previews".into())
                    .spawn(move || {
                        make(&item, &results);
                        ctx.request_repaint();
                    })
                    .ok();
            }
        }
        let mut r = self.results.lock();
        for (id, imgs) in r.thumbs.drain() {
            let handles = imgs.into_iter().enumerate().map(|(i, (t, img))| (t, ctx.load_texture(format!("thumb-{id}-{i}"), img, egui::TextureOptions::LINEAR))).collect();
            self.textures.insert(id, handles);
        }
        for (k, w) in r.waves.drain() {
            self.waves.insert(k, Arc::new(w));
        }
    }

    /// Das Vorschaubild, das `t` (Sekunden in der Datei) am nächsten liegt.
    pub fn thumb(&self, media: Uuid, t: f64) -> Option<&egui::TextureHandle> {
        let list = self.textures.get(&media)?;
        list.iter().min_by(|a, b| (a.0 - t).abs().total_cmp(&(b.0 - t).abs())).map(|(_, h)| h)
    }

    /// Das erste Bild (für die Bibliothek).
    pub fn poster(&self, media: Uuid) -> Option<&egui::TextureHandle> {
        self.textures.get(&media).and_then(|l| l.first()).map(|(_, h)| h)
    }

    /// Neu erzeugen (nach „Suchen“).
    #[allow(dead_code)]
    pub fn invalidate(&mut self, media: Uuid) {
        self.requested.remove(&media);
        self.textures.remove(&media);
        self.waves.retain(|(m, _), _| *m != media);
    }
}

fn make(item: &MediaItem, results: &Arc<Mutex<Results>>) {
    let path = PathBuf::from(&item.path);
    match item.kind {
        MediaKind::Image => {
            if let Ok(img) = image::open(&path) {
                let small = img.thumbnail(THUMB_HEIGHT * 4, THUMB_HEIGHT).to_rgba8();
                let ci = egui::ColorImage::from_rgba_unmultiplied([small.width() as usize, small.height() as usize], small.as_raw());
                results.lock().thumbs.insert(item.id, vec![(0.0, ci)]);
            }
        }
        MediaKind::Movie | MediaKind::Audio => {
            if item.has_video() {
                // Etwa ein Bild je 2 s, höchstens 120
                let start = seconds(item.video_start);
                let dur = seconds(item.video_duration);
                let n = ((dur / 2.0).ceil() as usize).clamp(1, 120);
                let times: Vec<f64> = (0..n).map(|i| start + dur * (i as f64 + 0.5) / n as f64).collect();
                if let Ok(list) = mc_engine::media::thumbnails(&path, &times, THUMB_HEIGHT) {
                    let imgs = list.into_iter().map(|(t, w, h, px)| (t, egui::ColorImage::from_rgba_unmultiplied([w as usize, h as usize], &px))).collect();
                    results.lock().thumbs.insert(item.id, imgs);
                }
            }
            for (i, a) in item.audio_tracks.iter().enumerate() {
                if let Ok(w) = mc_engine::media::waveform(&path, i) {
                    results.lock().waves.insert((item.id, a.track_id), w);
                }
            }
        }
    }
}
