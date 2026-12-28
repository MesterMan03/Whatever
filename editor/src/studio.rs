use super::*;
use anyhow::Result;
use engine::{packing::ModProject, runtime::RuntimeMode};
use std::{collections::BTreeMap, fs};

#[cfg(test)]
mod tests {
    use super::*;
    use engine::project::{ModOptions, create_mod, create_project, default_core};

    #[test]
    fn visual_patches_survive_reopening_and_packaging_without_copying_the_base() -> Result<()> {
        let dir = std::env::temp_dir().join(format!(
            "studio-visual-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)?
                .as_nanos()
        ));
        fs::create_dir(&dir)?;
        let game = create_project(
            &dir.join("source"),
            "visual_game",
            "Visual",
            &default_core()?,
        )?;
        let source = dir.join("source/mods/core/scenes/main.wscene");
        let original = fs::read(&source)?;
        let root = dir.join("add_on");
        ModProject::create(&root, "add_on", "Add-on", Some(&game))?;
        fs::create_dir(root.join("scenes"))?;
        fs::write(root.join("scenes/own.wscene"), &original)?;
        fs::create_dir_all(root.join("assets"))?;
        fs::copy(
            engine::project::starter_library()?.join("meshes/cube.obj"),
            root.join("assets/sample.obj"),
        )?;
        fs::create_dir_all(root.join("prefabs"))?;
        let prefab = serde_json::json!({"version":1,"name":"Display","entity":{"name":"Display","children":[{"name":"Part"}]}});
        fs::write(
            root.join("prefabs/sample.wprefab"),
            serde_json::to_vec(&prefab)?,
        )?;
        let mut editor = Editor::new(None, None);
        editor.studio.root = Some(root.canonicalize()?);
        editor.studio.target = Some(game.clone());
        editor.refresh_workspace()?;
        editor.reload_mod_scene()?;
        assert!(editor.scene_readonly());
        editor.open_local(&root, "scenes/own.wscene")?;
        assert!(!editor.scene_readonly());
        editor.action(Action::AddEntity)?;
        let original_camera = (editor.target, editor.distance);
        editor.open_local(&root, "assets/sample.obj")?;
        assert!(editor.scene_readonly());
        let doc = editor.document.as_ref().context("preview")?;
        assert!(
            doc.scene.entities[0]
                .components
                .contains_key("core:mesh_renderer")
        );
        let mut world = World::new();
        doc.scene.instantiate(&mut world)?;
        editor.world = world;
        editor.viewport = egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(640., 480.));
        editor.document.as_mut().context("model")?.selected = vec![0];
        assert!(editor.frame_group());
        editor.open_local(&root, "prefabs/sample.wprefab")?;
        assert_eq!(
            editor.document.as_ref().context("prefab")?.scene.entities[0].children[0].name,
            "Part"
        );
        editor.restore_preview();
        assert_eq!((editor.target, editor.distance), original_camera);
        assert!(editor.unsaved());
        editor.save_scene()?;
        assert_eq!(
            Document::open(&root.join("scenes/own.wscene"))?
                .scene
                .entities
                .len(),
            3
        );
        let asset = Asset {
            owner: "core".into(),
            name: "scenes/main.wscene".into(),
            target: Some("core://scenes/main.wscene".into()),
        };
        editor.select_asset(asset.clone(), "preview")?;
        assert!(editor.scene_readonly());
        editor.select_asset(asset, "json")?;
        assert!(!editor.scene_readonly());
        editor.select(vec![0])?;
        editor.inspector_entity.as_mut().context("camera")?.name = "New camera".into();
        editor.inspector_dirty = true;
        editor.save_scene()?;
        let name = "changes/patch/core/scenes/main.wscene";
        assert!(fs::metadata(root.join(name))?.len() < original.len() as u64);
        assert!(!root.join("changes/original").exists());
        assert_eq!(fs::read(&source)?, original);
        editor.open_local(&root, name)?;
        assert_eq!(
            editor.document.as_ref().context("scene")?.scene.entities[0].name,
            "New camera"
        );
        let package = dir.join("add_on.wmod");
        engine::packing::build_mod(&root, &package)?;
        let (_, vfs) = game.editing_registry_with_mod(Some(&package))?;
        let data = vfs.read(&engine::scene::scene_path("core://main")?)?;
        assert_eq!(SceneDocument::parse(&data)?.entities[0].name, "New camera");
        drop(vfs);
        drop(editor);
        fs::remove_dir_all(dir)?;
        Ok(())
    }

    #[test]
    fn studio_edits_a_packed_base_mod_without_touching_the_game() -> Result<()> {
        let dir = std::env::temp_dir().join(format!(
            "studio-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)?
                .as_nanos()
        ));
        fs::create_dir(&dir)?;
        let source = dir.join("source");
        let mut game = create_project(&source, "studio_game", "Test", &default_core()?)?;
        let base = create_mod(
            &source.join("mods/other"),
            &ModOptions::new("other", "Other"),
        )?;
        game.mods.push("mods/other".into());
        game.save()?;
        let greeting = source.join("mods/core/assets/greeting.txt");
        fs::write(&greeting, "hello\nworld\n")?;
        let key = "core://greeting.txt";
        let edited = engine::mods::begin_change(&base, "text", key, &fs::read(&greeting)?)?;
        fs::write(&edited, "hello\nearth\n")?;
        let packed = dir.join("packed");
        engine::packing::pack_project(&game, &packed)?;
        let target = Project::open(&packed)?;
        let root = dir.join("add_on");
        ModProject::create(&root, "add_on", "Add-on", Some(&target))?;
        let mut editor = Editor::new(None, None);
        editor.studio.root = Some(root.clone());
        editor.studio.target = Some(target);
        editor.refresh_workspace()?;
        editor.reload_mod_scene()?;
        assert!(editor.document.is_some());
        let tree = editor.catalog()?;
        let file = tree.folders["core"].folders["assets"]
            .files
            .iter()
            .find(|f| f.name == "assets/greeting.txt")
            .context("missing packed asset")?;
        editor.select_asset(file.clone(), "preview")?;
        assert_eq!(editor.studio.tabs.text(), Some("hello\nearth\n"));
        let work = engine::mods::begin_change(
            &root,
            "text",
            key,
            editor.studio.tabs.text().context("preview")?.as_bytes(),
        )?;
        fs::write(work, "welcome\nearth\n")?;
        editor.refresh_workspace()?;
        let relative = "changes/text/core/greeting.txt";
        editor.open_local(&root, relative)?;
        assert_eq!(editor.studio.tabs.text(), Some("welcome\nearth\n"));
        let (_, merged) = editor
            .compatible_game()?
            .editing_registry_with_mod(Some(&root))?;
        assert_eq!(
            merged.read(&engine::vfs::VfsPath::parse(key).context("key")?)?,
            b"welcome\nearth\n"
        );
        let ctx = editor.ctx.clone();
        // Exercise the real quick editor with a text event and Save shortcut.
        // A tab switch through the scene must preserve the unsaved buffer.
        let script = "quick.ts";
        fs::write(root.join(script), "// sample")?;
        editor.open_local(&root, script)?;
        let frame = |editor: &mut Editor, events: Vec<egui::Event>| {
            let _ = ctx.run(
                egui::RawInput {
                    screen_rect: Some(egui::Rect::from_min_size(
                        egui::Pos2::ZERO,
                        egui::vec2(1280., 720.),
                    )),
                    events,
                    ..Default::default()
                },
                |ctx| editor.ui(ctx),
            );
        };
        frame(&mut editor, vec![]);
        let text_id = editor
            .studio
            .tabs
            .active_editor_id()
            .context("missing file editor")?;
        ctx.memory_mut(|mem| mem.request_focus(text_id));
        frame(&mut editor, vec![egui::Event::Text("!".into())]);
        assert!(editor.studio.tabs.dirty());
        editor.studio.show_scene();
        frame(&mut editor, vec![]);
        editor.open_local(&root, script)?;
        frame(
            &mut editor,
            vec![egui::Event::Key {
                key: egui::Key::S,
                physical_key: None,
                pressed: true,
                repeat: false,
                modifiers: egui::Modifiers::COMMAND,
            }],
        );
        assert!(!editor.studio.tabs.dirty());
        assert!(fs::read_to_string(root.join(script))?.contains('!'));
        editor.open_local(&root, relative)?;
        frame(&mut editor, vec![]);
        assert!(!editor.viewport.is_positive());
        for tab in [0, 1, 2] {
            editor.studio.show_scene();
            editor.studio.tab = tab;
            let frame = ctx.run(
                egui::RawInput {
                    screen_rect: Some(egui::Rect::from_min_size(
                        egui::Pos2::ZERO,
                        egui::vec2(1280., 720.),
                    )),
                    ..Default::default()
                },
                |ctx| editor.ui(ctx),
            );
            assert!(!frame.shapes.is_empty());
            assert!(editor.viewport.is_positive());
        }
        let (sender, receiver) = mpsc::channel();
        editor.job = Some(receiver);
        sender.send(JobEvent::Line("test diagnostic".into()))?;
        sender.send(JobEvent::Player(
            ScriptVm::Wasm,
            Err("Preparation failed".into()),
        ))?;
        editor.poll_jobs();
        assert!(editor.browser_tab == browser::BrowserTab::Log);
        assert!(editor.logs.ends_with(&[
            "test diagnostic".to_string(),
            "Preparation failed".to_string()
        ]));
        assert_eq!(fs::read_to_string(greeting)?, "hello\nworld\n");
        assert_eq!(fs::read_to_string(edited)?, "hello\nearth\n");
        fs::remove_dir_all(dir)?;
        Ok(())
    }
}

/// Match the Studio toolbar controls even for shorter monospace fonts.
pub(super) fn input(text: &mut String) -> egui::TextEdit<'_> {
    egui::TextEdit::singleline(text)
        .min_size(egui::vec2(0., 29.))
        .margin(egui::Margin::symmetric(6, 2))
        .vertical_align(egui::Align::Center)
}

pub(super) fn primary(label: &str) -> egui::Button<'_> {
    egui::Button::new(
        egui::RichText::new(label)
            .strong()
            .color(egui::Color32::from_rgb(16, 23, 34)),
    )
    .fill(egui::Color32::from_rgb(129, 174, 248))
}

pub(super) struct Preview {
    previous: Option<Document>,
    camera: ([f32; 2], Vec3, f32),
    asset: Option<Asset>,
    local: Option<(PathBuf, String)>,
    pub fit: bool,
}
#[derive(Default)]
pub(super) struct Studio {
    pub root: Option<PathBuf>,
    pub preview: Option<Preview>,
    pub target: Option<Project>,
    pub creating: Option<workspace::NewWorkspace>,
    pub mixin: Option<mixin_editor::Wizard>,
    pub export: Option<workspace::Export>,
    pub new_script: Option<(String, String)>,
    pub tab: u8,
    pub settings: u8,
    info: Option<ModProject>,
    pub(super) name: String,
    pub(super) hide_left: bool,
    pub(super) hide_right: bool,
    thumbs: BTreeMap<String, Option<egui::TextureHandle>>,
    pub(super) info_universal: bool,
    search: String,
    assets: Option<Tree>,
    pub(super) tabs: files::Tabs,
    pub guide: guide::Guide,
    files: Vec<String>,
    pub report: Vec<String>,
    pub review: changes::Review,
    pub server: Option<server_preview::Server>,
}
pub(super) struct Change<'a> {
    pub method: &'static str,
    pub target: &'a str,
    pub file: &'a str,
}
impl<'a> Change<'a> {
    pub(super) fn parse(file: &'a str) -> Option<Self> {
        let (kind, target) = file.strip_prefix("changes/")?.split_once('/')?;
        let method = match kind {
            "patch" => "Patch",
            "replace" => "Replacement",
            "binary" => "Binary patch",
            "text" => "Text patch",
            "json" => "Structural patch",
            "mixin" => "Script mixin",
            _ => return None,
        };
        Some(Self {
            method,
            target,
            file,
        })
    }
}
impl Studio {
    pub(super) fn changes(&self) -> Vec<Change<'_>> {
        self.files
            .iter()
            .filter_map(|file| Change::parse(file))
            .collect()
    }
    pub(super) fn invalidate_assets(&mut self) {
        self.assets = None;
        self.thumbs.clear();
    }
}
#[derive(Clone, PartialEq)]
pub(super) struct Asset {
    pub owner: String,
    pub name: String,
    pub target: Option<String>,
}
#[derive(Default)]
struct Tree {
    folders: BTreeMap<String, Tree>,
    files: Vec<Asset>,
}
impl Tree {
    fn insert(&mut self, asset: Asset) {
        let mut node = self.folders.entry(asset.owner.clone()).or_default();
        for dir in asset.name.split('/').take(asset.name.matches('/').count()) {
            node = node.folders.entry(dir.to_owned()).or_default()
        }
        node.files.push(asset)
    }
    fn sort(&mut self) {
        self.files
            .sort_by_cached_key(|a| browser::file_order(&a.name, false));
        for folder in self.folders.values_mut() {
            folder.sort();
        }
    }
    fn matches(&self, q: &str) -> bool {
        q.is_empty()
            || self.files.iter().any(|a| a.name.to_lowercase().contains(q))
            || self.folders.values().any(|d| d.matches(q))
    }
    fn ui(
        &self,
        ui: &mut egui::Ui,
        q: &str,
        request: &mut Option<(Asset, &'static str)>,
        top: bool,
    ) {
        for (name, folder) in &self.folders {
            if !folder.matches(q) {
                continue;
            }
            if !q.is_empty() {
                ui.push_id(name, |ui| folder.ui(ui, q, request, false));
                continue;
            }
            egui::CollapsingHeader::new(egui::RichText::new(name).strong())
                .default_open(top)
                .open((!q.is_empty()).then_some(true))
                .show(ui, |ui| folder.ui(ui, q, request, false));
        }
        for file in &self.files {
            if !file.name.to_lowercase().contains(q) {
                continue;
            }
            let short = file.name.rsplit('/').next().unwrap_or(&file.name);
            let (r, response) = ui.allocate_exact_size(
                egui::vec2(ui.available_width(), if q.is_empty() { 26. } else { 46. }),
                egui::Sense::click(),
            );
            if ui.is_rect_visible(r) {
                if response.hovered() {
                    ui.painter()
                        .rect_filled(r, 4., egui::Color32::from_rgb(43, 51, 63));
                }
                browser::icon(ui, r.left_center() + egui::vec2(12., 0.), 7., short);
                let mut job = egui::text::LayoutJob::simple_singleline(
                    short.into(),
                    egui::FontId::proportional(14.),
                    ui.visuals().text_color(),
                );
                job.wrap.max_width = (r.width() - 30.).max(1.);
                job.wrap.max_rows = 1;
                job.wrap.break_anywhere = true;
                let g = ui.fonts(|f| f.layout_job(job));
                let offset = if q.is_empty() { 0. } else { -9. };
                ui.painter().galley(
                    r.left_center() + egui::vec2(26., offset - g.size().y / 2.),
                    g,
                    DIM,
                );
                if !q.is_empty() {
                    let folder = if let Some((parent, _)) = file.name.rsplit_once('/') {
                        format!("{} / {parent}", file.owner)
                    } else {
                        file.owner.clone()
                    };
                    let mut job = egui::text::LayoutJob::simple_singleline(
                        folder,
                        egui::FontId::proportional(12.),
                        DIM,
                    );
                    job.wrap.max_width = (r.width() - 30.).max(1.);
                    job.wrap.max_rows = 1;
                    job.wrap.break_anywhere = true;
                    let g = ui.fonts(|f| f.layout_job(job));
                    ui.painter()
                        .galley(r.left_center() + egui::vec2(26., 2.), g, DIM);
                }
            }
            let response = response.on_hover_text(&file.name);
            if response.clicked() {
                *request = Some((file.clone(), "preview"))
            }
            response.context_menu(|ui| {
                if ui.button("Preview").clicked() {
                    *request = Some((file.clone(), "preview"));
                    ui.close()
                }
                if let Some(mode) = methods(ui, file) {
                    *request = Some((file.clone(), mode));
                    ui.close()
                }
            });
        }
    }
}
pub(super) fn methods(ui: &mut egui::Ui, file: &Asset) -> Option<&'static str> {
    file.target.as_ref()?;
    let ext = file.name.rsplit('.').next().unwrap_or("");
    let script = matches!(
        ext,
        "ts" | "js" | "jsx" | "tsx" | "mjs" | "cjs" | "cts" | "mts"
    );
    let structured = matches!(ext, "json" | "wprefab" | "wscene");
    let choice = |ui: &mut egui::Ui, title: &str, detail: &str| {
        let (r, response) = ui.allocate_exact_size(egui::vec2(276., 44.), egui::Sense::click());
        if response.hovered() {
            ui.painter()
                .rect_filled(r, 5., egui::Color32::from_rgb(46, 62, 81));
        }
        ui.painter().text(
            r.min + egui::vec2(9., 3.),
            egui::Align2::LEFT_TOP,
            title,
            egui::FontId::proportional(14.),
            egui::Color32::WHITE,
        );
        ui.painter().text(
            r.min + egui::vec2(9., 23.),
            egui::Align2::LEFT_TOP,
            detail,
            egui::FontId::proportional(12.),
            DIM,
        );
        response.clicked()
    };
    if script
        && choice(
            ui,
            "Add script mixin",
            "Attach code to a method in this script.",
        )
    {
        return Some("mixin");
    }
    if structured
        && choice(
            ui,
            "Structural patch",
            "Change selected fields in a JSON document.",
        )
    {
        return Some("json");
    }
    if (structured
        || script
        || matches!(
            ext,
            "wgsl"
                | "wmat"
                | "txt"
                | "csv"
                | "obj"
                | "toml"
                | "md"
                | "xml"
                | "glsl"
                | "ini"
                | "yaml"
                | "yml"
        ))
        && choice(
            ui,
            "Text patch",
            "Match and update lines using nearby text.",
        )
    {
        return Some("text");
    }
    if choice(ui, "Binary patch", "Save only changed bytes or pixels.") {
        return Some("binary");
    }
    if choice(
        ui,
        "Replace asset",
        "Overwrite the entire file when your mod loads.",
    ) {
        return Some("replace");
    }
    None
}

pub(super) fn target(path: &Path) -> Result<Project> {
    let mut p = Project::open(path)?;
    if p.build.encrypt_packs && p.build.packed {
        p.build.password = Some(engine::packing::PackPassword::for_editor_open()?)
    }
    Ok(p)
}
pub(super) fn inspect(game: &Project, workspace: Option<&Path>) -> Result<Vec<String>> {
    let mut report = Vec::new();
    for mode in game.modes()? {
        for line in inspect_mode(game, workspace, mode)? {
            if !report.contains(&line) {
                report.push(line)
            }
        }
    }
    Ok(report)
}

pub(super) fn inspect_mode(
    game: &Project,
    workspace: Option<&Path>,
    mode: RuntimeMode,
) -> Result<Vec<String>> {
    let (registry, _) = game.registry_with_mod(mode, workspace)?;
    engine::script::load_component_types(&mut World::new(), &registry)?;
    Ok(registry.modifications)
}
impl Editor {
    pub(super) fn open_workspace(&mut self, path: &Path) -> Result<()> {
        ensure!(
            self.job.is_none(),
            "Wait for the background job before switching workspaces"
        );
        if path.file_name().is_none_or(|x| x != "mod.wproject") {
            return self.change_project(Project::open(path)?);
        }
        if !self.confirm_leave()? {
            return Ok(());
        }
        let root = path
            .parent()
            .context("missing workspace folder")?
            .canonicalize()?;
        let info = ModProject::parse(&fs::read(path)?)?;
        let manifest: engine::mods::ModManifest =
            toml::from_str(&fs::read_to_string(root.join("mod.toml"))?)?;
        let saved = fs::read_to_string(root.join(".whatever/game.path"))
            .ok()
            .map(PathBuf::from)
            .filter(|p| p.is_file());
        let game = if info.universal {
            saved.as_deref().map(target).transpose()?
        } else {
            let path = match saved {
                Some(p) => p,
                None => {
                    let Some(p) = self
                        .file_dialog("Locate the target game's whatever.wproject")
                        .add_filter("Game project", &["wproject"])
                        .pick_file()
                    else {
                        return Ok(());
                    };
                    p
                }
            };
            let game = target(&path)?;
            ensure!(
                info.game.as_deref() == Some(&game.game_id()),
                "Expected game {}",
                info.game.as_deref().unwrap_or("")
            );
            ModProject::bind(&root, &game)?;
            Some(game)
        };
        if root.join("tsconfig.json").exists() {
            engine::project::bind_sdk(&root)?
        } else {
            engine::project::configure_types(&root)?
        }
        self.stop();
        self.component_reload.reset();
        self.jsc_play_trusted = false;
        self.project = None;
        self.document = None;
        self.resources.clear();
        self.mod_roots = vec![(manifest.meta.id.clone(), root.clone())];
        self.active_mod = 0;
        self.mod_dependencies.clear();
        self.preview_dirty = true;
        self.vfs = LayeredVfs::new();
        self.studio = Studio {
            root: Some(root),
            tab: if info.universal { 0 } else { 1 },
            name: manifest.meta.name,
            info: Some(info),
            target: game,
            ..Default::default()
        };
        self.preferences.remember(path);
        self.status = "Workspace opened".into();
        self.logs.push(format!(
            "Opened {} · {}",
            self.studio.name,
            display_path(path)
        ));
        self.refresh_workspace()?;
        self.mesh_cache.clear();
        self.studio.show_scene();
        self.world = World::new();
        self.inspector_dirty = false;
        self.inspector_entity = None;
        self.inspector_error = None;
        self.browser_tab = browser::BrowserTab::Assets;
        self.asset_search.clear();
        self.tool = viewport::Tool::Select;
        self.component_handle = None;
        self.gizmo_drag = None;
        self.reload_mod_scene()?;
        self.refresh_target_types()?;
        if let Some(window) = &self.window {
            window.set_title(&format!("{} — Whatever Editor", self.studio.name))
        }
        Ok(())
    }
    pub(super) fn refresh_target_types(&self) -> Result<()> {
        let (Some(game), Some(root)) = (&self.studio.target, &self.studio.root) else {
            return Ok(());
        };
        game.bind_mod_sdks(root)?;
        let mut ids: std::collections::BTreeSet<_> = self
            .studio
            .files
            .iter()
            .filter_map(|s| s.strip_prefix("changes/mixin/")?.split('/').next())
            .collect();
        for mode in game.modes()? {
            if ids.is_empty() {
                break;
            }
            let (registry, _) = game.registry(mode)?;
            for item in registry.iter() {
                let id = item.manifest.meta.id.as_str();
                if ids.remove(id) {
                    engine::script::bind_target_types(root, &registry, id)?;
                }
            }
        }
        Ok(())
    }
    pub(super) fn refresh_workspace(&mut self) -> Result<()> {
        let root = self.studio.root.clone().context("open a mod")?;
        let root = root.as_path();
        if let Ok(manifest) =
            toml::from_str::<engine::mods::ModManifest>(&fs::read_to_string(root.join("mod.toml"))?)
        {
            self.resources.clear();
            self.mod_dependencies.clear();
            self.mod_dependencies.insert(
                manifest.meta.id.clone(),
                manifest.dependencies.keys().cloned().collect(),
            );
            self.collect_mod_files(root, &manifest)?;
            self.resources
                .sort_by_cached_key(|a| browser::file_order(&a.relative, a.directory));
            self.refresh_prefabs()?;
            self.studio.name = manifest.meta.name;
        }
        self.studio.thumbs.clear();
        self.studio.files = engine::mods::workspace_files(root)?;
        self.studio
            .files
            .sort_by_cached_key(|name| browser::file_order(name, false));
        self.studio.review.validation = None;
        self.studio.info = Some(ModProject::parse(&fs::read(root.join("mod.wproject"))?)?);
        self.studio.info_universal = self.studio.info.as_ref().is_some_and(|p| p.universal);
        if self.studio.info_universal && self.studio.tab == 1 {
            self.studio.tab = 0
        }
        self.studio.assets = None;
        Ok(())
    }
    pub(super) fn compatible_game(&self) -> Result<&Project> {
        let game = self.studio.target.as_ref().context("Choose a test game")?;
        ensure!(
            self.studio
                .info
                .as_ref()
                .context("missing metadata")?
                .matches(&game.game_id(), &game.game.version)?,
            "Game version changed. Check changes and update compatibility first."
        );
        Ok(game)
    }
    pub(super) fn build_workspace(&mut self) -> Result<()> {
        let root = self.studio.root.clone().context("open a mod")?;
        self.refresh_workspace()?;
        if self.studio.target.is_some() {
            self.compatible_game()?;
        }
        let manifest: engine::mods::ModManifest =
            toml::from_str(&fs::read_to_string(root.join("mod.toml"))?)?;
        let output = root
            .parent()
            .context("mod parent")?
            .join(format!("{}.wmod", manifest.meta.id));
        self.studio.export = Some(workspace::Export::new(&output));
        Ok(())
    }
    pub(super) fn export_workspace(&mut self, output: PathBuf) -> Result<()> {
        let root = self.studio.root.clone().context("open a mod")?;
        self.logs.push(format!(
            "Build · Checking {} and writing {}",
            self.studio.name,
            display_path(&output)
        ));
        let project = self.studio.target.clone();
        let (tx, rx) = mpsc::channel();
        self.job = Some(rx);
        self.job_label = "Checking changes and building mod…".into();
        std::thread::spawn(move || {
            let result = (|| -> Result<PathBuf> {
                if let Some(game) = project {
                    inspect(&game, Some(&root))?;
                }
                engine::packing::build_mod(&root, &output)?;
                Ok(output)
            })()
            .map_err(|e| format!("{e:#}"));
            let _ = tx.send(JobEvent::Built(result));
        });
        Ok(())
    }
    pub(super) fn choose_test_game(&mut self) -> Result<()> {
        ensure!(
            self.studio.info_universal,
            "Only universal mods can switch test games"
        );
        ensure!(
            self.job.is_none() && self.player.is_none() && self.studio.server.is_none(),
            "Stop the preview or wait for the current job first."
        );
        let Some(p) = self
            .file_dialog("Choose a test game")
            .add_filter("Game project", &["wproject"])
            .pick_file()
        else {
            return Ok(());
        };
        let game = target(&p)?;
        let root = self.studio.root.as_ref().context("Open a mod")?;
        ModProject::bind(root, &game)?;
        self.studio.target = Some(game);
        self.jsc_play_trusted = false;
        self.studio.review.validation = None;
        self.studio.report.clear();
        self.reload_mod_scene()?;
        self.refresh_target_types()?;
        self.status = "Test game selected. Mod compatibility is still universal.".into();
        Ok(())
    }
    pub(super) fn workspace_settings(&mut self) -> Result<()> {
        self.edit_mod()
    }
    fn catalog(&self) -> Result<Tree> {
        let game = self
            .project
            .as_ref()
            .or(self.studio.target.as_ref())
            .context("Choose a target game")?;
        let mut tree = Tree::default();
        for mode in game.modes()? {
            let (registry, _) = game.registry(mode)?;
            for item in registry.iter() {
                let id = &item.manifest.meta.id;
                if tree.folders.contains_key(id) {
                    continue;
                }
                for name in registry.content(id)?.paths(false)? {
                    if name.starts_with("changes/") {
                        continue;
                    }
                    let target =
                        engine::project::resource_uri(&item.manifest, &name).or_else(|| {
                            (name.starts_with("scripts/")
                                || name.ends_with(".ts")
                                || name.ends_with(".js"))
                            .then(|| format!("{id}://{name}"))
                        });
                    tree.insert(Asset {
                        owner: id.clone(),
                        name,
                        target,
                    });
                }
            }
        }
        tree.sort();
        Ok(tree)
    }
    pub(super) fn select_asset(&mut self, file: Asset, mode: &str) -> Result<()> {
        let game = self
            .project
            .as_ref()
            .or(self.studio.target.as_ref())
            .context("choose game")?;
        if mode == "preview"
            && let Some(uri) = file.target.clone()
            && matches!(file.name.rsplit('.').next(), Some("glb" | "gltf" | "obj"))
        {
            return self.preview_asset(&file.name.clone(), &uri, &[], Some(file), None);
        }
        let game_path = game.path.clone();
        let pair = game
            .modes()?
            .into_iter()
            .find_map(|mode| {
                game.registry(mode)
                    .ok()
                    .filter(|(registry, _)| registry.get(&file.owner).is_some())
            })
            .context("asset owner is not loaded on a supported side")?;
        let bytes = if let Some(uri) = file
            .target
            .as_deref()
            .and_then(engine::vfs::VfsPath::parse)
            .filter(|p| pair.1.exists(p))
        {
            pair.1.read(&uri)?
        } else {
            pair.0.content(&file.owner)?.read(&file.name)?
        };
        if mode == "preview" {
            if let Some(uri) = file.target.clone()
                && matches!(file.name.rsplit('.').next(), Some("wscene" | "wprefab"))
            {
                return self.preview_asset(&file.name.clone(), &uri, &bytes, Some(file), None);
            }
            self.studio.tabs.open_game(&self.ctx, file, bytes);
            return Ok(());
        }
        let root = if let Some(root) = &self.studio.root {
            root.clone()
        } else {
            let (id, root) = self
                .mod_roots
                .get(self.active_mod)
                .context("select a destination mod")?;
            ensure!(
                id != &file.owner,
                "Select another mod as the destination in Files"
            );
            root.clone()
        };
        if mode == "mixin" {
            let sdk_root = if self.studio.root.is_none() && !root.join("tsconfig.json").is_file() {
                game_path.parent().context("missing game directory")?
            } else {
                &root
            };
            let sdk_root = sdk_root.to_owned();
            let key = file
                .target
                .as_deref()
                .context("Missing script path")?
                .replacen("://", "/", 1);
            let name = format!("changes/mixin/{key}");
            if engine::sandbox::resolve_contained(&root, &name)?.is_file() {
                return self.open_local(&root, &name);
            }
            self.studio.mixin = Some(mixin_editor::Wizard::new(
                root, sdk_root, file, pair.0, bytes,
            )?);
            return Ok(());
        }
        self.create_working_copy(
            &root,
            mode,
            file.target.as_deref().context("not an editable resource")?,
            &bytes,
        )
    }

    pub(super) fn create_working_copy(
        &mut self,
        root: &Path,
        mode: &str,
        target: &str,
        bytes: &[u8],
    ) -> Result<()> {
        let path = if matches!(mode, "json" | "text" | "binary") {
            engine::mods::begin_patch(root, mode, target, bytes)?
        } else {
            engine::mods::begin_change(root, mode, target, bytes)?
        };
        if mode == "mixin" {
            let game = self
                .project
                .as_ref()
                .or(self.studio.target.as_ref())
                .context("Choose game")?;
            if self.studio.root.is_none() {
                game.bind_sdks()?;
            } else {
                game.bind_mod_sdks(root)?;
            }
        }
        if self.studio.root.is_some() {
            self.refresh_workspace()?;
        } else {
            self.refresh_file_inventory()?;
        }
        let relative = path
            .strip_prefix(root)?
            .to_string_lossy()
            .replace('\\', "/");
        self.open_local(root, &relative)?;
        self.status = format!("Working copy · {}", display_path(&path));
        Ok(())
    }
    pub(super) fn edit_working_file(&mut self, path: &Path) -> Result<()> {
        ensure!(
            !cfg!(test),
            "Cannot launch an external application during tests"
        );
        let ext = path
            .extension()
            .and_then(|v| v.to_str())
            .unwrap_or_default();
        if matches!(ext, "png" | "bmp" | "jpg" | "jpeg") {
            #[cfg(windows)]
            {
                Command::new("mspaint.exe")
                    .arg(engine::project::portable_path(path))
                    .spawn()?;
            }
            #[cfg(not(windows))]
            {
                Command::new(if cfg!(target_os = "macos") {
                    "open"
                } else {
                    "xdg-open"
                })
                .arg(path)
                .spawn()?;
            }
            return Ok(());
        }
        if matches!(
            ext,
            "ts" | "js"
                | "tsx"
                | "jsx"
                | "mts"
                | "cts"
                | "mjs"
                | "cjs"
                | "glsl"
                | "json"
                | "wprefab"
                | "wscene"
                | "toml"
                | "txt"
                | "wgsl"
                | "wmat"
                | "wproject"
                | "md"
                | "csv"
                | "obj"
        ) {
            return self.open_script(path);
        }
        let parent = path.parent().context("missing parent")?;
        Command::new(if cfg!(windows) {
            "explorer.exe"
        } else if cfg!(target_os = "macos") {
            "open"
        } else {
            "xdg-open"
        })
        .arg(engine::project::portable_path(parent))
        .spawn()?;
        Ok(())
    }
    pub(super) fn game_assets_ui(&mut self, ui: &mut egui::Ui) {
        if self.studio.tab == 2 {
            self.changes_ui(ui);
            return;
        }
        if let Some((id, _)) = self.mod_roots.get(self.active_mod) {
            ui.weak(format!("Editing   /   {id}"));
        }
        ui.horizontal(|ui| {
            ui.add(
                input(&mut self.studio.search)
                    .id(egui::Id::new("asset_query"))
                    .hint_text("Find game assets")
                    .desired_width((ui.available_width() - 89.0).max(100.0)),
            );
            if self.studio.search.is_empty() {
                if ui.button("Refresh").clicked() {
                    self.studio.assets = None
                }
            } else if ui.button("Clear").clicked() {
                self.studio.search.clear();
            }
        });
        ui.label(
            egui::RichText::new("Click to preview · Right-click to modify")
                .size(12.)
                .color(DIM),
        );
        if self.studio.assets.is_none() {
            match self.catalog() {
                Ok(t) => self.studio.assets = Some(t),
                Err(e) => {
                    ui.label(format!("{e:#}"));
                    return;
                }
            }
        }
        let mut request = None;
        ui.separator();
        egui::ScrollArea::vertical()
            .auto_shrink([false, false])
            .id_salt(("game_asset_tree", &self.studio.search))
            .show(ui, |ui| {
                if let Some(tree) = &self.studio.assets {
                    tree.ui(ui, &self.studio.search.to_lowercase(), &mut request, true)
                }
            });
        if let Some((file, mode)) = request {
            let r = self.select_asset(file, mode);
            self.report(r)
        }
    }
    pub(super) fn initial_view(&mut self) {
        if let Some(doc) = self.document.as_mut() {
            if doc.selected.is_empty() && doc.scene.entities.len() > 10 {
                doc.selected = doc
                    .scene
                    .entities
                    .iter()
                    .position(|e| e.components.contains_key("core:mesh_renderer"))
                    .map(|i| vec![i])
                    .unwrap_or_default();
            }
            self.orbit = [0.6, 0.71];
            self.target = Vec3::ZERO;
            let mut radii: Vec<f32> = doc
                .scene
                .entities
                .iter()
                .filter_map(|e| {
                    let pos = e.components.get("core:transform")?.get("position")?;
                    let r = (pos[0].as_f64()?.hypot(pos[2].as_f64()?)) as f32;
                    (r > 0.1).then_some(r)
                })
                .collect();
            radii.sort_by(f32::total_cmp);
            self.distance = radii
                .get(radii.len() * 3 / 4)
                .map(|r| (r * 3.36).clamp(8., 500.))
                .unwrap_or(12.);
            if radii.is_empty() && doc.scene.entities.iter().any(|e| !e.children.is_empty()) {
                let mut paths = Vec::new();
                super::hierarchy::entity_paths(&doc.scene.entities, &mut Vec::new(), &mut paths);
                let mut points = paths
                    .iter()
                    .filter_map(|path| {
                        let e = entity_at(&doc.scene.entities, path)?;
                        if !e.components.contains_key("core:mesh_renderer") {
                            return None;
                        }
                        let p = Vec3::from(
                            crate::document::world_transform(&doc.scene, path)
                                .ok()?
                                .position,
                        );
                        (p.is_finite() && p.length_squared() > 0.01).then_some(p)
                    })
                    .collect::<Vec<_>>();
                // Trim the most distant props such as offstage scenery.
                if points.len() > 8 {
                    let mut lo = Vec3::ZERO;
                    let mut hi = Vec3::ZERO;
                    let trim = points.len() / 40;
                    for i in 0..3 {
                        points.sort_by(|a, b| a[i].total_cmp(&b[i]));
                        lo[i] = points[trim][i];
                        hi[i] = points[points.len() - 1 - trim][i];
                    }
                    self.target = (lo + hi) * 0.5;
                    self.distance = (lo.distance(hi) * 1.1).clamp(8., 10000.);
                }
            }
        }

        self.sync_selection();
    }
    pub(super) fn scene_readonly(&self) -> bool {
        self.studio.preview.is_some()
            || (self.live.is_none()
                && self.studio.root.is_some()
                && self.document.as_ref().is_none_or(|d| d.transient))
    }
    pub(super) fn restore_preview(&mut self) {
        if let Some(preview) = self.studio.preview.take() {
            self.document = preview.previous;
            (self.orbit, self.target, self.distance) = preview.camera;
            self.preview_camera = None;
            self.inspector_dirty = false;
            self.sync_selection();
            self.preview_dirty = true;
        }
    }

    pub(super) fn preview_asset(
        &mut self,
        name: &str,
        uri: &str,
        data: &[u8],
        asset: Option<Asset>,
        local: Option<PathBuf>,
    ) -> Result<()> {
        ensure!(
            self.live.is_none() && self.player.is_none(),
            "Stop Play before previewing assets"
        );
        let model = matches!(name.rsplit('.').next(), Some("glb" | "gltf" | "obj"));
        let scene = if model {
            let mesh = engine::renderer::load_mesh_scene(&self.vfs, uri, None)?;
            self.mesh_cache.insert((uri.to_owned(), None), mesh);
            let shader = engine::vfs::VfsPath::parse("studio_preview://shaders/mesh_unlit.wgsl")
                .context("preview shader")?;
            if !self.vfs.exists(&shader) {
                self.vfs.push_layer(Box::new(engine::vfs::DiskLayer::new(
                    "studio_preview",
                    engine::project::starter_library()?,
                )));
            }
            let mut entity = SceneEntity {
                name: name.rsplit('/').next().unwrap_or(name).into(),
                ..Default::default()
            };
            entity.components.insert(
                "core:transform".into(),
                inspector::default_component("core:transform"),
            );
            entity.components.insert(
                "core:mesh_renderer".into(),
                serde_json::json!({"mesh":uri,"shader":"studio_preview://shaders/mesh_unlit.wgsl"}),
            );
            SceneDocument {
                version: 1,
                entities: vec![entity],
            }
        } else if name.ends_with(".wprefab") {
            engine::scene::PrefabDocument::parse(data)?.scene()
        } else {
            SceneDocument::parse(data)?
        };
        self.commit_inspector()?;
        self.restore_preview();
        self.studio.preview = Some(Preview {
            previous: self.document.take(),
            camera: (self.orbit, self.target, self.distance),
            asset,
            local: local.map(|root| (root, name.to_owned())),
            fit: !name.ends_with(".wscene"),
        });
        let mut doc = Document::live(scene);
        doc.path = name.into();
        self.document = Some(doc);
        self.studio.show_scene();
        self.preview_camera = None;
        self.component_handle = None;
        self.gizmo_drag = None;
        self.preview_dirty = true;
        self.initial_view();
        Ok(())
    }

    pub(super) fn preview_buttons(&mut self, ui: &mut egui::Ui) {
        if self.studio.preview.is_some() && ui.button("Back to scene").clicked() {
            self.restore_preview();
            return;
        }
        let asset = self.studio.preview.as_ref().and_then(|p| p.asset.clone());
        if let Some(file) = asset {
            let mut method = None;
            if file.name.ends_with(".wscene") && ui.add(primary("Patch scene")).clicked() {
                method = Some("json");
            }
            ui.menu_button("Modify", |ui| {
                if let Some(mode) = methods(ui, &file) {
                    method = Some(mode);
                    ui.close()
                }
            });
            if let Some(mode) = method {
                let r = self.select_asset(file, mode);
                self.report(r);
            }
        } else if let Some((root, name)) =
            self.studio.preview.as_ref().and_then(|p| p.local.clone())
            && name.ends_with(".wprefab")
            && ui.button("Edit JSON").clicked()
        {
            self.restore_preview();
            let result = self.open_source_tab(&root, &name);
            self.report(result);
        } else if self.studio.preview.is_none()
            && let Some(game) = self.studio.target.clone()
            && let Some(doc) = &self.document
            && doc.transient
            && ui.add(primary("Patch scene")).clicked()
        {
            let result = (|| -> Result<()> {
                let (reg, _) = game.editing_registry()?;
                let uri = reg.startup_scene()?.context("No startup scene")?;
                let path = engine::scene::scene_path(uri)?;
                self.select_asset(
                    Asset {
                        owner: path.mod_id.clone(),
                        name: path.path.clone(),
                        target: Some(path.as_string()),
                    },
                    "json",
                )
            })();
            self.report(result);
        }
    }

    pub(super) fn open_visual_scene(&mut self, root: &Path, name: &str) -> Result<()> {
        ensure!(
            self.live.is_none() && self.player.is_none() && self.job.is_none(),
            "Finish Play or the background operation first"
        );
        self.restore_preview();
        let path = engine::sandbox::resolve_contained(root, name)?;
        if !self.confirm_scene()? {
            return Ok(());
        }
        let doc = if let Some(key) = name.strip_prefix("changes/patch/") {
            let game = self
                .project
                .as_ref()
                .or(self.studio.target.as_ref())
                .context("Choose game")?;
            Document::open_patch(
                &path,
                game.patch_base(self.studio.root.as_deref(), root, key)?,
            )?
        } else {
            Document::open(&path)?
        };
        self.document = Some(doc);
        self.studio.show_scene();
        self.studio.tab = 0;
        self.preview_camera = None;
        self.component_handle = None;
        self.inspector_dirty = false;
        self.inspector_error = None;
        self.preview_dirty = true;
        self.initial_view();
        self.status = format!("Editing {name}");
        Ok(())
    }

    pub(super) fn reload_mod_scene(&mut self) -> Result<()> {
        if self.live.is_some() {
            return Ok(());
        }
        if self.studio.preview.is_some() {
            self.restore_preview();
        }
        let Some(game) = &self.studio.target else {
            if let Some(root) = &self.studio.root {
                let m: engine::mods::ModManifest =
                    toml::from_str(&fs::read_to_string(root.join("mod.toml"))?)?;
                self.vfs = LayeredVfs::new();
                self.vfs.push_layer(Box::new(engine::vfs::DiskLayer::new(
                    &m.meta.id,
                    engine::sandbox::resolve_contained(root, &m.assets.root)?,
                )));
                let mut mounts = m.mounts;
                for name in ["scenes", "prefabs", "libraries"] {
                    mounts.entry(name.into()).or_insert_with(|| name.into());
                }
                for (prefix, dir) in mounts {
                    self.vfs
                        .push_layer(Box::new(engine::vfs::DiskLayer::mounted(
                            &m.meta.id,
                            engine::sandbox::resolve_contained(root, &dir)?,
                            &prefix,
                        )));
                }
                if m.script.is_some() {
                    let mut world = World::new();
                    for definition in engine::script::inspect_components(root, &m.meta.id)? {
                        world.register_component(&m.meta.id, definition)?;
                    }
                    self.world.component_types = world.component_types;
                }
            }
            return Ok(());
        };
        let (reg, vfs) = game.editing_registry_with_mod(self.studio.root.as_deref())?;
        let mut world = World::new();
        engine::script::load_component_types(&mut world, &reg)?;
        self.world.component_types = world.component_types;
        if self.document.as_ref().is_some_and(|doc| !doc.transient) {
            self.vfs = vfs;
            self.studio.report = reg.modifications;
            self.mesh_cache.clear();
            self.preview_dirty = true;
            return Ok(());
        }
        let initial = reg.get("core").and_then(|m| m.initial_scene.as_deref());
        let doc = initial
            .map(|uri| -> Result<Document> {
                let path = engine::scene::scene_path(uri)?;
                let mut d = Document::live(SceneDocument::parse(&vfs.read(&path)?)?);
                d.path = PathBuf::from(&path.path);
                d.selected = self
                    .document
                    .as_ref()
                    .map(|doc| doc.selected.clone())
                    .unwrap_or_default();
                if entity_at(&d.scene.entities, &d.selected).is_none() {
                    d.selected = d
                        .scene
                        .entities
                        .iter()
                        .position(|e| {
                            e.components.contains_key("core:mesh_renderer")
                                && e.components.contains_key("core:transform")
                        })
                        .map(|i| vec![i])
                        .unwrap_or_default();
                }
                Ok(d)
            })
            .transpose()?;
        let first = self.document.is_none();
        self.vfs = vfs;
        self.document = doc;
        if first {
            self.initial_view();
        }
        self.studio.report = reg.modifications;
        self.logs.push(format!(
            "Scene loaded · {} changes",
            self.studio.report.len()
        ));
        self.mesh_cache.clear();
        self.preview_camera = None;
        self.sync_selection();
        self.preview_dirty = true;
        Ok(())
    }
    pub(super) fn draw_thumbnail(
        &mut self,
        ui: &egui::Ui,
        bg: egui::Rect,
        root: &Path,
        name: &str,
    ) -> bool {
        if name.ends_with(".png")
            && !self.studio.thumbs.contains_key(name)
            && self.studio.thumbs.len() < 128
        {
            let thumb = (|| {
                let path = engine::sandbox::resolve_contained(root, name).ok()?;
                if fs::metadata(&path).ok()?.len() > 4 * 1024 * 1024 {
                    return None;
                }
                let img = engine::mods::preview_png(&fs::read(path).ok()?).ok()?;
                if img.size.iter().any(|d| *d > 512) {
                    return None;
                }
                Some(
                    self.ctx
                        .load_texture(name, img, egui::TextureOptions::LINEAR),
                )
            })();
            self.studio.thumbs.insert(name.to_owned(), thumb);
        }
        if let Some(Some(image)) = self.studio.thumbs.get(name) {
            asset_picker::texture(ui, bg.shrink(2.), image);

            true
        } else {
            false
        }
    }
    pub(super) fn mod_files(&mut self, ui: &mut egui::Ui) {
        let Some(root) = self.studio.root.clone() else {
            return;
        };
        let mut open = None;
        let query = self.asset_search.to_lowercase();
        let files = std::mem::take(&mut self.studio.files);
        egui::ScrollArea::vertical()
            .id_salt("mod_files")
            .auto_shrink([false, false])
            .show(ui, |ui| {
                ui.spacing_mut().item_spacing = egui::vec2(11., 8.);
                ui.horizontal_wrapped(|ui| {
                    for name in &files {
                        if name.starts_with("changes/original/")
                            || name.starts_with('.')
                            || !name.to_lowercase().contains(&query)
                        {
                            continue;
                        }
                        let short = name.rsplit('/').next().unwrap_or(name);
                        let selected = self.studio.tabs.selected(&root, name);
                        let (rect, response) =
                            ui.allocate_exact_size(egui::vec2(112., 90.), egui::Sense::click());
                        if !ui.is_rect_visible(rect) {
                            continue;
                        }
                        let bg = egui::Rect::from_min_size(rect.min, egui::vec2(112., 48.));
                        let (_, color) = browser::kind(short);
                        ui.painter().rect_filled(
                            bg,
                            4.,
                            if selected || response.hovered() {
                                egui::Color32::from_rgb(39, 53, 71)
                            } else {
                                egui::Color32::from_rgb(18, 21, 25)
                            },
                        );
                        ui.painter().rect_stroke(
                            bg,
                            4.,
                            egui::Stroke::new(
                                1.0_f32,
                                if selected {
                                    BLUE
                                } else {
                                    egui::Color32::from_rgb(53, 59, 68)
                                },
                            ),
                            egui::StrokeKind::Inside,
                        );
                        if !self.draw_thumbnail(ui, bg, &root, name) {
                            browser::icon(ui, bg.center(), 14., short);
                        }
                        let mut job = egui::text::LayoutJob::simple_singleline(
                            short.into(),
                            egui::FontId::proportional(12.),
                            if selected {
                                BLUE
                            } else {
                                egui::Color32::from_gray(232)
                            },
                        );
                        job.wrap.max_width = 110.;
                        job.wrap.max_rows = 1;
                        job.wrap.break_anywhere = true;
                        let g = ui.fonts(|f| f.layout_job(job));
                        ui.painter().galley(
                            egui::pos2(rect.center().x - g.size().x / 2., rect.top() + 53.),
                            g,
                            DIM,
                        );
                        let method = match name
                            .strip_prefix("changes/")
                            .and_then(|s| s.split('/').next())
                        {
                            Some("text") => "Text patch",
                            Some("json") => "Structural",
                            Some("replace") => "Replacement",
                            Some("mixin") => "Mixin",
                            Some("binary") => "Binary patch",
                            _ => "",
                        };
                        ui.painter().text(
                            rect.center_bottom() - egui::vec2(0., 11.),
                            egui::Align2::CENTER_CENTER,
                            method,
                            egui::FontId::proportional(11.),
                            color,
                        );
                        if response.clicked() {
                            open = Some((name.clone(), response.double_clicked()));
                        }
                        response.on_hover_text(name).context_menu(|ui| {
                            for (label, edit) in [("Preview", false), ("Open externally", true)] {
                                if ui.button(label).clicked() {
                                    open = Some((name.clone(), edit));
                                    ui.close();
                                }
                            }
                        });
                    }
                });
            });
        self.studio.files = files;
        if let Some((name, edit)) = open {
            let result =
                if edit && !name.starts_with("changes/patch/") && !name.ends_with(".wscene") {
                    self.edit_working_file(&root.join(name))
                } else {
                    self.open_local(&root, &name)
                };
            self.report(result)
        }
    }
    pub(super) fn mod_inspector(&mut self, ui: &mut egui::Ui) {
        ui.add_space(8.);
        if let Some(e) = &self.inspector_entity {
            ui.horizontal(|ui| {
                let (r, _) = ui.allocate_exact_size(egui::Vec2::splat(35.), egui::Sense::hover());
                ui.painter()
                    .rect_filled(r, 5., egui::Color32::from_rgb(42, 54, 72));
                cube(ui, r.center(), 8., BLUE);
                ui.vertical(|ui| {
                    ui.spacing_mut().item_spacing.y = 2.;
                    ui.strong(&e.name);
                    ui.colored_label(DIM, e.script_id.as_deref().unwrap_or("Scene entity"));
                });
            });
            ui.separator();
            for key in ["core:transform"].into_iter().chain(
                e.components
                    .keys()
                    .map(String::as_str)
                    .filter(|k| *k != "core:transform"),
            ) {
                let Some(component) = e.components.get(key) else {
                    continue;
                };
                let title = key.rsplit(':').next().unwrap_or(key).replace('_', " ");
                let title = title
                    .get(..1)
                    .zip(title.get(1..))
                    .map(|(a, b)| a.to_uppercase() + b)
                    .unwrap_or(title);
                egui::CollapsingHeader::new(egui::RichText::new(title).strong())
                    .id_salt(key)
                    .default_open(true)
                    .show(ui, |ui| {
                        if let Some(values) = component.as_object() {
                            for (k, v) in values {
                                ui.horizontal(|ui| {
                                    ui.add_sized(
                                        [77., 25.],
                                        egui::Label::new(
                                            egui::RichText::new(first_upper(k))
                                                .size(13.)
                                                .color(DIM),
                                        )
                                        .truncate()
                                        .halign(egui::Align::Min),
                                    )
                                    .on_hover_text(k);
                                    if let Some(a) = v.as_array().filter(|a| {
                                        (3..=4).contains(&a.len())
                                            && a.iter().all(|n| n.is_number())
                                    }) {
                                        ui.spacing_mut().item_spacing.x = 3.;
                                        let w = ui.available_width() / a.len() as f32 - 3.;
                                        for (i, n) in a.iter().enumerate() {
                                            let (r, _) = ui.allocate_exact_size(
                                                egui::vec2(w, 26.),
                                                egui::Sense::hover(),
                                            );
                                            let col = [
                                                egui::Color32::LIGHT_RED,
                                                egui::Color32::LIGHT_GREEN,
                                                BLUE,
                                                DIM,
                                            ][i];
                                            ui.painter().rect_filled(
                                                r,
                                                4.,
                                                egui::Color32::from_rgb(17, 20, 24),
                                            );
                                            ui.painter().text(
                                                r.left_center() + egui::vec2(4., 0.),
                                                egui::Align2::LEFT_CENTER,
                                                ["X", "Y", "Z", "W"][i],
                                                egui::FontId::proportional(10.),
                                                col,
                                            );
                                            let f = n.as_f64().unwrap_or_default();
                                            let txt = if f.fract() == 0. {
                                                format!("{f:.0}")
                                            } else {
                                                format!("{f:.2}")
                                            };
                                            ui.painter().text(
                                                r.center() + egui::vec2(5., 0.),
                                                egui::Align2::CENTER_CENTER,
                                                txt,
                                                egui::FontId::proportional(11.),
                                                egui::Color32::WHITE,
                                            );
                                        }
                                    } else {
                                        let s = if let Some(id) =
                                            v.get("$entity").and_then(|x| x.as_str())
                                        {
                                            id.to_owned()
                                        } else if let Some(kind) =
                                            v.get("type").and_then(|x| x.as_str())
                                        {
                                            first_upper(kind)
                                        } else {
                                            v.as_str()
                                                .map(str::to_owned)
                                                .unwrap_or_else(|| v.to_string())
                                        };
                                        egui::Frame::new()
                                            .fill(egui::Color32::from_rgb(18, 21, 25))
                                            .corner_radius(4)
                                            .inner_margin(6.)
                                            .show(ui, |ui| {
                                                ui.set_min_width(
                                                    (ui.available_width() - 2.).max(40.),
                                                );
                                                ui.add(
                                                    egui::Label::new(
                                                        s.rsplit('/').next().unwrap_or(&s),
                                                    )
                                                    .truncate(),
                                                )
                                                .on_hover_text(&s);
                                            });
                                    }
                                });
                            }
                        }
                    });
                ui.separator();
            }
            ui.weak("Game scene · Read only");
        }
        ui.add_space(10.);
        ui.strong("Mod settings");
        if let Some(p) = &self.studio.info {
            ui.colored_label(
                DIM,
                format!(
                    "{}  {}",
                    p.game.as_deref().unwrap_or("Universal"),
                    p.game_version.as_deref().unwrap_or("")
                ),
            );
        }
        if let Some(root) = self.studio.root.clone() {
            ui.horizontal_wrapped(|ui| {
                for (label, file) in [("Details", "mod.toml"), ("Compatibility", "mod.wproject")] {
                    if ui.button(label).clicked() {
                        let r = if file == "mod.toml" {
                            self.edit_mod()
                        } else {
                            self.open_local(&root, file)
                        };
                        self.report(r);
                    }
                }
            });
            if self.studio.info_universal {
                if let Some(game) = &self.studio.target {
                    ui.weak(format!("Test game  ·  {}", game.game.name));
                }
                if ui.button("Choose test game…").clicked() {
                    let r = self.choose_test_game();
                    self.report(r);
                }
            } else if ui.button("Review game update").clicked() {
                let r = self.review_update();
                self.report(r);
            }
        }
    }
    fn review_update(&mut self) -> Result<()> {
        let Some(path) = self
            .file_dialog("Choose updated game")
            .add_filter("Game project", &["wproject"])
            .pick_file()
        else {
            return Ok(());
        };
        let game = target(&path)?;
        let root = self.studio.root.as_deref().context("open a workspace")?;
        let mut info = self.studio.info.clone().context("missing metadata")?;
        ensure!(
            info.game.as_deref() == Some(&game.game_id()),
            "select the same game ID"
        );
        let mut report = vec![];
        for mode in game.modes()? {
            let (registry, _) = game.review_mod(mode, root)?;
            engine::script::load_component_types(&mut World::new(), &registry)?;
            for line in registry.modifications {
                if !report.contains(&line) {
                    report.push(line)
                }
            }
        }
        info.game_version = Some(format!("={}", game.game.version));
        if rfd::MessageDialog::new()
            .set_title("Update compatibility?")
            .set_description(format!(
                "{} changes checked against {} {}. Update mod.wproject?",
                report.len(),
                game.game.name,
                game.game.version
            ))
            .set_buttons(rfd::MessageButtons::OkCancel)
            .show()
            == rfd::MessageDialogResult::Ok
        {
            fs::write(root.join("mod.wproject"), toml::to_string(&info)?)?;
            ModProject::bind(root, &game)?;
            self.studio.info = Some(info);
            self.studio.target = Some(game);
            self.studio.report = report;
            self.studio.assets = None;
            self.studio.tab = 2;
            self.refresh_target_types()?;
            self.reload_mod_scene()?;
        }
        Ok(())
    }
}
fn first_upper(value: &str) -> String {
    let mut chars = value.chars();
    match chars.next() {
        Some(ch) => ch.to_uppercase().collect::<String>() + &chars.as_str().replace('_', " "),
        None => String::new(),
    }
}
pub(super) const BLUE: egui::Color32 = egui::Color32::from_rgb(125, 179, 255);
pub(super) const DIM: egui::Color32 = egui::Color32::from_rgb(161, 178, 199);
pub(super) fn tab(ui: &mut egui::Ui, label: &str, active: bool) -> bool {
    let text =
        egui::RichText::new(label)
            .size(13.)
            .color(if active { egui::Color32::WHITE } else { DIM });
    let r = ui.add(
        egui::Button::new(if active { text.strong() } else { text })
            .frame(false)
            .min_size(egui::vec2(
                (label.chars().count() as f32 * 6.6 + 20.).clamp(54., 130.),
                31.,
            )),
    );
    if active || r.hovered() {
        let y = r.rect.bottom() + 2.;
        ui.painter().line_segment(
            [
                egui::pos2(r.rect.left() + 4., y),
                egui::pos2(r.rect.right() - 4., y),
            ],
            egui::Stroke::new(2.0_f32, if active { BLUE } else { DIM }),
        );
    }
    r.clicked()
}
pub(super) fn fit_text(
    ui: &egui::Ui,
    rect: egui::Rect,
    text: &str,
    size: f32,
    color: egui::Color32,
) -> bool {
    if rect.width() < 6. || !ui.is_rect_visible(rect) {
        return false;
    }
    let mut job = egui::text::LayoutJob::simple_singleline(
        text.to_owned(),
        egui::FontId::proportional(size),
        color,
    );
    job.wrap.max_width = rect.width();
    job.wrap.max_rows = 1;
    job.wrap.break_anywhere = true;
    let galley = ui.fonts(|f| f.layout_job(job));
    let clipped = galley.elided;
    ui.painter().galley(
        rect.left_center() - egui::vec2(0., galley.size().y * 0.5),
        galley,
        color,
    );
    clipped
}

pub(super) fn cube(ui: &egui::Ui, c: egui::Pos2, r: f32, col: egui::Color32) {
    let p = |x: f32, y: f32| c + egui::vec2(x * r, y * r);
    let s = egui::Stroke::new(1.15_f32, col);
    ui.painter().add(egui::Shape::line(
        vec![
            p(0., -1.),
            p(0.9, -0.5),
            p(0.9, 0.5),
            p(0., 1.),
            p(-0.9, 0.5),
            p(-0.9, -0.5),
            p(0., -1.),
        ],
        s,
    ));
    for v in [p(-0.9, -0.5), p(0.9, -0.5), p(0., 1.)] {
        ui.painter().line_segment([c, v], s);
    }
}
fn icon_button(ui: &mut egui::Ui, right: bool, hidden: &mut bool) {
    let (r, resp) = ui.allocate_exact_size(egui::vec2(30., 30.), egui::Sense::click());
    if resp.clicked() {
        *hidden = !*hidden
    }
    let col = if *hidden { DIM } else { BLUE };
    ui.painter().rect_filled(
        r,
        5.,
        if resp.hovered() {
            egui::Color32::from_rgb(57, 78, 101)
        } else if *hidden {
            egui::Color32::from_gray(38)
        } else {
            egui::Color32::from_rgb(42, 54, 72)
        },
    );
    let r = r.shrink(8.);
    ui.painter().rect_stroke(
        r,
        2.,
        egui::Stroke::new(1.0_f32, col),
        egui::StrokeKind::Inside,
    );
    let x = if right { r.right() - 5. } else { r.left() + 5. };
    ui.painter().line_segment(
        [egui::pos2(x, r.top()), egui::pos2(x, r.bottom())],
        egui::Stroke::new(1.0_f32, col),
    );
    resp.on_hover_text(if right {
        "Toggle Inspector"
    } else {
        "Toggle Hierarchy"
    });
}
impl Studio {
    pub(super) fn show_scene(&mut self) {
        self.tabs.scene();
    }
}
impl Editor {
    pub(super) fn studio_header(&mut self, ctx: &egui::Context) {
        let is_mod = self.studio.root.is_some();
        egui::TopBottomPanel::top("toolbar")
            .exact_height(52.)
            .show(ctx, |ui| {
                if self.has_dialog() {
                    ui.disable()
                }
                ui.horizontal_centered(|ui| {
                    ui.add_space(6.);
                    let (r, resp) =
                        ui.allocate_exact_size(egui::vec2(31., 31.), egui::Sense::click());
                    browser::icon(ui, r.center(), 15.5, "whatever.wproject");
                    if resp.on_hover_text("Welcome").clicked() {
                        let r = self.action(Action::Home);
                        self.report(r);
                        return;
                    }
                    ui.add_space(5.);
                    egui::MenuBar::new().ui(ui, |ui| {
                        ui.spacing_mut().item_spacing.x = 18.;
                        for (group, items) in menus::GROUPS {
                            if is_mod
                                && self.scene_readonly()
                                && !matches!(*group, "File" | "Project")
                            {
                                continue;
                            }
                            if *group == "Build" {
                                continue;
                            }
                            ui.menu_button(egui::RichText::new(*group).strong(), |ui| {
                                for (_, label, a) in *items {
                                    if is_mod
                                        && !matches!(a, Action::NewScene | Action::OpenScene)
                                        && (self.scene_readonly()
                                            || !(matches!(*group, "Edit" | "Scene")
                                                || matches!(a, Action::Save | Action::SaveAs)))
                                        && !(*a == Action::Save && self.studio.tabs.active())
                                        && !matches!(
                                            a,
                                            Action::Home
                                                | Action::OpenProject
                                                | Action::CreateMod
                                                | Action::NewProject
                                                | Action::Quit
                                                | Action::ModSettings
                                        )
                                    {
                                        continue;
                                    }
                                    let label = if *a == Action::Save && self.studio.tabs.active() {
                                        "Save file"
                                    } else if is_mod && *a == Action::ModSettings {
                                        "Mod settings"
                                    } else {
                                        *label
                                    };
                                    let mut button = egui::Button::new(label);
                                    if let Some(binding) = a.shortcut() {
                                        button = button
                                            .shortcut_text(ui.ctx().format_shortcut(&binding));
                                    }
                                    if ui.add(button).clicked() {
                                        let r = self.action(*a);
                                        self.report(r);
                                        ui.close_kind(egui::UiKind::Menu);
                                    }
                                }
                                if is_mod && *group == "Project" {
                                    for (label, a) in [
                                        ("Editor settings", Action::Preferences),
                                        ("Build mod", Action::Build),
                                    ] {
                                        if ui.button(label).clicked() {
                                            let r = self.action(a);
                                            self.report(r);
                                            ui.close_kind(egui::UiKind::Menu);
                                        }
                                    }
                                }
                            });
                        }
                        if ui
                            .button(egui::RichText::new("Guide").strong())
                            .on_hover_text("Modding guide and API reference")
                            .clicked()
                        {
                            self.guide(self.studio.guide.topic);
                        }
                    });
                });
                let outer = ui.max_rect();
                let title = self
                    .project
                    .as_ref()
                    .or(self.studio.target.as_ref())
                    .map(|g| g.game.name.clone())
                    .unwrap_or("Universal".into());
                let sub = if is_mod {
                    self.studio.name.clone()
                } else {
                    self.mod_roots
                        .get(self.active_mod)
                        .map(|p| p.0.clone())
                        .unwrap_or_default()
                };
                let c = outer.center();
                let bounds = egui::Rect::from_center_size(
                    c,
                    egui::vec2((outer.width() - 760.).clamp(100., 540.), 40.),
                );
                let trail = format!("{}    ›    {}", title, sub);
                let f = egui::FontId::proportional(14.);
                let galley = ui
                    .painter()
                    .layout_no_wrap(trail, f, egui::Color32::from_gray(230));
                let x = (c.x - galley.size().x / 2. + 10.).max(bounds.left() + 24.);
                cube(ui, egui::pos2(x - 16., c.y), 7., DIM);
                ui.painter().with_clip_rect(bounds).galley(
                    egui::pos2(x, c.y - galley.size().y / 2.),
                    galley,
                    DIM,
                );
                ui.scope_builder(
                    egui::UiBuilder::new()
                        .max_rect(egui::Rect::from_min_max(
                            egui::pos2(outer.right() - 375., outer.top()),
                            outer.right_bottom(),
                        ))
                        .layout(egui::Layout::right_to_left(egui::Align::Center)),
                    |ui| {
                        let ready = self.job.is_none()
                            && !self.component_reload.is_busy()
                            && self.component_reload.error.is_none();
                        ui.add_space(4.);
                        let build = ui.add_enabled(
                            ready,
                            primary(if is_mod {
                                "      Build mod"
                            } else {
                                "      Build"
                            })
                            .min_size(egui::vec2(86., 32.)),
                        );
                        cube(
                            ui,
                            egui::pos2(build.rect.left() + 15., build.rect.center().y),
                            7.,
                            egui::Color32::from_rgb(17, 34, 52),
                        );
                        if build.clicked() {
                            if !is_mod {
                                self.studio.settings = 0;
                            }
                            let result = self.action(if is_mod {
                                Action::Build
                            } else {
                                Action::Settings
                            });
                            self.report(result);
                        }
                        if self.studio.server.is_some() {
                            if ui
                                .button("■  Stop")
                                .on_hover_text("Stop test server")
                                .clicked()
                            {
                                self.request_server_stop();
                            }
                        } else if self.player.is_some() {
                            if ui
                                .button("■  Stop")
                                .on_hover_text("Stop Play (Shift+F5)")
                                .clicked()
                            {
                                self.stop()
                            }
                        } else {
                            let ready = self.job.is_none();
                            ui.add_enabled_ui(ready, |ui| self.server_menu(ui, "Server"));
                            let play = ui
                                .add_enabled(
                                    ready,
                                    egui::Button::new("       Play client  ")
                                        .min_size(egui::vec2(96., 32.)),
                                )
                                .on_hover_text(
                                    "Check and run the client in a separate window (F5)",
                                );
                            let origin = play.rect.left_center() + egui::vec2(7., 0.);
                            let start = origin - egui::vec2(0., 6.);
                            ui.painter().add(egui::Shape::line(
                                vec![
                                    start,
                                    origin + egui::vec2(10., 0.),
                                    origin + egui::vec2(0., 6.),
                                    start,
                                ],
                                egui::Stroke::new(
                                    1.3_f32,
                                    if ready { egui::Color32::WHITE } else { DIM },
                                ),
                            ));
                            if play.clicked() {
                                let result = self.play();
                                self.report(result);
                            }
                        }
                        ui.separator();
                        icon_button(ui, true, &mut self.studio.hide_right);
                        icon_button(ui, false, &mut self.studio.hide_left);
                    },
                );
            });
        egui::TopBottomPanel::bottom("status")
            .exact_height(29.)
            .show(ctx, |ui| {
                ui.spacing_mut().interact_size.y = 19.;
                ui.horizontal_centered(|ui| {
                    ui.add_space(6.);
                    if ui
                        .add(
                            egui::Button::new(egui::RichText::new("Console").color(BLUE))
                                .frame(false),
                        )
                        .clicked()
                    {
                        self.browser_tab = browser::BrowserTab::Log;
                    }
                    ui.separator();
                    let busy = self.job.is_some() || self.component_reload.is_busy();
                    if busy {
                        ui.spinner();
                    }
                    let text = if self.job.is_some() {
                        &self.job_label
                    } else if self.component_reload.is_busy() {
                        &self.component_reload.label
                    } else {
                        &self.status
                    };
                    let (rect, r) = ui.allocate_exact_size(
                        egui::vec2((ui.available_width() - 169.).max(20.), 20.),
                        egui::Sense::click(),
                    );
                    fit_text(ui, rect, text, 12., if r.hovered() { BLUE } else { DIM });
                    if r.on_hover_text(text).clicked() {
                        self.browser_tab = browser::BrowserTab::Log
                    }
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        ui.add_space(6.);
                        ui.colored_label(DIM, concat!("Whatever  ", env!("CARGO_PKG_VERSION")));
                        ui.separator();
                    });
                });
            });
    }
}
