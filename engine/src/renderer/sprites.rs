//! Per-camera sprite streams. Legacy shaders keep their four world-space
//! vertices and local vertex indices. Instanced shaders share a unit quad.
use super::{
    Scene, Vertex, WgpuContext,
    instancing::{Instance, Mode, upload},
    scene::build_vertices,
    surfaces::PanelSurfaces,
    visibility::Frustum,
};
use crate::ecs::Transform;
use std::ops::Range;
use wgpu::util::DeviceExt;

#[derive(Default)]
pub(super) struct Stream {
    pub indices: Option<wgpu::Buffer>,
    pub vertices: Option<wgpu::Buffer>,
    pub instances: Option<wgpu::Buffer>,
    quads: Vec<[Vertex; 4]>,
    transforms: Vec<Instance>,
}

pub(super) struct Draw<'a> {
    pub shader: &'a str,
    pub material: &'a wgpu::BindGroup,
    mode: Mode,
    pose: &'a Transform,
    uv_rect: [f32; 4],
    pub offset: u64,
    pub range: Range<u32>,
}
impl Draw<'_> {
    pub fn instanced(&self) -> bool {
        self.mode != Mode::Cpu
    }
}

impl Stream {
    pub fn prepare<'a>(
        &mut self,
        scene: &'a Scene,
        surfaces: &'a PanelSurfaces,
        secondary: bool,
        frustum: &Frustum,
        ctx: &WgpuContext,
    ) -> anyhow::Result<Vec<Draw<'a>>> {
        let mut draws: Vec<_> = scene
            .entity_sprites
            .iter()
            .filter(|(_, quad)| {
                quad.visible_in(secondary) && (!quad.cull || frustum.contains(quad.bounds))
            })
            .map(|(&id, quad)| Draw {
                shader: &quad.shader_path,
                material: quad
                    .feed_material
                    .as_ref()
                    .or_else(|| surfaces.material(id))
                    .unwrap_or(&quad.bind_group),
                mode: quad.mode,
                pose: &quad.transform,
                uv_rect: if quad.feed_material.is_some() || surfaces.material(id).is_some() {
                    [0., 0., 1., 1.]
                } else {
                    quad.uv_rect
                },
                offset: 0,
                range: 0..1,
            })
            .collect();
        if draws.is_empty() {
            return Ok(draws);
        }
        let device = &ctx.device;
        self.indices.get_or_insert_with(|| {
            device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
                label: Some("sprite indices"),
                contents: bytemuck::cast_slice(&[0u16, 1, 2, 0, 2, 3]),
                usage: wgpu::BufferUsages::INDEX,
            })
        });
        // One shader has one mode. Only opaque materials authorize reordering.
        draws.sort_by(|a, b| {
            a.shader.cmp(b.shader).then_with(|| {
                if a.mode == Mode::Opaque {
                    a.material.cmp(b.material)
                } else {
                    std::cmp::Ordering::Equal
                }
            })
        });
        self.quads.clear();
        self.quads.push(build_vertices(&Transform::default()));
        self.transforms.clear();
        for draw in &mut draws {
            if draw.instanced() {
                let mut instance = Instance::from(draw.pose);
                instance.data = draw.uv_rect;
                self.transforms.push(instance);
                let end = u32::try_from(self.transforms.len())?;
                draw.range = end - 1..end;
            } else {
                draw.offset = std::mem::size_of_val(self.quads.as_slice()) as u64;
                let mut vertices = build_vertices(draw.pose);
                let [x, y, w, h] = draw.uv_rect;
                for v in &mut vertices {
                    v.tex_coords = [x + w * v.tex_coords[0], y + h * v.tex_coords[1]];
                }
                self.quads.push(vertices);
            }
        }
        draws.dedup_by(|next, first| {
            if first.instanced() && first.shader == next.shader && first.material == next.material {
                first.range.end = next.range.end;
                return true;
            }
            false
        });
        if self.quads.len() > 1 || self.vertices.is_none() {
            upload(
                &mut self.vertices,
                bytemuck::cast_slice(&self.quads),
                device,
                &ctx.queue,
                "sprite vertices",
            )?;
        }
        upload(
            &mut self.instances,
            bytemuck::cast_slice(&self.transforms),
            device,
            &ctx.queue,
            "sprite instances",
        )?;
        Ok(draws)
    }
}
