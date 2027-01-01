use crate::{
    debug::{DebugConfig, DebugLogger},
    mods::{GameInfo, ModManifest, ModRegistry, discover_and_load},
    runtime::RuntimeMode,
    vfs::LayeredVfs,
};
use anyhow::{Context, ensure};
use serde::{Deserialize, Serialize};
use std::{
    path::{Path, PathBuf},
    sync::{Arc, Mutex},
};

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Project {
    pub schema_version: u32,
    /// Resolved from core at open time. Never written to the project file.
    #[serde(skip)]
    pub game: GameInfo,
    /// Paths to individual ordinary mod directories, relative to the project file.
    pub mods: Vec<String>,
    #[serde(default)]
    pub build: BuildSettings,
    #[serde(default, skip_serializing_if = "super::PlatformSettings::is_empty")]
    pub platform: super::PlatformSettings,
    #[serde(skip)]
    pub path: PathBuf,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum BuildTarget {
    #[default]
    Desktop,
    Windows,
    Linux,
    Macos,
    Android,
    Ios,
    Xbox,
    Web,
}
impl BuildTarget {
    pub const ALL: [Self; 8] = [
        Self::Desktop,
        Self::Windows,
        Self::Linux,
        Self::Macos,
        Self::Android,
        Self::Ios,
        Self::Web,
        Self::Xbox,
    ];

    pub fn concrete(self) -> Self {
        if self == Self::Desktop {
            Self::ALL
                .into_iter()
                .skip(1)
                .find(|t| t.is_host())
                .unwrap_or(self)
        } else {
            self
        }
    }
    pub fn counter_key(self) -> String {
        format!("{}-{}", self.os(), self.arch())
    }
    pub fn desktop(self) -> bool {
        matches!(
            self,
            Self::Desktop | Self::Windows | Self::Linux | Self::Macos
        )
    }
    pub fn label(self) -> &'static str {
        match self {
            Self::Desktop => "Desktop (host platform)",
            Self::Windows => "Windows x64",
            Self::Linux => "Linux x64",
            Self::Macos => "macOS ARM64",
            Self::Android => "Android Universal",
            Self::Ios => "iOS ARM64",
            Self::Web => "Web WebAssembly",
            Self::Xbox => "Xbox x64",
        }
    }

    pub fn os(self) -> &'static str {
        match self {
            Self::Desktop => std::env::consts::OS,
            Self::Windows => "windows",
            Self::Linux => "linux",
            Self::Macos => "macos",
            Self::Android => "android",
            Self::Ios => "ios",
            Self::Web => "web",
            Self::Xbox => "xbox",
        }
    }

    pub fn arch(self) -> &'static str {
        match self {
            Self::Desktop => std::env::consts::ARCH,
            Self::Macos | Self::Ios => "aarch64",
            Self::Android => "universal",
            Self::Web => "wasm32",
            _ => "x86_64",
        }
    }

    pub fn is_host(self) -> bool {
        self.os() == std::env::consts::OS && self.arch() == std::env::consts::ARCH
    }

    pub fn suffix(self) -> &'static str {
        if self.os() == "windows" { ".exe" } else { "" }
    }

    pub fn supports_jsc(self) -> bool {
        self.os() == "macos"
            || (self.os() == "windows" && self.arch() == "x86_64")
            || matches!(self, Self::Xbox | Self::Ios | Self::Android)
    }

    pub fn supports_password(self) -> bool {
        !matches!(self, Self::Web | Self::Android | Self::Ios)
    }
}
impl std::str::FromStr for BuildTarget {
    type Err = anyhow::Error;
    fn from_str(s: &str) -> Result<Self, Self::Err> {
        Self::ALL.into_iter().find(|t| if *t == Self::Desktop {s == "desktop"} else {s == t.os()})
            .with_context(|| format!("unknown build target '{s}' (expected desktop, windows, linux, macos, android, ios, xbox or web)"))
    }
}

/// Local desktop export choice shared by Studio and the CLI.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Distribution {
    #[default]
    Standalone,
    Steam,
    MicrosoftStore,
    AppStore,
}
impl Distribution {
    pub fn id(self) -> &'static str {
        match self {
            Self::Standalone => "standalone",
            Self::Steam => "steam",
            Self::MicrosoftStore => "microsoft-store",
            Self::AppStore => "app-store",
        }
    }
    pub fn label(self) -> &'static str {
        match self {
            Self::Standalone => "Standalone",
            Self::Steam => "Steam",
            Self::MicrosoftStore => "Microsoft Store",
            Self::AppStore => "App Store",
        }
    }
    pub fn options(target: BuildTarget) -> &'static [Self] {
        match target.concrete() {
            BuildTarget::Windows => &[Self::Standalone, Self::Steam, Self::MicrosoftStore],
            BuildTarget::Macos => &[Self::Standalone, Self::Steam, Self::AppStore],
            BuildTarget::Linux | BuildTarget::Desktop => &[Self::Standalone, Self::Steam],
            _ => &[],
        }
    }
}

/// A build preference. Loose project and mod data cannot switch a running player.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum ScriptVm {
    #[default]
    Wasm,
    JscTrusted,
}
impl ScriptVm {
    fn is_default(&self) -> bool {
        *self == Self::Wasm
    }
    pub fn id(self) -> &'static str {
        match self {
            Self::Wasm => "wasm",
            Self::JscTrusted => "jsc-trusted",
        }
    }
    pub fn label(self) -> &'static str {
        match self {
            Self::Wasm => "QuickJS (Wasm)",
            Self::JscTrusted => "JavaScriptCore (native)",
        }
    }
    pub fn check_host(self) -> anyhow::Result<()> {
        ensure!(
            self == Self::Wasm || BuildTarget::Desktop.supports_jsc(),
            "Native JavaScriptCore Play requires macOS or Windows x64. Choose QuickJS (Wasm) for this platform."
        );
        Ok(())
    }
}
impl std::str::FromStr for ScriptVm {
    type Err = anyhow::Error;
    fn from_str(s: &str) -> Result<Self, Self::Err> {
        match s {
            "wasm" => Ok(Self::Wasm),
            "jsc-trusted" => Ok(Self::JscTrusted),
            _ => anyhow::bail!("unknown script VM '{s}' (expected wasm or jsc-trusted)"),
        }
    }
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct BuildSettings {
    /// An export request. Accept the old manifest field but never write it back.
    #[serde(skip_serializing)]
    pub target: BuildTarget,
    #[serde(skip_serializing_if = "ScriptVm::is_default")]
    pub script_vm: ScriptVm,
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub packed: bool,
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub encrypt_packs: bool,
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub pre_cook: bool,
    /// Set only on a transient build or validation request.
    #[serde(skip)]
    pub password: Option<crate::packing::PackPassword>,
    /// Local build input. No project or mod may select executable SDK code.
    #[serde(skip)]
    pub steam_sdk: Option<PathBuf>,
    #[serde(skip)]
    pub distribution: Option<Distribution>,
    #[serde(skip_serializing_if = "std::collections::BTreeMap::is_empty")]
    pub numbers: std::collections::BTreeMap<String, u32>,
    /// Fixed in published projects, independent of the platform reading the file.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub number: Option<u32>,
    pub exclude_mods: Vec<String>,
    pub icon: Option<String>,
}

impl Project {
    fn migrate_ios_counter(&mut self) -> bool {
        let Some(old) = self.platform.apple.legacy_build_number.take() else {
            return false;
        };
        let counter = self
            .build
            .numbers
            .entry(BuildTarget::Ios.counter_key())
            .or_default();
        *counter = (*counter).max(old);
        true
    }

    fn parse(text: &str) -> anyhow::Result<Self> {
        let mut document: toml::Table = toml::from_str(text)?;
        // Accept v1 workspaces, but ignore all old copies of game identity.
        if document.get("version").and_then(toml::Value::as_integer) == Some(1)
            && !document.contains_key("schema_version")
        {
            document.remove("version");
            document.remove("id");
            document.remove("name");
            if let Some(build) = document
                .get_mut("build")
                .and_then(toml::Value::as_table_mut)
            {
                build.remove("version");
                build.remove("company");
            }
            document.insert("schema_version".into(), toml::Value::Integer(2));
        }
        let project: Self = toml::Value::Table(document).try_into()?;
        ensure!(
            project.schema_version == 2,
            "unsupported project schema {}",
            project.schema_version
        );
        Ok(project)
    }

    pub fn open(path: &Path) -> anyhow::Result<Self> {
        let path = crate::sandbox::resolved_path(path)
            .with_context(|| format!("open {}", path.display()))?;
        let path = if path.is_dir() {
            path.join("whatever.wproject")
        } else {
            path
        };
        if path.is_file() {
            let mut project =
                Self::parse(&std::fs::read_to_string(&path)?).context("parse .wproject")?;
            project.migrate_ios_counter();
            project.path = path;
            project.refresh_game()?;
            return Ok(project);
        }
        let root = path.parent().context("project directory")?;
        let mut mods = Vec::new();
        let directory = root.join("mods");
        if directory.is_dir() {
            for entry in std::fs::read_dir(directory)? {
                let entry = entry?;
                if entry.path().join("mod.toml").is_file() {
                    mods.push(
                        entry
                            .path()
                            .strip_prefix(root)?
                            .to_string_lossy()
                            .replace('\\', "/"),
                    );
                }
            }
        }
        mods.sort();
        ensure!(
            !mods.is_empty(),
            "no whatever.wproject or mod collection found"
        );
        let packed = root.join("packs/manifest.json").is_file();
        let runtime = if packed {
            crate::packing::PackManifest::read(root)?.runtime
        } else {
            None
        };
        let mut project = Self {
            schema_version: 2,
            game: Default::default(),
            mods,
            build: BuildSettings {
                packed,
                number: runtime.as_ref().map(|r| r.build_number),
                encrypt_packs: runtime.as_ref().is_some_and(|r| r.encrypt_packs),
                icon: root
                    .join("branding/icon.png")
                    .is_file()
                    .then(|| "branding/icon.png".into()),
                ..Default::default()
            },
            platform: runtime.map(|r| r.platform).unwrap_or_default(),
            path,
        };
        project.refresh_game()?;
        Ok(project)
    }

    /// Installed games have a content directory but no project file.
    pub fn location(&self) -> &Path {
        if self.path.is_file() {
            &self.path
        } else {
            self.path.parent().unwrap_or(&self.path)
        }
    }

    pub fn refresh_game(&mut self) -> anyhow::Result<()> {
        let (root, core) = self
            .manifests()?
            .into_iter()
            .find(|(_, m)| m.meta.id == "core")
            .context("project is missing core")?;
        self.game = core.game_info(&root)?;
        Ok(())
    }

    pub fn roots(&self) -> anyhow::Result<Vec<PathBuf>> {
        ensure!(self.schema_version == 2, "unsupported project schema");
        ensure!(!self.mods.is_empty(), "project has no mods");
        let parent = self.path.parent().context("project path has no parent")?;
        self.mods
            .iter()
            .map(|path| {
                let root = crate::sandbox::resolved_path(&parent.join(path))
                    .with_context(|| format!("mod directory '{path}'"))?;
                ensure!(
                    root.join("mod.toml").is_file(),
                    "{} is not a mod directory",
                    root.display()
                );
                Ok(root)
            })
            .collect()
    }

    pub fn distribution(&self) -> Distribution {
        self.build
            .distribution
            .unwrap_or(if self.platform.steam.app_id.is_some() {
                Distribution::Steam
            } else {
                Distribution::Standalone
            })
    }

    pub fn select_distribution(&mut self, value: &str) -> anyhow::Result<()> {
        let target = self.build.target;
        let distribution = Distribution::options(target)
            .iter()
            .copied()
            .find(|option| option.id() == value)
            .with_context(|| {
                format!(
                    "Unsupported sub-platform '{value}' for {}",
                    target.concrete().label()
                )
            })?;
        if distribution == Distribution::Steam {
            ensure!(
                self.platform.steam.app_id.is_some(),
                "Set a Steam App ID in Build first"
            );
        } else {
            self.platform.steam.app_id = None;
        }
        self.build.distribution = Some(distribution);
        Ok(())
    }

    pub fn build_number(&self) -> u32 {
        self.build
            .number
            .or_else(|| {
                self.build
                    .numbers
                    .get(&self.build.target.counter_key())
                    .copied()
            })
            .unwrap_or_default()
    }

    pub fn next_number(&self, target: BuildTarget) -> anyhow::Result<u32> {
        let previous = self
            .build
            .numbers
            .get(&target.counter_key())
            .copied()
            .unwrap_or_default();
        let legacy = match target {
            BuildTarget::Android => self.platform.android.version_code,
            _ => None,
        };
        let next = previous
            .max(legacy.unwrap_or_default())
            .checked_add(1)
            .context("Build number exhausted")?;
        ensure!(
            target != BuildTarget::Android || next <= super::AndroidSettings::MAX_CODE,
            "Android version code exhausted"
        );
        Ok(next)
    }

    pub fn game_id(&self) -> String {
        self.game.id.clone()
    }
    pub fn for_build(&self) -> anyhow::Result<Self> {
        ensure!(
            !self.build.packed,
            "unpack this export with wmod pak unpack before rebuilding"
        );
        self.validate_build_selection()?;
        let manifests = self.manifests()?;
        for excluded in &self.build.exclude_mods {
            ensure!(excluded != "core", "the core mod cannot be excluded");
            ensure!(
                manifests.iter().any(|(_, m)| m.meta.id == *excluded),
                "excluded mod '{excluded}' is not in this project"
            );
        }
        let mut result = self.clone();
        let (root, core) = manifests
            .iter()
            .find(|(_, m)| m.meta.id == "core")
            .context("project is missing core")?;
        result.game = core.game_info(root)?;
        result.mods = self
            .mods
            .iter()
            .zip(manifests.iter())
            .filter(|(_, (_, m))| !self.build.exclude_mods.contains(&m.meta.id))
            .map(|(path, _)| path.clone())
            .collect();
        result.build.exclude_mods.clear();
        result.validate()?;
        Ok(result)
    }
    pub fn manifests(&self) -> anyhow::Result<Vec<(PathBuf, ModManifest)>> {
        self.roots()?
            .into_iter()
            .map(|root| {
                let manifest = ModManifest::read(&root)?;
                Ok((root, manifest))
            })
            .collect()
    }

    /// Fast dependency checks for the build-settings UI, without source inspection.
    pub fn validate_build_selection(&self) -> anyhow::Result<()> {
        let manifests = self.manifests()?;
        let excluded = &self.build.exclude_mods;
        ensure!(
            !excluded.iter().any(|id| id == "core"),
            "the core mod cannot be excluded"
        );
        for id in excluded {
            ensure!(
                manifests.iter().any(|(_, m)| &m.meta.id == id),
                "unknown excluded mod '{id}'"
            );
        }
        for (_, manifest) in &manifests {
            if excluded.contains(&manifest.meta.id) {
                continue;
            }
            for dependency in manifest.dependencies.keys() {
                ensure!(
                    !excluded.contains(dependency),
                    "cannot exclude '{dependency}': included mod '{}' depends on it",
                    manifest.meta.id
                );
            }
        }
        Ok(())
    }

    pub fn validate_scene(
        &self,
        path: &Path,
        scene: &crate::scene::SceneDocument,
        vfs: &dyn crate::vfs::Vfs,
        definitions: &std::collections::BTreeMap<String, crate::ecs::ComponentDefinition>,
    ) -> anyhow::Result<()> {
        let path = super::portable_path(&std::path::absolute(path)?);
        let (root, owner) = self
            .manifests()?
            .into_iter()
            .filter(|(root, _)| path.starts_with(super::portable_path(root)))
            .max_by_key(|(root, _)| root.components().count())
            .context("scene is outside project mods")?;
        crate::scene::validate_references(scene, &owner, vfs, definitions).with_context(|| {
            format!(
                "scene {} in mod '{}'",
                path.strip_prefix(root).unwrap_or(&path).display(),
                owner.meta.id
            )
        })
    }

    pub(crate) fn pack_catalog(&self) -> anyhow::Result<crate::packing::Catalog> {
        if self.build.packed {
            crate::packing::Catalog::open(
                self.path.parent().context("project root")?,
                self.build.password.as_ref(),
                self.build.encrypt_packs,
            )
        } else {
            Ok(Default::default())
        }
    }
    /// A project supports the sides declared by its core mod. An omitted
    /// sides list still means both. Prefer the graphical side for authoring.
    pub fn modes(&self) -> anyhow::Result<Vec<RuntimeMode>> {
        let (_, core) = self
            .manifests()?
            .into_iter()
            .find(|(_, m)| m.meta.id == "core")
            .context("project needs a core mod to define the game")?;
        let modes: Vec<_> = [RuntimeMode::Client, RuntimeMode::Server]
            .into_iter()
            .filter(|m| core.meta.sides.contains(m))
            .collect();
        ensure!(!modes.is_empty(), "core must support client or server");
        Ok(modes)
    }

    /// The authoring viewport only needs one usable mount. A broken or
    /// unsupported side must not prevent editing the other side.
    pub fn editing_registry(&self) -> anyhow::Result<(ModRegistry, LayeredVfs)> {
        self.editing_registry_with_mod(None)
    }

    pub fn editing_registry_with_mod(
        &self,
        user: Option<&Path>,
    ) -> anyhow::Result<(ModRegistry, LayeredVfs)> {
        let mut errors = Vec::new();
        for mode in self.modes()? {
            match self.registry_with_mod(mode, user) {
                Ok((registry, mut vfs)) => {
                    vfs.configure_cooking(&registry, &self.game, self.path.parent());
                    return Ok((registry, vfs));
                }
                Err(e) => errors.push(format!("{mode}: {e:#}")),
            }
        }
        anyhow::bail!("{}", errors.join("\n"))
    }

    pub fn registry(&self, mode: RuntimeMode) -> anyhow::Result<(ModRegistry, LayeredVfs)> {
        self.registry_with_mod(mode, None)
    }
    pub fn registry_with_mod(
        &self,
        mode: RuntimeMode,
        user: Option<&Path>,
    ) -> anyhow::Result<(ModRegistry, LayeredVfs)> {
        self.load_registry(mode, user, false, None)
    }
    /// Editor-only compatibility review. Never used by a player.
    pub fn review_mod(
        &self,
        mode: RuntimeMode,
        workspace: &Path,
    ) -> anyhow::Result<(ModRegistry, LayeredVfs)> {
        let info =
            crate::packing::ModProject::parse(&std::fs::read(workspace.join("mod.wproject"))?)?;
        ensure!(
            info.game.as_deref() == Some(&self.game_id()),
            "wrong game for review"
        );
        self.load_registry(mode, Some(workspace), true, None)
    }
    /// Read exactly the bytes seen by this patch, after earlier mods in load order.
    pub fn patch_base(
        &self,
        workspace: Option<&Path>,
        root: &Path,
        key: &str,
    ) -> anyhow::Result<Vec<u8>> {
        let mut failure = None;
        for mode in self.modes()? {
            match self.load_registry(
                mode,
                workspace,
                false,
                Some((root.canonicalize()?, key.to_owned())),
            ) {
                Ok((registry, _)) => {
                    if let Some(base) = registry.patch_base {
                        return Ok(base);
                    }
                }
                Err(e) => {
                    if failure.is_none() {
                        failure = Some(e)
                    }
                }
            }
        }
        Err(failure.unwrap_or_else(|| anyhow::anyhow!("Missing patch target {key}")))
    }
    fn load_registry(
        &self,
        mode: RuntimeMode,
        user: Option<&Path>,
        review: bool,
        capture_patch: Option<(PathBuf, String)>,
    ) -> anyhow::Result<(ModRegistry, LayeredVfs)> {
        let mut roots = self.roots()?;
        let mut registry = ModRegistry::new();
        if let Some(path) = user {
            roots.push(path.canonicalize()?);
            self.game
                .add_installed_mods(self.path.parent(), &mut roots, &mut registry)?;
        }
        let sink = whatever_platform::tooling::null_file()?;
        let mut debug = DebugLogger::new(
            &DebugConfig::from_args(&[]),
            Arc::new(Mutex::new(std::io::BufWriter::new(sink))),
        );
        if review {
            registry.review = user.map(Path::canonicalize).transpose()?;
        }
        registry.capture_patch = capture_patch;
        registry.build_number = Some(self.build_number());
        registry.game = Some((self.game_id(), self.game.version.clone()));
        registry.packs = self.pack_catalog()?;
        let mut vfs = LayeredVfs::new();
        discover_and_load(
            &roots.iter().map(PathBuf::as_path).collect::<Vec<_>>(),
            mode,
            &mut vfs,
            &mut registry,
            &mut debug,
        )?;
        ensure!(
            registry.get("core").is_some(),
            "cannot start {mode}: core is missing or disabled for this mode (check [mod].sides in core/mod.toml)"
        );
        Ok((registry, vfs))
    }

    /// Full project checks and exports validate every mode advertised by core.
    pub fn validate(&self) -> anyhow::Result<()> {
        for mode in self.modes()? {
            self.validate_mode(mode)
                .with_context(|| format!("checking {mode}"))?;
        }
        Ok(())
    }

    /// Preview validates only what the selected player will actually load.
    pub fn validate_mode(&self, mode: RuntimeMode) -> anyhow::Result<()> {
        self.platform.validate()?;
        ensure!(
            crate::sandbox::valid_storage_id(&self.game_id()),
            "invalid game ID"
        );
        use crate::vfs::Vfs;
        let (registry, vfs) = self.registry(mode)?;
        let mut schemas = crate::ecs::World::new();
        crate::script::load_component_types(&mut schemas, &registry)?;
        if let Some(path) = registry.startup_scene()? {
            let target = crate::scene::scene_path(path)?;
            let core = registry.get("core").context("core mod")?;
            ensure!(
                crate::scene::allows_namespace(core, &target.mod_id),
                "core must declare a dependency on '{}' for its initial scene",
                target.mod_id
            );
        }
        for item in registry.iter() {
            if let Some(path) = &item.manifest.initial_scene {
                let target = crate::scene::scene_path(path)?;
                ensure!(
                    crate::scene::allows_namespace(&item.manifest, &target.mod_id),
                    "mod '{}' must depend on '{}' for its initial scene",
                    item.manifest.meta.id,
                    target.mod_id
                );
                ensure!(vfs.exists(&target), "missing initial scene '{path}'");
            }
            if let Some(entry) = item
                .manifest
                .script
                .as_ref()
                .and_then(|script| script.entry_for(mode))
            {
                ensure!(
                    crate::sandbox::resolve_contained(&item.root, entry)?.is_file()
                        || registry
                            .packs
                            .owners
                            .get(&item.manifest.meta.id)
                            .is_some_and(|f| f.size(entry).is_some()),
                    "missing {mode} script '{entry}'"
                );
            }
            for path in vfs.list(&item.manifest.meta.id, "scenes")? {
                if path.ends_with(".wscene") {
                    let path = crate::vfs::VfsPath {
                        mod_id: item.manifest.meta.id.clone(),
                        path,
                    };
                    let scene = crate::scene::SceneDocument::parse(&vfs.read(&path)?)?;
                    crate::scene::validate_references(
                        &scene,
                        &item.manifest,
                        &vfs,
                        &schemas.component_types,
                    )
                    .with_context(|| format!("scene {}", path.as_string()))?;
                    scene.instantiate(&mut schemas.clone())?;
                }
            }
            for path in vfs.list(&item.manifest.meta.id, "")? {
                if path.ends_with(".wprefab")
                    && !path
                        .split('/')
                        .any(|part| [".git", ".whatever", "node_modules"].contains(&part))
                {
                    let path = crate::vfs::VfsPath {
                        mod_id: item.manifest.meta.id.clone(),
                        path,
                    };
                    let prefab = crate::scene::PrefabDocument::parse(&vfs.read(&path)?)?;
                    crate::scene::validate_references(
                        &prefab.scene(),
                        &item.manifest,
                        &vfs,
                        &schemas.component_types,
                    )
                    .with_context(|| format!("prefab {}", path.as_string()))?;
                    prefab.scene().instantiate(&mut schemas.clone())?;
                }
            }
        }
        Ok(())
    }

    /// A CLI export should only touch the counter, even in a hand-written
    /// project. TOML spans distinguish real fields from comments and strings.
    pub fn record_build(&mut self, target: BuildTarget, number: u32) -> anyhow::Result<()> {
        #[derive(Deserialize)]
        struct Manifest {
            build: Option<Counters>,
        }
        #[derive(Deserialize)]
        struct Counters {
            numbers: Option<std::collections::BTreeMap<String, toml::Spanned<u32>>>,
        }

        let key = target.counter_key();
        if !self.path.is_file() {
            self.build.numbers.insert(key, number);
            return self.save();
        }
        let mut text = std::fs::read_to_string(&self.path)?;
        let mut current = Self::parse(&text)?;
        let migrated = current.migrate_ios_counter();
        current.path = self.path.clone();
        current.refresh_game()?;
        ensure!(
            current.next_number(target)? == number,
            "Project build number changed during export"
        );
        current.build.numbers.insert(key.clone(), number);
        *self = current;
        if migrated {
            return self.save();
        }
        let positions = toml::from_str::<Manifest>(&text)?
            .build
            .and_then(|b| b.numbers);
        let newline = if text.contains("\r\n") { "\r\n" } else { "\n" };
        if let Some(fields) = positions {
            if let Some(value) = fields.get(&key) {
                text.replace_range(value.span(), &number.to_string());
            } else if let Some(first) = fields.values().map(|v| v.span().start).min() {
                let start = text[..first].rfind('\n').map_or(0, |i| i + 1);
                text.insert_str(start, &format!("{key} = {number}{newline}"));
            } else {
                return self.save();
            }
        } else {
            text.push_str(&format!(
                "{newline}[build.numbers]{newline}{key} = {number}{newline}"
            ));
        }
        // Inline or dotted tables may require reformatting with the normal writer.
        let Ok(parsed) = Self::parse(&text) else {
            return self.save();
        };
        if toml::to_string(&parsed)? != toml::to_string(self)? {
            return self.save();
        }
        crate::sandbox::atomic_write(&self.path, text.as_bytes()).context("update build number")
    }

    pub fn save(&self) -> anyhow::Result<()> {
        self.platform.validate()?;
        self.roots()?;
        crate::sandbox::atomic_write(&self.path, toml::to_string_pretty(self)?.as_bytes())
            .context("save project")
    }
}
