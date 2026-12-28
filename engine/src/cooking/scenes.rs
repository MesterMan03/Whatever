//! Parse selected scenes and check their native asset bindings before a
//! synchronous script can ask for them. The world and entity IDs stay live.
use super::Assets;
use crate::{
    mods::ModRegistry,
    runtime::StartupProgress,
    scene::{SceneDocument, SceneEntity},
    vfs::{Vfs, VfsPath},
};
use anyhow::{Context, Result};
use std::collections::BTreeMap;

// Estimate resident memory, including parsed JSON values and tree nodes.
// Budget independently from transient upload data since a level can be reloaded.
fn resident(entities: &[SceneEntity]) -> usize {
    fn payload(v: &serde_json::Value) -> usize {
        match v {
            serde_json::Value::Object(m) => m
                .iter()
                .map(|(key, value)| 128 + key.capacity() + payload(value))
                .sum(),
            serde_json::Value::Array(a) => {
                a.capacity() * size_of::<serde_json::Value>() + a.iter().map(payload).sum::<usize>()
            }
            serde_json::Value::String(s) => s.capacity(),
            _ => 0,
        }
    }
    entities
        .iter()
        .map(|e| {
            2 * size_of::<SceneEntity>()
                + e.name.capacity()
                + e.script_id.as_ref().map_or(0, String::capacity)
                + e.tags
                    .iter()
                    .map(|s| size_of::<String>() + s.capacity())
                    .sum::<usize>()
                + e.components
                    .iter()
                    .map(|(key, value)| 128 + key.capacity() + payload(value))
                    .sum::<usize>()
                + resident(&e.children)
        })
        .sum()
}

impl Assets {
    pub(crate) fn prepared_scene(&self, uri: &str) -> Option<&SceneDocument> {
        self.documents.get()?.get(uri)
    }

    pub(super) fn prepare_scenes(
        &self,
        registry: &ModRegistry,
        vfs: &dyn Vfs,
        progress: Option<&StartupProgress>,
    ) -> Result<()> {
        if self.preload_scenes.is_empty() {
            return Ok(());
        }
        let mut remaining = if cfg!(any(
            target_arch = "wasm32",
            target_os = "android",
            target_os = "ios",
            target_vendor = "uwp"
        )) {
            24 << 20
        } else {
            64 << 20
        };
        let mut documents = BTreeMap::new();
        for (i, uri) in self.preload_scenes.iter().enumerate() {
            if let Some(progress) = progress {
                progress.task(
                    "Preparing scenes",
                    uri,
                    Some((i + 1, self.preload_scenes.len())),
                );
            }
            let path = VfsPath::parse(uri).context("invalid preload scene")?;
            let owner = registry.get(&path.mod_id).context("missing scene owner")?;
            let load = || -> Result<SceneDocument> {
                let document = SceneDocument::parse(&vfs.read(&path)?)?;
                crate::scene::validate_references(&document, owner, vfs, &Default::default())?;
                Ok(document)
            };
            let document = load().with_context(|| format!("preparing scene {uri}"))?;
            let size = resident(&document.entities);
            if size > remaining {
                tracing::warn!(%uri,size,"scene exceeds preload budget, deferring to first use");
                continue;
            }
            remaining -= size;
            tracing::debug!(%uri,size,"prepared scene");
            documents.insert(uri.clone(), document);
        }
        let _ = self.documents.set(documents);
        Ok(())
    }
}
