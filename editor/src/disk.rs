//! Take filesystem snapshots off the UI thread. Wait for a quiet scan before
//! applying a batch, particularly when exporters replace hundreds of assets.
use super::*;
use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::time::{Duration, SystemTime};
type Paths = BTreeSet<PathBuf>;
type Snapshot = BTreeMap<PathBuf, (Option<SystemTime>, u64)>;

fn sample(root: &Path, out: &mut Snapshot) {
    let Ok(meta) = root.symlink_metadata() else {
        return;
    };
    if meta.is_symlink() {
        return;
    }
    #[cfg(windows)]
    {
        use std::os::windows::fs::MetadataExt;
        if meta.file_attributes() & 0x400 != 0 {
            return;
        }
    }
    if meta.is_file() {
        out.insert(root.to_owned(), (meta.modified().ok(), meta.len()));
    } else if meta.is_dir() {
        out.insert(root.to_owned(), (None, 0));
        if let Ok(files) = fs::read_dir(root) {
            for e in files.flatten() {
                let name = e.file_name();
                let name = name.to_string_lossy();
                if name.starts_with('.')
                    || matches!(name.as_ref(), "node_modules" | "target" | "__pycache__")
                    || name.ends_with(".saving")
                    || name.ends_with(".tmp")
                {
                    continue;
                }
                sample(&e.path(), out);
            }
        }
    }
}

fn changes(old: &Snapshot, new: &Snapshot) -> Paths {
    old.keys()
        .chain(new.keys())
        .filter(|p| old.get(*p) != new.get(*p))
        .cloned()
        .collect()
}

#[derive(Default)]
pub(super) struct Changes {
    roots: Vec<PathBuf>,
    events: Option<mpsc::Receiver<Paths>>,
    pending: Paths,
}
impl Changes {
    fn watch(&mut self, roots: Vec<PathBuf>) -> anyhow::Result<()> {
        if self.roots == roots {
            return Ok(());
        }
        let (sender, events) = mpsc::channel();
        let dirs = roots.clone();
        if !dirs.is_empty() {
            std::thread::Builder::new()
                .name("studio-files".into())
                .spawn(move || {
                    let scan = || {
                        let mut files = Snapshot::new();
                        for dir in &dirs {
                            sample(dir, &mut files);
                        }
                        files
                    };
                    let mut last = scan();
                    let mut pending = Paths::new();
                    loop {
                        std::thread::sleep(Duration::from_millis(650));
                        let current = scan();
                        let delta = changes(&last, &current);
                        last = current;
                        let stable = delta.is_empty();
                        pending.extend(delta);
                        // Sending a heartbeat also retires a worker when its workspace closes.
                        let batch = if stable {
                            std::mem::take(&mut pending)
                        } else {
                            Paths::new()
                        };
                        if sender.send(batch).is_err() {
                            break;
                        }
                    }
                })?;
        }
        *self = Self {
            roots,
            events: Some(events),
            pending: Default::default(),
        };
        Ok(())
    }
}

impl Editor {
    pub(super) fn poll_disk(&mut self) {
        let mut roots = Vec::new();
        if let Some(root) = &self.studio.root {
            roots.push(root.clone());
        } else if let Some(project) = &self.project {
            roots.push(project.path.clone());
            roots.extend(self.mod_roots.iter().map(|(_, r)| r.clone()));
        }
        if let Err(e) = self.disk.watch(roots) {
            self.status = format!("Cannot monitor project: {e}");
            return;
        }
        if let Some(channel) = &self.disk.events {
            while let Ok(batch) = channel.try_recv() {
                self.disk.pending.extend(batch);
            }
        }
        if self.disk.pending.is_empty()
            || self.job.is_some()
            || self.live.is_some()
            || self.player.is_some()
            || self.input_blocked()
            || self.gizmo_drag.is_some()
            || self.dragging_entity.is_some()
            || self.ctx.input(|i| i.pointer.any_down())
        {
            return;
        }
        let paths = std::mem::take(&mut self.disk.pending);
        if let Err(e) = self.refresh_changed(&paths) {
            self.status = format!("Disk refresh failed: {e:#}");
            self.logs.push(self.status.clone());
        }
    }

    fn refresh_scene_file(&mut self, paths: &Paths) -> anyhow::Result<Option<String>> {
        let Some(old) = self
            .document
            .as_ref()
            .filter(|d| !d.transient && paths.contains(&d.path))
        else {
            return Ok(None);
        };
        let bytes = fs::read(&old.path)
            .with_context(|| format!("{} unavailable. Local scene kept", old.path.display()))?;
        if old.matches_disk(&bytes) {
            return Ok(None);
        }
        if old.dirty || self.inspector_dirty {
            return Ok(Some(old.path.display().to_string()));
        }
        // Open and validate before replacing the document. Selection follows
        // a stable script ID across reordering and reparenting.
        if old.patch.is_some() {
            return Ok(Some(old.path.display().to_string()));
        }
        let mut doc = Document::open(&old.path)?;
        if let Some(id) =
            entity_at(&old.scene.entities, &old.selected).and_then(|e| e.script_id.as_ref())
        {
            let mut list = Vec::new();
            hierarchy::entity_paths(&doc.scene.entities, &mut Vec::new(), &mut list);
            doc.selected = list
                .into_iter()
                .find(|p| {
                    entity_at(&doc.scene.entities, p).and_then(|e| e.script_id.as_ref()) == Some(id)
                })
                .unwrap_or_default();
        }
        self.document = Some(doc);
        self.preview_camera = None;
        self.component_handle = None;
        self.sync_selection();
        self.preview_dirty = true;
        Ok(None)
    }

    fn refresh_changed(&mut self, paths: &Paths) -> anyhow::Result<()> {
        let mut skipped = self.reload_changed_tabs(paths);
        let mut scene = false;
        let mut shaders = false;
        let mut types = false;
        let mut manifest = false;
        let mut visual = false;
        for path in paths {
            match path
                .extension()
                .and_then(|v| v.to_str())
                .unwrap_or_default()
                .to_ascii_lowercase()
                .as_str()
            {
                "wscene" => scene = true,
                "wgsl" => shaders = true,
                "ts" | "js" | "tsx" | "mjs" => types = true,
                "toml" if path.file_name().is_some_and(|s| s == "cook.toml") => visual = true,
                "toml" | "wproject" => manifest = true,
                "wmat" | "obj" | "glb" | "gltf" | "png" | "jpeg" | "jpg" | "webp" | "wlight"
                | "bin" | "json" | "ico" | "ttf" | "otf" | "wasset" => visual = true,
                _ => {}
            }
        }
        self.studio.invalidate_assets();
        if self.studio.root.is_some() {
            self.refresh_workspace()?;
            if self.studio.target.is_some() {
                if types || manifest {
                    self.refresh_target_types()?;
                }
                self.reload_mod_scene()?;
            }
        } else if let Some(current) = &self.project {
            if manifest {
                ensure!(
                    current.path.is_file(),
                    "Project file unavailable. Keeping current workspace."
                );
                let next = Project::open(&current.path)?;
                let vfs = next.editing_registry()?.1;
                let roots: Vec<_> = next
                    .manifests()?
                    .into_iter()
                    .map(|(r, m)| (m.meta.id, r))
                    .collect();
                let active = self.mod_roots.get(self.active_mod);
                self.active_mod = roots.iter().position(|v| Some(v) == active).unwrap_or(0);
                self.mod_roots = roots;
                self.project = Some(next);
                self.vfs = vfs;
                if let (Some(p), Some(w)) = (&self.project, &self.window) {
                    w.set_title(&format!("{} — Whatever Editor", p.game.name));
                }
            } else if visual
                || shaders
                || self
                    .mod_roots
                    .iter()
                    .any(|(_, r)| r.join("changes").is_dir())
            {
                self.vfs = current.editing_registry()?.1;
            }
            if types || manifest {
                self.refresh_component_types()?;
            }
            self.refresh_file_inventory()?;
        }
        if shaders || manifest || visual {
            self.mesh_cache.clear();
            if let Some(renderer) = self.renderer.as_mut() {
                if shaders || manifest {
                    renderer.reload_shaders();
                }
                renderer.reload_light_volume();
            }
            self.preview_dirty = true;
        }
        if scene && let Some(path) = self.refresh_scene_file(paths)? {
            skipped.push(path);
        }
        self.status = if skipped.is_empty() {
            format!("Refreshed {} disk changes", paths.len())
        } else {
            format!(
                "Disk changes · kept local edits or unavailable files: {}",
                skipped.join(", ")
            )
        };
        if !skipped.is_empty() {
            self.logs.push(self.status.clone());
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn watcher_delivers_a_stable_batch_and_reloads_an_open_tab() -> anyhow::Result<()> {
        let root = std::env::temp_dir().join(format!(
            "studio-monitor-{}-{}",
            std::process::id(),
            SystemTime::now()
                .duration_since(SystemTime::UNIX_EPOCH)?
                .as_nanos()
        ));
        fs::create_dir(&root)?;
        let path = root.join("notes.txt");
        fs::write(&path, "before")?;
        let mut e = Editor::new(None, None);
        e.open_local(&root, "notes.txt")?;
        e.disk.watch(vec![root.clone()])?;
        let receiver = e.disk.events.as_ref().context("watcher")?;
        receiver.recv_timeout(Duration::from_secs(8))?;
        let other = root.join("added.png");
        fs::write(&path, "after the change")?;
        fs::write(&other, "asset")?;
        let mut seen = Paths::new();
        for _ in 0..6 {
            seen.extend(receiver.recv_timeout(Duration::from_secs(4))?);
            if seen.contains(&path) && seen.contains(&other) {
                break;
            }
        }
        assert!(seen.contains(&path) && seen.contains(&other));
        e.refresh_changed(&seen)?;
        assert_eq!(e.studio.tabs.text(), Some("after the change"));
        drop(e);
        fs::remove_file(other)?;
        fs::remove_file(path)?;
        fs::remove_dir(root)?;
        Ok(())
    }
    #[test]
    fn refresh_tracks_reparenting_refuses_conflicts_and_preserves_partial_edits()
    -> anyhow::Result<()> {
        let root = std::env::temp_dir().join(format!("studio-refresh-{}", std::process::id()));
        fs::create_dir(&root)?;
        let path = root.join("room.wscene");
        let text = |name: &str| {
            format!(
                r#"{{"version":1,"entities":[{{"name":"{name}","script_id":"room","components":{{}}}}]}}"#
            )
        };
        fs::write(&path, text("First"))?;
        let mut before = Snapshot::new();
        sample(&root, &mut before);
        let mut e = Editor::new(None, None);
        let mut doc = Document::open(&path)?;
        doc.selected = vec![0];
        e.document = Some(doc);
        fs::write(
            &path,
            r#"{"version":1,"entities":[{"name":"Group","components":{},"children":[{"name":"Moved","script_id":"room","components":{}}]}]}"#,
        )?;
        let mut after = Snapshot::new();
        sample(&root, &mut after);
        let delta = changes(&before, &after);
        assert!(delta.contains(&path));
        e.refresh_changed(&delta)?;
        assert_eq!(e.document.as_ref().context("scene")?.selected, vec![0, 0]);
        fs::write(&path, b"{")?;
        assert!(e.refresh_changed(&delta).is_err());
        assert_eq!(e.document.as_ref().context("scene")?.selected, vec![0, 0]);
        fs::write(&path, text("External"))?;
        e.inspector_dirty = true;
        e.refresh_changed(&delta)?;
        assert!(e.inspector_dirty);
        e.inspector_dirty = false;
        let doc = e.document.as_mut().context("scene")?;
        doc.dirty = true;
        assert!(doc.save().is_err());
        e.refresh_changed(&delta)?;
        assert!(e.document.as_ref().context("scene")?.dirty);
        assert_eq!(fs::read_to_string(&path)?, text("External"));
        fs::remove_file(path)?;
        fs::remove_dir(root)?;
        Ok(())
    }
}
