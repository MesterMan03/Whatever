//! Creating and exporting a user mod stays in Studio. Every path can also
//! be pasted, which is useful for games installed in a library directory.
use super::*;
use anyhow::Result;
use engine::packing::ModProject;
use studio::{BLUE, DIM, primary};

#[derive(Default)]
pub(super) struct NewWorkspace {
    name: String,
    id: String,
    own_id: bool,
    universal: bool,
    game_path: String,
    target: Option<Project>,
    parent: String,
    error: Option<String>,
}

fn slug(name: &str) -> String {
    name.split(|c: char| !c.is_ascii_alphanumeric())
        .filter(|s| !s.is_empty())
        .map(str::to_ascii_lowercase)
        .collect::<Vec<_>>()
        .join("_")
}
fn path(text: &str) -> &Path {
    Path::new(text.trim().trim_matches('"'))
}
fn hint(ui: &mut egui::Ui, value: impl Into<String>) {
    ui.label(egui::RichText::new(value.into()).size(13.).color(DIM));
}
fn location(ui: &mut egui::Ui, value: &mut String, hint: &str) -> (bool, bool) {
    ui.horizontal(|ui| {
        let changed = ui
            .add(
                studio::input(value)
                    .hint_text(hint)
                    .desired_width((ui.available_width() - 100.).max(80.)),
            )
            .changed();
        let browse = ui.button("Browse…").clicked();
        (changed, browse)
    })
    .inner
}

impl NewWorkspace {
    pub fn from_game(game: Option<Project>) -> Self {
        Self {
            game_path: game
                .as_ref()
                .map(|g| display_path(&g.path))
                .unwrap_or_default(),
            target: game,
            ..Default::default()
        }
    }

    fn validate(&self) -> Result<PathBuf> {
        ensure!(!self.name.trim().is_empty(), "Enter a display name.");
        ensure!(
            self.id.len() <= 128 && engine::sandbox::valid_storage_id(&self.id),
            "Use lowercase letters, digits, hyphens or underscores for the mod ID (up to 128 characters)."
        );
        ensure!(
            self.id != "core",
            "The game reserves the ID core. Choose another ID."
        );
        if !self.universal || !self.game_path.trim().is_empty() {
            let game = self
                .target
                .as_ref()
                .context("Choose the game folder or its whatever.wproject file.")?;
            ensure!(
                !game.manifests()?.iter().any(|(_, m)| m.meta.id == self.id),
                "This game already uses the ID {}. Choose another ID.",
                self.id
            );
        }
        let parent = path(&self.parent);
        ensure!(
            parent.is_dir(),
            "Choose an existing folder to keep your workspace in."
        );
        let root = parent.canonicalize()?.join(&self.id);
        ensure!(
            !root.exists() || (root.is_dir() && root.read_dir()?.next().is_none()),
            "This workspace already exists. Open its mod.wproject or choose a new ID or folder."
        );
        if let Some(game) = self.target.as_ref() {
            for base in game.roots()? {
                ensure!(
                    !root.starts_with(&base),
                    "Keep the workspace outside the game's base mods."
                );
            }
        }
        Ok(root)
    }
    fn form(&mut self, editor: &mut Editor, ui: &mut egui::Ui) -> Result<bool> {
        ui.set_width((ui.ctx().screen_rect().width() - 72.).clamp(355., 542.));
        ui.spacing_mut().item_spacing.y = 7.;
        ui.heading("Create a mod");
        hint(
            ui,
            "Studio keeps your edits separate from the installed game.",
        );
        ui.add_space(4.);
        ui.columns(2, |cols| {
            cols[0].strong("Display name");
            if cols[0]
                .add(
                    studio::input(&mut self.name)
                        .hint_text("My new mod")
                        .desired_width(f32::INFINITY),
                )
                .changed()
            {
                if !self.own_id {
                    self.id = slug(&self.name);
                }
                self.error = None;
            }
            cols[1].strong("Mod ID");
            if cols[1]
                .add(
                    studio::input(&mut self.id)
                        .hint_text("my_new_mod")
                        .desired_width(f32::INFINITY),
                )
                .changed()
            {
                self.own_id = !self.id.is_empty();
                self.error = None;
            }
        });
        hint(ui, "Other mods use this ID to refer to yours.");
        ui.separator();
        ui.horizontal(|ui| {
            if ui
                .selectable_value(&mut self.universal, false, "Game specific")
                .changed()
                | ui.selectable_value(&mut self.universal, true, "Universal")
                    .changed()
            {
                self.error = None;
            }
        });
        if self.universal {
            hint(
                ui,
                "Any game can load this mod. Add a test game for SDKs and local checks, or leave it blank.",
            );
        } else {
            hint(
                ui,
                "Select the installed game to browse assets and target its current version.",
            );
        }
        let hint_path = if self.universal {
            "Test game (optional)"
        } else {
            "Game folder or whatever.wproject"
        };
        let (changed, browse) = location(ui, &mut self.game_path, hint_path);
        let picked = browse
            .then(|| {
                editor
                    .file_dialog("Choose the game's whatever.wproject")
                    .add_filter("Game project", &["wproject"])
                    .pick_file()
            })
            .flatten();
        if changed || picked.is_some() {
            if let Some(file) = picked {
                self.game_path = display_path(&file);
            }
            self.error = None;
            self.target = None;
            let file = path(&self.game_path);
            if file.is_file() || file.join("whatever.wproject").is_file() {
                match studio::target(file) {
                    Ok(game) => self.target = Some(game),
                    Err(error) => self.error = Some(format!("{error:#}")),
                }
            }
        }
        if let Some(game) = &self.target {
            ui.colored_label(
                BLUE,
                format!(
                    "{}  ·  {}  ·  {}",
                    game.name,
                    game.build.version,
                    if game.build.packed {
                        "Packed game"
                    } else {
                        "Game project"
                    }
                ),
            );
        } else if !self.game_path.trim().is_empty() && self.error.is_none() {
            hint(
                ui,
                "Couldn't find whatever.wproject here. Look in the game's main folder.",
            );
        }
        ui.separator();
        ui.strong("Workspace folder");
        let (changed, browse) = location(ui, &mut self.parent, "Parent folder for your mod");
        if changed {
            self.error = None;
        }
        if browse
            && let Some(folder) = editor
                .file_dialog("Choose a parent folder for your mod")
                .pick_folder()
        {
            self.parent = display_path(&folder);
            self.error = None;
        }
        if self.parent.trim().is_empty() || self.id.is_empty() {
            hint(
                ui,
                "Studio will create a subfolder named after your mod ID.",
            );
        } else {
            let name = display_path(&path(&self.parent).join(&self.id));
            ui.add(
                egui::Label::new(
                    egui::RichText::new(format!("Create in  {name}"))
                        .size(13.)
                        .color(DIM),
                )
                .truncate(),
            )
            .on_hover_text(name);
        }
        if let Some(message) = &self.error {
            ui.colored_label(egui::Color32::LIGHT_RED, message);
        }
        ui.add_space(4.);
        let (submit, close) = ui
            .horizontal(|ui| {
                (
                    ui.add(primary("Create mod")).clicked(),
                    ui.button("Cancel").clicked(),
                )
            })
            .inner;
        if submit {
            let root = self.validate()?;
            let game = self.target.as_ref().filter(|_| !self.universal);
            ModProject::create(&root, &self.id, self.name.trim(), game)?;
            if self.universal
                && let Some(game) = &self.target
            {
                ModProject::bind(&root, game)?;
            }
            editor.open_workspace(&root.join("mod.wproject"))?;
            if editor.studio.root.as_deref() == Some(root.as_path()) {
                editor.studio.tab = if self.universal { 0 } else { 1 };
                editor.guide(guide::Topic::Start);
            }
            return Ok(true);
        }
        Ok(close)
    }
}

#[derive(Default)]
pub(super) struct Export {
    destination: String,
    error: Option<String>,
    package: Option<PathBuf>,
    replace: bool,
}
impl Export {
    pub fn new(destination: &Path) -> Self {
        Self {
            destination: display_path(destination),
            ..Default::default()
        }
    }
    pub fn finished(&mut self, path: &Path) {
        self.package = Some(path.to_owned());
    }
    pub fn failed(&mut self, error: &str) {
        self.error = Some(error.to_owned());
    }
    fn form(&mut self, editor: &mut Editor, ui: &mut egui::Ui) -> Result<bool> {
        ui.set_width((ui.ctx().screen_rect().width() - 76.).clamp(330., 615.));
        ui.spacing_mut().item_spacing.y = 8.;
        if let Some(file) = &self.package {
            ui.heading("Mod built");
            let bytes = std::fs::metadata(file)?.len();
            ui.colored_label(
                BLUE,
                format!(
                    "{}  ·  {} bytes",
                    file.file_name().unwrap_or_default().to_string_lossy(),
                    bytes
                ),
            );
            let full = display_path(file);
            ui.label(&full);
            ui.separator();
            ui.strong("Install and test");
            ui.label("Place the .wmod file in the game's mods_user folder, then restart the game. Keep your workspace for future edits.");
            if let Some(folder) = editor.studio.target.as_ref().and_then(|p| p.path.parent()) {
                hint(ui, display_path(&folder.join("mods_user")));
            }
            return Ok(ui
                .horizontal(|ui| {
                    let close = ui.add(primary("Done")).clicked();
                    if ui.button("Copy path").clicked() {
                        ui.ctx().copy_text(full);
                    }
                    if ui.button("Build log").clicked() {
                        editor.browser_tab = browser::BrowserTab::Log;
                        return true;
                    }
                    close
                })
                .inner);
        }
        ui.heading("Build mod");
        let game = editor
            .studio
            .target
            .as_ref()
            .filter(|_| !editor.studio.info_universal)
            .map(|g| format!("{} {}", g.name, g.build.version))
            .unwrap_or_else(|| "Universal".into());
        ui.colored_label(BLUE, format!("{}    /    {game}", editor.studio.name));
        let changes = editor.studio.changes();
        if !changes.is_empty() {
            ui.separator();
            ui.strong(format!(
                "{} asset change{}",
                changes.len(),
                if changes.len() == 1 { "" } else { "s" }
            ));
            egui::ScrollArea::vertical()
                .max_height((ui.ctx().screen_rect().height() - 398.).clamp(96., 218.))
                .auto_shrink([false, true])
                .show(ui, |ui| {
                    ui.spacing_mut().item_spacing.y = 4.;
                    for change in changes {
                        ui.horizontal(|ui| {
                            let (r, _) =
                                ui.allocate_exact_size(egui::vec2(107., 25.), egui::Sense::hover());
                            studio::fit_text(ui, r, change.method, 13., DIM);
                            ui.add(egui::Label::new(change.target).truncate())
                                .on_hover_text(change.target);
                        });
                    }
                });
        }
        ui.separator();
        ui.horizontal(|ui| {
            ui.strong("Package location");
            if let Some(name) = path(&self.destination).file_name() {
                ui.add(
                    egui::Label::new(egui::RichText::new(name.to_string_lossy()).color(BLUE))
                        .truncate(),
                );
            }
        });
        let busy = editor.job.is_some();
        if busy {
            ui.disable();
        }
        let (changed, browse) = location(ui, &mut self.destination, "Path to the .wmod file");
        let file = path(&self.destination);
        if browse
            && let Some(picked) = editor
                .file_dialog("Save mod package")
                .set_file_name(file.file_name().unwrap_or_default().to_string_lossy())
                .add_filter("Whatever mod", &["wmod"])
                .save_file()
        {
            self.destination = display_path(&picked);
        }
        if changed || browse {
            self.error = None;
            self.replace = false;
        }
        let output = path(&self.destination);
        if output.is_file() {
            ui.checkbox(
                &mut self.replace,
                "Update the existing package for this mod",
            );
        }
        hint(
            ui,
            "Build checks your changes and generates patches. Working copies stay out of the package.",
        );
        if let Some(error) = &self.error {
            egui::ScrollArea::vertical()
                .id_salt("error")
                .max_height(104.)
                .show(ui, |ui| {
                    ui.colored_label(egui::Color32::LIGHT_RED, error);
                });
        }
        if busy {
            ui.horizontal(|ui| {
                ui.spinner();
                ui.label(&editor.job_label);
            });
            return Ok(false);
        }
        let (submit, cancel) = ui
            .horizontal(|ui| {
                (
                    ui.add(primary("Build package")).clicked(),
                    ui.button("Cancel").clicked(),
                )
            })
            .inner;
        if submit {
            ensure!(
                output.extension().is_some_and(|s| s == "wmod"),
                "Enter a filename ending in .wmod."
            );
            ensure!(
                output.parent().is_some_and(|p| p.is_dir()),
                "Choose an existing output folder."
            );
            ensure!(
                !output.exists() || self.replace,
                "Confirm you want to update the existing package first."
            );
            self.error = None;
            editor.export_workspace(output.to_owned())?;
        }
        Ok(cancel)
    }
}

impl Editor {
    pub(super) fn workspace_dialog(&mut self, ctx: &egui::Context) {
        if let Some(mut draft) = self.studio.creating.take() {
            let response = egui::Modal::new(egui::Id::new("new_user_mod"))
                .frame(egui::Frame::window(&ctx.style()))
                .show(ctx, |ui| draft.form(self, ui));
            let escape = ctx.input(|i| i.key_pressed(egui::Key::Escape));
            if !escape && !matches!(response.inner, Ok(true)) {
                if let Err(e) = response.inner {
                    draft.error = Some(format!("{e:#}"));
                }
                self.studio.creating = Some(draft);
            }
        }
        if let Some(mut export) = self.studio.export.take() {
            let response = egui::Modal::new(egui::Id::new("export_mod"))
                .frame(egui::Frame::window(&ctx.style()))
                .show(ctx, |ui| export.form(self, ui));
            let escape = self.job.is_none() && ctx.input(|i| i.key_pressed(egui::Key::Escape));
            if !escape && !matches!(response.inner, Ok(true)) {
                if let Err(e) = response.inner {
                    export.error = Some(format!("{e:#}"));
                }
                self.studio.export = Some(export);
            }
        }
    }
}
