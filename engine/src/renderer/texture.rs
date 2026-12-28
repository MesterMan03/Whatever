use crate::cooking::{Color, Filter, Pixels, Recipe, Wrap};
use crate::vfs::{Vfs, VfsPath};
use anyhow::{Context, Result, ensure};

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
    let uri = path.as_string();
    let material = vfs.cooking().and_then(|a| a.materials.get(&uri));
    let recipe = material
        .map(|m| m.settings)
        .or_else(|| vfs.cooking()?.textures.get(&uri).copied())
        .unwrap_or_default();
    let pixels = if let Some(assets) = vfs.cooking() {
        let image = material.and_then(|m| m.texture.as_deref()).unwrap_or(&uri);
        assets.pixels(vfs, image, recipe)?
    } else {
        Pixels::import(
            &vfs.read(path).with_context(|| format!("reading {uri}"))?,
            recipe,
        )?
    };
    cooked(device, queue, &pixels, recipe)
}

pub(super) fn sampler(device: &wgpu::Device, recipe: Recipe) -> wgpu::Sampler {
    use wgpu::{AddressMode, FilterMode};
    let address = match recipe.wrap {
        Wrap::Clamp => AddressMode::ClampToEdge,
        Wrap::Mirror => AddressMode::MirrorRepeat,
        Wrap::Repeat => AddressMode::Repeat,
    };
    let filter = if recipe.filter == Filter::Nearest {
        FilterMode::Nearest
    } else {
        FilterMode::Linear
    };
    device.create_sampler(&wgpu::SamplerDescriptor {
        address_mode_u: address,
        address_mode_v: address,
        mag_filter: if recipe.filter == Filter::Legacy {
            FilterMode::Nearest
        } else {
            filter
        },
        min_filter: filter,
        mipmap_filter: filter,
        anisotropy_clamp: if recipe.filter == Filter::Anisotropic {
            4
        } else {
            1
        },
        ..Default::default()
    })
}

pub(super) fn allocate(
    device: &wgpu::Device,
    size: [u32; 2],
    levels: u32,
    layers: u32,
    recipe: Recipe,
) -> Result<wgpu::Texture> {
    let limits = device.limits();
    ensure!(
        size[0].max(size[1]) <= limits.max_texture_dimension_2d
            && layers <= limits.max_texture_array_layers,
        "texture {}x{} x {layers} exceeds device limits",
        size[0],
        size[1]
    );
    let format = match recipe.color {
        Color::Srgb => wgpu::TextureFormat::Rgba8UnormSrgb,
        Color::Linear => wgpu::TextureFormat::Rgba8Unorm,
    };
    let mut image = super::gpu::Image::writable(size, format);
    image.layers = layers;
    image.mip_levels = levels;
    Ok(image.create(device, "cooked texture", &[]))
}

pub(super) fn write_levels(
    queue: &wgpu::Queue,
    texture: &wgpu::Texture,
    layer: u32,
    pixels: &Pixels,
) -> Result<()> {
    ensure!(
        pixels.size == [texture.width(), texture.height()]
            && pixels.levels == texture.mip_level_count()
            && layer < texture.depth_or_array_layers(),
        "incompatible cached texture shape"
    );
    let [mut width, mut height] = pixels.size;
    let mut offset = 0;
    for mip_level in 0..pixels.levels {
        let bytes = (width * height * 4) as usize;
        let level = pixels
            .data
            .get(offset..offset + bytes)
            .context("truncated texture level")?;
        queue.write_texture(
            wgpu::TexelCopyTextureInfo {
                texture,
                mip_level,
                origin: wgpu::Origin3d {
                    x: 0,
                    y: 0,
                    z: layer,
                },
                aspect: wgpu::TextureAspect::All,
            },
            level,
            wgpu::TexelCopyBufferLayout {
                offset: 0,
                bytes_per_row: Some(width * 4),
                rows_per_image: Some(height),
            },
            wgpu::Extent3d {
                width,
                height,
                depth_or_array_layers: 1,
            },
        );
        offset += bytes;
        width = (width / 2).max(1);
        height = (height / 2).max(1);
    }
    Ok(())
}

pub(super) fn cooked(
    device: &wgpu::Device,
    queue: &wgpu::Queue,
    pixels: &Pixels,
    recipe: Recipe,
) -> Result<GpuTexture> {
    let texture = allocate(device, pixels.size, pixels.levels, 1, recipe)?;
    write_levels(queue, &texture, 0, pixels)?;
    Ok(GpuTexture {
        view: texture.create_view(&Default::default()),
        sampler: sampler(device, recipe),
    })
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
    let texture =
        super::gpu::Image::writable([width, height], format).create(device, "rgba_texture", &[]);
    super::gpu::write_image(queue, &texture, [0, 0], [width, height], pixels);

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
