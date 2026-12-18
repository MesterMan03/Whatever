//! Camera outputs are scene textures. Their colour passes use the same scene
//! and sampled animation poses as the main view, without UI or other feeds.
use super::{
    Renderer, create_depth_view,
    view::{Layouts, View},
};
use crate::ecs::{CameraComponent, CameraTarget, Transform, World};
use crate::renderer::{camera, camera_pass, texture::GpuTexture, visibility::Frustum};
use glam::{Mat4, Quat, Vec3};
use std::collections::HashSet;

const MAX_CAMERAS: usize = 4;
const MAX_TEXELS: u32 = 4 * 1024 * 1024;
const MAX_EDGE: u32 = 2048;

struct Source {
    index: u32,
    camera: CameraComponent,
    pose: Transform,
}

impl Source {
    fn projection(&self, target: &CameraTarget, eye: Vec3) -> Option<(Mat4, Vec3)> {
        let c = &self.camera;
        if let Some(size) = target.mirror {
            return camera::mirror(&self.pose, size, eye, c.zfar);
        }
        let [w, h] = target.size;
        if !(c.znear > 0.
            && c.zfar > c.znear
            && c.zfar.is_finite()
            && c.fovy_degrees > 0.
            && c.fovy_degrees < 180.
            && Quat::from_array(self.pose.rotation).is_normalized())
        {
            return None;
        }
        let vp = camera::view_proj_from_entity(&self.pose, c, w as f32 / h as f32);
        vp.is_finite()
            .then_some((vp, Vec3::from_array(self.pose.position)))
    }
}

fn pixels([w, h]: [u32; 2], limit: u32) -> Option<u32> {
    let edge = limit.min(MAX_EDGE);
    if w == 0 || h == 0 || w.max(h) > edge {
        return None;
    }
    Some(w * h)
}

pub(super) struct Target {
    pub(super) name: String,
    pub size: [u32; 2],
    pub view: View,
    pub color: wgpu::TextureView,
    pub depth: wgpu::TextureView,
    binding: wgpu::BindGroup,
}

#[derive(Default)]
pub(super) struct Feeds {
    sources: Vec<Source>,
    had_surfaces: bool,
    pub targets: Vec<Target>,
}

impl Feeds {
    pub(super) fn is_empty(&self) -> bool {
        self.targets.is_empty() && self.sources.is_empty()
    }
}

impl Renderer {
    pub(in crate::renderer) fn sync_camera_sources(&mut self, world: &World) {
        let sources = &mut self.feeds.sources;
        sources.clear();
        for (&index, camera) in &world.camera_components {
            let Some(target) = &camera.target else {
                continue;
            };
            if target.name.is_empty() || target.name.len() > 128 {
                continue;
            }
            let Some(id) = world
                .allocator
                .live_id(index)
                .filter(|id| world.is_active(id))
            else {
                continue;
            };
            let Some(pose) = world.world_transform(&id) else {
                continue;
            };
            sources.push(Source {
                index,
                camera: camera.clone(),
                pose,
            });
        }
        // Stable priority for duplicate names and for a saturated budget.
        sources.sort_unstable_by_key(|s| s.index);
    }

    pub(super) fn prepare_feeds(
        &mut self,
        frustum: &Frustum,
        eye: Option<Vec3>,
        rebind: bool,
    ) -> Vec<Frustum> {
        let feeds = &mut self.feeds;
        // Clear old material slots once after the last published surface disappears.
        let had_surfaces = std::mem::replace(&mut feeds.had_surfaces, self.graphics.has_surfaces());
        if !had_surfaces
            && !feeds.had_surfaces
            && feeds.sources.is_empty()
            && feeds.targets.is_empty()
        {
            return Vec::new();
        }
        let mut visible = HashSet::new();
        if eye.is_some() && !feeds.sources.is_empty() {
            for mesh in self.scene.entity_meshes.values() {
                if let Some(name) = mesh.feed.as_deref()
                    && mesh.visible_in(false)
                    && frustum.contains(mesh.world_bounds)
                {
                    visible.insert(name);
                }
            }
            for quad in self.scene.entity_sprites.values() {
                if let Some(name) = quad.feed.as_deref()
                    && quad.visible_in(false)
                    && frustum.contains(quad.bounds)
                {
                    visible.insert(name);
                }
            }
        }
        let ctx = &self.ctx;
        let device = &ctx.device;
        let layouts = Layouts {
            device,
            camera: &self.camera_bind_group_layout,
            lighting: &self.lighting_bind_group_layout,
            volume: &self.volume,
            shadows: &self.shadows,
        };
        let mut previous = std::mem::take(&mut feeds.targets);
        let mut frusta = Vec::new();
        let mut budget = MAX_TEXELS;
        for source in &feeds.sources {
            let Some(eye) = eye else { break };
            if feeds.targets.len() >= MAX_CAMERAS || visible.is_empty() {
                break;
            }
            let Some(spec) = source.camera.target.as_ref() else {
                continue;
            };
            if !visible.contains(spec.name.as_str()) {
                continue;
            }
            let Some(count) = pixels(spec.size, device.limits().max_texture_dimension_2d) else {
                continue;
            };
            let Some(remaining) = budget.checked_sub(count) else {
                continue;
            };
            let Some((vp, pos)) = source.projection(spec, eye) else {
                continue;
            };
            visible.remove(spec.name.as_str());
            budget = remaining;
            let [width, height] = spec.size;
            let mut next = if let Some(i) = previous
                .iter()
                .position(|t| t.name == spec.name && t.size == spec.size)
            {
                let mut target = previous.swap_remove(i);
                if rebind {
                    target.view.rebind(&layouts);
                }
                target
            } else {
                let image = GpuTexture {
                    view: camera_pass::color_target(ctx, 1, spec.size),
                    sampler: device.create_sampler(&wgpu::SamplerDescriptor {
                        mag_filter: wgpu::FilterMode::Linear,
                        min_filter: wgpu::FilterMode::Linear,
                        ..Default::default()
                    }),
                };
                Target {
                    name: spec.name.clone(),
                    size: spec.size,
                    view: View::new(&layouts),
                    binding: image.bind_group(device, &self.texture_bind_group_layout),
                    color: image.view,
                    depth: create_depth_view(device, width, height, 1, false),
                }
            };
            let view = &mut next.view;
            view.camera(&ctx.queue, vp, pos, &source.camera.post_params);
            let global =
                view.clusters
                    .prepare(&self.sources, vp, pos, [0, 0, width, height], false);
            view.clusters.share_shadows(&self.main_view.clusters);
            view.light(&ctx.queue, &global);
            frusta.push(Frustum::new(vp));
            feeds.targets.push(next);
        }
        // Also remove stale bindings on camera destruction, a resize,
        // a turn away from the glass or a view passing behind its plane.
        let bind = |name: &str, slot: &mut Option<wgpu::BindGroup>| {
            let target = feeds
                .targets
                .iter()
                .find(|cam| cam.name == name)
                .map(|t| &t.binding)
                .or_else(|| self.graphics.surface(name));
            if slot.as_ref() != target {
                *slot = target.cloned();
            }
        };
        for mesh in self.scene.entity_meshes.values_mut() {
            if let Some(name) = &mesh.feed {
                bind(name, &mut mesh.feed_material);
            }
        }
        for quad in self.scene.entity_sprites.values_mut() {
            if let Some(name) = &quad.feed {
                bind(name, &mut quad.feed_material);
            }
        }
        frusta
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn texture_limits_are_checked_before_multiplication() {
        assert_eq!(pixels([640, 360], 8192), Some(230400));
        assert_eq!(pixels([2048, 2048], 2048), Some(MAX_TEXELS));
        assert!(pixels([u32::MAX, 2], 8192).is_none());
        assert!(pixels([2049, 8], 4096).is_none());
        assert!(pixels([1, 0], 8192).is_none());
        assert!(pixels([20, 1440], 1024).is_none());
    }
    #[test]
    fn normal_feed_uses_its_own_lens_and_aspect() {
        let source = Source {
            index: 0,
            camera: CameraComponent {
                fovy_degrees: 90.,
                ..Default::default()
            },
            pose: Transform {
                position: [4., 2., 3.],
                ..Default::default()
            },
        };
        let spec = CameraTarget {
            name: "side".into(),
            size: [800, 400],
            mirror: None,
        };
        let (vp, eye) = source
            .projection(&spec, Vec3::splat(88.))
            .expect("camera lens");
        assert_eq!(eye, Vec3::new(4., 2., 3.));
        let p = vp.project_point3(eye + Vec3::new(2., 1., -1.));
        assert!((p.x - 1.).abs() < 1e-5 && (p.y - 1.).abs() < 1e-5);
    }
}
