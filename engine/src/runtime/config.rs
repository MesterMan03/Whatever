use super::RuntimeMode;
use crate::{
    debug::{DebugConfig, DebugLogger},
    logging::SharedLogWriter,
    mods::{GameInfo, GameMeta, ModManifest, ModRegistry, discover_and_load},
    vfs::{LayeredVfs, VfsHandle},
};
use anyhow::{Context, bail};
use std::{
    path::{Path, PathBuf},
    sync::Arc,
};
use whatever_platform::{NativePlatform, Platform};
/// Installed games resolve data beside the executable, independently of launch cwd.
pub fn installation_root() -> anyhow::Result<PathBuf> {
    if let Some(root) = NativePlatform::game_root() {
        return Ok(root);
    }
    let executable = std::env::current_exe()?;
    let parent = executable.parent().context("executable has no parent")?;
    #[cfg(target_os = "macos")]
    if parent.ends_with("Contents/MacOS")
        && let Some(contents) = parent.parent()
    {
        let resources = contents.join("Resources");
        if resources.join("whatever.wproject").is_file()
            || resources.join("mods/core/mod.toml").is_file()
            || resources.join("distribution.json").is_file()
        {
            return Ok(resources);
        }
    }
    for directory in [Some(parent), parent.parent()].into_iter().flatten() {
        if directory.join("whatever.wproject").is_file()
            || directory.join("mods/core/mod.toml").is_file()
        {
            return Ok(directory.to_path_buf());
        }
    }
    if cfg!(debug_assertions) {
        return Ok(crate::development_root().join("games/test"));
    }
    Ok(parent.to_path_buf())
}

#[derive(Default, Debug)]
pub struct LaunchOptions {
    pub mode: Option<RuntimeMode>,
    pub mods: Option<PathBuf>,
    pub user_mods: Vec<PathBuf>,
    pub project: Option<PathBuf>,
    pub network: crate::network::NetworkSettings,
}
impl LaunchOptions {
    pub fn parse(args: &[String]) -> anyhow::Result<Self> {
        let mut result = Self::default();
        let mut args = args.iter().skip(1);
        while let Some(arg) = args.next() {
            if arg == "--mode" || arg.starts_with("--mode=") {
                let value = if let Some(value) = arg.strip_prefix("--mode=") {
                    value
                } else {
                    args.next().context("--mode requires client or server")?
                };
                if result.mode.replace(value.parse()?).is_some() {
                    bail!("--mode may only be specified once");
                }
            } else if ["--tls-cert", "--tls-key", "--tls-ca", "--network-data"]
                .contains(&arg.as_str())
            {
                let path = PathBuf::from(
                    args.next()
                        .with_context(|| format!("{arg} requires a path"))?,
                );
                match arg.as_str() {
                    "--tls-cert" => result.network.certificate = Some(path),
                    "--tls-key" => result.network.private_key = Some(path),
                    "--tls-ca" => result.network.authority = Some(path),
                    _ => result.network.directory = path,
                }
            } else if arg == "--project" || arg.starts_with("--project=") {
                let value = arg.strip_prefix("--project=").map(Ok).unwrap_or_else(|| {
                    args.next()
                        .map(String::as_str)
                        .context("--project requires a path")
                })?;
                anyhow::ensure!(
                    !value.is_empty() && result.project.is_none(),
                    "--project requires one path"
                );
                result.project = Some(PathBuf::from(value));
            } else if arg == "--user-mod" {
                result.user_mods.push(PathBuf::from(
                    args.next()
                        .context("--user-mod needs a workspace or WMOD file")?,
                ));
            } else if arg == "--mods" || arg.starts_with("--mods=") {
                let value = if let Some(value) = arg.strip_prefix("--mods=") {
                    value
                } else {
                    args.next().context("--mods requires a directory")?
                };
                if value.is_empty() {
                    bail!("--mods requires a directory");
                }
                result.mods = Some(PathBuf::from(value));
            }
        }
        anyhow::ensure!(
            result.project.is_none() || result.mods.is_none(),
            "--project and --mods cannot be combined"
        );
        anyhow::ensure!(
            result.network.certificate.is_some() == result.network.private_key.is_some(),
            "--tls-cert and --tls-key must be supplied together"
        );
        Ok(result)
    }
}
pub struct LoadedGame {
    pub(crate) services: crate::game_services::GameServices,
    pub platform: crate::project::PlatformSettings,
    pub mode: RuntimeMode,
    pub network: crate::network::NetworkSettings,
    pub meta: GameMeta,
    pub registry: Arc<ModRegistry>,
    pub vfs: VfsHandle,
    pub debug: DebugLogger,
}
impl LoadedGame {
    pub fn load(
        options: &LaunchOptions,
        debug_config: &DebugConfig,
        cwd: &Path,
        writer: SharedLogWriter,
    ) -> anyhow::Result<Self> {
        Self::load_with_password(options, debug_config, cwd, writer, None)
    }
    pub fn load_with_password(
        options: &LaunchOptions,
        debug_config: &DebugConfig,
        cwd: &Path,
        writer: SharedLogWriter,
        password: Option<&crate::packing::PackPassword>,
    ) -> anyhow::Result<Self> {
        GameSource::open(options, cwd)?.load(debug_config, writer, password, &Default::default())
    }
}

/// Loose bootstrap metadata determines whether this process needs a window before opening any archive.
pub struct GameSource {
    services: crate::game_services::GameServices,
    pub mode: RuntimeMode,
    pub meta: GameMeta,
    project: Option<crate::project::Project>,
    directories: Vec<PathBuf>,
    network: crate::network::NetworkSettings,
}
/// Loose games can be launched with a collection or a single mod directory.
fn loose_game(root: &Path) -> anyhow::Result<GameInfo> {
    if !root.is_dir() {
        return Ok(GameInfo::default());
    }
    let roots = if root.join("mod.toml").is_file() {
        vec![root.to_owned()]
    } else {
        std::fs::read_dir(root)?
            .map(|e| e.map(|e| e.path()))
            .collect::<Result<Vec<_>, _>>()?
    };
    for path in roots {
        if path.join("mod.toml").is_file() && !path.join("mod.wproject").exists() {
            let manifest = ModManifest::read(&path)?;
            if manifest.meta.id == "core" {
                return manifest.game_info(&path);
            }
        }
    }
    // Standalone utility mods can also run without any game.
    Ok(GameInfo::default())
}

impl GameSource {
    pub fn open(options: &LaunchOptions, cwd: &Path) -> anyhow::Result<Self> {
        let project = if let Some(path) = &options.project {
            Some(crate::project::Project::open(path)?)
        } else if options.mods.is_none() && cwd.join("whatever.wproject").is_file() {
            Some(crate::project::Project::open(cwd)?)
        } else {
            None
        };
        let (mut directories, game) = if let Some(project) = &project {
            (project.roots()?, project.game.clone())
        } else if let Some(root) = &options.mods {
            (vec![root.clone()], loose_game(root)?)
        } else {
            let root = cwd.join("mods");
            let game = loose_game(&root)?;
            (vec![root], game)
        };
        for path in &options.user_mods {
            anyhow::ensure!(
                path.join("mod.wproject").is_file()
                    || path.is_file() && path.extension().is_some_and(|s| s == "wmod"),
                "invalid user mod {}",
                path.display()
            );
            directories.push(path.canonicalize()?);
        }
        let meta = GameMeta { game };
        let mode = options.mode.unwrap_or(meta.game.default_mode);
        // Steam's overlay needs initialization before the desktop creates the GPU device.
        let services = match &project {
            Some(p) => crate::game_services::GameServices::new(mode, &p.platform),
            None => Default::default(),
        };
        Ok(Self {
            services,
            mode,
            meta,
            project,
            directories,
            network: options.network.clone(),
        })
    }
    pub fn load(
        &mut self,
        debug_config: &DebugConfig,
        writer: SharedLogWriter,
        password: Option<&crate::packing::PackPassword>,
        progress: &super::StartupProgress,
    ) -> anyhow::Result<LoadedGame> {
        let mode = self.mode;
        let meta = self.meta.clone();
        let mut debug = DebugLogger::new(debug_config, writer);
        let mut project = self.project.clone();
        if let Some(p) = &mut project {
            p.build.password = password.cloned();
        }
        progress.set(if password.is_some() {
            "Unlocking asset packs"
        } else {
            "Opening asset packs"
        });
        let packs = if let Some(project) = &project {
            project.pack_catalog()?
        } else if let Some(root) = self
            .directories
            .first()
            .and_then(|path| path.parent().filter(|_| path.ends_with("mods")))
            && root.join("packs/manifest.json").is_file()
            && !root.join("whatever.wproject").is_file()
        {
            // A relocated export can still mount its catalog without a workspace.
            crate::packing::Catalog::open(root, password, false)?
        } else {
            Default::default()
        };
        tracing::info!(%mode, game=%meta.game.id, "loading game");
        let mut vfs = LayeredVfs::new();
        vfs.set_log(
            debug.log_writer(),
            debug.console_mirror(),
            debug.shared_switches(),
        );
        let mut registry = ModRegistry::new();
        if !meta.game.version.is_empty() {
            registry.game = Some((meta.game.id.clone(), meta.game.version.clone()));
        }
        let mut directories = self.directories.clone();
        if let Some(p) = &project {
            registry.build_number = Some(p.build_number());
        }
        if registry.game.is_some() {
            let install = project.as_ref().and_then(|p| p.path.parent()).or_else(|| {
                self.directories
                    .first()
                    .filter(|p| p.ends_with("mods"))
                    .and_then(|p| p.parent())
            });
            meta.game
                .add_installed_mods(install, &mut directories, &mut registry)?;
        }
        registry.packs = packs;
        let roots: Vec<&Path> = directories.iter().map(PathBuf::as_path).collect();
        progress.set("Discovering and mounting mods");
        discover_and_load(&roots, mode, &mut vfs, &mut registry, &mut debug)?;
        if mode == RuntimeMode::Client {
            let root = project.as_ref().and_then(|p| p.path.parent()).or_else(|| {
                self.directories
                    .first()
                    .filter(|p| p.ends_with("mods"))
                    .and_then(|p| p.parent())
            });
            vfs.configure_cooking(&registry, &meta.game, root);
            if let Some(assets) = &vfs.cooking {
                assets.startup(&vfs, &registry, progress)?;
            }
        }
        let mut network = self.network.clone();
        if network.directory.as_os_str().is_empty() {
            network.directory = crate::network::NetworkSettings::for_game(&meta.game.id)?.directory;
        }
        Ok(LoadedGame {
            services: std::mem::take(&mut self.services),
            platform: project.map(|p| p.platform).unwrap_or_default(),
            mode,
            network,
            meta,
            registry: Arc::new(registry),
            vfs: Arc::new(vfs),
            debug,
        })
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    fn args(values: &[&str]) -> Vec<String> {
        std::iter::once("Whatever")
            .chain(values.iter().copied())
            .map(str::to_owned)
            .collect()
    }
    #[test]
    fn mode_flags_are_explicit_and_validated() {
        assert_eq!(
            LaunchOptions::parse(&args(&["--mode=server"]))
                .expect("options")
                .mode,
            Some(RuntimeMode::Server)
        );
        assert_eq!(
            LaunchOptions::parse(&args(&["--mode", "client"]))
                .expect("options")
                .mode,
            Some(RuntimeMode::Client)
        );
        for flags in [
            &["--mode"][..],
            &["--mode=bad"][..],
            &["--mode=client", "--mode=server"][..],
        ] {
            assert!(LaunchOptions::parse(&args(flags)).is_err());
        }
    }
    struct Fixture(std::path::PathBuf);
    impl Fixture {
        fn new() -> Self {
            let path = std::env::temp_dir().join(format!(
                "whatever-config-{}-{}",
                std::process::id(),
                std::time::SystemTime::now()
                    .duration_since(std::time::UNIX_EPOCH)
                    .expect("clock")
                    .as_nanos()
            ));
            std::fs::create_dir(&path).expect("fixture");
            Self(path)
        }
        fn put(&self, name: &str, text: &str) {
            let path = self.0.join(name);
            std::fs::create_dir_all(path.parent().expect("parent")).expect("directories");
            std::fs::write(path, text).expect("file");
        }
        fn load(&self, mode: Option<RuntimeMode>) -> anyhow::Result<LoadedGame> {
            let log = std::fs::File::create(self.0.join("test.log"))?;
            LoadedGame::load(
                &LaunchOptions {
                    mode,
                    mods: Some(self.0.clone()),
                    ..Default::default()
                },
                &DebugConfig::from_args(&[]),
                &self.0,
                Arc::new(std::sync::Mutex::new(std::io::BufWriter::new(log))),
            )
        }
    }
    impl Drop for Fixture {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }
    #[test]
    fn metadata_default_and_flag_select_mods_before_dependency_checks() {
        let fixture = Fixture::new();
        fixture.put(
            "core/mod.toml",
            "[game]\nid='fixture'\ndefault_mode='server'\n[mod]\nid='core'\nname='Fixture'\nversion='1.0.0'\n",
        );
        fixture.put("client/mod.toml","[mod]\nid='client'\nname='Client'\nversion='1.0.0'\nsides=['client']\n[dependencies]\nmissing='*'\n");
        fixture.put(
            "server/mod.toml",
            "[mod]\nid='server'\nname='Server'\nversion='1.0.0'\nsides=['server']\n",
        );
        let game = fixture
            .load(None)
            .expect("server skips client dependencies");
        assert_eq!(game.mode, RuntimeMode::Server);
        assert_eq!(game.meta.game.name, "Fixture");
        assert_eq!(game.meta.game.tick_rate, 60.0);
        assert_eq!(game.registry.game, Some(("fixture".into(), "1.0.0".into())));
        assert!(game.registry.get("core").is_some());
        assert!(game.registry.get("server").is_some());
        assert!(game.registry.get("client").is_none());
        assert!(fixture.load(Some(RuntimeMode::Client)).is_err());
    }
    #[test]
    fn core_overrides_stale_project_fields() -> anyhow::Result<()> {
        let fixture = Fixture::new();
        // Look up core by manifest ID, independent of its directory name.
        fixture.put("mods/base/mod.toml", "[mod]\nid='core'\nname='Orbit'\nversion='2.1.3'\n[game]\nid='orbit'\ncompany='Night Studio'\ntick_rate=30\ndefault_mode='server'\n");
        fixture.put("mods/base/meta.toml", "invalid stale file");
        // Resolve an actual changes tree, including on Windows where canonical
        // paths and regular absolute paths use different prefixes.
        fixture.put("mods/base/changes/original/core/scripts/test.ts", "");
        for (id, version) in [("matches", "^2.1"), ("outdated", "^1")] {
            fixture.put(
                &format!("preview/{id}/mod.toml"),
                &format!(
                    "[mod]\nid='{id}'\nname='{id}'\nversion='0.1.0'\n[dependencies]\ncore='^2'\n"
                ),
            );
            fixture.put(
                &format!("preview/{id}/mod.wproject"),
                &format!("version=1\ngame='orbit'\ngame_version='{version}'\n"),
            );
        }
        let load = || -> anyhow::Result<LoadedGame> {
            let log = std::fs::File::create(fixture.0.join("game.log"))?;
            LoadedGame::load(
                &LaunchOptions {
                    user_mods: ["matches", "outdated"]
                        .map(|id| fixture.0.join("preview").join(id))
                        .to_vec(),
                    ..Default::default()
                },
                &DebugConfig::from_args(&[]),
                &fixture.0,
                Arc::new(std::sync::Mutex::new(std::io::BufWriter::new(log))),
            )
        };
        let loose = load()?;
        assert_eq!(loose.mode, RuntimeMode::Server);
        assert_eq!(loose.meta.game.name, "Orbit");
        assert_eq!(loose.meta.game.company, "Night Studio");
        assert_eq!(loose.meta.game.id, "orbit");
        assert_eq!(loose.meta.game.version, "2.1.3");
        assert_eq!(loose.meta.game.tick_rate, 30.0);
        assert_eq!(loose.registry.build_number, None);
        assert!(loose.registry.get("matches").is_some());
        assert!(loose.registry.get("outdated").is_none());
        let project = crate::project::Project::open(&fixture.0)?;
        assert_eq!(project.game, loose.meta.game);
        assert!(!project.path.exists());

        fixture.put("whatever.wproject", "version=1\nid='stale'\nname='Old'\nmods=['mods/base']\n[build]\nversion='1.0.0'\ncompany='Old Studio'\nnumber=17\n");
        let selected = load()?;
        assert_eq!(selected.meta.game, loose.meta.game);
        assert_eq!(selected.registry.game, loose.registry.game);
        assert_eq!(selected.registry.build_number, Some(17));
        assert!(selected.registry.get("matches").is_some());
        assert!(selected.registry.get("outdated").is_none());
        let project = crate::project::Project::open(&fixture.0)?;
        project.save()?;
        let saved: toml::Table = toml::from_str(&std::fs::read_to_string(&project.path)?)?;
        assert_eq!(saved["schema_version"].as_integer(), Some(2));
        for key in ["game", "id", "name", "version"] {
            assert!(!saved.contains_key(key));
        }
        assert!(saved["build"].get("version").is_none());
        assert!(saved["build"].get("company").is_none());
        assert_eq!(load()?.meta.game, loose.meta.game);
        Ok(())
    }

    #[test]
    fn core_settings_validate_before_launch() {
        let fixture = Fixture::new();
        for (id, name, version, rate) in [
            ("../escape", "Game", "1.0.0", "60"),
            ("test", " ", "1.0.0", "60"),
            ("test", "Game", "invalid", "60"),
            ("test", "Game", "1.0.0", "0"),
        ] {
            fixture.put("core/mod.toml", &format!("[mod]\nid='core'\nname='{name}'\nversion='{version}'\n[game]\nid='{id}'\ntick_rate={rate}\n"));
            assert!(fixture.load(None).is_err());
        }
    }

    #[test]
    fn legacy_core_can_still_start_without_a_project() -> anyhow::Result<()> {
        let fixture = Fixture::new();
        fixture.put(
            "core/mod.toml",
            "[mod]\nid='core'\nname='Orbit'\nversion='2.0.0'\n",
        );
        fixture.put(
            "core/meta.toml",
            "[game]\nid='orbit'\nname='Old title'\ntick_rate=40\n",
        );
        let game = fixture.load(None)?;
        assert_eq!(game.mode, RuntimeMode::Client);
        assert_eq!(game.meta.game.name, "Orbit");
        assert_eq!(game.meta.game.tick_rate, 40.0);
        assert_eq!(game.registry.game, Some(("orbit".into(), "2.0.0".into())));
        Ok(())
    }
    #[test]
    fn dependencies_on_an_excluded_side_are_reported() {
        let fixture = Fixture::new();
        fixture.put(
            "client/mod.toml",
            "[mod]\nid='client'\nname='Client'\nversion='1.0.0'\nsides=['client']\n",
        );
        fixture.put("server/mod.toml","[mod]\nid='server'\nname='Server'\nversion='1.0.0'\nsides=['server']\n[dependencies]\nclient='*'\n");
        let error = fixture
            .load(Some(RuntimeMode::Server))
            .err()
            .expect("invalid dependency");
        assert!(error.to_string().contains("requires 'client'"));
    }
    #[test]
    fn side_entries_override_the_shared_fallback() {
        let manifest:crate::mods::ModManifest=toml::from_str("[mod]\nid='core'\nname='Core'\nversion='1.0.0'\n[script]\nentry='shared.ts'\nclient='client.ts'\n").expect("script config");
        let config = manifest.script.expect("script section");
        assert_eq!(config.entry_for(RuntimeMode::Client), Some("client.ts"));
        assert_eq!(config.entry_for(RuntimeMode::Server), Some("shared.ts"));
    }
}
