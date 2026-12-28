use anyhow::{Context, ensure};
use std::{collections::BTreeMap, path::Path};
use whatever_platform::{NativePlatform, Platform};

#[derive(Clone, serde::Serialize, serde::Deserialize)]
pub struct ScriptPackage {
    pub modules: BTreeMap<String, String>,
    pub definitions: Vec<crate::ecs::ComponentDefinition>,
    #[serde(default)]
    pub sdk_imports: BTreeMap<String, Vec<String>>,
}

pub(super) const MOD_SOURCE_BYTES: usize = 32 * 1024 * 1024;

fn source_budget(used: usize, size: u64) -> anyhow::Result<usize> {
    let remaining = MOD_SOURCE_BYTES.saturating_sub(used);
    ensure!(
        size <= remaining as u64,
        "mod sources exceed 32 MiB ({remaining} bytes remaining, {size} requested)"
    );
    Ok(remaining)
}

fn source_name(path: &Path) -> bool {
    path.extension()
        .and_then(|e| e.to_str())
        .is_some_and(|ext| {
            matches!(
                ext,
                "js" | "jsx" | "ts" | "tsx" | "mts" | "cts" | "mjs" | "cjs" | "json"
            )
        })
        && !path.to_string_lossy().ends_with(".d.ts")
}
pub fn source_files(root: &Path) -> anyhow::Result<BTreeMap<String, String>> {
    let root = crate::sandbox::resolved_path(root).context("resolve mod root")?;
    let mut files = BTreeMap::new();
    let mut bytes = 0;
    let mut visited = 0;
    fn walk(
        root: &Path,
        path: &Path,
        files: &mut BTreeMap<String, String>,
        bytes: &mut usize,
        visited: &mut usize,
        depth: usize,
    ) -> anyhow::Result<()> {
        ensure!(depth <= 64, "mod source directories exceed depth limit");
        ensure!(
            crate::sandbox::resolved_path(path)?.starts_with(root),
            "source directory escapes mod root"
        );
        let mut entries = std::fs::read_dir(path)?
            .take(50001)
            .collect::<Result<Vec<_>, _>>()?;
        ensure!(
            entries.len() + *visited <= 50000,
            "mod source directory exceeds entry limit"
        );
        entries.sort_by_key(|entry| entry.file_name());
        for entry in entries {
            *visited += 1;
            ensure!(
                *visited <= 50000,
                "mod source directory exceeds entry limit"
            );
            let name = entry.file_name();
            ensure!(
                depth != 0 || name != "__whatever_sdks__",
                "Reserved script source directory __whatever_sdks__"
            );
            if [
                "node_modules",
                ".git",
                ".whatever",
                "assets",
                "logs",
                "changes",
            ]
            .iter()
            .any(|skip| name == *skip)
            {
                continue;
            }
            let kind = entry.file_type()?;
            if kind.is_symlink() {
                continue;
            }
            let path = entry.path();
            if kind.is_dir() {
                walk(root, &path, files, bytes, visited, depth + 1)?;
                continue;
            }
            if !source_name(&path) {
                continue;
            }
            let metadata = entry.metadata()?;
            let limit = source_budget(*bytes, metadata.len())
                .with_context(|| format!("reading {}", path.display()))?;
            let canonical = crate::sandbox::resolved_path(&path)?;
            ensure!(canonical.starts_with(root), "source escapes mod root");
            use std::io::Read;
            let mut source = String::new();
            std::fs::File::open(canonical)?
                .take(limit as u64 + 1)
                .read_to_string(&mut source)?;
            ensure!(source.len() <= limit, "source exceeds {limit} bytes");
            *bytes += source.len();
            ensure!(files.len() < 10000, "mod sources exceed file/byte limits");
            files.insert(
                path.strip_prefix(root)?
                    .to_string_lossy()
                    .replace('\\', "/"),
                source,
            );
        }
        Ok(())
    }
    walk(&root, &root, &mut files, &mut bytes, &mut visited, 0)?;
    Ok(files)
}

pub fn compile_sources(root: &Path, owner: &str) -> anyhow::Result<ScriptPackage> {
    compile_resolved(root, owner, None, false, source_files(root)?, false, None)
}
pub(crate) fn bake_sources(
    root: &Path,
    owner: &str,
    path: &Path,
    system: bool,
    android: bool,
    registry: &crate::mods::ModRegistry,
) -> anyhow::Result<()> {
    let mut files = source_files(root)?;
    apply_edits(&mut files, owner, registry.script_edits.get(owner))?;
    ensure!(
        !registry.link_sdks(owner, &mut files, true)?,
        "encrypted SDKs cannot be cached in exports"
    );
    let key = whatever_script_vm::SourceCacheKey::bundled(owner, &files);
    let mut compiler = super::EmbeddedRuntime::bundled()?;
    if system && android {
        // Larger Android pages require QuickJS. Cache both dialects from the same source.
        let fallback = compiler.compile_modules(owner, &files, false)?;
        key.write(&path.with_extension("wasm.wsc"), &fallback)?;
        let package = compiler.compile_android_jsc(owner, &files)?;
        return key.android_system_modules().write(path, &package);
    }
    let package = compiler.compile_modules(owner, &files, system)?;
    if system { key.system_modules() } else { key }.write(path, &package)
}
pub(crate) fn compile_with_packs(
    registry: &crate::mods::ModRegistry,
    owner: &str,
    system: bool,
    progress: Option<&crate::runtime::StartupProgress>,
) -> anyhow::Result<ScriptPackage> {
    if let Some(p) = progress {
        p.task("Reading script sources", owner, None);
    }
    let root = &registry.loaded(owner).context("unknown script owner")?.root;
    let packed = registry.packs.owners.get(owner).map(AsRef::as_ref);
    let mut files = collect_sources(root, packed)?;
    apply_edits(&mut files, owner, registry.script_edits.get(owner))?;
    if let Some(p) = progress {
        p.task("Resolving mod SDKs", owner, None);
    }
    let protected = registry.link_sdks(owner, &mut files, true)?;
    compile_resolved(root, owner, packed, system, files, protected, progress)
}

pub fn bind_target_types(
    directory: &Path,
    registry: &crate::mods::ModRegistry,
    owner: &str,
) -> anyhow::Result<usize> {
    let item = registry
        .iter()
        .find(|m| m.manifest.meta.id == owner)
        .context("unknown target mod")?;
    let packed = registry.packs.owners.get(owner).map(AsRef::as_ref);
    if packed.is_some_and(|p| p.encrypted()) {
        return Ok(0);
    }
    let mut files = collect_sources(&item.root, packed)?;
    if registry.link_sdks(owner, &mut files, false)? {
        return Ok(0);
    }
    let declarations = super::EmbeddedRuntime::bundled()?.declarations(owner, &files)?;
    for (name, source) in &declarations {
        crate::packing::portable(name)?;
        ensure!(
            name.ends_with(".d.ts") || name.ends_with(".d.mts") || name.ends_with(".d.cts"),
            "unexpected declaration output"
        );
        let path = crate::sandbox::resolve_contained(
            directory,
            &format!(".whatever/targets/{owner}/{name}"),
        )?;
        std::fs::create_dir_all(path.parent().context("missing target directory")?)?;
        crate::sandbox::atomic_write(&path, source.as_bytes())?;
    }
    Ok(declarations.len())
}
fn collect_sources(
    root: &Path,
    packed: Option<&crate::packing::Files>,
) -> anyhow::Result<BTreeMap<String, String>> {
    let mut files = if root.is_file() && packed.is_some() {
        BTreeMap::new()
    } else {
        source_files(root)?
    };
    if let Some(packed) = packed {
        let mut total = files.values().map(String::len).sum::<usize>();
        for name in packed.paths() {
            if name.split('/').any(|p| {
                [
                    "node_modules",
                    ".git",
                    ".whatever",
                    "assets",
                    "logs",
                    "changes",
                ]
                .contains(&p)
            }) || !source_name(Path::new(name))
            {
                continue;
            }
            let size = packed.size(name).context("packed source missing")?;
            ensure!(
                files.len() < 10000,
                "mod source count exceeds limit: {name}"
            );
            source_budget(total, size).with_context(|| format!("reading {name}"))?;
            total += size as usize;
            ensure!(
                files
                    .insert(name.into(), String::from_utf8(packed.read(name)?)?)
                    .is_none(),
                "duplicate mod source: {name}"
            );
        }
    }
    Ok(files)
}
fn apply_edits(
    files: &mut BTreeMap<String, String>,
    owner: &str,
    edits: Option<&crate::mods::ScriptEdits>,
) -> anyhow::Result<()> {
    if let Some(edits) = edits {
        for (name, src) in &edits.sources {
            ensure!(files.contains_key(name), "missing script {owner}://{name}");
            files.insert(name.clone(), src.clone());
        }
        for (i, (name, id, src)) in edits.hooks.iter().enumerate() {
            ensure!(
                files.contains_key(name),
                "missing mixin target {owner}://{name}"
            );
            files.insert(
                format!("__whatever_hooks__/{i:06}/{id}/{name}"),
                src.clone(),
            );
        }
        ensure!(
            files.len() <= 10000
                && files.values().map(String::len).sum::<usize>() <= MOD_SOURCE_BYTES,
            "modified script sources exceed limits"
        );
    }
    Ok(())
}
fn compile_resolved(
    root: &Path,
    owner: &str,
    packed: Option<&crate::packing::Files>,
    system: bool,
    files: BTreeMap<String, String>,
    protected: bool,
    progress: Option<&crate::runtime::StartupProgress>,
) -> anyhow::Result<ScriptPackage> {
    if let Some(p) = progress {
        p.task(
            "Checking script cache",
            format!("{owner} · {} files", files.len()),
            None,
        );
    }
    if NativePlatform::USE_BUNDLED_SCRIPT_CACHE
        && !protected
        && packed.is_some_and(|p| !p.encrypted())
        && let Some(base) = root.parent().and_then(Path::parent)
        && let Some(value) = {
            use whatever_script_vm::SourceCacheKey;
            let dir = base.join("script-cache");
            let read = |key: SourceCacheKey| {
                let key = if system && cfg!(target_os = "android") {
                    key.android_system_modules()
                } else if system {
                    key.system_modules()
                } else {
                    key
                };
                let cached = key.read(&dir.join(format!("{owner}.wsc")));
                if cfg!(target_os = "android") && !system && cached.is_none() {
                    key.read(&dir.join(format!("{owner}.wasm.wsc")))
                } else {
                    cached
                }
            };
            // Older exporters used the exact Wasm image. Accept that format
            // only when this player has the same guest and all sources match.
            read(SourceCacheKey::bundled(owner, &files))
                .or_else(|| read(SourceCacheKey::new(owner, &files)))
        }
        && let Ok(package) = serde_json::from_value::<ScriptPackage>(value)
        && package
            .definitions
            .iter()
            .all(|d| d.validate(owner).is_ok())
    {
        tracing::info!(%owner, system, "using bundled script cache");
        return Ok(package);
    }
    let identity = whatever_script_vm::SourceCacheKey::new(owner, &files);
    let key = if system && cfg!(target_os = "android") {
        format!("android-system-{}", identity.hex())
    } else if system {
        format!("system-{}", identity.hex())
    } else {
        identity.hex()
    };
    let cache = NativePlatform::cache_dir()
        .filter(|_| !protected && !packed.is_some_and(|p| p.encrypted()))
        .map(|directory| {
            directory
                .join("Whatever/script-cache")
                .join(format!("{key}.json"))
        });
    if let Some(path) = &cache
        && std::fs::metadata(path).is_ok_and(|metadata| metadata.len() <= 64 * 1024 * 1024)
        && let Ok(bytes) = std::fs::read(path)
        && let Ok(package) = serde_json::from_slice::<ScriptPackage>(&bytes)
        && package
            .definitions
            .iter()
            .all(|definition| definition.validate(owner).is_ok())
    {
        return Ok(package);
    }
    thread_local! {static COMPILER:std::cell::RefCell<Option<super::EmbeddedRuntime>>=const{std::cell::RefCell::new(None)};}
    let result = COMPILER
        .with_borrow_mut(|slot| -> anyhow::Result<serde_json::Value> {
            if slot.is_none() {
                if let Some(p) = progress {
                    p.task("Preparing the WebAssembly compiler", owner, None);
                }
                *slot = Some(super::EmbeddedRuntime::bundled()?);
            }
            let compiler = slot.as_mut().context("source compiler")?;
            if let Some(p) = progress {
                p.task(
                    "Starting TypeScript",
                    format!("{owner} · {} files", files.len()),
                    None,
                );
                compiler.compile_with_progress(owner, &files, system, &mut |stage, path, i, n| {
                    let file: String = path
                        .rsplit(['/', '\\'])
                        .next()
                        .unwrap_or_default()
                        .chars()
                        .filter(|c| !c.is_control())
                        .take(72)
                        .collect();
                    let detail = if file.is_empty() {
                        owner.to_owned()
                    } else {
                        format!("{owner} · {file}")
                    };
                    p.task(stage, detail, Some((i, n)));
                })
            } else {
                compiler.compile_modules(owner, &files, system)
            }
        })
        .with_context(|| format!("compile scripts for mod '{owner}'"))?;
    if let Some(p) = progress {
        p.task("Validating script metadata", owner, None);
    }
    let package: ScriptPackage = serde_json::from_value(result)?;
    for definition in &package.definitions {
        definition.validate(owner)?;
    }
    if let Some(path) = cache
        && let (Some(parent), Ok(bytes)) = (path.parent(), serde_json::to_vec(&package))
        && std::fs::create_dir_all(parent).is_ok()
    {
        if let Some(p) = progress {
            p.task("Writing script cache", owner, None);
        }
        let _ = std::fs::write(path, bytes);
    }
    Ok(package)
}

pub fn inspect_components(
    root: &Path,
    owner: &str,
) -> anyhow::Result<Vec<crate::ecs::ComponentDefinition>> {
    Ok(compile_sources(root, owner)?.definitions)
}
pub fn load_component_types(
    world: &mut crate::ecs::World,
    registry: &crate::mods::ModRegistry,
) -> anyhow::Result<()> {
    for item in registry
        .iter()
        .filter(|item| item.manifest.script.is_some())
    {
        let owner = &item.manifest.meta.id;
        for definition in compile_with_packs(registry, owner, false, None)?.definitions {
            world.register_component(owner, definition)?;
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn source_budget_allows_large_modules_and_bounds_the_combined_size() -> anyhow::Result<()> {
        let first = 6 * 1024 * 1024;
        let remaining = MOD_SOURCE_BYTES - first;
        assert_eq!(source_budget(0, first as u64)?, MOD_SOURCE_BYTES);
        assert_eq!(source_budget(first, remaining as u64)?, remaining);
        assert!(source_budget(first, remaining as u64 + 1).is_err());
        assert!(source_budget(0, u64::MAX).is_err());
        Ok(())
    }
}
