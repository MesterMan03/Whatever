use super::mesh::{CpuMesh, MeshMaterial, MeshPrimitive, ModelNode};
use super::scene::Vertex;
use anyhow::{Context, Result, ensure};
use base64::Engine as _;
use glam::{Mat3, Mat4, Vec3};
use gltf::{buffer, image::Source, mesh::Mode};
use std::collections::{HashMap, HashSet};

#[cfg(test)]
#[path = "model_tests.rs"]
mod tests;

/// Import the static scene into model space once. Empty nodes and primitive ranges
/// remain addressable even though the renderer can use a single pair of buffers.
pub(super) fn load(bytes: &[u8], scene_name: Option<&str>) -> Result<CpuMesh> {
    import(
        gltf::Gltf::from_slice(bytes)?,
        scene_name,
        &Default::default(),
    )
}

pub(super) fn import(
    gltf: gltf::Gltf,
    scene_name: Option<&str>,
    external: &std::collections::BTreeMap<String, Vec<u8>>,
) -> Result<CpuMesh> {
    let gltf::Gltf { document, mut blob } = gltf;
    let mut buffers = Vec::new();
    let mut bytes = 0usize;
    for buffer in document.buffers() {
        let data = match buffer.source() {
            buffer::Source::Uri(uri) if !uri.starts_with("data:") => {
                let src = external
                    .get(uri)
                    .with_context(|| format!("missing glTF buffer '{uri}'"))?;
                ensure!(
                    src.len() >= buffer.length(),
                    "buffer {} is too short",
                    buffer.index()
                );
                ensure!(
                    buffer.length() <= (256 << 20) - bytes,
                    "model buffers exceed 256 MiB"
                );
                buffer::Data(src[..buffer.length()].to_vec())
            }
            source => buffer::Data::from_source_and_blob(source, None, &mut blob)?,
        };
        ensure!(
            data.len() >= buffer.length(),
            "buffer {} is too short",
            buffer.index()
        );
        bytes = bytes.saturating_add(data.len());
        ensure!(bytes <= 256 << 20, "model buffers exceed 256 MiB");
        buffers.push(data);
    }
    for view in document.views() {
        let end = view
            .offset()
            .checked_add(view.length())
            .context("buffer view overflow")?;
        ensure!(
            end <= buffers[view.buffer().index()].len(),
            "buffer view {} exceeds its buffer",
            view.index()
        );
    }
    for a in document.accessors() {
        ensure!(a.count() > 0, "empty accessor {}", a.index());
        let check = |view: buffer::View, offset: usize, count: usize, size: usize| -> Result<()> {
            let stride = view.stride().unwrap_or(size);
            let end = count
                .checked_sub(1)
                .and_then(|n| n.checked_mul(stride))
                .and_then(|n| n.checked_add(offset))
                .and_then(|n| n.checked_add(size));
            ensure!(
                stride >= size && end.is_some_and(|end| end <= view.length()),
                "accessor {} exceeds buffer view {}",
                a.index(),
                view.index()
            );
            Ok(())
        };
        if let Some(view) = a.view() {
            check(view, a.offset(), a.count(), a.size())?;
        }
        if let Some(sparse) = a.sparse() {
            ensure!(
                sparse.count() <= a.count(),
                "invalid sparse accessor {}",
                a.index()
            );
            let i = sparse.indices();
            check(i.view(), i.offset(), sparse.count(), i.index_type().size())?;
            let v = sparse.values();
            check(v.view(), v.offset(), sparse.count(), a.size())?;
        }
    }

    let mut importer = Importer {
        external,
        buffers: &buffers,
        mesh: CpuMesh::default(),
        materials: HashMap::new(),
    };
    let selected = if let Some(name) = scene_name {
        let mut matches = document.scenes().filter(|s| s.name() == Some(name));
        let scene = matches
            .next()
            .with_context(|| format!("no scene named '{name}'"))?;
        ensure!(matches.next().is_none(), "ambiguous scene name '{name}'");
        Some(scene)
    } else {
        document
            .default_scene()
            .or_else(|| document.scenes().next())
    };
    let roots = if let Some(scene) = selected {
        scene.nodes().collect::<Vec<_>>()
    } else {
        let children: HashSet<_> = document
            .nodes()
            .flat_map(|n| n.children().map(|c| c.index()))
            .collect();
        document
            .nodes()
            .filter(|n| !children.contains(&n.index()))
            .collect()
    };
    let mut stack: Vec<_> = roots
        .into_iter()
        .rev()
        .map(|n| (n, None, Mat4::IDENTITY))
        .collect();
    let mut visited = HashSet::new();
    while let Some((node, parent, ancestor)) = stack.pop() {
        ensure!(
            visited.insert(node.index()),
            "repeated or cyclic glTF node {}",
            node.index()
        );
        let local = Mat4::from_cols_array_2d(&node.transform().matrix());
        let world = ancestor * local;
        ensure!(
            world.is_finite(),
            "non-finite transform on node {}",
            node.index()
        );
        let index = importer.mesh.nodes.len();
        let first = importer.mesh.primitives.len();
        let name = node
            .name()
            .map(str::to_owned)
            .unwrap_or_else(|| format!("Node {}", node.index()));
        if let Some(mesh) = node.mesh() {
            importer
                .geometry(mesh, world, node.skin())
                .with_context(|| format!("node {name}"))?;
        }
        importer.mesh.nodes.push(ModelNode {
            name,
            parent,
            local_transform: local,
            primitives: first..importer.mesh.primitives.len(),
        });
        let children: Vec<_> = node.children().collect();
        stack.extend(children.into_iter().rev().map(|n| (n, Some(index), world)));
    }
    // Older mesh-only documents have no scene nodes.
    if document.nodes().len() == 0 && document.scenes().len() == 0 {
        for mesh in document.meshes() {
            importer.geometry(mesh, Mat4::IDENTITY, None)?;
        }
    }
    ensure!(
        !importer.mesh.primitives.is_empty(),
        "selected scene has no triangle geometry"
    );
    Ok(importer.mesh)
}

struct Importer<'a> {
    external: &'a std::collections::BTreeMap<String, Vec<u8>>,
    buffers: &'a [buffer::Data],
    mesh: CpuMesh,
    materials: HashMap<Option<usize>, usize>,
}

impl Importer<'_> {
    fn geometry(&mut self, mesh: gltf::Mesh, world: Mat4, skin: Option<gltf::Skin>) -> Result<()> {
        for p in mesh.primitives() {
            if !matches!(
                p.mode(),
                Mode::Triangles | Mode::TriangleStrip | Mode::TriangleFan
            ) {
                tracing::warn!(
                    "skipping {:?} primitive {} in mesh {}",
                    p.mode(),
                    p.index(),
                    mesh.index()
                );
                continue;
            }
            self.primitive(&p, world, skin.as_ref())
                .with_context(|| format!("mesh {} primitive {}", mesh.index(), p.index()))?;
        }
        Ok(())
    }

    fn primitive(
        &mut self,
        p: &gltf::Primitive,
        world: Mat4,
        skin: Option<&gltf::Skin>,
    ) -> Result<()> {
        let material = self.material(p.material())?;
        let reader = p.reader(|b| self.buffers.get(b.index()).map(|b| b.0.as_slice()));
        let positions: Vec<_> = reader
            .read_positions()
            .context("missing POSITION")?
            .collect();
        let count = u32::try_from(positions.len()).context("too many positions")?;
        let normals = reader.read_normals().map(Iterator::collect::<Vec<_>>);
        ensure!(
            normals.as_ref().is_none_or(|v| v.len() == positions.len()),
            "NORMAL count differs from POSITION"
        );
        let texture = p.material().pbr_metallic_roughness().base_color_texture();
        let set = texture.as_ref().map_or(0, |t| t.tex_coord());
        let uv = reader
            .read_tex_coords(set)
            .map(|v| v.into_f32().collect::<Vec<_>>());
        ensure!(
            texture.is_none() || uv.is_some(),
            "base color texture requires TEXCOORD_{set}"
        );
        ensure!(
            uv.as_ref().is_none_or(|v| v.len() == positions.len()),
            "texture coordinate count differs from POSITION"
        );
        let original: Vec<u32> = match reader.read_indices() {
            Some(v) => v.into_u32().collect(),
            None => (0..count).collect(),
        };
        ensure!(
            original.len() >= 3 && original.iter().all(|i| *i < count),
            "invalid triangle index or vertex count"
        );
        let mut indices = match p.mode() {
            Mode::Triangles => {
                ensure!(original.len().is_multiple_of(3), "incomplete triangle");
                original
            }
            Mode::TriangleStrip => original
                .windows(3)
                .enumerate()
                .flat_map(|(i, w)| {
                    if i % 2 == 0 {
                        [w[0], w[1], w[2]]
                    } else {
                        [w[1], w[0], w[2]]
                    }
                })
                .collect(),
            Mode::TriangleFan => original[1..]
                .windows(2)
                .flat_map(|w| [original[0], w[0], w[1]])
                .collect(),
            _ => anyhow::bail!("expected triangle geometry"),
        };
        let basis = Mat3::from_mat4(world);
        let det = basis.determinant();
        if det < 0.0 {
            for tri in indices.as_chunks_mut::<3>().0 {
                tri.swap(1, 2);
            }
        }
        let normal_matrix = if det != 0.0 {
            basis.inverse().transpose()
        } else {
            Mat3::from_cols(
                basis.y_axis.cross(basis.z_axis),
                basis.z_axis.cross(basis.x_axis),
                basis.x_axis.cross(basis.y_axis),
            )
        };
        let colors = reader
            .read_colors(0)
            .map(|c| c.into_rgba_f32().collect::<Vec<_>>());
        ensure!(
            colors.as_ref().is_none_or(|v| v.len() == positions.len()),
            "COLOR_0 count differs from POSITION"
        );
        let vertex = |i: usize, normal: Vec3| Vertex {
            color: colors.as_ref().map_or([1.; 4], |v| v[i]),
            position: world.transform_point3(Vec3::from(positions[i])).into(),
            normal: normal.to_array(),
            tex_coords: uv.as_ref().map_or([0.0; 2], |v| v[i]),
        };
        let base = u32::try_from(self.mesh.vertices.len())?;
        let start = u32::try_from(self.mesh.indices.len())?;
        let end = start
            .checked_add(u32::try_from(indices.len())?)
            .context("model exceeds u32 indices")?;
        if let Some(skin) = skin {
            match super::skinning::Skin::read(
                skin,
                p,
                self.buffers,
                world,
                base as usize,
                positions.len(),
                normals.is_none().then_some(indices.as_slice()),
            ) {
                Ok(data) => self.mesh.skins.push(data),
                Err(e) => tracing::warn!(
                    "rendering unbound primitive {} in bind pose: {e}",
                    p.index()
                ),
            }
        }
        if let Some(normals) = normals {
            base.checked_add(count)
                .context("model exceeds u32 vertices")?;
            self.mesh.vertices.extend(
                normals
                    .into_iter()
                    .enumerate()
                    .map(|(i, n)| vertex(i, (normal_matrix * Vec3::from(n)).normalize_or_zero())),
            );
            self.mesh
                .indices
                .extend(indices.into_iter().map(|i| i + base));
        } else {
            let limit = base
                .checked_add(end - start)
                .context("model exceeds u32 vertices")?;
            for tri in indices.as_chunks::<3>().0 {
                let [a, b, c] = [tri[0], tri[1], tri[2]]
                    .map(|i| world.transform_point3(Vec3::from(positions[i as usize])));
                let n = (b - a).cross(c - a).normalize_or_zero();
                self.mesh
                    .vertices
                    .extend(tri.iter().map(|&i| vertex(i as usize, n)));
            }
            self.mesh.indices.extend(base..limit);
        }
        self.mesh.primitives.push(MeshPrimitive {
            indices: start..end,
            material,
        });
        Ok(())
    }

    fn material(&mut self, m: gltf::Material) -> Result<usize> {
        let key = m.index();
        if let Some(&i) = self.materials.get(&key) {
            return Ok(i);
        }
        let pbr = m.pbr_metallic_roughness();
        let mut wrap = [wgpu::AddressMode::Repeat; 2];
        let mut color = if let Some(info) = pbr.base_color_texture() {
            let texture = info.texture();
            let sampler = texture.sampler();
            wrap = [sampler.wrap_s(), sampler.wrap_t()].map(|w| match w {
                gltf::texture::WrappingMode::ClampToEdge => wgpu::AddressMode::ClampToEdge,
                gltf::texture::WrappingMode::Repeat => wgpu::AddressMode::Repeat,
                gltf::texture::WrappingMode::MirroredRepeat => wgpu::AddressMode::MirrorRepeat,
            });
            let source = texture.source();
            let embedded;
            let bytes = match source.source() {
                Source::View { view, .. } => {
                    &self.buffers[view.buffer().index()].0
                        [view.offset()..view.offset() + view.length()]
                }
                Source::Uri { uri, .. } if !uri.starts_with("data:") => self
                    .external
                    .get(uri)
                    .with_context(|| format!("missing glTF base-color image '{uri}'"))?
                    .as_slice(),
                Source::Uri { uri, .. } => {
                    let (header, data) = uri
                        .split_once(',')
                        .context("expected embedded base-color image")?;
                    ensure!(
                        header.starts_with("data:") && header.ends_with(";base64"),
                        "external image URI is unsupported"
                    );
                    embedded = base64::engine::general_purpose::STANDARD.decode(data)?;
                    embedded.as_slice()
                }
            };
            crate::cooking::Pixels::decode_image(bytes)
                .with_context(|| format!("decoding base-color image {}", source.index()))?
        } else {
            image::RgbaImage::from_pixel(1, 1, image::Rgba([255; 4]))
        };
        // The existing shader contract samples a single sRGB texture. Bake the linear
        // factor once per material so custom shaders get the same base color.
        let factor = pbr.base_color_factor();
        if factor != [1.0; 4] {
            let lut: [[u8; 256]; 3] = std::array::from_fn(|channel| {
                std::array::from_fn(|value| {
                    let srgb = value as f32 / 255.0;
                    let linear = if srgb <= 0.04045 {
                        srgb / 12.92
                    } else {
                        ((srgb + 0.055) / 1.055).powf(2.4)
                    };
                    let tinted = linear * factor[channel];
                    let encoded = if tinted <= 0.0031308 {
                        12.92 * tinted
                    } else {
                        1.055 * tinted.powf(1.0 / 2.4) - 0.055
                    };
                    (encoded * 255.0).round() as u8
                })
            });
            for px in color.pixels_mut() {
                for c in 0..3 {
                    px[c] = lut[c][usize::from(px[c])];
                }
                px[3] = (f32::from(px[3]) * factor[3]).round() as u8;
            }
        }
        let id = self.mesh.materials.len();
        self.mesh.materials.push(MeshMaterial {
            name: m.name().map(str::to_owned),
            color,
            double_sided: m.double_sided(),
            wrap,
        });
        self.materials.insert(key, id);
        Ok(id)
    }
}
