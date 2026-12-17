//! Local Steamworks SDK selection. Read exactly one fixed redistributable.
//! Neither projects nor game scripts can point the loader at a native library.
use anyhow::{Context, Result, ensure};
use std::{
    fs,
    io::Read,
    path::{Path, PathBuf},
};
use whatever_platform::gaming::steam_files;

const MAX_SIZE: u64 = 16 * 1024 * 1024;

pub fn resolve(selected: Option<&Path>) -> Option<PathBuf> {
    selected.map(Path::to_owned).or_else(|| {
        std::env::var_os("WHATEVER_STEAM_SDK_ZIP")
            .or_else(|| std::env::var_os("STEAM_SDK_LOCATION"))
            .map(PathBuf::from)
    })
}

pub fn read_api(sdk: &Path, os: &str) -> Result<Vec<u8>> {
    ensure!(
        sdk.is_absolute(),
        "The Steamworks SDK path must be absolute"
    );
    let (_, folder, name) = steam_files(os).context("Unsupported Steam target")?;
    let relative = format!("redistributable_bin/{folder}/{name}");
    let read = |file: &mut dyn Read, len: u64| -> Result<Vec<u8>> {
        ensure!(
            (1..=MAX_SIZE).contains(&len),
            "Invalid Steam redistributable size"
        );
        let mut bytes = Vec::with_capacity(len as usize);
        file.take(len + 1).read_to_end(&mut bytes)?;
        ensure!(
            bytes.len() as u64 == len,
            "Incorrect Steam redistributable size"
        );
        Ok(bytes)
    };
    if sdk.is_dir() {
        let root = if sdk.join("redistributable_bin").is_dir() {
            sdk.to_owned()
        } else {
            sdk.join("sdk")
        };
        let path = root.join(&relative);
        let meta = fs::symlink_metadata(&path)
            .with_context(|| format!("Missing Steam redistributable {}", path.display()))?;
        ensure!(
            meta.is_file(),
            "Expected an ordinary file at {}",
            path.display()
        );
        read(&mut fs::File::open(&path)?, meta.len())
    } else {
        let file = fs::File::open(sdk)
            .with_context(|| format!("Open Steamworks SDK {}", sdk.display()))?;
        let mut zip = zip::ZipArchive::new(file)
            .context("Choose Valve's original ZIP or extracted sdk folder")?;
        let path = format!("sdk/{relative}");
        let mut member = zip
            .by_name(&path)
            .with_context(|| format!("Missing {path} in Steamworks SDK"))?;
        ensure!(
            member.is_file() && !member.is_symlink(),
            "Invalid Steam redistributable"
        );
        let size = member.size();
        read(&mut member, size)
    }
}

/// Cache a content-addressed redistributable outside the project. Updating
/// the chosen SDK never overwrites a DLL still mapped by another preview.
pub fn prepare_play(sdk: &Path, cache: &Path, os: &str) -> Result<PathBuf> {
    use sha2::{Digest, Sha256};
    let bytes = read_api(sdk, os)?;
    let (_, folder, name) = steam_files(os).context("Unsupported Steam target")?;
    let root = cache.join(format!("{:x}", Sha256::digest(&bytes)));
    let dir = root.join("redistributable_bin").join(folder);
    let path = dir.join(name);
    fs::create_dir_all(&dir)?;
    if !fs::symlink_metadata(&path).is_ok_and(|m| m.is_file() && m.len() == bytes.len() as u64)
        || fs::read(&path)? != bytes
    {
        crate::sandbox::atomic_write(&path, &bytes)?;
    }
    Ok(root)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::project::BuildSettings;
    use std::io::Write;

    #[test]
    fn editor_sdk_is_local_and_never_accepted_from_a_project() -> Result<()> {
        let path = std::env::temp_dir().join("private-sdk.zip");
        let build = BuildSettings {
            steam_sdk: Some(path.clone()),
            ..Default::default()
        };
        assert_eq!(resolve(build.steam_sdk.as_deref()), Some(path));
        assert!(!toml::to_string(&build)?.contains("steam_sdk"));
        assert!(toml::from_str::<BuildSettings>("steam_sdk = 'untrusted'").is_err());
        assert!(read_api(Path::new("mods/core"), "windows").is_err());
        Ok(())
    }

    #[test]
    fn zip_folder_and_preview_use_only_the_requested_redistributable() -> Result<()> {
        let dir = std::env::temp_dir().join(format!("whatever-steam-sdk-{}", std::process::id()));
        fs::create_dir(&dir)?;
        let archive = dir.join("Valve SDK.zip");
        let mut zip = zip::ZipWriter::new(fs::File::create_new(&archive)?);
        for (name, value) in [
            ("sdk/redistributable_bin/win64/steam_api64.dll", "windows"),
            ("sdk/redistributable_bin/linux64/libsteam_api.so", "linux"),
            ("sdk/redistributable_bin/win64/steam_appid.txt", "480"),
            ("../ignore", "never extract this"),
        ] {
            zip.start_file(name, zip::write::SimpleFileOptions::default())?;
            zip.write_all(value.as_bytes())?;
        }
        drop(zip.finish()?);
        assert_eq!(read_api(&archive, "linux")?, b"linux");
        assert!(read_api(&archive, "macos").is_err());
        let cache = dir.join("preview");
        let sdk = prepare_play(&archive, &cache, "windows")?;
        assert_eq!(read_api(&sdk, "windows")?, b"windows");
        assert!(
            !sdk.join("redistributable_bin/win64/steam_appid.txt")
                .exists()
        );
        assert!(read_api(&sdk, "linux").is_err());
        fs::write(
            sdk.join("redistributable_bin/win64/steam_api64.dll"),
            b"changed",
        )?;
        assert_eq!(prepare_play(&archive, &cache, "windows")?, sdk);
        assert_eq!(read_api(&sdk, "windows")?, b"windows");
        fs::remove_dir_all(dir)?;
        Ok(())
    }
}
