use crate::mods::ModRegistry;
use anyhow::{Context, ensure};
use std::{
    collections::{BTreeMap, BTreeSet},
    path::{Path, PathBuf},
};

pub fn installed_sdk() -> anyhow::Result<PathBuf> {
    let distribution = super::installation::distribution_root()?;
    let mut candidates = distribution
        .as_ref()
        .map(|root| root.join("sdk/index.d.ts"))
        .into_iter()
        .collect::<Vec<_>>();
    if distribution.is_none()
        && let Some(source) = super::installation::development_resource("runtime/dist/index.d.ts")
    {
        candidates.push(source);
    }
    let sdk = candidates
        .into_iter()
        .find(|path| path.is_file())
        .context("SDK missing: use a complete editor distribution or rebuild the runtime SDK")?;
    if let Some(root) = sdk.parent().and_then(Path::parent) {
        let distribution = root.join("distribution.json");
        if distribution.is_file() {
            let info: serde_json::Value = serde_json::from_slice(&std::fs::read(distribution)?)?;
            ensure!(
                info["version"].as_str() == Some(env!("CARGO_PKG_VERSION")),
                "The installed SDK version does not match this editor; use the complete matching distribution"
            );
        }
    }
    Ok(sdk)
}

/// The engine declarations stay in the editor. Only public, user-authored SDK
/// modules are materialized in a workspace for the TypeScript language service.
pub fn bind_sdk(directory: &Path) -> anyhow::Result<()> {
    bind(directory, &BTreeSet::new(), &BTreeMap::new())
}

fn write_changed(path: &Path, bytes: &[u8]) -> anyhow::Result<()> {
    if std::fs::read(path).is_ok_and(|content| content == bytes) {
        return Ok(());
    }
    std::fs::create_dir_all(path.parent().context("binding directory")?)?;
    Ok(crate::sandbox::atomic_write(path, bytes)?)
}

struct PublicModule {
    source: String,
    declarations: bool,
    dependencies: Vec<String>,
}

fn bind(
    directory: &Path,
    direct: &BTreeSet<String>,
    modules: &BTreeMap<String, PublicModule>,
) -> anyhow::Result<()> {
    let sdk = installed_sdk()?.canonicalize()?;
    ensure!(sdk.is_file(), "SDK declarations are missing");
    let local = crate::sandbox::resolve_contained(directory, ".whatever")?;
    std::fs::create_dir_all(&local)?;
    let mut paths = serde_json::json!({"@whatever-engine/api":[super::portable_path(&sdk).to_string_lossy()],"@game/*":["./targets/*"]});
    // Resolve imports inside a public SDK through its own module directory.
    // A consumer gets path aliases only for its direct dependencies.
    let mut pending = direct.clone();
    let mut seen = BTreeSet::new();
    while let Some(id) = pending.pop_first() {
        let Some(module) = modules.get(&id) else {
            continue;
        };
        if !seen.insert(id.clone()) {
            continue;
        }
        let extension = if module.declarations { "d.ts" } else { "ts" };
        let name = format!("sdks/node_modules/@mods/{id}/index.{extension}");
        crate::packing::portable(&name)?;
        let output = crate::sandbox::resolve_contained(directory, &format!(".whatever/{name}"))?;
        write_changed(&output, module.source.as_bytes())?;
        if direct.contains(&id) {
            paths[format!("@mods/{id}")] = serde_json::json!([format!("./{name}")]);
        }
        pending.extend(module.dependencies.iter().cloned());
    }
    let mut binding = serde_json::json!({"compilerOptions":{"paths":paths}});
    // Mixins resolve ./helpers.ts beside the *target* script at runtime.
    // Pair their authoring directory with the generated declaration tree.
    let mixins = crate::sandbox::resolve_contained(directory, "changes/mixin")?;
    if mixins.is_dir() {
        let mut roots = BTreeSet::new();
        for item in std::fs::read_dir(mixins)? {
            let item = item?;
            let id = item.file_name().to_string_lossy().to_string();
            if item.file_type()?.is_dir() && crate::sandbox::valid_storage_id(&id) {
                roots.insert(format!("../changes/mixin/{id}"));
                roots.insert(format!("./targets/{id}"));
            }
        }
        if !roots.is_empty() {
            binding["compilerOptions"]["rootDirs"] = serde_json::json!(roots);
        }
    }
    write_changed(
        &crate::sandbox::resolve_contained(directory, ".whatever/tsconfig.sdk.json")?,
        &serde_json::to_vec_pretty(&binding)?,
    )?;
    let ignore = crate::sandbox::resolve_contained(directory, ".gitignore")?;
    let mut text = std::fs::read_to_string(&ignore).unwrap_or_default();
    if !text.lines().any(|line| line.trim() == ".whatever/") {
        if !text.is_empty() && !text.ends_with('\n') {
            text.push('\n');
        }
        text.push_str(".whatever/\n");
        std::fs::write(ignore, text)?;
    }
    Ok(())
}

fn collect(
    modules: &mut BTreeMap<String, PublicModule>,
    registry: &ModRegistry,
) -> anyhow::Result<()> {
    for (id, source) in &registry.sdks {
        if modules.contains_key(id) {
            continue;
        }
        let manifest = registry.get(id).context("SDK manifest")?;
        let declarations = registry.packs.owners.get(id).is_some_and(|p| p.encrypted());
        let source = if declarations {
            // Protected packs only publish type information to tooling.
            let path = manifest
                .script
                .as_ref()
                .and_then(|s| s.sdk.as_ref())
                .context("SDK path")?;
            let mut files = BTreeMap::from([(path.clone(), source.clone())]);
            registry.link_sdks(id, &mut files, false)?;
            let mut declarations =
                crate::script::EmbeddedRuntime::bundled()?.declarations(id, &files)?;
            declarations
                .remove(&format!(
                    "{}.d.ts",
                    path.strip_suffix(".ts").context("SDK type")?
                ))
                .context("missing public SDK declarations")?
        } else {
            source.clone()
        };
        modules.insert(
            id.clone(),
            PublicModule {
                source,
                declarations,
                dependencies: manifest.dependencies.keys().cloned().collect(),
            },
        );
    }
    Ok(())
}

impl super::Project {
    /// Refresh exact @mods aliases for both game-wide and per-mod tsconfigs.
    pub fn bind_sdks(&self) -> anyhow::Result<()> {
        let manifests = self.manifests()?;
        let mut modules = BTreeMap::new();
        if manifests
            .iter()
            .any(|(_, m)| m.script.as_ref().is_some_and(|s| s.sdk.is_some()))
        {
            for mode in self.modes()? {
                collect(&mut modules, &self.registry(mode)?.0)?;
            }
        }
        let mut all = BTreeSet::new();
        for (root, m) in manifests {
            let deps: BTreeSet<_> = m.dependencies.into_keys().collect();
            if root.join("tsconfig.json").is_file() {
                bind(&root, &deps, &modules)?;
            }
            all.extend(deps);
        }
        bind(self.path.parent().context("project root")?, &all, &modules)
    }

    pub fn bind_mod_sdks(&self, root: &Path) -> anyhow::Result<()> {
        let manifest: crate::mods::ModManifest =
            toml::from_str(&std::fs::read_to_string(root.join("mod.toml"))?)?;
        let mut modules = BTreeMap::new();
        for mode in self
            .modes()?
            .into_iter()
            .filter(|mode| manifest.meta.sides.contains(mode))
        {
            collect(&mut modules, &self.registry_with_mod(mode, Some(root))?.0)?;
        }
        bind(root, &manifest.dependencies.into_keys().collect(), &modules)
    }
}

pub fn configure_types(directory: &Path) -> anyhow::Result<()> {
    bind_sdk(directory)?;
    let config = serde_json::json!({"extends":"./.whatever/tsconfig.sdk.json", "compilerOptions":{
        "target":"ESNext","module":"ESNext","moduleResolution":"bundler","strict":true,"noEmit":true,"skipLibCheck":true,
        "allowImportingTsExtensions":true,"allowJs":true,"resolveJsonModule":true},"include":["scripts/**/*","libraries/**/*","changes/mixin/**/*","mods/**/*"],"exclude":["**/node_modules","**/assets","**/changes/patch/**","**/changes/original/**","**/changes/text/**","**/changes/json/**","**/changes/binary/**","**/changes/replace/**"]});
    std::fs::write(
        crate::sandbox::resolve_contained(directory, "tsconfig.json")?,
        serde_json::to_vec_pretty(&config)?,
    )?;
    Ok(())
}
