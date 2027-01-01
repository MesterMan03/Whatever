use super::{
    archive::{Archive, InputFile},
    paths::{Names, pack_name, walk},
    routing::Router,
};
use crate::project::Project;
use anyhow::{Context, Result, ensure};
use serde::{Deserialize, Serialize};
use std::{collections::BTreeMap, fs, io::Read, path::Path, sync::Arc};

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct Manifest {
    version: u32,
    packs: BTreeMap<String, String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub runtime: Option<RuntimeSettings>,
}

/// Only settings needed at launch belong here. The staged mod manifests define
/// the game and its installed mods independently of any authoring workspace.
#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct RuntimeSettings {
    pub build_number: u32,
    pub platform: crate::project::PlatformSettings,
    pub encrypt_packs: bool,
}
#[derive(Default)]
pub(crate) struct Catalog {
    pub owners: BTreeMap<String, Arc<Files>>,
}
#[derive(Default)]
pub(crate) struct Files(pub(super) BTreeMap<String, (Arc<Archive>, usize)>);
impl Files {
    pub(super) fn entries(&self) -> &BTreeMap<String, (Arc<Archive>, usize)> {
        &self.0
    }
    pub fn encrypted(&self) -> bool {
        self.0.values().any(|(a, _)| a.encrypted())
    }
    pub fn paths(&self) -> impl Iterator<Item = &str> {
        self.0.keys().map(String::as_str)
    }
    pub(crate) fn validate_loose(&self, root: &Path) -> Result<()> {
        let mut names = Names::default();
        for path in self.paths() {
            names.add(path)?;
        }
        let mut files = Vec::new();
        walk(root, root, &mut files)?;
        for path in files {
            names.add(&path)?;
        }
        Ok(())
    }
    pub fn size(&self, path: &str) -> Option<u64> {
        self.0.get(path).map(|(a, i)| a.entries[*i].size)
    }
    pub fn read(&self, path: &str) -> Result<Vec<u8>> {
        let (a, i) = self.0.get(path).context("packed file missing")?;
        let mut data = Vec::new();
        // Keep the reservation bounded even for untrusted archive metadata.
        data.try_reserve_exact(a.entries[*i].size.min(64 * 1024 * 1024) as usize)?;
        a.copy_entry(*i, &mut data)?;
        Ok(data)
    }
}
impl Manifest {
    pub fn read(root: &Path) -> Result<Self> {
        let path = crate::sandbox::resolve_contained(root, "packs/manifest.json")?;
        let mut bytes = Vec::new();
        fs::File::open(&path)
            .with_context(|| format!("open {}", path.display()))?
            .take(1024 * 1024 + 1)
            .read_to_end(&mut bytes)?;
        ensure!(bytes.len() <= 1024 * 1024, "pack catalog too large");
        let m: Manifest = serde_json::from_slice(&bytes)?;
        ensure!(m.version == 1, "unsupported pack catalog");
        Ok(m)
    }
}
impl Catalog {
    pub fn open(
        root: &Path,
        password: Option<&super::PackPassword>,
        require_encryption: bool,
    ) -> Result<Self> {
        Manifest::read(root)?.mount(root, password, require_encryption)
    }
}
impl Manifest {
    pub fn mount(
        &self,
        root: &Path,
        password: Option<&super::PackPassword>,
        require_encryption: bool,
    ) -> Result<Catalog> {
        let require_encryption =
            require_encryption || self.runtime.as_ref().is_some_and(|r| r.encrypt_packs);
        let mut owners: BTreeMap<String, Files> = BTreeMap::new();
        let mut names = Names::default();
        ensure!(
            !require_encryption || !self.packs.is_empty(),
            "protected build has no packs"
        );
        for (name, expected) in &self.packs {
            pack_name(name)?;
            let path = crate::sandbox::resolve_contained(root, &format!("packs/{name}.wpak"))?;
            let a = Arc::new(Archive::unlock(&path, password)?);
            ensure!(
                !require_encryption || a.encrypted(),
                "expected encrypted pack {name}"
            );
            ensure!(
                &a.index_digest == expected,
                "pack '{name}' does not match this build"
            );
            for (i, e) in a.entries.iter().enumerate() {
                names.add(&format!("{}/{}", e.owner, e.path))?;
                owners
                    .entry(e.owner.clone())
                    .or_default()
                    .0
                    .insert(e.path.clone(), (a.clone(), i));
            }
        }
        Ok(Catalog {
            owners: owners.into_iter().map(|(k, v)| (k, Arc::new(v))).collect(),
        })
    }
}
#[derive(Serialize)]
pub struct Route {
    pub owner: String,
    pub path: String,
    pub pack: Option<String>,
    pub compress: bool,
}
pub fn plan(project: &Project) -> Result<Vec<Route>> {
    let mut result = Vec::new();
    let mut names = Names::default();
    for (root, m) in project.manifests()? {
        let id = m.meta.id;
        pack_name(&id)?;
        let router = Router::new(&m.packing).with_context(|| format!("packing rules for {id}"))?;
        let mut files = vec![];
        walk(&root, &root, &mut files)?;
        for path in files {
            names.add(&format!("{id}/{path}"))?;
            let target = router.route(&id, &path).or_else(|| {
                (project.build.encrypt_packs && !super::routing::bootstrap(&id, &path)).then(|| {
                    super::routing::Target {
                        name: super::routing::default_pack(&path),
                        compress: true,
                    }
                })
            });
            result.push(Route {
                owner: id.clone(),
                pack: target.map(|p| p.name.to_owned()),
                compress: target.is_some_and(|p| p.compress),
                path,
            });
        }
    }
    result.sort_by(|a, b| (&a.owner, &a.path).cmp(&(&b.owner, &b.path)));
    Ok(result)
}
/// Prune the staged copy bottom up. A loose file, a manifest or an
/// unrecognised entry keeps its ancestors. Never follow links, recurse
/// outside the staged mod tree, or remove files to make a directory empty.
pub(super) fn prune_empty_children(root: &Path) -> Result<()> {
    for entry in fs::read_dir(root)? {
        let entry = entry?;
        if !entry.file_type()?.is_dir() {
            continue;
        }
        let path = entry.path();
        prune_empty_children(&path)?;
        if fs::read_dir(&path)?.next().transpose()?.is_none() {
            fs::remove_dir(&path)?;
        }
    }
    Ok(())
}

// Called only on a fresh export staging tree, after the loose manifests are written.
pub(crate) fn pack_stage(project: &Project, game: bool) -> Result<()> {
    let root = project.path.parent().context("project root")?;
    let dir = root.join("packs");
    fs::create_dir(&dir)?;
    if project.build.pre_cook && !project.build.encrypt_packs {
        let options = crate::cooking::CookOptions {
            output: Some(dir.join("cooked")),
            ..Default::default()
        };
        let report = crate::cooking::cook_project(project, &options)?;
        tracing::info!("Exported asset cache: {report}");
    }
    for (mod_root, _) in project.manifests()? {
        ensure!(
            mod_root.canonicalize()?.starts_with(root.canonicalize()?),
            "export mod outside staging directory"
        );
        crate::mods::compile_stage(&mod_root)?;
    }
    let mut groups: BTreeMap<String, Vec<InputFile>> = BTreeMap::new();
    for r in plan(project)? {
        if let Some(pack) = r.pack {
            let source = root.join("mods").join(&r.owner).join(&r.path);
            groups.entry(pack).or_default().push(InputFile {
                owner: r.owner,
                name: r.path,
                source,
                compress: r.compress,
            });
        }
    }
    let password = if project.build.encrypt_packs {
        ensure!(!groups.is_empty(), "no game content to encrypt");
        Some(
            project
                .build
                .password
                .as_ref()
                .ok_or(super::PasswordRequired)?,
        )
    } else {
        None
    };
    let mut packs = BTreeMap::new();
    for (name, group) in groups {
        let hash = super::archive::write(&dir.join(format!("{name}.wpak")), &group, password)?;
        packs.insert(name, hash);
        for file in group {
            fs::remove_file(file.source)?;
        }
    }
    prune_empty_children(&root.join("mods"))?;
    fs::write(
        dir.join("manifest.json"),
        serde_json::to_vec_pretty(&Manifest {
            version: 1,
            packs,
            runtime: game.then(|| RuntimeSettings {
                build_number: project.build_number(),
                platform: project
                    .platform
                    .for_export(project.build.target, project.distribution()),
                encrypt_packs: project.build.encrypt_packs,
            }),
        })?,
    )?;
    Ok(())
}
