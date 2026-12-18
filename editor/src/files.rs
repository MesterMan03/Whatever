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
    fn new_script_patches_keep_only_the_delta_on_disk() -> Result<()> {
        let dir = std::env::temp_dir().join(format!(
            "studio-text-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)?
                .as_nanos()
        ));
        fs::create_dir(&dir)?;
        let mut game = engine::project::create_project(
            &dir.join("source"),
            "text_game",
            "Text",
            &engine::project::default_core()?,
        )?;
        let root = engine::project::create_mod(
            &dir.join("source/mods/addon"),
            &engine::project::ModOptions::new("addon", "Addon"),
        )?;
        game.mods.push("mods/addon".into());
        game.save()?;
        let path = dir.join("source/mods/core/scripts/index.ts");
        let original = (0..100)
            .map(|i| format!("// line {i}\n"))
            .collect::<String>();
        fs::write(&path, &original)?;
        let mut editor = Editor::new(None, None);
        editor.project = Some(game);
        editor.mod_roots.push(("addon".to_string(), root.clone()));
        let target = "core://scripts/index.ts";
        editor.create_working_copy(&root, "text", target, original.as_bytes())?;
        let expected = format!("{original}export {{}};\n");
        let tab = editor.studio.tabs.items.first_mut().context("patch tab")?;
        tab.content = Content::Text(expected.clone());
        tab.save()?;
        let name = "changes/patch/core/scripts/index.ts";
        assert!(!root.join("changes/original").exists());
        assert_eq!(fs::read_to_string(path)?, original);
        assert!(fs::metadata(root.join(name))?.len() < original.len() as u64);
        editor.studio.tabs.remove(0);
        editor.open_local(&root, name)?;
        assert_eq!(editor.studio.tabs.text(), Some(expected.as_str()));
        fs::remove_dir_all(dir)?;
        Ok(())
    }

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
        assert_eq!(
            editor.reload_changed_tabs(&[path.clone()].into_iter().collect()),
            vec!["test.ts".to_owned()]
        );
        let tabs = &mut editor.studio.tabs;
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
    fields: Option<fields::Fields>,
    tools: Option<(u64, BinaryTool)>,
    items: Vec<FileTab>,
    active: Option<usize>,
    serial: u64,
    reveal: bool,
}

#[derive(PartialEq)]
enum Origin {
    Guide,
    Local(PathBuf, String),
    Game(studio::Asset),
}

impl Origin {
    fn name(&self) -> &str {
        match self {
            Self::Guide => "Modding guide",
            Self::Local(_, name) => name,
            Self::Game(file) => &file.name,
        }
    }
    fn label(&self) -> String {
        match self {
            Self::Guide => "Studio guide and scripting reference".into(),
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
    Compare,
    Original,
}

enum BinaryTool {
    Pick(asset_picker::Picker),
    Recolor(asset_picker::Recolor),
}
struct BinaryBuffer {
    disk: Vec<u8>,
    pending: Option<Vec<u8>>,
}
impl BinaryBuffer {
    fn data(&self) -> &[u8] {
        self.pending.as_deref().unwrap_or(&self.disk)
    }
}
struct FileTab {
    patch: Option<(engine::mods::Patch, Vec<u8>)>,
    find: source::Find,
    id: u64,
    origin: Origin,
    content: Content,
    saved: Option<String>,
    binary: Option<BinaryBuffer>,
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

fn image_panel(
    ui: &Ui,
    rect: egui::Rect,
    texture: &egui::TextureHandle,
    title: &str,
    color: Color32,
) {
    let [w, h] = texture.size();
    let font = egui::FontId::proportional(14.);
    if rect.width() < 12. || rect.height() < 48. {
        return;
    }
    let available = rect.size() - vec2(0., 39.);
    let side = (available.x.min(available.y) * 0.84).min(690.);
    let long = w.max(h) as f32;
    let scale = if side > long {
        (side / long).floor().min(64.)
    } else {
        side / long
    };
    let size = texture.size_vec2() * scale;
    let area = egui::Rect::from_center_size(rect.center() - vec2(0., 19.), size);
    let tile = 12.;
    for row in 0..(size.y / tile).ceil() as i32 {
        for col in 0..(size.x / tile).ceil() as i32 {
            let r = egui::Rect::from_min_size(
                area.min + vec2(col as f32, row as f32) * tile,
                vec2(tile, tile),
            );
            ui.painter().rect_filled(
                r.intersect(area),
                0.,
                Color32::from_gray(if (row + col) % 2 == 0 { 44 } else { 53 }),
            );
        }
    }
    asset_picker::texture(ui, area, texture);
    ui.painter().rect_stroke(
        area,
        1.,
        egui::Stroke::new(1.0_f32, Color32::from_gray(72)),
        egui::StrokeKind::Outside,
    );
    let center = egui::pos2(rect.center().x, area.bottom() + 19.);
    ui.painter()
        .text(center, egui::Align2::CENTER_CENTER, title, font, color);
    ui.painter().text(
        center + vec2(0., 21.),
        egui::Align2::CENTER_CENTER,
        format!("{w} × {h} px  ·  {:.0}%", scale * 100.),
        egui::FontId::proportional(12.),
        DIM,
    );
}

impl FileTab {
    fn editor_id(&self) -> egui::Id {
        egui::Id::new(("source_text", self.id, self.view, self.origin.label()))
    }
    fn local(
        ctx: &egui::Context,
        root: &Path,
        name: &str,
        project: Option<&Project>,
        workspace: Option<&Path>,
    ) -> Result<Self> {
        let disk = read(root, name)?;
        let (patch, data) = if let Some(key) = name.strip_prefix("changes/patch/") {
            let base = project
                .context("Choose a game to open this patch")?
                .patch_base(workspace, root, key)?;
            let (patch, data) = engine::mods::Patch::open(base, &disk)?;
            (Some((patch, disk)), data)
        } else {
            (None, disk)
        };
        let binary=(matches!(name.split_once('/'),Some(("changes",rest)) if rest.starts_with("patch/") || rest.starts_with("binary/") || rest.starts_with("replace/"))
            && (data.starts_with(b"\x89PNG") || data.contains(&0) || std::str::from_utf8(&data).is_err()))
            .then(||BinaryBuffer{disk:data.clone(),pending:None});
        let content = Content::load(ctx, name, data);
        let mut original = patch
            .as_ref()
            .map(|(p, _)| Content::load(ctx, name, p.original().to_vec()));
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
            find: Default::default(),
            id: 0,
            origin: Origin::Local(root.into(), name.into()),
            content,
            saved,
            binary,
            original,
            patch,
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
        self.binary
            .as_ref()
            .is_some_and(|buf| buf.pending.is_some())
            || matches!((&self.saved,&self.content),(Some(saved),Content::Text(text)) if saved != text)
    }
    fn write(
        patch: &mut Option<(engine::mods::Patch, Vec<u8>)>,
        path: &Path,
        bytes: &[u8],
    ) -> Result<()> {
        if let Some((patch, disk)) = patch {
            let encoded = patch.encode(bytes)?;
            engine::sandbox::atomic_write(path, &encoded)?;
            *disk = encoded;
        } else {
            engine::sandbox::atomic_write(path, bytes)?;
        }
        Ok(())
    }
    fn save(&mut self) -> Result<()> {
        if let (Origin::Local(root, name), Some(buf)) = (&self.origin, &mut self.binary) {
            if let Some(data) = &buf.pending {
                let path = engine::sandbox::resolve_contained(root, name)?;
                ensure!(
                    read(root, name)?
                        == self
                            .patch
                            .as_ref()
                            .map_or(&buf.disk, |(_, disk)| disk)
                            .as_slice(),
                    "{name} changed on disk. Reload before editing again."
                );
                Self::write(&mut self.patch, &path, data)?;
                buf.disk = buf.pending.take().context("missing working file")?;
            }
            return Ok(());
        }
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
            fs::read(&path)?
                == self
                    .patch
                    .as_ref()
                    .map_or(saved.as_bytes(), |(_, disk)| disk.as_slice()),
            "{name} changed on disk. Copy your edits before reloading."
        );
        let bytes = if saved.contains("\r\n") && !saved.replace("\r\n", "").contains('\n') {
            text.replace("\r\n", "\n").replace('\n', "\r\n")
        } else {
            text.clone()
        };
        Self::write(&mut self.patch, &path, bytes.as_bytes())?;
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
        if self.view == View::Compare
            && let (Some(Content::Image(old)), Content::Image(new)) =
                (&self.original, &self.content)
        {
            let (r, _) = ui.allocate_exact_size(ui.available_size(), egui::Sense::hover());
            let (left, right) = r.split_left_right_at_x(r.center().x);
            ui.painter().vline(
                r.center().x,
                r.y_range(),
                (1., Color32::from_rgb(50, 56, 66)),
            );
            image_panel(ui, left, old, "Original", DIM);
            image_panel(ui, right, new, "Working copy", BLUE);
            return;
        }
        let content = if self.view == View::Original {
            self.original.as_mut().unwrap_or(&mut self.content)
        } else {
            &mut self.content
        };
        match content {
            Content::Text(s) => {
                if source::code(ui, id, ext, s, editable, &mut self.find) {
                    self.changes = None;
                }
            }
            Content::Image(texture) => {
                let (r, _) = ui.allocate_exact_size(ui.available_size(), egui::Sense::hover());
                let name = self.origin.name().rsplit('/').next().unwrap_or("");
                image_panel(ui, r, texture, name, DIM);
            }
            Content::Info(info) => {
                ui.centered_and_justified(|ui| ui.weak(info.as_str()));
            }
        }
    }
}

impl Tabs {
    pub(super) fn has_dialog(&self) -> bool {
        self.fields.is_some() || self.tools.is_some()
    }
    pub(super) fn edit_dialog(&mut self, ctx: &egui::Context, game: Option<&Project>) {
        if let Some((id, mut tool)) = self.tools.take() {
            let Some(tab) = self.items.iter_mut().find(|f| f.id == id) else {
                return;
            };
            let Some(buffer) = tab.binary.as_mut() else {
                return;
            };
            let (close, next) = match &mut tool {
                BinaryTool::Pick(picker) => match picker.dialog(ctx, false) {
                    asset_picker::Picked::Use(file) => (true, Some(file.data)),
                    asset_picker::Picked::Cancel => (true, None),
                    asset_picker::Picked::Wait => (false, None),
                },
                BinaryTool::Recolor(form) => form.dialog(ctx, buffer.data()),
            };
            if let Some(next) = next {
                buffer.pending = (buffer.disk != next).then_some(next);
                tab.content = Content::load(ctx, tab.origin.name(), buffer.data().to_vec());
                tab.view = if matches!(
                    (&tab.original, &tab.content),
                    (Some(Content::Image(_)), Content::Image(_))
                ) {
                    View::Compare
                } else {
                    View::Working
                };
            }
            if !close {
                self.tools = Some((id, tool));
            }
            return;
        }
        let Some(mut form) = self.fields.take() else {
            return;
        };
        let Some(tab) = self.items.iter_mut().find(|f| f.id == form.id) else {
            return;
        };
        if let Content::Text(text) = &mut tab.content {
            if !form.dialog(ctx, text, game) {
                self.fields = Some(form);
            } else if form.changed(text) {
                tab.compare();
                if tab.changes.is_some() {
                    tab.view = View::Changes;
                }
            }
        }
    }
    #[cfg(test)]
    pub fn active_editor_id(&self) -> Option<egui::Id> {
        Some(self.items[self.active?].editor_id())
    }
    pub fn scene(&mut self) {
        self.active = None;
        self.reveal = true;
    }
    pub fn guide(&mut self) {
        if let Some(i) = self
            .items
            .iter()
            .position(|tab| tab.origin == Origin::Guide)
        {
            self.active = Some(i);
            self.reveal = true;
        } else {
            self.open(FileTab {
                find: Default::default(),
                id: 0,
                origin: Origin::Guide,
                content: Content::Info(String::new()),
                saved: None,
                binary: None,
                original: None,
                patch: None,
                changes: None,
                view: View::Working,
            });
        }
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
            find: Default::default(),
            id: 0,
            origin,
            content,
            saved: None,
            binary: None,
            original: None,
            patch: None,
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
        if ui.is_enabled() {
            use egui::{Key, Modifiers};
            if ui.input_mut(|i| i.consume_key(Modifiers::COMMAND, Key::W)) {
                return self.active;
            }
            let backwards =
                ui.input_mut(|i| i.consume_key(Modifiers::COMMAND | Modifiers::SHIFT, Key::Tab));
            if backwards || ui.input_mut(|i| i.consume_key(Modifiers::COMMAND, Key::Tab)) {
                let count = self.items.len() + 1;
                let old = self.active.map_or(0, |i| i + 1);
                let next = (old + if backwards { count - 1 } else { 1 }) % count;
                self.active = next.checked_sub(1);
                self.reveal = true;
            }
        }
        let mut close = None;
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = 0.;
            let width = (ui.available_width() - 65.).max(40.);
            ui.set_min_width(ui.available_width());
            close = ui
                .allocate_ui_with_layout(
                    vec2(width, 40.),
                    egui::Layout::top_down(egui::Align::Min),
                    |ui| self.tab_list(ui, scene),
                )
                .inner;
            ui.separator();
            ui.menu_button(egui::RichText::new("Tabs").color(DIM), |ui| {
                ui.set_min_width(245.);
                ui.set_max_width(410.);
                ui.spacing_mut().item_spacing = vec2(6., 4.);
                ui.weak("Ctrl+Tab to switch  ·  Ctrl+W to close");
                ui.separator();
                egui::ScrollArea::vertical()
                    .max_height((ui.ctx().screen_rect().height() - 190.).clamp(120., 600.))
                    .show(ui, |ui| {
                        if ui
                            .selectable_label(self.active.is_none(), format!("Scene  ·  {scene}"))
                            .clicked()
                        {
                            self.scene();
                            ui.close();
                        }
                        for game in [false, true] {
                            let group =
                                self.items.iter().enumerate().filter(|(_, item)| {
                                    matches!(item.origin, Origin::Game(_)) == game
                                });
                            if group.clone().next().is_none() {
                                continue;
                            }
                            ui.separator();
                            ui.weak(if game { "Game previews" } else { "Workspace" });
                            for (i, item) in group {
                                let name = item.origin.name().rsplit('/').next().unwrap_or("");
                                let kind = match &item.origin {
                                    Origin::Game(_) => "Game",
                                    Origin::Local(_, _) if item.patch.is_some() => {
                                        item.patch.as_ref().map_or("Patch", |(p, _)| p.label())
                                    }
                                    Origin::Local(_, path) => studio::Change::parse(path)
                                        .map_or("File", |change| change.method),
                                    Origin::Guide => "Help",
                                };
                                let mark = if item.dirty() { "  •" } else { "" };
                                let label = format!("{kind}  ·  {name}{mark}");
                                if ui
                                    .push_id(item.id, |ui| {
                                        ui.selectable_label(self.active == Some(i), label)
                                            .on_hover_text(item.origin.label())
                                    })
                                    .inner
                                    .clicked()
                                {
                                    self.active = Some(i);
                                    self.reveal = true;
                                    ui.close();
                                }
                            }
                        }
                    });
            })
            .response
            .on_hover_text("Switch tabs  Ctrl+Tab");
        });
        close
    }
    fn tab_list(&mut self, ui: &mut Ui, scene: &str) -> Option<usize> {
        let mut close = None;
        let reveal = std::mem::take(&mut self.reveal);
        let width = ui.available_width();
        egui::ScrollArea::horizontal()
            .id_salt("open_tabs")
            .scroll_bar_visibility(egui::scroll_area::ScrollBarVisibility::AlwaysHidden)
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
                        let label = if matches!(item.origin, Origin::Game(_)) {
                            format!("Game · {name}")
                        } else {
                            name.to_owned()
                        };
                        let active = Some(i) == self.active;
                        let color = if active { Color32::WHITE } else { DIM };
                        let mut job = egui::text::LayoutJob::simple_singleline(
                            label,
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
        if name.ends_with(".wscene")
            && (!name.starts_with("changes/")
                || name.starts_with("changes/patch/")
                || name.starts_with("changes/json/")
                || name.starts_with("changes/replace/"))
        {
            return self.open_visual_scene(root, name);
        }
        if !name.starts_with("changes/")
            && matches!(
                name.rsplit('.').next(),
                Some("glb" | "gltf" | "obj" | "wprefab")
            )
        {
            let manifest = toml::from_str(&fs::read_to_string(root.join("mod.toml"))?)?;
            if let Some(uri) = engine::project::resource_uri(&manifest, name) {
                return self.preview_asset(
                    name,
                    &uri,
                    &if name.ends_with(".wprefab") {
                        read(root, name)?
                    } else {
                        Vec::new()
                    },
                    None,
                    Some(root.to_owned()),
                );
            }
        }
        self.open_source_tab(root, name)
    }
    pub(super) fn open_source_tab(&mut self, root: &Path, name: &str) -> Result<()> {
        if !self.studio.tabs.focus_local(root, name) {
            self.studio.tabs.open(FileTab::local(
                &self.ctx,
                root,
                name,
                self.project.as_ref().or(self.studio.target.as_ref()),
                self.studio.root.as_deref(),
            )?);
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
            let mut fresh = FileTab::local(
                &self.ctx,
                root,
                name,
                self.project.as_ref().or(self.studio.target.as_ref()),
                self.studio.root.as_deref(),
            )?;
            tabs.serial += 1;
            fresh.id = tabs.serial;
            tabs.items[i] = fresh;
            self.studio.invalidate_assets();
        }
        Ok(())
    }
    pub(super) fn reload_changed_tabs(
        &mut self,
        paths: &std::collections::BTreeSet<PathBuf>,
    ) -> Vec<String> {
        let mut skipped = Vec::new();
        let tabs = &mut self.studio.tabs;
        for item in &mut tabs.items {
            let Origin::Local(root, name) = &item.origin else {
                continue;
            };
            let file = root.join(name);
            if !paths.contains(&file) {
                continue;
            }
            if item.dirty() || !file.is_file() {
                skipped.push(name.clone());
                continue;
            }
            if item.saved.as_ref().is_some_and(|s| {
                read(root, name).is_ok_and(|bytes| s.as_bytes() == bytes.as_slice())
            }) {
                continue;
            }
            match FileTab::local(
                &self.ctx,
                root,
                name,
                self.project.as_ref().or(self.studio.target.as_ref()),
                self.studio.root.as_deref(),
            ) {
                Ok(mut replacement) => {
                    tabs.serial += 1;
                    replacement.id = tabs.serial;
                    *item = replacement;
                }
                Err(_) => skipped.push(name.clone()),
            }
        }
        skipped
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
        if self.studio.tabs.items[i].origin == Origin::Guide {
            self.guide_ui(ui);
            return true;
        }
        let file = &mut self.studio.tabs.items[i];
        let mut save = false;
        let mut reload = false;
        let mut external = None;
        let mut modify = None;
        let mut edit_fields = false;
        let mut pick = false;
        let mut recolor = false;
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
                        Origin::Guide => {}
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
                                    (View::Compare, "Compare"),
                                    (View::Original, "Original"),
                                ] {
                                    if v == View::Compare
                                        && !matches!(
                                            (&file.original, &file.content),
                                            (Some(Content::Image(_)), Content::Image(_))
                                        )
                                    {
                                        continue;
                                    }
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
                            if file.saved.is_some()
                                && file.view == View::Working
                                && matches!(
                                    name.rsplit('.').next(),
                                    Some("json" | "wprefab" | "wscene")
                                )
                            {
                                edit_fields = ui
                                    .button("Edit fields")
                                    .on_hover_text("Change a property, vector or texture path")
                                    .clicked();
                            }
                            if file.binary.is_some() && file.view == View::Working {
                                if matches!(file.content, Content::Image(_)) {
                                    recolor = ui.button("Recolor").clicked();
                                }
                                if self.studio.target.is_some() || self.project.is_some() {
                                    pick = ui
                                        .button("Use game file")
                                        .on_hover_text(
                                            "Copy a compatible game asset into the working file",
                                        )
                                        .clicked();
                                }
                            }
                            if file.saved.is_some() || file.binary.is_some() {
                                save = ui
                                    .add_enabled(file.dirty(), studio::primary("Save"))
                                    .on_hover_text("Save file  Ctrl+S")
                                    .clicked();
                            }
                            reload = ui.button("Reload").clicked();
                            if file.patch.is_none()
                                && ui
                                    .button("Open externally")
                                    .on_hover_text("Open the saved file in your configured editor")
                                    .clicked()
                            {
                                external = Some((root.clone(), name.clone()));
                            }
                        }
                    }
                    if file.view != View::Changes && matches!(file.content, Content::Text(_)) {
                        let shortcut = ui.is_enabled()
                            && ui.input_mut(|input| {
                                input.consume_key(egui::Modifiers::COMMAND, egui::Key::F)
                            });
                        if ui
                            .button("Find")
                            .on_hover_text("Find in file  Ctrl+F")
                            .clicked()
                            || shortcut
                        {
                            file.find.open(false);
                        }
                        if ui.is_enabled()
                            && file.saved.is_some()
                            && ui.input_mut(|input| {
                                input.consume_key(egui::Modifiers::COMMAND, egui::Key::H)
                            })
                        {
                            file.find.open(true);
                        }
                    }
                    let remaining = ui.available_rect_before_wrap().width();
                    if remaining > 155. {
                        let (rect, response) =
                            ui.allocate_exact_size(vec2(remaining - 2., 26.), egui::Sense::hover());
                        studio::fit_text(ui, rect, &path, 12., DIM);
                        response.on_hover_text(&path);
                    }
                });
            });
        ui.push_id((file.id, file.view), |ui| file.body(ui));
        let result = if pick {
            let ext = file.origin.name().rsplit('.').next().unwrap_or_default();
            self.studio
                .target
                .as_ref()
                .or(self.project.as_ref())
                .context("Choose a game")
                .and_then(|game| asset_picker::Picker::new(game, ext))
                .map(|form| self.studio.tabs.tools = Some((file.id, BinaryTool::Pick(form))))
        } else if recolor && let (Some(buf), Content::Image(img)) = (&file.binary, &file.content) {
            asset_picker::Recolor::new(buf.data(), img)
                .map(|form| self.studio.tabs.tools = Some((file.id, BinaryTool::Recolor(form))))
        } else if edit_fields && let Content::Text(text) = &file.content {
            fields::Fields::new(file.id, text).map(|d| self.studio.tabs.fields = Some(d))
        } else if save {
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
