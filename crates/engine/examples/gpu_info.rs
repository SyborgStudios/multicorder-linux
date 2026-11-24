//! Which graphics adapters wgpu finds and whether the engine's pipelines can be built on the one
//! it would use – with wgpu's own warnings and errors on the terminal.
//! `cargo run -p mc-engine --example gpu_info`

struct Stderr;

impl log::Log for Stderr {
    fn enabled(&self, m: &log::Metadata) -> bool {
        m.level() <= if std::env::var_os("MC_GPU_DEBUG").is_some() { log::Level::Trace } else { log::Level::Warn }
    }
    fn log(&self, r: &log::Record) {
        if self.enabled(r.metadata()) {
            eprintln!("[{} {}] {}", r.level(), r.target(), r.args());
        }
    }
    fn flush(&self) {}
}

fn main() -> anyhow::Result<()> {
    let _ = log::set_logger(&Stderr);
    log::set_max_level(if std::env::var_os("MC_GPU_DEBUG").is_some() { log::LevelFilter::Trace } else { log::LevelFilter::Warn });
    let instance = wgpu::Instance::new(&wgpu::InstanceDescriptor { backends: wgpu::Backends::all(), ..Default::default() });
    for a in instance.enumerate_adapters(wgpu::Backends::all()) {
        let i = a.get_info();
        println!("adapter: {} | {:?} | {:?} | driver {} {}", i.name, i.backend, i.device_type, i.driver, i.driver_info);
    }
    let gpu = mc_engine::gpu::Gpu::new()?;
    println!("in use: {}", gpu.description());
    gpu.device.set_device_lost_callback(|reason, message| eprintln!("DEVICE LOST: {reason:?} {message}"));
    let l = gpu.device.limits();
    println!("max texture {} px, max bind groups {}", l.max_texture_dimension_2d, l.max_bind_groups);
    let _compositor = mc_engine::compositor::Compositor::new(&gpu);
    println!("compositor pipelines: ok");
    gpu.device.poll(wgpu::Maintain::Wait);
    let _fx = mc_engine::effects::FxPipeline::new(&gpu);
    println!("effect pipelines: ok");
    Ok(())
}
