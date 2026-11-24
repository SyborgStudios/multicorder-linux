//! Try to build a full-screen pipeline from a WGSL file with the layout of the effects shader
//! (uniform, texture, sampler, texture) – for finding out what a graphics driver chokes on.
//! `cargo run -p mc-engine --example shader_probe -- file.wgsl [vs] [fs]`
fn main() -> anyhow::Result<()> {
    let mut args = std::env::args().skip(1);
    let path = args.next().ok_or_else(|| anyhow::anyhow!("usage: shader_probe file.wgsl [vs] [fs]"))?;
    let (vs, fs) = (args.next().unwrap_or("vs".into()), args.next().unwrap_or("fs".into()));
    let source = std::fs::read_to_string(&path)?;
    let gpu = mc_engine::gpu::Gpu::new()?;
    let lost = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false));
    let l = lost.clone();
    gpu.device.set_device_lost_callback(move |reason, message| {
        l.store(true, std::sync::atomic::Ordering::SeqCst);
        eprintln!("DEVICE LOST: {reason:?} {message}");
    });
    gpu.device.on_uncaptured_error(Box::new(|e| eprintln!("ERROR: {e}")));
    let d = &gpu.device;
    let shader = d.create_shader_module(wgpu::ShaderModuleDescriptor { label: Some("probe"), source: wgpu::ShaderSource::Wgsl(source.into()) });
    let tex = |binding| wgpu::BindGroupLayoutEntry {
        binding,
        visibility: wgpu::ShaderStages::FRAGMENT,
        ty: wgpu::BindingType::Texture { sample_type: wgpu::TextureSampleType::Float { filterable: true }, view_dimension: wgpu::TextureViewDimension::D2, multisampled: false },
        count: None,
    };
    let layout = d.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
        label: Some("probe"),
        entries: &[
            wgpu::BindGroupLayoutEntry { binding: 0, visibility: wgpu::ShaderStages::FRAGMENT, ty: wgpu::BindingType::Buffer { ty: wgpu::BufferBindingType::Uniform, has_dynamic_offset: false, min_binding_size: None }, count: None },
            tex(1),
            wgpu::BindGroupLayoutEntry { binding: 2, visibility: wgpu::ShaderStages::FRAGMENT, ty: wgpu::BindingType::Sampler(wgpu::SamplerBindingType::Filtering), count: None },
            tex(3),
        ],
    });
    let pl = d.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor { label: Some("probe"), bind_group_layouts: &[&layout], push_constant_ranges: &[] });
    let _pipeline = d.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
        label: Some("probe"),
        layout: Some(&pl),
        vertex: wgpu::VertexState { module: &shader, entry_point: Some(&vs), buffers: &[], compilation_options: Default::default() },
        fragment: Some(wgpu::FragmentState {
            module: &shader,
            entry_point: Some(&fs),
            targets: &[Some(wgpu::ColorTargetState { format: mc_engine::gpu::FORMAT, blend: None, write_mask: wgpu::ColorWrites::ALL })],
            compilation_options: Default::default(),
        }),
        primitive: Default::default(),
        depth_stencil: None,
        multisample: Default::default(),
        multiview: None,
        cache: None,
    });
    d.poll(wgpu::Maintain::Wait);
    println!("{path}: {}", if lost.load(std::sync::atomic::Ordering::SeqCst) { "FAILED" } else { "ok" });
    Ok(())
}
