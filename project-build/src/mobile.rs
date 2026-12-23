use crate::kits::{self, Stage};
use anyhow::{Context, Result, ensure};
use std::{
    fs,
    path::{Path, PathBuf},
};
use whatever_engine::project::{self, BuildTarget, Project};

pub(super) fn xml(s: &str) -> String {
    s.replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
        .replace('"', "&quot;")
        .replace('\'', "&apos;")
}

pub(super) fn export(
    project: &Project,
    local: Option<&Path>,
    output: &Path,
    mut progress: impl FnMut(String),
) -> Result<PathBuf> {
    let target = project.build.target;
    ensure!(
        !project.build.encrypt_packs,
        "disable password protection for mobile builds"
    );
    let id = project.game_id();
    ensure!(
        whatever_engine::sandbox::valid_storage_id(&id),
        "invalid game ID"
    );
    let version = semver::Version::parse(&project.game.version).context("invalid game version")?;
    let android = (target == BuildTarget::Android)
        .then(|| crate::android::Metadata::new(project, &version))
        .transpose()?;
    let kit = kits::resolve(target, local, &mut progress)?;
    if target == BuildTarget::Android {
        crate::android::check_runtime(&kit.root, project.build.script_vm)?;
    }
    let output = std::path::absolute(output)?;
    let parent = output
        .parent()
        .context("missing output parent")?
        .canonicalize()?;
    let dest = parent.join(output.file_name().context("missing output name")?);
    ensure!(
        !project.path.canonicalize()?.starts_with(&dest),
        "output overlaps project"
    );
    for root in project.roots()?.into_iter().chain([kit.root.clone()]) {
        ensure!(
            !root.starts_with(&dest) && !dest.starts_with(&root),
            "output overlaps a mod or player kit"
        );
    }
    let entry = if android.is_some() {
        format!("{id}.apk")
    } else {
        "Game.xcodeproj/project.pbxproj".into()
    };
    if dest.try_exists()? {
        ensure!(
            fs::symlink_metadata(&dest)?.is_dir(),
            "choose an ordinary folder"
        );
        if fs::read_dir(&dest)?.next().is_some() {
            let info = fs::read(dest.join("build.json"))
                .ok()
                .and_then(|b| serde_json::from_slice::<serde_json::Value>(&b).ok())
                .unwrap_or_default();
            ensure!(
                info["target"] == target.os() && info["id"] == id && dest.join(&entry).is_file(),
                "choose an empty folder or a previous {} export of this game",
                target.os()
            );
        }
    }
    let stage = Stage::new(&parent)?;
    let root = &stage.0;
    progress(format!(
        "Packing mods and preparing the {} script cache…",
        project.build.script_vm.id()
    ));
    whatever_engine::packing::pack_game_content(project, &root.join("Game"))?;
    fs::write(root.join("Game/LICENSE"), include_bytes!("../../LICENSE"))?;
    fs::write(
        root.join("Game/RUNTIME-LICENSES.md"),
        include_bytes!("../../engine/resources/RUNTIME-LICENSES.md"),
    )?;
    let mut info = serde_json::json!({
        "target":target.os(), "id":id, "name":project.game.name, "build_number":project.build_number(),"version":project.game.version,
        "entry":entry, "engine_version":kits::VERSION,"script_vm":project.build.script_vm.id()
    });
    let identifier = if let Some(metadata) = android {
        progress("Building and signing a development APK…".into());
        crate::android::package(project, &metadata, &version, root, &kit.root, &entry)?;
        info["version_code"] = metadata.code.into();
        info["label"] = metadata.label.into();
        metadata.id
    } else {
        progress("Creating the iPhone Xcode project…".into());
        crate::ios::package(project, &version, root, &kit.root)?
    };
    info["identifier"] = identifier.into();
    fs::write(root.join("build.json"), serde_json::to_vec_pretty(&info)?)?;
    project::publish(root, &dest)?;
    progress(format!(
        "Build complete: {}",
        project::display_path(&dest.join(&entry))
    ));
    Ok(dest)
}
