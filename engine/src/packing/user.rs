use super::{Archive, Files, archive, paths};
use crate::{mods::ModManifest, project::Project};
use anyhow::{Context, Result, ensure};
use serde::{Deserialize, Serialize};
use std::{
    fs,
    path::{Path, PathBuf},
    sync::Arc,
};

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ModProject {
    pub version: u32,
    #[serde(default)]
    pub universal: bool,
    pub game: Option<String>,
    pub game_version: Option<String>,
}
impl ModProject {
    pub fn parse(bytes: &[u8]) -> Result<Self> {
        let p: Self = toml::from_str(std::str::from_utf8(bytes)?)?;
        ensure!(p.version == 1, "unsupported mod project");
        if p.universal {
            ensure!(
                p.game.is_none() && p.game_version.is_none(),
                "universal mods cannot specify a game"
            )
        } else {
            ensure!(
                p.game
                    .as_ref()
                    .is_some_and(|id| crate::sandbox::valid_storage_id(id)),
                "missing or invalid target game"
            );
            let req = p.game_version.as_deref().context("missing game version")?;
            if semver::Version::parse(req).is_err() {
                semver::VersionReq::parse(req)?;
            }
        }
        Ok(p)
    }
    pub fn matches(&self, id: &str, version: &str) -> Result<bool> {
        if self.universal {
            return Ok(true);
        }
        if self.game.as_deref() != Some(id) {
            return Ok(false);
        }
        let wanted = self.game_version.as_deref().context("game version")?;
        let actual = semver::Version::parse(version)?;
        if let Ok(exact) = semver::Version::parse(wanted) {
            return Ok(actual == exact);
        }
        Ok(semver::VersionReq::parse(wanted)?.matches(&actual))
    }
    pub fn create(root: &Path, id: &str, name: &str, game: Option<&Project>) -> Result<()> {
        use std::io::Write;
        paths::pack_name(id)?;
        ensure!(id != "core", "core is reserved");
        let info = Self {
            version: 1,
            universal: game.is_none(),
            game: game.map(Project::game_id),
            game_version: game.map(|p| format!("={}", p.game.version)),
        };
        let text = toml::to_string(&info)?;
        Self::parse(text.as_bytes())?;
        fs::create_dir_all(root)?;
        ensure!(
            root.read_dir()?.next().is_none(),
            "choose an empty mod folder"
        );
        // A wildcard does not match a prerelease. A new workspace must work
        // with the exact core it was created against, including preview builds.
        let after = if let Some(game) = game {
            let version = semver::Version::parse(&game.game.version)?;
            let requirement = if version.pre.is_empty() {
                "*".into()
            } else {
                format!("={version}")
            };
            format!("\n[dependencies]\ncore = \"{requirement}\"\n")
        } else {
            String::new()
        };
        write!(
            fs::File::create_new(root.join("mod.toml"))?,
            "[mod]\nid = {id:?}\nname = {}\nversion = \"0.1.0\"\n\n[script]\nentry = \"scripts/index.ts\"\n{after}",
            toml::Value::String(name.into())
        )?;
        fs::File::create_new(root.join("mod.wproject"))?.write_all(text.as_bytes())?;
        fs::create_dir(root.join("assets"))?;
        fs::create_dir(root.join("scripts"))?;
        fs::write(
            root.join("scripts/index.ts"),
            "// Add your mod logic here.\nexport {};\n",
        )?;
        crate::project::configure_types(root)?;
        if let Some(game) = game {
            Self::bind(root, game)?;
            game.bind_mod_sdks(root)?;
        }
        Ok(())
    }
    pub fn bind(root: &Path, game: &Project) -> Result<()> {
        let path = crate::sandbox::resolve_contained(root, ".whatever/game.path")?;
        fs::create_dir_all(path.parent().context("missing parent")?)?;
        fs::write(
            path,
            game.location().canonicalize()?.to_string_lossy().as_bytes(),
        )?;
        Ok(())
    }
}
pub(crate) fn open_mod(path: &Path) -> Result<(ModProject, ModManifest, Arc<Files>)> {
    let a = Arc::new(Archive::open(path)?);
    let mut files = Files::default();
    let owner = &a.entries.first().context("empty WMOD")?.owner;
    for (i, e) in a.entries.iter().enumerate() {
        ensure!(e.owner == *owner, "WMOD must contain exactly one owner");
        files.0.insert(e.path.clone(), (a.clone(), i));
    }
    let small = |name: &str| -> Result<Vec<u8>> {
        ensure!(
            files.size(name).is_some_and(|n| n <= 1024 * 1024),
            "missing or oversized {name}"
        );
        files.read(name)
    };
    let project = ModProject::parse(&small("mod.wproject")?)?;
    let manifest: ModManifest = toml::from_str(std::str::from_utf8(&small("mod.toml")?)?)?;
    ensure!(
        manifest.meta.id == *owner && owner != "core",
        "invalid WMOD owner"
    );
    crate::script::read_sdk(&manifest, path, Some(&files))?;
    Ok((project, manifest, Arc::new(files)))
}
pub fn build_mod(root: &Path, output: &Path) -> Result<()> {
    let root = root.canonicalize()?;
    let output = std::path::absolute(output)?;
    let parent = output.parent().context("output parent")?.canonicalize()?;
    ensure!(
        !parent.starts_with(&root),
        "choose an output outside the mod"
    );
    ensure!(
        output.extension().is_some_and(|s| s == "wmod"),
        "expected .wmod"
    );
    if output.exists() {
        let (_, prev, _) = open_mod(&output)?;
        let current: ModManifest = toml::from_str(&fs::read_to_string(root.join("mod.toml"))?)?;
        ensure!(
            prev.meta.id == current.meta.id,
            "output belongs to another mod"
        );
    }
    let mut names = vec![];
    paths::walk(&root, &root, &mut names)?;
    ModProject::parse(&fs::read(root.join("mod.wproject"))?)?;
    let manifest: ModManifest = toml::from_str(&fs::read_to_string(root.join("mod.toml"))?)?;
    let id = manifest.meta.id;
    paths::pack_name(&id)?;
    ensure!(id != "core", "reserved mod id");
    let tmp = parent.join(format!(
        ".whatever-mod-{}-{}",
        std::process::id(),
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)?
            .as_nanos()
    ));
    fs::create_dir(&tmp)?;
    struct Stage(PathBuf);
    impl Drop for Stage {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }
    let _stage = Stage(tmp.clone());
    let router = super::routing::Router::new(&manifest.packing)?;
    // A standalone WMOD has a single destination for all included files.
    let input = |directory: &Path, name: String| archive::InputFile {
        owner: id.clone(),
        compress: router
            .route(&id, &name)
            .is_none_or(|target| target.compress),
        source: directory.join(&name),
        name,
    };
    let mut inputs = Vec::new();
    for name in names {
        if name.starts_with("changes/")
            && !name.starts_with("changes/mixin/")
            && !name.starts_with("changes/built/")
        {
            continue;
        }
        if matches!(
            name.as_str(),
            ".gitignore" | "tsconfig.json" | "package.json"
        ) || name.ends_with(".wmod")
        {
            continue;
        }
        inputs.push(input(&root, name));
    }
    for name in crate::mods::compile_changes(&root, &tmp)? {
        inputs.push(input(&tmp, name))
    }
    inputs.sort();
    let path = tmp.join("mod.wmod");
    archive::write(&path, &inputs, None)?;
    Archive::open(&path)?.verify()?;
    open_mod(&path)?;
    fs::rename(path, output)?;
    Ok(())
}
