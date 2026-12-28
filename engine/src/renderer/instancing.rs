//! Opt-in GPU mesh instances. Opaque shaders may reorder within a pipeline.
//! Ordered shaders only merge neighbors in the existing submission order.
use super::scene::{MeshBatch, MeshDrawable};
use crate::ecs::Transform;
use bytemuck::{Pod, Zeroable};
use std::ops::Range;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(super) enum Mode {
    Cpu,
    Ordered,
    Opaque,
}
impl Mode {
    pub fn from_source(src: &[u8]) -> Self {
        match src
            .split(|c| *c == b'\n')
            .next()
            .unwrap_or_default()
            .trim_ascii()
        {
            b"// whatever:instanced" => Self::Ordered,
            b"// whatever:instanced-opaque" => Self::Opaque,
            _ => Self::Cpu,
        }
    }
}

#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable)]
pub(super) struct Instance {
    rotation: [f32; 4],
    position: [f32; 3],
    scale: [f32; 3],
    pub(super) data: [f32; 4],
}

impl From<&Transform> for Instance {
    fn from(t: &Transform) -> Self {
        Self {
            rotation: t.rotation,
            position: t.position,
            scale: t.scale,
            data: [0.; 4],
        }
    }
}
impl Instance {
    const ATTRIBUTES: [wgpu::VertexAttribute; 4] =
        wgpu::vertex_attr_array![4=>Float32x4,5=>Float32x3,6=>Float32x3,7=>Float32x4];
    pub fn desc() -> wgpu::VertexBufferLayout<'static> {
        wgpu::VertexBufferLayout {
            array_stride: size_of::<Self>() as u64,
            step_mode: wgpu::VertexStepMode::Instance,
            attributes: &Self::ATTRIBUTES,
        }
    }
}

#[derive(Default)]
pub(super) struct InstanceStream {
    pub buffer: Option<wgpu::Buffer>,
    data: Vec<Instance>,
}

pub(super) struct Draw<'a> {
    pub mesh: &'a MeshDrawable,
    pub batch: &'a MeshBatch,
    pub index_buffer: &'a wgpu::Buffer,
    pub shader: &'a str,
    pub instances: Range<u32>,
}
impl<'a> Draw<'a> {
    pub fn material(&self) -> &'a wgpu::BindGroup {
        if let Some(array) = &self.mesh.array {
            return if self.shader.is_empty() {
                &array.basic_reflection
            } else {
                &array.main
            };
        }
        self.mesh
            .feed_material
            .as_ref()
            .or(self.mesh.panel_material.as_ref())
            .or(self.mesh.texture_override.as_deref())
            .unwrap_or(&self.mesh.materials[self.batch.material])
    }
    pub(super) fn pipeline(&self) -> (&str, bool, bool) {
        (
            self.shader,
            self.batch.back_cull,
            self.mesh.mode != Mode::Cpu,
        )
    }
    fn compatible(&self, other: &Self) -> bool {
        self.mesh.mode != Mode::Cpu
            && self.pipeline() == other.pipeline()
            && self.mesh.vertex_buffer == other.mesh.vertex_buffer
            && self.index_buffer == other.index_buffer
            && self.mesh.receiver.is_none()
            && self.batch.indices == other.batch.indices
            && self.material() == other.material()
    }
}
impl InstanceStream {
    pub fn prepare<'a>(
        &mut self,
        meshes: impl Iterator<Item = &'a MeshDrawable>,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
    ) -> anyhow::Result<Vec<Draw<'a>>> {
        let draws = meshes
            .flat_map(|mesh| {
                mesh.batches.iter().map(move |batch| Draw {
                    mesh,
                    batch,
                    index_buffer: &mesh.index_buffer,
                    shader: &mesh.shader_path,
                    instances: 0..1,
                })
            })
            .collect();
        self.prepare_draws(draws, device, queue)
    }

    pub fn prepare_draws<'a>(
        &mut self,
        mut draws: Vec<Draw<'a>>,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
    ) -> anyhow::Result<Vec<Draw<'a>>> {
        draws.sort_by(|a, b| a.pipeline().cmp(&b.pipeline()));
        for group in draws.chunk_by_mut(|a, b| a.pipeline() == b.pipeline()) {
            if group.iter().all(|d| d.mesh.mode == Mode::Opaque) {
                group.sort_unstable_by(|a, b| {
                    (
                        &a.mesh.vertex_buffer,
                        a.index_buffer,
                        a.material(),
                        a.batch.indices.start,
                        a.batch.indices.end,
                    )
                        .cmp(&(
                            &b.mesh.vertex_buffer,
                            b.index_buffer,
                            b.material(),
                            b.batch.indices.start,
                            b.batch.indices.end,
                        ))
                });
            }
        }
        self.data.clear();
        for draw in &mut draws {
            if draw.mesh.mode != Mode::Cpu {
                let first = u32::try_from(self.data.len())?;
                self.data.push(Instance {
                    data: draw.mesh.instance_data,
                    ..Instance::from(&draw.mesh.transform)
                });
                draw.instances = first
                    ..first
                        .checked_add(1)
                        .ok_or_else(|| anyhow::anyhow!("too many mesh instances"))?;
            }
        }
        // dedup_by passes the later element first. Retain the first draw and
        // extend its contiguous instance range across matching primitives.
        draws.dedup_by(|next, first| {
            if !first.compatible(next) {
                return false;
            }
            first.instances.end = next.instances.end;
            true
        });
        upload(
            &mut self.buffer,
            bytemuck::cast_slice(&self.data),
            device,
            queue,
            "mesh instances",
        )?;
        Ok(draws)
    }
}

pub(super) fn upload(
    buffer: &mut Option<wgpu::Buffer>,
    bytes: &[u8],
    device: &wgpu::Device,
    queue: &wgpu::Queue,
    label: &str,
) -> anyhow::Result<()> {
    if bytes.is_empty() {
        return Ok(());
    }
    let size = bytes.len() as u64;
    let limit = device.limits().max_buffer_size;
    anyhow::ensure!(size <= limit, "{label} exceeds device buffer limit");
    if buffer.as_ref().is_none_or(|b| b.size() < size) {
        *buffer = Some(super::gpu::buffer(
            device,
            label,
            size.next_power_of_two().min(limit),
            wgpu::BufferUsages::VERTEX,
        ));
    }
    if let Some(buffer) = buffer {
        queue.write_buffer(buffer, 0, bytes);
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn only_a_first_line_directive_enables_instancing() {
        assert_eq!(
            Mode::from_source(b"// whatever:instanced\r\nstruct VertexInput"),
            Mode::Ordered
        );
        assert_eq!(
            Mode::from_source(b"// whatever:instanced-opaque\n"),
            Mode::Opaque
        );
        assert_eq!(Mode::from_source(b"// whatever:instanced-extra"), Mode::Cpu);
        assert_eq!(
            Mode::from_source(b"@vertex\n// whatever:instanced"),
            Mode::Cpu
        );
        assert_eq!(size_of::<Instance>(), 56);
        assert_eq!(Instance::ATTRIBUTES[3].shader_location, 7);
        assert_eq!(Instance::ATTRIBUTES[3].offset, 40);
        assert_eq!(Instance::from(&Transform::default()).data, [0.; 4]);
    }
}
