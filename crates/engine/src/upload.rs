//! Bringing pictures from GStreamer onto the engine's GPU.
//!
//! An appsink delivers RGBA in system memory. Each picture is written into one of a few textures
//! used in turn, so a picture that the compositor or the interface is still drawing is not
//! overwritten under it. The textures are created with the first picture and again whenever the
//! size changes (a captured window is resized, a camera switches its mode).

use crate::gpu::{Gpu, FORMAT};
use anyhow::{anyhow, bail, Result};
use gstreamer as gst;
use gstreamer_video as gst_video;
use gstreamer_video::prelude::*;
use std::sync::Arc;

pub const SLOTS: usize = 4;

/// Caps every video appsink of the engine asks for: 8-bit RGB with four bytes per pixel, in
/// whichever order it comes. A `videoconvert` in front then passes screens through untouched
/// (compositors hand out BGRx) instead of reordering every pixel on the CPU – the texture's
/// format tells the graphics card the order.
pub const VIDEO_CAPS: &str = "video/x-raw,format=(string){RGBA,BGRA,RGBx,BGRx}";

/// The texture format for a pixel order, and whether its fourth byte is padding rather than
/// opacity (it then has to be set: the compositor multiplies by it).
fn layout(format: gst_video::VideoFormat) -> Option<(wgpu::TextureFormat, bool)> {
    use gst_video::VideoFormat::*;
    match format {
        Rgba => Some((FORMAT, false)),
        Rgbx => Some((FORMAT, true)),
        Bgra => Some((wgpu::TextureFormat::Bgra8UnormSrgb, false)),
        Bgrx => Some((wgpu::TextureFormat::Bgra8UnormSrgb, true)),
        _ => None,
    }
}

#[derive(Default)]
pub struct FrameUploader {
    ring: Vec<Arc<wgpu::Texture>>,
    /// Width, height, format and "padded" the ring was made for
    made_for: Option<(u32, u32, wgpu::TextureFormat, bool)>,
    next: usize,
    /// Halve width and height on the way (large screens: a quarter of the upload)
    pub halve: bool,
    scratch: Vec<u8>,
    /// Makes padded pictures opaque on the graphics card, built when first needed
    opaque: Option<(wgpu::TextureFormat, wgpu::RenderPipeline)>,
}

impl FrameUploader {
    pub fn halved(halve: bool) -> FrameUploader {
        FrameUploader { halve, ..Default::default() }
    }

    /// Upload the picture of a sample; returns the texture it now lives in.
    pub fn upload(&mut self, gpu: &Gpu, sample: &gst::Sample) -> Result<Arc<wgpu::Texture>> {
        let caps = sample.caps().ok_or_else(|| anyhow!("sample without caps"))?;
        let buffer = sample.buffer().ok_or_else(|| anyhow!("sample without buffer"))?;
        let info = gst_video::VideoInfo::from_caps(caps)?;
        let Some((format, padded)) = layout(info.format()) else { bail!("unexpected video format {:?}", info.format()) };
        let frame = gst_video::VideoFrameRef::from_buffer_ref_readable(buffer, &info).map_err(|_| anyhow!("unreadable video buffer"))?;
        let (width, height) = (info.width(), info.height());
        let stride = frame.plane_stride()[0] as usize;
        let data = frame.plane_data(0)?;
        if width == 0 || height == 0 || stride < width as usize * 4 || data.len() < stride * (height as usize - 1) + width as usize * 4 {
            bail!("malformed video buffer");
        }
        if self.halve && width >= 2 && height >= 2 {
            // Averaging touches every pixel anyway: the padding is made opaque on the way
            let (w, h) = (width / 2, height / 2);
            let mut scratch = std::mem::take(&mut self.scratch);
            halve(data, stride, w as usize, h as usize, padded, &mut scratch);
            let texture = self.write(gpu, &scratch, w as usize * 4, w, h, format, false);
            self.scratch = scratch;
            Ok(texture)
        } else {
            Ok(self.write(gpu, data, stride, width, height, format, padded))
        }
    }

    /// Upload tightly packed RGBA pixels.
    pub fn upload_pixels(&mut self, gpu: &Gpu, pixels: &[u8], width: u32, height: u32) -> Result<Arc<wgpu::Texture>> {
        if width == 0 || height == 0 || pixels.len() < (width * height * 4) as usize {
            bail!("malformed picture");
        }
        Ok(self.write(gpu, pixels, width as usize * 4, width, height, FORMAT, false))
    }

    /// `padded`: the fourth byte of each pixel is padding, not opacity. It is overwritten on the
    /// graphics card after the upload – one small pass there instead of a second pass over the
    /// whole picture here, which for a screen cost as much as the upload itself.
    #[allow(clippy::too_many_arguments)]
    fn write(&mut self, gpu: &Gpu, data: &[u8], stride: usize, width: u32, height: u32, format: wgpu::TextureFormat, padded: bool) -> Arc<wgpu::Texture> {
        if self.made_for != Some((width, height, format, padded)) || self.ring.is_empty() {
            self.ring = (0..SLOTS).map(|_| Arc::new(source_texture(gpu, width, height, format, padded))).collect();
            self.made_for = Some((width, height, format, padded));
            self.next = 0;
        }
        let texture = self.ring[self.next].clone();
        self.next = (self.next + 1) % self.ring.len();
        gpu.queue.write_texture(
            wgpu::TexelCopyTextureInfo { texture: &texture, mip_level: 0, origin: wgpu::Origin3d::ZERO, aspect: wgpu::TextureAspect::All },
            data,
            wgpu::TexelCopyBufferLayout { offset: 0, bytes_per_row: Some(stride as u32), rows_per_image: Some(height) },
            wgpu::Extent3d { width, height, depth_or_array_layers: 1 },
        );
        if padded {
            if self.opaque.as_ref().map(|(f, _)| *f) != Some(format) {
                self.opaque = Some((format, opaque_pipeline(gpu, format)));
            }
            let view = texture.create_view(&wgpu::TextureViewDescriptor::default());
            let mut encoder = gpu.device.create_command_encoder(&wgpu::CommandEncoderDescriptor { label: Some("opaque") });
            {
                let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                    label: Some("opaque"),
                    color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                        view: &view,
                        resolve_target: None,
                        ops: wgpu::Operations { load: wgpu::LoadOp::Load, store: wgpu::StoreOp::Store },
                    })],
                    depth_stencil_attachment: None,
                    timestamp_writes: None,
                    occlusion_query_set: None,
                });
                pass.set_pipeline(&self.opaque.as_ref().unwrap().1);
                pass.draw(0..3, 0..1);
            }
            // Carries out the write above as well
            gpu.queue.submit([encoder.finish()]);
        } else {
            // Writes are carried out with the next submission; do not wait for somebody else's.
            gpu.queue.submit([]);
        }
        texture
    }
}

/// A texture a source picture is uploaded into. `renderable`: it will also be drawn into (to
/// make it opaque).
pub fn source_texture(gpu: &Gpu, width: u32, height: u32, format: wgpu::TextureFormat, renderable: bool) -> wgpu::Texture {
    let mut usage = wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST;
    if renderable {
        usage |= wgpu::TextureUsages::RENDER_ATTACHMENT;
    }
    // COPY_SRC: so a picture can be read back (tests, snapshots)
    usage |= wgpu::TextureUsages::COPY_SRC;
    gpu.device.create_texture(&wgpu::TextureDescriptor {
        label: Some("source"),
        size: wgpu::Extent3d { width, height, depth_or_array_layers: 1 },
        mip_level_count: 1,
        sample_count: 1,
        dimension: wgpu::TextureDimension::D2,
        format,
        usage,
        view_formats: &[],
    })
}

/// A pass over the whole texture that writes nothing but full opacity.
fn opaque_pipeline(gpu: &Gpu, format: wgpu::TextureFormat) -> wgpu::RenderPipeline {
    const SHADER: &str = "
        @vertex fn vs(@builtin(vertex_index) i: u32) -> @builtin(position) vec4<f32> {
            // One triangle covering the whole target
            let x = f32(i32(i & 1u) * 4 - 1);
            let y = f32(i32(i >> 1u) * 4 - 1);
            return vec4<f32>(x, y, 0.0, 1.0);
        }
        @fragment fn fs() -> @location(0) vec4<f32> {
            return vec4<f32>(0.0, 0.0, 0.0, 1.0);
        }";
    let shader = gpu.device.create_shader_module(wgpu::ShaderModuleDescriptor { label: Some("opaque"), source: wgpu::ShaderSource::Wgsl(SHADER.into()) });
    gpu.device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
        label: Some("opaque"),
        layout: None,
        vertex: wgpu::VertexState { module: &shader, entry_point: Some("vs"), buffers: &[], compilation_options: Default::default() },
        fragment: Some(wgpu::FragmentState {
            module: &shader,
            entry_point: Some("fs"),
            // Colour stays as uploaded: only the alpha channel is written
            targets: &[Some(wgpu::ColorTargetState { format, blend: None, write_mask: wgpu::ColorWrites::ALPHA })],
            compilation_options: Default::default(),
        }),
        primitive: Default::default(),
        depth_stencil: None,
        multisample: Default::default(),
        multiview: None,
        cache: None,
    })
}

/// Average 2×2 pixels into one. `out` ends up `w * h * 4` bytes, tightly packed. `padded`: the
/// fourth byte is padding, the result is opaque.
fn halve(src: &[u8], stride: usize, w: usize, h: usize, padded: bool, out: &mut Vec<u8>) {
    out.resize(w * h * 4, 0);
    for y in 0..h {
        let top = &src[2 * y * stride..];
        let bottom = &src[(2 * y + 1) * stride..];
        let row = &mut out[y * w * 4..(y + 1) * w * 4];
        for x in 0..w {
            let i = x * 8;
            for c in 0..4 {
                let sum = top[i + c] as u32 + top[i + 4 + c] as u32 + bottom[i + c] as u32 + bottom[i + 4 + c] as u32;
                row[x * 4 + c] = ((sum + 2) / 4) as u8;
            }
            if padded {
                row[x * 4 + 3] = 255;
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn halving_averages_blocks_and_ignores_padding() {
        // 4×2 pixels with a stride of 20 bytes (4 bytes of padding per row)
        let mut src = vec![0u8; 40];
        let px = |v: u8| [v, v, v, 255];
        for (x, v) in [(0, 10), (1, 30), (2, 100), (3, 200)] {
            src[x * 4..x * 4 + 4].copy_from_slice(&px(v));
        }
        for (x, v) in [(0, 20), (1, 40), (2, 100), (3, 200)] {
            src[20 + x * 4..20 + x * 4 + 4].copy_from_slice(&px(v));
        }
        src[16..20].copy_from_slice(&[9, 9, 9, 9]);
        let mut out = Vec::new();
        halve(&src, 20, 2, 1, false, &mut out);
        assert_eq!(out, vec![25, 25, 25, 255, 150, 150, 150, 255]);
        // The same pixels with their fourth byte as padding: opaque whatever was there
        for x in 0..4 {
            src[x * 4 + 3] = 3;
            src[20 + x * 4 + 3] = 3;
        }
        halve(&src, 20, 2, 1, true, &mut out);
        assert_eq!(out, vec![25, 25, 25, 255, 150, 150, 150, 255]);
    }

    #[test]
    fn pixel_orders_map_to_texture_formats() {
        use gst_video::VideoFormat;
        assert_eq!(layout(VideoFormat::Rgba), Some((wgpu::TextureFormat::Rgba8UnormSrgb, false)));
        assert_eq!(layout(VideoFormat::Bgrx), Some((wgpu::TextureFormat::Bgra8UnormSrgb, true)));
        assert_eq!(layout(VideoFormat::Bgra), Some((wgpu::TextureFormat::Bgra8UnormSrgb, false)));
        assert_eq!(layout(VideoFormat::I420), None);
    }

    /// On a real graphics card (skipped where there is none): a screen picture as compositors
    /// deliver it – blue, green, red, padding, with padded rows – arrives with its colours in
    /// place and fully opaque.
    #[test]
    fn padded_pictures_arrive_opaque_and_in_order() {
        let Ok(gpu) = Gpu::new() else { return };
        gst::init().unwrap();
        let (w, h, stride) = (6usize, 4usize, 32usize);
        let mut pixels = vec![0u8; stride * h];
        for y in 0..h {
            for x in 0..w {
                // B, G, R, then a padding byte that is anything but 255
                pixels[y * stride + x * 4..y * stride + x * 4 + 4].copy_from_slice(&[(x * 40) as u8, (y * 60) as u8, 200, (x + y) as u8]);
            }
        }
        for format in ["BGRx", "RGBx", "BGRA"] {
            let info = gst_video::VideoInfo::builder(format.parse().unwrap(), w as u32, h as u32).build().unwrap();
            let mut buffer = gst::Buffer::from_mut_slice(pixels.clone());
            gst_video::VideoMeta::add_full(buffer.get_mut().unwrap(), gst_video::VideoFrameFlags::empty(), info.format(), w as u32, h as u32, &[0], &[stride as i32]).unwrap();
            let sample = gst::Sample::builder().buffer(&buffer).caps(&info.to_caps().unwrap()).build();
            let mut uploader = FrameUploader::default();
            let texture = uploader.upload(&gpu, &sample).unwrap();
            let back = crate::compositor::readback(&gpu, &texture);
            for y in 0..h {
                for x in 0..w {
                    let got = &back[(y * w + x) * 4..(y * w + x) * 4 + 4];
                    // Read back in the texture's own byte order, which is the order uploaded
                    let alpha = if format == "BGRA" { (x + y) as u8 } else { 255 };
                    assert_eq!(got, [(x * 40) as u8, (y * 60) as u8, 200, alpha], "{format} at {x},{y}");
                }
            }
        }
    }
}
