//! Full offline cooks include named selections and JSON meshes used in documents.
//! Startup stays lazy and never walks unloaded scenes or prefabs.
use super::{Assets, Material};
use crate::{
    mods::ModRegistry,
    renderer::CpuMesh,
    scene::{PrefabDocument, SceneDocument, SceneEntity, validate_references},
    vfs::{Vfs, VfsPath},
};
use anyhow::{Context, Result};
use std::collections::BTreeMap;

type Selection = (String, Option<String>);

#[derive(Default)]
pub(super) struct Usage {
    // Record one diagnostic location per model, scene selection and material.
    pub meshes: BTreeMap<Selection, BTreeMap<String, String>>,
}

impl Usage {
    pub fn collect(registry: &ModRegistry, vfs: &dyn Vfs) -> Result<Self> {
        let mut usage = Self::default();
        for item in registry.iter() {
            let id = &item.manifest.meta.id;
            let mut paths = vfs.list(id, "")?;
            paths.sort_unstable();
            paths.dedup();
            for path in paths {
                if !(path.starts_with("scenes/") && path.ends_with(".wscene")
                    || path.ends_with(".wprefab"))
                    || path
                        .split('/')
                        .any(|p| matches!(p, ".git" | ".whatever" | "node_modules"))
                {
                    continue;
                }
                let location = VfsPath {
                    mod_id: id.clone(),
                    path,
                };
                let read = || -> Result<SceneDocument> {
                    let source = vfs.read(&location)?;
                    let doc = if location.path.ends_with(".wprefab") {
                        PrefabDocument::parse(&source)?.scene()
                    } else {
                        SceneDocument::parse(&source)?
                    };
                    validate_references(&doc, &item.manifest, vfs, &Default::default())?;
                    Ok(doc)
                };
                let doc = read().with_context(|| location.as_string())?;
                usage.walk(&doc.entities, &location.as_string());
            }
        }
        Ok(usage)
    }

    fn walk(&mut self, entities: &[SceneEntity], location: &str) {
        for entity in entities {
            if let Some(data) = entity.components.get("core:mesh_renderer")
                && data["geometry"].is_null()
                && let Some(path) = data["mesh"].as_str().filter(|s| !s.is_empty())
            {
                let select = data["scene"].as_str().map(str::to_owned);
                let use_sites = self.meshes.entry((path.to_owned(), select)).or_default();
                if let Some(uri) = data["texture"]
                    .as_str()
                    .filter(|s| s.to_ascii_lowercase().ends_with(".wmat"))
                {
                    use_sites.entry(uri.to_owned()).or_insert_with(|| {
                        format!(
                            "{location} entity '{}'",
                            entity.script_id.as_deref().unwrap_or(&entity.name)
                        )
                    });
                }
            }
            self.walk(&entity.children, location);
        }
    }

    pub fn validate(
        &self,
        assets: &Assets,
        uri: &str,
        scene: Option<&str>,
        mesh: &CpuMesh,
    ) -> Result<()> {
        if self.meshes.is_empty() {
            return Ok(());
        }
        let Some(sites) = self.meshes.get(&(uri.to_owned(), scene.map(str::to_owned))) else {
            return Ok(());
        };
        for (material, location) in sites {
            let mat = assets
                .materials
                .get(material)
                .with_context(|| format!("{location}: unresolved {material}"))?;
            if mat.layer_channel.is_none() {
                continue;
            }
            for slot in mesh.materials.iter().filter_map(|m| m.name.as_deref()) {
                mat.layer(slot).with_context(|| {
                    format!("{location} uses {material} with model {uri} scene {scene:?}")
                })?;
            }
        }
        Ok(())
    }
}

impl Material {
    pub(crate) fn layer(&self, name: &str) -> Result<usize> {
        self.layers
            .iter()
            .position(|l| l.name == name)
            .with_context(|| format!("no material layer for glTF slot '{name}'"))
    }
}
