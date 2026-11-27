//! GPU-Compositor (Mac: `Engine/Video/Compositor.swift`): Hintergrund, dann je Ebene (hinten → vorn)
//! spiegeln, zuschneiden, füllen/einpassen, Ecken, Deckkraft. Ausgabe in eine wgpu-Textur.

use crate::gpu::{Gpu, FORMAT};
use crate::video_hub::Frame;
use mc_model::composition::{ContentMode, Rect};
use mc_model::settings::Rgb;
use std::sync::Arc;

/// Wie das Ziel vor dem Zeichnen aussieht.
#[derive(Clone, Copy)]
pub enum Clear {
    Color(Rgb),
    Transparent,
    Keep,
}

/// Was eine Ebene zeigt.
#[derive(Clone)]
pub enum Paint {
    Picture(Frame),
    /// Bild mit geradem Alpha (Titel, Logos)
    Overlay(Frame),
    /// Einfarbige Fläche (sRGB), z. B. Blende über Schwarz
    Solid(Rgb),
    NoSignal,
}

/// Eine Ebene, wie sie gezeichnet wird (bereits interpoliert).
#[derive(Clone, Debug)]
pub struct DrawLayer {
    pub frame: Rect,
    pub crop: Rect,
    pub content_mode: ContentMode,
    /// Anteil der Ausgabe-Höhe
    pub corner_radius: f64,
    pub opacity: f64,
}

#[repr(C)]
#[derive(Clone, Copy)]
struct LayerUniform {
    frame: [f32; 4],
    crop: [f32; 4],
    out_size: [f32; 2],
    src_size: [f32; 2],
    radius: f32,
    opacity: f32,
    fit: f32,
    mirror: f32,
    no_signal: f32,
    _pad: [f32; 3],
}

const UNIFORM_STRIDE: u64 = 256;
const MAX_LAYERS: u64 = 32;

pub struct Compositor {
    pipeline: wgpu::RenderPipeline,
    layout: wgpu::BindGroupLayout,
    sampler: wgpu::Sampler,
    uniforms: wgpu::Buffer,
    blank: wgpu::TextureView,
    /// One picture at a time from writing the layers' values to submitting the drawing: the queue
    /// applies written values with the next submission, whoever makes it – two outputs drawing at
    /// once could otherwise get each other's layers for a picture.
    drawing: parking_lot::Mutex<()>,
}

impl Compositor {
    pub fn new(gpu: &Gpu) -> Compositor {
        let device = &gpu.device;
        let shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("compositor"),
            source: wgpu::ShaderSource::Wgsl(include_str!("compositor.wgsl").into()),
        });
        let layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("layer"),
            entries: &[
                wgpu::BindGroupLayoutEntry {
                    binding: 0,
                    visibility: wgpu::ShaderStages::VERTEX_FRAGMENT,
                    ty: wgpu::BindingType::Buffer {
                        ty: wgpu::BufferBindingType::Uniform,
                        has_dynamic_offset: true,
                        min_binding_size: wgpu::BufferSize::new(std::mem::size_of::<LayerUniform>() as u64),
                    },
                    count: None,
                },
                wgpu::BindGroupLayoutEntry {
                    binding: 1,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Texture {
                        sample_type: wgpu::TextureSampleType::Float { filterable: true },
                        view_dimension: wgpu::TextureViewDimension::D2,
                        multisampled: false,
                    },
                    count: None,
                },
                wgpu::BindGroupLayoutEntry {
                    binding: 2,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Sampler(wgpu::SamplerBindingType::Filtering),
                    count: None,
                },
            ],
        });
        let pl = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("compositor"),
            bind_group_layouts: &[&layout],
            push_constant_ranges: &[],
        });
        let pipeline = device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: Some("compositor"),
            layout: Some(&pl),
            vertex: wgpu::VertexState { module: &shader, entry_point: Some("vs"), buffers: &[], compilation_options: Default::default() },
            fragment: Some(wgpu::FragmentState {
                module: &shader,
                entry_point: Some("fs"),
                targets: &[Some(wgpu::ColorTargetState {
                    format: FORMAT,
                    blend: Some(wgpu::BlendState::PREMULTIPLIED_ALPHA_BLENDING),
                    write_mask: wgpu::ColorWrites::ALL,
                })],
                compilation_options: Default::default(),
            }),
            primitive: wgpu::PrimitiveState::default(),
            depth_stencil: None,
            multisample: wgpu::MultisampleState::default(),
            multiview: None,
            cache: None,
        });
        let sampler = device.create_sampler(&wgpu::SamplerDescriptor {
            label: Some("linear"),
            mag_filter: wgpu::FilterMode::Linear,
            min_filter: wgpu::FilterMode::Linear,
            ..Default::default()
        });
        let uniforms = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("layers"),
            size: UNIFORM_STRIDE * MAX_LAYERS,
            usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        let blank_tex = device.create_texture(&wgpu::TextureDescriptor {
            label: Some("blank"),
            size: wgpu::Extent3d { width: 1, height: 1, depth_or_array_layers: 1 },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: FORMAT,
            usage: wgpu::TextureUsages::TEXTURE_BINDING,
            view_formats: &[],
        });
        let blank = blank_tex.create_view(&Default::default());
        Compositor { pipeline, layout, sampler, uniforms, blank, drawing: parking_lot::Mutex::new(()) }
    }

    /// Ausgabebild rendern. `layers`: (Ebene, Bild der Quelle oder None = kein Signal).
    pub fn render(&self, gpu: &Gpu, target: &wgpu::Texture, background: Rgb, layers: &[(DrawLayer, Option<Frame>)]) {
        let paints: Vec<(DrawLayer, Paint)> = layers.iter().map(|(l, f)| (l.clone(), f.clone().map(Paint::Picture).unwrap_or(Paint::NoSignal))).collect();
        self.render_paint(gpu, target, Clear::Color(background), &paints);
    }

    /// Wie `render`, mit Overlays (gerades Alpha) und einfarbigen Flächen (Schnitt).
    pub fn render_paint(&self, gpu: &Gpu, target: &wgpu::Texture, clear: Clear, layers: &[(DrawLayer, Paint)]) {
        let size = target.size();
        let (w, h) = (size.width as f32, size.height as f32);
        let mut data = vec![0u8; (UNIFORM_STRIDE * MAX_LAYERS) as usize];
        let mut binds = Vec::new();
        let mut views: Vec<(Arc<wgpu::Texture>, wgpu::TextureView)> = Vec::new();
        for (i, (l, paint)) in layers.iter().take(MAX_LAYERS as usize).enumerate() {
            if l.opacity <= 0.001 || l.frame.w <= 0.0 || l.frame.h <= 0.0 {
                continue;
            }
            let frame = match paint {
                Paint::Picture(f) | Paint::Overlay(f) => Some(f),
                _ => None,
            };
            let mut crop = if l.crop.w < 0.01 || l.crop.h < 0.01 { Rect::UNIT } else { l.crop };
            if let Paint::Solid(c) = paint {
                // Farbe (linear) im Ausschnitt-Feld
                let lin = |c: f64| if c <= 0.04045 { c / 12.92 } else { ((c + 0.055) / 1.055).powf(2.4) };
                crop = Rect::new(lin(c.red), lin(c.green), lin(c.blue), 1.0);
            }
            let (src_size, mirror) = match frame {
                Some(f) => {
                    let (sw, sh) = f.size();
                    ([sw as f32, sh as f32], f.mirrored)
                }
                None => ([1.0, 1.0], false),
            };
            let radius = (l.corner_radius as f32 * h).min((l.frame.w as f32 * w).min(l.frame.h as f32 * h) / 2.0);
            let u = LayerUniform {
                frame: [l.frame.x as f32, l.frame.y as f32, l.frame.w as f32, l.frame.h as f32],
                crop: [crop.x as f32, crop.y as f32, crop.w as f32, crop.h as f32],
                out_size: [w, h],
                src_size,
                radius,
                opacity: l.opacity as f32,
                fit: if l.content_mode == ContentMode::Fit { 1.0 } else { 0.0 },
                mirror: if mirror { 1.0 } else { 0.0 },
                no_signal: if matches!(paint, Paint::NoSignal) { 1.0 } else { 0.0 },
                _pad: [if matches!(paint, Paint::Overlay(_)) { 1.0 } else { 0.0 }, if matches!(paint, Paint::Solid(_)) { 1.0 } else { 0.0 }, 0.0],
            };
            let bytes: [u8; std::mem::size_of::<LayerUniform>()] = unsafe { std::mem::transmute(u) };
            let off = i * UNIFORM_STRIDE as usize;
            data[off..off + bytes.len()].copy_from_slice(&bytes);
            let view_index = match frame {
                Some(f) => {
                    let idx = views.iter().position(|(t, _)| Arc::ptr_eq(t, &f.texture));
                    Some(idx.unwrap_or_else(|| {
                        views.push((f.texture.clone(), f.texture.create_view(&Default::default())));
                        views.len() - 1
                    }))
                }
                None => None,
            };
            binds.push((off as u32, view_index));
        }
        let _one_at_a_time = self.drawing.lock();
        gpu.queue.write_buffer(&self.uniforms, 0, &data);
        let groups: Vec<(u32, wgpu::BindGroup)> = binds
            .iter()
            .map(|(off, vi)| {
                let view = vi.map(|i| &views[i].1).unwrap_or(&self.blank);
                let bg = gpu.device.create_bind_group(&wgpu::BindGroupDescriptor {
                    label: None,
                    layout: &self.layout,
                    entries: &[
                        wgpu::BindGroupEntry {
                            binding: 0,
                            resource: wgpu::BindingResource::Buffer(wgpu::BufferBinding {
                                buffer: &self.uniforms,
                                offset: 0,
                                size: wgpu::BufferSize::new(std::mem::size_of::<LayerUniform>() as u64),
                            }),
                        },
                        wgpu::BindGroupEntry { binding: 1, resource: wgpu::BindingResource::TextureView(view) },
                        wgpu::BindGroupEntry { binding: 2, resource: wgpu::BindingResource::Sampler(&self.sampler) },
                    ],
                });
                (*off, bg)
            })
            .collect();
        let target_view = target.create_view(&Default::default());
        let mut enc = gpu.device.create_command_encoder(&wgpu::CommandEncoderDescriptor { label: Some("composite") });
        {
            // Hintergrundfarbe ist sRGB; die Zieltextur erwartet lineare Werte.
            let lin = |c: f64| if c <= 0.04045 { c / 12.92 } else { ((c + 0.055) / 1.055).powf(2.4) };
            let mut pass = enc.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some("composite"),
                color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                    view: &target_view,
                    resolve_target: None,
                    ops: wgpu::Operations {
                        load: match clear {
                            Clear::Color(c) => wgpu::LoadOp::Clear(wgpu::Color { r: lin(c.red), g: lin(c.green), b: lin(c.blue), a: 1.0 }),
                            Clear::Transparent => wgpu::LoadOp::Clear(wgpu::Color::TRANSPARENT),
                            Clear::Keep => wgpu::LoadOp::Load,
                        },
                        store: wgpu::StoreOp::Store,
                    },
                })],
                depth_stencil_attachment: None,
                timestamp_writes: None,
                occlusion_query_set: None,
            });
            pass.set_pipeline(&self.pipeline);
            for (off, bg) in &groups {
                pass.set_bind_group(0, bg, &[*off]);
                pass.draw(0..6, 0..1);
            }
        }
        gpu.queue.submit([enc.finish()]);
    }
}

/// Zieltextur für ein Programmbild.
pub fn program_texture(gpu: &Gpu, width: u32, height: u32) -> wgpu::Texture {
    gpu.device.create_texture(&wgpu::TextureDescriptor {
        label: Some("program"),
        size: wgpu::Extent3d { width, height, depth_or_array_layers: 1 },
        mip_level_count: 1,
        sample_count: 1,
        dimension: wgpu::TextureDimension::D2,
        format: FORMAT,
        usage: wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_SRC,
        view_formats: &[],
    })
}

/// Bild von der GPU zurücklesen (RGBA, sRGB, ohne Zeilenauffüllung).
pub fn readback(gpu: &Gpu, texture: &wgpu::Texture) -> Vec<u8> {
    let size = texture.size();
    let (w, h) = (size.width, size.height);
    let row = 4 * w;
    let padded = row.div_ceil(256) * 256;
    let buffer = gpu.device.create_buffer(&wgpu::BufferDescriptor {
        label: Some("readback"),
        size: (padded * h) as u64,
        usage: wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::MAP_READ,
        mapped_at_creation: false,
    });
    let mut enc = gpu.device.create_command_encoder(&Default::default());
    enc.copy_texture_to_buffer(
        wgpu::TexelCopyTextureInfo { texture, mip_level: 0, origin: wgpu::Origin3d::ZERO, aspect: wgpu::TextureAspect::All },
        wgpu::TexelCopyBufferInfo {
            buffer: &buffer,
            layout: wgpu::TexelCopyBufferLayout { offset: 0, bytes_per_row: Some(padded), rows_per_image: Some(h) },
        },
        size,
    );
    gpu.queue.submit([enc.finish()]);
    let slice = buffer.slice(..);
    slice.map_async(wgpu::MapMode::Read, |_| {});
    gpu.device.poll(wgpu::Maintain::Wait);
    let data = slice.get_mapped_range();
    let mut out = Vec::with_capacity((row * h) as usize);
    for y in 0..h {
        let start = (y * padded) as usize;
        out.extend_from_slice(&data[start..start + row as usize]);
    }
    out
}

/// Buffers for reading pictures back, used again and again (a 1080p picture is 8 MB – not a new
/// one for every picture).
#[derive(Default)]
pub struct ReadbackPool(parking_lot::Mutex<Vec<wgpu::Buffer>>);

/// A picture on its way back from the graphics card: the copy is ordered, and waited for only in
/// `finish` – on another thread than the one that draws the pictures on time.
pub struct PendingReadback {
    device: wgpu::Device,
    buffer: wgpu::Buffer,
    /// says when the buffer can be read
    mapped: std::sync::mpsc::Receiver<bool>,
    /// bytes used per row, rows, length of a row in the buffer
    row: u32,
    rows: u32,
    padded: u32,
}

/// Order the copy of a texture into a buffer, without waiting for it. The texture may be drawn
/// into again right away: the graphics card works through what it is given in order.
pub fn readback_start(gpu: &Gpu, texture: &wgpu::Texture, pool: &ReadbackPool) -> PendingReadback {
    let size = texture.size();
    let (w, h) = (size.width, size.height);
    let padded = (4 * w).div_ceil(256) * 256;
    let bytes = (padded * h) as u64;
    let reused = {
        let mut free = pool.0.lock();
        free.iter().position(|b| b.size() == bytes).map(|i| free.swap_remove(i))
    };
    let buffer = reused.unwrap_or_else(|| {
        gpu.device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("readback"),
            size: bytes,
            usage: wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::MAP_READ,
            mapped_at_creation: false,
        })
    });
    let mut enc = gpu.device.create_command_encoder(&Default::default());
    enc.copy_texture_to_buffer(
        wgpu::TexelCopyTextureInfo { texture, mip_level: 0, origin: wgpu::Origin3d::ZERO, aspect: wgpu::TextureAspect::All },
        wgpu::TexelCopyBufferInfo {
            buffer: &buffer,
            layout: wgpu::TexelCopyBufferLayout { offset: 0, bytes_per_row: Some(padded), rows_per_image: Some(h) },
        },
        size,
    );
    gpu.queue.submit([enc.finish()]);
    // Asked for right after the copy was handed in: the request then belongs to exactly this
    // copy, and whichever thread next asks the device or hands something in sets it off.
    let (tx, mapped) = std::sync::mpsc::channel();
    buffer.slice(..).map_async(wgpu::MapMode::Read, move |r| {
        let _ = tx.send(r.is_ok());
    });
    PendingReadback { device: gpu.device.clone(), mapped, buffer, row: 4 * w, rows: h, padded }
}

impl PendingReadback {
    /// Wait for the copy and take the pixels (RGBA, rows without padding). `None` if the graphics
    /// card does not hand the buffer over.
    pub fn finish(self, pool: &ReadbackPool) -> Option<Vec<u8>> {
        // Asking without blocking: a waiting `poll` holds on to the device, and meanwhile no other
        // thread (other outputs, the interface) can hand anything in. Ask, sleep a moment, ask.
        let begin = std::time::Instant::now();
        let ok = loop {
            match self.mapped.try_recv() {
                Ok(ok) => break ok,
                Err(std::sync::mpsc::TryRecvError::Disconnected) => break false,
                Err(std::sync::mpsc::TryRecvError::Empty) => {}
            }
            if begin.elapsed() > std::time::Duration::from_secs(2) {
                break false;
            }
            let _ = self.device.poll(wgpu::Maintain::Poll);
            if let Ok(ok) = self.mapped.try_recv() {
                break ok;
            }
            std::thread::sleep(std::time::Duration::from_millis(1));
        };
        if !ok {
            return None;
        }
        let row = self.row as usize;
        let mut out = Vec::with_capacity(row * self.rows as usize);
        {
            let data = self.buffer.slice(..).get_mapped_range();
            for y in 0..self.rows as usize {
                let start = y * self.padded as usize;
                out.extend_from_slice(&data[start..start + row]);
            }
        }
        self.buffer.unmap();
        let mut free = pool.0.lock();
        if free.len() < 6 {
            free.push(self.buffer);
        }
        Some(out)
    }
}
