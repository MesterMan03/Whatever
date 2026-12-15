//! A single deformation pass per world frame. One immutable bind pose per
//! asset, one palette and output stream per instance. Shadow, reflection,
//! camera and main passes all read the same ordinary vertex buffer.
use super::{Binding, Bone, Skin, Transform, Vertex};
use crate::renderer::timestamps::{GpuStage, Timestamps};
use bytemuck::{Pod, Zeroable};
use glam::{Affine3A, Mat3A, Quat, Vec3A};
use wgpu::{BufferUsages as Usage, util::DeviceExt};

const SHADER: &str = include_str!("gpu.wgsl");
const GROUP_SIZE: u32 = 64;
const MIN_VERTICES: usize = 512;

#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable)]
struct Source {
    base: Vertex,
    joints: [u32; 4],
    weights: [f32; 4],
}

#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable)]
struct Rows([[f32; 4]; 6]);

impl Rows {
    fn new(b: Bone) -> Self {
        let p = b.pose.matrix3.transpose();
        let t = b.pose.translation;
        let n = b.normal.transpose();
        Self([
            p.x_axis.extend(t.x).to_array(),
            p.y_axis.extend(t.y).to_array(),
            p.z_axis.extend(t.z).to_array(),
            n.x_axis.extend(0.).to_array(),
            n.y_axis.extend(0.).to_array(),
            n.z_axis.extend(0.).to_array(),
        ])
    }

    fn root(t: &Transform) -> Self {
        let q = Quat::from_array(t.rotation);
        let s = Vec3A::from_array(t.scale);
        let inverse = s.recip();
        // Keep the unskinned ranges identical to scene::bake, including
        // normalize_or_zero for a collapsed axis.
        Self::new(Bone {
            pose: Affine3A::from_scale_rotation_translation(t.scale.into(), q, t.position.into()),
            normal: if inverse.is_finite() {
                Mat3A::from_quat(q) * Mat3A::from_diagonal(inverse.into())
            } else {
                Mat3A::ZERO
            },
        })
    }
}

/// A shared input is allocated only for large skinned meshes that fit all
/// device limits. Small meshes are cheaper to stage directly on the CPU.
pub(crate) struct Input {
    vertices: wgpu::Buffer,
    palette_bytes: wgpu::BufferSize,
    groups: u32,
}

impl Input {
    pub fn new(device: &wgpu::Device, vertices: &[Vertex], skins: &[Skin]) -> Option<Self> {
        if cfg!(target_vendor = "uwp")
            || vertices.len() < MIN_VERTICES
            || skins.is_empty()
            || std::env::var_os("WHATEVER_CPU_SKINNING").is_some()
        {
            return None;
        }
        let limits = device.limits();
        let cap = u64::from(limits.max_storage_buffer_binding_size).min(limits.max_buffer_size);
        let groups = u32::try_from(vertices.len()).ok()?.div_ceil(GROUP_SIZE);
        let bones = skins
            .iter()
            .try_fold(1u64, |sum, s| sum.checked_add(s.joints.len() as u64))?;
        let bytes = bones.checked_mul(size_of::<Rows>() as u64)?;
        if limits.max_storage_buffers_per_shader_stage < 3
            || limits.max_compute_invocations_per_workgroup < GROUP_SIZE
            || limits.max_compute_workgroup_size_x < GROUP_SIZE
            || groups > limits.max_compute_workgroups_per_dimension
            || vertices.len() as u64 > cap / size_of::<Source>() as u64
            || bytes > cap
        {
            return None;
        }

        // Slot zero follows the mesh root, including unskinned primitives
        // mixed with multiple, independently bound glTF skins.
        let mut data: Vec<_> = vertices
            .iter()
            .map(|&base| Source {
                base,
                joints: [0; 4],
                weights: [1., 0., 0., 0.],
            })
            .collect();
        let mut base = 1u32;
        for skin in skins {
            for (dst, row) in data[skin.first..].iter_mut().zip(&skin.influences) {
                dst.joints = row.indices.map(|id| base + u32::from(id));
                dst.weights = row.weights;
            }
            base += skin.joints.len() as u32;
        }
        Some(Self {
            vertices: device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
                label: Some("skin bind pose"),
                contents: bytemuck::cast_slice(&data),
                usage: Usage::STORAGE,
            }),
            groups,
            palette_bytes: wgpu::BufferSize::new(bytes)?,
        })
    }
}

pub(crate) struct Instance {
    palette: wgpu::Buffer,
    bytes: wgpu::BufferSize,
    bindings: wgpu::BindGroup,
    groups: u32,
}

impl Instance {
    /// Append to the same staging belt as the remaining CPU uploads, so
    /// dozens of skeletons still submit a single block of mapped memory.
    pub fn stage(
        &self,
        belt: &mut wgpu::util::StagingBelt,
        encoder: &mut wgpu::CommandEncoder,
        device: &wgpu::Device,
        skin: &Binding,
        root: &Transform,
    ) -> u64 {
        let mut view = belt.write_buffer(encoder, &self.palette, 0, self.bytes, device);
        let rows: &mut [Rows] = bytemuck::cast_slice_mut(&mut view);
        let origin = Rows::root(root);
        rows[0] = origin;
        let mut start = 1;
        for (s, p) in skin.skins.iter().zip(&skin.palettes) {
            let end = start + s.joints.len();
            if p.bound {
                for (row, &bone) in rows[start..end].iter_mut().zip(&p.bones) {
                    *row = Rows::new(bone);
                }
            } else {
                rows[start..end].fill(origin);
            }
            start = end;
        }
        self.bytes.get()
    }
}

pub(crate) struct Pipeline {
    compute: wgpu::ComputePipeline,
    layout: wgpu::BindGroupLayout,
}

impl Pipeline {
    pub fn new(device: &wgpu::Device) -> Self {
        let module = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("skeletal deformation"),
            source: wgpu::ShaderSource::Wgsl(SHADER.into()),
        });
        let compute = device.create_compute_pipeline(&wgpu::ComputePipelineDescriptor {
            label: Some("skeletal deformation"),
            layout: None,
            module: &module,
            entry_point: Some("deform"),
            compilation_options: Default::default(),
            cache: None,
        });
        let layout = compute.get_bind_group_layout(0);
        Self { compute, layout }
    }

    pub fn bind(&self, device: &wgpu::Device, input: &Input, output: &wgpu::Buffer) -> Instance {
        let palette = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("joint palette"),
            size: input.palette_bytes.get(),
            usage: Usage::STORAGE | Usage::COPY_DST,
            mapped_at_creation: false,
        });
        let entries = [(&input.vertices, 0), (&palette, 1), (output, 2)].map(|(buf, binding)| {
            wgpu::BindGroupEntry {
                binding,
                resource: buf.as_entire_binding(),
            }
        });
        let bindings = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("skinned mesh"),
            layout: &self.layout,
            entries: &entries,
        });
        Instance {
            palette,
            bytes: input.palette_bytes,
            bindings,
            groups: input.groups,
        }
    }

    pub fn encode(
        &self,
        encoder: &mut wgpu::CommandEncoder,
        jobs: &[&Instance],
        timer: Option<&Timestamps>,
    ) {
        if jobs.is_empty() {
            return;
        }
        let mut pass = encoder.begin_compute_pass(&wgpu::ComputePassDescriptor {
            label: Some("skin visible meshes"),
            timestamp_writes: timer.and_then(|t| t.compute(GpuStage::Skinning)),
        });
        pass.set_pipeline(&self.compute);
        for job in jobs {
            pass.set_bind_group(0, &job.bindings, &[]);
            pass.dispatch_workgroups(job.groups, 1, 1);
        }
    }
}

#[cfg(test)]
mod tests;
