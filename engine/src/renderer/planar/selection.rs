//! Cull and select existing mesh primitives for a reduced-cost camera.
//! Budget accounting happens before instancing, which can only lower cost.
use super::Projection;
use crate::{
    ecs::ViewVisibility,
    renderer::{Scene, instancing::Draw, scene::MeshDrawable, visibility::Bounds},
    runtime::ReflectionStats,
};
use std::collections::HashSet;

#[derive(Default)]
pub(crate) struct Selection {
    parts: Vec<Choice>,
}

struct Choice {
    id: u32,
    level: Option<usize>,
    part: usize,
}

struct Candidate {
    id: u32,
    priority: f32,
    pixels: f32,
}

impl Projection {
    /// Conservative screen diameter in the *reflection* target. Use clip
    /// derivatives so the same test works for an off-axis, cropped camera.
    fn pixels(&self, b: Bounds, size: [u32; 2]) -> f32 {
        let c = self.vp * b.center.extend(1.);
        let span = self.vp.x_axis.abs() * b.radius.x
            + self.vp.y_axis.abs() * b.radius.y
            + self.vp.z_axis.abs() * b.radius.z;
        if c.w <= span.w + 0.0001 {
            return size[0].max(size[1]) as f32;
        }
        let v = (span + c.abs() * (span.w / c.w)) / (c.w - span.w);
        (v.x * size[0] as f32).max(v.y * size[1] as f32)
    }
}

impl Selection {
    pub fn draws<'a>(&self, scene: &'a Scene) -> Vec<Draw<'a>> {
        self.parts
            .iter()
            .filter_map(|c| {
                let mesh = scene.entity_meshes.get(&c.id)?;
                let (batch, index_buffer) = if let Some(level) = c.level {
                    let lod = mesh.lods()?;
                    (&lod.parts[level][c.part].batch, &lod.buffer)
                } else {
                    (&mesh.batches[c.part], &mesh.index_buffer)
                };
                Some(Draw {
                    mesh,
                    batch,
                    index_buffer,
                    shader: mesh.reflection_shader(),
                    instances: 0..1,
                })
            })
            .collect()
    }

    /// Keep a revision only for meshes that actually contributed. Walking
    /// characters in another room must not force this pane to update.
    pub fn revisions(&self, scene: &Scene) -> Vec<(u32, u64)> {
        let mut last = None;
        self.parts
            .iter()
            .filter_map(|c| {
                if last == Some(c.id) {
                    return None;
                }
                last = Some(c.id);
                Some((c.id, scene.entity_meshes[&c.id].revision))
            })
            .collect()
    }
    pub fn uploads(&self, selected: &mut HashSet<u32>) {
        selected.extend(self.parts.iter().map(|c| c.id));
    }
}

pub(crate) struct Allowance {
    pub triangles: u32,
    pub draws: u32,
}

impl Allowance {
    fn spend(&mut self, triangles: u32) -> bool {
        if triangles == 0 || triangles > self.triangles || self.draws == 0 {
            return false;
        }
        self.triangles -= triangles;
        self.draws -= 1;
        true
    }

    pub fn select(
        &mut self,
        device: &wgpu::Device,
        scene: &Scene,
        p: &Projection,
        size: [u32; 2],
        stats: &mut ReflectionStats,
    ) -> Selection {
        let mut list = Vec::new();
        for (&id, mesh) in &scene.entity_meshes {
            if !mesh.visible_in(true) || !mesh.reflection.reflects() {
                continue;
            }
            let Some(b) = mesh.reflection_bounds else {
                continue;
            };
            let Some(distance) = p.distance(b) else {
                stats.culled_meshes += 1;
                continue;
            };
            let pixels = p.pixels(b, size);
            if pixels < 1.6 {
                stats.culled_meshes += 1;
                continue;
            }
            // Reserve the first draw opportunities for a close camera-only
            // body, then favor large nearby surfaces and moving characters.
            let weight = if mesh.visibility == ViewVisibility::Camera {
                64.
            } else if mesh.skinned() {
                1.8
            } else {
                1.
            };
            let priority = weight * pixels.min(180.).sqrt() / (2.5 + distance);
            list.push(Candidate {
                id,
                priority,
                pixels,
            });
        }
        list.sort_unstable_by(|a, b| b.priority.total_cmp(&a.priority).then(a.id.cmp(&b.id)));

        let mut selection = Selection::default();
        for Candidate { id, pixels, .. } in list {
            if self.draws == 0 || self.triangles == 0 {
                stats.dropped += 1;
                continue;
            }
            let mesh = &scene.entity_meshes[&id];
            let full = mesh
                .batches
                .iter()
                .map(|b| b.indices.len() as u32 / 3)
                .sum::<u32>();
            let start = selection.parts.len();
            // The very near, camera-only body keeps its face attributes.
            // Static architecture always uses the partitioned levels.
            let near = mesh.visibility == ViewVisibility::Camera
                && pixels > 96.
                && full <= self.triangles / 2;
            let levels = if near {
                None
            } else {
                mesh.prepare_lods(device)
            };
            if let Some(levels) = levels {
                let level = usize::from(
                    pixels < 48. || full > self.triangles || size[0].max(size[1]) <= 96,
                );
                let mut visible = Vec::new();
                for (i, part) in levels.parts[level].iter().enumerate() {
                    let distance = if let Some(local) = part.bounds {
                        let Some(world) = local.transform(&mesh.transform) else {
                            continue;
                        };
                        let Some(d) = p.distance(world) else {
                            continue;
                        };
                        if p.pixels(world, size) < 1.6 {
                            continue;
                        }
                        d
                    } else {
                        0.
                    };
                    visible.push((i, distance, part.batch.indices.len() as u32 / 3));
                }
                if visible.is_empty() {
                    stats.culled_meshes += 1;
                    continue;
                }
                visible.sort_unstable_by(|a, b| a.1.total_cmp(&b.1).then(a.0.cmp(&b.0)));
                let mut clipped = false;
                for (part, _, triangles) in visible {
                    if self.spend(triangles) {
                        stats.triangles += triangles;
                        selection.parts.push(Choice {
                            id,
                            level: Some(level),
                            part,
                        });
                    } else {
                        clipped = true;
                    }
                }
                if clipped {
                    stats.dropped += 1;
                }
                if selection.parts.len() > start {
                    stats.lod_meshes += 1;
                }
            } else {
                self.original(mesh, id, &mut selection, stats);
            }
            if selection.parts.len() > start {
                stats.meshes += 1;
                stats.source_triangles = stats.source_triangles.saturating_add(full);
            }
        }
        selection
    }
    fn original(
        &mut self,
        mesh: &MeshDrawable,
        id: u32,
        selection: &mut Selection,
        stats: &mut ReflectionStats,
    ) {
        let mut clipped = false;
        for (part, batch) in mesh.batches.iter().enumerate() {
            let count = batch.indices.len() as u32 / 3;
            if self.spend(count) {
                selection.parts.push(Choice {
                    id,
                    level: None,
                    part,
                });
                stats.triangles += count;
            } else {
                clipped = true;
            }
        }
        if clipped {
            stats.dropped += 1;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn oversized_primitive_cannot_overdraw_or_consume_the_next_views_allowance() {
        let mut cap = Allowance {
            triangles: 20,
            draws: 2,
        };
        assert!(!cap.spend(21));
        assert!(cap.spend(12));
        assert!(!cap.spend(9));
        assert!(cap.spend(7));
        assert!(!cap.spend(1));
        assert_eq!(cap.triangles, 1);
        assert_eq!(cap.draws, 0);
    }
}
