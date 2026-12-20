//! Headless GPU: one wgpu device, one vello renderer, and a cached target
//! texture with readback. Preview and export both come through here (plan P10).

use crate::{RenderError, RenderResult};
use vello::wgpu;

pub struct Gpu {
    pub device: wgpu::Device,
    pub queue: wgpu::Queue,
    pub adapter_info: wgpu::AdapterInfo,
    renderer: vello::Renderer,
    target: Option<Target>,
}

struct Target {
    size: (u32, u32),
    texture: wgpu::Texture,
    view: wgpu::TextureView,
    buffer: wgpu::Buffer,
    padded_row: u32,
}

impl Gpu {
    /// Pick the best adapter; falls back to a software adapter (CI, no GPU).
    pub fn new() -> RenderResult<Self> {
        let instance =
            wgpu::Instance::new(wgpu::InstanceDescriptor::new_without_display_handle_from_env());
        let adapter = pollster::block_on(instance.request_adapter(&wgpu::RequestAdapterOptions {
            power_preference: wgpu::PowerPreference::HighPerformance,
            ..Default::default()
        }))
        .or_else(|_| {
            pollster::block_on(instance.request_adapter(&wgpu::RequestAdapterOptions {
                force_fallback_adapter: true,
                ..Default::default()
            }))
        })
        .map_err(|e| RenderError::Gpu(format!("no GPU adapter: {e}")))?;
        let adapter_info = adapter.get_info();
        let (device, queue) = pollster::block_on(adapter.request_device(&wgpu::DeviceDescriptor {
            label: Some("framehand"),
            required_limits: adapter.limits(),
            ..Default::default()
        }))
        .map_err(|e| RenderError::Gpu(format!("device: {e}")))?;
        let renderer = vello::Renderer::new(
            &device,
            vello::RendererOptions {
                use_cpu: false,
                antialiasing_support: vello::AaSupport::area_only(),
                num_init_threads: None,
                pipeline_cache: None,
            },
        )
        .map_err(|e| RenderError::Gpu(format!("vello: {e:?}")))?;
        Ok(Self {
            device,
            queue,
            adapter_info,
            renderer,
            target: None,
        })
    }

    /// e.g. "NVIDIA GeForce RTX 4070 (Dx12)".
    pub fn describe(&self) -> String {
        format!(
            "{} ({:?})",
            self.adapter_info.name, self.adapter_info.backend
        )
    }

    fn target(&mut self, size: (u32, u32)) -> &Target {
        if self.target.as_ref().map(|t| t.size) != Some(size) {
            let texture = self.device.create_texture(&wgpu::TextureDescriptor {
                label: Some("frame"),
                size: wgpu::Extent3d {
                    width: size.0,
                    height: size.1,
                    depth_or_array_layers: 1,
                },
                mip_level_count: 1,
                sample_count: 1,
                dimension: wgpu::TextureDimension::D2,
                format: wgpu::TextureFormat::Rgba8Unorm,
                usage: wgpu::TextureUsages::STORAGE_BINDING | wgpu::TextureUsages::COPY_SRC,
                view_formats: &[],
            });
            let view = texture.create_view(&Default::default());
            let padded_row = (size.0 * 4).div_ceil(256) * 256;
            let buffer = self.device.create_buffer(&wgpu::BufferDescriptor {
                label: Some("readback"),
                size: (padded_row * size.1) as u64,
                usage: wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::MAP_READ,
                mapped_at_creation: false,
            });
            self.target = Some(Target {
                size,
                texture,
                view,
                buffer,
                padded_row,
            });
        }
        self.target.as_ref().expect("just set")
    }

    /// Render a scene and read the pixels back as RGBA.
    pub fn render(&mut self, scene: &vello::Scene, size: (u32, u32)) -> RenderResult<Vec<u8>> {
        self.target(size);
        let t = self.target.as_ref().expect("target");
        let params = vello::RenderParams {
            base_color: vello::peniko::Color::from_rgba8(0, 0, 0, 255),
            width: size.0,
            height: size.1,
            antialiasing_method: vello::AaConfig::Area,
        };
        self.renderer
            .render_to_texture(&self.device, &self.queue, scene, &t.view, &params)
            .map_err(|e| RenderError::Gpu(format!("render: {e:?}")))?;
        let mut enc = self.device.create_command_encoder(&Default::default());
        enc.copy_texture_to_buffer(
            t.texture.as_image_copy(),
            wgpu::TexelCopyBufferInfo {
                buffer: &t.buffer,
                layout: wgpu::TexelCopyBufferLayout {
                    offset: 0,
                    bytes_per_row: Some(t.padded_row),
                    rows_per_image: Some(size.1),
                },
            },
            wgpu::Extent3d {
                width: size.0,
                height: size.1,
                depth_or_array_layers: 1,
            },
        );
        self.queue.submit([enc.finish()]);
        let slice = t.buffer.slice(..);
        slice.map_async(wgpu::MapMode::Read, |_| {});
        self.device
            .poll(wgpu::PollType::wait_indefinitely())
            .map_err(|e| RenderError::Gpu(format!("poll: {e:?}")))?;
        let mut out = Vec::with_capacity((size.0 * size.1 * 4) as usize);
        {
            let data = slice
                .get_mapped_range()
                .map_err(|e| RenderError::Gpu(format!("map: {e:?}")))?;
            for row in 0..size.1 {
                let s = (row * t.padded_row) as usize;
                out.extend_from_slice(&data[s..s + (size.0 * 4) as usize]);
            }
        }
        t.buffer.unmap();
        Ok(out)
    }
}
