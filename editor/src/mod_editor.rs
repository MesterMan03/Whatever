use super::*;
use anyhow::Result;
use std::collections::BTreeMap;
use toml::{Table, Value};

const SDK_TEMPLATE: &str = r#"import { Message } from "@whatever-engine/api";

// Consumers import your public types and functions from "@mods/OWNER".
export type Status = { ready: boolean };

export function status(): Promise<Status> {
  return Message.request("OWNER", { type: "status" }, {
    timeoutMs: 3000,
    parse(value) {
      if (value && typeof value === "object" && "ready" in value && typeof value.ready === "boolean")
        return { ready: value.ready };
      throw new Error("Invalid status reply from OWNER");
    },
  });
}

// In scripts/index.ts, import Message and register the handler below.
// Message.onRequest(({ message }) =>
//   message && typeof message === "object" && "type" in message && message.type === "status"
//     ? { ready: true } : undefined,
// );
// You can also export pure TypeScript helpers without messaging.
"#;

pub(super) struct ModDraft {
    path: PathBuf,
    original: String,
    text: String,
    error: Option<String>,
    tab: usize,
    providers: BTreeMap<String, (String, bool)>,
    dependency: String,
    create_sdk: bool,
}
fn field(ui: &mut egui::Ui, table: &mut Table, key: &str, label: &str) -> bool {
    ui.label(label);
    text_field(ui, table, key, 325.)
}
fn text_field(ui: &mut egui::Ui, table: &mut Table, key: &str, width: f32) -> bool {
    let mut value = table
        .get(key)
        .and_then(Value::as_str)
        .unwrap_or_default()
        .to_owned();
    if !ui
        .add_sized([width, 29.], studio::input(&mut value))
        .changed()
    {
        return false;
    }
    if value.is_empty() {
        table.remove(key);
    } else {
        table.insert(key.into(), Value::String(value));
    }
    true
}

fn list(ui: &mut egui::Ui, table: &mut Table, key: &str, label: &str) -> bool {
    let mut items = table
        .get(key)
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
        .filter_map(Value::as_str)
        .collect::<Vec<_>>()
        .join(", ");
    ui.label(label);
    // Keep trailing spaces and commas while typing.
    let id = ui.make_persistent_id(("list", key));
    if ui.memory(|m| m.has_focus(id))
        && let Some(s) = ui.data(|d| d.get_temp::<String>(id))
    {
        items = s;
    }
    if !ui
        .add(studio::input(&mut items).id(id).desired_width(325.))
        .changed()
    {
        return false;
    }
    ui.data_mut(|d| d.insert_temp(id, items.clone()));
    let values = items
        .split(',')
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(|s| Value::String(s.into()))
        .collect();
    table.insert(key.into(), Value::Array(values));
    true
}

impl ModDraft {
    fn details(&mut self, ui: &mut egui::Ui, meta: &mut Table) -> bool {
        let mut changed = false;
        egui::Grid::new("mod_metadata")
            .min_col_width(108.)
            .spacing([14., 10.])
            .show(ui, |ui| {
                for (key, label) in [
                    ("name", "Display name"),
                    ("version", "Version"),
                    ("description", "Description"),
                    ("license", "License"),
                ] {
                    changed |= field(ui, meta, key, label);
                    ui.end_row();
                }
                changed |= list(ui, meta, "authors", "Authors");
                ui.end_row();
                ui.label("Runs on");
                ui.horizontal(|ui| {
                    let mut sides = meta
                        .get("sides")
                        .and_then(Value::as_array)
                        .cloned()
                        .unwrap_or_else(|| {
                            vec![
                                Value::String("client".into()),
                                Value::String("server".into()),
                            ]
                        });
                    for (id, label) in [("client", "Client"), ("server", "Server")] {
                        let mut enabled = sides.iter().any(|v| v.as_str() == Some(id));
                        if ui.checkbox(&mut enabled, label).changed() {
                            sides.retain(|v| v.as_str() != Some(id));
                            if enabled {
                                sides.push(Value::String(id.into()));
                            }
                            meta.insert("sides".into(), Value::Array(sides.clone()));
                            changed = true;
                        }
                    }
                });
                ui.end_row();
            });
        ui.weak("Separate authors with commas. Versions use semantic versioning, e.g. 1.0.0.");
        changed
    }

    fn dependencies(&mut self, ui: &mut egui::Ui, table: &mut Table, owner: &str) -> bool {
        let mut changed = false;
        ui.label("Select the mods you rely on. A dependency loads first and gives your scripts access to its public SDK, if available.");
        ui.add_space(6.);
        let mut available = self.providers.clone();
        for id in table.keys() {
            available.entry(id.clone()).or_default();
        }
        available.remove(owner);
        if available.is_empty() {
            ui.weak("No other mods found. Add one by ID below.");
        }
        for (id, (version, sdk)) in available {
            ui.push_id(&id, |ui| {
                let mut enabled = table.contains_key(&id);
                ui.horizontal(|ui| {
                    if ui.checkbox(&mut enabled, &id).changed() {
                        if enabled {
                            table.insert(id.clone(), Value::String("*".into()));
                        } else {
                            table.remove(&id);
                        }
                        changed = true;
                    }
                    ui.weak(if version.is_empty() {
                        "Unavailable in this game"
                    } else {
                        &version
                    });
                    if sdk {
                        ui.colored_label(studio::BLUE, "SDK");
                    }
                    if enabled {
                        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                            let mut v = table
                                .get(&id)
                                .and_then(Value::as_str)
                                .unwrap_or("*")
                                .to_owned();
                            if ui
                                .add(
                                    studio::input(&mut v)
                                        .desired_width(98.)
                                        .hint_text("e.g. ^1"),
                                )
                                .changed()
                            {
                                table.insert(id.clone(), Value::String(v));
                                changed = true;
                            }
                            ui.weak("Requires");
                        });
                    }
                });
                if sdk && enabled {
                    let statement = format!("import * as api from \"@mods/{id}\";");
                    ui.horizontal(|ui| {
                        ui.monospace(&statement);
                        if ui.button("Copy import").clicked() {
                            ui.ctx().copy_text(statement);
                        }
                    });
                }
            });
        }
        ui.separator();
        ui.horizontal(|ui| {
            ui.add(studio::input(&mut self.dependency).hint_text("Mod ID"));
            let id = self.dependency.trim();
            let valid =
                engine::sandbox::valid_storage_id(id) && id != owner && !table.contains_key(id);
            if ui
                .add_enabled(valid, egui::Button::new("Add dependency"))
                .clicked()
            {
                table.insert(id.into(), Value::String("*".into()));
                self.dependency.clear();
                changed = true;
            }
        });
        ui.weak("Use * for any version or ^1.2 for compatible updates. Install dependencies in the game's user mods folder to test them.");
        changed
    }

    fn scripts(
        &mut self,
        editor: &Editor,
        ui: &mut egui::Ui,
        table: &mut Table,
        owner: &str,
    ) -> bool {
        let mut changed = false;
        ui.strong("Startup scripts");
        ui.weak("Enter paths inside this mod. Leave blank for a mod that only publishes an SDK.");
        for (key, label) in [
            ("entry", "Shared"),
            ("client", "Client"),
            ("server", "Server"),
            ("sdk", "SDK file"),
        ] {
            if key == "sdk" {
                ui.add_space(7.);
                ui.separator();
                ui.strong("Public TypeScript SDK");
                ui.label("Publish one .ts file with types and functions. It runs in the importing mod and may use the engine API and other declared SDKs.");
            }
            ui.push_id(key, |ui| {
                ui.horizontal(|ui| {
                    ui.allocate_ui_with_layout(
                        egui::vec2(80., 29.),
                        egui::Layout::left_to_right(egui::Align::Center),
                        |ui| {
                            ui.set_min_width(80.);
                            ui.label(label);
                        },
                    );
                    if text_field(ui, table, key, (ui.available_width() - 98.).max(80.)) {
                        if key == "sdk" {
                            self.create_sdk = false;
                        }
                        changed = true;
                    }
                    if ui.button("Browse…").clicked()
                        && let Some(root) = self.path.parent()
                    {
                        let filter: &[&str] = if key == "sdk" {
                            &["ts"]
                        } else {
                            &["ts", "js", "jsx", "tsx"]
                        };
                        if let Some(path) = editor
                            .file_dialog("Choose mod script")
                            .set_directory(root)
                            .add_filter("Scripts", filter)
                            .pick_file()
                        {
                            match engine::project::portable_path(&path)
                                .strip_prefix(engine::project::portable_path(root))
                            {
                                Ok(relative) => {
                                    table.insert(
                                        key.into(),
                                        Value::String(
                                            relative.to_string_lossy().replace('\\', "/"),
                                        ),
                                    );
                                    if key == "sdk" {
                                        self.create_sdk = false;
                                    }
                                    changed = true;
                                }
                                Err(_) => {
                                    self.error = Some("Choose a script inside this mod.".into())
                                }
                            }
                        }
                    }
                })
            });
        }
        if table.contains_key("sdk") {
            ui.horizontal(|ui| {
                let statement = format!("import * as api from \"@mods/{owner}\";");
                ui.monospace(&statement);
                if ui.button("Copy import").clicked() {
                    ui.ctx().copy_text(statement);
                }
            });
            if self.create_sdk {
                ui.weak("Save to create the template and open it in a new tab.");
            }
        } else if let Some(root) = self.path.parent() {
            let exists = root.join("scripts/sdk.ts").is_file();
            if ui
                .button(if exists {
                    "Use scripts/sdk.ts"
                } else {
                    "Create SDK template"
                })
                .clicked()
            {
                table.insert("sdk".into(), Value::String("scripts/sdk.ts".into()));
                self.create_sdk = !exists;
                changed = true;
            }
        }
        changed
    }

    fn advanced(
        &mut self,
        editor: &Editor,
        ui: &mut egui::Ui,
        root: &mut Table,
        owner: &str,
    ) -> bool {
        let mut changed = false;
        let old = root
            .get("initial_scene")
            .and_then(Value::as_str)
            .unwrap_or_default()
            .to_owned();
        let mut initial = old.clone();
        let allowed = root.get("dependencies").and_then(Value::as_table);
        ui.strong("Initial scene");
        egui::ComboBox::from_id_salt("mod_initial_scene")
            .selected_text(if initial.is_empty() { "None" } else { &initial })
            .show_ui(ui, |ui| {
                ui.selectable_value(&mut initial, String::new(), "None");
                for res in &editor.resources {
                    if res.scene
                        && (res.mod_id == owner
                            || allowed.is_some_and(|t| t.contains_key(&res.mod_id)))
                    {
                        ui.selectable_value(&mut initial, res.uri.clone(), &res.uri);
                    }
                }
            });
        if initial != old {
            if initial.is_empty() {
                root.remove("initial_scene");
            } else {
                root.insert("initial_scene".into(), Value::String(initial));
            }
            changed = true;
        }
        ui.weak(if owner=="core" {"This scene loads automatically before the game scripts initialize."}else{"Only Core starts a scene when the game launches. This setting records a scene for tools. Load it explicitly from your script to use it in the game."});
        ui.separator();
        egui::Grid::new("advanced")
            .min_col_width(98.)
            .spacing([12., 8.])
            .show(ui, |ui| {
                if let Some(assets) = root
                    .entry("assets")
                    .or_insert_with(|| Value::Table(Table::new()))
                    .as_table_mut()
                {
                    changed |= field(ui, assets, "root", "Asset folder");
                    ui.end_row();
                }
                if let Some(order) = root
                    .entry("load_order")
                    .or_insert_with(|| Value::Table(Table::new()))
                    .as_table_mut()
                {
                    changed |= list(ui, order, "after", "Load after");
                    ui.end_row();
                    changed |= list(ui, order, "before", "Load before");
                    ui.end_row();
                }
            });
        ui.weak("List mod IDs separated by commas to control the order of changes.");
        changed
    }

    fn ui(&mut self, editor: &Editor, ui: &mut egui::Ui) {
        let valid = toml::from_str::<Value>(&self.text);
        let core = valid
            .as_ref()
            .ok()
            .and_then(|v| v.get("mod")?.get("id")?.as_str())
            == Some("core");
        if core && self.tab == 1 {
            self.tab = 0;
        }
        if valid.is_err() {
            self.tab = 4;
        }
        ui.horizontal_wrapped(|ui| {
            for (i, label) in [
                "Details",
                "Dependencies",
                "Scripts & SDK",
                "Advanced",
                "mod.toml",
            ]
            .into_iter()
            .enumerate()
            {
                if core && i == 1 {
                    continue;
                }
                if studio::tab(ui, label, i == self.tab) && valid.is_ok() {
                    self.tab = i;
                }
            }
        });
        ui.separator();
        let height = (ui.ctx().screen_rect().height() - 270.).clamp(170., 380.);
        egui::ScrollArea::vertical()
            .id_salt(("mod-setting", self.tab))
            .max_height(height)
            .auto_shrink([false, false])
            .scroll_source(egui::scroll_area::ScrollSource {
                drag: false,
                ..Default::default()
            })
            .show(ui, |ui| {
                ui.set_min_height(height - 4.);
                ui.add_space(6.);
                if self.tab == 4 {
                    if let Err(e) = &valid {
                        ui.colored_label(egui::Color32::LIGHT_RED, e.to_string());
                    }
                    ui.add(
                        egui::TextEdit::multiline(&mut self.text)
                            .code_editor()
                            .desired_width(f32::INFINITY)
                            .desired_rows(16),
                    );
                    return;
                }
                let Ok(mut value) = valid else { return };
                let Some(root) = value.as_table_mut() else {
                    return;
                };
                let owner = root
                    .get("mod")
                    .and_then(|v| v.get("id"))
                    .and_then(Value::as_str)
                    .unwrap_or_default()
                    .to_owned();
                let changed = match self.tab {
                    0 => {
                        let mut changed = false;
                        if core
                            && let Some(game) = root.get_mut("game").and_then(Value::as_table_mut)
                        {
                            egui::Grid::new("core_game")
                                .min_col_width(108.)
                                .spacing([14., 10.])
                                .show(ui, |ui| {
                                    changed |= field(ui, game, "id", "Game ID");
                                    ui.end_row();
                                    changed |= field(ui, game, "company", "Company");
                                    ui.end_row();
                                });
                        }
                        changed |= root
                            .get_mut("mod")
                            .and_then(Value::as_table_mut)
                            .is_some_and(|meta| self.details(ui, meta));
                        changed
                    }
                    1 => root
                        .entry("dependencies")
                        .or_insert_with(|| Value::Table(Table::new()))
                        .as_table_mut()
                        .is_some_and(|table| self.dependencies(ui, table, &owner)),
                    2 => {
                        let script = root
                            .entry("script")
                            .or_insert_with(|| Value::Table(Table::new()));
                        let changed = script
                            .as_table_mut()
                            .is_some_and(|table| self.scripts(editor, ui, table, &owner));
                        if script.as_table().is_some_and(Table::is_empty) {
                            root.remove("script");
                        }
                        changed
                    }
                    _ => self.advanced(editor, ui, root, &owner),
                };
                if changed && let Ok(text) = toml::to_string_pretty(&value) {
                    self.text = text;
                    self.error = None;
                }
            });
    }
}

impl Editor {
    fn editing_root(&self) -> Result<PathBuf> {
        self.studio
            .root
            .clone()
            .or_else(|| {
                self.mod_roots
                    .get(self.active_mod)
                    .map(|(_, root)| root.clone())
            })
            .context("Select a mod first")
    }

    pub(super) fn edit_mod(&mut self) -> Result<()> {
        self.edit_mod_at(self.editing_root()?)
    }

    pub(super) fn edit_mod_at(&mut self, root: PathBuf) -> Result<()> {
        ensure!(self.job.is_none(), "Wait for the current job to finish");
        ensure!(
            !self.studio.tabs.dirty_path(&root, "mod.toml"),
            "Save your mod.toml tab before opening Mod settings"
        );
        let path = engine::sandbox::resolve_contained(&root, "mod.toml")?;
        let text = std::fs::read_to_string(&path)?;
        let mut providers = BTreeMap::new();
        if let Some(game) = self.project.as_ref().or(self.studio.target.as_ref()) {
            for mode in game.modes().unwrap_or_default() {
                if let Ok((registry, _)) = game.registry_with_mod(mode, self.studio.root.as_deref())
                {
                    for item in registry.iter() {
                        let m = &item.manifest;
                        providers.insert(
                            m.meta.id.clone(),
                            (
                                m.meta.version.clone(),
                                m.script.as_ref().is_some_and(|s| s.sdk.is_some()),
                            ),
                        );
                    }
                }
            }
            if let Ok(manifests) = game.manifests() {
                for (_, m) in manifests {
                    providers
                        .entry(m.meta.id)
                        .or_insert((m.meta.version, m.script.is_some_and(|s| s.sdk.is_some())));
                }
            }
        }
        self.mod_draft = Some(ModDraft {
            path,
            original: text.clone(),
            text,
            error: None,
            tab: 0,
            providers,
            dependency: String::new(),
            create_sdk: false,
        });
        Ok(())
    }

    pub(super) fn new_script(&mut self) -> Result<()> {
        self.editing_root()?;
        self.studio.new_script = Some(("scripts/new_script.ts".into(), String::new()));
        Ok(())
    }

    fn script_dialog(&mut self, ctx: &egui::Context) {
        let Some((mut name, mut error)) = self.studio.new_script.take() else {
            return;
        };
        let response = egui::Modal::new(egui::Id::new("new_script"))
            .frame(egui::Frame::window(&ctx.style()))
            .show(ctx, |ui| {
                ui.set_width(434.);
                ui.heading("New script");
                ui.weak(
                "Enter a path inside your mod. Import this file from a startup script to run it.",
            );
                ui.add_space(5.);
                ui.add(studio::input(&mut name).desired_width(f32::INFINITY));
                if !error.is_empty() {
                    ui.colored_label(egui::Color32::LIGHT_RED, &error);
                }
                ui.separator();
                ui.horizontal(|ui| {
                    if ui.add(studio::primary("Create script")).clicked() {
                        let result = (|| -> Result<()> {
                            let root = self.editing_root()?;
                            let relative = name.trim().replace('\\', "/");
                            ensure!(
                                (relative.ends_with(".ts") || relative.ends_with(".js"))
                                    && !relative.ends_with(".d.ts"),
                                "Use a .ts or .js file."
                            );
                            ensure!(
                                relative.starts_with("scripts/"),
                                "Choose a location under scripts/."
                            );
                            let path = engine::sandbox::resolve_contained(&root, &relative)?;
                            std::fs::create_dir_all(path.parent().context("missing folder")?)?;
                            use std::io::Write;
                            std::fs::File::create_new(&path)
                                .context("Choose an unused script name")?
                                .write_all(
                                    b"// Import this module from your entry script.\nexport {};\n",
                                )?;
                            if self.studio.root.is_some() {
                                self.refresh_workspace()?;
                            } else {
                                self.refresh_file_inventory()?;
                            }
                            self.open_local(&root, &relative)
                        })();
                        match result {
                            Ok(()) => return true,
                            Err(e) => error = format!("{e:#}"),
                        }
                    }
                    ui.button("Cancel").clicked()
                })
                .inner
            });
        if !response.inner && !response.should_close() {
            self.studio.new_script = Some((name, error));
        }
    }

    pub(super) fn mod_editor_ui(&mut self, ctx: &egui::Context) {
        self.script_dialog(ctx);
        let Some(mut draft) = self.mod_draft.take() else {
            return;
        };
        let mut close = false;
        let mut save = false;
        let validating = self.job.is_some();
        egui::Modal::new(egui::Id::new("mod_settings"))
            .frame(egui::Frame::window(&ctx.style()))
            .show(ctx, |ui| {
                ui.set_width(566.);
                ui.spacing_mut().item_spacing.y = 7.;
                ui.heading("Mod settings");
                ui.add(
                    egui::Label::new(
                        egui::RichText::new(display_path(&draft.path)).color(studio::DIM),
                    )
                    .truncate(),
                );
                if validating {
                    ui.disable();
                }
                draft.ui(self, ui);
                if let Some(error) = &draft.error {
                    egui::ScrollArea::vertical().max_height(88.).show(ui, |ui| {
                        ui.colored_label(egui::Color32::LIGHT_RED, error);
                    });
                }
                ui.separator();
                ui.horizontal(|ui| {
                    save = ui.add(studio::primary("Save settings")).clicked();
                    close = ui.button("Cancel").clicked();
                    if validating {
                        ui.spinner();
                        ui.weak("Checking dependencies and scripts…");
                    }
                });
            });
        close |= !validating && ctx.input(|i| i.key_pressed(egui::Key::Escape));
        if save {
            draft.error = self
                .save_mod_draft(&mut draft)
                .err()
                .map(|e| format!("{e:#}"));
        }
        if !close {
            self.mod_draft = Some(draft);
        }
    }

    fn save_mod_draft(&mut self, draft: &mut ModDraft) -> Result<()> {
        let original: engine::mods::ModManifest = toml::from_str(&draft.original)?;
        let next: engine::mods::ModManifest = toml::from_str(&draft.text)?;
        ensure!(
            next.meta.id == original.meta.id,
            "A mod ID cannot be renamed here. Assets and scripts reference it."
        );
        ensure!(
            !next.meta.sides.is_empty(),
            "Choose at least one runtime side."
        );
        ensure!(!next.meta.name.trim().is_empty(), "Enter a display name.");
        ensure!(
            std::fs::read_to_string(&draft.path)? == draft.original,
            "mod.toml changed on disk. Reopen Mod settings."
        );
        let root = draft.path.parent().context("missing mod folder")?;
        let create = draft.create_sdk
            && next.script.as_ref().and_then(|s| s.sdk.as_deref()) == Some("scripts/sdk.ts");
        if create {
            use std::io::Write;
            let file = engine::sandbox::resolve_contained(root, "scripts/sdk.ts")?;
            std::fs::create_dir_all(file.parent().context("script folder")?)?;
            std::fs::File::create_new(&file)
                .context("SDK file exists. Choose the existing file or another name.")?
                .write_all(SDK_TEMPLATE.replace("OWNER", &next.meta.id).as_bytes())?;
            draft.create_sdk = false;
            if self.studio.root.is_some() {
                self.refresh_workspace()?;
            } else {
                self.refresh_file_inventory()?;
            }
            self.open_local(root, "scripts/sdk.ts")?;
        }
        next.validate_sdk(root)?;
        let project = self.project.clone();
        let target = self.studio.target.clone();
        let workspace = self.studio.root.clone();
        let path = draft.path.clone();
        let text = draft.text.clone();
        let original = draft.original.clone();
        engine::sandbox::atomic_write(&path, text.as_bytes())?;
        let (sender, receiver) = mpsc::channel();
        self.job = Some(receiver);
        self.job_label = "Validating mod settings and component types…".into();
        std::thread::spawn(move || {
            let result = (|| -> Result<()> {
                let check = if let Some(mut game) = project {
                    game.refresh_game().and_then(|_| game.validate())
                } else if let (Some(game), Some(root)) = (target, workspace.as_deref()) {
                    studio::inspect(&game, Some(root)).map(|_| ())
                } else {
                    Ok(())
                };
                if let Err(error) = check {
                    if std::fs::read_to_string(&path)? == text {
                        engine::sandbox::atomic_write(&path, original.as_bytes())
                            .context("restore mod.toml after validation failed")?;
                    }
                    return Err(error);
                }
                Ok(())
            })()
            .map_err(|error| format!("{error:#}"));
            let _ = sender.send(JobEvent::ModValidated(result));
        });
        Ok(())
    }

    pub(super) fn finish_mod_validation(&mut self, result: Result<(), String>) {
        if let Err(error) = result {
            self.status = "Mod settings validation failed".into();
            self.logs.push(error.clone());
            if let Some(draft) = &mut self.mod_draft {
                draft.error = Some(error);
            }
            return;
        }
        let Some(draft) = self.mod_draft.take() else {
            return;
        };
        let result = (|| -> Result<()> {
            let root = draft.path.parent().context("missing mod folder")?;
            self.studio.tabs.invalidate_path(root, "mod.toml");
            if let Some(project) = &mut self.project {
                project.refresh_game()?;
                if let Some(window) = &self.window {
                    window.set_title(&format!("{} — Whatever Editor", project.game.name));
                }
                project.bind_sdks()?;
                self.vfs = project.editing_registry()?.1;
                self.refresh_resources()?;
                self.preview_dirty = true;
            } else {
                self.refresh_workspace()?;
                self.refresh_target_types()?;
                self.reload_mod_scene()?;
            }
            self.status = "Mod settings saved".into();
            Ok(())
        })();
        self.report(result);
    }
}
