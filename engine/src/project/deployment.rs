use super::{BuildTarget, Distribution, Project, ScriptVm};
use anyhow::{Context, ensure};
use std::path::{Path, PathBuf};

pub struct RuntimeFiles {
    pub player: PathBuf,
    pub launcher: PathBuf,
    pub libraries: Option<PathBuf>,
    pub license: PathBuf,
}
impl RuntimeFiles {
    pub fn from_bundle(root: &Path, target: BuildTarget) -> anyhow::Result<Self> {
        ensure!(
            matches!(
                target,
                BuildTarget::Desktop
                    | BuildTarget::Windows
                    | BuildTarget::Macos
                    | BuildTarget::Linux
            ),
            "expected a desktop player kit"
        );
        super::kit::check_kit(root, target)?;
        let suffix = target.suffix();
        let binaries = super::installation::binary_directory(root);
        // Only the running editor may use a sibling code directory. Imported
        // player kits must still resolve every file inside their own root.
        #[cfg(target_os = "macos")]
        let binaries = if root.ends_with("Contents/Resources")
            && super::distribution_root()?.as_deref() == Some(root)
        {
            root.with_file_name("MacOS")
        } else {
            binaries
        };
        ensure!(
            super::installation::player_manifest(&binaries).is_file(),
            "missing player library manifest"
        );
        let files = Self {
            player: binaries.join(format!("Whatever{suffix}")),
            launcher: binaries.join(format!("whatever-launcher{suffix}")),
            libraries: Some(binaries),
            license: root.join("LICENSE"),
        };
        files.validate()?;
        Ok(files)
    }
    pub fn validate(&self) -> anyhow::Result<()> {
        for path in [&self.player, &self.launcher, &self.license] {
            ensure!(
                path.is_file(),
                "editor support file is missing: {}",
                super::display_path(path)
            );
        }
        Ok(())
    }
}

pub(crate) fn copy_tree(source: &Path, destination: &Path) -> anyhow::Result<()> {
    let metadata = std::fs::symlink_metadata(source)?;
    ensure!(
        !metadata.file_type().is_symlink(),
        "export does not follow links: {}",
        source.display()
    );
    if metadata.is_file() {
        if let Some(parent) = destination.parent() {
            std::fs::create_dir_all(parent)?;
        }
        std::fs::copy(source, destination)?;
    } else if metadata.is_dir() {
        std::fs::create_dir_all(destination)?;
        let mut entries = std::fs::read_dir(source)?.collect::<Result<Vec<_>, _>>()?;
        entries.sort_by_key(|entry| entry.file_name());
        for entry in entries {
            if [".git", ".whatever", "node_modules", "logs", ".DS_Store"]
                .iter()
                .any(|skip| entry.file_name() == *skip)
            {
                continue;
            }
            copy_tree(&entry.path(), &destination.join(entry.file_name()))?;
        }
    }
    Ok(())
}

pub fn launcher_name(name: &str) -> anyhow::Result<String> {
    launcher_for(name, BuildTarget::Desktop)
}

fn launcher_for(name: &str, target: BuildTarget) -> anyhow::Result<String> {
    let safe: String = name
        .trim()
        .chars()
        .map(|c| {
            if c.is_control() || "<>:\"/\\|?*".contains(c) {
                '_'
            } else {
                c
            }
        })
        .collect();
    let safe = safe.trim_end_matches([' ', '.']);
    ensure!(!safe.is_empty(), "project name cannot be empty");
    let base = safe.split('.').next().unwrap_or(safe).to_ascii_uppercase();
    let reserved = ["CON", "PRN", "AUX", "NUL"].contains(&base.as_str())
        || (base.len() == 4
            && (base.starts_with("COM") || base.starts_with("LPT"))
            && matches!(base.as_bytes()[3], b'1'..=b'9'));
    Ok(format!(
        "{}{safe}{}",
        if reserved { "_" } else { "" },
        target.suffix()
    ))
}

/// Advanced tooling entry point for an explicitly supplied engine distribution.
pub fn export(project: &Project, runtime: &Path, destination: &Path) -> anyhow::Result<PathBuf> {
    export_files(
        project,
        &RuntimeFiles::from_bundle(runtime, project.build.target)?,
        destination,
    )
}

pub fn export_files(
    project: &Project,
    files: &RuntimeFiles,
    destination: &Path,
) -> anyhow::Result<PathBuf> {
    ensure!(
        project.distribution() != Distribution::MicrosoftStore,
        "Microsoft Store packages require the project build service"
    );
    export_files_with(project, files, destination, |_, _| Ok(()))
}

/// Run the platform packager on the complete desktop layout before replacing a
/// previous build. Failed packaging leaves the destination and counter intact.
pub fn export_files_with(
    project: &Project,
    files: &RuntimeFiles,
    destination: &Path,
    finish: impl FnOnce(&Path, &str) -> anyhow::Result<()>,
) -> anyhow::Result<PathBuf> {
    let project = project.for_build()?;
    let target = project.build.target;
    ensure!(
        project.build.script_vm == ScriptVm::Wasm || target.supports_jsc(),
        "This player does not support JavaScriptCore"
    );
    files.validate()?;
    let game_executable = launcher_for(&project.name, target)?;
    let destination = std::path::absolute(destination)?;
    let parent = destination
        .parent()
        .context("build destination needs a parent directory")?
        .canonicalize()
        .context("build parent directory must already exist")?;
    let destination = parent.join(destination.file_name().context("build folder name")?);
    let manifests = project.manifests()?;
    for source in manifests
        .iter()
        .map(|(root, _)| root)
        .chain([&files.player, &files.launcher])
    {
        let source = source.canonicalize()?;
        ensure!(
            !destination.starts_with(&source) && !source.starts_with(&destination),
            "build destination cannot overlap the project mods or editor installation"
        );
    }
    if destination.exists() {
        ensure!(
            !std::fs::symlink_metadata(&destination)?
                .file_type()
                .is_symlink()
                && destination.is_dir(),
            "build destination must be an ordinary folder"
        );
        let empty = std::fs::read_dir(&destination)?.next().is_none();
        let owned = destination.join("build.json").is_file()
            && destination.join("whatever.wproject").is_file()
            && (destination.join("bin").is_dir() || destination.join("engine").is_dir());
        ensure!(
            empty || owned,
            "choose an empty folder or a previous Whatever build; this folder contains other files"
        );
    }
    let stage = parent.join(format!(
        ".whatever-export-{}-{}",
        std::process::id(),
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)?
            .as_nanos()
    ));
    std::fs::create_dir(&stage)?;
    // This guard only removes the exact staging folder created above, under the checked parent.
    struct Stage(PathBuf);
    impl Drop for Stage {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }
    let _stage_guard = Stage(stage.clone());
    copy_tree(&files.launcher, &stage.join(&game_executable))?;
    let suffix = target.suffix();
    copy_tree(
        &files.player,
        &stage.join("bin").join(format!("Whatever{suffix}")),
    )?;
    let mut dependencies = Vec::new();
    if let Some(libraries) = &files.libraries {
        dependencies = super::installation::player_libraries(libraries)?;
        for library in &dependencies {
            copy_tree(
                library,
                &stage
                    .join("bin")
                    .join(library.file_name().context("library filename")?),
            )?;
        }
    }
    #[cfg(not(target_os = "ios"))]
    if let Some(app) = project.platform.steam.app_id
        && let Some((bridge, _, sdk)) = whatever_platform::gaming::steam_files(target.os())
    {
        let source = files.player.with_file_name(bridge);
        let bin = stage.join("bin");
        copy_tree(&source, &bin.join(bridge))
            .with_context(|| format!("missing {bridge} in the player kit"))?;
        let path = super::steam_sdk::resolve(project.build.steam_sdk.as_deref())
            .context("Choose the Steamworks SDK in Build, or set STEAM_SDK_LOCATION or WHATEVER_STEAM_SDK_ZIP")?;
        let bytes = super::steam_sdk::read_api(&path, target.os())?;
        std::fs::write(bin.join(sdk), bytes)?;
        std::fs::write(stage.join("steam_appid.txt"), format!("{app}\n"))?;
        dependencies.extend([bin.join(bridge), bin.join(sdk)]);
    }
    if target.os() == "windows" && project.build.script_vm == ScriptVm::JscTrusted {
        super::installation::stage_jsc(
            files.player.parent().context("missing player directory")?,
            &stage.join("bin"),
        )?;
    }
    super::installation::write_library_manifest(
        &stage.join("bin"),
        &dependencies,
        Some((project.build.script_vm, target)),
    )?;
    copy_tree(&files.license, &stage.join("LICENSE"))?;
    std::fs::write(
        stage.join("RUNTIME-LICENSES.md"),
        include_str!("../../resources/RUNTIME-LICENSES.md"),
    )?;
    super::branding::brand(&project, &stage.join(&game_executable), &stage)?;
    let mut deployed = Project {
        version: 1,
        id: project.game_id(),
        name: project.name.clone(),
        mods: Vec::new(),
        build: project.build.clone(),
        platform: project.platform.for_export(target, project.distribution()),
        path: stage.join("whatever.wproject"),
    };
    deployed.build.icon = Some("branding/icon.png".into());
    let mut versions = std::collections::BTreeMap::new();
    for (root, manifest) in manifests {
        let relative = format!("mods/{}", manifest.meta.id);
        copy_tree(&root, &stage.join(&relative))?;
        deployed.mods.push(relative);
        versions.insert(manifest.meta.id, manifest.meta.version);
    }
    write_game_meta(&project, &stage)?;
    deployed.mods.sort();
    crate::packing::bake_script_cache(&project, &stage)?;
    crate::packing::pack_stage(&deployed)?;
    deployed.build.packed = true;
    deployed.save()?;
    deployed.validate()?;
    std::fs::write(
        stage.join("build.json"),
        serde_json::to_vec_pretty(&serde_json::json!({
            "game": {"id":project.game_id(),"name":project.name}, "version": 1, "engine_version": env!("CARGO_PKG_VERSION"),
            "sub_platform": project.distribution().id(), "build_number": project.build_number(), "os": target.os(), "arch": target.arch(), "mods": versions,
            "script_vm": project.build.script_vm
        }))?,
    )?;
    if project.distribution() == Distribution::AppStore {
        ensure!(
            target.os() == "macos"
                && !project.build.encrypt_packs
                && project.platform.steam.app_id.is_none(),
            "App Store requires an unencrypted macOS export without Steam"
        );
    }
    if target.os() == "macos" {
        super::macos::write_project(&project, &stage)?;
    }
    if target.suffix().is_empty() {
        #[cfg(unix)]
        for file in [stage.join(&game_executable), stage.join("bin/Whatever")] {
            use std::os::unix::fs::PermissionsExt;
            std::fs::set_permissions(file, std::fs::Permissions::from_mode(0o755))?;
        }
        // NTFS has no Unix execute bit. Include a transfer archive with both modes set.
        #[cfg(windows)]
        {
            super::kit::archive_game(
                &stage,
                &stage.join(format!("{game_executable}.zip")),
                &[&game_executable, "bin/Whatever"],
            )?;
        }
    }
    finish(&stage, &game_executable)?;
    publish(&stage, &destination)?;
    Ok(destination)
}

pub(crate) fn write_game_meta(project: &Project, stage: &Path) -> anyhow::Result<()> {
    let meta_path = stage.join("mods/core/meta.toml");
    let mut meta: toml::Value = if meta_path.is_file() {
        toml::from_str(&std::fs::read_to_string(&meta_path)?)?
    } else {
        toml::Value::Table(Default::default())
    };
    if meta.get("game").is_none() {
        meta["game"] = toml::Value::Table(Default::default());
    }
    meta["game"]["id"] = toml::Value::String(project.game_id());
    meta["game"]["name"] = toml::Value::String(project.name.clone());
    std::fs::write(meta_path, toml::to_string_pretty(&meta)?)?;
    Ok(())
}

pub fn publish(stage: &Path, destination: &Path) -> anyhow::Result<()> {
    let backup = stage.with_extension("previous");
    let replacing = destination.exists();
    if replacing {
        std::fs::rename(destination, &backup).context("move previous build aside")?;
    }
    if let Err(error) = std::fs::rename(stage, destination) {
        if replacing {
            std::fs::rename(&backup, destination).context("restore previous build")?;
        }
        return Err(error).context("publish completed build folder");
    }
    if replacing {
        std::fs::remove_dir_all(&backup).context("remove previous build backup")?;
    }
    Ok(())
}
