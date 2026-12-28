use super::clusters::FrameLights;
use super::instancing::{Instance, Mode};
use super::reconstruction::{PresentationSettings, Reconstruction, Sample};
use super::timestamps::{GpuStage, Submission, Timestamps, Work};
use super::{AcquiredFrame, GlyphonText, Scene, Vertex, WgpuContext};
use crate::vfs::{Vfs, VfsPath};
use anyhow::{Context, anyhow};
use glam::{Mat4, Vec3};
use std::collections::{HashMap, HashSet};

const DEPTH_FORMAT: wgpu::TextureFormat = wgpu::TextureFormat::Depth32Float;

fn clipped_viewport(rect: [u32; 4], surface: [u32; 2]) -> Option<[u32; 4]> {
    let [x, y, width, height] = rect;
    let width = width.min(surface[0].saturating_sub(x));
    let height = height.min(surface[1].saturating_sub(y));
    (width > 0 && height > 0).then_some([x, y, width, height])
}

pub(super) fn create_depth_view(
    device: &wgpu::Device,
    width: u32,
    height: u32,
    samples: u32,
    sampled: bool,
) -> wgpu::TextureView {
    super::gpu::Image::target([width, height], DEPTH_FORMAT, samples, sampled)
        .create(device, "depth_texture", &[])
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
    timer: Option<&Timestamps>,
) {
    let mut rpass = super::gpu::Pass {
        color: Some((view, wgpu::LoadOp::Load)),
        timestamps: timer.and_then(|t| t.pass(GpuStage::Ui, "", Work::default())),
        ..Default::default()
    }
    .begin(encoder, "egui_pass")
    .forget_lifetime();
    renderer.render(&mut rpass, &egui.paint_jobs, &egui.screen_descriptor);
}

#[derive(Clone, Copy, PartialEq, Eq, Hash)]
enum Pass {
    Scene(u32),
    Reflection,
}
type PipelineKey = (String, bool, bool, Pass);
pub(super) const BASIC_REFLECTION: &str = include_str!("planar/basic.wgsl");

struct MaterialPipelines {
    glass: bool,
    color: wgpu::RenderPipeline,
    depth: Option<wgpu::RenderPipeline>,
    early_color: bool,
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
    pub kind: super::planar::Kind,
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
        let kind = super::planar::Kind::from_source(original.as_bytes());
        let read_only = marked("// whatever:depth-read-only");
        let prepass = kind != super::planar::Kind::Glass
            && !read_only
            && uses_depth_prepass(original, instanced);
        if prepass {
            code.push_str(
                "\n@fragment fn weDepthOnly() -> @location(0) vec4f { return vec4f(0.); }\n",
            );
        }
        if instanced {
            code.push('\n');
            let template = include_str!("instance.wgsl");
            if super::materials::uses_atlas(original.as_bytes()) {
                code.push_str(
                    &template
                        .replace("/*atlas_parameter*/", ", @location(7) weRect: vec4f")
                        .replace(
                            "/*atlas_uv*/",
                            "world.tex_coords = weRect.xy + local.tex_coords * weRect.zw;",
                        ),
                );
            } else {
                code.push_str(template);
            }
        }
        Self {
            kind,
            code,
            read_only,
            prepass,
            prewarm_msaa: marked("// whatever:prewarm-msaa")
                || (!cfg!(any(
                    target_vendor = "uwp",
                    target_os = "ios",
                    target_os = "android"
                )) && marked("// whatever:prewarm-msaa-desktop")),
        }
    }
}

#[cfg(not(target_arch = "wasm32"))]
pub(super) struct OpeningShaders {
    ready: HashMap<PipelineKey, MaterialPipelines>,
    errors: HashSet<PipelineKey>,
    camera: Option<(String, Option<super::camera_pass::Effect>)>,
}

/// Resource handles needed to compile pipelines off the presentation
/// thread. Does not borrow a swapchain, surface size, or mutable renderer.
pub(super) struct MaterialCompiler {
    device: wgpu::Device,
    format: wgpu::TextureFormat,
    camera_bind_group_layout: wgpu::BindGroupLayout,
    texture_bind_group_layout: wgpu::BindGroupLayout,
    glass_layout: wgpu::BindGroupLayout,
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
        if !scene.panes.is_empty() {
            progress.task("Preparing planar reflections", "Mesh detail levels", None);
            let mut keys = std::collections::BTreeSet::new();
            for m in scene
                .entity_meshes
                .values()
                .filter(|m| m.reflection.reflects() && m.visible_in(true))
            {
                m.prepare_lods(&self.device);
                for batch in m.batches.iter() {
                    keys.insert((m.reflection_shader(), batch.back_cull, m.mode != Mode::Cpu));
                }
            }
            for key in keys {
                self.compile_reflection(vfs, key, &mut ready, &mut errors);
            }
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
            let key = (path.to_owned(), cull, instanced, Pass::Scene(samples));
            if errors.contains(&key) || ready.contains_key(&key) {
                continue;
            }
            match self.compile_pipeline(vfs, path, cull, instanced, Pass::Scene(samples)) {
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

    fn compile_reflection(
        &self,
        vfs: &dyn Vfs,
        (path, cull, instanced): (&str, bool, bool),
        ready: &mut HashMap<PipelineKey, MaterialPipelines>,
        errors: &mut HashSet<PipelineKey>,
    ) {
        let key = (path.to_owned(), cull, instanced, Pass::Reflection);
        if ready.contains_key(&key) || errors.contains(&key) {
            return;
        }
        match self.compile_pipeline(vfs, path, cull, instanced, Pass::Reflection) {
            Ok(pipeline) => {
                ready.insert(key, pipeline);
            }
            Err(e) => {
                tracing::error!(shader = path, "reflection material disabled: {e:#}");
                errors.insert(key);
            }
        }
    }

    fn compile_pipeline(
        &self,
        vfs: &dyn Vfs,
        shader_path: &str,
        back_cull: bool,
        instanced: bool,
        pass: Pass,
    ) -> anyhow::Result<MaterialPipelines> {
        let reflection = pass == Pass::Reflection;
        let samples = match pass {
            Pass::Scene(n) => n,
            Pass::Reflection => 1,
        };
        let original = if reflection && shader_path.is_empty() {
            BASIC_REFLECTION.to_owned()
        } else {
            let vfs_path = VfsPath::parse(shader_path)
                .ok_or_else(|| anyhow!("invalid VFS path for shader '{shader_path}'"))?;
            let src = vfs.read(&vfs_path).context("read shader source")?;
            String::from_utf8(src).context("shader source is not valid UTF-8")?
        };
        let MaterialSource {
            kind,
            code: src,
            read_only,
            prepass,
            prewarm_msaa,
        } = MaterialSource::new(&original, instanced);
        let glass = kind == super::planar::Kind::Glass;
        // Avoid a second vertex pass on mobile tile renderers. Keep the
        // tagged opaque draws ahead of transparency.
        let opaque = prepass && !reflection;
        let early_color = opaque && cfg!(any(target_os = "ios", target_os = "android"));
        let prepass = opaque && !early_color;
        let fragment = if reflection && kind == super::planar::Kind::Custom {
            "fs_reflection"
        } else {
            "fs_main"
        };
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

        let array_layout = super::materials::uses_array(original.as_bytes())
            .then(|| super::materials::layout(&self.device));
        let mut groups = vec![
            &self.camera_bind_group_layout,
            array_layout
                .as_ref()
                .unwrap_or(&self.texture_bind_group_layout),
            &self.lighting_bind_group_layout,
        ];
        if glass {
            groups.push(&self.glass_layout);
        }
        let pipeline_layout = self
            .device
            .create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
                label: Some("pipeline_layout"),
                bind_group_layouts: &groups,
                push_constant_ranges: &[],
            });

        let create = |depth: bool| {
            let target = wgpu::ColorTargetState {
                format: self.format,
                blend: (!opaque && !reflection).then_some(wgpu::BlendState::ALPHA_BLENDING),
                write_mask: if depth {
                    wgpu::ColorWrites::empty()
                } else {
                    wgpu::ColorWrites::ALL
                },
            };
            super::gpu::Pipeline {
                label: shader_path,
                layout: Some(&pipeline_layout),
                module: &shader,
                vertex: if instanced { "vs_instanced" } else { "vs_main" },
                buffers: &layouts,
                fragment: Some((if depth { "weDepthOnly" } else { fragment }, target)),
                primitive: wgpu::PrimitiveState {
                    cull_mode: back_cull.then_some(wgpu::Face::Back),
                    ..Default::default()
                },
                depth: Some(super::gpu::depth_state(
                    DEPTH_FORMAT,
                    reflection || (!read_only && (!prepass || depth)),
                    if prepass && !depth {
                        wgpu::CompareFunction::Equal
                    } else {
                        wgpu::CompareFunction::Less
                    },
                )),
                samples,
            }
            .create(&self.device)
        };

        Ok(MaterialPipelines {
            glass,
            color: create(false),
            depth: prepass.then(|| create(true)),
            early_color,
            prewarm_msaa,
        })
    }
}

mod feeds;
mod occlusion;
mod reflections;
mod view;
#[cfg(any(target_arch = "wasm32", target_os = "android"))]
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
        if indices != Some(draw.index_buffer) {
            indices = Some(draw.index_buffer);
            encoder.set_index_buffer(draw.index_buffer.slice(..), wgpu::IndexFormat::Uint32);
        }
        encoder.draw_indexed(draw.batch.indices.clone(), 0, draw.instances.clone());
    }
}

pub struct Renderer {
    memory: crate::profiler::MemorySampler,
    pub cpu: crate::profiler::Track,
    pub counters: crate::profiler::Counters,
    timestamps: Option<super::timestamps::Timestamps>,
    main_view: view::View,
    feeds: feeds::Feeds,
    glass: reflections::Glass,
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
    sampled_depth: bool,
    volumetrics: super::volumetrics::Volumetrics,
    samples: u32,
    post: super::camera_pass::CameraPass,
    /// Cache of compiled render pipelines keyed by (shader VFS path, back_cull, instanced, samples).
    pipeline_cache: HashMap<PipelineKey, MaterialPipelines>,
    /// Keys that failed to compile — errors are logged once and then suppressed.
    pipeline_errors: HashSet<PipelineKey>,
    /// Stored so that `get_or_build_pipeline` can construct new pipeline layouts.
    camera_bind_group_layout: wgpu::BindGroupLayout,
    sources: FrameLights,
    volume: super::volume::VolumeBuffer,
    shadows: super::shadows::ShadowMaps,
    pub debug_lights: bool,
    lighting_bind_group_layout: wgpu::BindGroupLayout,
    egui_renderer: egui_wgpu::Renderer,
    pub(super) surfaces: super::surfaces::PanelSurfaces,
    pub(super) graphics: super::graphics::Backend,
    pub text: GlyphonText,
}

impl Renderer {
    pub async fn new(ctx: WgpuContext) -> anyhow::Result<Self> {
        let camera_bgl = super::gpu::camera_layout(&ctx.device);
        let texture_bgl = super::gpu::texture_layout(&ctx.device);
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

        let volume = super::volume::VolumeBuffer::new(&ctx);
        let shadows = super::shadows::ShadowMaps::new(&ctx.device);
        let main_view = view::View::new(&view::Layouts {
            device: &ctx.device,
            camera: &camera_bgl,
            lighting: &lighting_bgl,
            volume: &volume,
            shadows: &shadows,
        });

        let scene = Scene::new();
        let aspect = ctx.config.width as f32 / ctx.config.height.max(1) as f32;
        let depth_view =
            create_depth_view(&ctx.device, ctx.config.width, ctx.config.height, 1, false);
        let egui_renderer =
            egui_wgpu::Renderer::new(&ctx.device, ctx.output_format(), None, 1, false);
        let text = GlyphonText::new();

        Ok(Renderer {
            memory: Default::default(),
            cpu: Default::default(),
            counters: Default::default(),
            timestamps: ctx.profile_on_start.then(|| Timestamps::new(&ctx.device)),
            main_view,
            feeds: Default::default(),
            glass: reflections::Glass::new(&ctx),
            mesh_upload_ms: 0.0,
            scene_gpu_samples: Vec::new(),
            aspect,
            scene,
            texture_bind_group_layout: texture_bgl,
            depth_view,
            sampled_depth: false,
            volumetrics: Default::default(),
            samples: 1,
            post: super::camera_pass::CameraPass::new(&ctx),
            pipeline_cache: HashMap::new(),
            pipeline_errors: HashSet::new(),
            camera_bind_group_layout: camera_bgl,
            volume,
            shadows,
            sources: FrameLights::default(),
            debug_lights: false,
            lighting_bind_group_layout: lighting_bgl,
            egui_renderer,
            surfaces: Default::default(),
            graphics: Default::default(),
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
        self.pipeline_for(vfs, shader_path, back_cull, false, self.samples)
    }

    fn pipeline_for(
        &mut self,
        vfs: &dyn Vfs,
        shader_path: &str,
        back_cull: bool,
        instanced: bool,
        samples: u32,
    ) -> Option<&wgpu::RenderPipeline> {
        let key = (
            shader_path.to_owned(),
            back_cull,
            instanced,
            Pass::Scene(samples),
        );
        if self.pipeline_errors.contains(&key) {
            return None;
        }
        if !self.pipeline_cache.contains_key(&key) {
            self.material_compiler(samples).compile_variants(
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
            glass_layout: self.glass.layout.clone(),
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

    /// Activate timing on demand. Turning it off releases the readback pool.
    pub fn set_profiling(&mut self, enabled: bool) {
        if enabled != self.timestamps.is_some() {
            self.timestamps = enabled.then(|| Timestamps::new(&self.ctx.device));
            self.scene_gpu_samples.clear();
        }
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
        self.cpu = crate::profiler::Track::new(self.timestamps.is_some());
        let mut draws = 0;
        let mut saved_draws = 0;
        let vp = camera_vp.unwrap_or(Mat4::IDENTITY);
        let pos = camera_pos.unwrap_or(Vec3::ZERO);
        // Keep visibility, feeds and the reprojection history unjittered.
        let render_vp = if viewport.is_none() && camera_vp.is_some() {
            self.reconstruction.jitter(vp)
        } else {
            vp
        };
        let extents = self.reconstruction.size;
        let viewport = viewport.map(|rect| {
            let scale = self.reconstruction.settings.render_scale;
            rect.map(|n| (n as f32 * scale).round() as u32)
        });
        let clip = clipped_viewport(viewport.unwrap_or([0, 0, extents[0], extents[1]]), extents);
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

        // Grain and other camera effects must stay out of temporal history.
        let post_after = self.reconstruction.metal_temporal() && viewport.is_none();
        // An opt-in camera may reuse a completed resolve only for static inputs.
        // The buffer handle also distinguishes a mesh recreated at the same ECS index.
        let cacheable = !post_after
            && camera_vp.is_some()
            && !self.debug_lights
            && clip.is_some()
            && self.post.retains_scene()
            && !self.volumetrics.enabled()
            && self.feeds.is_empty()
            && self.scene.panes.is_empty()
            && self.scene.entity_sprites.is_empty()
            && self.sources.volume.is_none()
            && self.sources.local.is_empty()
            && self.sources.baked.is_empty()
            && self.text.quads().next().is_none()
            && self.graphics.source.static_inputs()
            && self.scene.entity_meshes.values().all(|mesh| {
                !mesh.skinned() && mesh.panel_material.is_none() && mesh.feed.is_none()
            });
        let reuse = cacheable
            && self.post.snapshot.as_ref().is_some_and(|s| {
                s.vp == render_vp
                    && s.eye == pos
                    && s.rect == clip
                    && s.clear == clear_color
                    && s.params == self.post.params
                    && s.graphics.same_snapshot(&self.graphics.source)
                    && bytemuck::bytes_of(&s.lights) == bytemuck::bytes_of(&self.sources.global)
                    && s.meshes.len() == self.scene.entity_meshes.len()
                    && s.meshes.iter().all(|(id, buffer, revision, visible)| {
                        self.scene.entity_meshes.get(id).is_some_and(|m| {
                            *buffer == m.vertex_buffer
                                && *revision == m.revision
                                && *visible == m.visible_in(false)
                        })
                    })
            });

        // The queued texture already includes the camera effect and the last
        // overlay. Keep presenting it until either input changes. Collect real
        // delayed samples, but do not report a synthetic GPU world submission.
        let staged = frame.is_none() && !self.reconstruction.active();
        if reuse
            && staged
            && self.staged_color.is_some()
            && let (Some(snapshot), Some(ui)) = (&self.post.snapshot, egui_output)
            && snapshot.same_overlay(ui)
        {
            if let Some(timer) = &mut self.timestamps {
                timer.begin();
                timer.collect(&self.ctx.queue, &mut self.scene_gpu_samples);
            }
            self.timings.frame_number += 1;
            self.timings.encode_ms = 0.;
            self.timings.submit_ms = 0.;
            self.timings.present_ms = 0.;
            self.timings.lighting.upload_bytes = 0;
            self.timings.lighting.prepare_ms = 0.;
            self.timings.reflections = Default::default();
            self.timings.draw_calls = 0;
            self.timings.unbatched_draw_calls = 0;
            self.timings.gpu_frame = self.scene_gpu_samples.last().map(|s| s.0);
            self.timings.gpu_ms = self.scene_gpu_samples.last().map(|s| s.1);
            self.timings.cpu_ms = frame_start.elapsed().as_secs_f64() * 1000.;
            self.counters.uploads = 0;
            self.counters.bytes = 0;
            self.counters.batching_ms = 0.;
            self.mesh_upload_ms = 0.;
            self.cpu.mark("Reuse queued frame");
            return Ok(());
        }
        if let Some(s) = &mut self.post.snapshot {
            s.overlay = None;
        }
        self.main_view
            .camera(&self.ctx.queue, render_vp, pos, &self.post.params);
        let frustum = super::visibility::Frustum::new(vp);
        let mut graphics_uploads = super::scene::Uploads::default();
        self.graphics.sync(
            &self.ctx.device,
            &self.ctx.queue,
            [
                &self.camera_bind_group_layout,
                &self.texture_bind_group_layout,
                &self.lighting_bind_group_layout,
            ],
            self.ctx.output_format(),
            self.samples,
            &mut graphics_uploads,
        );
        self.cpu.mark("Graphics uploads");
        let feed_frusta;
        if camera_vp.is_some()
            && let Some(rect) = clip
        {
            let volume_changed = self
                .volume
                .sync(&self.ctx, vfs, self.sources.volume.as_ref());
            let n = self.sources.local.len();
            if self.volume.count == 0 {
                self.sources.local.extend_from_slice(&self.sources.baked);
            }
            let mut legacy =
                self.main_view
                    .clusters
                    .prepare(&self.sources, vp, pos, rect, self.debug_lights);
            let shadows_changed = self.shadows.prepare(
                &self.ctx.device,
                &mut self.sources.global,
                &self.sources.sun_bounds,
                &mut self.main_view.clusters.lights,
                &mut self.main_view.clusters.stats,
                self.debug_lights,
            );
            legacy.dir_lights = self.sources.global.dir_lights;
            let rebind = volume_changed || shadows_changed;
            if rebind {
                let layouts = view::Layouts {
                    device: &self.ctx.device,
                    camera: &self.camera_bind_group_layout,
                    lighting: &self.lighting_bind_group_layout,
                    volume: &self.volume,
                    shadows: &self.shadows,
                };
                self.main_view.rebind(&layouts);
                for target in &mut self.glass.targets {
                    target.view.rebind(&layouts);
                }
            }
            feed_frusta = self.prepare_feeds(&frustum, camera_pos, rebind);
            self.sources.local.truncate(n);
            self.main_view.clusters.stats.probes = self.volume.count;
            self.main_view.clusters.stats.baked = if self.volume.count > 0 {
                self.sources.baked.len() as u32
            } else {
                0
            };
            self.main_view.light(&self.ctx.queue, &legacy);
        } else {
            feed_frusta = self.prepare_feeds(&frustum, None, false);
            self.main_view.clusters.stats = Default::default();
        }
        self.cpu.mark("Lights and cameras");
        let mut reflections = self.glass.prepare(
            &self.ctx,
            &view::Layouts {
                device: &self.ctx.device,
                camera: &self.camera_bind_group_layout,
                lighting: &self.lighting_bind_group_layout,
                volume: &self.volume,
                shadows: &self.shadows,
            },
            &self.main_view,
            &mut self.scene,
            camera_pos.filter(|_| camera_vp.is_some() && clip.is_some()),
            vp,
            &frustum,
            frame_start,
        );
        self.cpu.mark("Glass selection");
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
        if let Some(t) = &self.timestamps {
            t.begin();
        }
        let mut uploads = self.scene.upload_meshes(
            &mut encoder,
            &self.ctx.device,
            &frustum,
            &feed_frusta,
            &reflections.uploads,
            self.timestamps.as_ref(),
        );
        self.mesh_upload_ms = upload.elapsed().as_secs_f64() * 1000.0;
        self.cpu.mark("Skinning and uploads");
        uploads.count += graphics_uploads.count;
        uploads.bytes += graphics_uploads.bytes;
        draws += self.graphics.encode(
            &self.ctx.device,
            &mut encoder,
            &self.main_view.camera_bind_group,
            self.timestamps.as_ref(),
        );
        self.cpu.mark("Graphics passes");
        if self.main_view.clusters.stats.shadow_faces > 0 {
            self.shadows.render(
                &self.ctx,
                &mut encoder,
                &self.scene,
                &mut self.main_view.clusters.stats,
                self.timestamps.as_ref(),
            )?;
        }

        self.cpu.mark("Shadow maps");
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

        self.cpu.mark("UI buffers");
        let post_rect = if post_after {
            let [w, h] = [self.ctx.config.width, self.ctx.config.height];
            Some([0, 0, w, h])
        } else {
            clip
        };
        self.post.prepare(
            &self.ctx,
            vfs,
            post_rect.filter(|_| camera_vp.is_some() && !self.debug_lights),
            self.reconstruction.temporal_output().filter(|_| post_after),
        );
        // Pre-warm any pipelines that are not yet compiled.  This must happen
        // outside the render pass (pipelines cannot be built mid-pass).
        // Collect (path, back_cull) pairs for every drawable that needs a pipeline.
        if camera_vp.is_some() {
            let keys: HashSet<_> = self
                .scene
                .entity_sprites
                .values()
                .map(|q| {
                    (
                        q.shader_path.as_str(),
                        false,
                        q.mode != super::instancing::Mode::Cpu,
                        self.samples,
                    )
                })
                .chain(
                    self.text
                        .quads()
                        .map(|q| (q.shader_path.as_str(), false, false, self.samples)),
                )
                .chain(self.scene.mesh_variants(self.samples))
                .collect();
            let pipeline_keys: Vec<_> = keys
                .into_iter()
                .map(|(path, cull, instanced, samples)| (path.to_owned(), cull, instanced, samples))
                .collect();
            for (path, back_cull, instanced, samples) in &pipeline_keys {
                self.pipeline_for(vfs, path, *back_cull, *instanced, *samples);
                if *samples != 1 && !feed_frusta.is_empty() {
                    self.pipeline_for(vfs, path, *back_cull, *instanced, 1);
                }
            }
        }

        // Script-spawned actors can arrive after the opening worker has
        // finished. Warm their shared geometry and shader when they load.
        // No shader VFS lookups or key scans on subsequent glass updates.
        if !self.scene.pending_reflection_meshes.is_empty() && !self.scene.panes.is_empty() {
            let started = web_time::Instant::now();
            let compiler = self.material_compiler(1);
            let mut keys = HashSet::new();
            for id in self.scene.pending_reflection_meshes.drain() {
                let Some(mesh) = self.scene.entity_meshes.get(&id) else {
                    continue;
                };
                if !mesh.reflection.reflects() {
                    continue;
                }
                mesh.prepare_lods(&self.ctx.device);
                for batch in mesh.batches.iter() {
                    keys.insert((
                        mesh.reflection_shader(),
                        batch.back_cull,
                        mesh.mode != Mode::Cpu,
                    ));
                }
            }
            for key in keys {
                compiler.compile_reflection(
                    vfs,
                    key,
                    &mut self.pipeline_cache,
                    &mut self.pipeline_errors,
                );
            }
            reflections.stats.prepare_ms += started.elapsed().as_secs_f64() * 1000.;
        }
        self.cpu.mark("Pipeline setup");
        if self.timestamps.is_some() {
            self.counters = crate::profiler::Counters {
                memory: self.memory.sample(&self.ctx.device),
                meshes: self.scene.entity_meshes.len() as u32,
                visible: self
                    .scene
                    .entity_meshes
                    .values()
                    .filter(|m| {
                        m.visible_in(false)
                            && clip.is_some()
                            && camera_vp.is_some()
                            && frustum.contains(m.world_bounds)
                    })
                    .count() as u32,
                uploads: uploads.count,
                bytes: uploads.bytes,
                skin_dispatches: uploads.dispatches,
                palette_bytes: uploads.palette_bytes,
                skinned_vertices: uploads.skinned_vertices,
                cameras: feed_frusta.len() as u32,
                pipelines: self.pipeline_cache.len() as u32,
                msaa: self.samples,
                ..Default::default()
            };
        }
        self.cpu.mark("Profiler counters");
        let content = view::Content {
            graphics: &self.graphics,
            ctx: &self.ctx,
            scene: &self.scene,
            text: &self.text,
            surfaces: &self.surfaces,
            pipelines: &self.pipeline_cache,
            blank_glass: &self.glass.blank,
            timer: self.timestamps.as_ref(),
            #[cfg(target_vendor = "uwp")]
            frame_number: self.timings.frame_number,
            #[cfg(target_vendor = "uwp")]
            failed: self.pipeline_errors.len(),
        };
        // Finish the texture views before the screen samples them. A feed
        // never binds another feed, including its own colour attachment.
        for (target, culling) in self.feeds.targets.iter_mut().zip(&feed_frusta) {
            let [w, h] = target.size;
            let (count, saved, prepare) = target.view.draw(
                &content,
                &mut encoder,
                culling,
                view::Output {
                    color: &target.color,
                    depth: &target.depth,
                    store_depth: false,
                    msaa: None,
                    clear: clear_color,
                    rect: Some([0, 0, w, h]),
                    timestamps: content
                        .timer
                        .and_then(|t| t.pass(GpuStage::Camera, &target.name, Work::default())),
                    capture: true,
                    reflection: None,
                    occlusion: None,
                },
            )?;
            draws += count;
            saved_draws += saved;
            self.mesh_upload_ms += prepare;
        }
        self.cpu.mark("Camera feeds");
        for (i, job) in reflections.jobs.iter().enumerate() {
            let started = web_time::Instant::now();
            let target = &mut self.glass.targets[job.slot];
            let [w, h] = target.size;
            let (count, saved, prepare) = target.view.draw(
                &content,
                &mut encoder,
                &job.projection.frustum,
                view::Output {
                    color: &target.colour,
                    depth: &target.depth,
                    store_depth: false,
                    msaa: None,
                    clear: wgpu::Color::TRANSPARENT,
                    rect: Some([0, 0, w, h]),
                    capture: true,
                    reflection: Some(&job.selection),
                    occlusion: None,
                    timestamps: content.timer.and_then(|t| {
                        t.pass(
                            GpuStage::Reflection,
                            &format!("Plane {} · {w}×{h}", i + 1),
                            Work::default(),
                        )
                    }),
                },
            )?;
            draws += count;
            saved_draws += saved;
            self.mesh_upload_ms += prepare;
            reflections.stats.draws += count;
            reflections.stats.encode_ms += started.elapsed().as_secs_f64() * 1000.;
        }
        self.cpu.mark("Glass passes");
        if !reuse {
            self.post.snapshot = None;
            let (count, saved, prepare) = self.main_view.draw(
                &content,
                &mut encoder,
                &frustum,
                view::Output {
                    color: if post_after {
                        &view
                    } else {
                        self.post.target(&view)
                    },
                    depth: &self.depth_view,
                    store_depth: !cfg!(any(target_os = "ios", target_os = "android"))
                        || self.sampled_depth,
                    msaa: self.post.msaa.as_ref(),
                    clear: clear_color,
                    rect: clip.filter(|_| camera_vp.is_some()),
                    timestamps: content
                        .timer
                        .and_then(|t| t.pass(GpuStage::Scene, "", Work::default())),
                    capture: false,
                    reflection: None,
                    occlusion: self.glass.tests.as_ref().and_then(occlusion::Tests::active),
                },
            )?;
            draws += count;
            saved_draws += saved;
            self.mesh_upload_ms += prepare;

            self.counters.batching_ms = prepare;
            if cacheable && self.post.active() {
                self.post.snapshot = Some(super::camera_pass::Snapshot {
                    overlay: None,
                    vp: render_vp,
                    eye: pos,
                    rect: clip,
                    clear: clear_color,
                    params: self.post.params,
                    graphics: self.graphics.source.clone(),
                    lights: self.sources.global,
                    meshes: self
                        .scene
                        .entity_meshes
                        .iter()
                        .map(|(&id, m)| {
                            (id, m.vertex_buffer.clone(), m.revision, m.visible_in(false))
                        })
                        .collect(),
                });
            }
        }
        self.cpu.mark("Main view");
        if camera_vp.is_some()
            && viewport.is_none()
            && !self.debug_lights
            && self.volumetrics.enabled()
        {
            draws += self.volumetrics.draw(
                &self.ctx.device,
                &self.ctx.queue,
                &mut encoder,
                if post_after {
                    &view
                } else {
                    self.post.target(&view)
                },
                &self.depth_view,
                self.ctx.output_format(),
                extents,
                self.samples,
                render_vp,
                pos,
                &self.sources,
                content.timer,
            );
            self.cpu.mark("Volumetric light");
        }
        let post_timing = || {
            content
                .timer
                .and_then(|t| t.pass(GpuStage::Post, "", Work::default()))
        };
        if !post_after && self.post.active() {
            self.post
                .draw(&mut encoder, &view, clear_color, post_timing());
            draws += 1;
            self.cpu.mark("Post effects");
        }
        if self.reconstruction.active() {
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
                post_after && self.post.active(),
                sample,
                Some(&self.scene),
                content.timer,
            );
        }
        self.cpu.mark("Reconstruction");
        if post_after && self.post.active() && self.reconstruction.metal_temporal() {
            self.post
                .draw(&mut encoder, &output, clear_color, post_timing());
            draws += 1;
            self.cpu.mark("Post effects");
        }
        let visibility = self
            .glass
            .tests
            .as_mut()
            .and_then(|tests| tests.resolve(&mut encoder));
        if let Some(egui) = egui_output {
            draw_overlay(
                &mut encoder,
                &self.egui_renderer,
                &output,
                egui,
                content.timer,
            );
        }
        let readback = self.timestamps.as_mut().map(|t| t.resolve(&mut encoder));
        self.cpu.mark("UI and queries");

        let main_cmd = encoder.finish();
        self.cpu.mark("Finish encoder");
        let encode_ms = encode_start.elapsed().as_secs_f64() * 1000.0;
        let submit_start = web_time::Instant::now();
        self.ctx
            .queue
            .submit(egui_staging.into_iter().chain(std::iter::once(main_cmd)));
        self.graphics.submitted();
        #[cfg(not(target_arch = "wasm32"))]
        self.graphics.exports(
            &self.ctx.device,
            &self.ctx.queue,
            if viewport.is_some() {
                None
            } else if let Some(frame) = &frame {
                Some(&frame.output.texture)
            } else {
                self.staged_color.as_ref()
            },
        );
        self.cpu.mark("Submit");
        if let (Some(tests), Some(buffer)) = (self.glass.tests.as_mut(), visibility) {
            tests.submit(buffer, frame_start);
        }

        if let (Some(timer), Some(pending)) = (self.timestamps.as_mut(), readback) {
            timer.submit(pending, self.timings.frame_number + 1, Submission::World);
            timer.collect(&self.ctx.queue, &mut self.scene_gpu_samples);
            self.graphics.timings(&timer.completed);
            if let Some(sample) = timer
                .completed
                .iter()
                .rev()
                .find(|s| s.reflection_ms.is_some())
            {
                reflections.stats.gpu_frame = Some(sample.frame);
                reflections.stats.gpu_ms = sample.reflection_ms;
            }
        }
        self.cpu.mark("Readback callbacks");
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
            upscaler: self.reconstruction.provider().into(),
            frame_generator: self.reconstruction.generator().into(),
            requested_upscaler: self.reconstruction.settings.upscaler,
            render_height: extents[1],
            gpu_frame: self.scene_gpu_samples.last().map(|s| s.0),
            gpu_ms: self.scene_gpu_samples.last().map(|s| s.1),

            encode_ms,
            submit_ms,
            cpu_ms: frame_start.elapsed().as_secs_f64() * 1000.0,
            draw_calls: draws,
            unbatched_draw_calls: draws + saved_draws,
            lighting: self.main_view.clusters.stats,
            reflections: reflections.stats,
            width: self.ctx.config.width,
            height: self.ctx.config.height,
            adapter: self.ctx.adapter_name.clone(),
            ..Default::default()
        };
        if staged
            && let (Some(snapshot), Some(ui)) = (&mut self.post.snapshot, egui_output)
            && ui.textures_delta.free.is_empty()
        {
            snapshot.overlay = Some((ui.screen_descriptor.pixels_per_point, ui.paint_jobs.clone()));
        }
        self.cpu.mark("Frame cleanup");
        if let Some(frame) = frame {
            self.present(frame, web_time::Instant::now());
            self.cpu.mark("Present");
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
        let end = self
            .timestamps
            .as_ref()
            .and_then(|t| t.command(&mut copy, GpuStage::Transfer, ""));
        copy.copy_texture_to_texture(src.as_image_copy(), dst.as_image_copy(), src.size());
        let timing = self.timestamps.as_mut().filter(|_| end.is_some()).map(|t| {
            t.end_command(&mut copy, end);
            t.resolve(&mut copy)
        });
        self.ctx.queue.submit([copy.finish()]);
        if let (Some(t), Some(p)) = (&self.timestamps, timing) {
            t.submit(p, self.timings.frame_number, Submission::Copy);
        }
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
        self.reconstruction.spatial(
            &self.ctx.device,
            &self.ctx.queue,
            &mut encoder,
            &output,
            self.timestamps.as_ref(),
            false,
        );
        if let Some(ui) = &self.pending_ui {
            draw_overlay(
                &mut encoder,
                &self.egui_renderer,
                &output,
                ui,
                self.timestamps.as_ref(),
            );
        }
        let timing = self.timestamps.as_mut().map(|t| t.resolve(&mut encoder));
        self.ctx.queue.submit([encoder.finish()]);
        if let (Some(t), Some(p)) = (&self.timestamps, timing) {
            t.submit(p, self.timings.frame_number, Submission::Endpoint);
        }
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
        if self.reconstruction.settings.upscaler != settings.upscaler {
            self.reset_presentation();
        }
        let previous_size = self.reconstruction.size;
        self.reconstruction.configure(
            &self.ctx.device,
            &self.ctx.queue,
            self.ctx.output_format(),
            size,
            samples,
            settings,
        );
        let needs_depth = settings.frame_generation
            || self.reconstruction.metal_temporal()
            || settings.upscaler == super::Upscaler::Fsr3
            || self.volumetrics.enabled();
        if self.samples != samples
            || previous_size != dimensions
            || self.sampled_depth != needs_depth
        {
            self.reset_presentation();
            self.samples = samples;
            self.sampled_depth = needs_depth;
            self.depth_view = create_depth_view(
                &self.ctx.device,
                dimensions[0],
                dimensions[1],
                samples,
                needs_depth,
            );
            self.post.resize(&self.ctx, samples, dimensions);
        }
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
        self.scene
            .pending_reflection_meshes
            .extend(self.scene.entity_meshes.keys());
        self.glass.targets.clear();
        self.post.invalidate();
    }

    pub fn update_lighting(&mut self, data: FrameLights) {
        self.sources = data;
    }

    pub fn configure_camera(&mut self, camera: Option<&crate::ecs::CameraComponent>) {
        self.reconstruction.set_camera(camera);
        let previous = self.volumetrics.enabled();
        self.volumetrics.configure(camera);
        self.glass
            .configure(camera.and_then(|cam| cam.reflections).unwrap_or_default());
        let samples = if camera.is_some_and(|cam| cam.msaa == 4) {
            4
        } else {
            1
        };
        if samples != self.samples || previous != self.volumetrics.enabled() {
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
    fn planar_shader_abi_supports_textured_and_instanced_materials() {
        use wgpu::naga::{
            front::wgsl,
            valid::{Capabilities, ValidationFlags, Validator},
        };
        for instanced in [false, true] {
            for kind in [
                "",
                "// whatever:planar-reflection",
                "// whatever:reflection-fragment",
            ] {
                let mut src = format!("{kind}\n{}", super::BASIC_REFLECTION);
                if kind.ends_with("planar-reflection") {
                    src=src.replace("return vec4f(surface.rgb,1.);",
                        "return wePlanarGlass(surface, vec3f(1.), vec3f(0.,0.,1.), vec3f(2.), .3, 1.);");
                } else if kind.ends_with("reflection-fragment") {
                    src.push_str("\n@fragment fn fs_reflection(v:VertexOutput) -> @location(0) vec4f { return v.tint; }");
                }
                let material = super::MaterialSource::new(&src, instanced);
                let module = wgsl::parse_str(&material.code).expect("planar WGSL");
                Validator::new(ValidationFlags::all(), Capabilities::empty())
                    .validate(&module)
                    .expect("valid shared ABI");
                assert_eq!(
                    module
                        .global_variables
                        .iter()
                        .any(|(_, g)| g.binding.as_ref().is_some_and(|b| b.group == 3)),
                    kind.ends_with("planar-reflection")
                );
                assert_eq!(
                    module.entry_points.iter().any(|e| e.name == "vs_instanced"),
                    instanced
                );
            }
        }
    }

    #[test]
    fn instanced_sprite_uv_and_layered_mesh_variants_validate() {
        use wgpu::naga::{
            front::wgsl,
            valid::{Capabilities, ValidationFlags, Validator},
        };
        let sprite = format!(
            "// whatever:instanced\n// whatever:sprite-atlas\n{}",
            super::BASIC_REFLECTION
        );
        let mesh=format!("// whatever:instanced\n// whatever:materials\n{}",super::BASIC_REFLECTION
            .lines().filter(|line|!line.starts_with("@group(1)")).collect::<Vec<_>>().join("\n")
            .replace("textureSample(paint,paint_sampler,v.uv)", "textureSample(weSurfaces,weSurfaceSampler,v.uv,weLayer(v.tint.r))*weMaterials[0]"));
        for (src, rect) in [(&sprite, true), (&mesh, false)] {
            let material = super::MaterialSource::new(src, true);
            assert_eq!(material.code.contains("@location(7) weRect"), rect);
            let module = wgsl::parse_str(&material.code).expect("cooked WGSL");
            Validator::new(ValidationFlags::all(), Capabilities::empty())
                .validate(&module)
                .expect("valid cooked ABI");
        }
    }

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
