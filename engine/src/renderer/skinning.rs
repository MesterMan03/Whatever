//! Bind named glTF joints to transforms below a drawable. The skin is shared
//! with the CPU mesh, while a palette belongs to exactly one instance. An
//! incomplete or ambiguous binding leaves that primitive in its bind pose.
use super::scene::Vertex;
use crate::ecs::World;
use anyhow::{Context, Result, ensure};
use glam::{Affine3A, Mat3A, Mat4, Quat, Vec3A};
use std::{collections::HashMap, sync::Arc};

struct Joint {
    name: String,
    offset: Affine3A,
}

#[derive(Clone, Copy)]
struct Influence {
    indices: [u16; 4],
    weights: [f32; 4],
}

pub(super) struct Skin {
    first: usize,
    joints: Vec<Joint>,
    influences: Vec<Influence>,
}

impl Skin {
    /// Keep a reflection vertex collapse on the same moving limb.
    pub(super) fn dominant_joints(&self, out: &mut [u32]) {
        for (i, row) in self.influences.iter().enumerate() {
            let mut j = 0;
            for k in 1..4 {
                if row.weights[k] > row.weights[j] {
                    j = k;
                }
            }
            out[self.first + i] = u32::from(row.indices[j]) + 1;
        }
    }

    pub fn read(
        skin: &gltf::Skin,
        primitive: &gltf::Primitive,
        buffers: &[gltf::buffer::Data],
        model: Mat4,
        first: usize,
        count: usize,
        expanded: Option<&[u32]>,
    ) -> Result<Self> {
        let data = |b: gltf::Buffer| buffers.get(b.index()).map(|b| b.0.as_slice());
        let reader = primitive.reader(data);
        let ids = reader
            .read_joints(0)
            .context("missing JOINTS_0")?
            .into_u16();
        let weights = reader
            .read_weights(0)
            .context("missing WEIGHTS_0")?
            .into_f32();
        ensure!(
            reader.read_joints(1).is_none(),
            "more than four joint influences"
        );
        let unbake = model.inverse();
        ensure!(unbake.is_finite(), "singular mesh transform");
        let bind = skin
            .reader(data)
            .read_inverse_bind_matrices()
            .map(|m| m.map(|v| Mat4::from_cols_array_2d(&v)).collect::<Vec<_>>());
        ensure!(
            bind.as_ref().is_none_or(|b| b.len() == skin.joints().len()),
            "inverse bind count differs from joint count"
        );
        let mut joints = Vec::new();
        for (i, node) in skin.joints().enumerate() {
            let matrix = bind.as_ref().map_or(Mat4::IDENTITY, |b| b[i]) * unbake;
            ensure!(matrix.is_finite(), "non-finite inverse bind");
            joints.push(Joint {
                name: node
                    .name()
                    .map(str::to_owned)
                    .unwrap_or_else(|| format!("Node {}", node.index())),
                offset: Affine3A::from_mat4(matrix),
            });
        }
        let mut rows = Vec::with_capacity(count);
        ensure!(
            ids.len() == count && weights.len() == count,
            "skin attribute count differs from POSITION"
        );
        for (indices, weights) in ids.zip(weights) {
            let total: f32 = weights.iter().sum();
            ensure!(
                indices.iter().all(|&i| (i as usize) < joints.len()),
                "invalid joint index"
            );
            ensure!(
                total.is_finite() && total > 0. && weights.iter().all(|&w| w >= 0.),
                "invalid skin weights"
            );
            rows.push(Influence {
                indices,
                weights: weights.map(|w| w / total),
            });
        }
        // Face normals cause the importer to split vertices, including
        // repeated or reversed indices. Expand in exactly that order.
        let influences = match expanded {
            Some(order) => order.iter().map(|&i| rows[i as usize]).collect(),
            None => rows,
        };
        Ok(Self {
            first,
            joints,
            influences,
        })
    }
}

#[derive(Clone, Copy)]
struct Bone {
    pose: Affine3A,
    normal: Mat3A,
}
impl Bone {
    fn new(pose: Affine3A) -> Self {
        let normal = if pose.matrix3.determinant().abs() > 1e-10 {
            pose.matrix3.inverse().transpose()
        } else {
            pose.matrix3
        };
        Self { pose, normal }
    }
}

#[derive(Default)]
struct Palette {
    bound: bool,
    bones: Vec<Bone>,
}

pub(super) struct Binding {
    skins: Arc<[Skin]>,
    palettes: Vec<Palette>,
    pending: Vec<u32>,
    // Store indices only. Entity names are borrowed when scanning below.
    drivers: HashMap<String, Option<u32>>,
}

impl Binding {
    pub fn new(skins: &Arc<[Skin]>) -> Option<Self> {
        if skins.is_empty() {
            return None;
        }
        Some(Self {
            skins: skins.clone(),
            palettes: skins.iter().map(|_| Palette::default()).collect(),
            pending: vec![],
            drivers: skins
                .iter()
                .flat_map(|s| s.joints.iter().map(|j| (j.name.clone(), None)))
                .collect(),
        })
    }

    /// Re-evaluate the hierarchy on the interpolated world. Handles reparenting,
    /// destruction and entity reuse without retaining stale transform handles.
    pub fn update(&mut self, world: &World, root: u32) -> bool {
        for v in self.drivers.values_mut() {
            *v = None;
        }
        self.pending.push(root);
        while let Some(node) = self.pending.pop() {
            if let Some(children) = world.children.get(&node) {
                for &child in children {
                    // Nested renderables can have their own skeletons.
                    if world.mesh_renderers.contains_key(&child) {
                        continue;
                    }
                    if let Some(name) = world.names.get(&child)
                        && let Some(slot) = self.drivers.get_mut(name)
                    {
                        *slot = Some(if slot.is_some() { u32::MAX } else { child });
                    }
                    self.pending.push(child);
                }
            }
        }
        let mut changed = false;
        for (skin, palette) in self.skins.iter().zip(&mut self.palettes) {
            let mut bound = true;
            let mut moved = false;
            for (i, joint) in skin.joints.iter().enumerate() {
                let t = self.drivers[&joint.name]
                    .filter(|&idx| idx != u32::MAX && world.transforms.contains_key(&idx))
                    .and_then(|idx| world.allocator.live_id(idx))
                    .and_then(|id| world.world_transform(&id));
                let Some(t) = t else {
                    bound = false;
                    break;
                };
                let pose = Affine3A::from_scale_rotation_translation(
                    t.scale.into(),
                    Quat::from_array(t.rotation),
                    t.position.into(),
                ) * joint.offset;
                if !pose.is_finite() {
                    bound = false;
                    break;
                }
                if let Some(bone) = palette.bones.get_mut(i) {
                    if bone.pose != pose {
                        *bone = Bone::new(pose);
                        moved = true;
                    }
                } else {
                    palette.bones.push(Bone::new(pose));
                    moved = true;
                }
            }
            changed |= bound != palette.bound || (bound && moved);
            palette.bound = bound;
        }
        changed
    }

    pub fn poses(&self) -> impl Iterator<Item = Affine3A> + '_ {
        self.palettes
            .iter()
            .filter(|p| p.bound)
            .flat_map(|p| p.bones.iter().map(|b| b.pose))
    }

    /// Write straight into the ordinary vertex stream so culling, colour and
    /// shadow passes read the same positions. Preserve all unskinned ranges.
    pub fn bake(&self, source: &[Vertex], root: &crate::ecs::Transform, out: &mut [Vertex]) {
        let mut start = 0;
        for (skin, palette) in self.skins.iter().zip(&self.palettes) {
            if !palette.bound {
                continue;
            }
            let end = skin.first + skin.influences.len();
            super::scene::bake(
                &source[start..skin.first],
                root,
                &mut out[start..skin.first],
            );
            for ((dst, v), row) in out[skin.first..end]
                .iter_mut()
                .zip(&source[skin.first..end])
                .zip(&skin.influences)
            {
                let p = Vec3A::from_array(v.position);
                let n = Vec3A::from_array(v.normal);
                let mut position = Vec3A::ZERO;
                let mut normal = Vec3A::ZERO;
                for (&id, &w) in row.indices.iter().zip(&row.weights) {
                    if w == 0. {
                        continue;
                    }
                    let b = &palette.bones[id as usize];
                    position += b.pose.transform_point3a(p) * w;
                    normal += (b.normal * n) * w;
                }
                *dst = Vertex {
                    position: position.to_array(),
                    normal: normal.normalize_or_zero().to_array(),
                    ..*v
                };
            }
            start = end;
        }
        super::scene::bake(&source[start..], root, &mut out[start..]);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ecs::Transform;
    use base64::Engine as _;
    use serde_json::json;

    #[test]
    fn separate_bindings_mixed_weights_split_normals_and_unbind() -> Result<()> {
        let mut bytes = vec![];
        for v in [0_f32, 0., 0., 1., 0., 0., 0., 1., 0.] {
            bytes.extend(v.to_le_bytes());
        }
        for _ in 0..3 {
            bytes.extend([0, 1, 0, 0]);
        }
        for _ in 0..3 {
            for w in [0.25_f32, 0.75, 0., 0.] {
                bytes.extend(w.to_le_bytes());
            }
        }
        for v in [2_u16, 0, 1] {
            bytes.extend(v.to_le_bytes());
        }
        let url = format!(
            "data:application/octet-stream;base64,{}",
            base64::engine::general_purpose::STANDARD.encode(&bytes)
        );
        let doc = json!({
            "asset":{"version":"2.0"},"scene":0,"scenes":[{"nodes":[0,1,2]}],
            "nodes":[{"mesh":0,"skin":0,"translation":[0,2,0]},{"name":"one"},{"name":"two"}],
            "skins":[{"joints":[1,2]}],
            "buffers":[{"uri":url,"byteLength":bytes.len()}],
            "bufferViews":[{"buffer":0,"byteLength":36},{"buffer":0,"byteOffset":36,"byteLength":12},{"buffer":0,"byteOffset":48,"byteLength":48},{"buffer":0,"byteOffset":96,"byteLength":6}],
            "accessors":[{"bufferView":0,"componentType":5126,"type":"VEC3","count":3,"min":[0,0,0],"max":[1,1,0]},
                {"bufferView":1,"componentType":5121,"type":"VEC4","count":3},{"bufferView":2,"componentType":5126,"type":"VEC4","count":3},{"bufferView":3,"componentType":5123,"type":"SCALAR","count":3}],
            "meshes":[{"primitives":[{"attributes":{"POSITION":0,"JOINTS_0":1,"WEIGHTS_0":2},"indices":3}]}]
        });
        let model = super::super::model::load(&serde_json::to_vec(&doc)?, None)?;
        let skins: Arc<[Skin]> = model.skins.into();
        let mut world = World::new();
        let mut spawn = |x| {
            let root = world.create_entity();
            world.transforms.insert(
                root.index,
                Transform {
                    position: [x, 0., 0.],
                    ..Default::default()
                },
            );
            for (name, y) in [("one", 0.), ("two", 4.)] {
                let child = world.create_entity();
                world.names.insert(child.index, name.into());
                world.transforms.insert(
                    child.index,
                    Transform {
                        position: [0., y, 0.],
                        ..Default::default()
                    },
                );
                assert!(world.set_parent(child, Some(root)));
            }
            root
        };
        let a = spawn(2.);
        let b = spawn(9.);
        let mut left = Binding::new(&skins).context("first skin")?;
        let mut right = Binding::new(&skins).context("second skin")?;
        let mut out = model.vertices.clone();
        assert!(left.update(&world, a.index));
        assert!(right.update(&world, b.index));
        assert!(!left.update(&world, a.index));
        for (root, binding, x) in [(a, &left, 2.), (b, &right, 9.)] {
            binding.bake(&model.vertices, &world.transforms[&root.index], &mut out);
            assert_eq!(out[0].position, [x, 4., 0.]);
            assert_eq!(out[1].position, [x, 3., 0.]);
            assert_eq!(out[2].normal, [0., 0., 1.]);
        }
        let first = world.children[&a.index][0];
        world.names.insert(first, "two".into());
        assert!(left.update(&world, a.index));
        assert!(!right.update(&world, b.index));
        left.bake(&model.vertices, &world.transforms[&a.index], &mut out);
        assert_eq!(out[0].position, [2., 3., 0.]);
        Ok(())
    }
}
