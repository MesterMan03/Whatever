//! Dependencies of a loose glTF document live in the same mod's VFS.
//! No external path is ever passed to the glTF crate or host filesystem.
use super::{CpuMesh, model};
use crate::{
    cooking::Source,
    vfs::{Vfs, VfsPath},
};
use anyhow::{Context, Result, ensure};
use std::collections::BTreeMap;

fn decode_uri(value: &str) -> Result<String> {
    ensure!(
        value.len() <= 4096 && !value.contains(['?', '#']),
        "invalid glTF URI"
    );
    let mut decoded = Vec::with_capacity(value.len());
    let mut iter = value.bytes();
    while let Some(c) = iter.next() {
        if c == b'%' {
            let mut hex = || {
                iter.next()
                    .and_then(|b| char::from(b).to_digit(16))
                    .context("invalid URI escape")
            };
            let byte = (hex()? * 16 + hex()?) as u8;
            ensure!(!matches!(byte, b'/' | b'\\'), "encoded path separator");
            decoded.push(byte);
        } else {
            decoded.push(c);
        }
    }
    Ok(String::from_utf8(decoded)?)
}

pub(crate) fn relative(base: &VfsPath, uri: &str, image: bool) -> Result<VfsPath> {
    crate::packing::portable(&base.path)?;
    let path = decode_uri(uri)?;
    ensure!(
        !path.contains(['\\', ':']) && !path.starts_with('/'),
        "expected a relative glTF path"
    );
    let mut parts: Vec<_> = base.path.split('/').collect();
    parts.pop();
    for piece in path.split('/') {
        match piece {
            "." => (),
            ".." => {
                ensure!(parts.pop().is_some(), "glTF dependency leaves its mod");
            }
            _ => parts.push(piece),
        }
    }
    let path = parts.join("/");
    crate::packing::portable(&path)?;
    let extension = path
        .rsplit_once('.')
        .map(|(_, x)| x.to_ascii_lowercase())
        .unwrap_or_default();
    if image {
        ensure!(
            matches!(extension.as_str(), "png" | "jpg" | "jpeg"),
            "expected a PNG or JPEG base-colour image"
        );
    } else {
        ensure!(extension == "bin", "expected a .bin glTF buffer");
    }
    Ok(VfsPath {
        mod_id: base.mod_id.clone(),
        path,
    })
}

pub(super) fn cook(
    vfs: &dyn Vfs,
    path: &str,
    source: Source,
    scene: Option<&str>,
    optimize: bool,
) -> Result<CpuMesh> {
    let base = VfsPath::parse(path).context("expected a model URI")?;
    let mut ids = vec![source.id];
    let document = gltf::Gltf::from_slice(&source.read(vfs)?)?;
    let mut parts = BTreeMap::new();
    let mut bytes = 0u64;
    let mut add = |uri: &str, image: bool| -> Result<()> {
        if uri.starts_with("data:") {
            return Ok(());
        }
        let input =
            relative(&base, uri, image).with_context(|| format!("glTF dependency '{uri}'"))?;
        if parts.contains_key(uri) {
            return Ok(());
        }
        ensure!(parts.len() < 1024, "too many glTF dependencies");
        let source = Source::open(vfs, &input.as_string())?;
        let size = vfs.size(&input).unwrap_or(source.buffered_len() as u64);
        bytes = bytes.saturating_add(size);
        ensure!(bytes <= 256 << 20, "glTF dependencies exceed 256 MiB");
        parts.insert(uri.to_owned(), source);
        Ok(())
    };
    for buffer in document.buffers() {
        if let gltf::buffer::Source::Uri(uri) = buffer.source() {
            add(uri, false)?;
        }
    }
    for material in document.materials() {
        if let Some(texture) = material.pbr_metallic_roughness().base_color_texture()
            && let gltf::image::Source::Uri { uri, .. } = texture.texture().source().source()
        {
            add(uri, true)?;
        }
    }
    // The document itself pins the URI names. Stable order makes dependency
    // identity independent of host enumeration and the shape of the VFS mount.
    ids.extend(parts.values().map(|p| p.id));
    let build = || {
        let mut files = BTreeMap::new();
        for (uri, source) in parts {
            files.insert(uri, source.read(vfs)?);
        }
        let mut mesh = model::import(document, scene, &files)?;
        if optimize {
            mesh.optimize()?;
        }
        Ok(mesh)
    };
    if let Some(assets) = vfs.cooking() {
        assets
            .store
            .get(path, "mesh-gltf-v1", (scene, optimize), &ids, build)
    } else {
        build()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn relative_dependencies_stay_in_the_model_namespace() -> Result<()> {
        let base = VfsPath::parse("props://furniture/lamp.gltf").context("path")?;
        assert_eq!(
            relative(&base, "../paint/Green%20glass.png", true)?.as_string(),
            "props://paint/Green glass.png"
        );
        assert_eq!(
            relative(&base, "./data.bin", false)?.as_string(),
            "props://furniture/data.bin"
        );
        for bad in [
            "../../outside.png",
            "%2e%2e/../escape.png",
            "%2fother.png",
            "C:/other.png",
            "/outside.png",
            "https://host/x.png",
            "other://model.png",
            "x.png?cmd",
            "x.png#fragment",
            "%00.png",
            "a%zz.png",
            "a\\b.png",
            "../script.ts",
        ] {
            assert!(relative(&base, bad, true).is_err(), "{bad}");
        }
        assert!(relative(&base, "texture.png", false).is_err());
        Ok(())
    }
}
