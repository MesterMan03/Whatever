use super::scene::Vertex;
use crate::{cooking::Source, vfs::Vfs};
use anyhow::Context;
use serde::Deserialize;

/// Geometry ready to upload to the GPU.
#[derive(Default)]
pub struct CpuMesh {
    pub vertices: Vec<Vertex>,
    pub indices: Vec<u32>,
    pub primitives: Vec<MeshPrimitive>,
    pub materials: Vec<MeshMaterial>,
    /// Preorder hierarchy of the selected scene, including empty attachment frames.
    pub nodes: Vec<ModelNode>,
    pub(super) skins: Vec<super::skinning::Skin>,
}

pub struct ModelNode {
    pub name: String,
    pub parent: Option<usize>,
    pub local_transform: glam::Mat4,
    pub primitives: std::ops::Range<usize>,
}

pub struct MeshPrimitive {
    pub indices: std::ops::Range<u32>,
    pub material: usize,
}

pub struct MeshMaterial {
    pub name: Option<String>,
    pub color: image::RgbaImage,
    pub double_sided: bool,
    pub wrap: [wgpu::AddressMode; 2],
}

pub(super) fn inline_vertices(data: &crate::ecs::MeshGeometry) -> Vec<Vertex> {
    data.vertices
        .iter()
        .map(|&[x, y, z, u, v, nx, ny, nz]| Vertex {
            position: [x, y, z],
            tex_coords: [u, v],
            normal: [nx, ny, nz],
            color: [1.; 4],
        })
        .collect()
}

impl CpuMesh {
    pub(super) fn inline(data: &crate::ecs::MeshGeometry) -> anyhow::Result<Self> {
        let mut mesh = Self::plain(inline_vertices(data), data.indices.clone())?;
        mesh.materials[0].double_sided = data.double_sided;
        Ok(mesh)
    }

    fn plain(vertices: Vec<Vertex>, indices: Vec<u32>) -> anyhow::Result<Self> {
        anyhow::ensure!(
            !indices.is_empty() && indices.len().is_multiple_of(3),
            "expected indexed triangles"
        );
        anyhow::ensure!(
            indices.iter().all(|&i| (i as usize) < vertices.len()),
            "index outside vertex array"
        );
        let count = u32::try_from(indices.len()).context("too many triangle indices")?;
        Ok(Self {
            vertices,
            indices,
            primitives: vec![MeshPrimitive {
                indices: 0..count,
                material: 0,
            }],
            materials: vec![MeshMaterial {
                name: None,
                color: image::RgbaImage::from_pixel(1, 1, image::Rgba([255; 4])),
                double_sided: false,
                wrap: [wgpu::AddressMode::ClampToEdge; 2],
            }],
            nodes: Vec::new(),
            skins: Vec::new(),
        })
    }
}

/// Load a mesh from the VFS, dispatching on file extension.
///
/// Supported formats:
/// - `.json`        — `{"vertices":[[x,y,z,u,v],...], "indices":[...]}`
/// - `.obj`         — Wavefront OBJ; materials are silently ignored
/// - GLB and glTF 2.0 scenes with triangle geometry, skin weights and base colors.
pub fn load_mesh_from_vfs(vfs: &dyn Vfs, path: &str) -> anyhow::Result<CpuMesh> {
    load_mesh_scene(vfs, path, None)
}

pub fn load_mesh_scene(vfs: &dyn Vfs, path: &str, scene: Option<&str>) -> anyhow::Result<CpuMesh> {
    import(vfs, path, scene, false)
}

/// Vertex fetch optimization is render-only. Physics, inspectors and scripts
/// always see the source mesh's original index and vertex numbering.
pub(crate) fn render_mesh(
    vfs: &dyn Vfs,
    path: &str,
    scene: Option<&str>,
) -> anyhow::Result<CpuMesh> {
    if let Some(mesh) = vfs.cooking().and_then(|a| a.ready_mesh(path, scene)) {
        return Ok(mesh);
    }
    let optimize = vfs
        .cooking()
        .and_then(|a| a.meshes.get(path))
        .copied()
        .unwrap_or(false);
    import(vfs, path, scene, optimize)
}

fn import(
    vfs: &dyn Vfs,
    path: &str,
    scene: Option<&str>,
    optimize: bool,
) -> anyhow::Result<CpuMesh> {
    let ext = path.rsplit('.').next().unwrap_or("").to_lowercase();
    anyhow::ensure!(
        scene.is_none() || matches!(ext.as_str(), "glb" | "gltf"),
        "scene selection requires a glTF asset"
    );
    anyhow::ensure!(
        matches!(ext.as_str(), "json" | "obj" | "glb" | "gltf"),
        "unsupported mesh format '.{ext}'; supported: .json, .obj, .glb, .gltf"
    );
    let source = Source::open(vfs, path)?;
    if ext == "gltf" {
        return super::model_inputs::cook(vfs, path, source, scene, optimize)
            .with_context(|| format!("importing model {path}"));
    }
    let id = source.id;
    let build = || {
        let data = source.read(vfs)?;
        let mut mesh = match ext.as_str() {
            "json" => parse_json(&data, path)?,
            "obj" => parse_obj(&data, path)?,
            _ => super::model::load(&data, scene)
                .with_context(|| format!("importing model {path}"))?,
        };
        if optimize {
            mesh.optimize()?;
        }
        Ok(mesh)
    };
    if let Some(assets) = vfs.cooking() {
        assets
            .store
            .get(path, "mesh-v1", (&ext, scene, optimize), &[id], build)
    } else {
        build()
    }
}

// --- JSON --------------------------------------------------------------------

#[derive(Deserialize)]
struct MeshJson {
    /// Each element is either `[x, y, z, u, v]` (5 floats, normal defaults to
    /// `[0, 0, 1]`) or `[x, y, z, u, v, nx, ny, nz]` (8 floats with explicit normal).
    vertices: Vec<Vec<f32>>,
    indices: Vec<u32>,
    #[serde(default, rename = "doubleSided")]
    double_sided: bool,
}

fn parse_json(bytes: &[u8], path: &str) -> anyhow::Result<CpuMesh> {
    let json: MeshJson =
        serde_json::from_slice(bytes).with_context(|| format!("parsing mesh JSON '{path}'"))?;
    let vertices = json
        .vertices
        .iter()
        .enumerate()
        .map(|(i, v)| {
            anyhow::ensure!(
                v.len() >= 5,
                "mesh JSON '{path}': vertex {i} has fewer than 5 elements"
            );
            let nx = v.get(5).copied().unwrap_or(0.0);
            let ny = v.get(6).copied().unwrap_or(0.0);
            let nz = v.get(7).copied().unwrap_or(1.0);
            Ok(Vertex {
                color: [1.; 4],
                position: [v[0], v[1], v[2]],
                tex_coords: [v[3], v[4]],
                normal: [nx, ny, nz],
            })
        })
        .collect::<anyhow::Result<Vec<_>>>()?;
    let mut mesh = CpuMesh::plain(vertices, json.indices)?;
    mesh.materials[0].double_sided = json.double_sided;
    Ok(mesh)
}

// --- OBJ ---------------------------------------------------------------------

fn parse_obj(bytes: &[u8], path: &str) -> anyhow::Result<CpuMesh> {
    let cursor = std::io::Cursor::new(bytes);
    let load_options = tobj::LoadOptions {
        triangulate: true,
        single_index: true,
        ..Default::default()
    };
    let (models, _materials) =
        tobj::load_obj_buf(&mut std::io::BufReader::new(cursor), &load_options, |_| {
            Err(tobj::LoadError::OpenFileFailed)
        })
        .with_context(|| format!("parsing OBJ '{path}'"))?;

    let mut vertices: Vec<Vertex> = Vec::new();
    let mut indices: Vec<u32> = Vec::new();
    let mut index_offset: u32 = 0;

    for model in &models {
        let mesh = &model.mesh;
        let vert_count = mesh.positions.len() / 3;
        for i in 0..vert_count {
            let u = if mesh.texcoords.is_empty() {
                0.0
            } else {
                mesh.texcoords[i * 2]
            };
            // OBJ UV origin is bottom-left; flip V to match our top-left convention.
            let v = if mesh.texcoords.is_empty() {
                0.0
            } else {
                1.0 - mesh.texcoords[i * 2 + 1]
            };
            let nx = if mesh.normals.is_empty() {
                0.0
            } else {
                mesh.normals[i * 3]
            };
            let ny = if mesh.normals.is_empty() {
                0.0
            } else {
                mesh.normals[i * 3 + 1]
            };
            let nz = if mesh.normals.is_empty() {
                1.0
            } else {
                mesh.normals[i * 3 + 2]
            };
            vertices.push(Vertex {
                color: [1.; 4],
                position: [
                    mesh.positions[i * 3],
                    mesh.positions[i * 3 + 1],
                    mesh.positions[i * 3 + 2],
                ],
                tex_coords: [u, v],
                normal: [nx, ny, nz],
            });
        }
        for &idx in &mesh.indices {
            indices.push(
                index_offset
                    .checked_add(idx)
                    .context("OBJ index sum exceeds u32")?,
            );
        }
        index_offset = index_offset
            .checked_add(u32::try_from(vert_count).context("OBJ vertex count exceeds u32")?)
            .context("OBJ vertex count sum exceeds u32")?;
    }

    anyhow::ensure!(!vertices.is_empty(), "OBJ '{path}' contains no geometry");
    CpuMesh::plain(vertices, indices)
}

#[cfg(test)]
mod inline_tests {
    use super::*;
    use crate::ecs::MeshRenderer;
    use serde_json::json;

    #[test]
    fn json_round_trip_preserves_two_sided_geometry() -> anyhow::Result<()> {
        let geometry = crate::ecs::MeshGeometry {
            vertices: vec![
                [0., 0., 0., 0., 0., 0., 1., 0.],
                [0., 0., 1., 0., 1., 0., 1., 0.],
                [1., 0., 0., 1., 0., 0., 1., 0.],
            ],
            indices: vec![0, 1, 2],
            double_sided: true,
        };
        let mesh = parse_json(&serde_json::to_vec(&geometry)?, "sheet.json")?;
        assert!(mesh.materials[0].double_sided);
        assert_eq!(mesh.indices, geometry.indices);
        let old = json!({"vertices": geometry.vertices, "indices": geometry.indices});
        assert!(!parse_json(&serde_json::to_vec(&old)?, "old.json")?.materials[0].double_sided);
        Ok(())
    }

    #[test]
    fn indexed_surface_is_validated_and_keeps_its_winding() -> anyhow::Result<()> {
        let mut row = json!({"shader":"test://sheet.wgsl","geometry":{
            "vertices":[[0,0,0,0,0,0,1,0],[0,0,1,0,1,0,1,0],[1,0,0,1,0,0,1,0]],
            "indices":[0,1,2], "doubleSided":true,
        }});
        let m: MeshRenderer = serde_json::from_value(row.clone())?;
        let geometry = m.geometry.context("missing inline data")?;
        let cpu = CpuMesh::inline(&geometry)?;
        assert_eq!(cpu.vertices[1].position, [0., 0., 1.]);
        assert_eq!(cpu.vertices[1].tex_coords, [0., 1.]);
        assert_eq!(cpu.vertices[1].normal, [0., 1., 0.]);
        assert_eq!(cpu.indices, [0, 1, 2]);
        assert!(cpu.materials[0].double_sided);
        for invalid in [
            json!([]),
            json!([0, 1]),
            json!([1, 2, 3]),
            json!([-1, 0, 1]),
        ] {
            row["geometry"]["indices"] = invalid;
            assert!(serde_json::from_value::<MeshRenderer>(row.clone()).is_err());
        }
        Ok(())
    }
}
