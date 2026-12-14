//! Two-sided triangle visibility for opt-in, static mesh renderers. Only the
//! bake walks these triangles. The player reads the finished light field.
use crate::{
    ecs::World,
    renderer::{CpuMesh, load_mesh_scene},
    vfs::Vfs,
};
use anyhow::{Context, Result, ensure};
use glam::{Mat4, Quat, Vec3};
use std::collections::BTreeMap;

const MAX_TRIANGLES: usize = 4_000_000;
pub(super) const EPS: f32 = 0.0004;
#[derive(Clone, Copy)]
struct Triangle {
    a: Vec3,
    ab: Vec3,
    ac: Vec3,
    centroid: Vec3,
}

#[derive(Clone, Copy)]
struct Node {
    lo: Vec3,
    hi: Vec3,
    start: usize,
    end: usize,
    skip: usize,
}

#[derive(Default)]
pub(super) struct Geometry {
    triangles: Vec<Triangle>,
    nodes: Vec<Node>,
}

pub(super) struct Hit {
    pub distance: f32,
    pub normal: Vec3,
}

impl Geometry {
    pub fn from_world(world: &World, vfs: &dyn Vfs, control: &super::BakeControl) -> Result<Self> {
        // Group instances by source so parsing and decoding scale with the
        // number of unique assets. Release each CPU mesh before the next.
        let mut sources = BTreeMap::<_, Vec<_>>::new();
        for (&idx, mesh) in &world.mesh_renderers {
            if !mesh.bake_occluder {
                continue;
            }
            let Some(id) = world.allocator.live_id(idx) else {
                continue;
            };
            if !world.is_active(&id) {
                continue;
            }
            let pose = world.world_transform(&id).unwrap_or_default();
            let q = Quat::from_array(pose.rotation);
            ensure!(
                q.is_finite() && q.length_squared() > 1.0e-10,
                "invalid rotation of {}",
                mesh.mesh
            );
            let transform = Mat4::from_scale_rotation_translation(
                pose.scale.into(),
                q.normalize(),
                pose.position.into(),
            );
            ensure!(
                transform.is_finite(),
                "non-finite transform on {}",
                mesh.mesh
            );
            sources
                .entry((&mesh.mesh, mesh.scene.as_deref()))
                .or_default()
                .push((idx, transform));
        }
        let mut out = Self::default();
        for ((path, scene), mut instances) in sources {
            control.check()?;
            instances.sort_unstable_by_key(|i| i.0);
            let mesh = load_mesh_scene(vfs, path, scene)
                .with_context(|| format!("baking shadow caster {path}"))?;
            for (_, matrix) in instances {
                out.append(&mesh, matrix)?;
            }
        }
        if !out.triangles.is_empty() {
            out.build(0, out.triangles.len());
        }
        Ok(out)
    }

    pub fn len(&self) -> usize {
        self.triangles.len()
    }

    fn append(&mut self, mesh: &CpuMesh, matrix: Mat4) -> Result<()> {
        ensure!(
            mesh.indices.len() / 3 <= MAX_TRIANGLES - self.len(),
            "light bake exceeds {MAX_TRIANGLES} triangles. Reduce the shadow casters"
        );
        let points: Vec<Vec3> = mesh
            .vertices
            .iter()
            .map(|v| matrix.transform_point3(v.position.into()))
            .collect();
        ensure!(
            points.iter().all(|v| v.is_finite()),
            "non-finite mesh positions"
        );
        for tri in mesh.indices.as_chunks::<3>().0 {
            let point = |i: u32| {
                points
                    .get(i as usize)
                    .copied()
                    .context("invalid mesh index")
            };
            let a = point(tri[0])?;
            let ab = point(tri[1])? - a;
            let ac = point(tri[2])? - a;
            if ab.cross(ac).length_squared() > 1.0e-16 {
                self.triangles.push(Triangle {
                    a,
                    ab,
                    ac,
                    centroid: a + (ab + ac) / 3.,
                });
            }
        }
        Ok(())
    }

    fn build(&mut self, start: usize, end: usize) {
        let i = self.nodes.len();
        let mut lo = Vec3::splat(f32::INFINITY);
        let mut hi = Vec3::splat(f32::NEG_INFINITY);
        let (mut cl, mut ch) = (lo, hi);
        for t in &self.triangles[start..end] {
            lo = lo.min(t.a).min(t.a + t.ab).min(t.a + t.ac);
            hi = hi.max(t.a).max(t.a + t.ab).max(t.a + t.ac);
            cl = cl.min(t.centroid);
            ch = ch.max(t.centroid);
        }
        self.nodes.push(Node {
            lo: lo - Vec3::splat(EPS),
            hi: hi + Vec3::splat(EPS),
            start,
            end,
            skip: i + 1,
        });
        if end - start <= 6 {
            return;
        }
        let d = ch - cl;
        let axis = if d.x >= d.y && d.x >= d.z {
            0
        } else if d.y >= d.z {
            1
        } else {
            2
        };
        let middle = (end - start) / 2;
        self.triangles[start..end]
            .select_nth_unstable_by(middle, |a, b| a.centroid[axis].total_cmp(&b.centroid[axis]));
        self.build(start, start + middle);
        self.build(start + middle, end);
        self.nodes[i].end = start;
        self.nodes[i].skip = self.nodes.len();
    }

    #[inline]
    pub fn trace(&self, p: Vec3, dir: Vec3, mut limit: f32, any: bool) -> Option<Hit> {
        let inv = dir.recip().clamp(Vec3::splat(-1.0e20), Vec3::splat(1.0e20));
        let mut id = 0;
        let mut result = None;
        while id < self.nodes.len() {
            let node = &self.nodes[id];
            let a = (node.lo - p) * inv;
            let b = (node.hi - p) * inv;
            if a.min(b).max_element().max(0.) > a.max(b).min_element().min(limit) {
                id = node.skip;
                continue;
            }
            id += 1;
            for tri in &self.triangles[node.start..node.end] {
                let cross = dir.cross(tri.ac);
                let determinant = tri.ab.dot(cross);
                if determinant.abs() < 1.0e-9 {
                    continue;
                }
                let local = p - tri.a;
                let u = local.dot(cross) / determinant;
                if !(0.0..=1.0).contains(&u) {
                    continue;
                }
                let q = local.cross(tri.ab);
                let v = dir.dot(q) / determinant;
                if v < 0. || v + u > 1. {
                    continue;
                }
                let distance = tri.ac.dot(q) / determinant;
                if distance > EPS && distance < limit {
                    let normal = tri.ab.cross(tri.ac).normalize_or_zero() * determinant.signum();
                    result = Some(Hit { distance, normal });
                    if any {
                        return result;
                    }
                    limit = distance;
                }
            }
        }
        result
    }
}
