//! Bounded depth-array shadows for live clustered point and spot lights.
//! One face per cone or six contiguous faces per point. Static faces
//! survive camera movement and only depend on light and caster poses.
use super::clusters::{LightStats, LocalLight};
use super::instancing::{Instance, InstanceStream, Mode};
use super::scene::{Scene, Vertex};
use super::visibility::Frustum;
use glam::{Mat4, Vec3};
use wgpu::{BindGroupLayoutEntry, BindingType, ShaderStages};

const FACES: usize = 8;
const SIZE: u32 = 1024;
const DEPTH: wgpu::TextureFormat = wgpu::TextureFormat::Depth32Float;
const AXES: [Vec3; 6] = [
    Vec3::X,
    Vec3::NEG_X,
    Vec3::Y,
    Vec3::NEG_Y,
    Vec3::Z,
    Vec3::NEG_Z,
];

pub(super) fn layout() -> [BindGroupLayoutEntry; 3] {
    let entry = |binding, ty| BindGroupLayoutEntry {
        binding,
        visibility: ShaderStages::FRAGMENT,
        ty,
        count: None,
    };
    [
        entry(
            4,
            BindingType::Texture {
                sample_type: wgpu::TextureSampleType::Depth,
                view_dimension: wgpu::TextureViewDimension::D2Array,
                multisampled: false,
            },
        ),
        entry(
            5,
            BindingType::Sampler(wgpu::SamplerBindingType::Comparison),
        ),
        entry(
            6,
            BindingType::Buffer {
                ty: wgpu::BufferBindingType::Uniform,
                has_dynamic_offset: false,
                min_binding_size: None,
            },
        ),
    ]
}

#[derive(Default)]
struct Plan {
    views: Vec<Mat4>,
}

impl Plan {
    fn select(&mut self, lights: &mut [LocalLight], stats: &mut LightStats, enabled: bool) {
        self.views.clear();
        // Cluster ranking is stable on ties and already includes the full
        // camera frustum test. A point light is always accepted as a unit.
        for light in lights {
            if light.shadow >= 0. {
                continue;
            }
            light.shadow = 0.;
            if !enabled || light.range < 1e-4 {
                continue;
            }
            let point = light.outer_cos < 0.;
            let count = if point { 6 } else { 1 };
            let start = self.views.len();
            if start + count > FACES {
                stats.shadow_overflow += 1;
                continue;
            }
            let eye = Vec3::from(light.position);
            let half = if point {
                std::f32::consts::FRAC_PI_4
            } else {
                light.outer_cos.acos()
            };
            // Include the PCF edge samples at the seams of a point light.
            let slope = half.tan() * (1. + 4. / SIZE as f32);
            let near = (light.range / 1024.)
                .clamp(0.001, 0.1)
                .min(light.range * 0.1);
            let projection = Mat4::perspective_rh(2. * slope.atan(), 1., near, light.range);
            for &axis in &AXES[..count] {
                let direction = if point {
                    axis
                } else {
                    Vec3::from(light.direction)
                };
                let up = if direction.y.abs() > 0.99 {
                    Vec3::Z
                } else {
                    Vec3::Y
                };
                let vp = projection * Mat4::look_to_rh(eye, direction, up);
                if !vp.is_finite() {
                    self.views.truncate(start);
                    break;
                }
                self.views.push(vp);
            }
            if self.views.len() == start + count {
                light.shadow = (start + 1) as f32;
                light.shadow_texel = slope * 2. / SIZE as f32;
            }
        }
        stats.shadow_faces = self.views.len() as u32;
    }
}

struct Face {
    target: wgpu::TextureView,
    transform: wgpu::Buffer,
    group: wgpu::BindGroup,
    stream: InstanceStream,
    last_view: Option<Mat4>,
    casters: Vec<u64>,
}

struct Pipelines {
    world: wgpu::RenderPipeline,
    local: wgpu::RenderPipeline,
    faces: Vec<Face>,
}

fn depth_array(
    device: &wgpu::Device,
    size: u32,
    layers: u32,
) -> (wgpu::Texture, wgpu::TextureView) {
    let texture = device.create_texture(&wgpu::TextureDescriptor {
        label: Some("local shadow maps"),
        size: wgpu::Extent3d {
            width: size,
            height: size,
            depth_or_array_layers: layers,
        },
        mip_level_count: 1,
        sample_count: 1,
        dimension: wgpu::TextureDimension::D2,
        format: DEPTH,
        usage: wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::TEXTURE_BINDING,
        view_formats: &[],
    });
    let view = texture.create_view(&wgpu::TextureViewDescriptor {
        dimension: Some(wgpu::TextureViewDimension::D2Array),
        ..Default::default()
    });
    (texture, view)
}

fn uniform(device: &wgpu::Device, size: u64) -> wgpu::Buffer {
    device.create_buffer(&wgpu::BufferDescriptor {
        label: Some("local shadow transforms"),
        size,
        usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
        mapped_at_creation: false,
    })
}

impl Pipelines {
    fn new(device: &wgpu::Device, depth: &wgpu::Texture) -> Self {
        let layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("local shadow camera layout"),
            entries: &[BindGroupLayoutEntry {
                binding: 0,
                visibility: ShaderStages::VERTEX,
                ty: BindingType::Buffer {
                    ty: wgpu::BufferBindingType::Uniform,
                    has_dynamic_offset: false,
                    min_binding_size: None,
                },
                count: None,
            }],
        });
        let pipeline = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("local shadow pipeline layout"),
            bind_group_layouts: &[&layout],
            push_constant_ranges: &[],
        });
        let source = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("local shadow depth"),
            source: wgpu::ShaderSource::Wgsl(include_str!("shadow_depth.wgsl").into()),
        });
        let build = |instanced: bool| {
            let buffers = [Vertex::desc(), Instance::desc()];
            device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
                label: Some("local shadow pass"),
                layout: Some(&pipeline),
                vertex: wgpu::VertexState {
                    module: &source,
                    entry_point: Some(if instanced {
                        "local_position"
                    } else {
                        "world_position"
                    }),
                    buffers: &buffers[..if instanced { 2 } else { 1 }],
                    compilation_options: Default::default(),
                },
                fragment: None,
                primitive: wgpu::PrimitiveState {
                    cull_mode: None,
                    ..Default::default()
                },
                depth_stencil: Some(wgpu::DepthStencilState {
                    format: DEPTH,
                    depth_write_enabled: true,
                    depth_compare: wgpu::CompareFunction::Less,
                    stencil: Default::default(),
                    bias: wgpu::DepthBiasState {
                        constant: 2,
                        slope_scale: 1.25,
                        clamp: 0.,
                    },
                }),
                multisample: Default::default(),
                multiview: None,
                cache: None,
            })
        };
        let faces = (0..FACES)
            .map(|i| {
                let transform = uniform(device, 64);
                let group = device.create_bind_group(&wgpu::BindGroupDescriptor {
                    label: Some("local shadow camera"),
                    layout: &layout,
                    entries: &[wgpu::BindGroupEntry {
                        binding: 0,
                        resource: transform.as_entire_binding(),
                    }],
                });
                Face {
                    target: depth.create_view(&wgpu::TextureViewDescriptor {
                        dimension: Some(wgpu::TextureViewDimension::D2),
                        base_array_layer: i as u32,
                        array_layer_count: Some(1),
                        ..Default::default()
                    }),
                    transform,
                    group,
                    stream: InstanceStream::default(),
                    last_view: None,
                    casters: Vec::new(),
                }
            })
            .collect();
        Self {
            world: build(false),
            local: build(true),
            faces,
        }
    }
}

pub(super) struct ShadowMaps {
    pub view: wgpu::TextureView,
    pub sampler: wgpu::Sampler,
    pub matrices: wgpu::Buffer,
    enabled: bool,
    plan: Plan,
    gpu: Option<Pipelines>,
}

impl ShadowMaps {
    pub fn new(device: &wgpu::Device) -> Self {
        // A 1x1 stand-in satisfies the same renderer layout in scenes with
        // no shadow requests. Allocate the full depth array on first use.
        let (_, view) = depth_array(device, 1, 1);
        let sampler = device.create_sampler(&wgpu::SamplerDescriptor {
            label: Some("local shadow PCF"),
            mag_filter: wgpu::FilterMode::Linear,
            min_filter: wgpu::FilterMode::Linear,
            compare: Some(wgpu::CompareFunction::LessEqual),
            ..Default::default()
        });
        Self {
            view,
            sampler,
            matrices: uniform(device, FACES as u64 * 64),
            enabled: std::env::var_os("WHATEVER_DISABLE_LIVE_SHADOWS").is_none(),
            plan: Plan::default(),
            gpu: None,
        }
    }

    /// Returns true only when the lighting bind group needs a new depth view.
    pub fn prepare(
        &mut self,
        device: &wgpu::Device,
        lights: &mut [LocalLight],
        stats: &mut LightStats,
        debug: bool,
    ) -> bool {
        self.plan.select(lights, stats, self.enabled && !debug);
        if self.plan.views.is_empty() || self.gpu.is_some() {
            return false;
        }
        let (texture, view) = depth_array(device, SIZE, FACES as u32);
        self.view = view;
        self.gpu = Some(Pipelines::new(device, &texture));
        true
    }

    pub fn render(
        &mut self,
        ctx: &super::WgpuContext,
        encoder: &mut wgpu::CommandEncoder,
        scene: &Scene,
        stats: &mut LightStats,
        timer: Option<&super::timestamps::Timestamps>,
    ) -> anyhow::Result<()> {
        let Some(gpu) = &mut self.gpu else {
            return Ok(());
        };
        let mut visible = Vec::new();
        for (i, &vp) in self.plan.views.iter().enumerate() {
            let face = &mut gpu.faces[i];
            let frustum = Frustum::new(vp);
            // A lamp can see casters that are outside the camera's view.
            visible.clear();
            visible.extend(
                scene
                    .entity_meshes
                    .values()
                    .filter(|mesh| mesh.shadow_stamp != 0 && frustum.contains(mesh.world_bounds)),
            );
            if face.last_view == Some(vp)
                && face
                    .casters
                    .iter()
                    .copied()
                    .eq(visible.iter().map(|m| m.shadow_stamp))
            {
                continue;
            }
            let draws = face
                .stream
                .prepare(visible.iter().copied(), &ctx.device, &ctx.queue)?;
            let transform = vp.to_cols_array();
            let bytes = bytemuck::cast_slice(&transform);
            ctx.queue.write_buffer(&face.transform, 0, bytes);
            ctx.queue
                .write_buffer(&self.matrices, (i * 64) as u64, bytes);
            stats.upload_bytes += 128;
            let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some("local shadow depth"),
                color_attachments: &[],
                depth_stencil_attachment: Some(wgpu::RenderPassDepthStencilAttachment {
                    view: &face.target,
                    depth_ops: Some(wgpu::Operations {
                        load: wgpu::LoadOp::Clear(1.),
                        store: wgpu::StoreOp::Store,
                    }),
                    stencil_ops: None,
                }),
                timestamp_writes: timer.and_then(|t| {
                    t.pass(
                        super::GpuStage::Shadow,
                        &format!("Face {}", i + 1),
                        super::Work::group(&draws),
                    )
                }),
                occlusion_query_set: None,
            });
            if let Some(buffer) = &face.stream.buffer {
                pass.set_vertex_buffer(1, buffer.slice(..));
            }
            let mut local = None;
            for draw in draws {
                let mesh = draw.mesh;
                let instanced = mesh.mode != Mode::Cpu;
                if local != Some(instanced) {
                    pass.set_pipeline(if instanced { &gpu.local } else { &gpu.world });
                    pass.set_bind_group(0, &face.group, &[]);
                    local = Some(instanced);
                }
                pass.set_vertex_buffer(0, mesh.vertex_buffer.slice(..));
                pass.set_index_buffer(mesh.index_buffer.slice(..), wgpu::IndexFormat::Uint32);
                pass.draw_indexed(draw.batch.indices.clone(), 0, draw.instances);
                stats.shadow_draws += 1;
            }
            drop(pass);
            face.casters.clear();
            face.casters.extend(visible.iter().map(|m| m.shadow_stamp));
            face.last_view = Some(vp);
        }
        Ok(())
    }
}

#[cfg(test)]
#[path = "shadow_tests.rs"]
mod tests;
