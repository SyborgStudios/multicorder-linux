//! Hintergrund weichzeichnen oder ersetzen (Mac: `Engine/Video/BackgroundEffect.swift`).
//! Personenmaske mit MediaPipe Selfie Segmentation (ONNX, tract, CPU); Weichzeichnen und
//! Zusammensetzen auf der GPU. Beim Weichzeichnen wird die Person vorher herausgerechnet, damit
//! kein farbiger Lichthof um sie entsteht.

use crate::compositor::readback;
use crate::gpu::{Gpu, FORMAT};
use crate::video_hub::Frame;
use anyhow::Result;
use mc_model::settings::{BackgroundEffectSettings, BackgroundMode};
use std::collections::HashMap;
use tract_onnx::prelude::*;

const MW: u32 = 256;
const MH: u32 = 144;
const MODEL: &[u8] = include_bytes!("../models/selfie_segmentation_landscape.onnx");

/// Mitgelieferte Motive (dieselben wie am Mac), in `assets/backgrounds`.
pub const PICTURES: [(&str, &[u8]); 8] = [
    ("studio", include_bytes!("../assets/backgrounds/Background-studio.jpg")),
    ("daylight", include_bytes!("../assets/backgrounds/Background-daylight.jpg")),
    ("slate", include_bytes!("../assets/backgrounds/Background-slate.jpg")),
    ("cityLights", include_bytes!("../assets/backgrounds/Background-cityLights.jpg")),
    ("ocean", include_bytes!("../assets/backgrounds/Background-ocean.jpg")),
    ("sunset", include_bytes!("../assets/backgrounds/Background-sunset.jpg")),
    ("aurora", include_bytes!("../assets/backgrounds/Background-aurora.jpg")),
    ("forest", include_bytes!("../assets/backgrounds/Background-forest.jpg")),
];

type Model = std::sync::Arc<TypedRunnableModel>;

pub struct Background {
    model: Model,
    small: wgpu::Texture,
    mask: wgpu::Texture,
    mask_values: Vec<f32>,
    quarter: Option<(u32, u32, wgpu::Texture, wgpu::Texture, wgpu::Texture)>,
    layout: wgpu::BindGroupLayout,
    pipes: HashMap<&'static str, wgpu::RenderPipeline>,
    sampler: wgpu::Sampler,
    uniform: wgpu::Buffer,
    pictures: HashMap<String, wgpu::Texture>,
}

fn tex(gpu: &Gpu, w: u32, h: u32, format: wgpu::TextureFormat, label: &str, extra: wgpu::TextureUsages) -> wgpu::Texture {
    gpu.device.create_texture(&wgpu::TextureDescriptor {
        label: Some(label),
        size: wgpu::Extent3d { width: w, height: h, depth_or_array_layers: 1 },
        mip_level_count: 1,
        sample_count: 1,
        dimension: wgpu::TextureDimension::D2,
        format,
        usage: wgpu::TextureUsages::TEXTURE_BINDING | extra,
        view_formats: &[],
    })
}

impl Background {
    pub fn new(gpu: &Gpu) -> Result<Background> {
        // Feste Eingangsgröße; die symbolische Batch-Größe aus der Datei wird ignoriert.
        let model = tract_onnx::onnx()
            .with_ignore_output_shapes(true)
            .with_ignore_value_info(true)
            .model_for_read(&mut &MODEL[..])?
            .with_input_fact(0, f32::fact([1, 3, MH as usize, MW as usize]).into())?
            .into_optimized()?
            .into_runnable()?;
        let d = &gpu.device;
        let shader = d.create_shader_module(wgpu::ShaderModuleDescriptor { label: Some("bg"), source: wgpu::ShaderSource::Wgsl(include_str!("bg.wgsl").into()) });
        let t = |binding| wgpu::BindGroupLayoutEntry {
            binding,
            visibility: wgpu::ShaderStages::FRAGMENT,
            ty: wgpu::BindingType::Texture { sample_type: wgpu::TextureSampleType::Float { filterable: true }, view_dimension: wgpu::TextureViewDimension::D2, multisampled: false },
            count: None,
        };
        let layout = d.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("bg"),
            entries: &[
                wgpu::BindGroupLayoutEntry { binding: 0, visibility: wgpu::ShaderStages::FRAGMENT, ty: wgpu::BindingType::Buffer { ty: wgpu::BufferBindingType::Uniform, has_dynamic_offset: false, min_binding_size: None }, count: None },
                t(1),
                t(2),
                wgpu::BindGroupLayoutEntry { binding: 3, visibility: wgpu::ShaderStages::FRAGMENT, ty: wgpu::BindingType::Sampler(wgpu::SamplerBindingType::Filtering), count: None },
            ],
        });
        let pl = d.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor { label: None, bind_group_layouts: &[&layout], push_constant_ranges: &[] });
        let mk = |entry: &str, format: wgpu::TextureFormat, blend: Option<wgpu::BlendState>| {
            d.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
                label: Some(entry),
                layout: Some(&pl),
                vertex: wgpu::VertexState { module: &shader, entry_point: Some("vs"), buffers: &[], compilation_options: Default::default() },
                fragment: Some(wgpu::FragmentState { module: &shader, entry_point: Some(entry), targets: &[Some(wgpu::ColorTargetState { format, blend, write_mask: wgpu::ColorWrites::ALL })], compilation_options: Default::default() }),
                primitive: Default::default(),
                depth_stencil: None,
                multisample: Default::default(),
                multiview: None,
                cache: None,
            })
        };
        let mut pipes = HashMap::new();
        pipes.insert("small", mk("fs_small", wgpu::TextureFormat::Rgba8Unorm, None));
        pipes.insert("prep", mk("fs_prep", wgpu::TextureFormat::Rgba16Float, None));
        pipes.insert("blur", mk("fs_blur", wgpu::TextureFormat::Rgba16Float, None));
        pipes.insert("background", mk("fs_background", FORMAT, None));
        pipes.insert("final", mk("fs_final", FORMAT, Some(wgpu::BlendState::PREMULTIPLIED_ALPHA_BLENDING)));
        let sampler = d.create_sampler(&wgpu::SamplerDescriptor {
            mag_filter: wgpu::FilterMode::Linear,
            min_filter: wgpu::FilterMode::Linear,
            address_mode_u: wgpu::AddressMode::ClampToEdge,
            address_mode_v: wgpu::AddressMode::ClampToEdge,
            ..Default::default()
        });
        let uniform = d.create_buffer(&wgpu::BufferDescriptor { label: Some("bg"), size: 32, usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST, mapped_at_creation: false });
        Ok(Background {
            model,
            small: tex(gpu, MW, MH, wgpu::TextureFormat::Rgba8Unorm, "bg-small", wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::COPY_SRC),
            mask: tex(gpu, MW, MH, wgpu::TextureFormat::R8Unorm, "bg-mask", wgpu::TextureUsages::COPY_DST),
            mask_values: vec![0.0; (MW * MH) as usize],
            quarter: None,
            layout,
            pipes,
            sampler,
            uniform,
            pictures: HashMap::new(),
        })
    }

    fn pass(&self, gpu: &Gpu, pipe: &str, target: &wgpu::Texture, t0: &wgpu::Texture, t1: &wgpu::Texture, uniform: [f32; 8], clear: bool) {
        let bytes: Vec<u8> = uniform.iter().flat_map(|f| f.to_le_bytes()).collect();
        gpu.queue.write_buffer(&self.uniform, 0, &bytes);
        let (v0, v1, vt) = (t0.create_view(&Default::default()), t1.create_view(&Default::default()), target.create_view(&Default::default()));
        let bg = gpu.device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: None,
            layout: &self.layout,
            entries: &[
                wgpu::BindGroupEntry { binding: 0, resource: self.uniform.as_entire_binding() },
                wgpu::BindGroupEntry { binding: 1, resource: wgpu::BindingResource::TextureView(&v0) },
                wgpu::BindGroupEntry { binding: 2, resource: wgpu::BindingResource::TextureView(&v1) },
                wgpu::BindGroupEntry { binding: 3, resource: wgpu::BindingResource::Sampler(&self.sampler) },
            ],
        });
        let mut enc = gpu.device.create_command_encoder(&Default::default());
        {
            let mut pass = enc.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some(pipe),
                color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                    view: &vt,
                    resolve_target: None,
                    ops: wgpu::Operations { load: if clear { wgpu::LoadOp::Clear(wgpu::Color::BLACK) } else { wgpu::LoadOp::Load }, store: wgpu::StoreOp::Store },
                })],
                depth_stencil_attachment: None,
                timestamp_writes: None,
                occlusion_query_set: None,
            });
            pass.set_pipeline(&self.pipes[pipe]);
            pass.set_bind_group(0, &bg, &[]);
            pass.draw(0..3, 0..1);
        }
        // Jeder Durchlauf für sich: Uniform-Puffer wird je Durchlauf neu beschrieben
        gpu.queue.submit([enc.finish()]);
    }

    fn picture(&mut self, gpu: &Gpu, id: &str) -> Option<&wgpu::Texture> {
        if !self.pictures.contains_key(id) {
            let bytes: Vec<u8> = match PICTURES.iter().find(|(n, _)| *n == id) {
                Some((_, b)) => b.to_vec(),
                // (a file name in the backgrounds folder – whatever path a project file may put here)
                None => std::fs::read(crate::overlay_image::logos_folder().parent()?.join("Backgrounds").join(std::path::Path::new(id.trim_start_matches("custom:")).file_name()?)).ok()?,
            };
            let img = image::load_from_memory(&bytes).ok()?.to_rgba8();
            let t = tex(gpu, img.width(), img.height(), FORMAT, "bg-picture", wgpu::TextureUsages::COPY_DST);
            gpu.queue.write_texture(
                wgpu::TexelCopyTextureInfo { texture: &t, mip_level: 0, origin: wgpu::Origin3d::ZERO, aspect: wgpu::TextureAspect::All },
                img.as_raw(),
                wgpu::TexelCopyBufferLayout { offset: 0, bytes_per_row: Some(4 * img.width()), rows_per_image: Some(img.height()) },
                wgpu::Extent3d { width: img.width(), height: img.height(), depth_or_array_layers: 1 },
            );
            self.pictures.insert(id.to_string(), t);
        }
        self.pictures.get(id)
    }

    /// Ein Bild bearbeiten: Ergebnis in `target` (gleiche Größe wie das Eingangsbild).
    pub fn process(&mut self, gpu: &Gpu, frame: &Frame, s: &BackgroundEffectSettings, target: &wgpu::Texture) -> Result<()> {
        let (w, h) = frame.size();
        let src = &frame.texture;
        // 1. Maske berechnen
        self.pass(gpu, "small", &self.small, src, src, [0.0; 8], true);
        let px = readback(gpu, &self.small);
        let plane = (MW * MH) as usize;
        let mut input = vec![0f32; 3 * plane];
        for i in 0..plane {
            for c in 0..3 {
                input[c * plane + i] = px[i * 4 + c] as f32 / 255.0;
            }
        }
        let tensor = tract_ndarray::Array4::from_shape_vec((1, 3, MH as usize, MW as usize), input)?;
        let out = self.model.run(tvec!(tensor.into_tensor().into()))?;
        let mask = out[0].to_plain_array_view::<f32>()?;
        // Maske über die Bilder glätten (weniger Flackern)
        for (v, m) in self.mask_values.iter_mut().zip(mask.iter()) {
            *v = *v * 0.4 + *m * 0.6;
        }
        let bytes: Vec<u8> = self.mask_values.iter().map(|v| (v.clamp(0.0, 1.0) * 255.0) as u8).collect();
        gpu.queue.write_texture(
            wgpu::TexelCopyTextureInfo { texture: &self.mask, mip_level: 0, origin: wgpu::Origin3d::ZERO, aspect: wgpu::TextureAspect::All },
            &bytes,
            wgpu::TexelCopyBufferLayout { offset: 0, bytes_per_row: Some(MW), rows_per_image: Some(MH) },
            wgpu::Extent3d { width: MW, height: MH, depth_or_array_layers: 1 },
        );
        // 2. Hintergrund
        match s.mode {
            BackgroundMode::Blur => {
                let (qw, qh) = ((w / 4).max(1), (h / 4).max(1));
                if self.quarter.as_ref().is_none_or(|q| q.0 != qw || q.1 != qh) {
                    let mk = |l| tex(gpu, qw, qh, wgpu::TextureFormat::Rgba16Float, l, wgpu::TextureUsages::RENDER_ATTACHMENT);
                    self.quarter = Some((qw, qh, mk("bg-q0"), mk("bg-q1"), mk("bg-q2")));
                }
                let (_, _, q0, q1, _) = self.quarter.as_ref().unwrap();
                let sigma = (s.blur.sigma() * h as f64 / 4.0) as f32;
                self.pass(gpu, "prep", q0, src, &self.mask, [0.0; 8], true);
                self.pass(gpu, "blur", q1, q0, q0, [1.0 / qw as f32, 0.0, sigma, 0.0, 0.0, 0.0, 0.0, 0.0], true);
                self.pass(gpu, "blur", q0, q1, q1, [0.0, 1.0 / qh as f32, sigma, 0.0, 0.0, 0.0, 0.0, 0.0], true);
                self.pass(gpu, "background", target, q0, q0, [0.0; 8], true);
            }
            BackgroundMode::Picture => {
                let picture_id = s.picture.clone();
                let Some(pic) = self.picture(gpu, &picture_id).cloned() else {
                    return self.process(gpu, frame, &BackgroundEffectSettings { mode: BackgroundMode::Blur, ..s.clone() }, target);
                };
                // „cover“: Bild füllt das Format, mittig beschnitten
                let (pw, ph) = (pic.size().width as f32, pic.size().height as f32);
                let (fa, pa) = (w as f32 / h as f32, pw / ph);
                let scale = if pa > fa { [fa / pa, 1.0] } else { [1.0, pa / fa] };
                self.pass(gpu, "background", target, &pic, &pic, [0.0, 0.0, 0.0, 1.0, scale[0], scale[1], 0.0, 0.0], true);
            }
        }
        // 3. Person darüber
        self.pass(gpu, "final", target, src, &self.mask, [0.0; 8], false);
        Ok(())
    }
}
