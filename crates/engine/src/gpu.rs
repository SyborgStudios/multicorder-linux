//! The engine's wgpu device (Vulkan; OpenGL where there is no Vulkan). The interface uses the same
//! device, so previews and program pictures reach egui without a copy.
//!
//! With Vulkan the engine creates the device and hands it to the interface
//! (`egui_wgpu::WgpuSetup::Existing`). OpenGL ties a device to the window it draws into, so there
//! it is the other way round: the interface creates the device with its window and the engine is
//! built on it (`Gpu::from_parts`).

use anyhow::{anyhow, Result};
use std::sync::Arc;

pub struct Gpu {
    // Dropped in this order: queue, device, adapter, the instance last.
    pub queue: wgpu::Queue,
    pub device: wgpu::Device,
    pub adapter: wgpu::Adapter,
    /// None when the device came from somebody else, who then keeps the instance alive
    pub instance: Option<wgpu::Instance>,
}

/// Format of pictures inside the engine: 8-bit sRGB (sampling yields linear light).
pub const FORMAT: wgpu::TextureFormat = wgpu::TextureFormat::Rgba8UnormSrgb;

/// What `WGPU_BACKEND` asks for, if anything.
pub fn backends_from_env() -> Option<wgpu::Backends> {
    wgpu::Backends::from_env()
}

pub fn power_preference() -> wgpu::PowerPreference {
    wgpu::PowerPreference::from_env().unwrap_or(wgpu::PowerPreference::HighPerformance)
}

/// The device the engine asks for on an adapter.
pub fn device_descriptor(adapter: &wgpu::Adapter) -> wgpu::DeviceDescriptor<'static> {
    wgpu::DeviceDescriptor {
        label: Some("multicorder"),
        required_features: wgpu::Features::empty(),
        required_limits: wgpu::Limits::default().using_resolution(adapter.limits()),
        memory_hints: wgpu::MemoryHints::Performance,
    }
}

impl Gpu {
    /// A device of the engine's own: Vulkan, else OpenGL. Good for everything without a window;
    /// with a window see `with_backends` and `from_parts`.
    /// `WGPU_BACKEND=vulkan|gl` and `WGPU_POWER_PREF=low|high` override the choice, e.g. on
    /// machines with two graphics cards.
    pub fn new() -> Result<Arc<Gpu>> {
        Gpu::with_backends(backends_from_env().unwrap_or(wgpu::Backends::VULKAN | wgpu::Backends::GL))
    }

    pub fn with_backends(backends: wgpu::Backends) -> Result<Arc<Gpu>> {
        let instance = wgpu::Instance::new(&wgpu::InstanceDescriptor { backends, ..Default::default() });
        let adapter = pollster::block_on(instance.request_adapter(&wgpu::RequestAdapterOptions {
            power_preference: power_preference(),
            compatible_surface: None,
            force_fallback_adapter: false,
        }))
        .ok_or_else(|| anyhow!("No graphics adapter found (Vulkan or OpenGL ES 3 is needed)"))?;
        let (device, queue) = pollster::block_on(adapter.request_device(&device_descriptor(&adapter), None))?;
        Ok(Arc::new(Gpu { instance: Some(instance), adapter, device, queue }))
    }

    /// Build on a device somebody else created (the interface, with its window).
    pub fn from_parts(adapter: wgpu::Adapter, device: wgpu::Device, queue: wgpu::Queue) -> Arc<Gpu> {
        Arc::new(Gpu { instance: None, adapter, device, queue })
    }

    /// Name and backend of the adapter in use (for the self-test report).
    pub fn description(&self) -> String {
        let info = self.adapter.get_info();
        format!("{} ({:?})", info.name, info.backend)
    }
}
