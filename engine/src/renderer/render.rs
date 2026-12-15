use super::clusters::{Clusters, FrameLights, LIGHT_BYTES, MASK_BYTES};
use super::instancing::{Instance, InstanceStream, Mode};
use super::reconstruction::{PresentationSettings, Reconstruction, Sample};
use super::{AcquiredFrame, GlyphonText, GpuLightingData, Scene, Vertex, WgpuContext, scene};
use crate::vfs::{Vfs, VfsPath};
use anyhow::{Context, anyhow};
use bytemuck::cast_slice;
use glam::{Mat4, Vec3};
use std::collections::{HashMap, HashSet};

const DEPTH_FORMAT: wgpu::TextureFormat = wgpu::TextureFormat::Depth32Float;

fn clipped_viewport(rect: [u32; 4], surface: [u32; 2]) -> Option<[u32; 4]> {
    let [x, y, width, height] = rect;
    let width = width.min(surface[0].saturating_sub(x));
    let height = height.min(surface[1].saturating_sub(y));
    (width > 0 && height > 0).then_some([x, y, width, height])
}

fn create_depth_view(
    device: &wgpu::Device,
    width: u32,
    height: u32,
    samples: u32,
    sampled: bool,
) -> wgpu::TextureView {
    device
        .create_texture(&wgpu::TextureDescriptor {
            label: Some("depth_texture"),
            size: wgpu::Extent3d {
                width,
                height,
                depth_or_array_layers: 1,
            },
            mip_level_count: 1,
            sample_count: samples,
            dimension: wgpu::TextureDimension::D2,
            format: DEPTH_FORMAT,
            usage: wgpu::TextureUsages::RENDER_ATTACHMENT
                | if sampled {
                    wgpu::TextureUsages::TEXTURE_BINDING
                } else {
                    wgpu::TextureUsages::empty()
                },
            view_formats: &[],
        })
        .create_view(&Default::default())
}

pub struct EguiOutput {
    pub paint_jobs: Vec<egui::ClippedPrimitive>,
    pub textures_delta: egui::TexturesDelta,
    pub screen_descriptor: egui_wgpu::ScreenDescriptor,
}

// The second display slot reuses the already-uploaded native UI vertices.
// Delay texture retirement until both pictures have been drawn.
fn draw_overlay(
    encoder: &mut wgpu::CommandEncoder,
    renderer: &egui_wgpu::Renderer,
    view: &wgpu::TextureView,
    egui: &EguiOutput,
) {
    let mut rpass = encoder
        .begin_render_pass(&wgpu::RenderPassDescriptor {
            label: Some("egui_pass"),
            color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                view,
                resolve_target: None,
                ops: wgpu::Operations {
                    load: wgpu::LoadOp::Load,
                    store: wgpu::StoreOp::Store,
                },
            })],
            depth_stencil_attachment: None,
            timestamp_writes: None,
            occlusion_query_set: None,
        })
        .forget_lifetime();
    renderer.render(&mut rpass, &egui.paint_jobs, &egui.screen_descriptor);
}

type PipelineKey = (String, bool, bool, u32);

struct MaterialPipelines {
    color: wgpu::RenderPipeline,
    depth: Option<wgpu::RenderPipeline>,
    prewarm_msaa: bool,
}

fn uses_depth_prepass(source: &str, instanced: bool) -> bool {
    instanced
        && Mode::from_source(source.as_bytes()) == Mode::Opaque
        && source
            .lines()
            .take(8)
            .any(|line| line.trim() == "// whatever:depth-prepass")
}
pub(super) struct MaterialSource {
    pub code: String,
    pub read_only: bool,
    pub prepass: bool,
    pub prewarm_msaa: bool,
}

// The host baker and runtime must generate byte-for-byte identical WGSL.
impl MaterialSource {
    pub fn new(original: &str, instanced: bool) -> Self {
        let mut code = super::expand_shader(original).into_owned();
        let marked = |tag: &str| original.lines().take(8).any(|line| line.trim() == tag);
        let read_only = marked("// whatever:depth-read-only");
        let prepass = !read_only && uses_depth_prepass(original, instanced);
        if prepass {
            code.push_str(
                "\n@fragment fn weDepthOnly() -> @location(0) vec4f { return vec4f(0.); }\n",
            );
        }
        if instanced {
            code.push('\n');
            code.push_str(include_str!("instance.wgsl"));
        }
        Self {
            code,
            read_only,
            prepass,
            prewarm_msaa: marked("// whatever:prewarm-msaa")
                || (!cfg!(target_vendor = "uwp") && marked("// whatever:prewarm-msaa-desktop")),
        }
    }
}

#[cfg(not(target_arch = "wasm32"))]
pub(super) struct OpeningShaders {
    ready: HashMap<PipelineKey, MaterialPipelines>,
    errors: HashSet<PipelineKey>,
    camera: Option<(String, Option<wgpu::RenderPipeline>)>,
}

/// Resource handles needed to compile pipelines off the presentation
/// thread. Does not borrow a swapchain, surface size, or mutable renderer.
pub(super) struct MaterialCompiler {
    device: wgpu::Device,
    format: wgpu::TextureFormat,
    camera_bind_group_layout: wgpu::BindGroupLayout,
    texture_bind_group_layout: wgpu::BindGroupLayout,
    lighting_bind_group_layout: wgpu::BindGroupLayout,
    #[cfg(not(target_arch = "wasm32"))]
    post_layout: wgpu::BindGroupLayout,
    samples: u32,
}

impl MaterialCompiler {
    #[cfg(not(target_arch = "wasm32"))]
    pub(super) fn prepare(
        &self,
        scene: &Scene,
        vfs: &dyn Vfs,
        post: Option<String>,
        progress: &crate::runtime::StartupProgress,
    ) -> OpeningShaders {
        let keys: std::collections::BTreeSet<_> = scene
            .entity_meshes
            .values()
            .flat_map(|d| {
                d.batches
                    .iter()
                    .map(|b| (d.shader_path.as_str(), b.back_cull, d.mode != Mode::Cpu))
            })
            .collect();
        let total = keys.len();
        let mut ready = HashMap::new();
        let mut errors = HashSet::new();
        for (i, (path, cull, instanced)) in keys.into_iter().enumerate() {
            progress.task(
                "Compiling material shaders",
                path.rsplit('/').next().unwrap_or(path),
                Some((i + 1, total)),
            );
            self.compile_variants(vfs, (path, cull, instanced), &mut ready, &mut errors);
        }
        let camera = post.map(|path| {
            progress.task(
                "Preparing camera effects",
                path.rsplit('/').next().unwrap_or(&path),
                None,
            );
            let result = super::camera_pass::CameraPass::compile(
                &self.post_layout,
                &self.device,
                self.format,
                vfs,
                &path,
            );
            if let Err(e) = &result {
                tracing::error!(shader = path, "camera shader disabled: {e:#}");
            }
            (path, result.ok())
        });
        OpeningShaders {
            ready,
            errors,
            camera,
        }
    }
    /// Scene meshes and materials added later by scripts must follow the
    /// same opt-in policy. A variant failure never drops a usable pipeline.
    fn compile_variants(
        &self,
        vfs: &dyn Vfs,
        (path, cull, instanced): (&str, bool, bool),
        ready: &mut HashMap<PipelineKey, MaterialPipelines>,
        errors: &mut HashSet<PipelineKey>,
    ) {
        let alternate = if self.samples == 4 { 1 } else { 4 };
        for samples in [self.samples, alternate] {
            let key = (path.to_owned(), cull, instanced, samples);
            if errors.contains(&key) || ready.contains_key(&key) {
                continue;
            }
            match self.compile_pipeline(vfs, path, cull, instanced, samples) {
                Ok(pipeline) => {
                    let warm = pipeline.prewarm_msaa;
                    ready.insert(key, pipeline);
                    if !warm {
                        break;
                    }
                }
                Err(e) => {
                    tracing::error!(shader = path, samples, "shader compile error: {e}");
                    errors.insert(key);
                    break;
                }
            }
        }
    }

    fn compile_pipeline(
        &self,
        vfs: &dyn Vfs,
        shader_path: &str,
        back_cull: bool,
        instanced: bool,
        samples: u32,
    ) -> anyhow::Result<MaterialPipelines> {
        let vfs_path = VfsPath::parse(shader_path)
            .ok_or_else(|| anyhow!("invalid VFS path for shader '{shader_path}'"))?;
        let src = vfs.read(&vfs_path).context("read shader source")?;
        let original = String::from_utf8(src).context("shader source is not valid UTF-8")?;
        let MaterialSource {
            code: src,
            read_only,
            prepass,
            prewarm_msaa,
        } = MaterialSource::new(&original, instanced);
        let mut layouts = vec![Vertex::desc()];
        if instanced {
            layouts.push(Instance::desc());
        }

        let shader = self
            .device
            .create_shader_module(wgpu::ShaderModuleDescriptor {
                label: Some(shader_path),
                source: wgpu::ShaderSource::Wgsl(src.into()),
            });

        let pipeline_layout = self
            .device
            .create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
                label: Some("pipeline_layout"),
                bind_group_layouts: &[
                    &self.camera_bind_group_layout,
                    &self.texture_bind_group_layout,
                    &self.lighting_bind_group_layout,
                ],
                push_constant_ranges: &[],
            });

        let create = |depth: bool| {
            self.device
                .create_render_pipeline(&wgpu::RenderPipelineDescriptor {
                    label: Some(shader_path),
                    layout: Some(&pipeline_layout),
                    vertex: wgpu::VertexState {
                        module: &shader,
                        entry_point: Some(if instanced { "vs_instanced" } else { "vs_main" }),
                        buffers: &layouts,
                        compilation_options: Default::default(),
                    },
                    fragment: Some(wgpu::FragmentState {
                        module: &shader,
                        entry_point: Some(if depth { "weDepthOnly" } else { "fs_main" }),
                        targets: &[Some(wgpu::ColorTargetState {
                            format: self.format,
                            blend: (!prepass).then_some(wgpu::BlendState::ALPHA_BLENDING),
                            write_mask: if depth {
                                wgpu::ColorWrites::empty()
                            } else {
                                wgpu::ColorWrites::ALL
                            },
                        })],
                        compilation_options: Default::default(),
                    }),
                    primitive: wgpu::PrimitiveState {
                        topology: wgpu::PrimitiveTopology::TriangleList,
                        cull_mode: if back_cull {
                            Some(wgpu::Face::Back)
                        } else {
                            None
                        },
                        ..Default::default()
                    },
                    depth_stencil: Some(wgpu::DepthStencilState {
                        format: DEPTH_FORMAT,
                        depth_write_enabled: !read_only && (!prepass || depth),
                        depth_compare: if prepass && !depth {
                            wgpu::CompareFunction::Equal
                        } else {
                            wgpu::CompareFunction::Less
                        },
                        stencil: wgpu::StencilState::default(),
                        bias: wgpu::DepthBiasState::default(),
                    }),
                    multisample: wgpu::MultisampleState {
                        count: samples,
                        ..Default::default()
                    },
                    multiview: None,
                    cache: None,
                })
        };

        Ok(MaterialPipelines {
            color: create(false),
            depth: prepass.then(|| create(true)),
            prewarm_msaa,
        })
    }
}

#[cfg(target_arch = "wasm32")]
mod web;

// Meshes are already sorted by the selected material pipeline. The same
// commands can be recorded once in a WebGPU bundle or sent straight to a
// native render pass. The depth-only phase precedes all colour draws.
fn mesh_group<'a>(
    encoder: &mut impl wgpu::util::RenderEncoder<'a>,
    pipeline: &'a wgpu::RenderPipeline,
    group: &[super::instancing::Draw<'a>],
) {
    encoder.set_pipeline(pipeline);
    let mut material = None;
    let mut vertices = None;
    let mut indices = None;
    for draw in group {
        let mesh = draw.mesh;
        if material != Some(draw.material()) {
            material = Some(draw.material());
            encoder.set_bind_group(1, material, &[]);
        }
        if vertices != Some(&mesh.vertex_buffer) {
            vertices = Some(&mesh.vertex_buffer);
            encoder.set_vertex_buffer(0, mesh.vertex_buffer.slice(..));
        }
        if indices != Some(&mesh.index_buffer) {
            indices = Some(&mesh.index_buffer);
            encoder.set_index_buffer(mesh.index_buffer.slice(..), wgpu::IndexFormat::Uint32);
        }
        encoder.draw_indexed(draw.batch.indices.clone(), 0, draw.instances.clone());
    }
}

pub struct Renderer {
    #[cfg(target_arch = "wasm32")]
    bundles: web::Bundles,
    timestamps: Option<super::timestamps::Timestamps>,
    instances: InstanceStream,
    pub mesh_upload_ms: f64,
    pub scene_gpu_samples: Vec<(u64, f64)>,
    pub ctx: WgpuContext,
    pub timings: crate::runtime::FrameTimings,
    last_present: web_time::Instant,
    staged_color: Option<wgpu::Texture>,
    reconstruction: Reconstruction,
    pending_ui: Option<EguiOutput>,
    /// Current surface aspect ratio (width / height).  Updated on resize.
    pub aspect: f32,
    pub scene: Scene,
    pub texture_bind_group_layout: wgpu::BindGroupLayout,
    /// Depth texture view — recreated on resize.
    depth_view: wgpu::TextureView,
    samples: u32,
    post: super::camera_pass::CameraPass,
    /// Cache of compiled render pipelines keyed by (shader VFS path, back_cull, instanced, samples).
    pipeline_cache: HashMap<PipelineKey, MaterialPipelines>,
    /// Keys that failed to compile — errors are logged once and then suppressed.
    pipeline_errors: HashSet<PipelineKey>,
    /// Legacy matrix and position followed by the camera's eight custom scalars.
    camera_buffer: wgpu::Buffer,
    camera_bind_group: wgpu::BindGroup,
    /// Stored so that `get_or_build_pipeline` can construct new pipeline layouts.
    camera_bind_group_layout: wgpu::BindGroupLayout,
    /// Lighting uniform buffer (group 2, binding 0).
    lighting_buffer: wgpu::Buffer,
    light_masks: wgpu::Buffer,
    local_lights: wgpu::Buffer,
    sources: FrameLights,
    volume: super::volume::VolumeBuffer,
    shadows: super::shadows::ShadowMaps,
    clusters: Clusters,
    pub debug_lights: bool,
    lighting_bind_group: wgpu::BindGroup,
    lighting_bind_group_layout: wgpu::BindGroupLayout,
    egui_renderer: egui_wgpu::Renderer,
    pub(super) surfaces: super::surfaces::PanelSurfaces,
    pub text: GlyphonText,
}

impl Renderer {
    pub async fn new(ctx: WgpuContext) -> anyhow::Result<Self> {
        // 80 bytes: mat4x4 (64) + vec3 position (12) + f32 pad (4).
        let camera_buffer = ctx.device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("camera_buffer"),
            size: 112,
            usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });

        let camera_bgl = ctx
            .device
            .create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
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
            });

        let camera_bind_group = ctx.device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("camera_bg"),
            layout: &camera_bgl,
            entries: &[wgpu::BindGroupEntry {
                binding: 0,
                resource: camera_buffer.as_entire_binding(),
            }],
        });

        let texture_bgl = ctx
            .device
            .create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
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
            });

        let storage_layout = |binding| wgpu::BindGroupLayoutEntry {
            binding,
            visibility: wgpu::ShaderStages::FRAGMENT,
            ty: wgpu::BindingType::Buffer {
                ty: wgpu::BufferBindingType::Storage { read_only: true },
                has_dynamic_offset: false,
                min_binding_size: None,
            },
            count: None,
        };
        let light_storage = |label, size| {
            ctx.device.create_buffer(&wgpu::BufferDescriptor {
                label: Some(label),
                size,
                usage: wgpu::BufferUsages::STORAGE | wgpu::BufferUsages::COPY_DST,
                mapped_at_creation: false,
            })
        };
        let light_masks = light_storage("cluster_masks", MASK_BYTES);
        let local_lights = light_storage("cluster_lights", LIGHT_BYTES);
        let [shadow_depth, shadow_sampler, shadow_views] = super::shadows::layout();
        let lighting_bgl = ctx
            .device
            .create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
                label: Some("lighting_bgl"),
                entries: &[
                    wgpu::BindGroupLayoutEntry {
                        binding: 0,
                        visibility: wgpu::ShaderStages::FRAGMENT | wgpu::ShaderStages::VERTEX,
                        ty: wgpu::BindingType::Buffer {
                            ty: wgpu::BufferBindingType::Uniform,
                            has_dynamic_offset: false,
                            min_binding_size: None,
                        },
                        count: None,
                    },
                    storage_layout(1),
                    storage_layout(2),
                    storage_layout(3),
                    shadow_depth,
                    shadow_sampler,
                    shadow_views,
                ],
            });

        let lighting_buffer = ctx.device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("lighting_buffer"),
            size: size_of::<GpuLightingData>() as u64,
            usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });

        let volume = super::volume::VolumeBuffer::new(&ctx);
        let shadows = super::shadows::ShadowMaps::new(&ctx.device);
        let lighting_bind_group = super::volume::group(
            &ctx.device,
            &lighting_bgl,
            &lighting_buffer,
            &light_masks,
            &local_lights,
            &volume,
            &shadows,
        );

        let scene = Scene::new();
        let aspect = ctx.config.width as f32 / ctx.config.height.max(1) as f32;
        let depth_view =
            create_depth_view(&ctx.device, ctx.config.width, ctx.config.height, 1, false);
        let egui_renderer =
            egui_wgpu::Renderer::new(&ctx.device, ctx.output_format(), None, 1, false);
        let text = GlyphonText::new();

        Ok(Renderer {
            timestamps: super::timestamps::Timestamps::new(&ctx.device),
            #[cfg(target_arch = "wasm32")]
            bundles: Default::default(),
            instances: InstanceStream::default(),
            mesh_upload_ms: 0.0,
            scene_gpu_samples: Vec::new(),
            aspect,
            scene,
            texture_bind_group_layout: texture_bgl,
            depth_view,
            samples: 1,
            post: super::camera_pass::CameraPass::new(&ctx),
            pipeline_cache: HashMap::new(),
            pipeline_errors: HashSet::new(),
            camera_buffer,
            camera_bind_group,
            camera_bind_group_layout: camera_bgl,
            lighting_buffer,
            light_masks,
            local_lights,
            volume,
            shadows,
            sources: FrameLights::default(),
            clusters: Clusters::default(),
            debug_lights: false,
            lighting_bind_group,
            lighting_bind_group_layout: lighting_bgl,
            egui_renderer,
            surfaces: Default::default(),
            text,
            timings: Default::default(),
            last_present: web_time::Instant::now(),
            staged_color: None,
            reconstruction: Reconstruction::new([ctx.config.width, ctx.config.height]),
            pending_ui: None,
            ctx,
        })
    }

    /// Return a reference to the compiled pipeline for `shader_path`, building
    /// it on first use.  `back_cull = true` enables back-face culling (use for
    /// 3-D meshes); `false` disables it (use for flat sprites and text).
    /// Returns `None` if the shader has already failed (error was logged once).
    pub fn get_or_build_pipeline(
        &mut self,
        vfs: &dyn Vfs,
        shader_path: &str,
        back_cull: bool,
    ) -> Option<&wgpu::RenderPipeline> {
        self.pipeline_for(vfs, shader_path, back_cull, false)
    }

    fn pipeline_for(
        &mut self,
        vfs: &dyn Vfs,
        shader_path: &str,
        back_cull: bool,
        instanced: bool,
    ) -> Option<&wgpu::RenderPipeline> {
        let key = (shader_path.to_owned(), back_cull, instanced, self.samples);
        if self.pipeline_errors.contains(&key) {
            return None;
        }
        if !self.pipeline_cache.contains_key(&key) {
            self.material_compiler(self.samples).compile_variants(
                vfs,
                (shader_path, back_cull, instanced),
                &mut self.pipeline_cache,
                &mut self.pipeline_errors,
            );
        }
        self.pipeline_cache.get(&key).map(|p| &p.color)
    }

    pub(super) fn material_compiler(&self, samples: u32) -> MaterialCompiler {
        MaterialCompiler {
            device: self.ctx.device.clone(),
            format: self.ctx.output_format(),
            camera_bind_group_layout: self.camera_bind_group_layout.clone(),
            texture_bind_group_layout: self.texture_bind_group_layout.clone(),
            lighting_bind_group_layout: self.lighting_bind_group_layout.clone(),
            #[cfg(not(target_arch = "wasm32"))]
            post_layout: self.post.layout.clone(),
            samples: if samples == 4 { 4 } else { 1 },
        }
    }

    #[cfg(not(target_arch = "wasm32"))]
    pub(super) fn install_shaders(&mut self, shaders: OpeningShaders) {
        self.pipeline_cache.extend(shaders.ready);
        self.pipeline_errors.extend(shaders.errors);
        if let Some((path, pipeline)) = shaders.camera {
            self.post.effects.insert(path, pipeline);
        }
    }

    /// Non-blocking, delayed readbacks for the frame trace. No data when disabled.
    pub fn gpu_passes(&self) -> &[super::GpuTimes] {
        self.timestamps.as_ref().map_or(&[], |t| &t.completed)
    }

    /// Render one frame.
    ///
    /// `camera_vp` — the combined view-projection matrix for this frame.
    ///   * `Some(mat)` — normal render with the provided camera.
    ///   * `None`      — no active camera; clears to black.
    pub fn render(
        &mut self,
        camera_vp: Option<Mat4>,
        camera_pos: Option<Vec3>,
        egui_output: Option<&EguiOutput>,
        vfs: &dyn Vfs,
    ) -> anyhow::Result<()> {
        self.render_viewport(camera_vp, camera_pos, egui_output, vfs, None)
    }

    pub fn render_viewport(
        &mut self,
        camera_vp: Option<Mat4>,
        camera_pos: Option<Vec3>,
        egui_output: Option<&EguiOutput>,
        vfs: &dyn Vfs,
        viewport: Option<[u32; 4]>,
    ) -> anyhow::Result<()> {
        let frame_start = web_time::Instant::now();
        let Some(frame) = self.ctx.acquire_frame()? else {
            return Ok(());
        };
        self.render_acquired(frame, camera_vp, camera_pos, egui_output, vfs, viewport)?;
        self.timings.cpu_ms = frame_start.elapsed().as_secs_f64() * 1000.0;
        Ok(())
    }

    pub fn render_acquired(
        &mut self,
        frame: AcquiredFrame,
        camera_vp: Option<Mat4>,
        camera_pos: Option<Vec3>,
        egui_output: Option<&EguiOutput>,
        vfs: &dyn Vfs,
        viewport: Option<[u32; 4]>,
    ) -> anyhow::Result<()> {
        self.draw_frame(
            Some(frame),
            camera_vp,
            camera_pos,
            egui_output,
            vfs,
            viewport,
        )
    }

    pub fn can_stage_frame(&self) -> bool {
        self.ctx
            .config
            .usage
            .contains(wgpu::TextureUsages::COPY_DST)
    }

    /// Issue scene, effect and UI work before DXGI releases the next back
    /// buffer. Only one such frame may be outstanding. A single intermediate
    /// is sufficient because all writes and copies share the graphics queue.
    pub fn stage_frame(
        &mut self,
        camera_vp: Option<Mat4>,
        camera_pos: Option<Vec3>,
        egui_output: Option<&EguiOutput>,
        vfs: &dyn Vfs,
    ) -> anyhow::Result<()> {
        anyhow::ensure!(
            self.can_stage_frame(),
            "surface does not support a queued frame"
        );
        self.draw_frame(None, camera_vp, camera_pos, egui_output, vfs, None)
    }

    fn draw_frame(
        &mut self,
        frame: Option<AcquiredFrame>,
        camera_vp: Option<Mat4>,
        camera_pos: Option<Vec3>,
        egui_output: Option<&EguiOutput>,
        vfs: &dyn Vfs,
        viewport: Option<[u32; 4]>,
    ) -> anyhow::Result<()> {
        let frame_start = web_time::Instant::now();
        let mut draws = 0;
        let mut saved_draws = 0;
        let passes = super::timestamps::Passes {
            post: self.post.active(),
            reconstruction: self.reconstruction.active(),
        };
        let vp = camera_vp.unwrap_or(Mat4::IDENTITY);
        let pos = camera_pos.unwrap_or(Vec3::ZERO);
        // Keep the 80-byte prefix stable for older material layouts.
        let mut cam_data = [0u8; 112];
        cam_data[..64].copy_from_slice(cast_slice(&vp.to_cols_array()));
        cam_data[64..76].copy_from_slice(cast_slice(&pos.to_array()));
        cam_data[80..].copy_from_slice(cast_slice(&self.post.params));
        self.ctx
            .queue
            .write_buffer(&self.camera_buffer, 0, &cam_data);

        let extents = self.reconstruction.size;
        let viewport = viewport.map(|rect| {
            let scale = self.reconstruction.settings.render_scale;
            rect.map(|n| (n as f32 * scale).round() as u32)
        });
        if camera_vp.is_some()
            && let Some(rect) =
                clipped_viewport(viewport.unwrap_or([0, 0, extents[0], extents[1]]), extents)
        {
            let volume_changed = self
                .volume
                .sync(&self.ctx, vfs, self.sources.volume.as_ref());
            let n = self.sources.local.len();
            if self.volume.count == 0 {
                self.sources.local.extend_from_slice(&self.sources.baked);
            }
            let legacy = self
                .clusters
                .prepare(&self.sources, vp, pos, rect, self.debug_lights);
            self.sources.local.truncate(n);
            let shadows_changed = self.shadows.prepare(
                &self.ctx.device,
                &mut self.clusters.lights,
                &mut self.clusters.stats,
                self.debug_lights,
            );
            if volume_changed || shadows_changed {
                self.lighting_bind_group = super::volume::group(
                    &self.ctx.device,
                    &self.lighting_bind_group_layout,
                    &self.lighting_buffer,
                    &self.light_masks,
                    &self.local_lights,
                    &self.volume,
                    &self.shadows,
                );
            }
            self.clusters.stats.probes = self.volume.count;
            self.clusters.stats.baked = if self.volume.count > 0 {
                self.sources.baked.len() as u32
            } else {
                0
            };
            let queue = &self.ctx.queue;
            queue.write_buffer(&self.lighting_buffer, 0, bytemuck::bytes_of(&legacy));
            queue.write_buffer(&self.light_masks, 0, cast_slice(&self.clusters.mask));
            if !self.clusters.lights.is_empty() {
                queue.write_buffer(&self.local_lights, 0, cast_slice(&self.clusters.lights));
            }
        } else {
            self.clusters.stats = Default::default();
        }
        let encode_start = web_time::Instant::now();
        let output = if let Some(frame) = &frame {
            self.ctx.output_view(frame)
        } else {
            let cfg = &self.ctx.config;
            let size = wgpu::Extent3d {
                width: cfg.width,
                height: cfg.height,
                depth_or_array_layers: 1,
            };
            if self
                .staged_color
                .as_ref()
                .is_none_or(|t| t.size() != size || t.format() != self.ctx.output_format())
            {
                self.staged_color = None;
            }
            self.staged_color
                .get_or_insert_with(|| {
                    self.ctx.device.create_texture(&wgpu::TextureDescriptor {
                        label: Some("queued presentation colour"),
                        size,
                        mip_level_count: 1,
                        sample_count: 1,
                        dimension: wgpu::TextureDimension::D2,
                        format: self.ctx.output_format(),
                        usage: wgpu::TextureUsages::RENDER_ATTACHMENT
                            | wgpu::TextureUsages::COPY_SRC,
                        view_formats: &[],
                    })
                })
                .create_view(&Default::default())
        };
        let view = self.reconstruction.begin(&output);
        let mut encoder = self
            .ctx
            .device
            .create_command_encoder(&wgpu::CommandEncoderDescriptor {
                label: Some("render_encoder"),
            });
        let upload = web_time::Instant::now();
        let frustum = super::visibility::Frustum::new(vp);
        self.scene
            .upload_meshes(&mut encoder, &self.ctx.device, &frustum);
        self.mesh_upload_ms = upload.elapsed().as_secs_f64() * 1000.0;
        if self.clusters.stats.shadow_faces > 0 {
            self.shadows.render(
                &self.ctx,
                &mut encoder,
                &self.scene,
                &mut self.clusters.stats,
            )?;
        }

        // Upload egui texture deltas before any render pass.
        let egui_staging = if let Some(egui) = egui_output {
            for (id, delta) in &egui.textures_delta.set {
                self.egui_renderer
                    .update_texture(&self.ctx.device, &self.ctx.queue, *id, delta);
            }
            self.egui_renderer.update_buffers(
                &self.ctx.device,
                &self.ctx.queue,
                &mut encoder,
                &egui.paint_jobs,
                &egui.screen_descriptor,
            )
        } else {
            Vec::new()
        };

        let clear_color = if viewport.is_some() {
            wgpu::Color {
                r: 0.022,
                g: 0.026,
                b: 0.034,
                a: 1.0,
            }
        } else if camera_vp.is_some() {
            wgpu::Color {
                r: 0.1,
                g: 0.1,
                b: 0.15,
                a: 1.0,
            }
        } else {
            wgpu::Color {
                r: 0.0,
                g: 0.0,
                b: 0.0,
                a: 1.0,
            }
        };

        let clip = clipped_viewport(viewport.unwrap_or([0, 0, extents[0], extents[1]]), extents);
        self.post.prepare(
            &self.ctx,
            vfs,
            clip.filter(|_| camera_vp.is_some() && !self.debug_lights),
        );
        // Pre-warm any pipelines that are not yet compiled.  This must happen
        // outside the render pass (pipelines cannot be built mid-pass).
        // Collect (path, back_cull) pairs for every drawable that needs a pipeline.
        if camera_vp.is_some() {
            let keys: HashSet<_> = self
                .scene
                .entity_sprites
                .values()
                .map(|q| (q.shader_path.as_str(), false, false))
                .chain(
                    self.text
                        .quads()
                        .map(|q| (q.shader_path.as_str(), false, false)),
                )
                .chain(self.scene.entity_meshes.values().flat_map(|d| {
                    d.batches
                        .iter()
                        .map(|b| (d.shader_path.as_str(), b.back_cull, d.mode != Mode::Cpu))
                }))
                .collect();
            let pipeline_keys: Vec<_> = keys
                .into_iter()
                .map(|(path, cull, instanced)| (path.to_owned(), cull, instanced))
                .collect();
            for (path, back_cull, instanced) in &pipeline_keys {
                self.pipeline_for(vfs, path, *back_cull, *instanced);
            }
        }

        let meshes = if camera_vp.is_some() {
            let prepare = web_time::Instant::now();
            let meshes = self.instances.prepare(
                self.scene
                    .entity_meshes
                    .values()
                    .filter(|mesh| frustum.contains(mesh.world_bounds)),
                &self.ctx.device,
                &self.ctx.queue,
            )?;
            self.mesh_upload_ms += prepare.elapsed().as_secs_f64() * 1000.0;
            meshes
        } else {
            Vec::new()
        };

        #[cfg(target_vendor = "uwp")]
        if matches!(self.timings.frame_number, 0 | 60) {
            let mut buckets = std::collections::BTreeMap::new();
            for mesh in self.scene.entity_meshes.values() {
                let bucket = buckets
                    .entry(&mesh.shader_path)
                    .or_insert((0usize, 0usize, 0usize));
                bucket.0 += 1;
                bucket.1 += usize::from(frustum.contains(mesh.world_bounds));
            }
            for draw in &meshes {
                if let Some(bucket) = buckets.get_mut(&draw.mesh.shader_path) {
                    bucket.2 += 1;
                }
            }
            tracing::info!(
                adapter = %self.ctx.adapter_name, samples = self.samples,
                pipelines = self.pipeline_cache.len(), failed = self.pipeline_errors.len(),
                "Scene meshes (loaded, visible, draws): {buckets:?}"
            );
        }

        // Main scene pass — sprites, meshes, and text share the same pass.
        {
            let output_view = self.post.target(&view);
            let msaa = self.post.msaa.as_ref();
            let mut rpass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some("main_pass"),
                color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                    view: msaa.unwrap_or(output_view),
                    resolve_target: msaa.map(|_| output_view),
                    ops: wgpu::Operations {
                        load: wgpu::LoadOp::Clear(clear_color),
                        store: if msaa.is_some() {
                            wgpu::StoreOp::Discard
                        } else {
                            wgpu::StoreOp::Store
                        },
                    },
                })],
                depth_stencil_attachment: Some(wgpu::RenderPassDepthStencilAttachment {
                    view: &self.depth_view,
                    depth_ops: Some(wgpu::Operations {
                        load: wgpu::LoadOp::Clear(1.0),
                        store: wgpu::StoreOp::Store,
                    }),
                    stencil_ops: None,
                }),
                timestamp_writes: self.timestamps.as_ref().and_then(|timer| timer.writes(1)),
                occlusion_query_set: None,
            });

            if camera_vp.is_some()
                && let Some([x, y, width, height]) =
                    clipped_viewport(viewport.unwrap_or([0, 0, extents[0], extents[1]]), extents)
            {
                rpass.set_bind_group(0, &self.camera_bind_group, &[]);
                rpass.set_viewport(x as f32, y as f32, width as f32, height as f32, 0.0, 1.0);
                rpass.set_scissor_rect(x, y, width, height);
                rpass.set_bind_group(2, &self.lighting_bind_group, &[]);

                // --- Sprites grouped by shader ------------------------------------
                // Collect (shader_path, entity_idx) pairs so we can sort by shader.
                let mut sprite_by_shader: Vec<(&str, u32)> = self
                    .scene
                    .entity_sprites
                    .iter()
                    .map(|(&idx, q)| (q.shader_path.as_str(), idx))
                    .collect();
                sprite_by_shader.sort_unstable_by_key(|(s, _)| *s);

                let mut current_shader: Option<&str> = None;
                for (shader, idx) in &sprite_by_shader {
                    if current_shader != Some(shader) {
                        match self.pipeline_cache.get(&(
                            shader.to_string(),
                            false,
                            false,
                            self.samples,
                        )) {
                            Some(pipeline) => {
                                rpass.set_pipeline(&pipeline.color);
                                current_shader = Some(shader);
                            }
                            None => {
                                current_shader = None;
                                continue;
                            }
                        }
                    }
                    if current_shader.is_none() {
                        continue;
                    }
                    if let Some(quad) = self.scene.entity_sprites.get(idx) {
                        let material = self.surfaces.material(*idx).unwrap_or(&quad.bind_group);
                        rpass.set_bind_group(1, material, &[]);
                        rpass.set_vertex_buffer(0, quad.vertex_buffer.slice(..));
                        rpass.set_index_buffer(
                            quad.index_buffer.slice(..),
                            wgpu::IndexFormat::Uint16,
                        );
                        draws += 1;
                        rpass.draw_indexed(0..6, 0, 0..1);
                    }
                }

                // Meshes grouped by shader. WebGPU resets the pass's bindings
                // after a render bundle, including the camera and lights.
                let mut rebind = false;
                if let Some(buffer) = &self.instances.buffer {
                    rpass.set_vertex_buffer(1, buffer.slice(..));
                }
                #[cfg(target_arch = "wasm32")]
                self.bundles.begin();
                for depth in [true, false] {
                    for group in meshes.chunk_by(|a, b| a.pipeline() == b.pipeline()) {
                        let key = group[0].pipeline();
                        let Some(pipelines) = self.pipeline_cache.get(&(
                            key.0.to_owned(),
                            key.1,
                            key.2,
                            self.samples,
                        )) else {
                            continue;
                        };
                        let Some(pipeline) = (if depth {
                            pipelines.depth.as_ref()
                        } else {
                            Some(&pipelines.color)
                        }) else {
                            continue;
                        };
                        draws += group.len() as u32;
                        saved_draws += group
                            .iter()
                            .map(|d| d.instances.len() as u32 - 1)
                            .sum::<u32>();
                        #[cfg(target_arch = "wasm32")]
                        if let Some(bundle) = self.bundles.prepare(
                            &self.ctx,
                            self.samples,
                            pipeline,
                            group,
                            &self.camera_bind_group,
                            &self.lighting_bind_group,
                            self.instances.buffer.as_ref().filter(|_| key.2),
                        ) {
                            rpass.execute_bundles(std::iter::once(bundle));
                            rebind = true;
                            continue;
                        }
                        if rebind {
                            rpass.set_bind_group(0, &self.camera_bind_group, &[]);
                            rpass.set_bind_group(2, &self.lighting_bind_group, &[]);
                            if let Some(buffer) = &self.instances.buffer {
                                rpass.set_vertex_buffer(1, buffer.slice(..));
                            }
                            rebind = false;
                        }
                        mesh_group(&mut rpass, pipeline, group);
                    }
                }
                #[cfg(target_arch = "wasm32")]
                self.bundles.end();
                if rebind {
                    rpass.set_bind_group(0, &self.camera_bind_group, &[]);
                    rpass.set_bind_group(2, &self.lighting_bind_group, &[]);
                }

                // --- Text quads grouped by shader (no back-cull) ------------------
                let mut text_by_shader: Vec<(&str, &scene::TexturedQuad)> = self
                    .text
                    .quads()
                    .map(|q| (q.shader_path.as_str(), q))
                    .collect();
                text_by_shader.sort_unstable_by_key(|(s, _)| *s);

                let mut current_text_shader: Option<&str> = None;
                for (shader, quad) in &text_by_shader {
                    if current_text_shader != Some(shader) {
                        match self.pipeline_cache.get(&(
                            shader.to_string(),
                            false,
                            false,
                            self.samples,
                        )) {
                            Some(pipeline) => {
                                rpass.set_pipeline(&pipeline.color);
                                current_text_shader = Some(shader);
                            }
                            None => {
                                current_text_shader = None;
                                continue;
                            }
                        }
                    }
                    if current_text_shader.is_none() {
                        continue;
                    }
                    rpass.set_bind_group(1, &quad.bind_group, &[]);
                    rpass.set_vertex_buffer(0, quad.vertex_buffer.slice(..));
                    rpass.set_index_buffer(quad.index_buffer.slice(..), wgpu::IndexFormat::Uint16);
                    draws += 1;
                    rpass.draw_indexed(0..6, 0, 0..1);
                }
            }
        }

        if passes.post {
            let writes = self.timestamps.as_ref().and_then(|timer| timer.writes(2));
            self.post.draw(&mut encoder, &view, clear_color, writes);
            draws += 1;
        }
        if passes.reconstruction {
            let writes = self
                .timestamps
                .as_ref()
                .and_then(|timer| timer.writes(passes.last()));
            let sample = camera_vp.filter(|_| viewport.is_none()).map(|vp| Sample {
                vp,
                eye: pos,
                at: frame_start,
            });
            draws += self.reconstruction.resolve(
                &self.ctx.device,
                &self.ctx.queue,
                &mut encoder,
                &self.depth_view,
                &output,
                sample,
                writes,
            );
        }
        let readback = self
            .timestamps
            .as_mut()
            .and_then(|timer| timer.resolve(&mut encoder, passes));
        if let Some(egui) = egui_output {
            draw_overlay(&mut encoder, &self.egui_renderer, &output, egui);
        }

        let main_cmd = encoder.finish();
        let encode_ms = encode_start.elapsed().as_secs_f64() * 1000.0;
        let submit_start = web_time::Instant::now();
        self.ctx
            .queue
            .submit(egui_staging.into_iter().chain(std::iter::once(main_cmd)));

        if let Some(timer) = self.timestamps.as_mut() {
            timer.collect(
                readback,
                self.timings.frame_number + 1,
                passes,
                &self.ctx.queue,
                &mut self.scene_gpu_samples,
            );
        }
        let submit_ms = submit_start.elapsed().as_secs_f64() * 1000.0;
        if let Some(egui) = egui_output {
            if self.reconstruction.pending {
                self.pending_ui = Some(EguiOutput {
                    paint_jobs: egui.paint_jobs.clone(),
                    textures_delta: egui::TexturesDelta {
                        set: Vec::new(),
                        free: egui.textures_delta.free.clone(),
                    },
                    screen_descriptor: egui_wgpu::ScreenDescriptor {
                        size_in_pixels: egui.screen_descriptor.size_in_pixels,
                        pixels_per_point: egui.screen_descriptor.pixels_per_point,
                    },
                });
            } else {
                for id in &egui.textures_delta.free {
                    self.egui_renderer.free_texture(id);
                }
            }
        }

        self.timings = crate::runtime::FrameTimings {
            frame_number: self.timings.frame_number + 1,
            presented_frames: self.timings.presented_frames,
            generated_frames: self.timings.generated_frames,
            render_width: extents[0],
            render_height: extents[1],

            encode_ms,
            submit_ms,
            cpu_ms: frame_start.elapsed().as_secs_f64() * 1000.0,
            draw_calls: draws,
            unbatched_draw_calls: draws + saved_draws,
            lighting: self.clusters.stats,
            width: self.ctx.config.width,
            height: self.ctx.config.height,
            adapter: self.ctx.adapter_name.clone(),
            ..Default::default()
        };
        if let Some(frame) = frame {
            self.present(frame, web_time::Instant::now());
        }
        Ok(())
    }

    pub fn present_staged(&mut self, frame: AcquiredFrame) -> anyhow::Result<()> {
        let begin = web_time::Instant::now();
        let src = self
            .staged_color
            .as_ref()
            .ok_or_else(|| anyhow::anyhow!("no staged colour"))?;
        let dst = &frame.output.texture;
        anyhow::ensure!(
            src.size() == dst.size() && src.format() == dst.format(),
            "surface changed during a queued frame"
        );
        let mut copy = self
            .ctx
            .device
            .create_command_encoder(&wgpu::CommandEncoderDescriptor {
                label: Some("present queued colour"),
            });
        copy.copy_texture_to_texture(src.as_image_copy(), dst.as_image_copy(), src.size());
        self.ctx.queue.submit([copy.finish()]);
        self.present(frame, begin);
        Ok(())
    }

    fn present(&mut self, frame: AcquiredFrame, begin: web_time::Instant) {
        self.ctx.pre_present_notify();
        frame.output.present();
        let now = web_time::Instant::now();
        self.timings.presented_frames += 1;
        self.timings.generated_frames += u64::from(self.reconstruction.pending);
        self.timings.frame_ms = now.duration_since(self.last_present).as_secs_f64() * 1000.;
        self.timings.acquire_ms = frame.acquire_ms;
        self.timings.present_ms = now.duration_since(begin).as_secs_f64() * 1000.;
        self.timings.cpu_ms += self.timings.present_ms;
        self.last_present = now;
    }

    pub fn follow_up_pending(&self) -> bool {
        self.reconstruction.pending
    }

    fn release_overlay(&mut self) {
        if let Some(ui) = self.pending_ui.take() {
            for id in &ui.textures_delta.free {
                self.egui_renderer.free_texture(id);
            }
        }
    }

    /// The midpoint has been presented. Send its real endpoint at the
    /// next display opportunity. No surface image stays acquired between calls.
    pub fn present_follow_up(&mut self, frame: AcquiredFrame) -> anyhow::Result<()> {
        anyhow::ensure!(
            self.follow_up_pending(),
            "no reconstruction endpoint pending"
        );
        let output = self.ctx.output_view(&frame);
        let mut encoder = self
            .ctx
            .device
            .create_command_encoder(&wgpu::CommandEncoderDescriptor {
                label: Some("real endpoint"),
            });
        self.reconstruction
            .spatial(&self.ctx.device, &mut encoder, &output, None);
        if let Some(ui) = &self.pending_ui {
            draw_overlay(&mut encoder, &self.egui_renderer, &output, ui);
        }
        self.ctx.queue.submit([encoder.finish()]);
        self.ctx.pre_present_notify();
        frame.output.present();
        self.timings.presented_frames += 1;
        self.reconstruction.pending = false;
        self.release_overlay();
        Ok(())
    }

    pub fn reset_presentation(&mut self) {
        self.reconstruction.reset();
        self.release_overlay();
    }

    fn configure_targets(&mut self, samples: u32, settings: PresentationSettings) {
        let settings = settings.bounded();
        let size = [self.ctx.config.width, self.ctx.config.height];
        let dimensions = settings.size(size);
        if self.samples != samples
            || self.reconstruction.size != dimensions
            || self.reconstruction.settings.frame_generation != settings.frame_generation
        {
            self.reset_presentation();
            self.samples = samples;
            self.depth_view = create_depth_view(
                &self.ctx.device,
                dimensions[0],
                dimensions[1],
                samples,
                settings.frame_generation,
            );
            self.post.resize(&self.ctx, samples, dimensions);
        }
        self.reconstruction.configure(
            &self.ctx.device,
            self.ctx.output_format(),
            size,
            samples,
            settings,
        );
    }

    pub fn set_presentation(&mut self, settings: PresentationSettings) {
        if self.reconstruction.settings != settings.bounded() {
            self.configure_targets(self.samples, settings);
        }
    }

    pub fn presentation(&self) -> PresentationSettings {
        self.reconstruction.settings
    }

    /// Invalidate a resident bake after an editor rebuild.
    pub fn reload_light_volume(&mut self) {
        self.volume.dirty = true;
    }

    /// Studio reloads modified shader assets at a frame boundary.
    pub fn reload_shaders(&mut self) {
        self.pipeline_cache.clear();
        self.pipeline_errors.clear();
        self.post.invalidate();
    }

    pub fn update_lighting(&mut self, data: FrameLights) {
        self.sources = data;
    }

    pub fn configure_camera(&mut self, camera: Option<&crate::ecs::CameraComponent>) {
        let samples = if camera.is_some_and(|cam| cam.msaa == 4) {
            4
        } else {
            1
        };
        if samples != self.samples {
            self.configure_targets(samples, self.reconstruction.settings);
        }
        self.post.configure(
            camera.and_then(|cam| cam.post_shader.as_deref()),
            camera.map_or([0.; 8], |cam| cam.post_params),
        );
    }

    pub fn resize(&mut self, width: u32, height: u32) {
        if width == 0 || height == 0 {
            return;
        }
        self.ctx.resize(width, height);
        self.aspect = width as f32 / height.max(1) as f32;
        self.staged_color = None;
        self.reset_presentation();
        self.configure_targets(self.samples, self.reconstruction.settings);
    }
}

#[cfg(test)]
mod tests {
    use super::{clipped_viewport, uses_depth_prepass};

    #[test]
    fn depth_optimization_is_opt_in_and_only_opaque() {
        let tag = "// whatever:depth-prepass";
        let opaque = format!("// whatever:instanced-opaque\n{tag}");
        assert!(uses_depth_prepass(&opaque, true));
        assert!(!uses_depth_prepass(&opaque, false));
        assert!(!uses_depth_prepass("// whatever:instanced-opaque", true));
        assert!(!uses_depth_prepass(
            &format!("// whatever:instanced\n{tag}"),
            true
        ));
        assert!(!uses_depth_prepass(&format!("{opaque}-extra"), true));
    }
    #[test]
    fn scene_viewports_outside_the_target_do_not_generate_gpu_commands() {
        assert_eq!(
            clipped_viewport([10, 20, 800, 600], [640, 480]),
            Some([10, 20, 630, 460])
        );
        for rect in [
            [u32::MAX, u32::MAX, 1, 1],
            [640, 0, 1, 1],
            [0, 480, 1, 1],
            [0, 0, 0, 1],
            [0, 0, 1, 0],
        ] {
            assert!(clipped_viewport(rect, [640, 480]).is_none());
        }
        assert_eq!(
            clipped_viewport([0, 0, u32::MAX, u32::MAX], [640, 480]),
            Some([0, 0, 640, 480])
        );
        assert!(clipped_viewport([0, 0, 1, 1], [0, 0]).is_none());
    }
}
