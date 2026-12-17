//! State that changes per view. A single submission can draw several cameras,
//! so neither uniforms nor dynamic instance ranges can alias another view.
use super::{MaterialPipelines, Pass, PipelineKey, mesh_group};
use crate::renderer::planar::Selection;
use crate::renderer::timestamps::{GpuStage, Timestamps, Work};
use crate::renderer::{
    GlyphonText, GpuLightingData, Scene, WgpuContext,
    clusters::{Clusters, LIGHT_BYTES, MASK_BYTES},
    instancing::InstanceStream,
    scene,
    shadows::ShadowMaps,
    surfaces::PanelSurfaces,
    visibility::Frustum,
    volume,
};
use bytemuck::cast_slice;
use glam::{Mat4, Vec3};
use std::collections::HashMap;

pub(super) struct Layouts<'a> {
    pub device: &'a wgpu::Device,
    pub camera: &'a wgpu::BindGroupLayout,
    pub lighting: &'a wgpu::BindGroupLayout,
    pub volume: &'a volume::VolumeBuffer,
    pub shadows: &'a ShadowMaps,
}

pub(super) struct View {
    camera_buffer: wgpu::Buffer,
    camera_bind_group: wgpu::BindGroup,
    lighting_buffer: wgpu::Buffer,
    light_masks: wgpu::Buffer,
    local_lights: wgpu::Buffer,
    lighting_bind_group: wgpu::BindGroup,
    pub clusters: Clusters,
    instances: InstanceStream,
    sprites: crate::renderer::sprites::Stream,
    #[cfg(any(target_arch = "wasm32", target_os = "android"))]
    bundles: super::web::Bundles,
}

pub(super) struct Content<'a> {
    pub ctx: &'a WgpuContext,
    pub scene: &'a Scene,
    pub text: &'a GlyphonText,
    pub surfaces: &'a PanelSurfaces,
    pub pipelines: &'a HashMap<PipelineKey, MaterialPipelines>,
    pub blank_glass: &'a wgpu::BindGroup,
    pub timer: Option<&'a Timestamps>,
    #[cfg(target_vendor = "uwp")]
    pub frame_number: u64,
    #[cfg(target_vendor = "uwp")]
    pub failed: usize,
}

pub(super) struct Output<'a> {
    pub color: &'a wgpu::TextureView,
    pub depth: &'a wgpu::TextureView,
    pub store_depth: bool,
    pub msaa: Option<&'a wgpu::TextureView>,
    pub clear: wgpu::Color,
    pub rect: Option<[u32; 4]>,
    pub timestamps: Option<wgpu::RenderPassTimestampWrites<'a>>,
    pub capture: bool,
    pub reflection: Option<&'a Selection>,
    pub occlusion: Option<&'a wgpu::QuerySet>,
}

impl View {
    pub fn new(layouts: &Layouts<'_>) -> Self {
        Self::create(layouts, None)
    }

    /// Simple reflection materials need no separate light lists, shadow
    /// allocation or cluster upload. The camera and instances remain private.
    pub fn reflection(layouts: &Layouts<'_>, main: &Self) -> Self {
        Self::create(layouts, Some(main))
    }

    fn create(layouts: &Layouts<'_>, shared: Option<&Self>) -> Self {
        let device = layouts.device;
        let buffer = |label, size, usage| {
            device.create_buffer(&wgpu::BufferDescriptor {
                label: Some(label),
                size,
                usage: usage | wgpu::BufferUsages::COPY_DST,
                mapped_at_creation: false,
            })
        };
        let camera_buffer = buffer("camera_buffer", 112, wgpu::BufferUsages::UNIFORM);
        let camera_bind_group = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("camera_bg"),
            layout: layouts.camera,
            entries: &[wgpu::BindGroupEntry {
                binding: 0,
                resource: camera_buffer.as_entire_binding(),
            }],
        });
        let (lighting_buffer, light_masks, local_lights, lighting_bind_group) = if let Some(main) =
            shared
        {
            (
                main.lighting_buffer.clone(),
                main.light_masks.clone(),
                main.local_lights.clone(),
                main.lighting_bind_group.clone(),
            )
        } else {
            let lighting_buffer = buffer(
                "lighting_buffer",
                size_of::<GpuLightingData>() as u64,
                wgpu::BufferUsages::UNIFORM,
            );
            let light_masks = buffer("cluster_masks", MASK_BYTES, wgpu::BufferUsages::STORAGE);
            let local_lights = buffer("cluster_lights", LIGHT_BYTES, wgpu::BufferUsages::STORAGE);
            let lighting_bind_group = volume::group(
                device,
                layouts.lighting,
                &lighting_buffer,
                &light_masks,
                &local_lights,
                layouts.volume,
                layouts.shadows,
            );
            (
                lighting_buffer,
                light_masks,
                local_lights,
                lighting_bind_group,
            )
        };
        Self {
            camera_buffer,
            camera_bind_group,
            lighting_buffer,
            light_masks,
            local_lights,
            lighting_bind_group,
            clusters: Default::default(),
            instances: Default::default(),
            sprites: Default::default(),
            #[cfg(any(target_arch = "wasm32", target_os = "android"))]
            bundles: Default::default(),
        }
    }

    pub fn rebind(&mut self, layouts: &Layouts<'_>) {
        self.lighting_bind_group = volume::group(
            layouts.device,
            layouts.lighting,
            &self.lighting_buffer,
            &self.light_masks,
            &self.local_lights,
            layouts.volume,
            layouts.shadows,
        );
    }

    pub fn camera(&self, queue: &wgpu::Queue, vp: Mat4, pos: Vec3, params: &[f32; 8]) {
        // Keep the 80-byte prefix stable for older material layouts.
        let mut data = [0u8; 112];
        data[..64].copy_from_slice(cast_slice(&vp.to_cols_array()));
        data[64..76].copy_from_slice(cast_slice(&pos.to_array()));
        data[80..].copy_from_slice(cast_slice(params));
        queue.write_buffer(&self.camera_buffer, 0, &data);
    }

    pub fn light(&self, queue: &wgpu::Queue, global: &GpuLightingData) {
        queue.write_buffer(&self.lighting_buffer, 0, bytemuck::bytes_of(global));
        queue.write_buffer(&self.light_masks, 0, cast_slice(&self.clusters.mask));
        if !self.clusters.lights.is_empty() {
            queue.write_buffer(&self.local_lights, 0, cast_slice(&self.clusters.lights));
        }
    }

    pub fn draw(
        &mut self,
        content: &Content<'_>,
        encoder: &mut wgpu::CommandEncoder,
        frustum: &Frustum,
        output: Output<'_>,
    ) -> anyhow::Result<(u32, u32, f64)> {
        let mut draws = 0;
        let mut saved_draws = 0;
        let mut prepare_ms = 0.;
        let msaa = output.msaa;
        let samples = if msaa.is_some() { 4 } else { 1 };
        let planar = output.reflection.is_some();
        let secondary = output.capture || planar;
        let pass = if planar {
            Pass::Reflection
        } else {
            Pass::Scene(samples)
        };
        let mut sprite_draws = Vec::new();
        let meshes = if output.rect.is_some() {
            let prepare = web_time::Instant::now();
            let meshes = if let Some(selection) = output.reflection {
                self.instances.prepare_draws(
                    selection.draws(content.scene),
                    &content.ctx.device,
                    &content.ctx.queue,
                )?
            } else {
                self.instances.prepare(
                    content.scene.entity_meshes.values().filter(|mesh| {
                        mesh.visible_in(secondary) && frustum.contains(mesh.world_bounds)
                    }),
                    &content.ctx.device,
                    &content.ctx.queue,
                )?
            };
            if !planar {
                sprite_draws = self.sprites.prepare(
                    content.scene,
                    content.surfaces,
                    secondary,
                    frustum,
                    content.ctx,
                )?;
            }
            prepare_ms = prepare.elapsed().as_secs_f64() * 1000.0;
            meshes
        } else {
            Vec::new()
        };

        #[cfg(target_vendor = "uwp")]
        if !secondary && matches!(content.frame_number, 0 | 60) {
            let mut buckets = std::collections::BTreeMap::new();
            for mesh in content.scene.entity_meshes.values() {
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
                adapter = %content.ctx.adapter_name, samples = samples,
                pipelines = content.pipelines.len(), failed = content.failed,
                "Scene meshes (loaded, visible, draws): {buckets:?}"
            );
        }

        // Scene pass — sprites, meshes, and text share the same pass.
        {
            let output_view = output.color;
            let mut rpass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some(if planar {
                    "planar_reflection"
                } else if secondary {
                    "camera_feed"
                } else {
                    "main_pass"
                }),
                color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                    view: msaa.unwrap_or(output_view),
                    resolve_target: msaa.map(|_| output_view),
                    ops: wgpu::Operations {
                        load: wgpu::LoadOp::Clear(output.clear),
                        store: if msaa.is_some() {
                            wgpu::StoreOp::Discard
                        } else {
                            wgpu::StoreOp::Store
                        },
                    },
                })],
                depth_stencil_attachment: Some(wgpu::RenderPassDepthStencilAttachment {
                    view: output.depth,
                    depth_ops: Some(wgpu::Operations {
                        load: wgpu::LoadOp::Clear(1.0),
                        store: if output.store_depth {
                            wgpu::StoreOp::Store
                        } else {
                            wgpu::StoreOp::Discard
                        },
                    }),
                    stencil_ops: None,
                }),
                timestamp_writes: output.timestamps,
                occlusion_query_set: output.occlusion,
            });

            if let Some([x, y, width, height]) = output.rect {
                rpass.set_bind_group(0, &self.camera_bind_group, &[]);
                rpass.set_viewport(x as f32, y as f32, width as f32, height as f32, 0.0, 1.0);
                rpass.set_scissor_rect(x, y, width, height);
                rpass.set_bind_group(2, &self.lighting_bind_group, &[]);

                if !sprite_draws.is_empty()
                    && let (Some(vertices), Some(indices)) =
                        (&self.sprites.vertices, &self.sprites.indices)
                {
                    let end = content.timer.and_then(|t| {
                        let count = sprite_draws.iter().map(|d| d.range.len() as u32).sum();
                        t.group(
                            &mut rpass,
                            GpuStage::Sprites,
                            "",
                            Work {
                                draws: sprite_draws.len() as u32,
                                ..Work::quads(count)
                            },
                        )
                    });
                    rpass.set_index_buffer(indices.slice(..), wgpu::IndexFormat::Uint16);
                    if let Some(buffer) = &self.sprites.instances {
                        rpass.set_vertex_buffer(1, buffer.slice(..));
                    }
                    let mut offset = None;
                    for group in sprite_draws.chunk_by(|a, b| a.shader == b.shader) {
                        let Some(pipeline) = content.pipelines.get(&(
                            group[0].shader.to_owned(),
                            false,
                            group[0].instanced(),
                            pass,
                        )) else {
                            continue;
                        };
                        rpass.set_pipeline(&pipeline.color);
                        if pipeline.glass {
                            rpass.set_bind_group(3, content.blank_glass, &[]);
                        }
                        for draw in group {
                            if offset != Some(draw.offset) {
                                rpass.set_vertex_buffer(0, vertices.slice(draw.offset..));
                                offset = Some(draw.offset);
                            }
                            rpass.set_bind_group(1, draw.material, &[]);
                            draws += 1;
                            saved_draws += draw.range.len() as u32 - 1;
                            rpass.draw_indexed(0..6, 0, draw.range.clone());
                        }
                    }
                    if let Some(t) = content.timer {
                        t.end_group(&mut rpass, end);
                    }
                }

                // Meshes grouped by shader. WebGPU resets the pass's bindings
                // after a render bundle, including the camera and lights.
                let mut rebind = false;
                if let Some(buffer) = &self.instances.buffer {
                    rpass.set_vertex_buffer(1, buffer.slice(..));
                }
                #[cfg(any(target_arch = "wasm32", target_os = "android"))]
                self.bundles.begin();
                for early in [true, false] {
                    if early && planar {
                        continue;
                    }
                    for group in meshes.chunk_by(|a, b| a.pipeline() == b.pipeline()) {
                        let key = group[0].pipeline();
                        let Some(pipelines) =
                            content
                                .pipelines
                                .get(&(key.0.to_owned(), key.1, key.2, pass))
                        else {
                            continue;
                        };
                        if !early && pipelines.early_color {
                            continue;
                        }
                        let depth = early && !pipelines.early_color;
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
                        let end = content.timer.and_then(|t| {
                            t.group(
                                &mut rpass,
                                if depth {
                                    GpuStage::Depth
                                } else {
                                    GpuStage::Material
                                },
                                key.0,
                                Work::group(group),
                            )
                        });
                        #[cfg(any(target_arch = "wasm32", target_os = "android"))]
                        if !pipelines.glass
                            && let Some(bundle) = self.bundles.prepare(
                                content.ctx,
                                samples,
                                pipeline,
                                group,
                                &self.camera_bind_group,
                                &self.lighting_bind_group,
                                self.instances.buffer.as_ref().filter(|_| key.2),
                            )
                        {
                            rpass.execute_bundles(std::iter::once(bundle));
                            if let Some(t) = content.timer {
                                t.end_group(&mut rpass, end);
                            }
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
                        if pipelines.glass {
                            // Never bind a camera texture in another camera,
                            // even when a named mirror can see the pane.
                            for draw in group {
                                let receiver = draw.mesh.receiver.as_deref().filter(|_| !secondary);
                                let glass = receiver
                                    .and_then(|r| r.binding.as_ref())
                                    .unwrap_or(content.blank_glass);
                                rpass.set_bind_group(3, glass, &[]);
                                let query = receiver.and_then(|r| r.query).and_then(|base| {
                                    draw.mesh
                                        .batches
                                        .iter()
                                        .position(|b| std::ptr::eq(b, draw.batch))
                                        .map(|i| base + i as u32)
                                });
                                if let Some(id) = query {
                                    rpass.begin_occlusion_query(id);
                                }
                                mesh_group(&mut rpass, pipeline, std::slice::from_ref(draw));
                                if query.is_some() {
                                    rpass.end_occlusion_query();
                                }
                            }
                        } else {
                            mesh_group(&mut rpass, pipeline, group);
                        }
                        if let Some(t) = content.timer {
                            t.end_group(&mut rpass, end);
                        }
                    }
                }
                #[cfg(any(target_arch = "wasm32", target_os = "android"))]
                self.bundles.end();
                if rebind {
                    rpass.set_bind_group(0, &self.camera_bind_group, &[]);
                    rpass.set_bind_group(2, &self.lighting_bind_group, &[]);
                }

                // --- Text quads grouped by shader (no back-cull) ------------------
                let mut text_by_shader: Vec<(&str, &scene::TexturedQuad)> = content
                    .text
                    .quads()
                    .take(if planar { 0 } else { usize::MAX })
                    .map(|q| (q.shader_path.as_str(), q))
                    .collect();
                text_by_shader.sort_unstable_by_key(|(s, _)| *s);

                let mut current_text_shader: Option<&str> = None;
                let text = content.timer.filter(|_| !text_by_shader.is_empty());
                let end = text.and_then(|t| {
                    t.group(
                        &mut rpass,
                        GpuStage::Text,
                        "",
                        Work::quads(text_by_shader.len() as u32),
                    )
                });
                for (shader, quad) in &text_by_shader {
                    if current_text_shader != Some(shader) {
                        match content
                            .pipelines
                            .get(&(shader.to_string(), false, false, pass))
                        {
                            Some(pipeline) => {
                                rpass.set_pipeline(&pipeline.color);
                                if pipeline.glass {
                                    rpass.set_bind_group(3, content.blank_glass, &[]);
                                }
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
                if let Some(t) = text {
                    t.end_group(&mut rpass, end);
                }
            }
        }

        Ok((draws, saved_draws, prepare_ms))
    }
}
