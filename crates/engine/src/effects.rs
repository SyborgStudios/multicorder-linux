//! Videoeffekte als eigene Laufzeiten (Mac: `Engine/Video/VideoEffect.swift`): warten auf neue
//! Bilder ihres Eingangs, rendern auf der GPU und veröffentlichen unter ihrer eigenen ID.
//! Ausgeschaltet läuft das Bild unverändert durch; Overlays blenden in 0,35 s ein und aus.

use crate::compositor::program_texture;
use crate::gpu::{Gpu, FORMAT};
use crate::overlay_image::{self, Rgba};
use crate::video_hub::{Frame, VideoHubs};
use mc_model::settings::{FilterLook, NodeSettings};
use mc_model::NodeKind;
use parking_lot::Mutex;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::time::Duration;
use uuid::Uuid;

#[derive(Clone, Debug)]
pub struct EffectConfig {
    pub kind: NodeKind,
    pub settings: NodeSettings,
    pub bypassed: bool,
    pub input: Option<Uuid>,
}

/// Parameter eines Looks (Mac: `FilterLooks.swift`).
struct Look {
    curve: [f32; 5],
    saturation: f32,
    vibrance: f32,
    warm: f32,
    vignette: f32,
    mono: bool,
    crisp: bool,
}

fn look(l: FilterLook) -> Look {
    let base = Look { curve: [0.0, 0.25, 0.5, 0.75, 1.0], saturation: 1.0, vibrance: 0.0, warm: 0.0, vignette: 0.0, mono: false, crisp: false };
    let vivid = Look { curve: [0.0, 0.22, 0.5, 0.79, 1.0], saturation: 1.12, vibrance: 0.45, ..base };
    let dramatic = Look { curve: [0.0, 0.18, 0.47, 0.8, 0.97], saturation: 0.82, vignette: 0.6, ..base };
    match l {
        FilterLook::Vivid => vivid,
        FilterLook::VividWarm => Look { warm: 0.08, ..vivid },
        FilterLook::VividCool => Look { warm: -0.08, ..vivid },
        FilterLook::Dramatic => dramatic,
        FilterLook::DramaticWarm => Look { warm: 0.09, ..dramatic },
        FilterLook::DramaticCool => Look { warm: -0.09, ..dramatic },
        FilterLook::Golden => Look { curve: [0.04, 0.3, 0.58, 0.83, 1.0], saturation: 1.06, vibrance: 0.3, warm: 0.14, vignette: 0.25, ..base },
        FilterLook::Crisp => Look { curve: [0.0, 0.2, 0.51, 0.82, 1.0], saturation: 1.15, crisp: true, ..base },
        FilterLook::Soft => Look { curve: [0.05, 0.29, 0.53, 0.78, 0.98], saturation: 0.95, ..base },
        FilterLook::Faded => Look { curve: [0.13, 0.31, 0.52, 0.75, 0.94], saturation: 0.72, warm: 0.02, ..base },
        FilterLook::Vintage => Look { curve: [0.06, 0.28, 0.52, 0.76, 0.95], saturation: 0.85, warm: 0.06, vignette: 0.5, ..base },
        FilterLook::Chrome => Look { curve: [0.0, 0.2, 0.5, 0.8, 1.0], saturation: 1.25, ..base },
        FilterLook::Mono => Look { mono: true, ..base },
        FilterLook::Silvertone => Look { curve: [0.05, 0.27, 0.5, 0.73, 0.95], mono: true, ..base },
        FilterLook::Noir => Look { curve: [0.0, 0.12, 0.45, 0.85, 1.0], mono: true, ..base },
    }
}

#[repr(C)]
#[derive(Clone, Copy, Default)]
struct FxUniform {
    curve0: [f32; 4],
    curve1: [f32; 4],
    look: [f32; 4],
    flags: [f32; 4],
    overlay: [f32; 4],
}

pub struct FxPipeline {
    pipeline: wgpu::RenderPipeline,
    layout: wgpu::BindGroupLayout,
    sampler: wgpu::Sampler,
}

impl FxPipeline {
    pub fn new(gpu: &Gpu) -> FxPipeline {
        let d = &gpu.device;
        let shader = d.create_shader_module(wgpu::ShaderModuleDescriptor { label: Some("fx"), source: wgpu::ShaderSource::Wgsl(include_str!("fx.wgsl").into()) });
        let tex = |binding| wgpu::BindGroupLayoutEntry {
            binding,
            visibility: wgpu::ShaderStages::FRAGMENT,
            ty: wgpu::BindingType::Texture { sample_type: wgpu::TextureSampleType::Float { filterable: true }, view_dimension: wgpu::TextureViewDimension::D2, multisampled: false },
            count: None,
        };
        let layout = d.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("fx"),
            entries: &[
                wgpu::BindGroupLayoutEntry {
                    binding: 0,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Buffer { ty: wgpu::BufferBindingType::Uniform, has_dynamic_offset: false, min_binding_size: None },
                    count: None,
                },
                tex(1),
                wgpu::BindGroupLayoutEntry { binding: 2, visibility: wgpu::ShaderStages::FRAGMENT, ty: wgpu::BindingType::Sampler(wgpu::SamplerBindingType::Filtering), count: None },
                tex(3),
            ],
        });
        let pl = d.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor { label: Some("fx"), bind_group_layouts: &[&layout], push_constant_ranges: &[] });
        let pipeline = d.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: Some("fx"),
            layout: Some(&pl),
            vertex: wgpu::VertexState { module: &shader, entry_point: Some("vs"), buffers: &[], compilation_options: Default::default() },
            fragment: Some(wgpu::FragmentState {
                module: &shader,
                entry_point: Some("fs"),
                targets: &[Some(wgpu::ColorTargetState { format: FORMAT, blend: None, write_mask: wgpu::ColorWrites::ALL })],
                compilation_options: Default::default(),
            }),
            primitive: Default::default(),
            depth_stencil: None,
            multisample: Default::default(),
            multiview: None,
            cache: None,
        });
        let sampler = d.create_sampler(&wgpu::SamplerDescriptor { mag_filter: wgpu::FilterMode::Linear, min_filter: wgpu::FilterMode::Linear, ..Default::default() });
        FxPipeline { pipeline, layout, sampler }
    }
}

pub struct EffectRuntime {
    pub config: Arc<Mutex<EffectConfig>>,
    stop: Arc<AtomicBool>,
    thread: Option<std::thread::JoinHandle<()>>,
}

impl Drop for EffectRuntime {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::SeqCst);
        if let Some(t) = self.thread.take() {
            let _ = t.join();
        }
    }
}

impl FxPipeline {
    /// Filter-Look auf ein Bild anwenden (für den Schnitt); `target` hat die Größe von `src`.
    pub fn filter(&self, gpu: &Gpu, src: &wgpu::Texture, f: &mc_model::settings::FilterEffectSettings, target: &wgpu::Texture) {
        let mut u = FxUniform::default();
        let l = look(f.look);
        u.curve0 = [l.curve[0], l.curve[1], l.curve[2], l.curve[3]];
        u.curve1 = [l.curve[4], l.saturation, l.vibrance, l.warm];
        u.look = [l.vignette, if l.mono { 1.0 } else { 0.0 }, f.intensity.clamp(0.0, 1.0) as f32, if l.crisp { 1.0 } else { 0.0 }];
        u.flags[1] = 1.0;
        let bytes: [u8; std::mem::size_of::<FxUniform>()] = unsafe { std::mem::transmute(u) };
        use wgpu::util::DeviceExt;
        let uniform = gpu.device.create_buffer_init(&wgpu::util::BufferInitDescriptor { label: Some("fx"), contents: &bytes, usage: wgpu::BufferUsages::UNIFORM });
        let blank = gpu.device.create_texture(&wgpu::TextureDescriptor {
            label: None,
            size: wgpu::Extent3d { width: 1, height: 1, depth_or_array_layers: 1 },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: FORMAT,
            usage: wgpu::TextureUsages::TEXTURE_BINDING,
            view_formats: &[],
        });
        let (sv, bv, tv) = (src.create_view(&Default::default()), blank.create_view(&Default::default()), target.create_view(&Default::default()));
        let bg = gpu.device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: None,
            layout: &self.layout,
            entries: &[
                wgpu::BindGroupEntry { binding: 0, resource: uniform.as_entire_binding() },
                wgpu::BindGroupEntry { binding: 1, resource: wgpu::BindingResource::TextureView(&sv) },
                wgpu::BindGroupEntry { binding: 2, resource: wgpu::BindingResource::Sampler(&self.sampler) },
                wgpu::BindGroupEntry { binding: 3, resource: wgpu::BindingResource::TextureView(&bv) },
            ],
        });
        let mut enc = gpu.device.create_command_encoder(&Default::default());
        {
            let mut pass = enc.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some("fx-filter"),
                color_attachments: &[Some(wgpu::RenderPassColorAttachment { view: &tv, resolve_target: None, ops: wgpu::Operations { load: wgpu::LoadOp::Clear(wgpu::Color::BLACK), store: wgpu::StoreOp::Store } })],
                depth_stencil_attachment: None,
                timestamp_writes: None,
                occlusion_query_set: None,
            });
            pass.set_pipeline(&self.pipeline);
            pass.set_bind_group(0, &bg, &[]);
            pass.draw(0..3, 0..1);
        }
        gpu.queue.submit([enc.finish()]);
    }
}

pub fn is_runtime_effect(kind: NodeKind) -> bool {
    matches!(kind, NodeKind::MirrorEffect | NodeKind::FilterEffect | NodeKind::LogoOverlay | NodeKind::TextOverlay | NodeKind::BackgroundEffect)
}

fn upload(gpu: &Gpu, img: &Rgba) -> wgpu::Texture {
    let tex = gpu.device.create_texture(&wgpu::TextureDescriptor {
        label: Some("overlay"),
        size: wgpu::Extent3d { width: img.width, height: img.height, depth_or_array_layers: 1 },
        mip_level_count: 1,
        sample_count: 1,
        dimension: wgpu::TextureDimension::D2,
        format: FORMAT,
        usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST,
        view_formats: &[],
    });
    gpu.queue.write_texture(
        wgpu::TexelCopyTextureInfo { texture: &tex, mip_level: 0, origin: wgpu::Origin3d::ZERO, aspect: wgpu::TextureAspect::All },
        &img.pixels,
        wgpu::TexelCopyBufferLayout { offset: 0, bytes_per_row: Some(4 * img.width), rows_per_image: Some(img.height) },
        wgpu::Extent3d { width: img.width, height: img.height, depth_or_array_layers: 1 },
    );
    tex
}

impl EffectRuntime {
    pub fn start(id: Uuid, config: EffectConfig, gpu: Arc<Gpu>, fx: Arc<FxPipeline>, hubs: VideoHubs) -> EffectRuntime {
        let config = Arc::new(Mutex::new(config));
        let stop = Arc::new(AtomicBool::new(false));
        let (c, s) = (config.clone(), stop.clone());
        let thread = std::thread::Builder::new().name("effect".into()).spawn(move || run(id, c, s, gpu, fx, hubs)).ok();
        EffectRuntime { config, stop, thread }
    }
}

fn run(id: Uuid, config: Arc<Mutex<EffectConfig>>, stop: Arc<AtomicBool>, gpu: Arc<Gpu>, fx: Arc<FxPipeline>, hubs: VideoHubs) {
    let mut last_seq = 0u64;
    let mut last_input: Option<Uuid> = None;
    let mut ring: Vec<Arc<wgpu::Texture>> = Vec::new();
    let mut ring_size = (0, 0);
    let mut next = 0;
    let mut seq = 0u64;
    // Overlay-Bild nur neu, wenn sich Einstellungen oder Größe ändern
    let mut overlay: Option<(String, (u32, u32), Option<(wgpu::Texture, [f32; 4])>)> = None;
    let blank = upload(&gpu, &Rgba { width: 1, height: 1, pixels: vec![0, 0, 0, 0] });
    let uniform = gpu.device.create_buffer(&wgpu::BufferDescriptor {
        label: Some("fx"),
        size: std::mem::size_of::<FxUniform>() as u64,
        usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
        mapped_at_creation: false,
    });
    // Sichtbarkeit fürs Ein-/Ausblenden (0…1) und Zeit des letzten Schritts
    let mut visibility: Option<(f64, f64)> = None;
    let mut background: Option<crate::bg::Background> = None;
    while !stop.load(Ordering::SeqCst) {
        let cfg = config.lock().clone();
        let Some(input) = cfg.input else {
            hubs.clear(id);
            std::thread::sleep(Duration::from_millis(20));
            continue;
        };
        let Some(frame) = hubs.latest(input) else {
            hubs.clear(id);
            std::thread::sleep(Duration::from_millis(10));
            continue;
        };
        if frame.sequence == last_seq && last_input == Some(input) {
            std::thread::sleep(Duration::from_millis(3));
            continue;
        }
        last_seq = frame.sequence;
        last_input = Some(input);
        let now = crate::clock::now();
        let is_overlay = matches!(cfg.kind, NodeKind::LogoOverlay | NodeKind::TextOverlay);
        // Ein-/Ausblenden (Mac: OverlayFade, 0,35 s)
        let target = if cfg.bypassed { 0.0 } else { 1.0 };
        let vis = match visibility {
            None => target,
            Some((v, t)) => {
                let step = ((frame.time - t).max(0.0)) / 0.35;
                if target > v { (v + step).min(target) } else { (v - step).max(target) }
            }
        };
        visibility = Some((vis, frame.time));
        let passthrough = if is_overlay { vis <= 0.0 } else { cfg.bypassed };
        if passthrough {
            seq += 1;
            hubs.publish(id, Frame { sequence: seq, ..frame }, now);
            continue;
        }
        let (w, h) = frame.size();
        if ring_size != (w, h) {
            ring = (0..3).map(|_| Arc::new(program_texture(&gpu, w, h))).collect();
            ring_size = (w, h);
        }
        if cfg.kind == NodeKind::BackgroundEffect {
            // Personenmaske + Weichzeichnen/Ersetzen; Spiegeln geht unverändert weiter
            if background.is_none() {
                match crate::bg::Background::new(&gpu) {
                    Ok(b) => background = Some(b),
                    Err(e) => {
                        eprintln!("Hintergrund-Effekt: {e:#}");
                        hubs.publish(id, Frame { sequence: frame.sequence, ..frame }, now);
                        continue;
                    }
                }
            }
            let target = ring[next].clone();
            next = (next + 1) % ring.len();
            if let Err(e) = background.as_mut().unwrap().process(&gpu, &frame, &cfg.settings.background_effect, &target) {
                eprintln!("Hintergrund-Effekt: {e:#}");
                continue;
            }
            seq += 1;
            hubs.publish(id, Frame { texture: target, time: frame.time, mirrored: frame.mirrored, sequence: seq }, now);
            continue;
        }
        let mut u = FxUniform::default();
        u.flags[0] = if frame.mirrored { 1.0 } else { 0.0 };
        match cfg.kind {
            NodeKind::MirrorEffect => u.flags[0] = if frame.mirrored { 0.0 } else { 1.0 },
            NodeKind::FilterEffect => {
                let f = &cfg.settings.filter_effect;
                let l = look(f.look);
                u.curve0 = [l.curve[0], l.curve[1], l.curve[2], l.curve[3]];
                u.curve1 = [l.curve[4], l.saturation, l.vibrance, l.warm];
                u.look = [l.vignette, if l.mono { 1.0 } else { 0.0 }, f.intensity.clamp(0.0, 1.0) as f32, if l.crisp { 1.0 } else { 0.0 }];
                u.flags[1] = 1.0;
            }
            _ => {}
        }
        if is_overlay {
            let key = match cfg.kind {
                NodeKind::LogoOverlay => serde_json::to_string(&cfg.settings.logo_overlay).unwrap_or_default(),
                _ => serde_json::to_string(&cfg.settings.text_overlay).unwrap_or_default(),
            };
            if overlay.as_ref().is_none_or(|(k, s, _)| *k != key || *s != (w, h)) {
                let (img, position) = match cfg.kind {
                    NodeKind::LogoOverlay => (overlay_image::logo(&cfg.settings.logo_overlay, w, h), cfg.settings.logo_overlay.position),
                    _ => (overlay_image::text_block(&cfg.settings.text_overlay, w, h), cfg.settings.text_overlay.position),
                };
                let tex = img.map(|i| {
                    let rect = overlay_image::place(position, i.width, i.height, w, h);
                    (upload(&gpu, &i), rect)
                });
                overlay = Some((key, (w, h), tex));
            }
            if let Some((_, _, Some((_, rect)))) = &overlay {
                u.overlay = *rect;
                let opacity = if cfg.kind == NodeKind::LogoOverlay { cfg.settings.logo_overlay.opacity as f32 } else { 1.0 };
                // weich: Ease-in-out wie am Mac
                let e = mc_model::composition::ease_in_out_cubic(vis) as f32;
                u.flags[2] = opacity * e;
            }
        }
        let bytes: [u8; std::mem::size_of::<FxUniform>()] = unsafe { std::mem::transmute(u) };
        gpu.queue.write_buffer(&uniform, 0, &bytes);
        let src_view = frame.texture.create_view(&Default::default());
        let ovl_view = match &overlay {
            Some((_, _, Some((t, _)))) if is_overlay => t.create_view(&Default::default()),
            _ => blank.create_view(&Default::default()),
        };
        let bg = gpu.device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: None,
            layout: &fx.layout,
            entries: &[
                wgpu::BindGroupEntry { binding: 0, resource: uniform.as_entire_binding() },
                wgpu::BindGroupEntry { binding: 1, resource: wgpu::BindingResource::TextureView(&src_view) },
                wgpu::BindGroupEntry { binding: 2, resource: wgpu::BindingResource::Sampler(&fx.sampler) },
                wgpu::BindGroupEntry { binding: 3, resource: wgpu::BindingResource::TextureView(&ovl_view) },
            ],
        });
        let target = ring[next].clone();
        next = (next + 1) % ring.len();
        let view = target.create_view(&Default::default());
        let mut enc = gpu.device.create_command_encoder(&Default::default());
        {
            let mut pass = enc.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some("fx"),
                color_attachments: &[Some(wgpu::RenderPassColorAttachment { view: &view, resolve_target: None, ops: wgpu::Operations { load: wgpu::LoadOp::Clear(wgpu::Color::BLACK), store: wgpu::StoreOp::Store } })],
                depth_stencil_attachment: None,
                timestamp_writes: None,
                occlusion_query_set: None,
            });
            pass.set_pipeline(&fx.pipeline);
            pass.set_bind_group(0, &bg, &[]);
            pass.draw(0..3, 0..1);
        }
        gpu.queue.submit([enc.finish()]);
        seq += 1;
        // Die Bilder behalten ihren Aufnahmezeitpunkt (Ton bleibt synchron).
        hubs.publish(id, Frame { texture: target, time: frame.time, mirrored: false, sequence: seq }, now);
    }
    hubs.clear(id);
}
