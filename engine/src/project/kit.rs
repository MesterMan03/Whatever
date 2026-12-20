#[cfg(not(target_os = "ios"))]
use super::deployment::copy_tree;
use anyhow::{Context, ensure};
use std::path::Path;

/// Package the player with its embedded compiler and Wasm runtime. Games contain ordinary script sources.
#[cfg(not(target_os = "ios"))]
pub fn create_runtime_kit(
    player: &Path,
    launcher: &Path,
    source: &Path,
    output: &Path,
) -> anyhow::Result<()> {
    ensure!(!output.exists(), "runtime kit destination already exists");
    if output.extension().is_some_and(|ext| ext == "zip") {
        let temp = output.with_extension(format!("stage-{}", std::process::id()));
        std::fs::create_dir(&temp)?;
        let result = (|| {
            let kit = temp.join("kit");
            create_runtime_kit(player, launcher, source, &kit)?;
            // Exclude the starter library, mod templates and editor SDK from the download.
            for name in ["resources", "mods", "sdk"] {
                std::fs::remove_dir_all(kit.join(name))?;
            }
            let zip = temp.join("kit.zip");
            archive_game(&kit, &zip, &["bin/Whatever", "bin/whatever-launcher"])?;
            std::fs::rename(zip, output)?;
            Ok(())
        })();
        let _ = std::fs::remove_dir_all(temp);
        return result;
    }
    ensure!(player.is_file(), "missing player executable");
    ensure!(launcher.is_file(), "missing launcher executable");
    for path in [
        source.join("LICENSE"),
        source.join("engine/resources/core/mod.toml"),
        source.join("runtime/dist/index.d.ts"),
    ] {
        ensure!(
            path.is_file(),
            "missing runtime kit source {}",
            path.display()
        );
    }
    // Check all inputs before creating output; leave existing inputs untouched.
    let player = player.canonicalize()?;
    let source = source.canonicalize()?;
    let absolute = std::path::absolute(output)?;
    ensure!(
        !source.join("engine/resources/core").starts_with(&absolute)
            && !absolute.starts_with(source.join("engine/resources/core")),
        "runtime kit cannot overlap core sources"
    );
    let binaries = super::installation::binary_directory(output);
    std::fs::create_dir_all(&binaries)?;
    std::fs::create_dir_all(output.join("sdk"))?;
    copy_tree(
        &player,
        &binaries.join(format!("Whatever{}", std::env::consts::EXE_SUFFIX)),
    )?;
    copy_tree(
        launcher,
        &binaries.join(format!("whatever-launcher{}", std::env::consts::EXE_SUFFIX)),
    )?;
    let libraries =
        super::installation::player_libraries(player.parent().context("player directory")?)?;
    for library in &libraries {
        copy_tree(
            library,
            &binaries.join(library.file_name().context("library filename")?),
        )?;
    }
    let origin = player.parent().context("player directory")?;
    if let Some((bridge, _, _)) = whatever_platform::gaming::steam_files(std::env::consts::OS)
        && origin.join(bridge).is_file()
    {
        copy_tree(&origin.join(bridge), &binaries.join(bridge))?;
    }
    if cfg!(all(windows, target_arch = "x86_64")) && origin.join("jsc/JavaScriptCore.dll").is_file()
    {
        super::installation::stage_jsc(origin, &binaries)?;
    }
    super::installation::write_library_manifest(&binaries, &libraries, None)?;
    std::fs::write(
        output.join("distribution.json"),
        serde_json::to_vec_pretty(
            &serde_json::json!({"format":2,"version":env!("CARGO_PKG_VERSION"),"platform":std::env::consts::OS,"architecture":std::env::consts::ARCH}),
        )?,
    )?;
    copy_tree(
        &source.join("engine/resources/core"),
        &output.join("mods/core"),
    )?;
    copy_tree(
        &source.join("engine/resources/starter"),
        &output.join("resources/starter"),
    )?;
    std::fs::create_dir_all(output.join("resources/libraries"))?;
    super::AssetLibrary::from_directory(&source.join("engine/resources/starter"))?
        .write(&output.join("resources/libraries/WhateverStarter.wasset"))?;
    copy_tree(&source.join("LICENSE"), &output.join("LICENSE"))?;
    std::fs::write(
        output.join("RUNTIME-LICENSES.md"),
        include_str!("../../resources/RUNTIME-LICENSES.md"),
    )?;
    copy_tree(
        &source.join("runtime/dist/index.d.ts"),
        &output.join("sdk/index.d.ts"),
    )?;
    Ok(())
}

/// 0.17.2 ships only the Mac editor and player. Its other downloadable
/// players are unchanged from 0.17.1. Never search for a nearby release.
pub fn published_kit_version(target: super::BuildTarget) -> &'static str {
    use super::BuildTarget::{Android, Ios, Linux, Windows};
    match (env!("CARGO_PKG_VERSION"), target) {
        ("0.17.2", Android | Ios | Linux | Windows) => "0.17.1",
        (version, _) => version,
    }
}

pub fn check_kit(root: &Path, target: super::BuildTarget) -> anyhow::Result<()> {
    let path = root.join("distribution.json");
    let info: serde_json::Value = serde_json::from_slice(
        &std::fs::read(&path)
            .with_context(|| format!("missing kit metadata {}", path.display()))?,
    )
    .context("invalid distribution.json")?;
    let version = published_kit_version(target);
    ensure!(
        info["version"] == version || info["version"] == env!("CARGO_PKG_VERSION"),
        "player kit version mismatch (expected {version}, found {})",
        info["version"]
    );
    let arch = info["architecture"].as_str().unwrap_or_default();
    ensure!(
        info["format"] == 2
            && info["platform"] == target.os()
            && (arch == target.arch() || (arch == "arm64" && target.arch() == "aarch64")),
        "expected a {} {} player kit, found {} {}",
        target.os(),
        target.arch(),
        info["platform"],
        arch
    );
    Ok(())
}

/// Write a staged game with portable paths and explicit Unix executable permissions.
#[cfg(not(target_os = "ios"))]
pub fn archive_game(root: &Path, output: &Path, executables: &[&str]) -> anyhow::Result<()> {
    use std::{
        fs,
        io::{BufWriter, Write},
    };
    use zip::{ZipWriter, write::SimpleFileOptions};
    let mut pending = vec![root.to_owned()];
    let mut zip = ZipWriter::new(BufWriter::new(fs::File::create_new(output)?));
    while let Some(dir) = pending.pop() {
        for entry in fs::read_dir(dir)? {
            let entry = entry?;
            let path = entry.path();
            if path == output {
                continue;
            }
            if entry.file_type()?.is_dir() {
                pending.push(path);
                continue;
            }
            ensure!(
                entry.file_type()?.is_file(),
                "cannot archive a symbolic link"
            );
            let name = path
                .strip_prefix(root)?
                .to_str()
                .context("non-UTF8 game filename")?
                .replace('\\', "/");
            let mode = if executables.contains(&name.as_str()) {
                0o755
            } else {
                0o644
            };
            zip.start_file(name, SimpleFileOptions::default().unix_permissions(mode))?;
            std::io::copy(&mut fs::File::open(path)?, &mut zip)?;
        }
    }
    zip.finish()?.flush()?;
    Ok(())
}
