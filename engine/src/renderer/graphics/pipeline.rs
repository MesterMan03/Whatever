use super::{spec::*, state::Resource};
use crate::renderer::gpu;
use anyhow::{Context, Result};
use std::collections::HashMap;

/// Native backends resolve validation scopes synchronously during creation.
/// A bad material must disable its pass instead of panicking the render thread.
pub(super) fn checked<T>(_device: &wgpu::Device, create: impl FnOnce() -> T) -> Result<T> {
    #[cfg(not(target_arch = "wasm32"))]
    _device.push_error_scope(wgpu::ErrorFilter::Validation);
    let value = create();
    #[cfg(not(target_arch = "wasm32"))]
    {
        use std::task::{Context, Poll, Waker};
        let mut result = std::pin::pin!(_device.pop_error_scope());
        match result
            .as_mut()
            .poll(&mut Context::from_waker(Waker::noop()))
        {
            Poll::Ready(None) => (),
            Poll::Ready(Some(error)) => anyhow::bail!("{error}"),
            Poll::Pending => anyhow::bail!("graphics validation has not completed"),
        }
    }
    Ok(value)
}
#[derive(Clone, Copy, Hash, PartialEq, Eq)]
pub(super) struct Target {
    pub color: Option<wgpu::TextureFormat>,
    pub depth: Option<wgpu::TextureFormat>,
    pub samples: u32,
}
pub(super) struct Compiled {
    pub group: wgpu::BindGroupLayout,
    layout: wgpu::PipelineLayout,
    module: wgpu::ShaderModule,
    compute: Option<wgpu::ComputePipeline>,
    variants: HashMap<(Target, Option<wgpu::IndexFormat>), wgpu::RenderPipeline>,
}
impl Compiled {
    pub fn new(
        device: &wgpu::Device,
        camera: &wgpu::BindGroupLayout,
        lighting: &wgpu::BindGroupLayout,
        res: &Resource,
    ) -> Result<Self> {
        let program = res.program.as_ref().context("missing program")?;
        let spec = res.spec.as_ref();
        let compute = matches!(spec, Spec::ComputePipeline { .. });
        let visibility = if compute {
            wgpu::ShaderStages::COMPUTE
        } else {
            wgpu::ShaderStages::VERTEX_FRAGMENT
        };
        let entries = spec
            .bindings()
            .iter()
            .enumerate()
            .map(|(i, &kind)| {
                use wgpu::{BindingType, BufferBindingType, TextureSampleType};
                let ty = match kind {
                    Binding::Uniform | Binding::Storage | Binding::WriteStorage => {
                        BindingType::Buffer {
                            ty: if kind == Binding::Uniform {
                                BufferBindingType::Uniform
                            } else {
                                BufferBindingType::Storage {
                                    read_only: kind != Binding::WriteStorage,
                                }
                            },
                            has_dynamic_offset: false,
                            min_binding_size: wgpu::BufferSize::new(u64::from(program.minimum[i])),
                        }
                    }
                    Binding::Sampler => BindingType::Sampler(wgpu::SamplerBindingType::Filtering),
                    Binding::ComparisonSampler => {
                        BindingType::Sampler(wgpu::SamplerBindingType::Comparison)
                    }
                    Binding::Texture | Binding::TextureArray | Binding::Depth => {
                        BindingType::Texture {
                            sample_type: if kind == Binding::Depth {
                                TextureSampleType::Depth
                            } else {
                                TextureSampleType::Float { filterable: true }
                            },
                            view_dimension: if kind == Binding::TextureArray {
                                wgpu::TextureViewDimension::D2Array
                            } else {
                                wgpu::TextureViewDimension::D2
                            },
                            multisampled: false,
                        }
                    }
                };
                wgpu::BindGroupLayoutEntry {
                    binding: i as u32,
                    visibility,
                    ty,
                    count: None,
                }
            })
            .collect::<Vec<_>>();
        checked(device, || {
            let group = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
                label: Some("graphics bindings"),
                entries: &entries,
            });
            let groups = [camera, &group, lighting];
            let layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
                label: Some("graphics layout"),
                bind_group_layouts: &groups
                    [usize::from(compute)..2 + usize::from(program.lighting)],
                push_constant_ranges: &[],
            });
            let module = device.create_shader_module(wgpu::ShaderModuleDescriptor {
                label: Some("mod graphics"),
                source: wgpu::ShaderSource::Wgsl(program.code.as_str().into()),
            });
            let compute = if let Spec::ComputePipeline { shader, entry, .. } = spec {
                Some(gpu::compute(
                    device,
                    shader,
                    Some(&layout),
                    &module,
                    entry.as_deref().unwrap_or("cs_main"),
                ))
            } else {
                None
            };
            Self {
                group,
                layout,
                module,
                compute,
                variants: Default::default(),
            }
        })
    }
    pub fn compute(&self) -> Result<wgpu::ComputePipeline> {
        self.compute.clone().context("missing compute pipeline")
    }
    pub fn render(
        &mut self,
        device: &wgpu::Device,
        p: &Pipeline,
        target: Target,
        index: Option<wgpu::IndexFormat>,
    ) -> Result<wgpu::RenderPipeline> {
        let topology: wgpu::PrimitiveTopology = p.topology.unwrap_or(Topology::TriangleList).into();
        let strip_index_format = if topology.is_strip() { index } else { None };
        let key = (target, strip_index_format);
        if let Some(existing) = self.variants.get(&key) {
            return Ok(existing.clone());
        }
        let attributes = p
            .buffers
            .iter()
            .map(|b| {
                b.attributes
                    .iter()
                    .map(|a| wgpu::VertexAttribute {
                        format: a.format.into(),
                        offset: u64::from(a.offset),
                        shader_location: a.location,
                    })
                    .collect::<Vec<_>>()
            })
            .collect::<Vec<_>>();
        let buffers = p
            .buffers
            .iter()
            .zip(&attributes)
            .map(|(b, attributes)| wgpu::VertexBufferLayout {
                array_stride: u64::from(b.stride),
                step_mode: b.step_mode.unwrap_or(Step::Vertex).into(),
                attributes,
            })
            .collect::<Vec<_>>();
        let fragment = target.color.map(|format| {
            let blend = match p.blend.unwrap_or(Blend::Opaque) {
                Blend::Opaque => None,
                Blend::Alpha => Some(wgpu::BlendState::ALPHA_BLENDING),
                Blend::Add => Some(wgpu::BlendState {
                    color: wgpu::BlendComponent {
                        src_factor: wgpu::BlendFactor::One,
                        dst_factor: wgpu::BlendFactor::One,
                        operation: wgpu::BlendOperation::Add,
                    },
                    alpha: wgpu::BlendComponent::OVER,
                }),
            };
            (
                p.fragment.as_deref().unwrap_or("fs_main"),
                wgpu::ColorTargetState {
                    format,
                    blend,
                    write_mask: if p.color_write.unwrap_or(true) {
                        wgpu::ColorWrites::ALL
                    } else {
                        wgpu::ColorWrites::empty()
                    },
                },
            )
        });
        let pipeline = checked(device, || {
            gpu::Pipeline {
                label: &p.shader,
                layout: Some(&self.layout),
                module: &self.module,
                vertex: p.vertex.as_deref().unwrap_or("vs_main"),
                buffers: &buffers,
                fragment,
                primitive: wgpu::PrimitiveState {
                    topology,
                    strip_index_format,
                    cull_mode: match p.cull.unwrap_or(Cull::None) {
                        Cull::None => None,
                        Cull::Front => Some(wgpu::Face::Front),
                        Cull::Back => Some(wgpu::Face::Back),
                    },
                    ..Default::default()
                },
                depth: target.depth.map(|format| {
                    gpu::depth_state(
                        format,
                        p.depth_write.unwrap_or(true),
                        p.depth_compare.unwrap_or(Compare::Less).into(),
                    )
                }),
                samples: target.samples,
            }
            .create(device)
        })?;
        self.variants.insert(key, pipeline.clone());
        Ok(pipeline)
    }
}
