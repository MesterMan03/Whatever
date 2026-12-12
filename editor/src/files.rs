//! Central Studio tabs. A game asset never acquires a writable disk path.
use super::*;
use anyhow::Result;
use egui::{Color32, Ui, vec2};
use std::fs;
use studio::{BLUE, DIM};

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn tab_switches_keep_edits_and_saves_detect_external_changes() -> Result<()> {
        let dir = std::env::temp_dir().join(format!("studio-files-{}", std::process::id()));
        fs::create_dir(&dir)?;
        let path = dir.join("test.ts");
        let original = "// long file\r\n".repeat(5300);
        fs::write(&path, &original)?;
        let mut editor = Editor::new(None, None);
        editor.open_local(&dir, "test.ts")?;
        let tabs = &mut editor.studio.tabs;
        if let Content::Text(s) = &mut tabs.items[0].content {
            s.push_str("// more\n");
        }
        assert!(tabs.dirty());
        tabs.open_game(
            &editor.ctx,
            studio::Asset {
                owner: "core".into(),
                name: "test.ts".into(),
                target: None,
            },
            b"// readonly".to_vec(),
        );
        assert_eq!(tabs.items.len(), 2);
        assert!(tabs.items[1].save().is_err());
        assert_eq!(tabs.text(), Some("// readonly"));
        tabs.scene();
        editor.open_local(&dir, "test.ts")?;
        let tabs = &mut editor.studio.tabs;
        assert_eq!(tabs.items.len(), 2);
        tabs.items[0].save()?;
        assert_eq!(fs::read_to_string(&path)?, format!("{original}// more\r\n"));
        fs::write(&path, "// external")?;
        if let Content::Text(s) = &mut tabs.items[0].content {
            s.push_str("edited");
        }
        assert!(tabs.items[0].save().is_err());
        assert_eq!(fs::read_to_string(&path)?, "// external");
        assert!(tabs.dirty());
        tabs.remove(0);
        assert_eq!(tabs.text(), Some("// readonly"));
        tabs.remove(0);
        assert!(!tabs.active());
        fs::remove_dir_all(dir)?;
        Ok(())
    }
}

#[derive(Default)]
pub(super) struct Tabs {
    items: Vec<FileTab>,
    active: Option<usize>,
    serial: u64,
    reveal: bool,
}

#[derive(PartialEq)]
enum Origin {
    Local(PathBuf, String),
    Game(studio::Asset),
}

impl Origin {
    fn name(&self) -> &str {
        match self {
            Self::Local(_, name) => name,
            Self::Game(file) => &file.name,
        }
    }
    fn label(&self) -> String {
        match self {
            Self::Local(root, name) => format!(
                "{}/{}",
                root.file_name().unwrap_or_default().to_string_lossy(),
                name
            ),
            Self::Game(file) => format!("{}://{}", file.owner, file.name),
        }
    }
}

enum Content {
    Text(String),
    Image(egui::TextureHandle),
    Info(String),
}
impl Content {
    fn load(ctx: &egui::Context, name: &str, data: Vec<u8>) -> Self {
        if let Ok(img) = engine::mods::preview_png(&data) {
            return Self::Image(ctx.load_texture(name, img, egui::TextureOptions::NEAREST));
        }
        let size = data.len();
        if size > 1024 * 1024 {
            return Self::Info(format!(
                "{size} bytes · Files over 1 MiB open in an external editor."
            ));
        }
        if !data.contains(&0)
            && let Ok(text) = String::from_utf8(data)
        {
            return Self::Text(text);
        }
        Self::Info(format!("Binary file · {size} bytes"))
    }
}

#[derive(PartialEq, Eq, Hash, Clone, Copy)]
enum View {
    Working,
    Changes,
    Original,
}

struct FileTab {
    id: u64,
    origin: Origin,
    content: Content,
    saved: Option<String>,
    original: Option<Content>,
    changes: Option<source::Changes>,
    view: View,
}

fn read(root: &Path, name: &str) -> Result<Vec<u8>> {
    let path = engine::sandbox::resolve_contained(root, name)?;
    ensure!(
        fs::metadata(&path)?.len() <= 64 * 1024 * 1024,
        "Preview exceeds 64 MiB"
    );
    Ok(fs::read(path)?)
}

impl FileTab {
    fn editor_id(&self) -> egui::Id {
        egui::Id::new(("source_text", self.id, self.view, self.origin.label()))
    }
    fn local(ctx: &egui::Context, root: &Path, name: &str) -> Result<Self> {
        let content = Content::load(ctx, name, read(root, name)?);
        let mut original = None;
        if let Some((method, key)) = name
            .strip_prefix("changes/")
            .and_then(|v| v.split_once('/'))
            && matches!(method, "text" | "json" | "binary")
        {
            let path = format!("changes/original/{key}");
            original = Some(Content::load(ctx, &path, read(root, &path)?));
        }
        let saved = match &content {
            Content::Text(s)
                if !name.starts_with("changes/original/")
                    && (!name.ends_with(".wscene") || name.starts_with("changes/")) =>
            {
                Some(s.clone())
            }
            _ => None,
        };
        let mut tab = Self {
            id: 0,
            origin: Origin::Local(root.into(), name.into()),
            content,
            saved,
            original,
            changes: None,
            view: View::Working,
        };
        tab.compare();
        if tab
            .changes
            .as_ref()
            .is_some_and(|c| c.added + c.removed > 0)
        {
            tab.view = View::Changes;
        }
        Ok(tab)
    }
    fn compare(&mut self) {
        if let (Some(Content::Text(old)), Content::Text(new)) = (&self.original, &self.content) {
            self.changes = Some(source::Changes::between(old, new));
        }
    }
    fn dirty(&self) -> bool {
        matches!((&self.saved,&self.content),(Some(saved),Content::Text(text)) if saved != text)
    }
    fn save(&mut self) -> Result<()> {
        let (Origin::Local(root, name), Some(saved), Content::Text(text)) =
            (&self.origin, &mut self.saved, &mut self.content)
        else {
            anyhow::bail!("Read-only file");
        };
        if saved == text {
            return Ok(());
        }
        let path = engine::sandbox::resolve_contained(root, name)?;
        ensure!(
            fs::read(&path)? == saved.as_bytes(),
            "{name} changed on disk. Copy your edits before reloading."
        );
        let bytes = if saved.contains("\r\n") && !saved.replace("\r\n", "").contains('\n') {
            text.replace("\r\n", "\n").replace('\n', "\r\n")
        } else {
            text.clone()
        };
        engine::sandbox::atomic_write(&path, bytes.as_bytes())?;
        *text = bytes;
        saved.clone_from(text);
        self.compare();
        Ok(())
    }
    fn body(&mut self, ui: &mut Ui) {
        let id = self.editor_id();
        let ext = self.origin.name().rsplit('.').next().unwrap_or("");
        let editable = self.saved.is_some() && self.view == View::Working;
        if self.view == View::Changes
            && let Some(diff) = &self.changes
        {
            diff.ui(ui, ext);
            return;
        }
        let content = if self.view == View::Original {
            self.original.as_mut().unwrap_or(&mut self.content)
        } else {
            &mut self.content
        };
        match content {
            Content::Text(s) if editable => {
                if source::code(ui, id, ext, s) {
                    self.changes = None;
                }
            }
            Content::Text(s) => {
                source::code(ui, id, ext, &mut s.as_str());
            }
            Content::Image(texture) => {
                let avail = ui.available_size();
                let size = texture.size_vec2();
                let scale = (avail.x / size.x).min(avail.y / size.y).min(8.) * 0.88;
                ui.centered_and_justified(|ui| {
                    ui.add(egui::Image::new(&*texture).fit_to_exact_size(size * scale))
                });
            }
            Content::Info(info) => {
                ui.centered_and_justified(|ui| ui.weak(info.as_str()));
            }
        }
    }
}

impl Tabs {
    #[cfg(test)]
    pub fn active_editor_id(&self) -> Option<egui::Id> {
        Some(self.items[self.active?].editor_id())
    }
    pub fn scene(&mut self) {
        self.active = None;
        self.reveal = true;
    }
    // A rename, move or delete can affect all tabs under a directory.
    // The asset operation saves edits first. Never drop a newer dirty buffer.
    pub fn invalidate_path(&mut self, root: &Path, source: &str) {
        for i in (0..self.items.len()).rev() {
            let file = &self.items[i];
            if !file.dirty()
                && matches!(&file.origin, Origin::Local(r,name)
                if r==root && Path::new(name).starts_with(source))
            {
                self.remove(i);
            }
        }
    }
    pub fn active(&self) -> bool {
        self.active.is_some()
    }
    pub fn is_empty(&self) -> bool {
        self.items.is_empty()
    }
    pub fn dirty(&self) -> bool {
        self.items.iter().any(FileTab::dirty)
    }
    pub fn dirty_path(&self, root: &Path, name: &str) -> bool {
        self.items.iter().any(|file| {
            file.dirty()
                && matches!(&file.origin, Origin::Local(path, file) if path==root && file==name)
        })
    }
    pub fn selected(&self, root: &Path, name: &str) -> bool {
        self.active.is_some_and(
            |i| matches!(&self.items[i].origin,Origin::Local(r,n) if r==root && n==name),
        )
    }
    pub fn focus_local(&mut self, root: &Path, name: &str) -> bool {
        let Some(i) = self
            .items
            .iter()
            .position(|tab| matches!(&tab.origin,Origin::Local(r,n) if r==root && n==name))
        else {
            return false;
        };
        self.active = Some(i);
        self.reveal = true;
        true
    }
    fn open(&mut self, mut file: FileTab) {
        self.serial += 1;
        file.id = self.serial;
        self.active = Some(self.items.len());
        self.items.push(file);
        self.reveal = true;
    }
    pub fn open_game(&mut self, ctx: &egui::Context, file: studio::Asset, bytes: Vec<u8>) {
        let origin = Origin::Game(file);
        if let Some(i) = self.items.iter().position(|tab| tab.origin == origin) {
            self.items[i].content = Content::load(ctx, origin.name(), bytes);
            self.active = Some(i);
            self.reveal = true;
            return;
        }
        let content = Content::load(ctx, origin.name(), bytes);
        self.open(FileTab {
            id: 0,
            origin,
            content,
            saved: None,
            original: None,
            changes: None,
            view: View::Working,
        });
    }
    fn remove(&mut self, i: usize) {
        self.items.remove(i);
        self.active = match self.active {
            Some(n) if n > i => Some(n - 1),
            Some(n) if n == i && n == self.items.len() => n.checked_sub(1),
            other => other,
        };
        self.reveal = true;
    }
    #[cfg(test)]
    pub fn text(&self) -> Option<&str> {
        match &self.items[self.active?].content {
            Content::Text(s) => Some(s),
            _ => None,
        }
    }
    fn strip(&mut self, ui: &mut Ui, scene: &str) -> Option<usize> {
        let mut close = None;
        let reveal = std::mem::take(&mut self.reveal);
        let width = ui.available_width();
        egui::ScrollArea::horizontal()
            .id_salt("open_tabs")
            .auto_shrink([false, true])
            .show(ui, |ui| {
                ui.horizontal(|ui| {
                    ui.set_min_width(width);
                    ui.spacing_mut().item_spacing.x = 0.;
                    let (r, _) = ui.allocate_exact_size(vec2(31., 40.), egui::Sense::hover());
                    studio::cube(ui, r.center(), 7., DIM);
                    if studio::tab(ui, scene, self.active.is_none()) {
                        self.active = None;
                    }
                    if reveal && self.active.is_none() {
                        ui.scroll_to_rect(r, None);
                    }
                    ui.add_space(8.);
                    for (i, item) in self.items.iter().enumerate() {
                        let name = item.origin.name().rsplit('/').next().unwrap_or("");
                        let active = Some(i) == self.active;
                        let color = if active { Color32::WHITE } else { DIM };
                        let mut job = egui::text::LayoutJob::simple_singleline(
                            name.into(),
                            egui::FontId::proportional(13.),
                            color,
                        );
                        job.wrap.max_width = 162.;
                        job.wrap.max_rows = 1;
                        job.wrap.break_anywhere = true;
                        let title = ui.fonts(|f| f.layout_job(job));
                        let (r, _) = ui.allocate_exact_size(
                            vec2(title.size().x + 66., 40.),
                            egui::Sense::hover(),
                        );
                        let (left, right) = r.split_left_right_at_x(r.right() - 27.);
                        let select = ui
                            .interact(
                                left,
                                ui.id().with(("select", item.id)),
                                egui::Sense::click(),
                            )
                            .on_hover_text(item.origin.label());
                        let x = ui
                            .interact(
                                right,
                                ui.id().with(("close", item.id)),
                                egui::Sense::click(),
                            )
                            .on_hover_text("Close tab");
                        if select.clicked() {
                            self.active = Some(i);
                        }
                        if x.clicked() || select.middle_clicked() {
                            close = Some(i);
                        }
                        if reveal && active {
                            ui.scroll_to_rect(r, None);
                        }
                        let p = ui.painter();
                        if active || select.hovered() || x.hovered() {
                            p.rect_filled(r, 0., Color32::from_rgb(39, 46, 57));
                        }
                        p.vline(r.left(), r.y_range(), (1., Color32::from_rgb(50, 56, 66)));
                        browser::icon(ui, r.left_center() + vec2(17., 0.), 7., name);
                        p.galley(
                            r.left_center() + vec2(32., -title.size().y / 2.),
                            title,
                            color,
                        );
                        if active {
                            p.hline(
                                r.x_range(),
                                r.bottom() - 1.,
                                egui::Stroke::new(2.0_f32, BLUE),
                            );
                        }
                        if item.dirty() && !x.hovered() {
                            p.circle_filled(right.center(), 3.5, BLUE);
                        } else {
                            if x.hovered() {
                                p.rect_filled(
                                    egui::Rect::from_center_size(right.center(), vec2(20., 20.)),
                                    4.,
                                    Color32::from_gray(68),
                                );
                            }
                            for sign in [-1., 1.] {
                                let d = vec2(4., sign * 4.);
                                p.line_segment(
                                    [right.center() - d, right.center() + d],
                                    egui::Stroke::new(1.3_f32, DIM),
                                );
                            }
                        }
                    }
                });
            });
        close
    }
}

impl Editor {
    pub(super) fn open_local(&mut self, root: &Path, name: &str) -> Result<()> {
        if !self.studio.tabs.focus_local(root, name) {
            self.studio
                .tabs
                .open(FileTab::local(&self.ctx, root, name)?);
        }
        Ok(())
    }
    pub(super) fn save_files(&mut self, all: bool) -> Result<()> {
        let tabs = &mut self.studio.tabs;
        let mut changed = false;
        for (i, file) in tabs.items.iter_mut().enumerate() {
            if (all || tabs.active == Some(i)) && file.dirty() {
                file.save()?;
                changed = true;
                self.status = format!("Saved {}", file.origin.name());
            }
        }
        if changed {
            if self.studio.root.is_some() {
                self.refresh_workspace()?;
                if self.studio.target.is_some() {
                    if let (Some(game), Some(root)) = (&self.studio.target, &self.studio.root) {
                        game.bind_mod_sdks(root)?;
                    }
                    self.reload_mod_scene()?;
                }
            } else {
                if let Some(project) = &self.project
                    && !project.build.packed
                {
                    project.bind_sdks()?;
                }
                self.refresh_resources()?;
            }
        }
        Ok(())
    }
    fn confirm_file(&mut self, i: usize, reload: bool) -> Result<bool> {
        let file = &mut self.studio.tabs.items[i];
        if !file.dirty() {
            return Ok(true);
        }
        let label = file.origin.label();
        let mut dialog = rfd::MessageDialog::new().set_title("Unsaved edits");
        if let Some(w) = &self.window {
            dialog = dialog.set_parent(w.as_ref());
        }
        if reload {
            return Ok(dialog
                .set_description(format!(
                    "Discard your edits to {label} and reload from disk?"
                ))
                .set_buttons(rfd::MessageButtons::OkCancel)
                .show()
                == rfd::MessageDialogResult::Ok);
        }
        match dialog
            .set_description(format!("Save changes to {label} before closing?"))
            .set_buttons(rfd::MessageButtons::YesNoCancel)
            .show()
        {
            rfd::MessageDialogResult::Yes => {
                file.save()?;
                self.studio.invalidate_assets();
                Ok(true)
            }
            rfd::MessageDialogResult::No => Ok(true),
            _ => Ok(false),
        }
    }
    fn close_file(&mut self, i: usize) -> Result<()> {
        if self.confirm_file(i, false)? {
            self.studio.tabs.remove(i);
        }
        Ok(())
    }
    fn reload_file(&mut self, i: usize) -> Result<()> {
        if !self.confirm_file(i, true)? {
            return Ok(());
        }
        let tabs = &mut self.studio.tabs;
        if let Origin::Local(root, name) = &tabs.items[i].origin {
            let mut fresh = FileTab::local(&self.ctx, root, name)?;
            tabs.serial += 1;
            fresh.id = tabs.serial;
            tabs.items[i] = fresh;
            self.studio.invalidate_assets();
        }
        Ok(())
    }
    pub(super) fn files_ui(&mut self, ui: &mut Ui) -> bool {
        if self.player.is_some() || self.live.is_some() || self.studio.tabs.is_empty() {
            return false;
        }
        if self.has_dialog() {
            ui.disable();
        }
        let name = self
            .document
            .as_ref()
            .and_then(|d| d.path.file_stem()?.to_str())
            .unwrap_or("Scene");
        ui.spacing_mut().item_spacing.y = 0.;
        let panel = ui.visuals().panel_fill;
        let close = egui::Frame::new()
            .fill(panel)
            .show(ui, |ui| self.studio.tabs.strip(ui, name))
            .inner;
        if let Some(i) = close {
            let result = self.close_file(i);
            self.report(result);
        }
        let Some(i) = self.studio.tabs.active else {
            ui.spacing_mut().item_spacing.y = 5.;
            return false;
        };
        self.viewport = egui::Rect::NOTHING;
        let file = &mut self.studio.tabs.items[i];
        let mut save = false;
        let mut reload = false;
        let mut external = None;
        let mut modify = None;
        let path = file.origin.label();
        let bg = Color32::from_rgb(21, 24, 30);
        ui.painter()
            .rect_filled(ui.available_rect_before_wrap(), 0., bg);
        egui::Frame::new()
            .fill(Color32::from_rgb(30, 34, 41))
            .inner_margin(egui::Margin::symmetric(12, 7))
            .show(ui, |ui| {
                ui.set_min_width(ui.available_width());
                ui.spacing_mut().item_spacing = vec2(7., 6.);
                ui.horizontal_wrapped(|ui| {
                    match &file.origin {
                        Origin::Game(asset) => {
                            ui.label(egui::RichText::new("Read only").color(DIM));
                            if asset.target.is_some() {
                                ui.menu_button("Modify", |ui| {
                                    if let Some(mode) = studio::methods(ui, asset) {
                                        modify = Some((asset.clone(), mode));
                                        ui.close();
                                    }
                                });
                            }
                        }
                        Origin::Local(root, name) => {
                            if file.original.is_some() {
                                for (v, title) in [
                                    (View::Working, "Working copy"),
                                    (View::Changes, "Changes"),
                                    (View::Original, "Original"),
                                ] {
                                    if v == View::Changes
                                        && !matches!(
                                            (&file.original, &file.content),
                                            (Some(Content::Text(_)), Content::Text(_))
                                        )
                                    {
                                        continue;
                                    }
                                    if ui
                                        .add(
                                            egui::Button::new(title)
                                                .selected(file.view == v)
                                                .frame_when_inactive(file.view == v),
                                        )
                                        .clicked()
                                    {
                                        file.view = v;
                                        if v == View::Changes
                                            && let (Some(Content::Text(old)), Content::Text(new)) =
                                                (&file.original, &file.content)
                                        {
                                            file.changes = Some(source::Changes::between(old, new));
                                        }
                                    }
                                }
                                if file.view == View::Changes
                                    && let Some(changes) = &file.changes
                                {
                                    ui.colored_label(
                                        Color32::from_rgb(112, 221, 165),
                                        format!("+{}", changes.added),
                                    );
                                    ui.colored_label(
                                        Color32::from_rgb(249, 142, 149),
                                        format!("−{}", changes.removed),
                                    );
                                }
                                ui.separator();
                            }
                            if file.saved.is_some() {
                                save = ui
                                    .add_enabled(file.dirty(), studio::primary("Save"))
                                    .on_hover_text("Save file  Ctrl+S")
                                    .clicked();
                            }
                            reload = ui.button("Reload").clicked();
                            if ui
                                .button("Open externally")
                                .on_hover_text("Open the saved file in your configured editor")
                                .clicked()
                            {
                                external = Some((root.clone(), name.clone()));
                            }
                        }
                    }
                    if ui.available_width() > 135. {
                        ui.add(
                            egui::Label::new(egui::RichText::new(&path).size(12.).color(DIM))
                                .truncate(),
                        )
                        .on_hover_text(&path);
                    }
                });
            });
        ui.push_id((file.id, file.view), |ui| file.body(ui));
        let result = if save {
            self.save_files(false)
        } else if reload {
            self.reload_file(i)
        } else if let Some((root, name)) = external {
            engine::sandbox::resolve_contained(&root, &name)
                .and_then(|path| self.edit_working_file(&path))
        } else if let Some((asset, mode)) = modify {
            self.select_asset(asset, mode)
        } else {
            return true;
        };
        self.report(result);
        true
    }
}
