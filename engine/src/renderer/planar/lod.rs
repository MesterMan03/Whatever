//! Reflection-only index streams. Clusters refer to real source vertices,
//! so every level follows the live pose and keeps the original materials.
//! A bank of identical meshes builds each winding once.
use crate::renderer::{Vertex, scene::MeshBatch, skinning::Skin, visibility::Bounds};
use glam::{Vec3, Vec3A};
use std::{
    collections::HashMap,
    sync::{Arc, OnceLock},
};
use wgpu::util::DeviceExt;

pub(crate) struct Source {
    pub indices: Vec<u32>,
    pub skins: Arc<[Skin]>,
    prepared: [OnceLock<Option<Levels>>; 2],
}

pub(crate) struct Levels {
    pub buffer: wgpu::Buffer,
    pub parts: [Vec<Part>; 2],
}

pub(crate) struct Part {
    pub batch: MeshBatch,
    pub bounds: Option<Bounds>,
}

impl Source {
    pub fn new(indices: Vec<u32>, skins: Vec<Skin>) -> Self {
        Self {
            indices,
            skins: skins.into(),
            prepared: Default::default(),
        }
    }
    pub fn levels(&self, mirrored: bool) -> Option<&Levels> {
        self.prepared[mirrored as usize].get()?.as_ref()
    }
    pub fn prepare(
        &self,
        device: &wgpu::Device,
        vertices: &[Vertex],
        batches: &[MeshBatch],
        bounds: Bounds,
        mirrored: bool,
    ) -> Option<&Levels> {
        self.prepared[mirrored as usize]
            .get_or_init(|| {
                if self.indices.len() < 3 * 80
                    || self.indices.len() > (device.limits().max_buffer_size / 8) as usize
                {
                    return None;
                }
                let mut joints = Vec::new();
                if !self.skins.is_empty() {
                    joints.resize(vertices.len(), 0);
                    for skin in self.skins.iter() {
                        skin.dominant_joints(&mut joints);
                    }
                }
                let mut out = Vec::new();
                let parts = [48., 19.].map(|cells| {
                    reduce(
                        &mut out,
                        &self.indices,
                        batches,
                        vertices,
                        &joints,
                        bounds,
                        cells,
                    )
                });
                if out.is_empty() {
                    return None;
                }
                if mirrored {
                    for tri in out.as_chunks_mut::<3>().0 {
                        tri.swap(1, 2);
                    }
                }
                let buffer = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
                    label: Some("planar mesh LODs"),
                    contents: bytemuck::cast_slice(&out),
                    usage: wgpu::BufferUsages::INDEX,
                });
                Some(Levels { buffer, parts })
            })
            .as_ref()
    }
}

/// Map vertices to the nearest real representative in a spatial cell.
/// Primitive and dominant bone boundaries are hard constraints. Preserve
/// duplicate positions at UV seams when their coordinates did not move.
fn reduce(
    out: &mut Vec<u32>,
    original: &[u32],
    batches: &[MeshBatch],
    vertices: &[Vertex],
    joints: &[u32],
    bounds: Bounds,
    cells: f32,
) -> Vec<Part> {
    let span = 2. * bounds.radius.max_element();
    let step = (span / cells).clamp(0.00001, if cells > 24. { 0.055 } else { 0.17 });
    let origin = Vec3::from(bounds.center - bounds.radius);
    let mut parts = Vec::new();
    let mut bins = HashMap::<([i32; 3], u32), usize>::new();
    let mut choices = Vec::<(f32, u32)>::new();
    let mut map = vec![0; vertices.len()];
    let pos = |i: u32| Vec3::from_array(vertices[i as usize].position);
    for batch in batches {
        let input = &original[batch.indices.start as usize..batch.indices.end as usize];
        bins.clear();
        choices.clear();
        for &idx in input {
            let i = idx as usize;
            let grid = (pos(idx) - origin) / step;
            let key = (
                grid.round().as_ivec3().to_array(),
                joints.get(i).copied().unwrap_or(0),
            );
            let score = (grid - grid.round()).length_squared();
            let slot = *bins.entry(key).or_insert_with(|| {
                choices.push((score, idx));
                choices.len() - 1
            });
            if score < choices[slot].0 {
                choices[slot] = (score, idx);
            }
            map[i] = slot;
        }
        let mut triangles = Vec::new();
        for tri in input.as_chunks::<3>().0 {
            let [a, b, c] = tri.map(|i| {
                let representative = choices[map[i as usize]].1;
                if pos(i) == pos(representative) {
                    i
                } else {
                    representative
                }
            });
            if a != b
                && b != c
                && a != c
                && pos(a) != pos(b)
                && pos(b) != pos(c)
                && pos(a) != pos(c)
            {
                triangles.push([a, b, c]);
            }
        }
        // A very small primitive may collapse completely. Leave its
        // intact source available rather than cutting a hole in a model.
        if triangles.is_empty() {
            triangles.extend_from_slice(input.as_chunks::<3>().0);
        }
        if triangles.is_empty() {
            continue;
        }
        let split = joints.is_empty() && span > 5. && triangles.len() > 256;
        append(out, &mut parts, &mut triangles, batch, vertices, split);
    }
    parts
}

/// Static, room-sized source meshes need sub-mesh frustum culling. Split on
/// medians of triangle centres so each surviving leaf is one indexed range.
fn append(
    out: &mut Vec<u32>,
    parts: &mut Vec<Part>,
    tris: &mut [[u32; 3]],
    source: &MeshBatch,
    vertices: &[Vertex],
    spatial: bool,
) {
    let mut bounds = None;
    if spatial {
        let pos = |i: u32| Vec3A::from_array(vertices[i as usize].position);
        let mut min = Vec3A::splat(f32::INFINITY);
        let mut max = -min;
        for &i in tris.as_flattened() {
            min = min.min(pos(i));
            max = max.max(pos(i));
        }
        let size = max - min;
        if tris.len() > 256 && size.max_element() > 3. {
            let k = if size.x >= size.y.max(size.z) {
                0
            } else if size.y > size.z {
                1
            } else {
                2
            };
            let mid = tris.len() / 2;
            let centre = |t: &[u32; 3]| pos(t[0])[k] + pos(t[1])[k] + pos(t[2])[k];
            tris.select_nth_unstable_by(mid, |a, b| centre(a).total_cmp(&centre(b)));
            let (left, right) = tris.split_at_mut(mid);
            append(out, parts, left, source, vertices, true);
            append(out, parts, right, source, vertices, true);
            return;
        }
        bounds = Some(Bounds {
            center: (max + min) * 0.5,
            radius: size * 0.5,
        });
    }
    let start = out.len() as u32;
    out.extend_from_slice(tris.as_flattened());
    parts.push(Part {
        bounds,
        batch: MeshBatch {
            indices: start..out.len() as u32,
            material: source.material,
            back_cull: source.back_cull,
        },
    });
}

#[cfg(test)]
mod tests {
    use super::*;
    use bytemuck::Zeroable;

    #[test]
    fn lower_levels_reduce_real_triangles_and_keep_limbs_and_materials_separate() {
        let mut v = vec![];
        let mut idx = vec![];
        let mut batches = vec![];
        let mut joints = vec![];
        for k in 0..2 {
            let begin = idx.len() as u32;
            for limb in 0..2 {
                let base = v.len() as u32;
                for y in 0..61 {
                    for x in 0..61 {
                        let p = Vertex {
                            position: [x as f32 / 60., y as f32 / 60., 0.],
                            ..Vertex::zeroed()
                        };
                        v.push(p);
                        joints.push(limb);
                        if x < 60 && y < 60 {
                            let a = base + y * 61 + x;
                            idx.extend([a, a + 1, a + 61, a + 1, a + 62, a + 61]);
                        }
                    }
                }
            }
            batches.push(MeshBatch {
                indices: begin..idx.len() as u32,
                material: k,
                back_cull: k == 1,
            });
        }
        let bounds = Bounds::from_vertices(&v).expect("mesh");
        let mut last = idx.len();
        for level in [48., 19.] {
            let mut out = vec![];
            let parts = reduce(&mut out, &idx, &batches, &v, &joints, bounds, level);
            assert_eq!(parts.len(), 2);
            assert!(out.len() < last && !out.is_empty());
            last = out.len();
            for (mat, part) in parts.iter().enumerate() {
                assert_eq!(part.batch.material, mat);
                assert_eq!(part.batch.back_cull, mat == 1);
                let mut limbs = [0; 2];
                for tri in out[part.batch.indices.start as usize..part.batch.indices.end as usize]
                    .as_chunks::<3>()
                    .0
                {
                    let limb = joints[tri[0] as usize];
                    limbs[limb as usize] += 1;
                    assert!(
                        tri.iter()
                            .all(|&i| i as usize / (61 * 61 * 2) == mat
                                && joints[i as usize] == limb)
                    );
                }
                assert_eq!(limbs[0], limbs[1]);
            }
        }
        assert!(last < idx.len() / 5);
    }
    #[test]
    fn large_static_mesh_is_partitioned_with_no_lost_ranges() {
        let mut v = vec![];
        for i in 0..900 {
            let x = (i / 30) as f32;
            let z = (i % 30) as f32;
            for position in [[x, 0., z], [x + 0.4, 0., z], [x, 0., z + 0.4]] {
                v.push(Vertex {
                    position,
                    ..Vertex::zeroed()
                });
            }
        }
        let idx = (0..v.len() as u32).collect::<Vec<_>>();
        let mut out = vec![];
        let batch = MeshBatch {
            indices: 0..idx.len() as u32,
            material: 0,
            back_cull: false,
        };
        let parts = reduce(
            &mut out,
            &idx,
            &[batch],
            &v,
            &[],
            Bounds::from_vertices(&v).expect("bounds"),
            19.,
        );
        assert!(parts.len() > 1 && parts.iter().all(|p| p.bounds.is_some()));
        out.sort_unstable();
        assert_eq!(out, idx);
    }
}
