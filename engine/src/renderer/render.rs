use super::clusters::{Clusters, FrameLights, LIGHT_BYTES, MASK_BYTES};
use super::instancing::{Instance, InstanceStream, Mode};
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
            usage: wgpu::TextureUsages::RENDER_ATTACHMENT,
            view_formats: &[],
        })
        .create_view(&Default::default())
}

pub struct EguiOutput {
    pub paint_jobs: Vec<egui::ClippedPrimitive>,
    pub textures_delta: egui::TexturesDelta,
    pub screen_descriptor: egui_wgpu::ScreenDescriptor,
}

pub struct Renderer {
    timestamps: Option<super::timestamps::Timestamps>,
    instances: InstanceStream,
    pub mesh_upload_ms: f64,
    pub scene_gpu_samples: Vec<(u64, f64)>,
    pub ctx: WgpuContext,
    pub timings: crate::runtime::FrameTimings,
    last_present: std::time::Instant,
    /// Current surface aspect ratio (width / height).  Updated on resize.
    pub aspect: f32,
    pub scene: Scene,
    pub texture_bind_group_layout: wgpu::BindGroupLayout,
    /// Depth texture view — recreated on resize.
    depth_view: wgpu::TextureView,
    samples: u32,
    post: super::camera_pass::CameraPass,
    /// Cache of compiled render pipelines keyed by (shader VFS path, back_cull, instanced, samples).
    pipeline_cache: HashMap<(String, bool, bool, u32), wgpu::RenderPipeline>,
    /// Keys that failed to compile — errors are logged once and then suppressed.
    pipeline_errors: HashSet<(String, bool, bool, u32)>,
    /// Camera uniform buffer — 80 bytes: 64 bytes view_proj + 16 bytes position+pad.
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
    pub text: GlyphonText,
}

impl Renderer {
    pub async fn new(ctx: WgpuContext) -> anyhow::Result<Self> {
        // 80 bytes: mat4x4 (64) + vec3 position (12) + f32 pad (4).
        let camera_buffer = ctx.device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("camera_buffer"),
            size: 80,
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
        let depth_view = create_depth_view(&ctx.device, ctx.config.width, ctx.config.height, 1);
        let egui_renderer =
            egui_wgpu::Renderer::new(&ctx.device, ctx.config.format, None, 1, false);
        let text = GlyphonText::new();

        Ok(Renderer {
            timestamps: super::timestamps::Timestamps::new(&ctx.device),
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
            text,
            timings: Default::default(),
            last_present: std::time::Instant::now(),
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
            match self.compile_pipeline(vfs, shader_path, back_cull, instanced) {
                Ok(pipeline) => {
                    self.pipeline_cache.insert(key.clone(), pipeline);
                }
                Err(e) => {
                    tracing::error!(shader = shader_path, "shader compile error: {e}");
                    self.pipeline_errors.insert(key);
                    return None;
                }
            }
        }
        self.pipeline_cache.get(&key)
    }

    fn compile_pipeline(
        &self,
        vfs: &dyn Vfs,
        shader_path: &str,
        back_cull: bool,
        instanced: bool,
    ) -> anyhow::Result<wgpu::RenderPipeline> {
        let vfs_path = VfsPath::parse(shader_path)
            .ok_or_else(|| anyhow!("invalid VFS path for shader '{shader_path}'"))?;
        let src = vfs.read(&vfs_path).context("read shader source")?;
        let original = String::from_utf8(src).context("shader source is not valid UTF-8")?;
        let mut src = super::expand_shader(&original).into_owned();
        let mut layouts = vec![Vertex::desc()];
        if instanced {
            src.push('\n');
            src.push_str(include_str!("instance.wgsl"));
            layouts.push(Instance::desc());
        }

        let shader = self
            .ctx
            .device
            .create_shader_module(wgpu::ShaderModuleDescriptor {
                label: Some(shader_path),
                source: wgpu::ShaderSource::Wgsl(src.into()),
            });

        let pipeline_layout =
            self.ctx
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

        let pipeline = self
            .ctx
            .device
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
                    entry_point: Some("fs_main"),
                    targets: &[Some(wgpu::ColorTargetState {
                        format: self.ctx.config.format,
                        blend: Some(wgpu::BlendState::ALPHA_BLENDING),
                        write_mask: wgpu::ColorWrites::ALL,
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
                    depth_write_enabled: true,
                    depth_compare: wgpu::CompareFunction::Less,
                    stencil: wgpu::StencilState::default(),
                    bias: wgpu::DepthBiasState::default(),
                }),
                multisample: wgpu::MultisampleState {
                    count: self.samples,
                    ..Default::default()
                },
                multiview: None,
                cache: None,
            });

        Ok(pipeline)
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
        let frame_start = std::time::Instant::now();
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
        let frame_start = std::time::Instant::now();
        let mut draws = 0;
        let mut saved_draws = 0;
        let vp = camera_vp.unwrap_or(Mat4::IDENTITY);
        let pos = camera_pos.unwrap_or(Vec3::ZERO);
        // 80-byte camera uniform: [view_proj (64 bytes)] + [position (12 bytes)] + [pad (4 bytes)]
        let mut cam_data = [0u8; 80];
        cam_data[..64].copy_from_slice(cast_slice(&vp.to_cols_array()));
        cam_data[64..76].copy_from_slice(cast_slice(&pos.to_array()));
        self.ctx
            .queue
            .write_buffer(&self.camera_buffer, 0, &cam_data);

        let extents = [self.ctx.config.width, self.ctx.config.height];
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
        let AcquiredFrame { output, acquire_ms } = frame;
        let encode_start = std::time::Instant::now();
        let view = output.texture.create_view(&Default::default());
        let mut encoder = self
            .ctx
            .device
            .create_command_encoder(&wgpu::CommandEncoderDescriptor {
                label: Some("render_encoder"),
            });
        let upload = std::time::Instant::now();
        self.scene.upload_meshes(&mut encoder, &self.ctx.device);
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
            let prepare = std::time::Instant::now();
            let frustum = super::visibility::Frustum::new(vp);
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
                timestamp_writes: self
                    .timestamps
                    .as_ref()
                    .and_then(|timer| timer.writes())
                    .map(|mut writes| {
                        if self.post.active() {
                            writes.end_of_pass_write_index = None;
                        }
                        writes
                    }),
                occlusion_query_set: None,
            });

            if camera_vp.is_some()
                && let Some([x, y, width, height]) = clipped_viewport(
                    viewport.unwrap_or([0, 0, self.ctx.config.width, self.ctx.config.height]),
                    [self.ctx.config.width, self.ctx.config.height],
                )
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
                                rpass.set_pipeline(pipeline);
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
                        rpass.set_bind_group(1, &quad.bind_group, &[]);
                        rpass.set_vertex_buffer(0, quad.vertex_buffer.slice(..));
                        rpass.set_index_buffer(
                            quad.index_buffer.slice(..),
                            wgpu::IndexFormat::Uint16,
                        );
                        draws += 1;
                        rpass.draw_indexed(0..6, 0, 0..1);
                    }
                }

                // --- Meshes grouped by shader -------------------------------------
                if let Some(buffer) = &self.instances.buffer {
                    rpass.set_vertex_buffer(1, buffer.slice(..));
                }
                let mut active_pipeline = None;
                let mut active_material = None;
                let mut active_indices = None;
                for draw in &meshes {
                    let drawable = draw.mesh;
                    let batch = draw.batch;
                    let key = (
                        drawable.shader_path.as_str(),
                        batch.back_cull,
                        drawable.mode != Mode::Cpu,
                    );
                    if active_pipeline != Some(key) {
                        let Some(pipeline) = self.pipeline_cache.get(&(
                            key.0.to_owned(),
                            key.1,
                            key.2,
                            self.samples,
                        )) else {
                            continue;
                        };
                        rpass.set_pipeline(pipeline);
                        active_pipeline = Some(key);
                    }
                    let material = draw.material();
                    if active_material != Some(material) {
                        rpass.set_bind_group(1, material, &[]);
                        active_material = Some(material);
                    }
                    rpass.set_vertex_buffer(0, drawable.vertex_buffer.slice(..));
                    if active_indices != Some(&drawable.index_buffer) {
                        rpass.set_index_buffer(
                            drawable.index_buffer.slice(..),
                            wgpu::IndexFormat::Uint32,
                        );
                        active_indices = Some(&drawable.index_buffer);
                    }
                    rpass.draw_indexed(batch.indices.clone(), 0, draw.instances.clone());
                    saved_draws += draw.instances.len() as u32 - 1;
                    draws += 1;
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
                                rpass.set_pipeline(pipeline);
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

        if self.post.active() {
            let writes = self
                .timestamps
                .as_ref()
                .and_then(|timer| timer.writes())
                .map(|mut item| {
                    item.beginning_of_pass_write_index = None;
                    item
                });
            self.post.draw(&mut encoder, &view, clear_color, writes);
            draws += 1;
        }
        let readback = self
            .timestamps
            .as_mut()
            .and_then(|timer| timer.resolve(&mut encoder));
        // egui overlay pass.
        if let Some(egui) = egui_output {
            let mut rpass = encoder
                .begin_render_pass(&wgpu::RenderPassDescriptor {
                    label: Some("egui_pass"),
                    color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                        view: &view,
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
            self.egui_renderer
                .render(&mut rpass, &egui.paint_jobs, &egui.screen_descriptor);
        }

        let main_cmd = encoder.finish();
        let encode_ms = encode_start.elapsed().as_secs_f64() * 1000.0;
        let submit_start = std::time::Instant::now();
        self.ctx
            .queue
            .submit(egui_staging.into_iter().chain(std::iter::once(main_cmd)));

        if let Some(timer) = self.timestamps.as_mut() {
            timer.collect(
                readback,
                self.timings.frame_number + 1,
                &self.ctx.queue,
                &mut self.scene_gpu_samples,
            );
        }
        let submit_ms = submit_start.elapsed().as_secs_f64() * 1000.0;
        if let Some(egui) = egui_output {
            for id in &egui.textures_delta.free {
                self.egui_renderer.free_texture(id);
            }
        }

        let present_start = std::time::Instant::now();
        self.ctx.pre_present_notify();
        output.present();
        let presented = std::time::Instant::now();
        let frame_ms = presented.duration_since(self.last_present).as_secs_f64() * 1000.0;
        self.last_present = presented;
        self.timings = crate::runtime::FrameTimings {
            frame_number: self.timings.frame_number + 1,
            frame_ms,
            acquire_ms,
            encode_ms,
            submit_ms,
            present_ms: present_start.elapsed().as_secs_f64() * 1000.0,
            cpu_ms: frame_start.elapsed().as_secs_f64() * 1000.0,
            draw_calls: draws,
            unbatched_draw_calls: draws + saved_draws,
            lighting: self.clusters.stats,
            width: self.ctx.config.width,
            height: self.ctx.config.height,
            adapter: self.ctx.adapter_name.clone(),
            ..Default::default()
        };
        Ok(())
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
            self.samples = samples;
            self.depth_view = create_depth_view(
                &self.ctx.device,
                self.ctx.config.width,
                self.ctx.config.height,
                samples,
            );
            self.post.resize(&self.ctx, samples);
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
        self.depth_view = create_depth_view(&self.ctx.device, width, height, self.samples);
        self.post.resize(&self.ctx, self.samples);
    }
}

#[cfg(test)]
mod tests {
    use super::clipped_viewport;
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
