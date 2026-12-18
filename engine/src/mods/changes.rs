use super::{
    ModRegistry,
    delta::{Delta, LIMIT},
};
use crate::{
    packing::Files,
    vfs::{LayeredVfs, Vfs, VfsPath},
};
use anyhow::{Context, Result, ensure};
use std::{
    collections::{BTreeMap, BTreeSet},
    fs,
    path::{Path, PathBuf},
};

#[derive(Default)]
pub(crate) struct ScriptEdits {
    pub sources: BTreeMap<String, String>,
    pub hooks: Vec<(String, String, String)>,
}
pub struct Content<'a> {
    root: &'a Path,
    packed: Option<&'a Files>,
}
impl<'a> Content<'a> {
    pub(crate) fn new(root: &'a Path, packed: Option<&'a Files>) -> Self {
        Self { root, packed }
    }
    pub fn paths(&self, changes_only: bool) -> Result<Vec<String>> {
        let mut names = vec![];
        let dir = if changes_only {
            if self.root.is_file() {
                self.root.join("changes")
            } else {
                crate::sandbox::resolve_contained(self.root, "changes")?
            }
        } else {
            self.root.to_owned()
        };
        if dir.is_dir() {
            crate::packing::walk(self.root, &dir, &mut names)?
        }
        if let Some(files) = self.packed {
            names.extend(
                files
                    .paths()
                    .filter(|p| !changes_only || p.starts_with("changes/"))
                    .map(str::to_owned),
            )
        }
        names.sort();
        Ok(names)
    }
    pub fn read(&self, name: &str) -> Result<Vec<u8>> {
        crate::packing::portable(name)?;
        if let Some(files) = self.packed
            && let Some(n) = files.size(name)
        {
            ensure!(n <= LIMIT as u64, "file too large: {name}");
            return files.read(name);
        }
        ensure!(self.root.is_dir(), "missing packed file {name}");
        let path = crate::sandbox::resolve_contained(self.root, name)?;
        ensure!(
            fs::metadata(&path)?.len() <= LIMIT as u64,
            "file too large: {name}"
        );
        Ok(fs::read(path)?)
    }
    fn patch(&self, mode: &str, key: &str) -> Result<Delta> {
        let bytes = self.read(&format!("changes/{mode}/{key}"))?;
        if matches!(mode, "built" | "patch") {
            return Ok(serde_json::from_slice(&bytes)?);
        }
        let old = if mode == "replace" {
            vec![]
        } else {
            self.read(&format!("changes/original/{key}"))?
        };
        let patch = Delta::create(mode, &old, &bytes)?;
        ensure!(
            serde_json::to_vec(&patch)?.len() <= LIMIT,
            "compiled patch exceeds limit"
        );
        Ok(patch)
    }
}
pub(crate) fn compile_changes(source: &Path, out: &Path) -> Result<Vec<String>> {
    let files = Content::new(source, None);
    let mut result = Vec::new();
    for name in files.paths(true)? {
        let Some((mode, key)) = name.trim_start_matches("changes/").split_once('/') else {
            continue;
        };
        if matches!(mode, "original" | "mixin" | "built") {
            continue;
        }
        let patch = files
            .patch(mode, key)
            .with_context(|| format!("compile {name}"))?;
        let built = format!("changes/built/{key}");
        let path = out.join(&built);
        fs::create_dir_all(path.parent().context("missing parent")?)?;
        serde_json::to_writer(fs::File::create_new(path)?, &patch)?;
        result.push(built);
    }
    Ok(result)
}
// Called exclusively on a private, freshly copied export tree.
pub(crate) fn compile_stage(root: &Path) -> Result<()> {
    if !root.join("changes").is_dir() {
        return Ok(());
    }
    compile_changes(root, root)?;
    for name in Content::new(root, None).paths(true)? {
        if !name.starts_with("changes/built/") && !name.starts_with("changes/mixin/") {
            fs::remove_file(root.join(name))?;
        }
    }
    Ok(())
}

/// Studio keeps the base in memory only. The project stores just the portable delta.
pub struct Patch {
    base: Vec<u8>,
    mode: &'static str,
}
impl Patch {
    pub fn open(base: Vec<u8>, bytes: &[u8]) -> Result<(Self, Vec<u8>)> {
        let delta: Delta = serde_json::from_slice(bytes)?;
        let mode = match &delta {
            Delta::Text(_) => "text",
            Delta::Json(_) => "json",
            Delta::Scene(_) => "scene",
            Delta::Replace(_) => anyhow::bail!("unexpected replacement in patch"),
            _ => "binary",
        };
        // Compare structural edits in the same JSON representation as their result.
        let base = if mode == "json" {
            serde_json::to_vec_pretty(&serde_json::from_slice::<serde_json::Value>(&base)?)?
        } else {
            base
        };
        let data = delta.apply(&base)?;
        Ok((Self { base, mode }, data))
    }
    pub fn label(&self) -> &'static str {
        match self.mode {
            "text" => "Text patch",
            "json" => "Structural patch",
            "scene" => "Scene patch",
            _ => "Binary patch",
        }
    }
    pub fn original(&self) -> &[u8] {
        &self.base
    }
    pub fn encode(&self, bytes: &[u8]) -> Result<Vec<u8>> {
        let delta = Delta::create(self.mode, &self.base, bytes)?;
        let encoded = serde_json::to_vec(&delta)?;
        ensure!(encoded.len() <= LIMIT, "compiled patch exceeds limit");
        Ok(encoded)
    }
}

pub fn begin_patch(root: &Path, mode: &str, target: &str, bytes: &[u8]) -> Result<PathBuf> {
    let key = target.replacen("://", "/", 1);
    crate::packing::portable(&key)?;
    let path = crate::sandbox::resolve_contained(root, &format!("changes/patch/{key}"))?;
    if path.exists() {
        return Ok(path);
    }
    if root.join(format!("changes/{mode}/{key}")).is_file() {
        return begin_change(root, mode, target, bytes);
    }
    for other in ["text", "json", "binary", "replace", "built"] {
        ensure!(
            !root.join(format!("changes/{other}/{key}")).exists(),
            "another edit already targets {target}"
        );
    }
    let mode = match mode {
        "text" => "text",
        "binary" => "binary",
        "json" if key.ends_with(".wscene") => "scene",
        "json" => "json",
        _ => anyhow::bail!("invalid patch mode"),
    };
    let encoded = Patch {
        base: bytes.to_vec(),
        mode,
    }
    .encode(bytes)?;
    fs::create_dir_all(path.parent().context("missing parent")?)?;
    use std::io::Write;
    fs::File::create_new(&path)?.write_all(&encoded)?;
    Ok(path)
}

pub fn workspace_files(root: &Path) -> Result<Vec<String>> {
    Content::new(root, None).paths(false)
}
/// Start a working copy. Supply the selected hook template for mixins and the
/// original game bytes for other modes. Existing edits are never overwritten.
pub fn begin_change(root: &Path, mode: &str, target: &str, bytes: &[u8]) -> Result<PathBuf> {
    ensure!(
        matches!(mode, "mixin" | "text" | "json" | "binary" | "replace"),
        "invalid edit mode"
    );
    let key = target.replacen("://", "/", 1);
    crate::packing::portable(&key)?;
    let path = crate::sandbox::resolve_contained(root, &format!("changes/{mode}/{key}"))?;
    if path.exists() {
        return Ok(path);
    }
    let write = |p: &Path, data: &[u8]| -> Result<()> {
        use std::io::Write;
        fs::create_dir_all(p.parent().context("missing parent")?)?;
        fs::File::create_new(p)?.write_all(data)?;
        Ok(())
    };
    if mode != "mixin" {
        for other in ["text", "json", "binary", "replace", "patch", "built"] {
            ensure!(
                !root.join(format!("changes/{other}/{key}")).exists(),
                "another edit already targets {target}"
            );
        }
        if mode != "replace" {
            let original =
                crate::sandbox::resolve_contained(root, &format!("changes/original/{key}"))?;
            if original.exists() {
                ensure!(fs::read(&original)? == bytes, "baseline changed")
            } else {
                write(&original, bytes)?
            }
        }
    }
    write(&path, bytes)?;
    Ok(path)
}

impl ModRegistry {
    pub fn content(&self, id: &str) -> Result<Content<'_>> {
        let item = self
            .iter()
            .find(|m| m.manifest.meta.id == id)
            .context("target mod not loaded")?;
        Ok(Content::new(
            &item.root,
            self.packs.owners.get(id).map(AsRef::as_ref),
        ))
    }
    pub(crate) fn resolve_changes(&mut self, vfs: &mut LayeredVfs) -> Result<()> {
        let mut captured = None;
        let mut scripts = BTreeMap::<String, ScriptEdits>::new();
        let mut replaced = BTreeSet::new();
        let mut report = Vec::new();
        for m in self.iter() {
            let id = &m.manifest.meta.id;
            for (src, dst) in &m.manifest.overrides.paths {
                let dst = if dst.contains("://") {
                    dst.clone()
                } else {
                    format!("{id}://{dst}")
                };
                if let (Some(from), Some(to)) = (VfsPath::parse(src), VfsPath::parse(&dst)) {
                    vfs.add_override(from, to);
                    replaced.insert(src.clone());
                    report.push(format!("{id} · override · {src}"));
                }
            }
            let content = self.content(id)?;
            let mut seen = BTreeSet::new();
            for path in content.paths(true)? {
                let Some((mode, key)) = path
                    .strip_prefix("changes/")
                    .and_then(|s| s.split_once('/'))
                else {
                    continue;
                };
                if mode == "original" {
                    continue;
                }
                let (owner, name) = key
                    .split_once('/')
                    .context("expected changes/<method>/<owner>/<file>")?;
                if self.excluded.contains(owner) {
                    continue;
                }
                let target = format!("{owner}://{name}");
                let manifest = self
                    .get(owner)
                    .with_context(|| format!("{id} targets missing mod {owner}"))?;
                let script = manifest.script.is_some()
                    && (name.starts_with("scripts/")
                        || matches!(
                            name.rsplit('.').next(),
                            Some("ts" | "js" | "tsx" | "jsx" | "mjs" | "cjs" | "mts" | "cts")
                        ));
                let result = (|| -> Result<()> {
                    if mode == "mixin" {
                        ensure!(script, "mixin target must be a script");
                        scripts.entry(owner.into()).or_default().hooks.push((
                            name.into(),
                            id.clone(),
                            String::from_utf8(content.read(&path)?)?,
                        ));
                        report.push(format!("{id} · mixin · {target}"));
                        return Ok(());
                    }
                    ensure!(seen.insert(key.to_owned()), "duplicate modification");
                    if self
                        .capture_patch
                        .as_ref()
                        .is_some_and(|(root, wanted)| root == &m.root && wanted == key)
                    {
                        captured = Some(if script {
                            match scripts.get(owner).and_then(|e| e.sources.get(name)) {
                                Some(t) => t.as_bytes().to_vec(),
                                None => self.content(owner)?.read(name)?,
                            }
                        } else {
                            vfs.read(&VfsPath::parse(&target).context("invalid target")?)?
                        });
                    }
                    let patch = content.patch(mode, key)?;
                    let action = match patch {
                        Delta::Replace(_) => "replace",
                        Delta::Text(_) => "text",
                        Delta::Json(_) => "JSON",
                        Delta::Scene(_) => "scene",
                        Delta::Pixels { .. } => "pixels",
                        Delta::Binary { .. } => "binary",
                        Delta::Exact { .. } => "binary (full payload)",
                    };
                    if matches!(patch, Delta::Replace(_)) && replaced.contains(&target) {
                        report.push(format!(
                            "Warning · {id} supersedes earlier edits to {target}"
                        ));
                    }
                    replaced.insert(target.clone());
                    if script {
                        let data = scripts.entry(owner.into()).or_default();
                        let old = match data.sources.get(name) {
                            Some(t) => t.as_bytes().to_vec(),
                            None => self.content(owner)?.read(name)?,
                        };
                        data.sources
                            .insert(name.into(), String::from_utf8(patch.apply(&old)?)?);
                    } else {
                        let p = VfsPath::parse(&target).context("invalid target")?;
                        let bytes = patch.apply(&vfs.read(&p)?)?;
                        vfs.set_modified(target.clone(), bytes);
                    }
                    report.push(format!("{id} · {action} · {target}"));
                    Ok(())
                })();
                result.with_context(|| format!("{id} modifying {target}"))?;
            }
        }
        self.patch_base = captured;
        self.script_edits = scripts;
        self.modifications = report;
        Ok(())
    }
}
