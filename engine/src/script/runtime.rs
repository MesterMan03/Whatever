use anyhow::{Context, ensure};
use std::{collections::BTreeMap, path::Path};
use whatever_platform::{NativePlatform, Platform};

#[derive(Clone, serde::Serialize, serde::Deserialize)]
pub struct ScriptPackage {
    pub modules: BTreeMap<String, String>,
    pub definitions: Vec<crate::ecs::ComponentDefinition>,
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
            if ["node_modules", ".git", ".whatever", "assets", "logs"]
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
            ensure!(
                metadata.len() <= 4 * 1024 * 1024,
                "source file exceeds 4 MiB: {}",
                path.display()
            );
            let canonical = crate::sandbox::resolved_path(&path)?;
            ensure!(canonical.starts_with(root), "source escapes mod root");
            use std::io::Read;
            let mut source = String::new();
            std::fs::File::open(canonical)?
                .take(4 * 1024 * 1024 + 1)
                .read_to_string(&mut source)?;
            ensure!(source.len() <= 4 * 1024 * 1024, "source file exceeds 4 MiB");
            *bytes += source.len();
            ensure!(
                *bytes <= 32 * 1024 * 1024 && files.len() < 10000,
                "mod sources exceed file/byte limits"
            );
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
    compile_with_packs(root, owner, None, false)
}
pub(crate) fn bake_sources(
    root: &Path,
    owner: &str,
    path: &Path,
    system: bool,
) -> anyhow::Result<()> {
    let files = source_files(root)?;
    let package = super::EmbeddedRuntime::bundled()?.compile_modules(owner, &files, system)?;
    let key = whatever_script_vm::SourceCacheKey::new(owner, &files);
    if system { key.system_modules() } else { key }.write(path, &package)
}
pub(crate) fn compile_with_packs(
    root: &Path,
    owner: &str,
    packed: Option<&crate::packing::Files>,
    system: bool,
) -> anyhow::Result<ScriptPackage> {
    let mut files = source_files(root)?;
    if let Some(packed) = packed {
        let mut total = files.values().map(String::len).sum::<usize>();
        for name in packed.paths() {
            if name
                .split('/')
                .any(|p| ["node_modules", ".git", ".whatever", "assets", "logs"].contains(&p))
                || !source_name(Path::new(name))
            {
                continue;
            }
            let size = packed.size(name).context("packed source missing")?;
            ensure!(
                size <= 4 * 1024 * 1024 && files.len() < 10000,
                "mod source exceeds limits: {name}"
            );
            total += size as usize;
            ensure!(total <= 32 * 1024 * 1024, "mod sources exceed byte limit");
            ensure!(
                files
                    .insert(name.into(), String::from_utf8(packed.read(name)?)?)
                    .is_none(),
                "duplicate mod source: {name}"
            );
        }
    }
    let identity = whatever_script_vm::SourceCacheKey::new(owner, &files);
    let bundle_key = if system {
        identity.system_modules()
    } else {
        identity
    };
    if NativePlatform::USE_BUNDLED_SCRIPT_CACHE
        && packed.is_some_and(|p| !p.encrypted())
        && let Some(base) = root.parent().and_then(Path::parent)
        && let Some(value) =
            bundle_key.read(&base.join("script-cache").join(format!("{owner}.wsc")))
        && let Ok(package) = serde_json::from_value::<ScriptPackage>(value)
        && package
            .definitions
            .iter()
            .all(|d| d.validate(owner).is_ok())
    {
        tracing::info!(%owner, system, "using bundled script cache");
        return Ok(package);
    }
    let key = if system {
        format!("system-{}", identity.hex())
    } else {
        identity.hex()
    };
    let cache = NativePlatform::cache_dir()
        .filter(|_| !packed.is_some_and(|p| p.encrypted()))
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
                *slot = Some(super::EmbeddedRuntime::bundled()?);
            }
            slot.as_mut()
                .context("source compiler")?
                .compile_modules(owner, &files, system)
        })
        .with_context(|| format!("compile scripts for mod '{owner}'"))?;
    let package: ScriptPackage = serde_json::from_value(result)?;
    for definition in &package.definitions {
        definition.validate(owner)?;
    }
    if let Some(path) = cache
        && let (Some(parent), Ok(bytes)) = (path.parent(), serde_json::to_vec(&package))
        && std::fs::create_dir_all(parent).is_ok()
    {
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
        for definition in compile_with_packs(
            &item.root,
            owner,
            registry.packs.owners.get(owner).map(AsRef::as_ref),
            false,
        )?
        .definitions
        {
            world.register_component(owner, definition)?;
        }
    }
    Ok(())
}
