//! Render panel trees to per-entity material textures. One shared font atlas
//! and GPU painter are independent of both the host overlay and camera scale.
use super::{Renderer, WgpuContext, texture::GpuTexture};
use crate::{
    ecs::{ScreenPanel, World},
    presentation::{ScreenPanels, SurfaceLayer},
    vfs::Vfs,
};
use egui::{Rect, pos2, vec2};
use std::collections::HashMap;

// Permit banks of small displays without increasing the texture budget.
// The previous root cap could discard a small active panel with most of
// the pixel budget still unused.
const MAX_ROOTS: usize = 32;
const MAX_TEXELS: u32 = 12 * 1024 * 1024;
const TARGET: wgpu::TextureFormat = wgpu::TextureFormat::Rgba8Unorm;
const SAMPLE: wgpu::TextureFormat = wgpu::TextureFormat::Rgba8UnormSrgb;

fn dimensions(panel: &ScreenPanel, limit: u32) -> Option<([u32; 2], f32)> {
    let edge = limit.min(4096);
    let [w, h] = panel.size;
    let scale = panel.surface_scale;
    if ![w, h, scale].into_iter().all(|v| v > 0. && v.is_finite()) || edge == 0 {
        return None;
    }
    let density = scale.min(edge as f32 / w.max(h));
    let px = |v: f32| ((density * v).round() as u32).clamp(1, edge);
    Some(([px(w), px(h)], density))
}

struct Target {
    size: [u32; 2],
    layer: SurfaceLayer,
    output: wgpu::TextureView,
    binding: wgpu::BindGroup,
}
impl Target {
    fn new(device: &wgpu::Device, bgl: &wgpu::BindGroupLayout, size: [u32; 2]) -> Self {
        let [width, height] = size;
        let texture = device.create_texture(&wgpu::TextureDescriptor {
            label: Some("panel surface"),
            size: wgpu::Extent3d {
                width,
                height,
                depth_or_array_layers: 1,
            },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: TARGET,
            usage: wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::TEXTURE_BINDING,
            view_formats: &[SAMPLE],
        });
        // Paint in egui's gamma space. Sample as linear colours, just like
        // the scene's other base-colour textures.
        let image = GpuTexture {
            view: texture.create_view(&wgpu::TextureViewDescriptor {
                format: Some(SAMPLE),
                ..Default::default()
            }),
            sampler: device.create_sampler(&wgpu::SamplerDescriptor {
                mag_filter: wgpu::FilterMode::Linear,
                min_filter: wgpu::FilterMode::Linear,
                ..Default::default()
            }),
        };
        Self {
            size,
            layer: SurfaceLayer::default(),
            output: texture.create_view(&Default::default()),
            binding: image.bind_group(device, bgl),
        }
    }
}

struct Painter {
    ctx: egui::Context,
    gpu: egui_wgpu::Renderer,
}
impl Painter {
    fn new(device: &wgpu::Device) -> Self {
        Self {
            ctx: egui::Context::default(),
            gpu: egui_wgpu::Renderer::new(device, TARGET, None, 1, false),
        }
    }
    fn paint(&mut self, ctx: &WgpuContext, target: &Target, rect: Rect) {
        let output = self.ctx.run(
            egui::RawInput {
                screen_rect: Some(rect),
                ..Default::default()
            },
            |ui| {
                target
                    .layer
                    .draw(&ui.layer_painter(egui::LayerId::background()));
            },
        );
        let jobs = self.ctx.tessellate(output.shapes, output.pixels_per_point);
        let desc = egui_wgpu::ScreenDescriptor {
            size_in_pixels: target.size,
            pixels_per_point: output.pixels_per_point,
        };
        let device = &ctx.device;
        let queue = &ctx.queue;
        for (id, delta) in &output.textures_delta.set {
            self.gpu.update_texture(device, queue, *id, delta);
        }
        let mut commands = device.create_command_encoder(&wgpu::CommandEncoderDescriptor {
            label: Some("panel surface upload"),
        });
        let before = self
            .gpu
            .update_buffers(device, queue, &mut commands, &jobs, &desc);
        {
            let mut pass = commands
                .begin_render_pass(&wgpu::RenderPassDescriptor {
                    label: Some("panel surface pass"),
                    color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                        view: &target.output,
                        resolve_target: None,
                        ops: wgpu::Operations {
                            load: wgpu::LoadOp::Clear(wgpu::Color::TRANSPARENT),
                            store: wgpu::StoreOp::Store,
                        },
                    })],
                    depth_stencil_attachment: None,
                    timestamp_writes: None,
                    occlusion_query_set: None,
                })
                .forget_lifetime();
            self.gpu.render(&mut pass, &jobs, &desc);
        }
        // Submit before another target can update the shared vertex buffers.
        queue.submit(before.into_iter().chain([commands.finish()]));
        for id in output.textures_delta.free {
            self.gpu.free_texture(&id);
        }
    }
}

#[derive(Default)]
pub(super) struct PanelSurfaces {
    painter: Option<Painter>,
    targets: HashMap<u32, Target>,
}
impl PanelSurfaces {
    pub fn material(&self, index: u32) -> Option<&wgpu::BindGroup> {
        self.targets.get(&index).map(|t| &t.binding)
    }
}

impl Renderer {
    /// Update live material sources before drawing a scene. RenderPoses and
    /// sync_render_transforms call this automatically in the game players.
    pub fn sync_panels(&mut self, world: &World, vfs: &dyn Vfs) {
        self.sync_camera_sources(world);
        let device = &self.ctx.device;
        let limit = device.limits().max_texture_dimension_2d;
        let mut roots: Vec<_> = world
            .screen_panels
            .iter()
            .filter_map(|(&index, panel)| {
                if panel.surface_scale <= 0.
                    || !(self.scene.entity_meshes.contains_key(&index)
                        || self.scene.entity_sprites.contains_key(&index))
                {
                    return None;
                }
                let id = world.allocator.live_id(index)?;
                if !world.is_active(&id) {
                    return None;
                }
                let (size, density) = dimensions(panel, limit)?;
                Some((index, size, density))
            })
            .collect();
        roots.sort_unstable_by_key(|r| r.0);
        let mut left = MAX_TEXELS;
        roots.retain(|(_, size, _)| {
            let Some(rest) = left.checked_sub(size[0] * size[1]) else {
                return false;
            };
            left = rest;
            true
        });
        roots.truncate(MAX_ROOTS);
        self.surfaces.targets.retain(|&index, target| {
            if roots.iter().any(|r| r.0 == index && r.1 == target.size) {
                return true;
            }
            if let Some(mesh) = self.scene.entity_meshes.get_mut(&index) {
                mesh.panel_material = None;
            }
            false
        });
        let mut fonts = false;
        for (index, size, density) in roots {
            let target = self
                .surfaces
                .targets
                .entry(index)
                .or_insert_with(|| Target::new(device, &self.texture_bind_group_layout, size));
            let rect = Rect::from_min_size(pos2(0., 0.), vec2(size[0] as f32, size[1] as f32));
            if target.layer.refresh(world, index, rect, density) {
                let painter = self
                    .surfaces
                    .painter
                    .get_or_insert_with(|| Painter::new(device));
                if !fonts {
                    ScreenPanels::prepare(&painter.ctx, world, vfs);
                    fonts = true;
                }
                painter.paint(&self.ctx, target, rect);
            }
            // Also reattach after scene reload or a change of mesh/material.
            if let Some(mesh) = self.scene.entity_meshes.get_mut(&index)
                && mesh.panel_material.as_ref() != Some(&target.binding)
            {
                mesh.panel_material = Some(target.binding.clone());
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn scale_is_local_and_limited_before_allocation() {
        let mut p = ScreenPanel {
            size: [480., 300.],
            ..Default::default()
        };
        assert!(dimensions(&p, 4096).is_none());
        p.surface_scale = 2.;
        assert_eq!(dimensions(&p, 4096), Some(([960, 600], 2.)));
        p.surface_scale = 30.;
        assert_eq!(dimensions(&p, 1440), Some(([1440, 900], 3.)));
        p.size[0] = f32::INFINITY;
        assert!(dimensions(&p, 4096).is_none());
        p.size = [2., 0.];
        assert!(dimensions(&p, 4096).is_none());
    }
}
