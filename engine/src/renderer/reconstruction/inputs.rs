use super::native_image as image;
use super::objects;
use crate::renderer::{GpuStage, Work, timestamps::Timestamps};
use crate::renderer::{Scene, visibility::Frustum};
use bytemuck::{Pod, Zeroable};
use glam::Mat4;
use wgpu::{
    CommandEncoder, Device, Queue, RenderPipeline, Texture, TextureFormat as Format,
    TextureUsages as Usage, TextureView,
};

#[derive(Pod, Zeroable, Clone, Copy)]
#[repr(C)]
struct Camera {
    current: [f32; 16],
    previous: [f32; 16],
    project: [f32; 16],
    texel: [f32; 2],
    jitter: [f32; 2],
}

pub(super) struct Target {
    pub texture: Texture,
    pub view: TextureView,
}

impl Target {
    fn new(device: &Device, label: &str, size: [u32; 2], format: Format) -> Self {
        let texture = image(
            device,
            label,
            size,
            format,
            Usage::TEXTURE_BINDING | Usage::RENDER_ATTACHMENT,
            &[],
        );
        let view = texture.create_view(&Default::default());
        Self { texture, view }
    }
    fn attachment(&self) -> Option<wgpu::RenderPassColorAttachment<'_>> {
        Some(wgpu::RenderPassColorAttachment {
            view: &self.view,
            resolve_target: None,
            ops: wgpu::Operations {
                load: wgpu::LoadOp::Clear(wgpu::Color::TRANSPARENT),
                store: wgpu::StoreOp::Store,
            },
        })
    }
}

pub(super) struct Inputs {
    pub depth: Target,
    pub velocity: Target,
    pub color: Option<Target>,
    pub reactive: Option<Target>,
    camera: wgpu::Buffer,
    screen: RenderPipeline,
    mesh: RenderPipeline,
    layout: wgpu::BindGroupLayout,
    pub objects: objects::Motion,
    texel: [f32; 2],
}

fn shader(samples: u32) -> std::borrow::Cow<'static, str> {
    const SOURCE: &str = include_str!("inputs.wgsl");
    if samples > 1 {
        SOURCE.replace("texture_depth_2d","texture_depth_multisampled_2d")
            .replace("return textureLoad(depth, pixel, 0);",&format!(
                "var closest_sample=1.; for(var i=0; i<{samples}; i++){{closest_sample=min(closest_sample,textureLoad(depth,pixel,i));}} return closest_sample;")).into()
    } else {
        SOURCE.into()
    }
}

impl Inputs {
    pub fn new(device: &Device, size: [u32; 2], samples: u32, upscale: bool) -> Self {
        let module = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("temporal motion fields"),
            source: wgpu::ShaderSource::Wgsl(shader(samples)),
        });
        let camera = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("temporal camera"),
            size: size_of::<Camera>() as u64,
            usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        let layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("temporal inputs"),
            entries: &[
                wgpu::BindGroupLayoutEntry {
                    binding: 0,
                    visibility: wgpu::ShaderStages::VERTEX_FRAGMENT,
                    ty: wgpu::BindingType::Buffer {
                        ty: wgpu::BufferBindingType::Uniform,
                        has_dynamic_offset: false,
                        min_binding_size: None,
                    },
                    count: None,
                },
                wgpu::BindGroupLayoutEntry {
                    binding: 1,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Texture {
                        sample_type: wgpu::TextureSampleType::Depth,
                        view_dimension: wgpu::TextureViewDimension::D2,
                        multisampled: samples > 1,
                    },
                    count: None,
                },
                wgpu::BindGroupLayoutEntry {
                    binding: 2,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Texture {
                        sample_type: wgpu::TextureSampleType::Float { filterable: false },
                        view_dimension: wgpu::TextureViewDimension::D2,
                        multisampled: false,
                    },
                    count: None,
                },
            ],
        });
        let pl = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("temporal motion inputs"),
            bind_group_layouts: &[&layout],
            push_constant_ranges: &[],
        });
        let buffers = objects::layouts();
        let pipeline = |objects: bool| {
            let (vs, fs) = match (objects, upscale) {
                (true, true) => ("mesh", "surface"),
                (true, false) => ("mesh", "moved"),
                (false, true) => ("screen", "background"),
                (false, false) => ("screen", "geometry"),
            };
            let target = |format, write| {
                Some(wgpu::ColorTargetState {
                    format,
                    blend: None,
                    write_mask: if write {
                        wgpu::ColorWrites::ALL
                    } else {
                        wgpu::ColorWrites::empty()
                    },
                })
            };
            let slots = [
                target(Format::Rg16Float, true),
                target(Format::R32Float, !objects),
                target(Format::R8Unorm, true),
                target(Format::Rgba16Float, !objects),
            ];
            device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
                label: Some(fs),
                layout: Some(&pl),
                vertex: wgpu::VertexState {
                    module: &module,
                    entry_point: Some(vs),
                    buffers: if objects { &buffers } else { &[] },
                    compilation_options: Default::default(),
                },
                fragment: Some(wgpu::FragmentState {
                    module: &module,
                    entry_point: Some(fs),
                    targets: if upscale { &slots } else { &slots[..2] },
                    compilation_options: Default::default(),
                }),
                primitive: Default::default(),
                depth_stencil: None,
                multisample: Default::default(),
                multiview: None,
                cache: None,
            })
        };
        Self {
            depth: Target::new(device, "resolved depth", size, Format::R32Float),
            velocity: Target::new(device, "motion vectors", size, Format::Rg16Float),
            color: upscale.then(|| Target::new(device, "linear scene", size, Format::Rgba16Float)),
            reactive: upscale
                .then(|| Target::new(device, "temporal reactive mask", size, Format::R8Unorm)),
            camera,
            screen: pipeline(false),
            mesh: pipeline(true),
            layout,
            objects: Default::default(),
            texel: size.map(|n| 1. / n as f32),
        }
    }

    #[allow(clippy::too_many_arguments)]
    pub fn encode(
        &mut self,
        device: &Device,
        queue: &Queue,
        encoder: &mut CommandEncoder,
        depth: &TextureView,
        scene_image: &TextureView,
        scene: Option<&Scene>,
        vp: Mat4,
        previous: Option<Mat4>,
        jitter: [f32; 2],
        timer: Option<&Timestamps>,
    ) -> u32 {
        let params = Camera {
            current: vp.to_cols_array(),
            previous: previous.unwrap_or(vp).to_cols_array(),
            project: previous
                .filter(|&p| p != vp)
                .map_or(Mat4::IDENTITY, |p| {
                    (p.as_dmat4() * vp.as_dmat4().inverse()).as_mat4()
                })
                .to_cols_array(),
            texel: self.texel,
            jitter: [jitter[0] * self.texel[0], jitter[1] * self.texel[1]],
        };
        queue.write_buffer(&self.camera, 0, bytemuck::bytes_of(&params));
        let bindings = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("temporal inputs"),
            layout: &self.layout,
            entries: &[
                wgpu::BindGroupEntry {
                    binding: 0,
                    resource: self.camera.as_entire_binding(),
                },
                wgpu::BindGroupEntry {
                    binding: 1,
                    resource: wgpu::BindingResource::TextureView(depth),
                },
                wgpu::BindGroupEntry {
                    binding: 2,
                    resource: wgpu::BindingResource::TextureView(scene_image),
                },
            ],
        });
        let mut work = scene.map_or(Work::default(), |scene| {
            self.objects.collect(
                device,
                queue,
                scene,
                &Frustum::new(vp),
                previous.is_none(),
                self.reactive.is_some(),
            )
        });
        work.draws += 1;
        work.instances += 1;
        work.triangles += 1;
        let targets = [
            self.velocity.attachment(),
            self.depth.attachment(),
            self.reactive.as_ref().and_then(Target::attachment),
            self.color.as_ref().and_then(Target::attachment),
        ];
        {
            let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some("resolve depth, camera and object velocity"),
                color_attachments: if self.color.is_some() {
                    &targets
                } else {
                    &targets[..2]
                },
                timestamp_writes: timer
                    .and_then(|t| t.pass(GpuStage::Motion, "Depth and motion vectors", work)),
                ..Default::default()
            });
            pass.set_pipeline(&self.screen);
            pass.set_bind_group(0, &bindings, &[]);
            pass.draw(0..3, 0..1);
            if let Some(scene) = scene.filter(|_| work.draws > 1) {
                pass.set_pipeline(&self.mesh);
                self.objects.draw(&mut pass, scene);
            }
        }
        if let Some(scene) = scene {
            let end =
                timer.and_then(|t| t.command(encoder, GpuStage::Motion, "Retain posed vertices"));
            self.objects.retain(encoder, scene);
            if let Some(timer) = timer {
                timer.end_command(encoder, end);
            }
        }
        work.draws
    }
}

fn halton(mut i: u32, base: u32) -> f32 {
    let mut result = 0.;
    let mut fraction = 1.;
    while i > 0 {
        fraction /= base as f32;
        result += fraction * (i % base) as f32;
        i /= base;
    }
    result - 0.5
}

pub(super) fn jitter(phase: u32) -> [f32; 2] {
    [halton(phase + 1, 2), halton(phase + 1, 3)]
}

pub(super) fn jittered(vp: Mat4, [x, y]: [f32; 2], size: [u32; 2]) -> Mat4 {
    let delta = glam::Vec3::new(2. * x / size[0] as f32, -2. * y / size[1] as f32, 0.);
    Mat4::from_translation(delta) * vp
}
