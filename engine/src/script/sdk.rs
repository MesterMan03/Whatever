//! Public mod SDKs are source modules in the importing VM. No provider instance,
//! filesystem mount, or private source tree is shared with the consumer.
use crate::{
    mods::{Content, ModManifest, ModRegistry},
    packing::Files,
};
use anyhow::{Context, Result, ensure};
use std::{
    collections::{BTreeMap, BTreeSet},
    path::Path,
};

const VIRTUAL: &str = "__whatever_sdks__/";
use super::runtime::MOD_SOURCE_BYTES;

impl ModManifest {
    /// Validate the local publication even if a universal mod has no test game.
    pub fn validate_sdk(&self, root: &Path) -> Result<()> {
        read_sdk(self, root, None).map(|_| ())
    }
}

pub(crate) fn read_sdk(
    manifest: &ModManifest,
    root: &Path,
    packed: Option<&Files>,
) -> Result<Option<String>> {
    let Some(name) = manifest.script.as_ref().and_then(|s| s.sdk.as_deref()) else {
        return Ok(None);
    };
    let id = &manifest.meta.id;
    crate::packing::portable(name)
        .with_context(|| format!("{id}: invalid [script].sdk path '{name}'"))?;
    ensure!(
        name.ends_with(".ts")
            && !name.ends_with(".d.ts")
            && !name.split('/').any(|p| matches!(
                p,
                "node_modules"
                    | ".git"
                    | ".whatever"
                    | "assets"
                    | "changes"
                    | "logs"
                    | "__whatever_hooks__"
                    | "__whatever_sdks__"
            )),
        "{id}: [script].sdk must point to a TypeScript source file such as scripts/sdk.ts"
    );
    let size = match packed.and_then(|files| files.size(name)) {
        Some(n) => n,
        None => {
            ensure!(root.is_dir(), "{id}: SDK file missing from package: {name}");
            let path = crate::sandbox::resolve_contained(root, name)?;
            let info = std::fs::metadata(path)
                .with_context(|| format!("{id}: missing SDK file {name}"))?;
            ensure!(info.is_file(), "{id}: SDK must be a file: {name}");
            info.len()
        }
    };
    ensure!(
        size <= MOD_SOURCE_BYTES as u64,
        "{id}: SDK {name} exceeds 32 MiB"
    );
    let source = String::from_utf8(Content::new(root, packed).read(name)?)
        .with_context(|| format!("{id}: expected UTF-8 TypeScript in {name}"))?;
    Ok(Some(source))
}

impl ModRegistry {
    pub(crate) fn load_sdks(&mut self) -> Result<()> {
        let mut sdks = BTreeMap::new();
        let mut total = 0;
        for item in self.iter() {
            let m = &item.manifest;
            let id = &m.meta.id;
            let Some(mut text) =
                read_sdk(m, &item.root, self.packs.owners.get(id).map(AsRef::as_ref))?
            else {
                continue;
            };
            if let Some(name) = m.script.as_ref().and_then(|s| s.sdk.as_ref())
                && let Some(src) = self
                    .script_edits
                    .get(id)
                    .and_then(|edits| edits.sources.get(name))
            {
                text.clone_from(src);
            }
            ensure!(
                text.len() <= MOD_SOURCE_BYTES,
                "{id}: edited SDK exceeds 32 MiB"
            );
            total += text.len();
            ensure!(total <= MOD_SOURCE_BYTES, "Published SDKs exceed 32 MiB");
            sdks.insert(id.clone(), text);
        }
        self.sdks = sdks;
        Ok(())
    }

    /// The compiler consumes and removes this metadata. Include it and the exact
    /// SDK texts in both the desktop cache key and the console export cache key.
    pub(crate) fn link_sdks(
        &self,
        owner: &str,
        files: &mut BTreeMap<String, String>,
        hooks: bool,
    ) -> Result<bool> {
        ensure!(
            !files.keys().any(|name| name.starts_with(VIRTUAL)),
            "Reserved script source directory {VIRTUAL}"
        );
        let mut encrypted = false;
        let mut scopes = BTreeMap::new();
        let mut pending = BTreeSet::from([owner]);
        if hooks && let Some(edits) = self.script_edits.get(owner) {
            pending.extend(edits.hooks.iter().map(|(_, id, _)| id.as_str()));
        }
        let mut bytes = files.values().map(String::len).sum::<usize>();
        while let Some(id) = pending.pop_first() {
            if scopes.contains_key(id) {
                continue;
            }
            let m = self.get(id).context("missing SDK importer")?;
            let mut imports = Vec::new();
            for dep in m.dependencies.keys() {
                let Some(source) = self.sdks.get(dep) else {
                    continue;
                };
                imports.push(format!("@mods/{dep}"));
                let name = format!("{VIRTUAL}{dep}.ts");
                if !files.contains_key(&name) {
                    bytes += source.len();
                    ensure!(
                        files.len() < 10000 && bytes <= 32 * 1024 * 1024,
                        "{owner}: sources including imported SDKs exceed file/byte limits"
                    );
                    files.insert(name, source.clone());
                    pending.insert(dep.as_str());
                    encrypted |= self.packs.owners.get(dep).is_some_and(|p| p.encrypted());
                }
            }
            imports.sort();
            scopes.insert(id, imports);
        }
        let published = self
            .get(owner)
            .and_then(|m| m.script.as_ref()?.sdk.as_deref());
        if let Some(name) = published {
            ensure!(
                files.contains_key(name),
                "{owner}: SDK file '{name}' is outside the script source mount"
            );
        }
        if published.is_some() || scopes.values().any(|list| !list.is_empty()) {
            files.insert(
                format!("{VIRTUAL}imports.json"),
                serde_json::to_string(&serde_json::json!({"scopes":scopes,"published":published}))?,
            );
        }
        Ok(encrypted)
    }
}
