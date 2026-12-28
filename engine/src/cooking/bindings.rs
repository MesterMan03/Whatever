//! One material contract for project validation and for dynamic script changes.
use super::Material;
use crate::vfs::Vfs;
use anyhow::{Result, ensure};

fn marked(src: &[u8], tag: &[u8]) -> bool {
    src.split(|c| *c == b'\n')
        .take(8)
        .any(|line| line.trim_ascii() == tag)
}

pub(crate) fn uses_array(src: &[u8]) -> bool {
    marked(src, b"// whatever:materials")
}
pub(crate) fn uses_atlas(src: &[u8]) -> bool {
    marked(src, b"// whatever:sprite-atlas")
}

pub(crate) fn resolve_material<'a>(
    vfs: &'a dyn Vfs,
    path: Option<&str>,
    shader: &str,
    array_shader: bool,
) -> Result<Option<&'a Material>> {
    let mat = path.and_then(|uri| vfs.cooking()?.materials.get(uri));
    ensure!(
        !path.is_some_and(|uri| uri.to_ascii_lowercase().ends_with(".wmat")) || mat.is_some(),
        "unresolved material {path:?}"
    );
    if let Some(material) = mat {
        ensure!(
            material.shader.as_deref().is_none_or(|s| s == shader),
            "material requires shader {:?}",
            material.shader
        );
    }
    ensure!(
        array_shader == mat.is_some_and(Material::array),
        "shader '{shader}' and material {path:?} disagree on // whatever:materials"
    );
    Ok(mat)
}

pub(crate) fn validate_sprite(
    vfs: &dyn Vfs,
    path: Option<&str>,
    shader: &str,
    array_shader: bool,
) -> Result<()> {
    ensure!(
        !array_shader,
        "array materials are only supported on meshes"
    );
    let mat = resolve_material(vfs, path, shader, false)?;
    ensure!(
        mat.is_none_or(|m| m.slots.is_empty()),
        "sprite materials require a single texture or grid"
    );
    Ok(())
}
