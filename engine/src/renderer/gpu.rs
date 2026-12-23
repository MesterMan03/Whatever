//! Native graphics primitives used directly by the scene renderer and by the
//! validated mod command stream. No VM handles, lookups or per-draw allocations.
use wgpu::{BufferUsages, TextureFormat, TextureUsages, TextureView};

pub(super) fn camera_layout(device: &wgpu::Device) -> wgpu::BindGroupLayout {
    device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
        label: Some("camera_bgl"),
        entries: &[wgpu::BindGroupLayoutEntry {
            binding: 0,
            visibility: wgpu::ShaderStages::VERTEX | wgpu::ShaderStages::FRAGMENT,
            ty: wgpu::BindingType::Buffer {
                ty: wgpu::BufferBindingType::Uniform,
                has_dynamic_offset: false,
                min_binding_size: None,
            },
            count: None,
        }],
    })
}
pub(super) fn texture_layout(device: &wgpu::Device) -> wgpu::BindGroupLayout {
    device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
        label: Some("texture_bgl"),
        entries: &[
            wgpu::BindGroupLayoutEntry {
                binding: 0,
                visibility: wgpu::ShaderStages::FRAGMENT,
                ty: wgpu::BindingType::Texture {
                    sample_type: wgpu::TextureSampleType::Float { filterable: true },
                    view_dimension: wgpu::TextureViewDimension::D2,
                    multisampled: false,
                },
                count: None,
            },
            wgpu::BindGroupLayoutEntry {
                binding: 1,
                visibility: wgpu::ShaderStages::FRAGMENT,
                ty: wgpu::BindingType::Sampler(wgpu::SamplerBindingType::Filtering),
                count: None,
            },
        ],
    })
}

pub(super) fn buffer(
    device: &wgpu::Device,
    label: &str,
    size: u64,
    usage: BufferUsages,
) -> wgpu::Buffer {
    device.create_buffer(&wgpu::BufferDescriptor {
        label: Some(label),
        size,
        usage: usage | BufferUsages::COPY_DST,
        mapped_at_creation: false,
    })
}

pub(super) struct Image {
    pub size: [u32; 2],
    pub format: TextureFormat,
    pub layers: u32,
    pub mip_levels: u32,
    pub samples: u32,
    pub usage: TextureUsages,
}
impl Image {
    pub fn target(size: [u32; 2], format: TextureFormat, samples: u32, sampled: bool) -> Self {
        let mut usage = TextureUsages::RENDER_ATTACHMENT;
        if sampled {
            usage |= TextureUsages::TEXTURE_BINDING
        }
        Self {
            size,
            format,
            samples,
            layers: 1,
            mip_levels: 1,
            usage,
        }
    }
    pub fn writable(size: [u32; 2], format: TextureFormat) -> Self {
        Self {
            size,
            format,
            samples: 1,
            layers: 1,
            mip_levels: 1,
            usage: TextureUsages::TEXTURE_BINDING | TextureUsages::COPY_DST,
        }
    }
    pub fn create(
        self,
        device: &wgpu::Device,
        label: &str,
        view_formats: &[TextureFormat],
    ) -> wgpu::Texture {
        let [width, height] = self.size;
        device.create_texture(&wgpu::TextureDescriptor {
            label: Some(label),
            size: wgpu::Extent3d {
                width,
                height,
                depth_or_array_layers: self.layers,
            },
            mip_level_count: self.mip_levels,
            sample_count: self.samples,
            dimension: wgpu::TextureDimension::D2,
            format: self.format,
            usage: self.usage,
            view_formats,
        })
    }
}
pub(super) fn write_image(
    queue: &wgpu::Queue,
    texture: &wgpu::Texture,
    [x, y]: [u32; 2],
    [width, height]: [u32; 2],
    pixels: &[u8],
) {
    if width == 0 || height == 0 {
        return;
    }
    queue.write_texture(
        wgpu::TexelCopyTextureInfo {
            texture,
            mip_level: 0,
            origin: wgpu::Origin3d { x, y, z: 0 },
            aspect: wgpu::TextureAspect::All,
        },
        pixels,
        wgpu::TexelCopyBufferLayout {
            offset: 0,
            bytes_per_row: Some(pixels.len() as u32 / height),
            rows_per_image: Some(height),
        },
        wgpu::Extent3d {
            width,
            height,
            depth_or_array_layers: 1,
        },
    );
}

pub(super) struct Pipeline<'a> {
    pub label: &'a str,
    pub layout: Option<&'a wgpu::PipelineLayout>,
    pub module: &'a wgpu::ShaderModule,
    pub vertex: &'a str,
    pub buffers: &'a [wgpu::VertexBufferLayout<'a>],
    pub fragment: Option<(&'a str, wgpu::ColorTargetState)>,
    pub primitive: wgpu::PrimitiveState,
    pub depth: Option<wgpu::DepthStencilState>,
    pub samples: u32,
}
impl<'a> Pipeline<'a> {
    pub fn fullscreen(
        module: &'a wgpu::ShaderModule,
        fragment: &'a str,
        format: TextureFormat,
        blend: Option<wgpu::BlendState>,
    ) -> Self {
        Self {
            label: fragment,
            layout: None,
            module,
            vertex: "triangle",
            buffers: &[],
            fragment: Some((
                fragment,
                wgpu::ColorTargetState {
                    format,
                    blend,
                    write_mask: wgpu::ColorWrites::ALL,
                },
            )),
            primitive: Default::default(),
            depth: None,
            samples: 1,
        }
    }
    pub fn create(self, device: &wgpu::Device) -> wgpu::RenderPipeline {
        let targets = [self.fragment.as_ref().map(|(_, target)| target.clone())];
        device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: Some(self.label),
            layout: self.layout,
            vertex: wgpu::VertexState {
                module: self.module,
                entry_point: Some(self.vertex),
                buffers: self.buffers,
                compilation_options: Default::default(),
            },
            fragment: self.fragment.map(|(entry, _)| wgpu::FragmentState {
                module: self.module,
                entry_point: Some(entry),
                targets: &targets,
                compilation_options: Default::default(),
            }),
            primitive: self.primitive,
            depth_stencil: self.depth,
            multisample: wgpu::MultisampleState {
                count: self.samples,
                ..Default::default()
            },
            multiview: None,
            cache: None,
        })
    }
}
pub(super) fn depth_state(
    format: TextureFormat,
    write: bool,
    compare: wgpu::CompareFunction,
) -> wgpu::DepthStencilState {
    wgpu::DepthStencilState {
        format,
        depth_write_enabled: write,
        depth_compare: compare,
        stencil: Default::default(),
        bias: Default::default(),
    }
}

pub(super) fn compute(
    device: &wgpu::Device,
    label: &str,
    layout: Option<&wgpu::PipelineLayout>,
    module: &wgpu::ShaderModule,
    entry: &str,
) -> wgpu::ComputePipeline {
    device.create_compute_pipeline(&wgpu::ComputePipelineDescriptor {
        label: Some(label),
        layout,
        module,
        entry_point: Some(entry),
        compilation_options: Default::default(),
        cache: None,
    })
}

#[derive(Default)]
pub(super) struct Pass<'a> {
    pub color: Option<(&'a TextureView, wgpu::LoadOp<wgpu::Color>)>,
    pub depth: Option<(&'a TextureView, f32)>,
    pub msaa: Option<&'a TextureView>,
    pub store_depth: bool,
    pub timestamps: Option<wgpu::RenderPassTimestampWrites<'a>>,
    pub occlusion: Option<&'a wgpu::QuerySet>,
}
impl Pass<'_> {
    pub fn begin<'a>(
        self,
        encoder: &'a mut wgpu::CommandEncoder,
        label: &str,
    ) -> wgpu::RenderPass<'a> {
        let colors = [self
            .color
            .map(|(view, load)| wgpu::RenderPassColorAttachment {
                view: self.msaa.unwrap_or(view),
                resolve_target: self.msaa.map(|_| view),
                ops: wgpu::Operations {
                    load,
                    store: if self.msaa.is_some() {
                        wgpu::StoreOp::Discard
                    } else {
                        wgpu::StoreOp::Store
                    },
                },
            })];
        let depth = self
            .depth
            .map(|(view, clear)| wgpu::RenderPassDepthStencilAttachment {
                view,
                depth_ops: Some(wgpu::Operations {
                    load: wgpu::LoadOp::Clear(clear),
                    store: if self.store_depth {
                        wgpu::StoreOp::Store
                    } else {
                        wgpu::StoreOp::Discard
                    },
                }),
                stencil_ops: None,
            });
        encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
            label: Some(label),
            color_attachments: if self.color.is_some() { &colors } else { &[] },
            depth_stencil_attachment: depth,
            timestamp_writes: self.timestamps,
            occlusion_query_set: self.occlusion,
        })
    }
}
