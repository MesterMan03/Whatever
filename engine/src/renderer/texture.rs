use crate::vfs::{Vfs, VfsPath};
use anyhow::Context;

pub struct GpuTexture {
    pub view: wgpu::TextureView,
    pub sampler: wgpu::Sampler,
}

impl GpuTexture {
    pub fn bind_group(
        &self,
        device: &wgpu::Device,
        layout: &wgpu::BindGroupLayout,
    ) -> wgpu::BindGroup {
        device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("texture_bg"),
            layout,
            entries: &[
                wgpu::BindGroupEntry {
                    binding: 0,
                    resource: wgpu::BindingResource::TextureView(&self.view),
                },
                wgpu::BindGroupEntry {
                    binding: 1,
                    resource: wgpu::BindingResource::Sampler(&self.sampler),
                },
            ],
        })
    }
}

pub fn load_from_vfs(
    device: &wgpu::Device,
    queue: &wgpu::Queue,
    vfs: &dyn Vfs,
    path: &VfsPath,
) -> anyhow::Result<GpuTexture> {
    let bytes = vfs
        .read(path)
        .with_context(|| format!("reading {}", path.as_string()))?;
    let img = image::load_from_memory(&bytes).context("decode image")?;
    let rgba = img.to_rgba8();
    Ok(upload_rgba(
        device,
        queue,
        &rgba,
        rgba.dimensions(),
        wgpu::TextureFormat::Rgba8UnormSrgb,
        [wgpu::AddressMode::ClampToEdge; 2],
        wgpu::FilterMode::Nearest,
    ))
}

/// Upload a pre-rasterized RGBA bitmap as a GPU texture.
pub fn create_from_pixels(
    device: &wgpu::Device,
    queue: &wgpu::Queue,
    pixels: &[u8],
    width: u32,
    height: u32,
) -> GpuTexture {
    upload_rgba(
        device,
        queue,
        pixels,
        (width, height),
        wgpu::TextureFormat::Rgba8Unorm,
        [wgpu::AddressMode::ClampToEdge; 2],
        wgpu::FilterMode::Linear,
    )
}

pub(super) fn upload_rgba(
    device: &wgpu::Device,
    queue: &wgpu::Queue,
    pixels: &[u8],
    (width, height): (u32, u32),
    format: wgpu::TextureFormat,
    wrap: [wgpu::AddressMode; 2],
    mag_filter: wgpu::FilterMode,
) -> GpuTexture {
    let texture = device.create_texture(&wgpu::TextureDescriptor {
        label: Some("rgba_texture"),
        size: wgpu::Extent3d {
            width,
            height,
            depth_or_array_layers: 1,
        },
        mip_level_count: 1,
        sample_count: 1,
        dimension: wgpu::TextureDimension::D2,
        format,
        usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST,
        view_formats: &[],
    });

    queue.write_texture(
        wgpu::TexelCopyTextureInfo {
            texture: &texture,
            mip_level: 0,
            origin: wgpu::Origin3d::ZERO,
            aspect: wgpu::TextureAspect::All,
        },
        pixels,
        wgpu::TexelCopyBufferLayout {
            offset: 0,
            bytes_per_row: Some(4 * width),
            rows_per_image: Some(height),
        },
        wgpu::Extent3d {
            width,
            height,
            depth_or_array_layers: 1,
        },
    );

    let view = texture.create_view(&Default::default());
    let sampler = device.create_sampler(&wgpu::SamplerDescriptor {
        address_mode_u: wrap[0],
        address_mode_v: wrap[1],
        mag_filter,
        min_filter: wgpu::FilterMode::Linear,
        ..Default::default()
    });

    GpuTexture { view, sampler }
}
