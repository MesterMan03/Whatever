//! CPU-side model queries share the exact scene selection and node transforms of drawables.
use super::{CpuMesh, load_mesh_scene};
use crate::vfs::{Vfs, VfsPath};
use anyhow::{Context, Result, ensure};
use rapier3d::prelude::{SharedShape, Vector};
use serde::Serialize;
use std::collections::HashMap;

// Keep script replies small and avoid running an unbounded hull builder on art assets.
const MAX_TRIANGLES: usize = 4096;
const MAX_POSITIONS: usize = 4096;
const MAX_HULL_INPUT: usize = 1024;
const MAX_HULL_OUTPUT: usize = 256;

fn validated(path: &str) -> Result<VfsPath> {
    let v = VfsPath::parse(path).context("expected a mod://path mesh asset")?;
    ensure!(
        !v.mod_id.is_empty()
            && !v.path.contains(['\\', ':', '\0'])
            && v.path.split('/').all(|s| !matches!(s, "" | "." | "..")),
        "invalid mesh asset path"
    );
    Ok(v)
}

pub(crate) fn list(vfs: &dyn Vfs, owner: &str, prefix: &str) -> Result<Vec<String>> {
    let v = validated(prefix.trim_end_matches('/'))?;
    ensure!(v.mod_id == owner, "asset listing requires your own mod");
    let root = format!("{}/", v.path);
    let mut result = Vec::new();
    let mut total = 0;
    for entry in vfs.list(owner, &v.path)? {
        if entry.starts_with(&root)
            && entry.rsplit_once('.').is_some_and(|(_, ext)| {
                matches!(
                    ext.to_ascii_lowercase().as_str(),
                    "glb" | "gltf" | "obj" | "json"
                )
            })
        {
            let path = format!("{owner}://{entry}");
            if validated(&path).is_err() {
                continue;
            }
            total += path.len();
            ensure!(
                result.len() < 4096 && total <= 512 * 1024,
                "mesh listing too large, choose a subfolder"
            );
            result.push(path);
        }
    }
    result.sort_unstable();
    result.dedup();
    Ok(result)
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct MeshInfo {
    min: [f32; 3],
    max: [f32; 3],
    vertex_count: usize,
    triangle_count: usize,
    material_count: usize,
    #[serde(skip_serializing_if = "Option::is_none")]
    geometry: Option<Geometry>,
    #[serde(skip_serializing_if = "Option::is_none")]
    hull: Option<Vec<[f32; 3]>>,
}

#[derive(Serialize)]
struct Geometry {
    vertices: Vec<[f32; 3]>,
    indices: Vec<[u32; 3]>,
}

pub(crate) fn inspect(
    vfs: &dyn Vfs,
    path: &str,
    scene: Option<&str>,
    collision: bool,
) -> Result<MeshInfo> {
    validated(path)?;
    describe(&load_mesh_scene(vfs, path, scene)?, collision)
}

fn describe(mesh: &CpuMesh, collision: bool) -> Result<MeshInfo> {
    ensure!(
        !mesh.indices.is_empty() && mesh.indices.len().is_multiple_of(3),
        "expected mesh triangles"
    );
    let mut min = Vector::splat(f32::INFINITY);
    let mut max = -min;
    for &index in &mesh.indices {
        let v = mesh
            .vertices
            .get(index as usize)
            .context("invalid mesh index")?;
        let p = Vector::from_array(v.position);
        ensure!(p.is_finite(), "non-finite mesh");
        min = min.min(p);
        max = max.max(p);
    }
    let extent = max - min;
    let size = extent.max_element();
    ensure!(size.is_finite() && size > 0., "mesh has invalid bounds");
    let triangle_count = mesh.indices.len() / 3;
    let geometry = if collision && triangle_count <= MAX_TRIANGLES {
        extract(mesh, min, size)
    } else {
        None
    };
    let hull = geometry.as_ref().and_then(|g| convex(g, min, size));
    Ok(MeshInfo {
        min: min.to_array(),
        max: max.to_array(),
        vertex_count: mesh.vertices.len(),
        triangle_count,
        material_count: mesh.materials.len(),
        geometry,
        hull,
    })
}

fn extract(mesh: &CpuMesh, min: Vector, size: f32) -> Option<Geometry> {
    // Welding UV seams gives neighboring triangles shared edges without moving positions.
    let mut ids = HashMap::new();
    let mut vertices = Vec::new();
    let mut indices = Vec::new();
    for face in mesh.indices.chunks_exact(3) {
        let xyz = [face[0], face[1], face[2]].map(|i| mesh.vertices[i as usize].position);
        let [a, b, c] = xyz.map(|p| (Vector::from_array(p) - min) / size);
        if (b - a).cross(c - a).length_squared() <= 1e-20 {
            continue;
        }
        let tri = xyz.map(|p| {
            let key = p.map(|x| if x == 0. { 0 } else { x.to_bits() });
            *ids.entry(key).or_insert_with(|| {
                vertices.push(p);
                (vertices.len() - 1) as u32
            })
        });
        if vertices.len() > MAX_POSITIONS {
            return None;
        }
        indices.push(tri);
    }
    (!indices.is_empty()).then_some(Geometry { vertices, indices })
}

fn convex(geometry: &Geometry, min: Vector, size: f32) -> Option<Vec<[f32; 3]>> {
    if !(4..=MAX_HULL_INPUT).contains(&geometry.vertices.len()) {
        return None;
    }
    let points: Vec<_> = geometry
        .vertices
        .iter()
        .map(|&p| (Vector::from_array(p) - min) / size)
        .collect();
    // Reject flat clouds before asking for a solid. Parry can construct a two-sided
    // polygon for a coplanar input, which would have no useful dynamic mass.
    let a = points[0];
    let b = points
        .iter()
        .max_by(|b, c| b.distance_squared(a).total_cmp(&c.distance_squared(a)))?;
    let normal = points
        .iter()
        .map(|p| (*b - a).cross(*p - a))
        .max_by(|b, c| b.length_squared().total_cmp(&c.length_squared()))?
        .try_normalize()?;
    if points.iter().all(|p| normal.dot(*p - a).abs() < 1e-5) {
        return None;
    }
    let shape = SharedShape::convex_hull(&points)?;
    let hull = shape.as_convex_polyhedron()?.points();
    if !(4..=MAX_HULL_OUTPUT).contains(&hull.len()) {
        return None;
    }
    Some(hull.iter().map(|&p| (p * size + min).to_array()).collect())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::renderer::Vertex;
    use crate::vfs::VfsError;
    struct Assets;
    impl Vfs for Assets {
        fn read(&self, path: &VfsPath) -> Result<Vec<u8>, VfsError> {
            Err(VfsError::NotFound(path.as_string()))
        }
        fn exists(&self, _: &VfsPath) -> bool {
            false
        }
        fn list(&self, _: &str, _: &str) -> Result<Vec<String>, VfsError> {
            Ok([
                "art/z.obj",
                "art/a/A.GLB",
                "art/b.png",
                "artist/x.glb",
                "art/z.obj",
                "art/../escape.glb",
            ]
            .map(str::to_owned)
            .to_vec())
        }
    }

    #[test]
    fn list_is_scoped_and_stable() -> Result<()> {
        assert_eq!(
            list(&Assets, "toy", "toy://art/")?,
            ["toy://art/a/A.GLB", "toy://art/z.obj"]
        );
        assert!(list(&Assets, "other", "toy://art").is_err());
        assert!(list(&Assets, "toy", "toy://../art").is_err());
        Ok(())
    }

    fn sample() -> CpuMesh {
        let mut mesh = CpuMesh::default();
        for position in [
            [2., 0., 0.],
            [3., 0., 0.],
            [2., 1., 0.],
            [2., 0., 1.],
            [2., -0., 0.],
            [99.; 3],
        ] {
            mesh.vertices.push(Vertex {
                position,
                normal: [0., 0., 1.],
                tex_coords: [0.; 2],
                color: [1.; 4],
            });
        }
        mesh.indices = vec![0, 2, 1, 4, 1, 3, 0, 3, 2, 1, 2, 3, 0, 4, 0];
        mesh
    }

    #[test]
    fn indexed_bounds_include_neither_seams_nor_unused_vertices() -> Result<()> {
        let mesh = sample();
        assert!(describe(&mesh, false)?.geometry.is_none());
        let info = describe(&mesh, true)?;
        assert_eq!(info.min, [2., 0., 0.]);
        assert_eq!(info.max, [3., 1., 1.]);
        assert_eq!(info.triangle_count, 5);
        let geometry = info.geometry.context("geometry")?;
        assert_eq!(geometry.vertices.len(), 4);
        assert_eq!(geometry.indices.len(), 4);
        assert_eq!(info.hull.context("hull")?.len(), 4);
        Ok(())
    }

    #[test]
    fn flat_or_dense_meshes_fall_back_without_breaking_bounds() -> Result<()> {
        let mut mesh = sample();
        mesh.vertices[3].position = [3., 1., 0.];
        let flat = describe(&mesh, true)?;
        assert!(flat.geometry.is_some() && flat.hull.is_none());
        mesh.indices = [0, 1, 2].repeat(MAX_TRIANGLES + 1);
        let dense = describe(&mesh, true)?;
        assert_eq!(dense.max, [3., 1., 0.]);
        assert!(dense.geometry.is_none() && dense.hull.is_none());
        mesh.indices[1] = 900;
        assert!(describe(&mesh, true).is_err());
        mesh.indices[1] = 1;
        mesh.vertices[0].position = [f32::NAN; 3];
        assert!(describe(&mesh, true).is_err());
        Ok(())
    }
}
