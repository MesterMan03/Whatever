use super::{Archive, paths::pack_name};
use crate::project::Project;
use anyhow::{Context, Result, ensure};
use std::{fs, path::Path};

// Create a new directory exclusively; roll it back if verification or copying fails.
fn fresh(
    input_directory: Option<&Path>,
    out: &Path,
    write: impl FnOnce(&Path) -> Result<()>,
) -> Result<()> {
    let output = std::path::absolute(out)?;
    let parent = output.parent().context("output parent")?.canonicalize()?;
    let out = parent.join(output.file_name().context("output folder")?);
    ensure!(
        input_directory.is_none_or(|source| !out.starts_with(source))
            && fs::symlink_metadata(&out).is_err(),
        "choose a new output directory outside the input"
    );
    fs::create_dir(&out)?;
    let result = write(&out);
    if result.is_err() {
        let _ = fs::remove_dir_all(&out);
    }
    result
}
fn extract_into(archive: &Archive, out: &Path, owner: Option<&str>) -> Result<()> {
    let mut matched = false;
    for (i, e) in archive.entries.iter().enumerate() {
        if owner.is_some_and(|id| id != e.owner) {
            continue;
        }
        matched = true;
        let file = out.join(&e.owner).join(&e.path);
        fs::create_dir_all(file.parent().context("entry directory")?)?;
        archive.copy_entry(i, &mut fs::File::create_new(file)?)?;
    }
    ensure!(
        owner.is_none() || matched,
        "mod has no entries in this pack"
    );
    Ok(())
}
pub fn extract(
    path: &Path,
    out: &Path,
    owner: Option<&str>,
    password: Option<&super::PackPassword>,
) -> Result<()> {
    let a = Archive::unlock(path, password)?;
    fresh(None, out, |o| extract_into(&a, o, owner))
}
pub fn unpack(project: &Project, out: &Path) -> Result<()> {
    ensure!(project.build.packed, "project is not a packed export");
    let source = project.path.parent().context("project root")?;
    let catalog = project.pack_catalog()?;
    fresh(Some(source), out, |out| {
        let mut p = project.clone();
        p.build.packed = false;
        p.path = out.join("whatever.wproject");
        let manifests = project.manifests()?;
        for owner in catalog.owners.keys() {
            ensure!(
                manifests.iter().any(|(_, m)| m.meta.id == *owner),
                "unknown packed owner '{owner}'"
            );
        }
        for ((root, m), rel) in manifests.into_iter().zip(&project.mods) {
            let owner = &m.meta.id;
            pack_name(owner)?;
            ensure!(
                *rel == format!("mods/{owner}")
                    && root == crate::sandbox::resolve_contained(source, rel)?.canonicalize()?,
                "invalid exported mod location"
            );
            let dest = out.join(rel);
            if let Some(files) = catalog.owners.get(owner) {
                files.validate_loose(&root)?;
            }
            crate::project::copy_export_tree(&root, &dest)?;
            if let Some(files) = catalog.owners.get(owner) {
                for (path, (archive, i)) in files.entries() {
                    let full = dest.join(path);
                    fs::create_dir_all(full.parent().context("file parent")?)?;
                    archive.copy_entry(
                        *i,
                        &mut fs::File::create_new(&full)
                            .with_context(|| format!("unpack {}", full.display()))?,
                    )?;
                }
            }
        }
        if let Some(icon) = &project.build.icon {
            super::paths::portable(icon)?;
            let input = crate::sandbox::resolve_contained(source, icon)?;
            if input.is_file() {
                let dest = out.join(icon);
                ensure!(!dest.exists(), "branding path collision");
                crate::project::copy_export_tree(&input, &dest)?;
            }
        }
        p.save()
    })
}

/// Create a content-only project using the same routing and archive writer as the game exporter.
pub fn pack_project(project: &Project, out: &Path) -> Result<()> {
    pack_project_options(project, out, false)
}
pub fn pack_project_options(project: &Project, out: &Path, script_cache: bool) -> Result<()> {
    pack_content(project, out, script_cache, false)
}

pub fn pack_game_content(project: &Project, out: &Path) -> Result<()> {
    pack_content(project, out, !project.build.encrypt_packs, true)
}

/// Compile the shipped sources with the same linked SDKs and edits as the
/// player. Each mod has one cache slot. If a different side links distinct
/// sources the loader detects the mismatch and compiles that variant normally.
pub(crate) fn bake_script_cache(selected: &Project, out: &Path) -> Result<()> {
    if selected.build.encrypt_packs {
        return Ok(());
    }
    let mut done = std::collections::BTreeSet::new();
    for mode in selected.modes()? {
        let (registry, _) = selected.registry(mode)?;
        for item in registry.iter() {
            let owner = &item.manifest.meta.id;
            if item.manifest.script.is_none() || !done.insert(owner.clone()) {
                continue;
            }
            pack_name(owner)?;
            crate::script::bake_sources(
                &out.join("mods").join(owner),
                owner,
                &out.join("script-cache").join(format!("{owner}.wsc")),
                selected.build.script_vm == crate::project::ScriptVm::JscTrusted,
                selected.build.target == crate::project::BuildTarget::Android,
                &registry,
            )
            .with_context(|| format!("baking scripts for '{owner}'"))?;
        }
    }
    Ok(())
}

fn pack_content(project: &Project, out: &Path, script_cache: bool, brand: bool) -> Result<()> {
    let source = project.path.parent().context("project root")?;
    let selected = project.for_build()?;
    ensure!(
        !script_cache || !selected.build.encrypt_packs,
        "plaintext script caches cannot accompany encrypted packs"
    );
    // A project may reference mod directories outside its own folder.
    let output = std::path::absolute(out)?;
    let parent = output.parent().context("output parent")?.canonicalize()?;
    for root in selected.roots()? {
        ensure!(!parent.starts_with(root), "output is inside a mod");
    }
    fresh(None, out, |out| {
        let mut p = selected.clone();
        p.mods.clear();
        p.path = out.join("whatever.wproject");
        for (root, m) in selected.manifests()? {
            pack_name(&m.meta.id)?;
            let rel = format!("mods/{}", m.meta.id);
            crate::project::copy_export_tree(&root, &out.join(&rel))?;
            p.mods.push(rel);
        }
        if script_cache {
            bake_script_cache(&selected, out)?;
        }
        if let Some(icon) = &selected.build.icon {
            super::paths::portable(icon)?;
            let input = crate::sandbox::resolve_contained(source, icon)?;
            let ext = input
                .extension()
                .and_then(|s| s.to_str())
                .context("icon extension")?;
            let rel = format!("branding/icon.{ext}");
            crate::project::copy_export_tree(&input, &out.join(&rel))?;
            p.build.icon = Some(rel);
        }
        if brand {
            crate::project::write_game_meta(&p, out)?;
        }
        super::pack_stage(&p)?;
        p.build.packed = true;
        p.save()?;
        p.validate()
    })
}
