//! The wire format stores small metadata separately from contiguous GPU streams.
//! Never deserialize handles, pointer-sized offsets into foreign buffers or
//! per-entity poses. Treat cache files as untrusted, just like model inputs.
use super::{
    CpuMesh, MeshMaterial, MeshPrimitive, ModelNode, Vertex,
    skinning::{Influence, Joint, Skin},
};
use crate::cooking::Artifact;
use anyhow::{Context, Result, ensure};
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use wgpu::AddressMode;

#[derive(Serialize, Deserialize)]
struct Header {
    vertices: usize,
    indices: usize,
    materials: Vec<Material>,
    primitives: Vec<(u32, u32, usize)>,
    nodes: Vec<Node>,
    skins: Vec<Binding>,
}
#[derive(Serialize, Deserialize)]
struct Material {
    name: Option<String>,
    size: [u32; 2],
    double_sided: bool,
    wrap: [u8; 2],
}
#[derive(Serialize, Deserialize)]
struct Node {
    name: String,
    parent: Option<usize>,
    transform: [f32; 16],
    primitives: std::ops::Range<usize>,
}
#[derive(Serialize, Deserialize)]
struct Binding {
    first: usize,
    count: usize,
    joints: Vec<(String, [f32; 12])>,
}

impl CpuMesh {
    pub(crate) fn resident_bytes(&self) -> usize {
        fn capacity<T>(v: &Vec<T>) -> usize {
            v.capacity() * size_of::<T>()
        }
        capacity(&self.vertices)
            + capacity(&self.indices)
            + capacity(&self.primitives)
            + capacity(&self.materials)
            + capacity(&self.nodes)
            + capacity(&self.skins)
            + self
                .materials
                .iter()
                .map(|m| m.color.as_raw().capacity() + m.name.as_ref().map_or(0, String::capacity))
                .sum::<usize>()
            + self.nodes.iter().map(|n| n.name.capacity()).sum::<usize>()
            + self
                .skins
                .iter()
                .map(|s| {
                    capacity(&s.influences)
                        + capacity(&s.joints)
                        + s.joints.iter().map(|j| j.name.capacity()).sum::<usize>()
                })
                .sum::<usize>()
    }

    pub(super) fn optimize(&mut self) -> Result<()> {
        // Preserve topology, draw order, material boundaries and all attributes.
        // Never weld across skin palettes or alter morphing vertex ranges.
        if !self.skins.is_empty() {
            return Ok(());
        }
        let mut unique = HashMap::<[u32; 12], u32>::new();
        let mut vertices = Vec::new();
        for primitive in &self.primitives {
            // Different named glTF slots can later occupy different array layers.
            unique.clear();
            for index in
                &mut self.indices[primitive.indices.start as usize..primitive.indices.end as usize]
            {
                let v = *self
                    .vertices
                    .get(*index as usize)
                    .context("index outside mesh")?;
                let next = u32::try_from(vertices.len())?;
                *index = *unique.entry(bytemuck::cast(v)).or_insert_with(|| {
                    vertices.push(v);
                    next
                });
            }
        }
        self.vertices = vertices;
        Ok(())
    }
}

fn wrap(v: u8) -> Result<AddressMode> {
    Ok(match v {
        0 => AddressMode::ClampToEdge,
        1 => AddressMode::Repeat,
        2 => AddressMode::MirrorRepeat,
        _ => anyhow::bail!("invalid wrapping mode"),
    })
}
fn take<'a>(data: &mut &'a [u8], n: usize) -> Result<&'a [u8]> {
    let (a, b) = data.split_at_checked(n).context("truncated mesh")?;
    *data = b;
    Ok(a)
}
fn stream<T: bytemuck::Pod>(data: &mut &[u8], count: usize) -> Result<Vec<T>> {
    let bytes = take(
        data,
        count
            .checked_mul(size_of::<T>())
            .context("invalid mesh stream size")?,
    )?;
    Ok(bytes
        .chunks_exact(size_of::<T>())
        .map(bytemuck::pod_read_unaligned)
        .collect())
}

impl Artifact for CpuMesh {
    fn encode(&self) -> Result<Option<Vec<u8>>> {
        if cfg!(target_endian = "big") {
            return Ok(None);
        }
        let header = Header {
            vertices: self.vertices.len(),
            indices: self.indices.len(),
            primitives: self
                .primitives
                .iter()
                .map(|p| (p.indices.start, p.indices.end, p.material))
                .collect(),
            materials: self
                .materials
                .iter()
                .map(|m| Material {
                    name: m.name.clone(),
                    size: [m.color.width(), m.color.height()],
                    double_sided: m.double_sided,
                    wrap: m.wrap.map(|v| match v {
                        AddressMode::Repeat => 1,
                        AddressMode::MirrorRepeat => 2,
                        _ => 0,
                    }),
                })
                .collect(),
            nodes: self
                .nodes
                .iter()
                .map(|n| Node {
                    name: n.name.clone(),
                    parent: n.parent,
                    transform: n.local_transform.to_cols_array(),
                    primitives: n.primitives.clone(),
                })
                .collect(),
            skins: self
                .skins
                .iter()
                .map(|s| Binding {
                    first: s.first,
                    count: s.influences.len(),
                    joints: s
                        .joints
                        .iter()
                        .map(|j| (j.name.clone(), j.offset.to_cols_array()))
                        .collect(),
                })
                .collect(),
        };
        let meta = serde_json::to_vec(&header)?;
        if meta.len() > 8 << 20 {
            return Ok(None);
        }
        let mut bytes = Vec::new();
        bytes.extend(u32::try_from(meta.len())?.to_le_bytes());
        bytes.extend(meta);
        bytes.extend_from_slice(bytemuck::cast_slice(&self.vertices));
        bytes.extend_from_slice(bytemuck::cast_slice(&self.indices));
        for m in &self.materials {
            bytes.extend_from_slice(&m.color);
        }
        for s in &self.skins {
            bytes.extend_from_slice(bytemuck::cast_slice(&s.influences));
        }
        Ok(Some(bytes))
    }

    fn decode(mut data: &[u8]) -> Result<Self> {
        ensure!(
            cfg!(target_endian = "little"),
            "incompatible mesh byte order"
        );
        let n = u32::from_le_bytes(take(&mut data, 4)?.try_into()?) as usize;
        ensure!(n <= 8 << 20, "mesh header too large");
        let h: Header = serde_json::from_slice(take(&mut data, n)?)?;
        ensure!(
            h.vertices > 0 && h.indices > 0 && h.indices.is_multiple_of(3),
            "empty or non-triangular mesh"
        );
        let vertices = stream::<Vertex>(&mut data, h.vertices)?;
        let indices = stream::<u32>(&mut data, h.indices)?;
        ensure!(
            bytemuck::cast_slice::<Vertex, f32>(&vertices)
                .iter()
                .all(|v| v.is_finite()),
            "non-finite vertex"
        );
        ensure!(
            indices.iter().all(|i| (*i as usize) < vertices.len()),
            "invalid cooked index"
        );
        let mut materials = Vec::new();
        for m in h.materials {
            let [w, h] = m.size;
            ensure!(
                w > 0 && h > 0 && w <= 16384 && h <= 16384,
                "invalid material image size"
            );
            let pixels = take(&mut data, (w * h * 4) as usize)?;
            materials.push(MeshMaterial {
                name: m.name,
                double_sided: m.double_sided,
                wrap: [wrap(m.wrap[0])?, wrap(m.wrap[1])?],
                color: image::RgbaImage::from_raw(w, h, pixels.to_vec())
                    .context("invalid material image")?,
            });
        }
        let mut primitives = Vec::new();
        let mut offset = 0;
        for (start, end, material) in h.primitives {
            ensure!(
                start == offset
                    && start < end
                    && end.is_multiple_of(3)
                    && end as usize <= indices.len()
                    && material < materials.len(),
                "invalid mesh primitive"
            );
            primitives.push(MeshPrimitive {
                indices: start..end,
                material,
            });
            offset = end;
        }
        ensure!(
            offset as usize == indices.len(),
            "incomplete mesh primitives"
        );
        let mut nodes = Vec::new();
        for n in h.nodes {
            let local_transform = glam::Mat4::from_cols_array(&n.transform);
            ensure!(
                n.parent.is_none_or(|p| p < nodes.len())
                    && local_transform.is_finite()
                    && n.primitives.start <= n.primitives.end
                    && n.primitives.end <= primitives.len(),
                "invalid mesh node"
            );
            nodes.push(ModelNode {
                name: n.name,
                parent: n.parent,
                primitives: n.primitives,
                local_transform,
            });
        }
        let mut skins = Vec::new();
        let mut last = 0;
        for s in h.skins {
            ensure!(
                s.first >= last && s.first <= vertices.len() && s.count <= vertices.len() - s.first,
                "invalid skin range"
            );
            last = s.first + s.count;
            let mut joints = Vec::new();
            for (name, values) in s.joints {
                let offset = glam::Affine3A::from_cols_array(&values);
                ensure!(offset.is_finite(), "non-finite joint");
                joints.push(Joint { name, offset });
            }
            let influences = stream::<Influence>(&mut data, s.count)?;
            for row in &influences {
                ensure!(
                    row.indices.iter().all(|&i| (i as usize) < joints.len())
                        && row.weights.iter().all(|w| w.is_finite() && *w >= 0.)
                        && (row.weights.iter().sum::<f32>() - 1.).abs() < 0.001,
                    "invalid cooked skin weights"
                );
            }
            skins.push(Skin {
                first: s.first,
                joints,
                influences,
            });
        }
        ensure!(data.is_empty(), "trailing mesh payload");
        Ok(Self {
            vertices,
            indices,
            materials,
            primitives,
            nodes,
            skins,
        })
    }
}
