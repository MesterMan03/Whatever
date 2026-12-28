//! Opt-in group 1. Conventional shaders and camera surfaces keep their original
//! layout. One array, sampler, auxiliary 2D image and table are shared per asset.
use super::{
    CpuMesh, RenderContext,
    scene::MeshBatch,
    texture::{self, GpuTexture},
};
use crate::{
    cooking::{Assets, Material, Recipe},
    vfs::Vfs,
};
use anyhow::{Context, Result};
use std::{collections::HashMap, sync::Arc};
use wgpu::{BindGroup, BindGroupLayout, Device, util::DeviceExt};

pub(super) use crate::cooking::{resolve_material as resolve, uses_array, uses_atlas};

pub(super) fn layout(device: &Device) -> BindGroupLayout {
    use wgpu::{BindGroupLayoutEntry, BindingType, ShaderStages, TextureViewDimension};
    let image = |binding, view_dimension| BindGroupLayoutEntry {
        binding,
        visibility: ShaderStages::FRAGMENT,
        ty: BindingType::Texture {
            sample_type: wgpu::TextureSampleType::Float { filterable: true },
            view_dimension,
            multisampled: false,
        },
        count: None,
    };
    device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
        label: Some("material array"),
        entries: &[
            image(0, TextureViewDimension::D2Array),
            BindGroupLayoutEntry {
                binding: 1,
                visibility: ShaderStages::FRAGMENT,
                ty: BindingType::Sampler(wgpu::SamplerBindingType::Filtering),
                count: None,
            },
            image(2, TextureViewDimension::D2),
            BindGroupLayoutEntry {
                binding: 3,
                visibility: ShaderStages::VERTEX_FRAGMENT,
                ty: BindingType::Buffer {
                    ty: wgpu::BufferBindingType::Uniform,
                    has_dynamic_offset: false,
                    min_binding_size: wgpu::BufferSize::new(4096),
                },
                count: None,
            },
        ],
    })
}

pub(super) struct Array {
    pub main: BindGroup,
    pub basic_reflection: BindGroup,
}

fn array(ctx: &RenderContext<'_>, vfs: &dyn Vfs, assets: &Assets, mat: &Material) -> Result<Array> {
    let device = ctx.device;
    let recipe = mat.settings;
    let [w, h] = recipe.size.context("missing material array size")?;
    let levels = if recipe.mipmaps {
        w.max(h).ilog2() + 1
    } else {
        1
    };
    let image = texture::allocate(device, [w, h], levels, mat.layers.len() as u32, recipe)?;
    let mut parameters = [[0f32; 4]; 256];
    for (i, layer) in mat.layers.iter().enumerate() {
        let pixels = assets.pixels(vfs, &layer.texture, recipe)?;
        texture::write_levels(ctx.queue, &image, i as u32, &pixels)?;
        parameters[i] = layer.parameters;
    }
    let table = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
        label: Some("material parameters"),
        contents: bytemuck::cast_slice(&parameters),
        usage: wgpu::BufferUsages::UNIFORM,
    });
    let aux = if let Some(uri) = &mat.auxiliary {
        let pixels = assets.pixels(vfs, uri, Recipe::default())?;
        texture::cooked(device, ctx.queue, &pixels, Recipe::default())?
    } else {
        texture::create_from_pixels(device, ctx.queue, &[255; 4], 1, 1)
    };
    let view = image.create_view(&wgpu::TextureViewDescriptor {
        dimension: Some(wgpu::TextureViewDimension::D2Array),
        ..Default::default()
    });
    // A standard reflection fragment samples the first layer. Materials with
    // custom reflection fragments see the full array and parameters.
    let first = GpuTexture {
        view: image.create_view(&wgpu::TextureViewDescriptor {
            dimension: Some(wgpu::TextureViewDimension::D2),
            array_layer_count: Some(1),
            ..Default::default()
        }),
        sampler: texture::sampler(device, recipe),
    };
    let entries = [
        wgpu::BindGroupEntry {
            binding: 0,
            resource: wgpu::BindingResource::TextureView(&view),
        },
        wgpu::BindGroupEntry {
            binding: 1,
            resource: wgpu::BindingResource::Sampler(&first.sampler),
        },
        wgpu::BindGroupEntry {
            binding: 2,
            resource: wgpu::BindingResource::TextureView(&aux.view),
        },
        wgpu::BindGroupEntry {
            binding: 3,
            resource: table.as_entire_binding(),
        },
    ];
    let main = device.create_bind_group(&wgpu::BindGroupDescriptor {
        label: Some("cooked material"),
        layout: &layout(device),
        entries: &entries,
    });
    Ok(Array {
        main,
        basic_reflection: first.bind_group(device, ctx.bgl),
    })
}

#[derive(Default)]
pub(super) struct Resources {
    arrays: HashMap<String, std::sync::Weak<Array>>,
    surfaces: HashMap<String, HashMap<String, BindGroup>>,
    sprites: HashMap<String, (Arc<BindGroup>, [f32; 4])>,
}

impl Resources {
    pub fn array(
        &mut self,
        ctx: &RenderContext<'_>,
        vfs: &dyn Vfs,
        uri: &str,
        mat: &Material,
    ) -> Result<Arc<Array>> {
        if let Some(binding) = self.arrays.get(uri).and_then(|b| b.upgrade()) {
            return Ok(binding);
        }
        let assets = vfs.cooking().context("missing material registry")?;
        let binding = Arc::new(array(ctx, vfs, assets, mat)?);
        self.arrays.insert(uri.to_owned(), Arc::downgrade(&binding));
        Ok(binding)
    }

    pub fn slots(
        &mut self,
        ctx: &RenderContext<'_>,
        vfs: &dyn Vfs,
        uri: &str,
        mat: &Material,
        names: &[Option<String>],
        base: &[BindGroup],
    ) -> Result<Arc<[BindGroup]>> {
        let assets = vfs.cooking().context("missing material registry")?;
        let textures = self.surfaces.entry(uri.to_owned()).or_default();
        let mut result = Vec::with_capacity(base.len());
        for (i, original) in base.iter().enumerate() {
            let Some(path) = names[i]
                .as_ref()
                .and_then(|n| mat.slots.get(n))
                .or(mat.texture.as_ref())
                .map(String::as_str)
                .or_else(|| mat.grid.as_ref().map(|_| uri))
            else {
                result.push(original.clone());
                continue;
            };
            if let Some(binding) = textures.get(path) {
                result.push(binding.clone());
                continue;
            }
            let pixels = assets.pixels(vfs, path, mat.settings)?;
            let texture = texture::cooked(ctx.device, ctx.queue, &pixels, mat.settings)?;
            let binding = texture.bind_group(ctx.device, ctx.bgl);
            textures.insert(path.to_owned(), binding.clone());
            result.push(binding);
        }
        Ok(result.into())
    }

    pub fn sprite(
        &mut self,
        ctx: &RenderContext<'_>,
        vfs: &dyn Vfs,
        uri: &str,
    ) -> Result<Option<(Arc<BindGroup>, [f32; 4])>> {
        let Some(assets) = vfs.cooking() else {
            return Ok(None);
        };
        let Some(&index) = assets.regions.get(uri) else {
            return Ok(None);
        };
        if !self.sprites.contains_key(uri) {
            let (atlas, inputs, recipe) = assets.atlas(vfs, index)?;
            let pages = atlas
                .pages
                .iter()
                .map(|pixels| {
                    let tex = texture::cooked(ctx.device, ctx.queue, pixels, recipe)?;
                    Ok(Arc::new(tex.bind_group(ctx.device, ctx.bgl)))
                })
                .collect::<Result<Vec<_>>>()?;
            for (name, region) in inputs.iter().zip(atlas.regions) {
                self.sprites.insert(
                    name.clone(),
                    (
                        pages[region.page].clone(),
                        region.uv(atlas.pages[region.page].size),
                    ),
                );
            }
        }
        Ok(self.sprites.get(uri).cloned())
    }
}

/// Map named glTF material slots into one game-reserved vertex channel only
/// when requested. An unnamed primitive can already contain authored layer IDs.
pub(super) fn map_layers(mesh: &mut CpuMesh, mat: &Material) -> Result<()> {
    let Some(channel) = mat.layer_channel else {
        return Ok(());
    };
    for primitive in &mesh.primitives {
        let layer = mesh.materials[primitive.material]
            .name
            .as_deref()
            .map(|name| mat.layer(name))
            .transpose()?;
        for &idx in &mesh.indices[primitive.indices.start as usize..primitive.indices.end as usize]
        {
            let value = &mut mesh.vertices[idx as usize].color[channel];
            if let Some(index) = layer {
                *value = index as f32 / 255.;
            } else if (*value * 255.).round() as usize >= mat.layers.len() || *value < 0. {
                // In particular, unpainted geometry defaults to opaque white.
                *value = 0.;
            }
        }
    }
    Ok(())
}

pub(super) fn batches(mesh: &CpuMesh, merge: bool) -> Arc<[MeshBatch]> {
    let mut batches: Vec<MeshBatch> = Vec::new();
    for p in &mesh.primitives {
        let back_cull = !mesh.materials[p.material].double_sided;
        if merge
            && let Some(prev) = batches.last_mut()
            && prev.back_cull == back_cull
            && prev.indices.end == p.indices.start
        {
            prev.indices.end = p.indices.end;
        } else {
            batches.push(MeshBatch {
                indices: p.indices.clone(),
                material: p.material,
                back_cull,
            });
        }
    }
    batches.into()
}
