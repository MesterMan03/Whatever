use super::*;
use serde_json::{Value, json};
use std::collections::BTreeMap;

fn target_path(project: &Project) -> anyhow::Result<PathBuf> {
    let root = project.path.parent().context("project directory")?;
    engine::sandbox::resolve_contained(root, ".whatever/build-target.json")
}

pub(super) fn load_build_target(project: &Project) -> BuildTarget {
    if let Some(target) = target_path(project)
        .ok()
        .and_then(|path| std::fs::read(path).ok())
        .and_then(|bytes| serde_json::from_slice(&bytes).ok())
    {
        return target;
    }
    // Keep an old project's selection across its next metadata save.
    let legacy = project.build.target;
    if legacy != BuildTarget::Desktop
        && !project.build.packed
        && let Err(error) = save_build_target(project, legacy)
    {
        tracing::warn!("Could not migrate build target: {error:#}");
    }
    legacy
}

pub(super) fn save_build_target(project: &Project, target: BuildTarget) -> anyhow::Result<()> {
    let path = target_path(project)?;
    std::fs::create_dir_all(path.parent().context("local settings directory")?)?;
    engine::sandbox::atomic_write(&path, &serde_json::to_vec(&target)?)?;
    Ok(())
}

fn distribution_path(project: &Project, target: BuildTarget) -> anyhow::Result<PathBuf> {
    engine::sandbox::resolve_contained(
        project.path.parent().context("project root")?,
        &format!(".whatever/distribution-{}", target.counter_key()),
    )
}
pub(super) fn load_distribution(p: &Project, target: BuildTarget) -> ui::Distribution {
    let saved = distribution_path(p, target)
        .ok()
        .and_then(|path| std::fs::read_to_string(path).ok());
    let label = saved
        .as_deref()
        .unwrap_or(if p.platform.steam.app_id.is_some() {
            "Steam"
        } else {
            "Standalone"
        });
    // Older Studio versions called the Mac App Store option “Xcode”.
    let label = if label == "Xcode" { "App Store" } else { label };
    ui::Distribution::options(target)
        .iter()
        .copied()
        .find(|d| d.label() == label)
        .unwrap_or_default()
}
pub(super) fn save_distribution(
    p: &Project,
    target: BuildTarget,
    distribution: ui::Distribution,
) -> anyhow::Result<()> {
    let path = distribution_path(p, target)?;
    std::fs::create_dir_all(path.parent().context("settings folder")?)?;
    engine::sandbox::atomic_write(&path, distribution.label().as_bytes())?;
    Ok(())
}

pub(super) struct Preferences {
    pub editor: String,
    pub custom: String,
    pub steam_sdk: Option<PathBuf>,
    pub recent: Vec<String>,
    // Only the local editor can nominate a directory for subsequent one-click exports.
    build_outputs: BTreeMap<String, BTreeMap<String, PathBuf>>,
}
impl Default for Preferences {
    fn default() -> Self {
        Self {
            editor: if cfg!(windows) {
                "Notepad"
            } else {
                "Visual Studio Code"
            }
            .into(),
            custom: String::new(),
            steam_sdk: None,
            recent: Vec::new(),
            build_outputs: BTreeMap::new(),
        }
    }
}
impl Preferences {
    fn path() -> PathBuf {
        std::env::var_os("APPDATA")
            .or_else(|| std::env::var_os("XDG_CONFIG_HOME"))
            .map(PathBuf::from)
            .unwrap_or_else(|| {
                std::env::var_os("HOME")
                    .map(PathBuf::from)
                    .unwrap_or_else(std::env::temp_dir)
                    .join(".config")
            })
            .join("Whatever/editor.json")
    }
    pub fn load() -> Self {
        if cfg!(test) {
            return Self::default();
        }
        Self::load_from(&Self::path())
    }
    pub(super) fn load_from(path: &Path) -> Self {
        let Ok(bytes) = std::fs::read(path) else {
            return Self::default();
        };
        let Ok(mut v) = serde_json::from_slice::<Value>(&bytes) else {
            return Self::default();
        };
        Self {
            editor: v["script_editor"]
                .as_str()
                .unwrap_or(&Self::default().editor)
                .into(),
            custom: v["custom_editor"].as_str().unwrap_or("").into(),
            steam_sdk: v["steam_sdk"]
                .as_str()
                .map(PathBuf::from)
                .filter(|p| p.is_absolute()),
            build_outputs: v
                .get_mut("build_outputs")
                .and_then(|value| serde_json::from_value(value.take()).ok())
                .unwrap_or_default(),
            recent: v["recent_projects"]
                .as_array()
                .map(|a| {
                    a.iter()
                        .filter_map(|v| v.as_str().map(str::to_owned))
                        .collect()
                })
                .unwrap_or_default(),
        }
    }
    pub fn save(&self) -> anyhow::Result<()> {
        if cfg!(test) {
            return Ok(());
        }
        self.save_to(&Self::path())
    }
    pub(super) fn save_to(&self, path: &Path) -> anyhow::Result<()> {
        std::fs::create_dir_all(path.parent().context("settings directory")?)?;
        engine::sandbox::atomic_write(
            path,
            &serde_json::to_vec_pretty(&json!({
                "script_editor": self.editor,
                "custom_editor": self.custom,
                "recent_projects": self.recent,
                "steam_sdk": self.steam_sdk,
                "build_outputs": self.build_outputs,
            }))?,
        )?;
        Ok(())
    }
    fn output_key(target: BuildTarget, distribution: ui::Distribution) -> String {
        let target = target.concrete();
        let platform = target.counter_key();
        if ui::Distribution::options(target).is_empty() {
            platform
        } else {
            format!("{platform}/{}", distribution.id())
        }
    }
    pub(super) fn build_output(
        &self,
        project: &Project,
        target: BuildTarget,
        distribution: ui::Distribution,
    ) -> Option<&Path> {
        let outputs = self.build_outputs.get(&display_path(&project.path))?;
        outputs
            .get(&Self::output_key(target, distribution))
            .or_else(|| {
                if distribution == ui::Distribution::AppStore {
                    outputs.get(&format!("{}/xcode", target.concrete().counter_key()))
                } else {
                    None
                }
            })
            .map(PathBuf::as_path)
            .filter(|path| path.is_absolute())
    }
    pub(super) fn remember_output(
        &mut self,
        project: &Project,
        target: BuildTarget,
        distribution: ui::Distribution,
        path: PathBuf,
    ) -> anyhow::Result<()> {
        ensure!(path.is_absolute(), "Choose an absolute output folder");
        self.build_outputs
            .entry(display_path(&project.path))
            .or_default()
            .insert(Self::output_key(target, distribution), path);
        self.save()
    }
    pub fn remember(&mut self, path: &Path) {
        let path = display_path(path);
        self.recent.retain(|p| p != &path);
        self.recent.insert(0, path);
        self.recent.truncate(10);
        if let Err(e) = self.save() {
            tracing::warn!("editor settings: {e:#}");
        }
    }
    fn executable(&self) -> anyhow::Result<PathBuf> {
        if self.editor == "Custom" {
            ensure!(
                !self.custom.is_empty(),
                "choose a script editor executable in Editor Settings"
            );
            return Ok(PathBuf::from(&self.custom));
        }
        if self.editor == "Notepad" {
            return Ok(PathBuf::from(
                std::env::var_os("WINDIR").unwrap_or_else(|| "C:/Windows".into()),
            )
            .join("System32/notepad.exe"));
        }
        let (command, relative) = match self.editor.as_str() {
            "Notepad++" => ("notepad++", "Notepad++/notepad++.exe"),
            "VSCodium" => ("codium", "VSCodium/VSCodium.exe"),
            "Sublime Text" => ("subl", "Sublime Text/sublime_text.exe"),
            _ => ("code", "Microsoft VS Code/Code.exe"),
        };
        if cfg!(windows) {
            for base in [
                std::env::var_os("LOCALAPPDATA").map(|p| PathBuf::from(p).join("Programs")),
                std::env::var_os("ProgramFiles").map(PathBuf::from),
                std::env::var_os("ProgramFiles(x86)").map(PathBuf::from),
            ]
            .into_iter()
            .flatten()
            {
                let path = base.join(relative);
                if path.is_file() {
                    return Ok(path);
                }
            }
        }
        let suffix = if cfg!(windows) { ".exe" } else { "" };
        if let Some(paths) = std::env::var_os("PATH") {
            for base in std::env::split_paths(&paths) {
                let path = base.join(format!("{command}{suffix}"));
                if path.is_file() {
                    return Ok(path);
                }
            }
        }
        anyhow::bail!(
            "{} was not found. Choose another editor or a custom executable in Editor Settings.",
            self.editor
        )
    }
}
impl Editor {
    pub(super) fn steam_sdk_picker(&mut self, ui: &mut egui::Ui) {
        use engine::project::steam_sdk;
        ui.horizontal_wrapped(|ui| {
            ui.strong("Steamworks SDK");
            ui.weak("This computer only");
            if ui.link("Sign in to Steamworks ↗").clicked()
                && !NativePlatform::open_link("https://partner.steamgames.com/downloads/list")
            {
                self.status =
                    "Open https://partner.steamgames.com/downloads/list in your browser".into();
            }
        });
        ui.weak("Download the SDK from Valve. Choose the original ZIP or extracted sdk folder for Play and Build Game.");
        let current = self.preferences.steam_sdk.as_deref();
        if let Some(path) = steam_sdk::resolve(current) {
            if current.is_none() {
                ui.weak("Using the SDK from the environment");
            }
            ui.label(egui::RichText::new(display_path(&path)).monospace());
            if !path.exists() {
                ui.colored_label(
                    egui::Color32::LIGHT_RED,
                    "SDK moved or missing. Choose it again.",
                );
            }
        } else {
            ui.weak("No SDK selected");
        }
        let mut selection = None;
        ui.horizontal_wrapped(|ui| {
            if ui.button("Choose SDK ZIP…").clicked() {
                selection = self
                    .file_dialog("Choose the Steamworks SDK ZIP")
                    .add_filter("Steamworks SDK", &["zip"])
                    .pick_file()
                    .map(Some);
            }
            if ui.button("Choose sdk folder…").clicked() {
                selection = self
                    .file_dialog("Choose the extracted Steamworks sdk folder")
                    .pick_folder()
                    .map(Some);
            }
            if current.is_some() && ui.button("Clear path").clicked() {
                selection = Some(None);
            }
        });
        if let Some(next) = selection {
            let result = (|| {
                if let Some(path) = &next {
                    steam_sdk::read_api(path, self.build_target.os())
                        .context("Choose the full Steamworks SDK ZIP or sdk folder")?;
                }
                let old = std::mem::replace(&mut self.preferences.steam_sdk, next);
                if let Err(error) = self.preferences.save() {
                    self.preferences.steam_sdk = old;
                    return Err(error);
                }
                self.status = "Steamworks SDK preference saved on this computer".into();
                Ok(())
            })();
            self.report(result);
        }
    }

    pub(super) fn open_script(&mut self, path: &Path) -> anyhow::Result<()> {
        ensure!(!cfg!(test), "Cannot launch an external editor during tests");
        let exe = self.preferences.executable()?;
        let mut command = Command::new(exe);
        if matches!(
            self.preferences.editor.as_str(),
            "Visual Studio Code" | "VSCodium"
        ) {
            command.arg("--reuse-window");
        }
        command.arg(engine::project::portable_path(path));
        command.spawn().context("open script editor")?;
        self.status = format!(
            "Opened {}",
            path.file_name().unwrap_or_default().to_string_lossy()
        );
        Ok(())
    }
    pub(super) fn preferences_ui(&mut self, ctx: &egui::Context) {
        if !self.show_preferences {
            return;
        }
        let mut close = false;
        let mut changed = false;
        egui::Modal::new(egui::Id::new("editor_preferences"))
            .frame(egui::Frame::window(&ctx.style()))
            .show(ctx, |ui| {
                ui.set_width(440.);
                ui.heading("Editor settings");
                ui.separator();
                ui.label("Open scripts with");
                egui::ComboBox::from_id_salt("script_editor")
                    .selected_text(&self.preferences.editor)
                    .show_ui(ui, |ui| {
                        for name in [
                            "Visual Studio Code",
                            "Notepad",
                            "Notepad++",
                            "VSCodium",
                            "Sublime Text",
                            "Custom",
                        ] {
                            if !cfg!(windows) && matches!(name, "Notepad" | "Notepad++") {
                                continue;
                            }
                            changed |= ui
                                .selectable_value(&mut self.preferences.editor, name.into(), name)
                                .changed();
                        }
                    });
                if self.preferences.editor == "Custom" {
                    ui.label(display_path(Path::new(&self.preferences.custom)));
                    if ui.button("Choose executable…").clicked()
                        && let Some(path) = self
                            .file_dialog("Choose a text editor executable")
                            .pick_file()
                    {
                        self.preferences.custom = display_path(&path);
                        changed = true;
                    }
                }
                ui.weak(
                    "Use Open externally on a script tab to launch this editor. \
                    You can also edit and save directly in Studio.",
                );
                ui.separator();
                close = ui.button("Done").clicked();
            });
        close |= ctx.input(|i| i.key_pressed(egui::Key::Escape));
        if changed {
            let result = self.preferences.save();
            self.report(result);
        }
        if close {
            self.show_preferences = false;
        }
    }
    pub(super) fn welcome_ui(&mut self, ctx: &egui::Context) {
        use egui::{Color32, RichText, vec2};
        egui::CentralPanel::default().show(ctx, |ui| {
            if self.has_dialog() {
                ui.disable();
            }
            let height = ui.available_height();
            egui::ScrollArea::vertical().show(ui, |ui| {
                ui.add_space(((height - 460.) * 0.4).clamp(12., 242.));
                ui.vertical_centered(|ui| {
                    let width = (ui.available_width() - 44.).clamp(270., 832.);
                    ui.allocate_ui_with_layout(
                        vec2(width, 425.),
                        egui::Layout::top_down(egui::Align::Min),
                        |ui| {
                            ui.set_width(width);
                            ui.horizontal(|ui| {
                                let (mark, _) =
                                    ui.allocate_exact_size(vec2(49., 49.), egui::Sense::hover());
                                browser::icon(ui, mark.center(), 20., "whatever.wproject");
                                ui.label(
                                    RichText::new("Whatever Studio")
                                        .size(30.)
                                        .strong()
                                        .color(Color32::WHITE),
                                );
                                if width > 590. {
                                    ui.label(
                                        RichText::new(env!("CARGO_PKG_VERSION")).color(studio::DIM),
                                    );
                                }
                                if width >= 470. {
                                    ui.with_layout(
                                        egui::Layout::right_to_left(egui::Align::Center),
                                        |ui| {
                                            if ui.button("Editor settings").clicked() {
                                                self.show_preferences = true;
                                            }
                                        },
                                    );
                                }
                            });
                            ui.add_space(13.);
                            ui.separator();
                            ui.add_space(18.);
                            if width >= 700. {
                                ui.spacing_mut().item_spacing.x = 40.;
                                ui.columns(2, |cols| {
                                    self.start_actions(&mut cols[0]);
                                    self.recents(&mut cols[1]);
                                });
                            } else {
                                self.start_actions(ui);
                                if width < 470. && ui.button("Editor settings").clicked() {
                                    self.show_preferences = true;
                                }
                                ui.add_space(16.);
                                self.recents(ui);
                            }
                            if !self.status.is_empty() {
                                ui.add_space(14.);
                                ui.colored_label(Color32::from_rgb(255, 172, 140), &self.status);
                            }
                        },
                    );
                });
            });
        });
    }

    fn start_actions(&mut self, ui: &mut egui::Ui) {
        ui.spacing_mut().item_spacing = egui::vec2(8., 11.);
        ui.heading("Get started");
        for (title, description, icon, action) in [
            (
                "Create a mod…",
                "Change an installed game or start a universal mod.",
                "new.wprefab",
                Action::CreateMod,
            ),
            (
                "Open a project…",
                "Continue a mod or game from a .wproject file.",
                "open.wproject",
                Action::OpenProject,
            ),
            (
                "Create a new project",
                "Build a game with its own scripts and scenes.",
                "new.wscene",
                Action::NewProject,
            ),
        ] {
            if start_row(ui, title, description, icon, false) {
                let result = self.action(action);
                self.report(result);
            }
        }
    }

    fn recents(&mut self, ui: &mut egui::Ui) {
        ui.spacing_mut().item_spacing = egui::vec2(8., 11.);
        if self.preferences.recent.is_empty() {
            ui.heading("Your first mod");
            ui.add_space(1.);
            for (i,(title,help)) in [
                ("Find the game","Choose Create a mod and select the folder containing whatever.wproject."),
                ("Keep your own workspace","Save your mod outside the installation. Studio leaves the original game files alone."),
                ("Explore Game Assets","Preview a file, then choose Modify. The Guide tab explains each patch type and the scripting API."),
            ].into_iter().enumerate(){
                ui.horizontal_top(|ui|{
                    let (r,_)=ui.allocate_exact_size(egui::vec2(24.,24.),egui::Sense::hover());
                    ui.painter().circle_filled(r.center(),11.5,egui::Color32::from_rgb(41,58,81));
                    ui.painter().text(r.center(),egui::Align2::CENTER_CENTER,(i+1).to_string(),egui::FontId::proportional(13.),studio::BLUE);
                    ui.vertical(|ui|{
                        ui.spacing_mut().item_spacing.y=4.;
                        ui.strong(title);
                        ui.colored_label(studio::DIM,help);
                    });
                });
            }
        } else {
            ui.heading("Recent projects");
            egui::ScrollArea::vertical()
                .min_scrolled_height(244.)
                .max_height(320.)
                .auto_shrink([false, true])
                .show(ui, |ui| {
                    for path in self.preferences.recent.clone() {
                        let file = Path::new(&path);
                        let is_mod = file.file_name().is_some_and(|s| s == "mod.wproject");
                        let title = file
                            .parent()
                            .and_then(Path::file_name)
                            .and_then(|s| s.to_str())
                            .unwrap_or("Project");
                        let icon = if is_mod {
                            "mod.wprefab"
                        } else {
                            "game.wproject"
                        };
                        if start_row(ui, title, &path, icon, true) {
                            let result = self.open_workspace(file);
                            self.report(result);
                            break;
                        }
                    }
                });
        }
    }
}

fn start_row(ui: &mut egui::Ui, title: &str, description: &str, icon: &str, recent: bool) -> bool {
    use egui::{Color32, Stroke, StrokeKind, vec2};
    let (r, response) = ui.allocate_exact_size(
        vec2(ui.available_width(), if recent { 64. } else { 74. }),
        egui::Sense::click(),
    );
    let highlighted = response.hovered() || response.has_focus();
    let fill = if highlighted {
        Color32::from_rgb(42, 54, 72)
    } else {
        Color32::from_rgb(35, 39, 47)
    };
    let edge = if highlighted {
        studio::BLUE
    } else {
        Color32::from_rgb(55, 61, 73)
    };
    ui.painter().rect_filled(r, 7., fill);
    ui.painter()
        .rect_stroke(r, 7., Stroke::new(1.0_f32, edge), StrokeKind::Inside);
    browser::icon(ui, r.left_center() + vec2(28., 0.), 12., icon);
    let mut line = r;
    line.min.x += 53.;
    line.max.x -= 9.;
    studio::fit_text(
        ui,
        line.translate(vec2(0., -11.)),
        title,
        16.,
        Color32::WHITE,
    );
    let clipped = studio::fit_text(
        ui,
        line.translate(vec2(0., 12.)),
        description,
        13.,
        studio::DIM,
    );
    response.widget_info(|| {
        egui::WidgetInfo::labeled(egui::WidgetType::Button, ui.is_enabled(), title)
    });
    if clipped || recent {
        response.clone().on_hover_text(description);
    }
    response
        .on_hover_cursor(egui::CursorIcon::PointingHand)
        .clicked()
}
