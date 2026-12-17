use super::*;

impl Editor {
    #[cfg(test)]
    pub(super) fn file_dialog(&self, title: &str) -> rfd::FileDialog {
        panic!("A windowless test tried to open a native dialog: {title}")
    }

    #[cfg(not(test))]
    pub(super) fn file_dialog(&self, title: &str) -> rfd::FileDialog {
        let mut dialog = rfd::FileDialog::new().set_title(title);
        if let Some(window) = &self.window {
            dialog = dialog.set_parent(window.as_ref());
        }
        if let Some(project) = &self.project
            && let Some(parent) = project.path.parent()
        {
            dialog = dialog.set_directory(engine::project::portable_path(parent));
        }
        dialog
    }
    pub(super) fn unsaved(&self) -> bool {
        if self.live.is_some() {
            return false;
        }
        self.inspector_dirty || self.document.as_ref().is_some_and(|doc| doc.dirty)
    }
    pub(super) fn confirm_leave(&mut self) -> anyhow::Result<bool> {
        if self.studio.tabs.dirty() {
            let mut dialog = rfd::MessageDialog::new()
                .set_title("Unsaved files")
                .set_description("Save changes in all open files before continuing?")
                .set_buttons(rfd::MessageButtons::YesNoCancel);
            if let Some(window) = &self.window {
                dialog = dialog.set_parent(window.as_ref());
            }
            match dialog.show() {
                rfd::MessageDialogResult::Yes => self.save_files(true)?,
                rfd::MessageDialogResult::No => (),
                _ => return Ok(false),
            }
        }
        self.confirm_scene()
    }
    fn confirm_scene(&mut self) -> anyhow::Result<bool> {
        if !self.unsaved() {
            return Ok(true);
        }
        let mut dialog = rfd::MessageDialog::new()
            .set_title("Unsaved scene")
            .set_description("Save your scene changes before continuing?")
            .set_buttons(rfd::MessageButtons::YesNoCancel);
        if let Some(window) = &self.window {
            dialog = dialog.set_parent(window.as_ref());
        }
        match dialog.show() {
            rfd::MessageDialogResult::Yes => {
                self.save_scene()?;
                Ok(true)
            }
            rfd::MessageDialogResult::No => Ok(true),
            _ => Ok(false),
        }
    }
    pub(super) fn action(&mut self, action: Action) -> anyhow::Result<()> {
        if self.job.is_some() {
            self.status =
                "A build operation is running. You can continue after it finishes.".into();
            return Ok(());
        }
        if self.live_waiting()
            && matches!(
                action,
                Action::Undo
                    | Action::Redo
                    | Action::Delete
                    | Action::Cut
                    | Action::Paste
                    | Action::Duplicate
                    | Action::Rename
                    | Action::AddEntity
                    | Action::Camera
                    | Action::AmbientLight
                    | Action::DirectionalLight
                    | Action::SpotLight
                    | Action::ScreenPanel
                    | Action::PointLight
            )
        {
            self.status = "Waiting for the player to create the entity…".into();
            return Ok(());
        }
        if self.live.is_some() {
            match action {
                Action::Save | Action::SaveAs | Action::NewScene | Action::OpenScene => {
                    self.status = "Play edits are temporary. Stop Play to edit scene files.".into();
                    return Ok(());
                }
                Action::Undo => return self.live_undo(false),
                Action::Redo => return self.live_undo(true),
                _ => {}
            }
        }
        if self.studio.tabs.active() && self.player.is_none() && action == Action::Save {
            return self.save_files(false);
        }
        if action == Action::Build {
            self.save_files(true)?;
        }
        if self.studio.root.is_some() {
            match action {
                Action::Frame => {
                    self.frame_selected();
                    return Ok(());
                }
                Action::Build => return self.build_workspace(),
                Action::Settings | Action::ModSettings => return self.workspace_settings(),
                Action::Home
                | Action::OpenProject
                | Action::CreateMod
                | Action::NewProject
                | Action::Preferences
                | Action::Quit => (),
                _ => anyhow::bail!("Open a game project to use scene tools"),
            }
        }
        match action {
            Action::Home => {
                if self.confirm_leave()? {
                    self.pending_prefab = None;
                    self.show_prefabs = false;
                    self.prefabs.clear();
                    self.stop();
                    self.component_reload.reset();
                    self.status.clear();
                    self.studio = Default::default();
                    self.project = None;
                    self.document = None;
                    self.inspector_entity = None;
                    self.world = World::new();
                    self.preview_dirty = true;
                    if let Some(window) = &self.window {
                        window.set_title("Whatever Editor");
                    }
                }
            }
            Action::Preferences => self.show_preferences = true,
            Action::ModSettings => self.edit_mod()?,
            Action::NewScript => self.new_script()?,
            Action::Copy | Action::Cut => {
                self.commit_inspector()?;
                let text = self
                    .document
                    .as_ref()
                    .context("open a scene")?
                    .copy_selected()?;
                self.ctx.copy_text(text.clone());
                self.entity_clipboard = Some(text);
                if action == Action::Cut {
                    self.action(Action::Delete)?;
                }
            }
            Action::Paste | Action::Duplicate => {
                self.commit_inspector()?;
                let text = if action == Action::Duplicate {
                    self.document
                        .as_ref()
                        .context("open a scene")?
                        .copy_selected()?
                } else {
                    self.entity_clipboard
                        .clone()
                        .context("copy an entity first")?
                };
                self.document
                    .as_mut()
                    .context("open a scene")?
                    .paste(&text)?;
                self.component_handle = None;
                self.sync_selection();
                self.preview_dirty = true;
            }
            Action::Rename => {
                ensure!(self.inspector_entity.is_some(), "select an entity");
                self.rename_requested = true;
            }

            Action::OpenProject => {
                if let Some(path) = self
                    .file_dialog("Open Whatever project")
                    .add_filter("Whatever project", &["wproject"])
                    .pick_file()
                {
                    self.open_workspace(&path)?;
                }
            }
            Action::CreateMod => {
                self.studio.creating = Some(workspace::NewWorkspace::from_game(
                    self.project.clone().or(self.studio.target.clone()),
                ));
            }
            Action::NewProject => {
                self.draft_name = "My Game".into();
                self.draft_id = "my_game".into();
                self.draft_directory = None;
                self.show_new_project = true;
            }
            Action::NewMod => {
                ensure!(self.project.is_some(), "open a project first");
                self.draft_name = "New Mod".into();
                self.draft_id = "new_mod".into();
                self.show_new_mod = true;
            }
            Action::AddMod => {
                if let Some(path) = self.file_dialog("Choose a mod directory").pick_folder() {
                    self.save_if_dirty()?;
                    let mut project = self.project.clone().context("open a project")?;
                    project.add_mod(&path)?;
                    self.set_project(project)?;
                }
            }
            Action::OpenScene => {
                if let Some(path) = self
                    .file_dialog("Open scene")
                    .add_filter("Whatever scene", &["wscene"])
                    .pick_file()
                {
                    self.request_scene(&path)?;
                }
            }
            Action::NewScene => {
                let directory = self.scene_directory()?;
                std::fs::create_dir_all(&directory)?;
                if let Some(path) = self
                    .file_dialog("Create scene")
                    .set_directory(engine::project::portable_path(&directory))
                    .set_file_name("New Scene.wscene")
                    .add_filter("Whatever scene", &["wscene"])
                    .save_file()
                {
                    ensure!(!path.exists(), "this scene already exists; open it instead");
                    self.scene_owner(&path)?;
                    if self.confirm_scene()? {
                        std::fs::write(
                            &path,
                            serde_json::to_vec_pretty(&SceneDocument::default())?,
                        )?;
                        self.open_scene(&path)?;
                        self.refresh_resources()?;
                    }
                }
            }
            Action::Save => self.save_scene()?,
            Action::SaveAs => {
                self.component_reload.ensure_ready()?;
                let directory = self.scene_directory()?;
                std::fs::create_dir_all(&directory)?;
                if let Some(path) = self
                    .file_dialog("Save scene as")
                    .set_directory(engine::project::portable_path(&directory))
                    .add_filter("Whatever scene", &["wscene"])
                    .save_file()
                {
                    self.scene_owner(&path)?;
                    self.commit_inspector()?;
                    let doc = self.document.as_ref().context("open a scene")?;
                    let mut world = World::new();
                    world.component_types = self.world.component_types.clone();
                    if let Some(project) = &self.project {
                        project.validate_scene(
                            &path,
                            &doc.scene,
                            &self.vfs,
                            &world.component_types,
                        )?;
                    }
                    doc.scene.instantiate(&mut world)?;
                    let doc = self.document.as_mut().context("open a scene")?;
                    let old = doc.path.clone();
                    doc.path = path;
                    if let Err(error) = doc.save_checked(doc.path != old) {
                        doc.path = old;
                        return Err(error);
                    }
                    self.refresh_resources()?;
                }
            }
            Action::Undo | Action::Redo => {
                self.inspector_dirty = false;
                self.inspector_error = None;
                if let Some(doc) = &mut self.document {
                    if action == Action::Undo {
                        doc.undo();
                    } else {
                        doc.redo();
                    }
                }
                self.sync_selection();
                self.preview_dirty = true;
            }
            Action::Delete => {
                self.inspector_dirty = false;
                if let Some(doc) = &mut self.document {
                    doc.delete();
                }
                self.sync_selection();
                self.preview_dirty = true;
            }
            Action::Prefabs => {
                self.show_prefabs = true;
            }
            Action::ImportLibrary => self.choose_library_import()?,
            Action::ExportLibrary => self.export_library()?,
            Action::SavePrefab => self.save_prefab()?,
            Action::AddEntity
            | Action::Camera
            | Action::AmbientLight
            | Action::DirectionalLight
            | Action::SpotLight
            | Action::ScreenPanel
            | Action::PointLight => {
                self.commit_inspector()?;
                if let Some(doc) = &mut self.document {
                    doc.add(false);
                }
                self.apply_preset(action)?;
                self.sync_selection();
                self.preview_dirty = true;
            }
            Action::Frame => self.frame_selected(),
            Action::Settings => {
                ensure!(self.project.is_some(), "open a project first");
                self.show_settings = true;
            }
            Action::Build => self.start_build()?,
            Action::Quit => {
                if self.confirm_leave()? {
                    self.should_quit = true;
                }
            }
        }
        Ok(())
    }
    pub(super) fn set_project(&mut self, project: Project) -> anyhow::Result<()> {
        self.pending_prefab = None;
        self.show_prefabs = false;
        self.preview_camera = None;
        self.component_reload.reset();
        if !project.build.packed
            && (project.path.parent().is_some_and(|root| {
                root.join(".whatever").exists() || root.join("tsconfig.json").exists()
            }) || project
                .roots()?
                .iter()
                .any(|root| root.join("tsconfig.json").exists()))
        {
            project.bind_sdks()?;
        }
        self.preferences.remember(&project.path);
        self.component_handle = None;
        self.mesh_cache.clear();
        self.browser_path.clear();
        let (registry, vfs) = project.registry(engine::runtime::RuntimeMode::Client)?;
        let initial_scene = registry
            .get("core")
            .and_then(|manifest| manifest.initial_scene.as_deref())
            .and_then(|path| engine::scene::scene_path(path).ok())
            .map(|path| path.as_string());
        self.mod_roots = project
            .manifests()?
            .into_iter()
            .map(|(root, manifest)| (manifest.meta.id, root))
            .collect();
        self.active_mod = usize::from(self.mod_roots.len() > 1);
        self.studio = Default::default();
        self.build_target = preferences::load_build_target(&project);
        self.project = Some(project);
        self.jsc_play_trusted = false;
        self.vfs = vfs;
        self.document = None;
        self.inspector_dirty = false;
        self.inspector_entity = None;
        self.inspector_error = None;
        self.world = World::new();
        self.build_destination = None;
        self.build_kit = None;
        self.preview_dirty = true;
        self.refresh_resources()?;
        self.status = "Project opened".into();
        if let Some(window) = &self.window {
            window.set_title(&format!(
                "{} — Whatever Editor",
                self.project
                    .as_ref()
                    .map(|p| p.name.as_str())
                    .unwrap_or("Untitled")
            ));
        }
        let first = self
            .resources
            .iter()
            .find(|resource| resource.scene && initial_scene.as_deref() == Some(&resource.uri))
            .or_else(|| {
                self.resources.iter().find(|resource| {
                    resource.scene
                        && self
                            .mod_roots
                            .get(self.active_mod)
                            .is_some_and(|(id, _)| *id == resource.mod_id)
                })
            })
            .map(|resource| resource.path.clone());
        if let Some(path) = first {
            self.open_scene(&path)?;
            self.initial_view();
        }
        Ok(())
    }
    pub(super) fn change_project(&mut self, project: Project) -> anyhow::Result<()> {
        ensure!(
            self.job.is_none(),
            "Wait for the background operation before changing projects"
        );
        if self.confirm_leave()? {
            self.stop();
            self.set_project(project)?;
        }
        Ok(())
    }
    pub(super) fn refresh_resources(&mut self) -> anyhow::Result<()> {
        self.studio.invalidate_assets();
        if let Some(project) = &self.project
            && self
                .mod_roots
                .iter()
                .any(|(_, root)| root.join("changes").is_dir())
        {
            self.vfs = project.registry(engine::runtime::RuntimeMode::Client)?.1;
            self.mesh_cache.clear();
            self.preview_dirty = true;
        }
        self.refresh_component_types()?;
        self.refresh_file_inventory()
    }
    pub(super) fn refresh_file_inventory(&mut self) -> anyhow::Result<()> {
        self.studio.review.validation = None;
        self.resources.clear();
        self.mod_dependencies.clear();
        let manifests = self
            .project
            .as_ref()
            .context("open a project")?
            .manifests()?;
        for (root, manifest) in manifests {
            self.mod_dependencies.insert(
                manifest.meta.id.clone(),
                manifest.dependencies.keys().cloned().collect(),
            );
            self.collect_mod_files(&root, &manifest)?;
        }
        self.resources.sort_by(|a, b| a.relative.cmp(&b.relative));
        self.refresh_prefabs()?;
        Ok(())
    }
    pub(super) fn scene_directory(&self) -> anyhow::Result<PathBuf> {
        let (_, root) = self
            .mod_roots
            .get(self.active_mod)
            .context("choose a mod in the Project browser")?;
        let manifest: engine::mods::ModManifest =
            toml::from_str(&std::fs::read_to_string(root.join("mod.toml"))?)?;
        engine::sandbox::resolve_contained(
            root,
            manifest
                .mounts
                .get("scenes")
                .map(String::as_str)
                .unwrap_or("scenes"),
        )
    }
    pub(super) fn scene_owner(&self, path: &Path) -> anyhow::Result<usize> {
        let path = if path.exists() {
            path.canonicalize()?
        } else {
            path.parent()
                .context("scene directory")?
                .canonicalize()?
                .join(path.file_name().context("scene filename")?)
        };
        for (index, (_, root)) in self.mod_roots.iter().enumerate() {
            let manifest: engine::mods::ModManifest =
                toml::from_str(&std::fs::read_to_string(root.join("mod.toml"))?)?;
            let scenes = engine::sandbox::resolve_contained(
                root,
                manifest
                    .mounts
                    .get("scenes")
                    .map(String::as_str)
                    .unwrap_or("scenes"),
            )?;
            let scenes = if scenes.exists() {
                scenes.canonicalize()?
            } else {
                scenes
            };
            if path.starts_with(scenes) {
                return Ok(index);
            }
        }
        anyhow::bail!("choose a scene inside a mod's scenes folder in this project")
    }
    pub(super) fn request_scene(&mut self, path: &Path) -> anyhow::Result<()> {
        ensure!(
            self.job.is_none(),
            "Wait for the background operation before opening a scene"
        );
        ensure!(self.live.is_none(), "Stop Play before opening a scene file");
        self.scene_owner(path)?;
        if self.confirm_scene()? {
            self.open_scene(path)?;
        }
        Ok(())
    }
    pub(super) fn open_scene(&mut self, path: &Path) -> anyhow::Result<()> {
        self.preview_camera = None;
        let owner = self.scene_owner(path)?;
        let doc = Document::open(path)?;
        self.studio.show_scene();
        self.document = Some(doc);
        self.active_mod = owner;
        self.inspector_dirty = false;
        self.inspector_error = None;
        self.inspector_entity = None;
        self.preview_dirty = true;
        self.status = format!(
            "Opened {}",
            path.file_name().unwrap_or_default().to_string_lossy()
        );
        Ok(())
    }
    pub(super) fn sync_selection(&mut self) {
        self.inspector_entity = self
            .document
            .as_ref()
            .and_then(|doc| entity_at(&doc.scene.entities, &doc.selected))
            .cloned();
        self.inspector_dirty = false;
        self.inspector_error = None;
    }
    pub(super) fn select(&mut self, path: Vec<usize>) -> anyhow::Result<()> {
        self.commit_inspector()?;
        self.component_handle = None;
        if let Some(doc) = &mut self.document {
            doc.selected = path;
        }
        self.sync_selection();
        Ok(())
    }
    pub(super) fn commit_inspector(&mut self) -> anyhow::Result<()> {
        if !self.inspector_dirty {
            return Ok(());
        }
        let entity = self.inspector_entity.clone().context("select an entity")?;
        let component_types = self.world.component_types.clone();
        let doc = self.document.as_mut().context("open a scene")?;
        let mut candidate = doc.scene.clone();
        let old_id =
            entity_at(&candidate.entities, &doc.selected).and_then(|item| item.script_id.clone());
        let new_id = entity.script_id.clone();
        *entity_mut(&mut candidate.entities, &doc.selected).context("selected entity")? = entity;
        if let (Some(old), Some(new)) = (old_id, new_id)
            && old != new
        {
            fn rewrite(value: &mut serde_json::Value, old: &str, new: &str) {
                match value {
                    serde_json::Value::Object(fields)
                        if (fields.len() == 1
                            || (fields.len() == 2 && fields.contains_key("$component")))
                            && fields.get("$entity").and_then(|v| v.as_str()) == Some(old) =>
                    {
                        fields.insert("$entity".into(), serde_json::Value::String(new.into()));
                    }
                    serde_json::Value::Object(fields) => {
                        for value in fields.values_mut() {
                            rewrite(value, old, new);
                        }
                    }
                    serde_json::Value::Array(items) => {
                        for value in items {
                            rewrite(value, old, new);
                        }
                    }
                    _ => {}
                }
            }
            fn walk(items: &mut [SceneEntity], old: &str, new: &str) {
                for entity in items {
                    for value in entity.components.values_mut() {
                        rewrite(value, old, new);
                    }
                    walk(&mut entity.children, old, new);
                }
            }
            walk(&mut candidate.entities, &old, &new);
            self.inspector_entity = entity_at(&candidate.entities, &doc.selected).cloned();
        }
        if !doc.transient
            && let Err(error) = (|| -> anyhow::Result<()> {
                candidate.validate()?;
                let mut world = World::new();
                if let Some(project) = &self.project {
                    project.validate_scene(&doc.path, &candidate, &self.vfs, &component_types)?;
                }
                world.component_types = component_types;
                candidate.instantiate(&mut world)?;
                Ok(())
            })()
        {
            self.inspector_error = Some(format!("{error:#}"));
            return Err(error);
        }
        doc.checkpoint();
        doc.scene = candidate;
        self.inspector_dirty = false;
        self.inspector_error = None;
        self.preview_dirty = true;
        Ok(())
    }
    pub(super) fn save_scene(&mut self) -> anyhow::Result<()> {
        ensure!(
            self.live.is_none(),
            "Play edits are temporary; stop Play before saving a scene"
        );
        self.component_reload.ensure_ready()?;
        self.commit_inspector()?;
        let mut world = World::new();
        world.component_types = self.world.component_types.clone();
        if let (Some(project), Some(doc)) = (&self.project, &self.document) {
            project.validate_scene(&doc.path, &doc.scene, &self.vfs, &world.component_types)?;
        }
        self.document
            .as_ref()
            .context("open a scene")?
            .scene
            .instantiate(&mut world)?;
        self.document.as_mut().context("open a scene")?.save()?;
        self.status = "Scene saved".into();
        Ok(())
    }
    pub(super) fn save_if_dirty(&mut self) -> anyhow::Result<()> {
        self.save_files(true)?;
        if self.unsaved() {
            self.save_scene()?;
        }
        Ok(())
    }
    pub(super) fn frame_selected(&mut self) {
        if self.component_handle.is_none() && self.frame_group() {
            return;
        }
        if self.component_handle.is_some()
            && let Some(pose) = self.edit_pose()
        {
            self.target = Vec3::from(pose.position);
            self.distance = (Vec3::from(pose.scale).length() * 2.5).clamp(2.0, 100.0);
            return;
        }
        if self.live.is_some()
            && let Some(id) = self.selected_id()
            && let Some(pose) = self.world.world_transform(&id)
        {
            self.target = Vec3::from(pose.position);
            self.distance = Vec3::from(pose.scale).length().max(1.0) * 3.0;
            return;
        }
        if let Some(doc) = &self.document {
            let mut paths = Vec::new();
            hierarchy::entity_paths(&doc.scene.entities, &mut Vec::new(), &mut paths);
            if let Some(index) = paths.iter().position(|path| *path == doc.selected)
                && let Some(id) = self.world.allocator.alive_entity_ids().nth(index)
                && let Some(transform) = self.world.world_transform(&id)
            {
                self.target = Vec3::from(transform.position);
                self.distance = transform
                    .scale
                    .into_iter()
                    .fold(3.0_f32, |m, s| m.max(s.abs() * 3.0));
            }
        }
    }
    pub(super) fn start_build(&mut self) -> anyhow::Result<()> {
        self.component_reload.ensure_ready()?;
        self.save_if_dirty()?;
        let mut project = self.project.clone().context("open a project")?;
        project.build.target = self.build_target;
        if self.build_destination.is_none() {
            self.build_destination = self.file_dialog("Choose game build folder").pick_folder();
        }
        let Some(destination) = self.build_destination.clone() else {
            return Ok(());
        };
        let kit = self.build_kit.clone();
        project
            .build
            .steam_sdk
            .clone_from(&self.preferences.steam_sdk);
        if project.build.encrypt_packs && project.build.target.supports_password() {
            project.build.password = Some(engine::packing::PackPassword::for_editor_build()?);
        }
        self.stop();
        let (sender, receiver) = mpsc::channel();
        self.job = Some(receiver);
        self.job_label = "Preparing game build…".into();
        self.logs.clear();
        self.browser_tab = browser::BrowserTab::Log;
        std::thread::spawn(move || {
            let result = (|| {
                let _ = sender.send(JobEvent::Line(
                    "Validating project and component types…".into(),
                ));
                project.validate()?;
                whatever_project_build::build_game(&project, kit.as_deref(), &destination, |line| {
                    let _ = sender.send(JobEvent::Line(line));
                })
            })()
            .map_err(|error| format!("{error:#}"));
            let _ = sender.send(JobEvent::Built(result));
        });
        Ok(())
    }
    pub(super) fn play(&mut self) -> anyhow::Result<()> {
        self.player_detached = self.ctx.input(|input| {
            input
                .events
                .iter()
                .rev()
                .find_map(|event| match event {
                    egui::Event::PointerButton {
                        button: egui::PointerButton::Primary,
                        pressed: false,
                        modifiers,
                        ..
                    } => Some(modifiers.shift),
                    egui::Event::Key {
                        key: egui::Key::Space | egui::Key::Enter,
                        pressed: true,
                        modifiers,
                        ..
                    } => Some(modifiers.shift),
                    _ => None,
                })
                .unwrap_or(input.modifiers.shift)
        }) || !cfg!(windows);
        self.begin_preview(None)
    }
    /// Both previews save and validate the same inputs and run the same installed player.
    /// The console lets a modder explicitly use Wasm even on a native game.
    pub(super) fn begin_preview(&mut self, server_vm: Option<ScriptVm>) -> anyhow::Result<()> {
        ensure!(
            self.job.is_none() && self.player.is_none() && self.studio.server.is_none(),
            "Stop the current preview or wait for the background job first."
        );
        let root = self.studio.root.clone();
        let project = if root.is_some() {
            self.save_files(true)?;
            self.refresh_workspace()?;
            if self.studio.target.is_none() {
                self.choose_test_game()?;
                if self.studio.target.is_none() {
                    return Ok(());
                }
            }
            self.compatible_game()?.clone()
        } else {
            self.component_reload.ensure_ready()?;
            self.save_if_dirty()?;
            self.project.clone().context("open a project")?
        };
        let vm = server_vm.unwrap_or_else(|| preview_vm(project.build.script_vm));
        vm.check_host()?;
        // A project received from someone else can request a native build.
        // Opening it must not implicitly authorize native execution in Play.
        if vm == ScriptVm::JscTrusted && !self.jsc_play_trusted {
            let mut dialog = rfd::MessageDialog::new()
                .set_title("Run with JavaScriptCore?")
                .set_description("All mods in this project will run without the Wasm memory and instruction limits. Only continue if you trust every mod.")
                .set_buttons(rfd::MessageButtons::OkCancel);
            if let Some(window) = &self.window {
                dialog = dialog.set_parent(window.as_ref());
            }
            if dialog.show() != rfd::MessageDialogResult::Ok {
                return Ok(());
            }
            self.jsc_play_trusted = true;
        }
        if root.is_none() && !project.build.packed && !project.path.try_exists()? {
            project.save()?;
        }
        let (sender, receiver) = mpsc::channel();
        self.job = Some(receiver);
        let label = if server_vm.is_some() {
            "Test server"
        } else {
            "Play"
        };
        self.job_label = format!("{label} · Checking game and mods…");
        self.logs.push(self.job_label.clone());
        std::thread::spawn(move || {
            let result = (|| {
                if let Some(root) = root {
                    studio::inspect(&project, Some(&root))?;
                } else {
                    project.validate()?;
                }
                let progress = |line| {
                    let _ = sender.send(JobEvent::Line(line));
                };
                #[cfg(not(test))]
                return whatever_project_build::prepare_player(vm, progress);
                #[cfg(test)]
                {
                    let editor = std::env::var_os("WHATEVER_STUDIO_EDITOR")
                        .context("Build the native editor before running the walkthrough")?;
                    whatever_project_build::prepare_player_for(Path::new(&editor), vm, progress)
                }
            })()
            .map_err(|e: anyhow::Error| format!("{e:#}"));
            let _ = sender.send(if server_vm.is_some() {
                JobEvent::Server(vm, result)
            } else {
                JobEvent::Player(vm, result)
            });
        });
        Ok(())
    }
    pub(super) fn launch_player(&mut self, path: &Path, vm: ScriptVm) -> anyhow::Result<()> {
        let project = if self.studio.root.is_some() {
            self.compatible_game()?
        } else {
            self.project.as_ref().context("open a project")?
        };
        ensure!(
            preview_vm(project.build.script_vm) == vm
                && (vm == ScriptVm::Wasm || self.jsc_play_trusted),
            "The scripting settings changed while the player was being prepared. Start Play again."
        );
        let mut command = Command::new(path);
        command.env("WHATEVER_SCRIPT_VM", vm.id());
        if let Some(app) = project.platform.steam_app_id
            && cfg!(all(
                target_arch = "x86_64",
                any(windows, target_os = "linux")
            ))
        {
            command
                .env("SteamAppId", app.to_string())
                .env("SteamGameId", app.to_string());
            if let Some(sdk) =
                engine::project::steam_sdk::resolve(self.preferences.steam_sdk.as_deref())
            {
                let cache = NativePlatform::cache_dir()
                    .context("Steam preview cache")?
                    .join("Whatever/steamworks");
                let root =
                    engine::project::steam_sdk::prepare_play(&sdk, &cache, std::env::consts::OS)
                        .context("Check Steamworks SDK in Project & build settings → Platforms")?;
                command.env("STEAM_SDK_LOCATION", root);
            }
        }
        command.arg("--project").arg(&project.path);
        self.studio.show_scene();
        if let Some(root) = &self.studio.root {
            command.arg("--user-mod").arg(root);
        }
        if !self.player_detached {
            command.env("WHATEVER_EDITOR_EMBEDDED", "1");
            #[cfg(windows)]
            player::EmbeddedWindow::configure(
                &mut command,
                self.window.as_ref().context("editor window")?,
                self.viewport,
                self.ctx.pixels_per_point(),
            )?;
        }
        #[cfg(windows)]
        {
            use std::os::windows::process::CommandExt;
            command.creation_flags(0x08000000);
        }
        let link = engine::runtime::EditorServer::listen()?;
        command
            .env("WHATEVER_EDITOR_ENDPOINT", &link.endpoint)
            .env("WHATEVER_EDITOR_TOKEN", &link.token);
        let mut child = command
            .env("NO_COLOR", "1")
            .stdout(std::process::Stdio::piped())
            .stderr(std::process::Stdio::piped())
            .spawn()
            .context("start player")?;
        self.capture_player_output(&mut child);
        self.player = Some(child);
        let saved = self.document.take();
        self.live = Some(live::LiveSession::new(link, saved));
        self.document = Some(Document::live(SceneDocument::default()));
        self.view = live::View::Play;
        self.sync_selection();
        self.status = "Playing — close the game window or press Stop".into();
        self.logs.push(self.status.clone());
        Ok(())
    }
    pub(super) fn capture_player_output(&mut self, child: &mut Child) {
        let (send, recv) = mpsc::sync_channel(1024);
        fn read_output(
            reader: impl std::io::Read + Send + 'static,
            send: mpsc::SyncSender<String>,
        ) {
            std::thread::spawn(move || {
                use std::io::BufRead;
                for line in std::io::BufReader::new(reader)
                    .lines()
                    .map_while(Result::ok)
                {
                    if let Err(mpsc::TrySendError::Disconnected(_)) =
                        send.try_send(engine::logging::strip_ansi(&line))
                    {
                        break;
                    }
                }
            });
        }
        if let Some(stream) = child.stdout.take() {
            read_output(stream, send.clone());
        }
        if let Some(stream) = child.stderr.take() {
            read_output(stream, send);
        }
        self.player_messages = Some(recv);
    }
    pub(super) fn stop(&mut self) {
        self.studio.server = None;
        self.player_host = None;
        if let Some(session) = self.live.take() {
            self.document = session.saved;
            self.view = live::View::Scene;
            self.preview_dirty = true;
            self.component_handle = None;
            self.gizmo_drag = None;
            self.sync_selection();
        }
        if let Some(mut child) = self.player.take() {
            let _ = child.kill();
            let _ = child.wait();
            self.status = "Play stopped".into();
            #[cfg(windows)]
            if let Some(window) = &self.window {
                player::EmbeddedWindow::focus_editor(window);
            }
        }
    }
    pub(super) fn import_asset(&mut self, path: &Path) -> anyhow::Result<String> {
        let canonical = path.canonicalize()?;
        if let Some(resource) = self.resources.iter().find(|resource| {
            !resource.scene
                && !resource.directory
                && !resource.uri.is_empty()
                && self.reference_allowed(&resource.mod_id)
                && resource
                    .path
                    .canonicalize()
                    .is_ok_and(|candidate| candidate == canonical)
        }) {
            return Ok(resource.uri.clone());
        }
        let owner = self
            .document
            .as_ref()
            .and_then(|doc| self.scene_owner(&doc.path).ok())
            .unwrap_or(self.active_mod);
        let (id, root) = self
            .mod_roots
            .get(owner)
            .context("choose a destination mod")?;
        let manifest: engine::mods::ModManifest =
            toml::from_str(&std::fs::read_to_string(root.join("mod.toml"))?)?;
        let assets = if manifest.assets.root == "." {
            root.clone()
        } else {
            engine::sandbox::resolve_contained(root, &manifest.assets.root)?
        };
        std::fs::create_dir_all(&assets)?;
        let filename = path.file_name().context("asset filename")?;
        let mut destination = assets.join(filename);
        let mut index = 2;
        while destination.exists() {
            let stem = path.file_stem().unwrap_or_default().to_string_lossy();
            let ext = path.extension().unwrap_or_default().to_string_lossy();
            destination = assets.join(format!("{stem}-{index}.{ext}"));
            index += 1;
        }
        std::fs::copy(path, &destination)?;
        let uri = format!(
            "{id}://{}",
            destination
                .file_name()
                .unwrap_or_default()
                .to_string_lossy()
        );
        self.refresh_resources()?;
        Ok(uri)
    }
}

// Play runs on the editor host even when the selected kit targets Windows.
fn preview_vm(preference: ScriptVm) -> ScriptVm {
    if preference.check_host().is_ok() {
        preference
    } else {
        ScriptVm::Wasm
    }
}
