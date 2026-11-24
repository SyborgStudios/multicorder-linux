//! Ein Bild des Schnitts (Mac: `Editor/Render/TimelineFrameRenderer.swift`): die Anordnung der
//! Szene über die Videospuren, jeder Clip mit Effekten, Blenden und Übergängen, darüber Text und
//! Logos. Leser, Standbilder und Titel bleiben zwischen den Bildern erhalten.

use crate::animation::{interpolate, layers_of};
use crate::bg::Background;
use crate::compositor::{program_texture, Clear, Compositor, DrawLayer, Paint};
use crate::effects::FxPipeline;
use crate::gpu::{Gpu, FORMAT};
use crate::media::{load_image, upload_rgba, VideoReader};
use crate::overlay_image;
use crate::video_hub::Frame;
use mc_model::composition::{ContentMode, Rect};
use mc_model::edit::{seconds, ClipContent, EditClip, EditTime, EditTimeline, MediaItem, TransitionKind, TrackKind};
use mc_model::settings::Rgb;
use std::collections::{HashMap, HashSet};
use std::path::Path;
use std::sync::Arc;
use uuid::Uuid;

/// Was eine Spur zu einer Zeit zeigt.
enum TrackImage {
    Single((DrawLayer, Paint)),
    Transition { a: Option<(DrawLayer, Paint)>, b: Option<(DrawLayer, Paint)>, kind: TransitionKind, dir: u32, progress: f64, area: Rect },
}

pub struct TimelineRenderer {
    gpu: Arc<Gpu>,
    compositor: Compositor,
    fx: FxPipeline,
    background: Option<Background>,
    video: HashMap<Uuid, Vec<VideoReader>>,
    failed: HashSet<Uuid>,
    images: HashMap<Uuid, Option<Arc<wgpu::Texture>>>,
    overlays: HashMap<Uuid, (String, (u32, u32), Option<(Arc<wgpu::Texture>, [f32; 4])>)>,
    /// Zwischenbilder dieses Bildes (Effekte), nach Größe wiederverwendet
    temps: Vec<Arc<wgpu::Texture>>,
    temp_next: usize,
    /// Zwei ganze Bilder für Übergänge
    pair: Option<((u32, u32), wgpu::Texture, wgpu::Texture)>,
    tr_pipeline: wgpu::RenderPipeline,
    tr_layout: wgpu::BindGroupLayout,
    tr_sampler: wgpu::Sampler,
}

impl TimelineRenderer {
    pub fn new(gpu: Arc<Gpu>) -> TimelineRenderer {
        let d = &gpu.device;
        let shader = d.create_shader_module(wgpu::ShaderModuleDescriptor { label: Some("transition"), source: wgpu::ShaderSource::Wgsl(include_str!("transition.wgsl").into()) });
        let tex = |binding| wgpu::BindGroupLayoutEntry {
            binding,
            visibility: wgpu::ShaderStages::FRAGMENT,
            ty: wgpu::BindingType::Texture { sample_type: wgpu::TextureSampleType::Float { filterable: true }, view_dimension: wgpu::TextureViewDimension::D2, multisampled: false },
            count: None,
        };
        let tr_layout = d.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("transition"),
            entries: &[
                wgpu::BindGroupLayoutEntry { binding: 0, visibility: wgpu::ShaderStages::FRAGMENT, ty: wgpu::BindingType::Buffer { ty: wgpu::BufferBindingType::Uniform, has_dynamic_offset: false, min_binding_size: None }, count: None },
                tex(1),
                tex(2),
                wgpu::BindGroupLayoutEntry { binding: 3, visibility: wgpu::ShaderStages::FRAGMENT, ty: wgpu::BindingType::Sampler(wgpu::SamplerBindingType::Filtering), count: None },
            ],
        });
        let pl = d.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor { label: None, bind_group_layouts: &[&tr_layout], push_constant_ranges: &[] });
        let tr_pipeline = d.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: Some("transition"),
            layout: Some(&pl),
            vertex: wgpu::VertexState { module: &shader, entry_point: Some("vs"), buffers: &[], compilation_options: Default::default() },
            fragment: Some(wgpu::FragmentState {
                module: &shader,
                entry_point: Some("fs"),
                targets: &[Some(wgpu::ColorTargetState { format: FORMAT, blend: Some(wgpu::BlendState::PREMULTIPLIED_ALPHA_BLENDING), write_mask: wgpu::ColorWrites::ALL })],
                compilation_options: Default::default(),
            }),
            primitive: Default::default(),
            depth_stencil: None,
            multisample: Default::default(),
            multiview: None,
            cache: None,
        });
        let tr_sampler = d.create_sampler(&wgpu::SamplerDescriptor {
            mag_filter: wgpu::FilterMode::Linear,
            min_filter: wgpu::FilterMode::Linear,
            address_mode_u: wgpu::AddressMode::ClampToEdge,
            address_mode_v: wgpu::AddressMode::ClampToEdge,
            ..Default::default()
        });
        TimelineRenderer {
            compositor: Compositor::new(&gpu),
            fx: FxPipeline::new(&gpu),
            background: None,
            video: HashMap::new(),
            failed: HashSet::new(),
            images: HashMap::new(),
            overlays: HashMap::new(),
            temps: Vec::new(),
            temp_next: 0,
            pair: None,
            tr_pipeline,
            tr_layout,
            tr_sampler,
            gpu,
        }
    }

    /// Leser für Dateien, die nicht mehr im Schnitt sind, schließen.
    pub fn forget_unused(&mut self, tl: &EditTimeline) {
        let used: HashSet<Uuid> = tl.media.iter().map(|m| m.id).collect();
        self.video.retain(|id, _| used.contains(id));
        self.images.retain(|id, _| used.contains(id));
        self.failed.clear();
    }

    /// Datei neu laden (nach „Suchen“).
    pub fn invalidate(&mut self, media: Uuid) {
        self.video.remove(&media);
        self.images.remove(&media);
        self.failed.remove(&media);
    }

    fn temp(&mut self, w: u32, h: u32) -> Arc<wgpu::Texture> {
        while self.temp_next < self.temps.len() {
            let t = self.temps[self.temp_next].clone();
            self.temp_next += 1;
            if t.size().width == w && t.size().height == h {
                return t;
            }
        }
        let t = Arc::new(program_texture(&self.gpu, w, h));
        self.temps.push(t.clone());
        self.temp_next = self.temps.len();
        t
    }

    fn video_frame(&mut self, item: &MediaItem, t: f64, used: &mut HashSet<(Uuid, usize)>) -> Option<Arc<wgpu::Texture>> {
        if self.failed.contains(&item.id) {
            return None;
        }
        let readers = self.video.entry(item.id).or_default();
        // Der Leser, der gerade kurz vor `t` steht, macht einfach weiter; sonst der nächste freie.
        let free: Vec<usize> = (0..readers.len()).filter(|i| !used.contains(&(item.id, *i))).collect();
        let pick = free
            .iter()
            .copied()
            .filter(|i| {
                let p = readers[*i].position;
                t >= p - 0.001 && t - p < 1.5
            })
            .min_by(|a, b| (t - readers[*a].position).total_cmp(&(t - readers[*b].position)))
            .or_else(|| if readers.len() < 4 { None } else { free.first().copied() });
        let index = match pick {
            Some(i) => i,
            None => match VideoReader::open(Path::new(&item.path)) {
                Ok(r) => {
                    readers.push(r);
                    readers.len() - 1
                }
                Err(e) => {
                    eprintln!("Schnitt: {} lässt sich nicht öffnen: {e:#}", item.path);
                    self.failed.insert(item.id);
                    return None;
                }
            },
        };
        used.insert((item.id, index));
        readers[index].frame_at(&self.gpu, t)
    }

    fn image(&mut self, item: &MediaItem) -> Option<Arc<wgpu::Texture>> {
        let gpu = self.gpu.clone();
        self.images.entry(item.id).or_insert_with(|| load_image(&gpu, Path::new(&item.path)).ok()).clone()
    }

    fn overlay(&mut self, clip: &EditClip, w: u32, h: u32) -> Option<(Arc<wgpu::Texture>, [f32; 4])> {
        let key = serde_json::to_string(&clip.content).unwrap_or_default();
        let fresh = self.overlays.get(&clip.id).is_some_and(|(k, s, _)| *k == key && *s == (w, h));
        if !fresh {
            let (img, position) = match &clip.content {
                ClipContent::Title(s) => (overlay_image::text_block(s, w, h), s.position),
                ClipContent::Logo(s) => (overlay_image::logo(s, w, h), s.position),
                _ => return None,
            };
            let made = img.map(|i| {
                let rect = overlay_image::place(position, i.width, i.height, w, h);
                (Arc::new(upload_rgba(&self.gpu, i.width, i.height, &i.pixels)), rect)
            });
            self.overlays.insert(clip.id, (key, (w, h), made));
        }
        self.overlays.get(&clip.id).and_then(|(_, _, o)| o.clone())
    }

    /// Bild und Ebene eines Clips. Außerhalb des Clips (im Übergang) zeigt sich das Material
    /// hinter dem Schnitt bzw. das letzte/erste Bild, wo keins mehr ist.
    fn clip_paint(&mut self, tl: &EditTimeline, clip: &EditClip, placement: Option<&DrawLayer>, t: EditTime, size: (u32, u32), used: &mut HashSet<(Uuid, usize)>) -> Option<(DrawLayer, Paint)> {
        if !clip.is_enabled {
            return None;
        }
        let inside = clip.contains(t);
        let fade = if inside { fade_opacity(clip, t) } else { 1.0 };
        let full = DrawLayer { frame: Rect::UNIT, crop: Rect::UNIT, content_mode: ContentMode::Fit, corner_radius: 0.0, opacity: 1.0 };
        let mut layer = placement.cloned().unwrap_or(full);
        layer.opacity *= fade;
        let picture = match &clip.content {
            ClipContent::Video { media } => {
                let item = tl.media(*media)?.clone();
                let (lo, hi) = tl.source_limits(clip)?;
                let frame = tl.settings.frame_ticks();
                let src = (clip.source_start + (t - clip.start)).clamp(lo, (hi - frame).max(lo));
                self.video_frame(&item, seconds(src), used)?
            }
            ClipContent::Image { media } => {
                let item = tl.media(*media)?.clone();
                self.image(&item)?
            }
            ClipContent::Title(_) | ClipContent::Logo(_) => {
                let (tex, rect) = self.overlay(clip, size.0, size.1)?;
                let opacity = if let ClipContent::Logo(s) = &clip.content { s.opacity } else { 1.0 };
                let l = DrawLayer { frame: Rect::new(rect[0] as f64, rect[1] as f64, rect[2] as f64, rect[3] as f64), crop: Rect::UNIT, content_mode: ContentMode::Fill, corner_radius: 0.0, opacity: fade * opacity };
                return Some((l, Paint::Overlay(Frame { texture: tex, time: 0.0, mirrored: false, sequence: 0 })));
            }
            ClipContent::Audio { .. } => return None,
        };
        let picture = self.apply_effects(clip, picture);
        Some((layer, Paint::Picture(Frame { texture: picture, time: 0.0, mirrored: clip.effects.mirror, sequence: 0 })))
    }

    /// Hintergrund und Filter wie die Live-Effekte (Spiegeln macht der Compositor).
    fn apply_effects(&mut self, clip: &EditClip, picture: Arc<wgpu::Texture>) -> Arc<wgpu::Texture> {
        let (w, h) = (picture.size().width, picture.size().height);
        let mut result = picture;
        if let Some(b) = clip.effects.background.as_ref().filter(|b| !b.bypass) {
            if self.background.is_none() {
                self.background = Background::new(&self.gpu).ok();
            }
            let target = self.temp(w, h);
            if let Some(bg) = self.background.as_mut() {
                let frame = Frame { texture: result.clone(), time: 0.0, mirrored: false, sequence: 0 };
                if bg.process(&self.gpu, &frame, b, &target).is_ok() {
                    result = target;
                }
            }
        }
        if let Some(f) = clip.effects.filter.as_ref().filter(|f| !f.bypass) {
            let target = self.temp(w, h);
            self.fx.filter(&self.gpu, &result, f, &target);
            result = target;
        }
        result
    }

    /// Was eine Spur zeigt: ein Clip, oder zwei im Übergang.
    fn track_image(&mut self, tl: &EditTimeline, track: Uuid, overlays: bool, placement: Option<&DrawLayer>, t: EditTime, size: (u32, u32), used: &mut HashSet<(Uuid, usize)>) -> Option<TrackImage> {
        let clips: Vec<EditClip> = tl.clips_on(track).into_iter().filter(|c| c.content.is_overlay() == overlays).cloned().collect();
        let clip = clips.iter().find(|c| c.contains(t))?.clone();
        let pair = if let (Some(tr), Some(prev)) = (clip.transition.filter(|tr| tr.duration > 0 && t < clip.start + tr.duration / 2), clips.iter().rev().find(|c| c.end() == clip.start)) {
            Some((prev.clone(), clip.clone(), tr))
        } else if let Some(next) = clips.iter().find(|c| c.start == clip.end()) {
            next.transition.filter(|tr| tr.duration > 0 && t >= next.start - tr.duration / 2).map(|tr| (clip.clone(), next.clone(), tr))
        } else {
            None
        };
        match pair {
            Some((out, inc, tr)) => {
                let progress = (t - (inc.start - tr.duration / 2)) as f64 / tr.duration as f64;
                let a = self.clip_paint(tl, &out, placement, t, size, used);
                let b = self.clip_paint(tl, &inc, placement, t, size, used);
                let area = placement.map(|p| p.frame).unwrap_or(Rect::UNIT);
                let dir = match tr.direction {
                    mc_model::edit::TransitionDirection::Left => 0,
                    mc_model::edit::TransitionDirection::Right => 1,
                    mc_model::edit::TransitionDirection::Up => 2,
                    mc_model::edit::TransitionDirection::Down => 3,
                };
                Some(TrackImage::Transition { a, b, kind: tr.kind, dir, progress, area })
            }
            None => self.clip_paint(tl, &clip, placement, t, size, used).map(TrackImage::Single),
        }
    }

    /// Ein Bild des Schnitts bei `t` in `target`.
    pub fn render(&mut self, tl: &EditTimeline, t: EditTime, target: &wgpu::Texture) {
        let size = (target.size().width, target.size().height);
        self.temp_next = 0;
        let mut used = HashSet::new();
        // Anordnung: die der Szene, auf dem Weg von der vorigen, solange sie sich bewegt.
        let index = tl.scene_index(t);
        let current = index.map(|i| tl.scenes[i].layout.clone()).unwrap_or_else(|| tl.stacked_layout());
        let mut layers: Vec<(Uuid, DrawLayer)> = layers_of(&current.layers);
        let mut background = current.background;
        if let Some(i) = index.filter(|i| *i > 0) {
            let cue = &tl.scenes[i];
            let duration = cue.layout.transition_duration;
            let elapsed = seconds(t - cue.time);
            if duration > 0.01 && elapsed < duration {
                let prev = &tl.scenes[i - 1].layout;
                let p = elapsed / duration;
                layers = interpolate(&prev.layers, &current.layers, p);
                let e = mc_model::composition::ease_in_out_cubic(p);
                let mix = |a: f64, b: f64| a + (b - a) * e;
                background = Rgb::new(mix(prev.background.red, current.background.red), mix(prev.background.green, current.background.green), mix(prev.background.blue, current.background.blue));
            }
        }
        // Eine Spur, die die Anordnung noch nicht kennt, liegt über dem ganzen Bild.
        for l in tl.stacked_layout().layers {
            if !layers.iter().any(|(id, _)| *id == l.source_id) {
                layers.push((l.source_id, DrawLayer { frame: l.frame, crop: l.crop, content_mode: l.effective_content_mode(), corner_radius: 0.0, opacity: 1.0 }));
            }
        }
        let mut images = Vec::new();
        for (track, layer) in &layers {
            if tl.track(*track).is_none_or(|x| x.is_off || x.kind != TrackKind::Video) || layer.opacity <= 0.001 {
                continue;
            }
            if let Some(img) = self.track_image(tl, *track, false, Some(layer), t, size, &mut used) {
                images.push(img);
            }
        }
        let tracks: Vec<Uuid> = tl.video_tracks().iter().filter(|x| !x.is_off).map(|x| x.id).collect();
        for track in tracks {
            if let Some(img) = self.track_image(tl, track, true, None, t, size, &mut used) {
                images.push(img);
            }
        }
        // Zeichnen: einfache Ebenen gesammelt, Übergänge über zwei Zwischenbilder.
        let mut clear = Clear::Color(background);
        let mut batch: Vec<(DrawLayer, Paint)> = Vec::new();
        for img in images {
            match img {
                TrackImage::Single(l) => batch.push(l),
                TrackImage::Transition { a, b, kind, dir, progress, area } => {
                    self.compositor.render_paint(&self.gpu, target, clear, &batch);
                    batch.clear();
                    clear = Clear::Keep;
                    self.transition(target, a, b, kind, dir, progress, area);
                }
            }
        }
        self.compositor.render_paint(&self.gpu, target, clear, &batch);
    }

    #[allow(clippy::too_many_arguments)]
    fn transition(&mut self, target: &wgpu::Texture, a: Option<(DrawLayer, Paint)>, b: Option<(DrawLayer, Paint)>, kind: TransitionKind, dir: u32, progress: f64, area: Rect) {
        let size = (target.size().width, target.size().height);
        if self.pair.as_ref().is_none_or(|p| p.0 != size) {
            self.pair = Some((size, program_texture(&self.gpu, size.0, size.1), program_texture(&self.gpu, size.0, size.1)));
        }
        let (_, ta, tb) = self.pair.as_ref().unwrap();
        self.compositor.render_paint(&self.gpu, ta, Clear::Transparent, &a.into_iter().collect::<Vec<_>>());
        self.compositor.render_paint(&self.gpu, tb, Clear::Transparent, &b.into_iter().collect::<Vec<_>>());
        let k = match kind {
            TransitionKind::Dissolve => 0.0,
            TransitionKind::DipToBlack => 1.0,
            TransitionKind::DipToWhite => 2.0,
            TransitionKind::Wipe => 3.0,
            TransitionKind::Push => 4.0,
            TransitionKind::Slide => 5.0,
            TransitionKind::Zoom => 6.0,
            TransitionKind::Blur => 7.0,
        };
        let solid = if kind == TransitionKind::DipToWhite { 1.0 } else { 0.0 };
        let p = progress.clamp(0.0, 1.0);
        let u: [f32; 16] = [
            area.x as f32, area.y as f32, area.w as f32, area.h as f32,
            solid, solid, solid, 1.0,
            size.0 as f32, size.1 as f32, p as f32, mc_model::composition::ease_in_out_cubic(p) as f32,
            k, dir as f32, 0.0, 0.0,
        ];
        let bytes: Vec<u8> = u.iter().flat_map(|f| f.to_le_bytes()).collect();
        use wgpu::util::DeviceExt;
        let ub = self.gpu.device.create_buffer_init(&wgpu::util::BufferInitDescriptor { label: Some("transition"), contents: &bytes, usage: wgpu::BufferUsages::UNIFORM });
        let (va, vb, vt) = (ta.create_view(&Default::default()), tb.create_view(&Default::default()), target.create_view(&Default::default()));
        let bg = self.gpu.device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: None,
            layout: &self.tr_layout,
            entries: &[
                wgpu::BindGroupEntry { binding: 0, resource: ub.as_entire_binding() },
                wgpu::BindGroupEntry { binding: 1, resource: wgpu::BindingResource::TextureView(&va) },
                wgpu::BindGroupEntry { binding: 2, resource: wgpu::BindingResource::TextureView(&vb) },
                wgpu::BindGroupEntry { binding: 3, resource: wgpu::BindingResource::Sampler(&self.tr_sampler) },
            ],
        });
        let mut enc = self.gpu.device.create_command_encoder(&Default::default());
        {
            let mut pass = enc.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some("transition"),
                color_attachments: &[Some(wgpu::RenderPassColorAttachment { view: &vt, resolve_target: None, ops: wgpu::Operations { load: wgpu::LoadOp::Load, store: wgpu::StoreOp::Store } })],
                depth_stencil_attachment: None,
                timestamp_writes: None,
                occlusion_query_set: None,
            });
            pass.set_pipeline(&self.tr_pipeline);
            pass.set_bind_group(0, &bg, &[]);
            pass.draw(0..3, 0..1);
        }
        self.gpu.queue.submit([enc.finish()]);
    }
}

/// Deckkraft durch Ein- und Ausblenden.
pub fn fade_opacity(clip: &EditClip, t: EditTime) -> f64 {
    let mut o: f64 = 1.0;
    if clip.fade_in > 0 && t < clip.start + clip.fade_in {
        o = o.min((t - clip.start) as f64 / clip.fade_in as f64);
    }
    if clip.fade_out > 0 && t > clip.end() - clip.fade_out {
        o = o.min((clip.end() - t) as f64 / clip.fade_out as f64);
    }
    o.clamp(0.0, 1.0)
}
