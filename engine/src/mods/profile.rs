//! Native user data lives outside the installation. Keep executable packages
//! and script-writable files in separate subtrees, including during upgrades.
use super::{GameInfo, ModRegistry};
use crate::sandbox::{resolved_path, valid_storage_id};
use anyhow::{Context, Result, ensure};
use std::{
    fs, io,
    path::{Path, PathBuf},
};
use whatever_platform::{NativePlatform, Platform};

pub(super) fn validate_identity(company: &str, id: &str) -> Result<()> {
    ensure!(valid_storage_id(id), "invalid game ID");
    crate::packing::portable(id)?;
    if !company.is_empty() {
        ensure!(!company.contains('/'), "company must be one folder name");
        crate::packing::portable(company).context("invalid company folder name")?;
    }
    Ok(())
}

fn local_data() -> Result<PathBuf> {
    NativePlatform::local_data().context("could not determine local data directory")
}

impl GameInfo {
    fn profile(&self, base: &Path) -> Result<PathBuf> {
        validate_identity(&self.company, &self.id)?;
        // Never reinterpret a pre-upgrade mod's writable "mods" directory
        // under Whatever/<id> as an executable package directory.
        let company = if self.company.is_empty() || self.company.eq_ignore_ascii_case("Whatever") {
            "Whatever Games"
        } else {
            &self.company
        };
        fs::create_dir_all(base)?;
        directory(&directory(base, company)?, &self.id)
    }

    pub(crate) fn asset_cache(&self) -> Result<PathBuf> {
        directory(
            &directory(&self.profile(&local_data()?)?, "cache")?,
            "assets",
        )
    }

    pub fn user_mods_dir(&self) -> Result<PathBuf> {
        directory(&self.profile(&local_data()?)?, "mods")
    }

    #[cfg(not(target_arch = "wasm32"))]
    pub(crate) fn mod_files_dir(&self, owner: &str) -> Result<PathBuf> {
        ensure!(valid_storage_id(owner), "invalid mod ID");
        crate::packing::portable(owner)?;
        directory(&directory(&self.profile(&local_data()?)?, "files")?, owner)
    }

    fn prepare_at(&self, base: &Path, install: Option<&Path>) -> Result<PathBuf> {
        let root = self.profile(base)?;
        let files = directory(&root, "files")?;
        let mods = directory(&root, "mods")?;
        let files_marker = root.join(".imported-files");
        if !files_marker.try_exists()? {
            let old = base.join("Whatever");
            let from = old.join(&self.id);
            if plain_dir(&old)? && plain_dir(&from)? {
                for entry in fs::read_dir(from)? {
                    let entry = entry?;
                    if entry.file_name().to_str().is_some_and(valid_storage_id)
                        && plain_dir(&entry.path())?
                    {
                        copy_missing(&entry.path(), &files.join(entry.file_name()))?;
                    }
                }
            }
            mark_imported(&files_marker)?;
        }

        // Check the old installation only once. A deleted package must stay
        // deleted even when the game is launched from its original location.
        let mods_marker = root.join(".imported-mods");
        if let Some(install) = install
            && !mods_marker.try_exists()?
        {
            for legacy in ["mods_user", "user_mods"] {
                let from = install.join(legacy);
                if !plain_dir(&from)? {
                    continue;
                }
                for entry in fs::read_dir(from)? {
                    let entry = entry?;
                    let target = mods.join(entry.file_name());
                    if user_mod(&entry.path())? && !target.try_exists()? {
                        copy_missing(&entry.path(), &target)?;
                    }
                }
            }
            mark_imported(&mods_marker)?;
        }
        Ok(mods)
    }

    /// The player and Studio workspace previews share installed dependencies.
    /// Game builds and exports use only their declared base mods.
    pub(crate) fn add_installed_mods(
        &self,
        install: Option<&Path>,
        roots: &mut Vec<PathBuf>,
        registry: &mut ModRegistry,
    ) -> Result<()> {
        // Unit tests exercise prepare_at with private temporary directories.
        let Some(base) = NativePlatform::local_data().filter(|_| !cfg!(test)) else {
            return Ok(());
        };
        let mods = self
            .prepare_at(&base, install)
            .with_context(|| format!("preparing user data for {}", self.id))?;
        for entry in fs::read_dir(mods)? {
            let path = entry?.path();
            if user_mod(&path)? {
                let path = resolved_path(&path)?;
                if !roots.contains(&path) {
                    registry.installed.insert(path.clone());
                    roots.push(path);
                }
            }
        }
        Ok(())
    }
}

fn mark_imported(path: &Path) -> io::Result<()> {
    match fs::File::create_new(path) {
        Ok(_) => Ok(()),
        Err(e) if e.kind() == io::ErrorKind::AlreadyExists => Ok(()),
        Err(e) => Err(e),
    }
}

fn user_mod(path: &Path) -> Result<bool> {
    let kind = fs::symlink_metadata(path)?.file_type();
    Ok(
        kind.is_file() && path.extension().is_some_and(|e| e == "wmod")
            || kind.is_dir()
                && path.join("mod.wproject").is_file()
                && path.join("mod.toml").is_file(),
    )
}

fn plain_dir(path: &Path) -> io::Result<bool> {
    match fs::symlink_metadata(path) {
        Ok(meta) => Ok(meta.is_dir()),
        Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(false),
        Err(e) => Err(e),
    }
}

// Check every ancestor before creating children. In particular, a link from
// files/<owner> to the sibling mods directory must never become a save root.
fn directory(parent: &Path, name: &str) -> Result<PathBuf> {
    let path = parent.join(name);
    if !plain_dir(&path)? {
        fs::create_dir(&path)
            .or_else(|e| if plain_dir(&path)? { Ok(()) } else { Err(e) })
            .with_context(|| format!("creating {}", path.display()))?;
    }
    Ok(path)
}

fn copy_missing(from: &Path, to: &Path) -> Result<()> {
    let kind = fs::symlink_metadata(from)?.file_type();
    if kind.is_dir() {
        if !plain_dir(to)? {
            fs::create_dir(to)?;
        }
        for item in fs::read_dir(from)? {
            let entry = item?;
            copy_missing(&entry.path(), &to.join(entry.file_name()))?;
        }
    } else if kind.is_file() {
        let mut source = fs::File::open(from)?;
        let mut target = match fs::File::create_new(to) {
            Ok(file) => file,
            Err(e) if e.kind() == io::ErrorKind::AlreadyExists => return Ok(()),
            Err(e) => return Err(e.into()),
        };
        if let Err(e) = io::copy(&mut source, &mut target) {
            drop(target);
            let _ = fs::remove_file(to);
            return Err(e.into());
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn imports_once_and_preserves_existing_files_and_packages() -> Result<()> {
        let base = std::env::temp_dir().join(format!("whatever-profile-{}", std::process::id()));
        fs::create_dir(&base)?;
        let install = base.join("game");
        let game = GameInfo {
            id: "orbit".into(),
            company: "Night Studio".into(),
            ..Default::default()
        };
        let root = base.join("Night Studio/orbit");
        let old = base.join("Whatever/orbit/core");
        let saves = root.join("files/core");
        let mods = root.join("mods");
        for dir in [
            &old.join("cases"),
            &saves,
            &mods,
            &install.join("mods_user/preview"),
            &install.join("user_mods"),
        ] {
            fs::create_dir_all(dir)?;
        }
        fs::write(old.join("cases/save"), "save")?;
        fs::write(old.join("prefs"), "old")?;
        fs::write(saves.join("prefs"), "new")?;
        fs::write(install.join("mods_user/a.wmod"), "old package")?;
        fs::write(mods.join("a.wmod"), "new package")?;
        fs::write(install.join("mods_user/preview/mod.toml"), "manifest")?;
        fs::write(install.join("mods_user/preview/mod.wproject"), "workspace")?;
        fs::write(install.join("user_mods/b.wmod"), "another package")?;
        fs::write(install.join("mods_user/unrelated"), "")?;
        assert_eq!(game.prepare_at(&base, Some(&install))?, mods);
        assert_eq!(fs::read_to_string(saves.join("cases/save"))?, "save");
        assert_eq!(fs::read_to_string(old.join("cases/save"))?, "save");
        assert_eq!(fs::read_to_string(saves.join("prefs"))?, "new");
        assert_eq!(fs::read_to_string(mods.join("a.wmod"))?, "new package");
        assert!(mods.join("preview/mod.wproject").is_file());
        assert!(!mods.join("unrelated").exists());
        fs::remove_file(mods.join("b.wmod"))?;
        fs::remove_file(saves.join("cases/save"))?;
        fs::write(install.join("mods_user/late.wmod"), "")?;
        game.prepare_at(&base, Some(&install))?;
        assert!(!mods.join("b.wmod").exists());
        assert!(!mods.join("late.wmod").exists());
        assert!(!saves.join("cases/save").exists());
        fs::remove_dir_all(base)?;
        Ok(())
    }

    #[test]
    fn company_is_a_single_portable_component() {
        for company in ["..", "../outside", "A/B", r"A\B", "A:B", "A.", "NUL"] {
            assert!(validate_identity(company, "orbit").is_err());
        }
        assert!(validate_identity("Night Studio", "orbit").is_ok());
    }
}
