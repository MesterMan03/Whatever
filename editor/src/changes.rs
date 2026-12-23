//! Studio's change list is the set of editable working files. Runtime
//! diagnostics are separate so a broken patch can still be opened or removed.
use super::*;
use anyhow::Result;
use egui::{Color32, RichText, Ui};
use std::fs;
use studio::{BLUE, DIM};

#[derive(Default)]
pub(super) struct Review {
    pub confirm: Option<String>,
    last: Option<Removed>,
    pub validation: Option<Result<Vec<String>, String>>,
}
struct Removed {
    root: PathBuf,
    file: String,
    backup: String,
    baseline: Option<String>,
}

fn relocate(root: &Path, from: &str, to: &str) -> Result<()> {
    let source = engine::sandbox::resolve_contained(root, from)?;
    let dest = engine::sandbox::resolve_contained(root, to)?;
    ensure!(
        source.symlink_metadata()?.file_type().is_file(),
        "Expected a working file."
    );
    ensure!(
        !dest.try_exists()?,
        "Another file occupies {to}. Nothing was overwritten."
    );
    fs::create_dir_all(dest.parent().context("missing parent")?)?;
    fs::rename(source, dest)?;
    Ok(())
}
impl Removed {
    fn new(root: &Path, file: &str) -> Result<Self> {
        let edit = studio::Change::parse(file).context("Not a working copy")?;
        let backup = format!(
            ".whatever/removed/{}",
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)?
                .as_nanos()
        );
        let baseline = format!("changes/original/{}", edit.target);
        let include = file.starts_with("changes/text/")
            || file.starts_with("changes/json/")
            || file.starts_with("changes/binary/");
        let baseline = if include && engine::sandbox::resolve_contained(root, &baseline)?.is_file()
        {
            Some(baseline)
        } else {
            None
        };
        let removed = Self {
            root: root.to_path_buf(),
            file: file.into(),
            backup,
            baseline,
        };
        removed.move_files(false)?;
        Ok(removed)
    }
    fn move_files(&self, restore: bool) -> Result<()> {
        let pair = |path: &str| {
            let backup = format!("{}/{path}", self.backup);
            if restore {
                (backup, path.to_string())
            } else {
                (path.to_string(), backup)
            }
        };
        let (from, to) = pair(&self.file);
        relocate(&self.root, &from, &to)?;
        if let Some(baseline) = &self.baseline {
            let (src, dst) = pair(baseline);
            if let Err(e) = relocate(&self.root, &src, &dst) {
                relocate(&self.root, &to, &from)?;
                return Err(e);
            }
        }
        Ok(())
    }
}
enum Action {
    Cancel,
    Open(String),
    Ask(String),
    Remove(String),
    Restore,
}

impl Editor {
    pub(super) fn check_changes(&mut self) -> Result<()> {
        ensure!(
            self.job.is_none(),
            "A check or build is already in progress."
        );
        self.restore_preview();
        self.save_if_dirty()?;
        let game = self
            .project
            .as_ref()
            .or(self.studio.target.as_ref())
            .context("Choose a test game in Inspector first.")?
            .clone();
        if self.studio.root.is_some() {
            self.compatible_game()?;
        }
        let workspace = self.studio.root.clone();
        let (tx, rx) = mpsc::channel();
        self.studio.review.validation = None;
        self.job = Some(rx);
        self.job_label = "Checking changes for supported modes…".into();
        std::thread::spawn(move || {
            let result = studio::inspect(&game, workspace.as_deref()).map_err(|e| format!("{e:#}"));
            let _ = tx.send(JobEvent::Checked(result));
        });
        Ok(())
    }
    fn review_action(&mut self, root: &Path, action: Action) -> Result<()> {
        self.studio.review.confirm = None;
        let file = match action {
            Action::Cancel => return Ok(()),
            Action::Open(path) => return self.open_local(root, &path),
            Action::Ask(path) => {
                self.studio.review.confirm = Some(path);
                return Ok(());
            }
            Action::Remove(path) => {
                ensure!(
                    !self.studio.tabs.dirty_path(root, &path),
                    "Save your edits first so the backup includes them."
                );
                self.restore_preview();
                let active = self
                    .document
                    .as_ref()
                    .is_some_and(|d| d.path == root.join(&path));
                ensure!(
                    !active || !self.unsaved(),
                    "Save the scene patch before removing it"
                );
                let backup = Removed::new(root, &path)?;
                if active {
                    self.document = None;
                    self.sync_selection();
                    self.preview_dirty = true;
                }
                self.logs
                    .push(format!("Removed {path} · backup in {}", backup.backup));
                self.studio.review.last = Some(backup);
                self.studio.tabs.invalidate_path(root, &path);
                self.status = "Change removed. Use Undo removal in Changes to restore it.".into();
                None
            }
            Action::Restore => {
                let removed = self
                    .studio
                    .review
                    .last
                    .as_ref()
                    .context("No change to restore")?;
                ensure!(
                    removed.root == root,
                    "Select the mod where the change was removed."
                );
                removed.move_files(true)?;
                self.status = "Change restored".into();
                self.studio.review.last.take().map(|v| v.file)
            }
        };
        self.studio.review.validation = None;
        if self.studio.root.is_some() {
            self.refresh_workspace()?;
            self.reload_mod_scene()?;
            self.refresh_target_types()?;
        } else {
            self.refresh_file_inventory()?;
            self.refresh_resources()?;
        }
        if let Some(name) = file {
            self.open_local(root, &name)?;
        }
        Ok(())
    }

    pub(super) fn changes_ui(&mut self, ui: &mut Ui) {
        let Some(root) = self
            .studio
            .root
            .clone()
            .or_else(|| self.mod_roots.get(self.active_mod).map(|p| p.1.clone()))
        else {
            return;
        };
        let ready = self.job.is_none() && self.player.is_none();
        let needs_game = self.studio.info_universal && self.studio.target.is_none();
        let mut action = None;
        ui.horizontal(|ui| {
            if needs_game {
                if ui
                    .add_enabled(
                        ready && self.studio.server.is_none(),
                        studio::primary("Choose test game…"),
                    )
                    .clicked()
                {
                    let result = self.choose_test_game();
                    self.report(result);
                }
            } else if ui
                .add_enabled(ready, studio::primary("Check changes"))
                .on_hover_text("Save all edits and check both runtime sides")
                .clicked()
            {
                let result = self.check_changes();
                self.report(result);
            }
            if self
                .studio
                .review
                .last
                .as_ref()
                .is_some_and(|r| r.root == root)
                && ui
                    .add_enabled(ready, egui::Button::new("Undo removal"))
                    .clicked()
            {
                action = Some(Action::Restore);
            }
        });
        if self.job.is_some() {
            ui.horizontal(|ui| {
                ui.spinner();
                ui.weak(&self.job_label);
            });
        }
        if self.studio.tabs.dirty() {
            ui.weak("Check changes saves all open edits.");
        }
        ui.separator();
        let changes = if self.studio.root.is_some() {
            self.studio.changes()
        } else {
            self.resources
                .iter()
                .filter(|r| {
                    !r.directory
                        && self
                            .mod_roots
                            .get(self.active_mod)
                            .is_some_and(|(id, _)| id == &r.mod_id)
                })
                .filter_map(|r| studio::Change::parse(&r.relative))
                .collect()
        };
        egui::ScrollArea::vertical()
            .id_salt("review")
            .auto_shrink([false, false])
            .show(ui, |ui| {
                ui.set_min_width(ui.available_width());
                let review = &self.studio.review;
                if !self.studio.tabs.dirty()
                    && let Some(result) = &review.validation
                {
                    validation_status(ui, result);
                    ui.separator();
                }
                if changes.is_empty() {
                    empty_list(ui, &self.studio);
                } else {
                    ui.strong(format!("Working copies  ·  {}", changes.len()));
                }
                for change in changes {
                    let confirming = review.confirm.as_deref() == Some(change.file);
                    if let Some(next) = change_row(ui, &change, ready, confirming) {
                        action = Some(next);
                    }
                }
                let report = review
                    .validation
                    .as_ref()
                    .and_then(|r| r.as_ref().ok())
                    .unwrap_or(&self.studio.report);
                if !report.is_empty() {
                    egui::CollapsingHeader::new("Resolved changes").show(ui, |ui| {
                        for item in report {
                            ui.label(item);
                        }
                    });
                }
            });
        if let Some(action) = action {
            let result = self.review_action(&root, action);
            self.report(result);
        }
    }
}

fn validation_status(ui: &mut Ui, result: &Result<Vec<String>, String>) {
    match result {
        Ok(report) => {
            ui.colored_label(
                Color32::from_rgb(122, 221, 172),
                "Checks passed for all supported modes",
            );
            for warning in report.iter().filter(|s| s.starts_with("Warning")) {
                ui.colored_label(Color32::LIGHT_YELLOW, warning);
            }
        }
        Err(message) => {
            ui.colored_label(Color32::LIGHT_RED, message);
        }
    }
}

fn empty_list(ui: &mut Ui, studio: &studio::Studio) {
    if !studio.info_universal {
        ui.strong("No asset changes yet");
        ui.weak("Select a file in Game Assets, then choose Modify. Scripts you add directly appear in Files.");
        return;
    }
    ui.strong("Universal mod");
    ui.weak("Edit your scripts in Files. Use Mod settings for dependencies and a public SDK.");
    if let Some(game) = &studio.target {
        ui.label(format!("Testing with {}", game.game.name));
        ui.weak("The test game is only used locally. Your package stays universal.");
    } else {
        ui.weak("Choose a local game to check your mod and discover installed SDKs. Your package stays universal.");
    }
}

fn change_row(
    ui: &mut Ui,
    change: &studio::Change<'_>,
    ready: bool,
    confirming: bool,
) -> Option<Action> {
    let name = change.target.rsplit('/').next().unwrap_or(change.target);
    let mut action = None;
    ui.push_id(change.file, |ui| {
        ui.horizontal(|ui| {
            let (r, _) = ui.allocate_exact_size(egui::vec2(23., 26.), egui::Sense::hover());
            browser::icon(ui, r.center(), 7., name);
            let size = egui::vec2((ui.available_width() - 87.).max(48.), 29.);
            let (rect, open) = ui.allocate_exact_size(size, egui::Sense::click());
            let color = if open.hovered() { Color32::WHITE } else { BLUE };
            studio::fit_text(ui, rect, name, 14., color);
            if open
                .on_hover_text(format!("Open {name}"))
                .on_hover_cursor(egui::CursorIcon::PointingHand)
                .clicked()
            {
                action = Some(Action::Open(change.file.into()));
            }
            if ui
                .add_enabled(ready, egui::Button::new("Remove").frame(false))
                .clicked()
            {
                action = Some(Action::Ask(change.file.into()));
            }
        });
        ui.label(RichText::new(change.method).size(13.));
        let target = change.target.replacen('/', "://", 1);
        ui.add(egui::Label::new(RichText::new(&target).size(12.).color(DIM)).truncate())
            .on_hover_text(&target);
        if confirming {
            ui.weak(
                "Remove this change from the build? Studio keeps a backup in .whatever/removed.",
            );
            ui.horizontal(|ui| {
                if ui
                    .add_enabled(ready, egui::Button::new("Remove change"))
                    .clicked()
                {
                    action = Some(Action::Remove(change.file.into()));
                }
                if ui.button("Cancel").clicked() {
                    action = Some(Action::Cancel);
                }
            });
        }
        ui.separator();
    });
    action
}

#[test]
fn remove_and_restore_preserve_both_files_and_reject_overwrite() -> Result<()> {
    let root = std::env::temp_dir().join(format!(
        "studio-backup-{}-{}",
        std::process::id(),
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)?
            .as_nanos()
    ));
    fs::create_dir(&root)?;
    let key = "core://example.txt";
    let working = engine::mods::begin_change(&root, "text", key, b"base")?;
    fs::write(&working, b"edited")?;
    let item = Removed::new(&root, "changes/text/core/example.txt")?;
    let original = root.join("changes/original/core/example.txt");
    assert!(!working.exists() && !original.exists());
    fs::write(&working, b"another edit")?;
    assert!(item.move_files(true).is_err());
    assert_eq!(fs::read(&working)?, b"another edit");
    fs::remove_file(&working)?;
    item.move_files(true)?;
    assert_eq!(fs::read(&working)?, b"edited");
    assert_eq!(fs::read(&original)?, b"base");
    fs::remove_dir_all(&root)?;
    Ok(())
}
