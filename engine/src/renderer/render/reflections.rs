//! Plan the work for ordinary reflective materials in the main view.
//! These are cropped cameras into the same scene. Named live feeds and
//! this cache have independent limits and never sample one another.
use super::{
    create_depth_view,
    occlusion::Tests,
    view::{Layouts, View},
};
use crate::{
    ecs::ReflectionSettings,
    renderer::{
        Scene, WgpuContext, camera_pass,
        planar::{Allowance, Group, Limits, Pane, Plane, Projection, Selection},
        visibility::Frustum,
    },
    runtime::ReflectionStats,
};
use glam::{Mat4, Vec3};
use std::collections::HashSet;
use web_time::Instant;
use wgpu::util::DeviceExt;

struct Material {
    buffer: wgpu::Buffer,
    group: wgpu::BindGroup,
}
impl Material {
    fn new(ctx: &WgpuContext, layout: &wgpu::BindGroupLayout, colour: &wgpu::TextureView) -> Self {
        let d = &ctx.device;
        let sampler = d.create_sampler(&wgpu::SamplerDescriptor {
            mag_filter: wgpu::FilterMode::Linear,
            min_filter: wgpu::FilterMode::Linear,
            ..Default::default()
        });
        let buffer = d.create_buffer_init(&wgpu::util::BufferInitDescriptor {
            label: Some("planar projection"),
            contents: &[0; 80],
            usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
        });
        let group = d.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("glass reflection"),
            layout,
            entries: &[
                wgpu::BindGroupEntry {
                    binding: 0,
                    resource: wgpu::BindingResource::TextureView(colour),
                },
                wgpu::BindGroupEntry {
                    binding: 1,
                    resource: wgpu::BindingResource::Sampler(&sampler),
                },
                wgpu::BindGroupEntry {
                    binding: 2,
                    resource: buffer.as_entire_binding(),
                },
            ],
        });
        Self { buffer, group }
    }
    fn update(&self, q: &wgpu::Queue, vp: Mat4, reach: f32, [w, h]: [u32; 2]) {
        let mut data = [0f32; 20];
        data[..16].copy_from_slice(&vp.to_cols_array());
        data[16..].copy_from_slice(&[reach, 1., 1. / w as f32, 1. / h as f32]);
        q.write_buffer(&self.buffer, 0, bytemuck::cast_slice(&data));
    }
}

struct Image {
    plane: Plane,
    at: Instant,
    eye: Vec3,
    vp: Mat4,
    revisions: Vec<(u32, u64)>,
}

pub(super) struct Target {
    pub size: [u32; 2],
    pub view: View,
    pub colour: wgpu::TextureView,
    pub depth: wgpu::TextureView,
    material: Material,
    image: Image,
}

pub(super) struct Update {
    pub slot: usize,
    pub projection: Projection,
    pub selection: Selection,
}
#[derive(Default)]
pub(super) struct Frame {
    pub jobs: Vec<Update>,
    pub uploads: HashSet<u32>,
    pub stats: ReflectionStats,
}

pub(super) struct Glass {
    pub layout: wgpu::BindGroupLayout,
    pub blank: wgpu::BindGroup,
    pub tests: Option<Tests>,
    pub targets: Vec<Target>,
    limits: Option<Limits>,
}

impl Glass {
    pub fn new(ctx: &WgpuContext) -> Self {
        let entry = |binding, ty| wgpu::BindGroupLayoutEntry {
            binding,
            visibility: wgpu::ShaderStages::FRAGMENT,
            ty,
            count: None,
        };
        let layout = ctx
            .device
            .create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
                label: Some("planar glass"),
                entries: &[
                    entry(
                        0,
                        wgpu::BindingType::Texture {
                            sample_type: wgpu::TextureSampleType::Float { filterable: true },
                            view_dimension: wgpu::TextureViewDimension::D2,
                            multisampled: false,
                        },
                    ),
                    entry(
                        1,
                        wgpu::BindingType::Sampler(wgpu::SamplerBindingType::Filtering),
                    ),
                    entry(
                        2,
                        wgpu::BindingType::Buffer {
                            ty: wgpu::BufferBindingType::Uniform,
                            has_dynamic_offset: false,
                            min_binding_size: None,
                        },
                    ),
                ],
            });
        let blank = Material::new(ctx, &layout, &camera_pass::color_target(ctx, 1, [1, 1])).group;
        Self {
            layout,
            blank,
            tests: None,
            targets: Vec::new(),
            limits: Limits::new(Default::default()),
        }
    }

    pub fn configure(&mut self, settings: ReflectionSettings) {
        let limits = Limits::new(settings);
        if limits != self.limits {
            self.targets.clear();
            self.tests = None;
            self.limits = limits;
        }
    }

    #[allow(clippy::too_many_arguments)]
    pub fn prepare(
        &mut self,
        ctx: &WgpuContext,
        layouts: &Layouts<'_>,
        main: &View,
        scene: &mut Scene,
        eye: Option<Vec3>,
        vp: Mat4,
        frustum: &Frustum,
        now: Instant,
    ) -> Frame {
        let mut frame = Frame::default();
        if scene.panes.is_empty() {
            if !self.targets.is_empty() || self.tests.is_some() {
                self.targets.clear();
                self.tests = None;
            }
            return frame;
        }
        let start = Instant::now();
        let stats = &mut frame.stats;
        let mut groups = Vec::new();
        if let Some(tests) = &mut self.tests {
            tests.begin(now);
        }
        for &id in &scene.panes {
            let Some(mesh) = scene.entity_meshes.get_mut(&id) else {
                continue;
            };
            if let Some(receiver) = mesh.receiver.as_deref_mut() {
                receiver.query = None;
                receiver.binding = None;
            }
            let (Some(eye), Some(l), Some(bounds)) = (eye, self.limits, mesh.source_bounds) else {
                continue;
            };
            if !mesh.visible_in(false)
                || mesh.feed.is_some()
                || !frustum.contains(mesh.reflection_bounds)
            {
                continue;
            }
            let Some(pane) = Pane::visible(id, bounds, &mesh.transform, eye, vp, frustum, l.reach)
            else {
                continue;
            };
            stats.candidates += 1;
            // wgpu 25's browser backend stubs both occlusion query commands.
            // Resolving an unwritten slot returns zero even for visible glass.
            // On WebGPU use the clipped aperture and normal budget alone.
            if !cfg!(target_arch = "wasm32") {
                let tests = self.tests.get_or_insert_with(|| Tests::new(&ctx.device));
                let (query, visible) = tests.test(id, mesh.batches.len(), now);
                if let Some(receiver) = mesh.receiver.as_deref_mut() {
                    receiver.query = query;
                }
                if !visible {
                    stats.occluded += 1;
                    continue;
                }
            }
            stats.visible += 1;
            Group::insert(&mut groups, pane);
        }
        let (Some(eye), Some(l)) = (eye, self.limits) else {
            return frame;
        };
        stats.planes = groups.len() as u32;
        // Highest visible coverage and proximity own the bounded cache.
        // Overdue views get first use of the shared update allowance.
        let priority = |g: &Group| (g.coverage.sqrt() + 0.09) / (0.6 + g.distance);
        groups.sort_by(|a, b| priority(b).total_cmp(&priority(a)));
        stats.deferred = groups.len().saturating_sub(l.slots) as u32;
        groups.truncate(l.slots);

        let mut reserved = vec![false; l.slots];
        let mut pending = Vec::new();
        for group in groups {
            let slot = self
                .targets
                .iter()
                .enumerate()
                .position(|(i, t)| !reserved[i] && t.image.plane.matches(group.plane));
            let mut debt = f64::INFINITY;
            if let Some(i) = slot {
                reserved[i] = true;
                let image = &self.targets[i].image;
                let age = now.duration_since(image.at).as_secs_f64();
                let moved = image.eye != eye
                    || !group.covered_by(image.vp)
                    || image.revisions.iter().any(|(id, r)| {
                        scene.entity_meshes.get(id).is_none_or(|m| m.revision != *r)
                    });
                debt = l.urgency(age, group.coverage, moved);
            }
            pending.push((debt, slot, group));
        }
        pending.sort_by(|a, b| b.0.total_cmp(&a.0));
        let mut allowance = Allowance {
            triangles: l.triangles,
            draws: l.draws,
        };
        for (debt, previous, group) in pending {
            let mut slot = previous;
            if debt >= 1.
                && stats.passes < l.passes
                && allowance.draws > 0
                && allowance.triangles > 0
                && let Some(size) = l.size(group.coverage, group.aspect(), l.pixels - stats.pixels)
                && let Some(projection) = group.capture(eye, l.range)
            {
                let Some(i) = slot.or_else(|| {
                    (0..self.targets.len())
                        .filter(|&j| !reserved[j])
                        .min_by_key(|&j| (self.targets[j].size != size, self.targets[j].image.at))
                        .or_else(|| (self.targets.len() < l.slots).then_some(self.targets.len()))
                }) else {
                    stats.deferred += 1;
                    continue;
                };
                reserved[i] = true;
                slot = Some(i);
                let selection = allowance.select(&ctx.device, scene, &projection, size, stats);
                selection.uploads(&mut frame.uploads);
                let image = Image {
                    plane: group.plane,
                    at: now,
                    eye,
                    vp: projection.vp,
                    revisions: selection.revisions(scene),
                };
                if self.targets.get(i).is_some_and(|t| t.size == size) {
                    self.targets[i].image = image;
                } else {
                    let colour = camera_pass::color_target(ctx, 1, size);
                    let material = Material::new(ctx, &self.layout, &colour);
                    let target = Target {
                        size,
                        colour,
                        material,
                        image,
                        view: View::reflection(layouts, main),
                        depth: create_depth_view(&ctx.device, size[0], size[1], 1, false),
                    };
                    if i == self.targets.len() {
                        self.targets.push(target);
                    } else {
                        self.targets[i] = target;
                    }
                }
                let target = &self.targets[i];
                target
                    .material
                    .update(&ctx.queue, projection.vp, l.reach, size);
                target
                    .view
                    .camera(&ctx.queue, projection.vp, projection.reflected, &[0.; 8]);
                stats.pixels += size[0] * size[1];
                stats.passes += 1;
                frame.jobs.push(Update {
                    slot: i,
                    projection,
                    selection,
                });
            } else {
                if debt >= 1. {
                    stats.deferred += 1;
                }
                if let Some(i) = slot {
                    let last = &self.targets[i].image;
                    // Camera cuts must not flash a previous room's pixels.
                    if last.eye.distance_squared(eye) > 0.36
                        || now.duration_since(last.at).as_secs_f32() > 0.7
                    {
                        continue;
                    }
                    stats.cached += 1;
                }
            }
            if let Some(i) = slot {
                let binding = &self.targets[i].material.group;
                for pane in group.members {
                    if let Some(receiver) = scene
                        .entity_meshes
                        .get_mut(&pane.id)
                        .and_then(|m| m.receiver.as_deref_mut())
                    {
                        receiver.binding = Some(binding.clone());
                    }
                }
            }
        }
        stats.prepare_ms = start.elapsed().as_secs_f64() * 1000.;
        frame
    }
}
