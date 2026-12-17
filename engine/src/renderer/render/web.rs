//! Reuse validated draw commands on Android and avoid per-draw Wasm/JS calls on web.
//! Cache only consecutive, identical command streams, one per visible
//! pipeline. Camera, light and instance *data* can still change every frame.
use super::{DEPTH_FORMAT, WgpuContext, mesh_group};
use crate::renderer::instancing::Draw;
use std::ops::Range;

struct Command {
    vertices: wgpu::Buffer,
    indices: wgpu::Buffer,
    material: wgpu::BindGroup,
    range: Range<u32>,
    instances: Range<u32>,
}
impl Command {
    fn matches(&self, draw: &Draw<'_>) -> bool {
        self.vertices == draw.mesh.vertex_buffer
            && &self.indices == draw.index_buffer
            && &self.material == draw.material()
            && self.range == draw.batch.indices
            && self.instances == draw.instances
    }
}
struct Entry {
    pipeline: wgpu::RenderPipeline,
    camera: wgpu::BindGroup,
    lighting: wgpu::BindGroup,
    instances: Option<wgpu::Buffer>,
    draws: Vec<Command>,
    bundle: Option<wgpu::RenderBundle>,
}

#[derive(Default)]
pub(super) struct Bundles {
    entries: Vec<Entry>,
    cursor: usize,
}

impl Bundles {
    pub fn begin(&mut self) {
        self.cursor = 0;
    }
    pub fn end(&mut self) {
        self.entries.truncate(self.cursor);
    }

    // A changed group draws directly. Record on the first repeated frame so
    // moving views don't continually allocate and discard GPU render bundles.
    #[allow(clippy::too_many_arguments)]
    pub fn prepare(
        &mut self,
        ctx: &WgpuContext,
        samples: u32,
        pipeline: &wgpu::RenderPipeline,
        group: &[Draw<'_>],
        camera: &wgpu::BindGroup,
        lighting: &wgpu::BindGroup,
        instances: Option<&wgpu::Buffer>,
    ) -> Option<&wgpu::RenderBundle> {
        #[cfg(target_os = "android")]
        {
            static ENABLED: std::sync::LazyLock<bool> = std::sync::LazyLock::new(|| {
                whatever_platform::mobile::debug_value(c"debug.whatever.bundles") != Some(0)
            });
            if !*ENABLED {
                return None;
            }
        }
        if group.len() < 16 {
            return None;
        }
        let index = self.cursor;
        self.cursor += 1;
        if !self.entries.get(index).is_some_and(|entry| {
            &entry.pipeline == pipeline
                && &entry.camera == camera
                && &entry.lighting == lighting
                && entry.instances.as_ref() == instances
                && entry.draws.len() == group.len()
                && entry
                    .draws
                    .iter()
                    .zip(group)
                    .all(|(cmd, draw)| cmd.matches(draw))
        }) {
            let entry = Entry {
                pipeline: pipeline.clone(),
                camera: camera.clone(),
                lighting: lighting.clone(),
                instances: instances.cloned(),
                bundle: None,
                draws: group
                    .iter()
                    .map(|draw| Command {
                        vertices: draw.mesh.vertex_buffer.clone(),
                        indices: draw.index_buffer.clone(),
                        material: draw.material().clone(),
                        range: draw.batch.indices.clone(),
                        instances: draw.instances.clone(),
                    })
                    .collect(),
            };
            if index == self.entries.len() {
                self.entries.push(entry);
            } else {
                self.entries[index] = entry;
            }
            return None;
        }
        let entry = &mut self.entries[index];
        Some(entry.bundle.get_or_insert_with(|| {
            let mut encoder =
                ctx.device
                    .create_render_bundle_encoder(&wgpu::RenderBundleEncoderDescriptor {
                        label: Some("visible mesh group"),
                        color_formats: &[Some(ctx.output_format())],
                        depth_stencil: Some(wgpu::RenderBundleDepthStencil {
                            format: DEPTH_FORMAT,
                            depth_read_only: false,
                            stencil_read_only: true,
                        }),
                        sample_count: samples,
                        multiview: None,
                    });
            encoder.set_bind_group(0, camera, &[]);
            encoder.set_bind_group(2, lighting, &[]);
            if let Some(buffer) = instances {
                encoder.set_vertex_buffer(1, buffer.slice(..));
            }
            mesh_group(&mut encoder, pipeline, group);
            encoder.finish(&wgpu::RenderBundleDescriptor {
                label: Some("visible mesh group"),
            })
        }))
    }
}
