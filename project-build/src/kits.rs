//! Exact release assets only. Local paths are explicitly selected by the user, never by a game.
use anyhow::{Context, Result, ensure};
use std::{
    fs,
    path::{Path, PathBuf},
    process::Command,
};
use whatever_engine::project::{self, BuildTarget, RuntimeFiles};
use whatever_platform::{NativePlatform, Platform};

pub const VERSION: &str = env!("CARGO_PKG_VERSION");

pub(super) struct Stage(pub PathBuf);
impl Stage {
    pub fn new(parent: &Path) -> Result<Self> {
        let prefix = format!(
            ".whatever-stage-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)?
                .as_nanos()
        );
        Self::create(parent, &prefix)
    }

    fn create(parent: &Path, prefix: &str) -> Result<Self> {
        // Concurrent exports can observe the same clock tick. Only own a directory
        // after creating it exclusively, so cleanup never touches another export.
        for attempt in 0..64 {
            let path = parent.join(format!("{prefix}-{attempt}"));
            match fs::create_dir(&path) {
                Ok(()) => return Ok(Self(path)),
                Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => continue,
                Err(e) => return Err(e).context("create player staging directory"),
            }
        }
        anyhow::bail!("could not reserve a unique player staging directory")
    }
}
impl Drop for Stage {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

pub(super) struct Kit {
    pub root: PathBuf,
    _stage: Option<Stage>,
}

fn validate(path: &Path, target: BuildTarget) -> Result<()> {
    match target {
        BuildTarget::Android | BuildTarget::Ios => {
            project::check_kit(path, target)?;
            for name in if target == BuildTarget::Android {
                &[
                    "arm64-v8a/libwhatever_mobile.so",
                    "x86_64/libwhatever_mobile.so",
                ][..]
            } else if path.join("libwhatever_mobile.a").is_file() {
                &["libwhatever_mobile.a"][..]
            } else {
                &["source.zip"][..]
            } {
                ensure!(path.join(name).is_file(), "missing player library {name}");
            }
        }
        _ => {
            RuntimeFiles::from_bundle(path, target)?;
        }
    }
    Ok(())
}

fn unpack(archive: &Path, root: &Path, target: BuildTarget) -> Result<()> {
    let mut zip = zip::ZipArchive::new(fs::File::open(archive)?).context("open player ZIP")?;
    ensure!(zip.len() <= 4096, "too many files in player ZIP");
    let mut remaining = 2_u64 * 1024 * 1024 * 1024;
    for i in 0..zip.len() {
        let mut file = zip.by_index(i)?;
        let name = file.enclosed_name().context("invalid kit path")?;
        ensure!(
            !file.is_symlink()
                && !file.name().contains(['\\', ':'])
                && name
                    .components()
                    .all(|c| matches!(c, std::path::Component::Normal(_))),
            "invalid path in player ZIP"
        );
        if file.is_dir() {
            continue;
        }
        let path = root.join(name);
        fs::create_dir_all(path.parent().context("kit directory")?)?;
        let mut out = fs::File::create_new(&path)?;
        use std::io::Read;
        let size = std::io::copy(&mut (&mut file).take(remaining + 1), &mut out)?;
        remaining = remaining
            .checked_sub(size)
            .context("player ZIP exceeds 2 GiB")?;
        ensure!(size == file.size(), "incomplete ZIP entry");
    }
    validate(root, target)
}

fn asset(target: BuildTarget) -> String {
    let arch = if target.arch() == "aarch64" {
        "arm64"
    } else {
        target.arch()
    };
    format!("WhateverPlayer-{}-{arch}", target.os())
}

pub(super) fn resolve(
    target: BuildTarget,
    local: Option<&Path>,
    progress: &mut impl FnMut(String),
) -> Result<Kit> {
    if let Some(path) = local {
        let path = path.canonicalize().context("open local player kit")?;
        progress(format!("Checking local {} player kit…", target.label()));
        if path.is_file() {
            let stage = Stage::new(&std::env::temp_dir())?;
            unpack(&path, &stage.0, target)?;
            return Ok(Kit {
                root: stage.0.clone(),
                _stage: Some(stage),
            });
        }
        validate(&path, target)?;
        return Ok(Kit {
            root: path,
            _stage: None,
        });
    }
    let name = asset(target);
    let version = project::published_kit_version(target);
    let parent = NativePlatform::cache_dir()
        .context("missing user cache directory")?
        .join("Whatever/players")
        .join(version);
    let root = parent.join(&name);
    if !root.exists() {
        fs::create_dir_all(&parent)?;
        let stage = Stage::new(&parent)?;
        let archive = stage.0.join("download.zip");
        let url = format!(
            "https://github.com/MesterMan03/Whatever/releases/download/v{version}/{name}.zip"
        );
        progress(format!("Downloading {url}"));
        let result = whatever_platform::tooling::background_command(&mut Command::new("curl"))
            .args([
                "-q",
                "--fail",
                "--silent",
                "--show-error",
                "--location",
                "--proto",
                "=https",
                "--connect-timeout",
                "15",
                "--max-time",
                "600",
                "--max-filesize",
                "1073741824",
                "--output",
            ])
            .arg(project::portable_path(&archive))
            .arg(&url)
            .output()
            .context(
                "could not run curl to download the player. Install curl or choose a local kit",
            )?;
        ensure!(
            result.status.success(),
            "Cannot download {name} for v{version}. Check that the release is published or choose a matching local kit. {}",
            String::from_utf8_lossy(&result.stderr).trim()
        );
        let extracted = stage.0.join("kit");
        unpack(&archive, &extracted, target)?;
        if let Err(error) = fs::rename(&extracted, &root)
            && !root.is_dir()
        {
            return Err(error.into());
        }
    }
    validate(&root, target)?;
    progress(format!("Using {name} v{version}"));
    Ok(Kit {
        root: root.canonicalize()?,
        _stage: None,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Write;
    use zip::write::SimpleFileOptions;

    #[test]
    fn simultaneous_stages_keep_separate_files_and_cleanup() -> Result<()> {
        let parent = Stage::new(&std::env::temp_dir())?;
        let first = Stage::create(&parent.0, "same-tick")?;
        fs::write(first.0.join("player"), "first")?;
        let second = Stage::create(&parent.0, "same-tick")?;
        assert_ne!(first.0, second.0);
        let second_path = second.0.clone();
        drop(second);
        assert!(!second_path.try_exists()?);
        assert_eq!(fs::read_to_string(first.0.join("player"))?, "first");
        Ok(())
    }

    #[test]
    fn exact_release_names() {
        for (target, name) in [
            (BuildTarget::Macos, "macos-arm64"),
            (BuildTarget::Linux, "linux-x86_64"),
            (BuildTarget::Windows, "windows-x86_64"),
            (BuildTarget::Android, "android-universal"),
            (BuildTarget::Ios, "ios-arm64"),
        ] {
            assert_eq!(asset(target), format!("WhateverPlayer-{name}"));
            assert_eq!(target.os().parse::<BuildTarget>().expect("target"), target);
        }
    }

    #[test]
    fn accepts_only_matching_kits_before_export() -> Result<()> {
        let temp = Stage::new(&std::env::temp_dir())?;
        let root = temp.0.join("kit");
        fs::create_dir_all(root.join("bin"))?;
        for file in ["bin/Whatever", "bin/whatever-launcher", "LICENSE"] {
            fs::write(root.join(file), "fixture")?;
        }
        fs::write(
            root.join("bin/native-libraries.json"),
            r#"{"format":1,"player":[]}"#,
        )?;
        let metadata = |version: &str| {
            fs::write(root.join("distribution.json"),
            serde_json::json!({"format":2,"version":version,"platform":"linux","architecture":"x86_64"}).to_string())
        };
        metadata("0.0.0")?;
        assert!(validate(&root, BuildTarget::Linux).is_err());
        metadata(project::published_kit_version(BuildTarget::Linux))?;
        validate(&root, BuildTarget::Linux)?;
        assert_eq!(project::published_kit_version(BuildTarget::Macos), VERSION);
        metadata(VERSION)?;
        assert!(validate(&root, BuildTarget::Macos).is_err());
        validate(&root, BuildTarget::Linux)?;
        let archive = temp.0.join("player.zip");
        project::archive_game(&root, &archive, &[])?;
        let kit = resolve(BuildTarget::Linux, Some(&archive), &mut |_| {})?;
        assert_eq!(
            fs::read_to_string(kit.root.join("bin/Whatever"))?,
            "fixture"
        );
        Ok(())
    }

    #[test]
    fn reject_escaping_zip_entry() -> Result<()> {
        let temp = Stage::new(&std::env::temp_dir())?;
        let archive = temp.0.join("malformed.zip");
        let mut zip = zip::ZipWriter::new(fs::File::create_new(&archive)?);
        zip.start_file("../outside", SimpleFileOptions::default())?;
        zip.write_all(b"no")?;
        zip.finish()?;
        assert!(unpack(&archive, &temp.0.join("extract"), BuildTarget::Android).is_err());
        assert!(!temp.0.join("outside").exists());
        Ok(())
    }
}
